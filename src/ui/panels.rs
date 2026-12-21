use super::*;
use crate::{
    app::{Action::*, Choice, Slider, time, timer_time},
    lyrics::PROVIDERS,
    update::{Stage, VERSION},
    weather::{Issue, temperature},
};

pub(super) const PRESETS: [i32; 5] = [5, 10, 15, 25, 45];
const TEXT_INSET: f32 = 37.;
const CITY_SIZE: f32 = 13.5;

#[cfg(windows)]
impl Renderer {
    pub(crate) fn point_city(
        &mut self,
        query: &mut crate::weather::Query,
        field: Rect,
        x: f32,
        scale: f32,
        extend: bool,
    ) {
        // Hit rectangles have already been fitted and translated by the page transition.
        let fit = field.h / 36.;
        let local = (x - field.x) / fit - TEXT_INSET + self.motion.city_scroll;
        query.point(local, extend, |letter| {
            self.fonts
                .measure(letter, CITY_SIZE, Face::Regular, scale * fit)
        });
    }
}
const COLORS: [u32; 10] = [
    0, WHITE, RED, ORANGE, 0xffd60a, GREEN, BLUE, 0x0a84ff, 0xbf5af2, 0xff375f,
];
const COLOR_NAMES: [&str; 10] = [
    "Из обложки",
    "Белый",
    "Красный",
    "Оранжевый",
    "Жёлтый",
    "Зелёный",
    "Голубой",
    "Синий",
    "Фиолетовый",
    "Розовый",
];

#[derive(Default)]
pub(super) struct Scrubber {
    share: Spring,
    press: Spring,
    held_until: f64,
}
#[derive(Default)]
pub(super) struct Look {
    backdrop: Spring,
    change: Spring,
    scroll: Spring,
}
#[derive(Default)]
pub(super) struct DisplayName {
    current: String,
    previous: String,
    since: f64,
    old_y: f32,
    old_alpha: f32,
}
impl DisplayName {
    fn positions(&self, now: f64) -> [(f32, f32); 2] {
        let age = (now - self.since) as f32;
        let remaining = |time: f32| (1. - age / time).clamp(0., 1.).powi(3);
        [
            (
                -19. + (self.old_y + 19.) * remaining(0.17),
                self.old_alpha * remaining(0.145),
            ),
            (20. * remaining(0.27), 1. - remaining(0.23)),
        ]
    }
    fn draw(
        &mut self,
        c: &mut Canvas<'_>,
        label: &str,
        now: f64,
        snap: bool,
        x: f32,
        y: f32,
    ) -> bool {
        if snap || self.current.is_empty() {
            label.clone_into(&mut self.current);
            self.previous.clear();
            self.since = f64::NEG_INFINITY;
        } else if self.current != label {
            let [old, new] = self.positions(now);
            if new.1 >= old.1 {
                std::mem::swap(&mut self.current, &mut self.previous);
                (self.old_y, self.old_alpha) = new;
            } else {
                (self.old_y, self.old_alpha) = old;
            }
            self.since = now;
            label.clone_into(&mut self.current);
        }
        let alpha = c.alpha;
        c.clip = Some(rect(135., y - 12., x - 135., 24.));
        for ((dy, opacity), text) in self
            .positions(now)
            .into_iter()
            .zip([&self.previous, &self.current])
        {
            if opacity > 0. {
                c.alpha = alpha * opacity;
                c.right(x, y + dy, text, 13., SECOND, x - 135.);
            }
        }
        c.clip = None;
        c.alpha = alpha;
        now - self.since < 0.27
    }
}

impl Ui<'_, '_> {
    fn menu_glyph(&mut self, x: f32, y: f32, code: char, color: u32) {
        let hot = self.hot(rect(9., y - 20., self.w - 18., 40.));
        let mut age = self.m.age;
        if hot {
            if self.m.icon.is_none_or(|(id, _)| id != code) {
                self.m.icon = Some((code, self.a.now));
            }
            self.m.icon_hot = true;
            age = (self.a.now - self.m.icon.unwrap().1) as f32;
        }
        if self.a.reduced_motion {
            age = -1.;
        }
        self.m.active |= (0.0..menu_art::DURATION).contains(&age);
        self.c.menu_icon(x, y, code, 18., color, age);
    }
    pub(super) fn panel(&mut self, view: View) {
        match view {
            View::Menu => self.menu(),
            View::Settings => self.settings(),
            View::Modes => self.modes(),
            View::Lyrics => self.lyrics(),
            View::Look => self.look(),
            View::TimerSet => self.timer_setup(),
            View::Mixer => self.mixer(),
            View::Activities => self.activities(),
            View::Shelf => self.shelf(),
            View::Weather => self.weather(),
            View::Place => self.place(),
            View::Qr => {
                self.header("QR-КОД С ЭКРАНА");
                self.button(
                    rect(16., 46., 121., 39.),
                    "Весь экран",
                    CHIP,
                    WHITE,
                    13.,
                    Qr(false),
                );
                self.button(
                    rect(143., 46., 161., 39.),
                    "Выбрать область",
                    WHITE,
                    0,
                    13.,
                    Qr(true),
                );
            }
            View::Update => self.update(),
            _ => {}
        }
    }
    fn highlight(&mut self, start: f32, step: f32, rows: usize) {
        let hover = self.input.pointer.and_then(|(x, y)| {
            let i = ((y - start) / step).floor();
            (i >= 0. && i < rows as f32 && x >= 8. && x < self.w - 8.).then_some(start + i * step)
        });
        let m = &mut self.m;
        let dt = self.input.dt.unwrap_or_default();
        let alpha = if hover.is_some() { 1. } else { 0. };
        let pressed = self.input.pressed && hover.is_some();
        if let Some(y) = hover {
            if m.hover.value < 0.05 || self.input.dt.is_none() {
                m.hover_y = Spring::at(y);
                m.hover_bottom = Spring::at(y + step);
                m.squish = Spring::at(0.6);
            }
            let down = y > m.hover_y.value;
            let (lead, trail) = ((560., 36.), (230., 26.));
            let (top, bottom) = if down { (trail, lead) } else { (lead, trail) };
            m.active |= m.hover_y.step(y, dt, top.0, top.1)
                | m.hover_bottom.step(y + step, dt, bottom.0, bottom.1);
        }
        let (k, d) = if pressed { (700., 44.) } else { (380., 16.) };
        let target = pressed as u8 as f32;
        if self.input.dt.is_none() {
            m.hover = Spring::at(alpha);
            m.squish = Spring::at(target);
        } else {
            m.active |= m.squish.step(target, dt, k, d);
            m.active |= if hover.is_some() {
                m.hover.step(alpha, dt, 420., 41.)
            } else {
                m.hover.step(alpha, dt, 90., 19.)
            };
        }
        let s = m.squish.value;
        self.c.rounded(
            rect(
                9. + 5. * s,
                m.hover_y.value + 2. * s,
                self.w - 18. - 10. * s,
                m.hover_bottom.value - m.hover_y.value - 4. * s,
            ),
            12.,
            WHITE,
            m.hover.value * (0.12 + 0.09 * s.clamp(0., 1.)),
        );
    }
    fn row(&mut self, y: f32, icon: char, label: &str, detail: &str, action: Action) {
        let hot = self.hit(rect(9., y - 20., self.w - 18., 40.), action);
        let danger = action == Exit;
        let recording = action == Open(View::RecordSet) && self.a.obs.recording;
        let record_color = if self.a.obs.paused { ORANGE } else { RED };
        let ic = if danger {
            RED
        } else if recording {
            record_color
        } else if hot {
            WHITE
        } else {
            SECOND
        };
        self.menu_glyph(30., y, icon, ic);
        let max = if detail.is_empty() {
            self.w - 80.
        } else {
            self.w - 148.
        };
        self.c.text(
            51.,
            y - 0.5,
            label,
            14.,
            if danger { RED } else { WHITE },
            max,
        );
        if !danger {
            let numeric = match action {
                Open(View::TimerBig) => Some((&mut self.m.digits.timer, ORANGE)),
                Open(View::RecordSet) => Some((&mut self.m.digits.record, record_color)),
                Open(View::Shelf) => Some((&mut self.m.digits.shelf, SECOND)),
                Open(View::Weather) => Some((&mut self.m.digits.weather, SECOND)),
                _ => None,
            };
            if let Some((digits, color)) = numeric {
                self.m.active |= digits.draw(
                    self.c,
                    self.a.now,
                    self.w - 44.,
                    y - 0.5,
                    detail,
                    13.,
                    color,
                    98.,
                    1.,
                );
            } else {
                let color = if action == Open(View::Update) && self.a.update.info().is_some() {
                    ORANGE
                } else {
                    SECOND
                };
                self.c.right(self.w - 44., y - 0.5, detail, 13., color, 98.);
            }
            self.c.icon(self.w - 26., y, '\u{e76c}', 11., DIM);
        }
    }
    fn toggle_row(&mut self, y: f32, icon: char, label: &str, flag: Option<Flag>) {
        let a = self.a;
        let on = flag.map_or(a.autostart, |f| a.cfg.on(f));
        let key = flag.map_or("Autostart", Flag::name);
        let hint = flag == Some(Flag::AutoHide);
        let h = if hint { 50. } else { 40. };
        let hot = self.hit(
            rect(9., y - h * 0.5, self.w - 18., h),
            flag.map_or(Autostart, Toggle),
        );
        if hint && hot {
            self.c
                .rounded(rect(10., y - 25., self.w - 20., 50.), 12., CHIP, 1.);
        }
        self.menu_glyph(30., y, icon, if hot { WHITE } else { SECOND });
        self.c.text(
            51.,
            y - if hint { 8. } else { 0.5 },
            label,
            13.6,
            WHITE,
            self.w - 125.,
        );
        if hint {
            self.c.sub(
                51.,
                y + 9.,
                "Для меню потяните полоску вниз",
                11.5,
                DIM,
                self.w - 125.,
            );
        }
        let f = if on { 1. } else { 0. };
        let pos = self.m.switches.entry(key).or_insert_with(|| Spring::at(f));
        if let Some(dt) = self.input.dt {
            self.m.active |= pos.step(f, dt, 500., 36.);
        } else {
            *pos = Spring::at(f);
        }
        let v = pos.value.clamp(0., 1.);
        let x = self.w - 66.;
        self.c
            .rounded(rect(x, y - 11., 45., 22.), 11., mix(0x39393f, GREEN, v), 1.);
        self.c
            .rounded(rect(x + 2. + v * 15., y - 9., 26., 18.), 9., WHITE, 1.);
    }
    fn segments(
        &mut self,
        y: f32,
        icon: char,
        name: &str,
        options: &[&str],
        selected: u32,
        choice: Choice,
    ) {
        self.menu_glyph(30., y, icon, SECOND);
        let mut sizes = [0.; 3];
        for (size, option) in sizes.iter_mut().zip(options) {
            *size = self.c.measure(option, 11.5, Face::Bold) + 15.;
        }
        let w = sizes.iter().sum::<f32>() + 4.;
        let mut x = self.w - w - 18.;
        self.c.text(51., y - 0.5, name, 13.3, WHITE, x - 55.);
        self.c.rounded(rect(x, y - 13., w, 26.), 9., 0x1d1d20, 1.);
        x += 2.;
        for (i, (s, width)) in options.iter().zip(sizes).enumerate() {
            let b = rect(x, y - 11., width, 22.);
            let on = i as u32 == selected;
            let hot = self.hit(b, Choose(choice, i as u32));
            if on || hot {
                self.c
                    .rounded(b, 7., if on { 0x48484c } else { 0x303035 }, 1.);
            }
            self.c.center(
                b.cx(),
                y - 0.3,
                s,
                11.5,
                if on { WHITE } else { SECOND },
                width - 2.,
            );
            x += width;
        }
    }
    fn menu(&mut self) {
        let a = self.a;
        self.c.text(22., 21., "DYNAMIC ISLAND", 11., DIM, 220.);
        self.highlight(36., 40., 9);
        let timer = if a.timer.active() {
            timer_time(a.timer.left(a.now))
        } else {
            String::new()
        };
        let record = if a.obs.recording {
            time(a.recording_time())
        } else {
            String::new()
        };
        let count = if a.cfg.shelf.is_empty() {
            String::new()
        } else {
            a.cfg.shelf.len().to_string()
        };
        let weather = a
            .forecast
            .as_ref()
            .filter(|_| a.cfg.on(Flag::Weather))
            .map_or_else(String::new, |f| temperature(f.now.degrees));
        let entries = [
            (
                '\u{e916}',
                "Таймер",
                timer.as_str(),
                Open(if a.timer.active() {
                    View::TimerBig
                } else {
                    View::TimerSet
                }),
            ),
            (
                '\u{e7c8}',
                "Запись OBS",
                record.as_str(),
                Open(View::RecordSet),
            ),
            ('\u{e8b7}', "Полка", count.as_str(), Open(View::Shelf)),
            (
                a.forecast
                    .as_ref()
                    .filter(|_| a.cfg.on(Flag::Weather))
                    .map_or('\u{e91b}', |f| menu_art::weather_code(f.now)),
                "Погода",
                weather.as_str(),
                Open(View::Weather),
            ),
            ('\u{ed14}', "QR-код с экрана", "", Open(View::Qr)),
            ('\u{e8ea}', "Микшер звука", "", Open(View::Mixer)),
            ('\u{e713}', "Настройки", "", Open(View::Settings)),
            ('\u{e790}', "Оформление", "", Open(View::Look)),
            ('\u{e7e8}', "Закрыть остров", "", Exit),
        ];
        for (i, (icon, label, value, action)) in entries.into_iter().enumerate() {
            self.row(56. + 40. * i as f32, icon, label, value, action);
        }
    }
    fn settings(&mut self) {
        self.header("НАСТРОЙКИ");
        self.highlight(40., 40., 10);
        self.row(60., '\u{e7f4}', "Экран и режимы", "", Open(View::Modes));
        self.row(
            100.,
            '\u{e8fd}',
            "Текст песен",
            if self.a.cfg.on(Flag::Lyrics) {
                "Вкл."
            } else {
                "Выкл."
            },
            Open(View::Lyrics),
        );
        let count = if !self.a.cfg.on(Flag::Activities) {
            "Выкл.".into()
        } else if self.a.cfg.mode == Mode::Game {
            "Пауза".into()
        } else if self.a.activities.is_empty() {
            "Вкл.".into()
        } else {
            self.a.activities.len().to_string()
        };
        self.row(
            140.,
            '\u{e9d9}',
            "Текущие операции",
            &count,
            Open(View::Activities),
        );
        self.toggle_row(180., '\u{e7eb}', "Цветной ободок", Some(Flag::Rim));
        self.toggle_row(
            220.,
            '\u{e995}',
            "Громкость приложения",
            Some(Flag::AppVolume),
        );
        self.toggle_row(260., '\u{e701}', "Уведомления о сети", Some(Flag::Network));
        self.toggle_row(300., '\u{e706}', "Погода", Some(Flag::Weather));
        self.toggle_row(
            340.,
            '\u{e740}',
            "Скрывать на полном экране",
            Some(Flag::HideFullscreen),
        );
        self.toggle_row(380., '\u{e782}', "Запускать с Windows", None);
        let version = match &self.a.update {
            Stage::Available(r) => format!("v{}", r.info.version),
            Stage::Downloading(done, info) => format!("{}%", info.percent(*done)),
            _ => format!("v{VERSION}"),
        };
        self.row(420., '\u{e896}', "Обновление", &version, Open(View::Update));
    }
    fn modes(&mut self) {
        self.header("ЭКРАН И РЕЖИМЫ");
        let id = &self.a.cfg.monitor;
        let name = match id.as_str() {
            "" => "Основной",
            "active" => "Активное окно",
            _ => self
                .a
                .displays
                .iter()
                .find(|d| d.id == *id)
                .map_or("Основной · резерв", |m| m.name.as_str()),
        };
        let monitor = rect(10., 39., self.w - 20., 40.);
        if self.hit(monitor, Monitor) {
            self.c.rounded(monitor, 12., CHIP, 1.);
        }
        self.menu_glyph(30., 59., '\u{e7f4}', SECOND);
        self.c.text(51., 58.5, "Монитор", 13.5, WHITE, 84.);
        self.m.active |= self.m.display.draw(
            self.c,
            name,
            self.a.now,
            self.input.dt.is_none(),
            self.w - 46.,
            58.5,
        );
        self.c.icon(self.w - 26., 59., '\u{e76c}', 11., DIM);
        self.toggle_row(104., '\u{e74a}', "Скрывать за краем", Some(Flag::AutoHide));
        self.c.line(22., 136., self.w - 22., 136., 1., WHITE, 0.14);
        self.c.text(22., 155., "РЕЖИМ РАБОТЫ", 10.5, DIM, 300.);
        for (i, (icon, title, desc)) in [
            ('\u{e9bd}', "Обычный", "Без дополнительных ограничений"),
            (
                '\u{e708}',
                "Игровой",
                "Скрывает уведомления, упрощает эффекты",
            ),
            (
                '\u{e850}',
                "Энергосбережение",
                "До 30 кадров/с, уведомления остаются",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 191. + i as f32 * 50.;
            let b = rect(10., y - 25., self.w - 20., 50.);
            let on = self.a.cfg.mode as usize == i;
            if self.hit(b, Choose(Choice::Mode, i as u32)) {
                self.c.rounded(b, 12., CHIP, 1.);
            }
            self.menu_glyph(30., y, icon, SECOND);
            self.c.text(51., y - 8., title, 13.5, WHITE, self.w - 102.);
            self.c.sub(51., y + 9., desc, 11.5, DIM, self.w - 102.);
            self.c.ring(
                self.w - 31.,
                y,
                8.25,
                0.,
                1.,
                1.5,
                WHITE,
                if on { 1. } else { 0.35 },
            );
            if on {
                self.c.dot(self.w - 31., y, 5., WHITE, 1.);
            }
        }
    }
    fn lyrics(&mut self) {
        self.header("ТЕКСТ ПЕСЕН");
        self.highlight(37., 40., 3);
        self.toggle_row(57., '\u{e8fd}', "Показывать текст", Some(Flag::Lyrics));
        self.toggle_row(97., '\u{e945}', "Эффекты строк", Some(Flag::LyricEffects));
        self.toggle_row(
            137.,
            '\u{e8ab}',
            "Буквы расступаются",
            Some(Flag::LyricParting),
        );
        let cfg = &self.a.cfg;
        let p = if cfg.on(Flag::PointerLyric) {
            1 + cfg.pointer_shape
        } else {
            0
        };
        self.segments(
            177.,
            '\u{e7c9}',
            "У курсора",
            &["Выкл", "Столбик", "Строка"],
            p,
            Choice::Pointer,
        );
        self.c.text(22., 210., "ИСТОЧНИКИ", 10.5, DIM, 240.);
        for (i, name) in PROVIDERS.into_iter().enumerate() {
            let on = cfg.sources & (1 << i) != 0;
            self.button(
                rect(
                    18. + (i % 3) as f32 * 107.,
                    226. + (i / 3) as f32 * 34.,
                    101.,
                    29.,
                ),
                name,
                if on { 0x283d4b } else { CHIP },
                if on { 0x8ddfff } else { DIM },
                12.,
                Provider(i as u32),
            );
        }
    }
    fn slider(&mut self, b: Rect, value: f32, kind: Slider, col: u32) {
        self.hit(b, Slide(kind));
        let s = self.m.sliders.entry(kind).or_insert_with(|| Scrubber {
            share: Spring::at(value),
            ..Default::default()
        });
        if let Some(dt) = self.input.dt {
            if self.input.slider == Some(kind) {
                s.held_until = self.a.now + 0.14;
            }
            let held = self.a.now < s.held_until;
            self.m.active |= s.share.step(value, dt, 520., 30.);
            self.m.active |= if held {
                s.press.step(1., dt, 900., 38.)
            } else {
                s.press.step(0., dt, 420., 17.)
            };
            self.m.active |= held;
        } else {
            s.share = Spring::at(value);
            s.press = Spring::default();
        }
        let travel = b.w - 22.;
        let x = b.x + 11. + s.share.value.clamp(0., 1.) * travel;
        let y = b.cy();
        let stretch = (s.share.speed.abs() * travel / 420.).min(1.);
        let press = s.press.value.max(0.);
        let w = 22. * (1. + 0.2 * press) * (1. + 0.32 * stretch);
        let h = 14. * (1. + 0.32 * press) * (1. - 0.1 * stretch);
        self.c
            .rounded(rect(b.x + 8.5, y - 2.5, travel + 5., 5.), 2.5, WHITE, 0.14);
        self.c
            .rounded(rect(b.x + 8.5, y - 2.5, x - b.x - 6., 5.), 2.5, col, 0.9);
        for layer in 1..=3 {
            let spread = layer as f32 * (0.6 + 1.5 * press);
            self.c.rounded(
                rect(
                    x - w * 0.5 - spread,
                    y - h * 0.5 + 0.6 + press - spread,
                    w + 2. * spread,
                    h + 2. * spread,
                ),
                h / 2. + spread,
                0,
                0.1 + 0.05 * press,
            );
        }
        let knob = rect(x - w * 0.5, y - h * 0.5, w, h);
        if press > 0.01 {
            self.c.rounded(knob, h * 0.5, WHITE, 0.46 * press);
            self.c.rounded(
                rect(knob.x + 0.8, knob.y + 0.8, w - 1.6, h - 1.6),
                h * 0.5 - 0.8,
                0,
                0.85 * press,
            );
            let lens = 5. * (1. + 0.22 * press) * 1.08;
            self.c.rounded(
                rect(knob.x + 1., y - lens / 2., w - 2., lens),
                lens / 2.,
                WHITE,
                0.14 * press,
            );
            self.c.rounded(
                rect(knob.x + 1., y - lens / 2., w * 0.5 + 2., lens),
                lens / 2.,
                col,
                0.9 * press,
            );
        }
        self.c.rounded(knob, h * 0.5, WHITE, 1. - 0.9 * press);
    }
    fn preview_row(
        &mut self,
        y: f32,
        icon: char,
        title: &str,
        choice: Choice,
        labels: &[&str],
        selected: u32,
        fraction: f32,
    ) {
        let b = rect(9., y - 20., self.w - 18., 40.);
        if self.hit(b, Preview(choice)) {
            self.c.rounded(b, 12., WHITE, 0.11);
        }
        self.menu_glyph(30., y, icon, SECOND);
        self.c.text(51., y, title, 13.5, WHITE, 120.);
        let detail = match (choice, selected) {
            (Choice::Change, 1) => "Волна по буквам",
            (Choice::Change, 2) => "Барабан по словам",
            (Choice::Backdrop, 3) => "Матрица и звёзды",
            _ => labels[selected as usize],
        };
        self.c
            .right(self.w - 42., y, detail, 12.5, DIM, self.w - 203.);
        let angle = fraction * std::f32::consts::FRAC_PI_2;
        let (s, co) = angle.sin_cos();
        let x = self.w - 26.;
        for sign in [-1., 1.] {
            self.c.line(
                x + 2. * co,
                y + 2. * s,
                x - 2. * co - sign * 4. * s,
                y - 2. * s + sign * 4. * co,
                1.6,
                DIM,
                1.,
            );
        }
        if fraction < 0.12 {
            return;
        }
        let old = self.c.alpha;
        self.c.alpha *= fraction;
        let pitch = (self.w - 34.) / labels.len() as f32;
        for (i, label) in labels.iter().enumerate() {
            let tile = rect(19. + pitch * i as f32, y + 22., pitch - 4., 62. * fraction);
            let action = Choose(choice, i as u32);
            let hot = fraction > 0.85 && self.a.preview == Some(choice) && self.hit(tile, action);
            let active = selected == i as u32;
            self.c.rounded(
                tile,
                12.,
                if active {
                    WHITE
                } else if hot {
                    0x76767d
                } else {
                    0x39393e
                },
                1.,
            );
            self.c.rounded(
                rect(tile.x + 1.4, tile.y + 1.4, tile.w - 2.8, tile.h - 2.8),
                10.6,
                if hot { 0x27272a } else { 0x141416 },
                1.,
            );
            if fraction > 0.75 {
                let picture = rect(tile.x + 4., tile.y + 3., tile.w - 8., tile.h - 23.);
                if choice == Choice::Backdrop {
                    backdrop::preview(self.c, self.a, picture, i as u32);
                } else {
                    compact::preview(
                        self.c,
                        picture,
                        i as u32,
                        if self.a.reduced_motion {
                            1.
                        } else {
                            self.a.now as f32
                        },
                    );
                }
                self.c.center(
                    tile.cx(),
                    tile.y + tile.h - 12.,
                    label,
                    11.,
                    if active { WHITE } else { SECOND },
                    tile.w - 4.,
                );
            }
        }
        self.c.alpha = old;
    }
    fn look(&mut self) {
        let cfg = &self.a.cfg;
        let mut advance = |spring: &mut Spring, target: f32| {
            if let Some(dt) = self.input.dt {
                self.m.active |= spring.step(target, dt, 260., 30.);
            } else {
                *spring = Spring::at(target);
            }
            spring.value.max(0.)
        };
        let bg = advance(
            &mut self.m.look.backdrop,
            (self.a.preview == Some(Choice::Backdrop)) as u8 as f32,
        )
        .min(1.);
        let change = advance(
            &mut self.m.look.change,
            (self.a.preview == Some(Choice::Change)) as u8 as f32,
        )
        .min(1. - bg);
        let extra = 72. * (bg + change);
        let scroll = advance(&mut self.m.look.scroll, (self.a.scroll as f32).min(extra)).min(extra);
        self.header("ОФОРМЛЕНИЕ");
        let saved = self.c.alpha;
        for (i, (ic, name, val, lbl, kind)) in [
            (
                '\u{e799}',
                "Размер",
                (cfg.scale as f32 - 85.) / 45.,
                format!("{}%", cfg.scale),
                Slider::Scale,
            ),
            (
                '\u{e74a}',
                "Отступ от края",
                cfg.gap as f32 / 24.,
                format!("{} px", cfg.gap),
                Slider::Gap,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 62. + 40. * i as f32 - scroll;
            if y < 51. {
                continue;
            }
            self.c.alpha = saved * ((y - 51.) / 10.).clamp(0., 1.);
            self.menu_glyph(30., y, ic, SECOND);
            self.c.text(51., y - 0.5, name, 13.5, WHITE, 121.);
            self.slider(rect(178., y - 16., 96., 32.), val, kind, WHITE);
            self.c.right(self.w - 19., y - 0.5, &lbl, 13., SECOND, 58.);
        }
        self.c.alpha = saved;
        self.toggle_row(142. - scroll, '\u{e945}', "Стекло", Some(Flag::Glass));
        self.toggle_row(182. - scroll, '\u{ed15}', "Кот Бас", Some(Flag::Bass));
        self.segments(
            222. - scroll,
            '\u{e9e9}',
            "Эквалайзер",
            &["Полоски", "Матрица"],
            cfg.on(Flag::Dots) as u32,
            Choice::Dots,
        );
        self.segments(
            262. - scroll,
            '\u{e8ec}',
            "Полоса трека",
            &["Сплошная", "По строкам"],
            cfg.on(Flag::LineBar) as u32,
            Choice::LineBar,
        );
        self.segments(
            302. - scroll,
            '\u{e962}',
            "Под курсором",
            &["Лупа", "Строка", "Волна"],
            cfg.seek_hover,
            Choice::SeekHover,
        );
        self.preview_row(
            342. - scroll,
            '\u{e734}',
            "Фон плеера",
            Choice::Backdrop,
            &["Свечение", "Матрица", "Звёзды", "Вместе"],
            cfg.backdrop,
            bg,
        );
        self.preview_row(
            382. + 72. * bg - scroll,
            '\u{e8a5}',
            "Смена строки",
            Choice::Change,
            &["Плавно", "Волна", "Барабан"],
            cfg.lyric_change,
            change,
        );
        let y = 422. + extra - scroll;
        if y > self.h - 20. {
            return;
        }
        self.menu_glyph(30., y, '\u{e2b1}', SECOND);
        self.c.text(51., y, "Акцентный цвет", 13.5, WHITE, 170.);
        let current = COLORS.iter().position(|v| *v == cfg.accent).unwrap_or(0);
        self.c
            .right(self.w - 20., y, COLOR_NAMES[current], 13., SECOND, 130.);
        if y + 49. > self.h {
            return;
        }
        for (i, col) in COLORS.into_iter().enumerate() {
            let x = 32. + i as f32 * (self.w - 64.) / 9.;
            let hot = self.hit(
                rect(x - 15., y + 18., 30., 31.),
                Choose(Choice::Accent, col),
            );
            if i == current || hot {
                self.c.ring(
                    x,
                    y + 34.,
                    11.,
                    0.,
                    1.,
                    1.5,
                    WHITE,
                    if i == current { 1. } else { 0.45 },
                );
            }
            if i == 0 {
                for j in 0..7 {
                    self.c.ring(
                        x,
                        y + 34.,
                        4.2,
                        j as f32 / 7.,
                        1. / 7.,
                        6.5,
                        COLORS[2 + j],
                        1.,
                    );
                }
            } else {
                self.c.dot(x, y + 34., 7.5, col, 1.);
            }
        }
    }
    fn timer_button(&mut self, i: usize, area: Rect, action: Action, base: f32) -> f32 {
        let hot = self.hit(area, action);
        let pressed = hot && self.input.pressed;
        let spring = &mut self.m.timer_buttons[i];
        if let Some(dt) = self.input.dt {
            self.m.active |= if pressed {
                spring.step(0.91, dt, 1900., 70.)
            } else {
                spring.step(1., dt, 500., 25.)
            };
        }
        let scale = spring.value;
        let (w, h, r) = if i < 2 {
            (34., 34., 17.)
        } else {
            (area.w, area.h, 10.)
        };
        let b = rect(
            area.cx() - w * scale * 0.5,
            area.cy() - h * scale * 0.5,
            w * scale,
            h * scale,
        );
        self.c.rounded(
            b,
            r * scale,
            WHITE,
            base + if pressed {
                0.13
            } else if hot {
                0.06
            } else {
                0.
            },
        );
        scale
    }
    fn timer_setup(&mut self) {
        self.c.text(22., 21., "ТАЙМЕР", 11., DIM, 200.);
        for (i, x) in [36., self.w - 36.].into_iter().enumerate() {
            let s = self.timer_button(
                i,
                rect(x - 22., 37., 44., 44.),
                Minutes(if i == 0 { -1 } else { 1 }),
                0.12,
            );
            self.c
                .line(x - 6.5 * s, 59., x + 6.5 * s, 59., 2. * s, WHITE, 1.);
            if i > 0 {
                self.c
                    .line(x, 59. - 6.5 * s, x, 59. + 6.5 * s, 2. * s, WHITE, 1.);
            }
        }
        self.m.active |=
            self.m
                .digits
                .setup
                .setup(self.c, self.a.now, self.w * 0.5, self.a.minutes);
        for (i, n) in PRESETS.into_iter().enumerate() {
            let on = (n == self.a.minutes) as u8 as f32;
            let p = &mut self.m.presets[i];
            if let Some(dt) = self.input.dt {
                self.m.active |= p.step(on, dt, 720., 48.);
            }
            let base = 0.11 + 0.15 * p.value;
            let b = rect(16. + i as f32 * 64.8, 91., 58.8, 30.);
            let scale = self.timer_button(i + 2, b, Preset(n), base);
            self.c.center(
                b.cx(),
                b.cy() - 0.5,
                &format!("{n} мин"),
                12. * scale,
                WHITE,
                b.w - 4.,
            );
        }
        self.button(
            rect(16., 131., self.w - 32., 36.),
            "Запустить",
            ORANGE,
            0,
            13.5,
            Start,
        );
    }
    fn mixer(&mut self) {
        use crate::app::{MIXER_ROWS, SYSTEM_SOUNDS};
        use unicode_segmentation::UnicodeSegmentation;
        self.header("МИКШЕР ЗВУКА");
        let audio = &self.a.audio;
        if audio.device_id.is_empty() && audio.master.label.is_empty() && audio.apps.is_empty() {
            self.c.center(
                self.w * 0.5,
                70.,
                "Нет устройства вывода",
                13.,
                DIM,
                self.w - 36.,
            );
            return;
        }
        self.m
            .sliders
            .retain(|kind, _| matches!(kind,Slider::Volume(id) if audio.channel(*id).is_some()));
        self.highlight(46., 42., 1 + audio.apps.len().min(MIXER_ROWS));
        for (i, ch) in std::iter::once(&audio.master)
            .chain(audio.apps.iter().skip(self.a.scroll).take(MIXER_ROWS))
            .enumerate()
        {
            let y = 67. + i as f32 * 42.;
            let tint = if ch.muted { 0xff807a } else { WHITE };
            let hot = self.hit(rect(14., y - 19., 36., 38.), Mute(ch.id));
            if hot {
                self.c.dot(32., y, 15., WHITE, 0.12);
            }
            if i == 0 {
                let icon = if ch.muted || ch.level < 0.005 {
                    '\u{e74f}'
                } else if ch.level < 0.5 {
                    '\u{e993}'
                } else {
                    '\u{e995}'
                };
                self.c.icon(32., y, icon, 19., tint);
            } else if ch.id == SYSTEM_SOUNDS {
                self.c.icon(32., y, '\u{e782}', 18., tint);
            } else if ch.id == std::process::id() {
                self.c.menu_icon(32., y, '\u{e7eb}', 19., tint, -1.);
            } else if let Some((name, img)) = self.assets.icons.get(&ch.id)
                && name == &ch.label
            {
                self.c.picture(img, rect(22., y - 10., 20., 20.), 0., 1.);
            } else if let Some(first) = ch.label.graphemes(true).next() {
                self.c.center(32., y, &first.to_uppercase(), 14., tint, 30.);
            }
            let label = if i == 0 {
                "Общая громкость"
            } else {
                &ch.label
            };
            self.c.text(50., y - 0.5, label, 13., tint, self.w - 274.);
            self.slider(
                rect(self.w - 205., y - 12., 124., 24.),
                ch.level,
                Slider::Volume(ch.id),
                if ch.muted { MUTED } else { WHITE },
            );
            if i != 0 && ch.muted {
                self.c.icon(self.w - 59., y, '\u{e74f}', 13., tint);
            }
            self.c.right(
                self.w - 18.,
                y - 0.5,
                &format!("{}%", (ch.level * 100.).round()),
                12.,
                tint,
                35.,
            );
        }
        if audio.apps.is_empty() {
            self.c.center(
                self.w * 0.5,
                109.,
                "Запустите звук в приложении",
                13.,
                DIM,
                self.w - 36.,
            );
        }
    }
    fn activities(&mut self) {
        self.header("ТЕКУЩИЕ ОПЕРАЦИИ");
        self.toggle_row(
            60.,
            '\u{e9d9}',
            "Показывать операции",
            Some(Flag::Activities),
        );
        if self.a.activities.is_empty() {
            let text = if !self.a.cfg.on(Flag::Activities) {
                "Копирование, распаковка и загрузки"
            } else if self.a.cfg.mode == Mode::Game {
                "Приостановлено в игровом режиме"
            } else {
                "Сейчас нет активных операций"
            };
            self.c
                .center(self.w * 0.5, 115., text, 13., DIM, self.w - 34.);
        }
        for (i, task) in self
            .a
            .activities
            .iter()
            .skip(self.a.scroll)
            .take(crate::app::ACTIVITY_ROWS)
            .enumerate()
        {
            let y = 109. + 54. * i as f32;
            media_spot::activity(self.c, task, 33., y, 22., self.a);
            self.c
                .text(58., y - 8., &task.name, 13.5, WHITE, self.w - 158.);
            self.c
                .sub(58., y + 9., &task.detail, 12., DIM, self.w - 158.);
            self.c.right(self.w - 22., y, &task.amount, 14., GREEN, 82.);
        }
    }
    fn weather(&mut self) {
        self.header("ПОГОДА");
        let a = self.a;
        let on = a.cfg.on(Flag::Weather);
        if let Some(report) = &a.forecast
            && on
        {
            let now = report.now;
            self.m.active |= self.m.age < menu_art::DURATION && !self.a.reduced_motion;
            self.c.weather_icon(41., 72., now, 38., self.m.age);
            self.m.active |= self.m.digits.weather.draw(
                self.c,
                a.now,
                70.,
                70.,
                &temperature(now.degrees),
                40.,
                WHITE,
                105.,
                0.,
            );
            self.c
                .right(self.w - 22., 55., now.sky.label(), 13.5, WHITE, 144.);
            self.c.label(
                self.w - 22.,
                74.,
                &format!("Ощущается как {}", temperature(report.feels)),
                12.,
                Face::Regular,
                DIM,
                144.,
                1.,
            );
            self.c.label(
                self.w - 22.,
                91.,
                &format!("Ветер {} м/с", report.wind),
                12.,
                Face::Regular,
                DIM,
                144.,
                1.,
            );
            for (i, h) in report.hours.iter().enumerate() {
                let x = 47. + i as f32 * 61.5;
                self.c
                    .center(x, 122., &format!("{:02}:00", h.at), 11., DIM, 57.);
                self.c
                    .menu_icon(x, 145., menu_art::weather_code(*h), 18., WHITE, self.m.age);
                self.c
                    .center(x, 169., &temperature(h.degrees), 13., WHITE, 54.);
            }
        } else {
            let (title, lines, label) = if !on {
                (
                    "Погода выключена",
                    ["Остров не узнаёт, где вы, и ничего", "не запрашивает"],
                    "Включить",
                )
            } else {
                match a.weather_issue {
                    Some(Issue::NoLocation) => (
                        "Нет доступа к месту",
                        [
                            "Включите в Windows доступ к расположению",
                            "для классических приложений или выберите город",
                        ],
                        "Открыть параметры",
                    ),
                    Some(Issue::Unavailable) => (
                        "Не получилось",
                        ["Остров попробует ещё раз сам", ""],
                        "Попробовать сейчас",
                    ),
                    None => ("Узнаю погоду…", ["", ""], ""),
                }
            };
            self.c.text(22., 59., title, 21., WHITE, self.w - 44.);
            if !label.is_empty() {
                for (i, line) in lines.iter().enumerate() {
                    self.c
                        .sub(22., 84. + i as f32 * 17., line, 12., DIM, self.w - 44.);
                }
                self.button(
                    rect(14., self.h - 100., self.w - 28., 36.),
                    label,
                    CHIP,
                    WHITE,
                    13.5,
                    if on {
                        RefreshWeather
                    } else {
                        Toggle(Flag::Weather)
                    },
                );
            }
        }
        let y = self.h - 34.;
        let b = rect(15., y - 19., self.w - 30., 38.);
        if self.hit(b, Open(View::Place)) {
            self.c.rounded(b, 12., CHIP, 1.);
        }
        self.menu_glyph(30., y, '\u{e718}', DIM);
        self.c.text(51., y, "Место", 13., WHITE, 70.);
        self.c.right(
            self.w - 46.,
            y,
            a.cfg.place.as_ref().map_or("Автоматически", |p| &p.name),
            13.,
            SECOND,
            183.,
        );
        self.c.icon(self.w - 28., y, '\u{e76c}', 10., DIM);
    }
    fn place(&mut self) {
        self.header("МЕСТО");
        let a = self.a;
        let automatic = rect(10., 39., self.w - 20., 40.);
        if self.hit(automatic, SetPlace(None)) {
            self.c.rounded(automatic, 12., CHIP, 1.);
        }
        self.menu_glyph(30., 59., '\u{e707}', SECOND);
        self.c.text(
            51.,
            58.5,
            "Определять автоматически",
            13.5,
            WHITE,
            self.w - 100.,
        );
        if a.cfg.place.is_none() {
            self.c.icon(self.w - 29., 59., '\u{e73e}', 14., WHITE);
        }
        let b = rect(12., 85., self.w - 24., 36.);
        self.hit(b, Search);
        self.c.rounded(b, 12., CHIP, 1.);
        self.menu_glyph(32., 103., '\u{e721}', SECOND);
        let query = &a.search;
        let text = query.text();
        let width = b.w - TEXT_INSET - 13.;
        let measure =
            |c: &mut Canvas<'_>, pos: usize| c.measure(&text[..pos], CITY_SIZE, Face::Regular);
        let caret = measure(self.c, query.caret());
        let origin = b.x + TEXT_INSET;
        let scroll = &mut self.m.city_scroll;
        *scroll = scroll.clamp((caret - width + 2.).max(0.), caret);
        if *scroll > 0. {
            *scroll = scroll.min((measure(self.c, text.len()) - width + 2.).max(0.));
        }
        let x = origin - *scroll;
        self.c.clip = Some(rect(origin - 1., 89., width + 1., 28.));
        if text.is_empty() {
            self.c.sub(x, 102.5, "Найти город", CITY_SIZE, DIM, width);
        } else {
            let sel = query.selection();
            if !sel.is_empty() {
                let left = (x + measure(self.c, sel.start)).max(origin);
                let right = (x + measure(self.c, sel.end)).min(origin + width);
                self.c
                    .rounded(rect(left, 94., right - left, 18.), 1., BLUE, 0.40);
            }
            self.c.sub(x, 102.5, text, CITY_SIZE, WHITE, f32::MAX);
        }
        if query.selection().is_empty() && ((a.now * 2.) as u32).is_multiple_of(2) {
            self.c.line(x + caret, 95., x + caret, 111., 1.3, WHITE, 1.);
        }
        self.c.clip = None;
        let cities = a.cities();
        if cities.is_empty() && !a.search_info.is_empty() {
            self.c
                .sub(24., 137., &a.search_info, 12., DIM, self.w - 48.);
        }
        for (i, p) in cities.iter().take(5).enumerate() {
            let y = 145. + i as f32 * 40.;
            let b = rect(10., y - 20., self.w - 20., 40.);
            if self.hit(b, SetPlace(Some(i))) {
                self.c.rounded(b, 12., CHIP, 1.);
            }
            let chosen = a.cfg.place.as_ref() == Some(p);
            let max = self.w - if chosen { 68. } else { 44. };
            let name = self.c.measure(&p.name, 13.5, Face::Bold).min(max);
            self.c.text(22., y, &p.name, 13.5, WHITE, max);
            if name + 18. < max {
                self.c
                    .sub(30. + name, y + 0.5, &p.region, 12., DIM, max - name - 8.);
            }
            if chosen {
                self.c.icon(self.w - 29., y, '\u{e73e}', 14., WHITE);
            }
        }
    }
}
