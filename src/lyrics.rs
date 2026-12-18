//! LRC parsing and catalogue matching. The transport is injectable so tests never contact a provider.
use crate::weather::escape;
use base64::{Engine, engine::general_purpose::STANDARD};
use regex::Regex;
use serde_json::{Value, json};
use std::{collections::VecDeque, sync::LazyLock};

pub const PROVIDERS: [&str; 6] = [
    "LRCLIB", "Deezer", "NetEase", "QQ Music", "Kugou", "Paxsenix",
];
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub at: f64,
    pub text: String,
}

pub fn parse(lrc: &str) -> Vec<Line> {
    let mut lines = vec![];
    let mut offset = 0.;
    for raw in lrc.trim_start_matches('\u{feff}').lines() {
        if lines.len() >= 4096 {
            break;
        }
        let mut rest = raw.trim();
        let mut times = vec![];
        while let Some((tag, next)) = rest.strip_prefix('[').and_then(|s| s.split_once(']')) {
            let Some((min, sec)) = tag.split_once(':') else {
                break;
            };
            if min.eq_ignore_ascii_case("offset") {
                if let Ok(ms) = sec.parse::<i32>() {
                    offset = ms as f64 / 1000.;
                }
                break;
            }
            let (Ok(m), Ok(s)) = (min.parse::<u32>(), sec.parse::<f64>()) else {
                break;
            };
            if m <= 1440 && (0.0..60.0).contains(&s) && times.len() < 4096 - lines.len() {
                times.push(m as f64 * 60. + s);
            }
            rest = next;
        }
        for at in times {
            // Bound allocation even for malformed inputs with thousands of repeated tags.
            if lines.len() >= 4096 {
                break;
            }
            lines.push(Line {
                at,
                text: rest.trim().chars().take(1024).collect(),
            });
        }
    }
    for line in &mut lines {
        line.at = (line.at - offset).max(0.);
    }
    lines.sort_by(|a, b| a.at.total_cmp(&b.at));
    lines
}

pub fn index(lines: &[Line], t: f64) -> Option<usize> {
    lines.partition_point(|line| line.at <= t).checked_sub(1)
}

pub fn fill(lines: &[Line], i: usize, t: f64, duration: f64) -> f32 {
    let Some(line) = lines.get(i) else { return 0. };
    let end = lines.get(i + 1).map_or(duration, |n| n.at);
    let limit = if line.text.is_empty() { f64::MAX } else { 8. };
    ((t - line.at) / (end - line.at).clamp(0.3, limit)).clamp(0., 1.) as f32
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct Key {
    pub title: String,
    pub artist: String,
    pub sources: u32,
}
#[derive(Clone, Debug)]
pub struct Candidate {
    duration: f64,
    lines: Vec<Line>,
}

pub type Matches = [Vec<Candidate>; 6];
#[derive(Default)]
pub struct Cache(VecDeque<(Key, Matches)>);
impl Cache {
    pub fn get(&self, k: &Key) -> Option<&Matches> {
        self.0.iter().find(|(key, _)| key == k).map(|(_, v)| v)
    }
    pub fn put(&mut self, k: Key, v: Matches) {
        let count = |m: &Matches| m.iter().flatten().map(|c| c.lines.len()).sum::<usize>();
        let sz = count(&v);
        if sz == 0 || sz > 12000 {
            return;
        }
        self.0.retain(|(key, _)| key != &k);
        while self.0.len() >= 24 || self.0.iter().map(|(_, m)| count(m)).sum::<usize>() + sz > 12000
        {
            self.0.pop_front();
        }
        self.0.push_back((k, v));
    }
}

fn candidate(lrc: &str, duration: f64, heading: Option<&str>) -> Option<Candidate> {
    static CREDIT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(作词|作曲|编曲|制作人|监制|词|曲|lyrics by|lyricist|composer|composed by|written by|produced by|producer|arranged by)\s*[:：]").unwrap()
    });
    let mut lines = parse(lrc);
    if let Some(title) = heading {
        let name = plain(title);
        lines.retain(|l| {
            !(CREDIT.is_match(&l.text)
                || !name.is_empty() && l.text.contains(" - ") && plain(&l.text).starts_with(&name))
        });
        if lines.len() < 4 {
            return None;
        }
    }
    if !(1.0..=86400.).contains(&duration) || !lines.iter().any(|l| !l.text.is_empty()) {
        return None;
    }
    Some(Candidate { duration, lines })
}
fn last(c: &Candidate) -> f64 {
    c.lines
        .iter()
        .rev()
        .find(|l| !l.text.is_empty())
        .map_or(0., |l| l.at)
}

const REWORK: &str =
    r"remix|rmx|sped\s*up|speed\s*up|slowed|reverb|nightcore|hardstyle|phonk|bootleg|mashup|ремикс";
static EDIT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"(?i)\b({REWORK})\b")).unwrap());
// Prefer the most common rounded duration and preserve provider order on ties.
fn usual(all: &Matches) -> Option<&Candidate> {
    let good: Vec<_> = all
        .iter()
        .flatten()
        .filter(|c| c.duration >= 30. && last(c) <= c.duration + 1.)
        .collect();
    good.iter().rev().copied().max_by_key(|a| {
        good.iter()
            .filter(|b| b.duration.round() == a.duration.round())
            .count()
    })
}
pub fn usual_length(all: &Matches, title: &str) -> Option<f64> {
    if EDIT.is_match(title) {
        None
    } else {
        usual(all).map(|c| c.duration)
    }
}
pub fn choose(all: &Matches, duration: f64, title: &str) -> Vec<Line> {
    if duration < 1. {
        return vec![];
    }
    let gap = |c: &Candidate| (c.duration - duration).abs();
    for source in all {
        if let Some(found) = source
            .iter()
            .filter(|c| gap(c) <= 4. && last(c) <= duration + 1.)
            .min_by(|a, b| gap(a).total_cmp(&gap(b)))
        {
            return found.lines.clone();
        }
    }
    if EDIT.is_match(title)
        && let Some(c) = usual(all)
    {
        let ratio = duration / c.duration;
        if (0.5..=2.).contains(&ratio) {
            return c
                .lines
                .iter()
                .map(|l| Line {
                    at: l.at * ratio,
                    text: l.text.clone(),
                })
                .collect();
        }
    }
    vec![]
}

fn cleaned(title: &str) -> String {
    static NOISE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(r"(?i)\s*[\(\[][^\)\]]*\b(official|video|audio|lyrics?|visuali[sz]er|remaster(ed)?|hd|hq|4k|mv|feat|ft|prod|edit|mix|version|cover|клип|премьера|{REWORK})\b[^\)\]]*[\)\]]")).unwrap()
    });
    static PIPES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\s*\|[^|]*\|\s*|\s+\|\s.*$").unwrap());
    let cleaned = NOISE.replace_all(title, "").replace(['–', '—'], "-");
    let label = PIPES.replace_all(&cleaned, " ");
    let song = label.as_ref();
    let song = EDIT
        .find(song)
        .map_or(song, |m| &song[..m.start()])
        .trim_end_matches([' ', '-', '+'])
        .trim();
    if song.is_empty() {
        title.into()
    } else {
        song.into()
    }
}
fn plain(s: &str) -> String {
    s.to_lowercase()
        .replace('ё', "е")
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}
fn text(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        s.to_owned()
    } else if v.is_number() {
        v.to_string()
    } else {
        String::new()
    }
}
fn decoded(v: &Value) -> String {
    let data = text(v);
    let compact = data
        .as_bytes()
        .iter()
        .copied()
        .filter(|c| !c.is_ascii_whitespace())
        .collect::<Vec<_>>();
    STANDARD
        .decode(compact)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .unwrap_or_default()
}

fn html_decode(input: &str) -> String {
    static ENTITY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"&(#\d{1,7}|#[xX][\da-fA-F]{1,6}|quot|apos|amp|lt|gt|nbsp);").unwrap()
    });
    ENTITY
        .replace_all(input, |m: &regex::Captures<'_>| {
            let value = match &m[1] {
                "quot" => Some('"'),
                "apos" => Some('\''),
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "nbsp" => Some(' '),
                n if n.starts_with("#x") || n.starts_with("#X") => u32::from_str_radix(&n[2..], 16)
                    .ok()
                    .and_then(char::from_u32),
                n => n[1..].parse().ok().and_then(char::from_u32),
            };
            value.map_or_else(|| m[0].to_owned(), |ch| ch.to_string())
        })
        .into_owned()
}

#[derive(Clone)]
pub struct Request<'a> {
    pub url: &'a str,
    pub referer: &'a str,
    pub jwt: &'a str,
    pub body: Option<String>,
}
pub type Fetch<'a> = dyn Fn(Request<'_>) -> Option<Value> + 'a;
pub fn lookup(key: &Key, source: usize, fetch: &Fetch<'_>) -> Vec<Candidate> {
    if source >= 6 || key.sources & (1 << source) == 0 {
        return vec![];
    }
    static CHANNEL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\s*-\s*Topic$|\s*VEVO$").unwrap());
    let song = cleaned(&key.title);
    let by = CHANNEL.replace(&key.artist, "");
    let mut guesses = vec![];
    if !by.trim().is_empty() {
        guesses.push((song.as_str(), by.trim()));
    }
    if let Some((artist, title)) = song.split_once(" - ") {
        guesses.push((title.trim(), artist.trim()));
    }
    let referer = [
        "",
        "https://www.deezer.com/",
        "https://music.163.com/",
        "https://y.qq.com/",
        "https://www.kugou.com/",
        "",
    ][source];
    let get = |url: &str| {
        fetch(Request {
            url,
            referer,
            jwt: "",
            body: None,
        })
        .unwrap_or_default()
    };
    if source == 0 {
        let mut queries: Vec<_> = guesses
            .iter()
            .map(|(song, by)| format!("track_name={}&artist_name={}", escape(song), escape(by)))
            .collect();
        let q = if song.contains(" - ") {
            song.replace(" - ", " ")
        } else {
            format!("{by} {song}").trim().to_owned()
        };
        queries.push(format!("q={}", escape(&q)));
        for query in queries {
            let v = get(&format!("https://lrclib.net/api/search?{query}"));
            let hits: Vec<_> = v
                .as_array()
                .into_iter()
                .flatten()
                .take(30)
                .filter_map(|item| {
                    candidate(
                        item["syncedLyrics"].as_str()?,
                        item["duration"].as_f64()?,
                        None,
                    )
                })
                .collect();
            if !hits.is_empty() {
                return hits;
            }
        }
        return vec![];
    }
    let (base, list, id, title, secs) = match source {
        1 => (
            "https://api.deezer.com/search?limit=10&q=",
            "/data",
            "id",
            "title",
            "duration",
        ),
        2 => (
            "https://music.163.com/api/cloudsearch/pc?type=1&limit=10&s=",
            "/result/songs",
            "id",
            "name",
            "dt",
        ),
        3 => (
            "https://c.y.qq.com/soso/fcgi-bin/client_search_cp?format=json&p=1&n=10&w=",
            "/data/song/list",
            "songmid",
            "songname",
            "interval",
        ),
        4 => (
            "https://songsearch.kugou.com/song_search_v2?page=1&pagesize=10&platform=WebFilter&format=json&keyword=",
            "/data/lists",
            "FileHash",
            "SongName",
            "Duration",
        ),
        _ => (
            "https://itunes.apple.com/search?entity=song&limit=10&country=ru&term=",
            "/results",
            "trackId",
            "trackName",
            "trackTimeMillis",
        ),
    };
    static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new("<[^>]+>").unwrap());
    let mut token = None;
    for (song, by) in guesses {
        let search = get(&format!("{base}{}", escape(&format!("{by} {song}"))));
        let Some(rows) = search.pointer(list).and_then(Value::as_array) else {
            continue;
        };
        let mut hits = vec![];
        let mut tried = 0;
        let by = plain(by);
        for row in rows.iter().take(10) {
            if tried >= 3 {
                break;
            }
            let name = TAGS.replace_all(&text(&row[title]), "").into_owned();
            if plain(&cleaned(&name)) != plain(song) {
                continue;
            }
            let names = match source {
                1 => vec![text(&row["artist"]["name"])],
                2 | 3 => row[if source == 2 { "ar" } else { "singer" }]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|a| text(&a["name"]))
                    .collect(),
                4 => TAGS
                    .replace_all(&text(&row["SingerName"]), "")
                    .split('、')
                    .map(String::from)
                    .collect(),
                _ => vec![text(&row["artistName"])],
            };
            if by.is_empty()
                || !names
                    .iter()
                    .map(|s| plain(s))
                    .any(|s| !s.is_empty() && (s.contains(&by) || by.contains(&s)))
            {
                continue;
            }
            let id = escape(&text(&row[id]));
            let duration =
                row[secs].as_f64().unwrap_or(0.) / if matches!(source, 2 | 5) { 1000. } else { 1. };
            if id.is_empty() || duration <= 0. {
                continue;
            }
            tried += 1;
            let lrc = match source {
                1 => {
                    let jwt = token.get_or_insert_with(|| {
                        text(&get("https://auth.deezer.com/login/anonymous?jo=p&rto=c&i=c")["jwt"])
                    });
                    if jwt.is_empty() {
                        return vec![];
                    }
                    let body=json!({"operationName":"TrackLyrics","variables":{"trackId":id},
                        "query":"query TrackLyrics($trackId: String!) { track(trackId: $trackId) { lyrics { synchronizedLines { lrcTimestamp line } } } }"}).to_string();
                    let v = fetch(Request {
                        url: "https://pipe.deezer.com/api",
                        referer,
                        jwt,
                        body: Some(body),
                    })
                    .unwrap_or_default();
                    v["data"]["track"]["lyrics"]["synchronizedLines"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|l| text(&l["lrcTimestamp"]) + &text(&l["line"]))
                        .collect::<Vec<_>>()
                        .join("\n")
                }
                2 => text(
                    &get(&format!(
                        "https://music.163.com/api/song/lyric?lv=-1&kv=-1&tv=-1&id={id}"
                    ))["lrc"]["lyric"],
                ),
                3 => html_decode(&decoded(
                    &get(&format!(
                        "https://c.y.qq.com/lyric/fcgi-bin/fcg_query_lyric_new.fcg?format=json&songmid={id}"
                    ))["lyric"],
                )),
                4 => {
                    let v = get(&format!(
                        "https://krcs.kugou.com/search?ver=1&man=yes&client=mobi&hash={id}"
                    ));
                    let first = &v["candidates"][0];
                    if first.is_null() {
                        continue;
                    }
                    decoded(
                        &get(&format!(
                            "https://lyrics.kugou.com/download?ver=1&client=pc&fmt=lrc&charset=utf8&id={}&accesskey={}",
                            escape(&text(&first["id"])),
                            escape(&text(&first["accesskey"]))
                        ))["content"],
                    )
                }
                _ => text(
                    &get(&format!(
                        "https://lyrics.paxsenix.org/apple-music/lyrics?id={id}"
                    ))["lrc"],
                ),
            };
            if let Some(c) = candidate(&lrc, duration, Some(&name)) {
                hits.push(c);
            }
        }
        if !hits.is_empty() {
            return hits;
        }
    }
    vec![]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sorts_multiple_timestamps_and_rejects_invalid_time() {
        let l = parse("[ar:x]\n[00:09.5][00:01]one\n[00:73]invalid\n[00:03]\n[offset:100]");
        assert_eq!(l.len(), 3);
        assert_eq!(index(&l, 0.), None);
        assert_eq!(index(&l, 0.9), Some(0));
        assert_eq!(index(&l, 4.), Some(1));
        assert!(l[1].text.is_empty());
        assert!((fill(&l, 0, 1.9, 12.) - 0.5).abs() < 0.001);
    }
    #[test]
    fn uses_selected_providers_and_caches_by_source() {
        let mut key = Key {
            title: "Test (Official Video)".into(),
            artist: "Demo - Topic".into(),
            sources: 1,
        };
        let mut all = Matches::default();
        all[0] = lookup(&key, 0, &|r| {
            assert!(r.url.ends_with("track_name=Test&artist_name=Demo"));
            Some(json!([{"duration":180,"syncedLyrics":"[00:03]two\n[00:01]one"}]))
        });
        assert_eq!(choose(&all, 181., "Test")[0].text, "one");
        assert_eq!(choose(&all, 90., "Test remix")[1].at, 1.5);
        assert!(choose(&all, 90., "Test").is_empty());
        assert!(lookup(&key, 3, &|_| panic!("disabled")).is_empty());
        let mut cache = Cache::default();
        cache.put(key.clone(), all);
        assert!(cache.get(&key).is_some());
        key.sources = 31;
        assert!(cache.get(&key).is_none());
    }
    #[test]
    fn netease_filters_different_track_and_credits() {
        let k = Key {
            title: "Ёж".into(),
            artist: "Группа".into(),
            sources: 4,
        };
        let found = lookup(&k, 2, &|r| {
            Some(if r.url.contains("cloudsearch") {
                json!({"result":{"songs":[{"name":"еж","id":5,"ar":[{"name":"Группа"}],"dt":145000}]}})
            } else {
                assert!(r.url.ends_with("id=5"));
                json!({"lrc":{"lyric":"[00:01]Composer: Demo\n[00:02]A\n[00:03]B\n[00:04]C\n[00:05]D"}})
            })
        });
        assert_eq!(found[0].lines.len(), 4);
    }

    #[test]
    fn catalogue_duration_needs_a_consensus_and_ignores_impossible_endings() {
        let mut all = Matches::default();
        all[0].push(candidate("[00:01]first", 120., None).unwrap());
        all[1].push(candidate("[00:02]second", 180., None).unwrap());
        all[2].push(candidate("[00:03]third", 180.3, None).unwrap());
        all[3].push(candidate("[02:15]too late", 120., None).unwrap());
        assert_eq!(usual_length(&all, "Song"), Some(180.));
        assert_eq!(usual_length(&all, "Song (sped up)"), None);
        assert!(choose(&all, 10., "Song remix").is_empty());
        assert_eq!(choose(&all, 90., "Song remix")[0].at, 1.);
        assert_eq!(choose(&all, 121., "Song")[0].text, "first");
    }

    #[test]
    fn decodes_four_catalogue_formats_without_network() {
        const SAMPLE: &str = "[00:01]Song - Demo\n[00:02]A\n[00:03]B\n[00:04]C\n[00:05]D";
        for rank in [1, 3, 4, 5] {
            let key = Key {
                title: "Song (Official Video)".into(),
                artist: "DemoVEVO".into(),
                sources: 1 << rank,
            };
            let hits = lookup(&key, rank, &|r| {
                Some(if r.url.ends_with("Demo%20Song") {
                    match rank {
                        1 => {
                            json!({"data":[{"title":"Song","artist":{"name":"Demo"},"duration":120,"id":77}]})
                        }
                        3 => {
                            json!({"data":{"song":{"list":[{"songname":"Song","songmid":"x","singer":[{"name":"Demo"}],"interval":120}]}}})
                        }
                        4 => {
                            json!({"data":{"lists":[{"FileHash":"a","SongName":"<em>Song</em>","SingerName":"Demo、Guest","Duration":120}]}})
                        }
                        5 => {
                            json!({"results":[{"trackId":1,"trackName":"Song","artistName":"Demo","trackTimeMillis":120000}]})
                        }
                        _ => unreachable!(),
                    }
                } else if r.url.starts_with("https://auth.deezer.com/") {
                    json!({"jwt":"demo-token"})
                } else if r.url == "https://pipe.deezer.com/api" {
                    assert_eq!(r.jwt, "demo-token");
                    assert_eq!(r.referer, "https://www.deezer.com/");
                    let body: Value = serde_json::from_str(r.body.as_deref().unwrap()).unwrap();
                    assert_eq!(body["variables"]["trackId"], "77");
                    let rows: Vec<_> = SAMPLE
                        .lines()
                        .map(|s| json!({"lrcTimestamp":&s[..7],"line":&s[7..]}))
                        .collect();
                    json!({"data":{"track":{"lyrics":{"synchronizedLines":rows}}}})
                } else if r.url.contains("songmid=x") {
                    let encoded = STANDARD.encode(SAMPLE.replace("]A", "]&#x41;"));
                    json!({"lyric":format!("{}\r\n{}",&encoded[..8],&encoded[8..])})
                } else if r.url.ends_with("hash=a") {
                    json!({"candidates":[{"id":42,"accesskey":"x+y"}]})
                } else if r.url.ends_with("id=42&accesskey=x%2By") {
                    json!({"content":STANDARD.encode(SAMPLE)})
                } else {
                    assert_eq!(r.url, "https://lyrics.paxsenix.org/apple-music/lyrics?id=1");
                    json!({"lrc":SAMPLE})
                })
            });
            assert_eq!(hits.len(), 1, "{}", PROVIDERS[rank]);
            assert_eq!(hits[0].duration, 120.);
            assert_eq!(hits[0].lines.len(), 4);
            assert_eq!(hits[0].lines[0].text, "A");
            assert_eq!(hits[0].lines[0].at, 2.);
        }
        assert_eq!(
            html_decode("&amp;lt; &apos; &#1040; &#xD800;"),
            "&lt; ' А &#xD800;"
        );
    }
}
