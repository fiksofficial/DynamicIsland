//! Local OBS WebSocket v5 client. Only the worker thread owns the connection.
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    net::{SocketAddr, TcpStream},
    path::PathBuf,
    sync::mpsc::{Receiver, RecvTimeoutError, Sender},
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    #[default]
    Closed,
    Disabled,
    Refused,
    Ready,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Status {
    pub link: Link,
    pub scene: String,
    pub recording: bool,
    pub paused: bool,
    pub busy: bool,
    pub seconds: f64,
    pub bytes: u64,
    pub file: Option<PathBuf>,
}
impl Status {
    pub(crate) fn elapsed(&self, since: f64) -> f64 {
        if self.recording && !self.paused {
            self.seconds + since.max(0.)
        } else {
            self.seconds
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Start,
    Pause,
    Resume,
    Stop,
}
impl Command {
    fn name(self) -> &'static str {
        match self {
            Self::Start => "StartRecord",
            Self::Pause => "PauseRecord",
            Self::Resume => "ResumeRecord",
            Self::Stop => "StopRecord",
        }
    }
}

pub enum Event {
    Changed(Status),
    Saved { path: PathBuf, seconds: f64 },
    Error(String),
}

fn config() -> Option<(u16, String)> {
    let data = env::var_os("APPDATA").and_then(|p| {
        fs::read(PathBuf::from(p).join("obs-studio/plugin_config/obs-websocket/config.json")).ok()
    });
    let v: Value = data
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    if v["server_enabled"] == false {
        return None;
    }
    let port = v["server_port"]
        .as_u64()
        .and_then(|p| u16::try_from(p).ok())
        .filter(|p| *p != 0)
        .unwrap_or(4455);
    let pass = if v["auth_required"] == true {
        v["server_password"].as_str().unwrap_or_default()
    } else {
        ""
    };
    Some((port, pass.to_owned()))
}

fn identify(hello: &Value, password: &str) -> Value {
    let mut d = json!({"rpcVersion":1,"eventSubscriptions":69});
    let auth = &hello["authentication"];
    if let (Some(salt), Some(challenge)) = (auth["salt"].as_str(), auth["challenge"].as_str()) {
        let secret = STANDARD.encode(Sha256::digest(format!("{password}{salt}")));
        d["authentication"] =
            json!(STANDARD.encode(Sha256::digest(format!("{secret}{challenge}"))));
    }
    json!({"op":1,"d":d})
}

fn update(s: &mut Status, kind: &str, data: &Value) -> Option<PathBuf> {
    match kind {
        "GetRecordStatus" => {
            let active = data["outputActive"].as_bool()?;
            if s.recording != active {
                s.busy = false;
            }
            s.recording = active;
            s.paused = active && data["outputPaused"] == true;
            s.seconds = data["outputDuration"].as_f64().unwrap_or_default() / 1000.;
            s.bytes = data["outputBytes"].as_u64().unwrap_or(0);
            if !s.recording {
                s.file = None;
                s.seconds = 0.;
                s.bytes = 0;
            }
        }
        "GetCurrentProgramScene" | "CurrentProgramSceneChanged" => {
            s.scene = data["sceneName"]
                .as_str()
                .or_else(|| data["currentProgramSceneName"].as_str())
                .unwrap_or_default()
                .to_owned();
        }
        "RecordFileChanged" => s.file = data["newOutputPath"].as_str().map(Into::into),
        "RecordStateChanged" => {
            let path = data["outputPath"]
                .as_str()
                .filter(|p| !p.is_empty())
                .map(PathBuf::from);
            s.busy = false;
            match data["outputState"]
                .as_str()
                .unwrap_or_default()
                .trim_start_matches("OBS_WEBSOCKET_OUTPUT_")
            {
                "STARTING" | "STOPPING" => s.busy = true,
                "STARTED" => {
                    s.recording = true;
                    s.paused = false;
                    s.seconds = 0.;
                    s.bytes = 0;
                    s.file = path;
                }
                "PAUSED" => s.paused = true,
                "RESUMED" => s.paused = false,
                "STOPPED" => {
                    s.recording = false;
                    s.paused = false;
                    s.seconds = 0.;
                    s.bytes = 0;
                    return path.or(s.file.take());
                }
                _ => {}
            }
        }
        _ => {}
    }
    None
}

// Don't initiate a network share connection based on a WebSocket message.
fn local_path(path: &std::path::Path) -> bool {
    path.is_absolute() && !path.to_string_lossy().starts_with(['\\', '/'])
}

// When connecting after the user has started recording, there is no STARTED event.
fn newest_file(directory: &str) -> Option<PathBuf> {
    let dir = std::path::Path::new(directory);
    if !local_path(dir) {
        return None;
    }
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            Some((
                meta.created().or_else(|_| meta.modified()).ok()?,
                entry.path(),
            ))
        })
        .max_by_key(|(time, _)| *time)
        .map(|(_, path)| path)
}

fn allowed(status: &Status, cmd: Command) -> bool {
    status.link == Link::Ready
        && !status.busy
        && match cmd {
            Command::Start => !status.recording,
            Command::Pause => status.recording && !status.paused,
            Command::Resume => status.recording && status.paused,
            Command::Stop => status.recording,
        }
}

fn request(ws: &mut WebSocket<TcpStream>, kind: &str, id: &mut u64) -> tungstenite::Result<()> {
    *id += 1;
    let v = json!({"op":6,"d":{"requestType":kind,"requestId":id.to_string()}});
    ws.send(Message::text(v.to_string()))
}

fn session(
    port: u16,
    password: &str,
    rx: &Receiver<Command>,
    tx: &Sender<Event>,
) -> Result<Link, Box<dyn std::error::Error>> {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let tcp = TcpStream::connect_timeout(&address, Duration::from_secs(2))?;
    tcp.set_write_timeout(Some(Duration::from_secs(2)))?;
    tcp.set_read_timeout(Some(Duration::from_secs(3)))?;
    let (mut ws, _) = tungstenite::client(format!("ws://{address}"), tcp)?;
    ws.get_mut()
        .set_read_timeout(Some(Duration::from_millis(160)))?;
    let mut id = 0;
    let mut status = Status::default();
    let mut last = Instant::now();
    let mut last_response = last;
    let mut stamped = last;
    let mut queried_directory = false;
    // An inactive status reply may arrive between STOPPING and STOPPED.
    let mut stopped_at = None;
    loop {
        if status.link == Link::Ready {
            while let Ok(command) = rx.try_recv() {
                if !allowed(&status, command) {
                    continue;
                }
                request(&mut ws, command.name(), &mut id)?;
                if matches!(command, Command::Start | Command::Stop) {
                    status.busy = true;
                    let now = Instant::now();
                    status.seconds = status.elapsed((now - stamped).as_secs_f64());
                    stamped = now;
                    tx.send(Event::Changed(status.clone()))?;
                }
            }
            if last.elapsed() >= Duration::from_secs(1) {
                request(&mut ws, "GetRecordStatus", &mut id)?;
                last = Instant::now();
            }
        }
        if last_response.elapsed() > Duration::from_secs(10) {
            break;
        }
        let msg = match ws.read() {
            Ok(Message::Text(m)) => m,
            Ok(Message::Close(Some(frame))) if u16::from(frame.code) == 4009 => {
                return Ok(Link::Refused);
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => continue,
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(e) => return Err(Box::new(e)),
        };
        let message: Value = serde_json::from_str(&msg)?;
        let d = &message["d"];
        let now = Instant::now();
        let before = status.elapsed((now - stamped).as_secs_f64());
        let previous = status.clone();
        let mut saved = None;
        let mut reported = false;
        match message["op"].as_u64() {
            Some(0) => ws.send(Message::text(identify(d, password).to_string()))?,
            Some(2) => {
                status.link = Link::Ready;
                request(&mut ws, "GetRecordStatus", &mut id)?;
                request(&mut ws, "GetCurrentProgramScene", &mut id)?;
            }
            Some(5) => {
                let kind = d["eventType"].as_str().unwrap_or_default();
                if kind == "ExitStarted" {
                    break;
                }
                saved = update(&mut status, kind, &d["eventData"]);
            }
            Some(7) => {
                last_response = Instant::now();
                let kind = d["requestType"].as_str().unwrap_or_default();
                if d["requestStatus"]["result"] == true {
                    let data = &d["responseData"];
                    update(&mut status, kind, data);
                    if kind == "GetRecordStatus" && data["outputActive"].is_boolean() {
                        reported = true;
                        if !status.recording {
                            queried_directory = false;
                        } else if status.bytes == 0 {
                            if status.file.is_none() && !queried_directory {
                                request(&mut ws, "GetRecordDirectory", &mut id)?;
                                queried_directory = true;
                            }
                            status.bytes = status
                                .file
                                .as_ref()
                                .filter(|p| local_path(p))
                                .and_then(|p| fs::metadata(p).ok())
                                .map_or(0, |m| m.len());
                        }
                    } else if kind == "GetRecordDirectory"
                        && status.recording
                        && status.file.is_none()
                    {
                        status.file = data["recordDirectory"].as_str().and_then(newest_file);
                    }
                } else if !kind.starts_with("Get") {
                    if matches!(kind, "StartRecord" | "StopRecord") {
                        status.busy = false;
                    }
                    tx.send(Event::Error("OBS отклонил команду".into()))?;
                }
            }
            _ => {}
        }
        if status.recording {
            stopped_at = None;
        } else if previous.recording {
            stopped_at = Some(before);
            queried_directory = false;
        }
        if status != previous || (reported && status.recording && !status.paused) {
            // A scene, pause or file event must not discard the fractional second
            // since the last poll. A resumed recording starts from the frozen time.
            if !reported && status.recording && previous.recording {
                status.seconds = before;
            }
            stamped = now;
            tx.send(Event::Changed(status.clone()))?;
        }
        if let Some(path) = saved {
            tx.send(Event::Saved {
                path,
                seconds: stopped_at.take().unwrap_or(before),
            })?;
        }
    }
    Ok(Link::Closed)
}

pub fn worker(running: impl Fn() -> bool, rx: Receiver<Command>, tx: Sender<Event>) {
    let mut refused = None;
    let mut previous = Link::Closed;
    loop {
        // Never replay a command that was sent to a previous connection.
        while rx.try_recv().is_ok() {}
        let link = if !running() {
            refused = None;
            Link::Closed
        } else if let Some((port, password)) = config() {
            if refused.as_ref() == Some(&password) {
                Link::Refused
            } else {
                previous = Link::Ready;
                let end = session(port, &password, &rx, &tx).unwrap_or(Link::Closed);
                if end == Link::Refused {
                    refused = Some(password);
                }
                end
            }
        } else {
            Link::Disabled
        };
        if previous != link
            && tx
                .send(Event::Changed(Status {
                    link,
                    ..Default::default()
                }))
                .is_err()
        {
            break;
        }
        previous = link;
        if matches!(
            rx.recv_timeout(Duration::from_secs(3)),
            Err(RecvTimeoutError::Disconnected)
        ) {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn follows_pause_resume_and_saved_recording() {
        let mut s = Status::default();
        update(
            &mut s,
            "GetRecordStatus",
            &json!({"outputActive":true,"outputDuration":12500}),
        );
        assert_eq!(s.seconds, 12.5);
        for action in ["PAUSED", "RESUMED", "STOPPED"] {
            let p = update(
                &mut s,
                "RecordStateChanged",
                &json!({"outputState":format!("OBS_WEBSOCKET_OUTPUT_{action}"),"outputPath":"demo.mkv"}),
            );
            assert_eq!(s.paused, action == "PAUSED");
            assert_eq!(p.is_some(), action == "STOPPED");
        }
        assert!(!s.recording);
    }
    #[test]
    fn handshake_does_not_send_plaintext_password() {
        let id = identify(
            &json!({"authentication":{"salt":"abc","challenge":"xyz"}}),
            "sample-password",
        );
        assert_eq!(
            id["d"]["authentication"],
            "JCbRZ6Aqt14WZHRcJ0i32DwPqXriyRzloumNcI8FzXI="
        );
        assert!(!id.to_string().contains("sample-password"));
        assert!(identify(&Value::Null, "")["d"]["authentication"].is_null());
    }

    #[test]
    fn only_valid_commands_reach_an_idle_or_recording_server() {
        let mut s = Status::default();
        assert!(!allowed(&s, Command::Start));
        s.link = Link::Ready;
        assert!(allowed(&s, Command::Start));
        assert!(!allowed(&s, Command::Stop));
        s.recording = true;
        assert!(allowed(&s, Command::Pause));
        assert!(!allowed(&s, Command::Resume));
        s.busy = true;
        assert!(!allowed(&s, Command::Stop));
        s.busy = false;
        s.paused = true;
        assert!(allowed(&s, Command::Resume));
        assert!(!allowed(&s, Command::Pause));
        assert!(allowed(&s, Command::Stop));
    }

    #[test]
    fn local_websocket_authenticates_and_follows_recording() {
        use std::{net::TcpListener, sync::mpsc, thread};
        fn recv(ws: &mut WebSocket<TcpStream>) -> Value {
            let message = ws.read().unwrap();
            serde_json::from_str(message.to_text().unwrap()).unwrap()
        }
        fn send(ws: &mut WebSocket<TcpStream>, data: Value) {
            ws.send(Message::text(data.to_string())).unwrap();
        }
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (command, commands) = mpsc::channel();
        let (events, received) = mpsc::channel();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            send(
                &mut ws,
                json!({"op":0,"d":{"authentication":{"salt":"abc","challenge":"xyz"}}}),
            );
            let handshake = recv(&mut ws);
            assert_eq!(handshake["op"], 1);
            assert_eq!(
                handshake["d"]["authentication"],
                "JCbRZ6Aqt14WZHRcJ0i32DwPqXriyRzloumNcI8FzXI="
            );
            send(&mut ws, json!({"op":2,"d":{"negotiatedRpcVersion":1}}));
            for (kind, data) in [
                ("GetRecordStatus", json!({"outputActive":false})),
                (
                    "GetCurrentProgramScene",
                    json!({"currentProgramSceneName":"Камера"}),
                ),
            ] {
                let req = recv(&mut ws);
                assert_eq!(req["op"], 6);
                assert_eq!(req["d"]["requestType"], kind);
                send(
                    &mut ws,
                    json!({"op":7,"d":{"requestId":req["d"]["requestId"],"requestType":kind,
                    "requestStatus":{"result":true},"responseData":data}}),
                );
            }
            command.send(Command::Start).unwrap();
            command.send(Command::Start).unwrap();
            loop {
                let msg = recv(&mut ws);
                if msg["d"]["requestType"] != "GetRecordStatus" {
                    assert_eq!(msg["d"]["requestType"], "StartRecord");
                    break;
                }
            }
            for name in [
                "STARTED", "PAUSED", "RESUMED", "PAUSED", "STOPPING", "STOPPED",
            ] {
                if name == "STOPPING" || name == "STOPPED" {
                    let active = name == "STOPPING";
                    send(
                        &mut ws,
                        json!({"op":7,"d":{"requestType":"GetRecordStatus",
                        "requestStatus":{"result":true},"responseData":{"outputActive":active,
                        "outputPaused":active,"outputDuration":if active { 3705250 } else { 0 },"outputBytes":1024}}}),
                    );
                }
                send(
                    &mut ws,
                    json!({"op":5,"d":{"eventType":"RecordStateChanged","eventData":{
                    "outputState":format!("OBS_WEBSOCKET_OUTPUT_{name}"),"outputPath":"clip.mkv"}}}),
                );
            }
            send(&mut ws, json!({"op":5,"d":{"eventType":"ExitStarted"}}));
        });
        let result = session(port, "sample-password", &commands, &events).unwrap();
        server.join().unwrap();
        assert_eq!(result, Link::Closed);
        let mut statuses = vec![];
        let mut files = vec![];
        for event in received.try_iter() {
            match event {
                Event::Changed(s) => statuses.push(s),
                Event::Saved { path, seconds } => files.push((path, seconds)),
                Event::Error(e) => panic!("{e}"),
            }
        }
        assert!(
            statuses
                .iter()
                .any(|s| s.recording && s.paused && s.scene == "Камера")
        );
        let final_state = statuses.last().unwrap();
        assert!(!final_state.recording && !final_state.busy && final_state.file.is_none());
        assert_eq!(files, vec![(PathBuf::from("clip.mkv"), 3705.25)]);
    }

    #[cfg(windows)]
    #[test]
    fn recording_probe_only_accepts_local_absolute_paths() {
        use std::path::Path;
        assert!(local_path(Path::new(r"C:\Video\record.mkv")));
        assert!(!local_path(Path::new(r"\\server\videos\recording.mkv")));
        assert!(!local_path(Path::new(r"out\recording.mkv")));
    }
}
