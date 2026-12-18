use super::*;
use crate::{
    app::{Action::*, Choice, Slider, time, timer_time},
    lyrics::PROVIDERS,
    update::{Stage, VERSION},
    weather::{Hour, Sky},
};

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

impl Ui<'_, '_> {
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
        if let Some(y) = hover {
            if m.hover.value < 0.01 || self.input.dt.is_none() {
                m.hover_y = Spring::at(y);
            }
            m.active |= m.hover_y.step(y, dt, 480., 37.);
        }
        if self.input.dt.is_none() {
            m.hover = Spring::at(alpha);
        }
        m.active |= m.hover.step(alpha, dt, 450., 37.);
        self.c.rounded(
            rect(9., m.hover_y.value + 0.5, self.w - 18., step - 1.),
            12.,
            WHITE,
            m.hover.value * if self.input.pressed { 0.19 } else { 0.115 },
        );
    }
    fn row(&mut self, y: f32, icon: char, label: &str, detail: &str, action: Action) {
        let hot = self.hit(rect(9., y - 20., self.w - 18., 40.), action);
        let danger = action == Exit;
        let ic = if danger {
            RED
        } else if hot {
            WHITE
        } else {
            SECOND
        };
        let size = if hot && !self.a.reduced_motion {
            17.
        } else {
            15.
        };
        let d = if self.a.reduced_motion {
            0.
        } else {
            ((0.24 + y * 0.00032 - self.m.age) * 4.)
                .clamp(0., 1.)
                .powi(2)
                * 12.
        };
        self.c.icon(30. + d, y, icon, size, ic);
        let max = if detail.is_empty() {
            self.w - 80.
        } else {
            self.w - 148.
        };
        self.c.text(
            51. + d,
            y - 0.5,
            label,
            14.,
            if danger { RED } else { WHITE },
            max,
        );
        if !danger {
            self.c.right(
                self.w - 44.,
                y - 0.5,
                detail,
                13.,
                if label == "Таймер" {
                    ORANGE
                } else if label == "Запись OBS" {
                    RED
                } else {
                    SECOND
                },
                98.,
            );
            self.c.icon(self.w - 26., y, '\u{e76c}', 11., DIM);
        }
    }
    fn toggle_row(&mut self, y: f32, icon: char, label: &str, flag: Option<Flag>) {
        let a = self.a;
        let on = flag.map_or(a.autostart, |f| a.cfg.on(f));
        let key = flag.map_or("Autostart", Flag::name);
        let hot = self.hit(
            rect(9., y - 20., self.w - 18., 40.),
            flag.map_or(Autostart, Toggle),
        );
        self.c
            .icon(30., y, icon, 15., if hot { WHITE } else { SECOND });
        self.c.text(51., y - 0.5, label, 13.6, WHITE, self.w - 125.);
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
        self.c.icon(30., y, icon, 15., SECOND);
        let sizes: Vec<_> = options
            .iter()
            .map(|s| self.c.measure(s, 11.5, Face::Bold) + 15.)
            .collect();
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
            .map_or(String::new(), |f| format!("{}°", f.now.degrees));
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
            ('\u{e91b}', "Погода", weather.as_str(), Open(View::Weather)),
            ('\u{e8ea}', "Микшер звука", "", Open(View::Mixer)),
            ('\u{ed14}', "QR-код с экрана", "", Open(View::Qr)),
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
        let count = if self.a.cfg.on(Flag::Activities) {
            self.a.activities.len().to_string()
        } else {
            "Выкл.".into()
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
            Stage::Available(r) => r.version.clone(),
            _ => format!("v{VERSION}"),
        };
        self.row(420., '\u{e896}', "Обновление", &version, Open(View::Update));
    }
    fn modes(&mut self) {
        self.header("ЭКРАН И РЕЖИМЫ");
        self.c
            .text(23., 55., "ПОКАЗЫВАТЬ НА ЭКРАНЕ", 10.5, DIM, 300.);
        let id = &self.a.cfg.monitor;
        let name = match id.as_str() {
            "" => "Основной",
            "active" => "Активное окно",
            _ => self
                .a
                .displays
                .iter()
                .find(|d| d.id == *id)
                .map_or("Основной", |m| m.name.as_str()),
        };
        self.c
            .rounded(rect(17., 70., self.w - 34., 36.), 12., CHIP, 1.);
        self.icon_button(
            rect(18., 70., 38., 36.),
            '\u{e76b}',
            13.,
            WHITE,
            Monitor(-1),
        );
        self.icon_button(
            rect(self.w - 56., 70., 38., 36.),
            '\u{e76c}',
            13.,
            WHITE,
            Monitor(1),
        );
        self.c
            .center(self.w * 0.5, 87., name, 14., WHITE, self.w - 122.);
        self.toggle_row(131., '\u{e74a}', "Скрывать за краем", Some(Flag::AutoHide));
        self.c.text(23., 163., "РЕЖИМ", 10.5, DIM, 200.);
        let choices = [
            ('\u{e8a5}', "Обычный", "Все эффекты и уведомления"),
            ('\u{e7fc}', "Игровой", "Только важные уведомления"),
            (
                '\u{e7e7}',
                "Энергосбережение",
                "Меньше анимаций и фоновая нагрузка ниже",
            ),
        ];
        for (i, (ic, title, desc)) in choices.into_iter().enumerate() {
            let y = 194. + i as f32 * 46.;
            let b = rect(10., y - 22., self.w - 20., 44.);
            let on = self.a.cfg.mode as usize == i;
            if self.hit(b, Choose(Choice::Mode, i as u32)) {
                self.c.rounded(b, 12., CHIP, 1.);
            }
            self.c.icon(30., y, ic, 16., if on { BLUE } else { DIM });
            self.c.text(51., y - 8., title, 13.5, WHITE, 260.);
            self.c.sub(51., y + 8., desc, 11.5, SECOND, 270.);
            if on {
                self.c.icon(self.w - 30., y, '\u{e73e}', 16., BLUE);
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
        let hot = self.hit(b, Slide(kind));
        let h = if hot { 7. } else { 5. };
        let x = b.x + value.clamp(0., 1.) * b.w;
        self.c
            .rounded(rect(b.x, b.cy() - h * 0.5, b.w, h), h * 0.5, 0x303035, 1.);
        self.c
            .rounded(rect(b.x, b.cy() - h * 0.5, x - b.x, h), h * 0.5, col, 1.);
        self.c
            .rounded(rect(x - 7., b.cy() - 6., 14., 12.), 6., WHITE, 1.);
    }
    fn look(&mut self) {
        self.header("ОФОРМЛЕНИЕ");
        let cfg = &self.a.cfg;
        for (i, (ic, name, val, lbl, kind)) in [
            (
                '\u{e740}',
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
            let y = 56. + 40. * i as f32;
            self.c.icon(30., y, ic, 15., SECOND);
            self.c.text(51., y - 0.5, name, 13.5, WHITE, 121.);
            self.slider(rect(184., y - 16., 96., 32.), val, kind, WHITE);
            self.c.right(self.w - 19., y - 0.5, &lbl, 13., SECOND, 58.);
        }
        self.toggle_row(136., '\u{e945}', "Стекло", Some(Flag::Glass));
        self.toggle_row(176., '\u{ed15}', "Кот Бас", Some(Flag::Bass));
        self.segments(
            216.,
            '\u{e9d9}',
            "Эквалайзер",
            &["Полоски", "Матрица"],
            cfg.on(Flag::Dots) as u32,
            Choice::Dots,
        );
        self.segments(
            256.,
            '\u{e8ec}',
            "Полоса трека",
            &["Сплошная", "По строкам"],
            cfg.on(Flag::LineBar) as u32,
            Choice::LineBar,
        );
        self.segments(
            296.,
            '\u{e7c9}',
            "Под курсором",
            &["Лупа", "Строка", "Волна"],
            cfg.seek_hover,
            Choice::SeekHover,
        );
        self.row(
            336.,
            '\u{e945}',
            "Фон плеера",
            ["Свечение", "Матрица", "Звёзды", "Вместе"][cfg.backdrop as usize],
            Choose(Choice::Backdrop, (cfg.backdrop + 1) % 4),
        );
        self.row(
            376.,
            '\u{e8fd}',
            "Смена строки",
            ["Плавно", "Волна", "Барабан"][cfg.lyric_change as usize],
            Choose(Choice::Change, (cfg.lyric_change + 1) % 3),
        );
        self.c.icon(30., 410., '\u{e790}', 15., SECOND);
        self.c.text(51., 410., "Акцентный цвет", 13.5, WHITE, 170.);
        let current = COLORS.iter().position(|v| *v == cfg.accent).unwrap_or(0);
        self.c
            .right(self.w - 20., 410., COLOR_NAMES[current], 13., SECOND, 130.);
        for (i, col) in COLORS.into_iter().enumerate() {
            let x = 32. + i as f32 * (self.w - 64.) / 9.;
            let hot = self.hit(rect(x - 15., 420., 30., 31.), Choose(Choice::Accent, col));
            if i == current || hot {
                self.c.ring(
                    x,
                    437.,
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
                    self.c
                        .ring(x, 437., 4.2, j as f32 / 7., 1. / 7., 6.5, COLORS[2 + j], 1.);
                }
            } else {
                self.c.dot(x, 437., 7.5, col, 1.);
            }
        }
    }
    fn timer_setup(&mut self) {
        self.header("ТАЙМЕР");
        self.icon_button(
            rect(18., 40., 44., 44.),
            '\u{e738}',
            16.,
            WHITE,
            Minutes(-1),
        );
        self.icon_button(
            rect(self.w - 62., 40., 44., 44.),
            '\u{e710}',
            16.,
            WHITE,
            Minutes(1),
        );
        self.c.center(
            self.w * 0.5,
            56.,
            &format!("{}:00", self.a.minutes),
            39.,
            WHITE,
            200.,
        );
        for (i, n) in [5, 10, 15, 25, 45].into_iter().enumerate() {
            let on = n == self.a.minutes;
            self.button(
                rect(16. + i as f32 * 64.5, 92., 59., 28.),
                &format!("{n} мин"),
                if on { 0x432d0f } else { CHIP },
                if on { ORANGE } else { WHITE },
                12.,
                Preset(n),
            );
        }
        self.button(
            rect(16., 131., self.w - 32., 39.),
            "Запустить",
            ORANGE,
            0,
            14.,
            Start,
        );
    }
    fn mixer(&mut self) {
        self.header("МИКШЕР ЗВУКА");
        let audio = &self.a.audio;
        self.highlight(39., 48., 1 + audio.apps.len().min(7));
        for (i, ch) in std::iter::once(&audio.master)
            .chain(audio.apps.iter().skip(self.a.scroll).take(7))
            .enumerate()
        {
            let y = 63. + i as f32 * 48.;
            let icon = if ch.muted {
                '\u{e74f}'
            } else if i == 0 {
                '\u{e995}'
            } else {
                '\u{e8d6}'
            };
            self.icon_button(
                rect(14., y - 17., 34., 34.),
                icon,
                17.,
                if ch.muted { RED } else { WHITE },
                Mute(ch.id),
            );
            let label = if i == 0 && ch.label.is_empty() {
                "Общая громкость"
            } else {
                &ch.label
            };
            self.c.text(57., y - 9., label, 12.7, WHITE, self.w - 142.);
            self.c.right(
                self.w - 22.,
                y,
                &format!("{}%", (ch.level * 100.).round()),
                12.,
                SECOND,
                50.,
            );
            self.slider(
                rect(60., y - 1., self.w - 138., 22.),
                ch.level,
                Slider::Volume(ch.id),
                if ch.muted { MUTED } else { WHITE },
            );
        }
        if audio.apps.is_empty() {
            self.c.center(
                self.w * 0.5,
                112.,
                "Нет активных приложений",
                12.,
                DIM,
                300.,
            );
        }
        if audio.apps.len() > 7 {
            self.c.right(
                self.w - 21.,
                22.,
                &format!(
                    "{}–{} / {}",
                    self.a.scroll + 1,
                    self.a.scroll + 7,
                    audio.apps.len()
                ),
                11.,
                DIM,
                92.,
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
            .take(6)
            .enumerate()
        {
            let y = 109. + 52. * i as f32;
            self.c.arc(
                35.,
                y,
                11.,
                task.percent.map_or(0.3, |p| p as f32 / 100.),
                2.6,
                if task.waiting { DIM } else { BLUE },
            );
            self.c.icon(
                35.,
                y,
                if task.download {
                    '\u{e896}'
                } else {
                    '\u{e8c8}'
                },
                10.,
                WHITE,
            );
            self.c
                .text(58., y - 8., &task.name, 13.5, WHITE, self.w - 158.);
            self.c
                .sub(58., y + 9., &task.detail, 12., DIM, self.w - 96.);
            self.c
                .right(self.w - 20., y - 8., &task.amount, 12., BLUE, 82.);
        }
    }
    fn shelf(&mut self) {
        self.header("ПОЛКА");
        self.icon_button(
            rect(self.w - 126., 10., 25., 25.),
            '\u{e710}',
            12.,
            WHITE,
            PickFiles,
        );
        self.button(
            rect(self.w - 94., 10., 75., 25.),
            "Очистить",
            CHIP,
            SECOND,
            11.,
            Clear,
        );
        let b = rect(16., 43., self.w - 32., 77.);
        if self.a.cfg.shelf.is_empty() || self.a.dragging_files {
            let hot = self.hit(b, PickFiles);
            self.c.rounded(
                b,
                16.,
                if self.a.dragging_files {
                    0x14405e
                } else {
                    CHIP
                },
                if hot { 1. } else { 0.76 },
            );
            self.c.center(
                b.cx(),
                b.cy() - 10.,
                "Перетащите сюда файлы",
                13.,
                WHITE,
                b.w,
            );
            self.c.center(
                b.cx(),
                b.cy() + 10.,
                "или нажмите, чтобы выбрать",
                11.5,
                DIM,
                b.w,
            );
            return;
        }
        for (n, (i, path)) in self
            .a
            .cfg
            .shelf
            .iter()
            .enumerate()
            .skip(self.a.scroll)
            .take(5)
            .enumerate()
        {
            let x = 22. + n as f32 * 70.;
            let b = rect(x, 44., 56., 56.);
            let hot = self.hit(rect(x - 4., 40., 64., 81.), File(i));
            if let Some(p) = self.assets.thumbs.get(path) {
                self.c.picture(p, b, 13., None, 1.);
            } else {
                self.c.rounded(b, 13., CHIP, 1.);
                self.c.icon(b.cx(), b.cy() - 4., '\u{e8a5}', 24., WHITE);
                self.c.center(
                    b.cx(),
                    b.cy() + 15.,
                    &path
                        .extension()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_uppercase(),
                    9.,
                    SECOND,
                    48.,
                );
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            self.c.center(b.cx(), 112., &name, 10.5, SECOND, 66.);
            if hot {
                self.c.dot(x + 52., 46., 9., 0x4b4b51, 1.);
                self.icon_button(
                    rect(x + 43., 37., 18., 18.),
                    '\u{e711}',
                    8.,
                    WHITE,
                    Remove(i),
                );
            }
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
            sky(self.c, 41., 74., now, 30.);
            self.c
                .text(67., 69., &format!("{}°", now.degrees), 36., WHITE, 93.);
            self.c.text(166., 57., now.sky.label(), 15., WHITE, 152.);
            self.c.sub(
                166.,
                76.,
                &format!("Ощущается как {}°", report.feels),
                12.,
                SECOND,
                152.,
            );
            self.c.sub(
                166.,
                93.,
                &format!("Ветер {} м/с", report.wind),
                12.,
                SECOND,
                152.,
            );
            for (i, h) in report.hours.iter().enumerate() {
                let x = 47. + i as f32 * 61.5;
                self.c
                    .center(x, 122., &format!("{:02}:00", h.at), 11., DIM, 57.);
                sky(self.c, x, 145., *h, 18.);
                self.c
                    .center(x, 169., &format!("{}°", h.degrees), 14., WHITE, 54.);
            }
        } else {
            self.c.center(
                self.w * 0.5,
                66.,
                if on {
                    &a.weather_info
                } else {
                    "Погода выключена"
                },
                15.,
                WHITE,
                self.w - 28.,
            );
            let (label, action) = if on {
                ("Обновить", RefreshWeather)
            } else {
                ("Включить", Toggle(Flag::Weather))
            };
            self.button(rect(100., 92., 140., 32.), label, CHIP, WHITE, 13., action);
        }
        let y = self.h - 34.;
        let b = rect(15., y - 19., self.w - 30., 38.);
        if self.hit(b, Open(View::Place)) {
            self.c.rounded(b, 12., CHIP, 1.);
        }
        self.c.icon(30., y, '\u{e707}', 15., DIM);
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
        self.row(
            57.,
            '\u{e707}',
            "Определять автоматически",
            "",
            SetPlace(None),
        );
        if self.a.cfg.place.is_none() {
            self.c.icon(self.w - 52., 57., '\u{e73e}', 12., BLUE);
        }
        let b = rect(17., 82., self.w - 34., 35.);
        self.hit(b, Search);
        self.c.rounded(b, 11., CHIP, 1.);
        self.c.icon(34., 99., '\u{e721}', 14., DIM);
        let empty = self.a.search.is_empty();
        let query = if empty {
            "Найти город"
        } else {
            &self.a.search
        };
        self.c.sub(
            49.,
            99.,
            query,
            14.,
            if empty { DIM } else { WHITE },
            b.w - 52.,
        );
        if ((self.a.now * 2.) as u32).is_multiple_of(2) {
            let w = if empty {
                0.
            } else {
                self.c.measure(query, 14., Face::Regular).min(b.w - 49.)
            };
            self.c.line(49. + w, 91., 49. + w, 107., 1.3, BLUE, 1.);
        }
        if self.a.results.is_empty() {
            self.c.center(
                self.w * 0.5,
                137.,
                &self.a.search_info,
                12.,
                DIM,
                self.w - 26.,
            );
        }
        for (i, p) in self.a.results.iter().take(5).enumerate() {
            let y = 145. + i as f32 * 43.;
            let b = rect(12., y - 20., self.w - 24., 41.);
            if self.hit(b, SetPlace(Some(i))) {
                self.c.rounded(b, 10., CHIP, 1.);
            }
            self.c.text(25., y - 8., &p.name, 14., WHITE, b.w - 40.);
            self.c.sub(25., y + 9., &p.region, 12., SECOND, b.w - 40.);
        }
    }
    fn update(&mut self) {
        self.header("ОБНОВЛЕНИЕ");
        let (label, detail, button, action) = match &self.a.update {
            Stage::Idle => (
                "Проверить обновления".into(),
                format!("Ваша версия · {VERSION}"),
                "Проверить",
                Some(Check),
            ),
            Stage::Checking => (
                "Проверяю версию…".into(),
                format!("Установлена {VERSION}"),
                "",
                None,
            ),
            Stage::Current => (
                "Установлена последняя версия".into(),
                format!("Dynamic Island · {VERSION}"),
                "Проверить снова",
                Some(Check),
            ),
            Stage::Failed(s) => (
                "Обновление недоступно".into(),
                s.clone(),
                "Повторить",
                Some(Check),
            ),
            Stage::Downloading(done, total) => (
                "Загрузка…".into(),
                format!(
                    "{} из {}",
                    crate::activity::bytes(*done),
                    crate::activity::bytes(*total)
                ),
                "",
                None,
            ),
            Stage::Available(r) => {
                for (i, line) in r.notes.iter().enumerate() {
                    self.c.sub(
                        22.,
                        99. + i as f32 * 24.,
                        &format!("•  {line}"),
                        12.5,
                        SECOND,
                        self.w - 44.,
                    );
                }
                (
                    format!("Доступна {}", r.version),
                    format!("Текущая версия · {VERSION}"),
                    "Обновить и перезапустить",
                    Some(Install),
                )
            }
        };
        self.c.text(22., 54., &label, 16., WHITE, self.w - 44.);
        self.c.sub(22., 76., &detail, 12.5, SECOND, self.w - 44.);
        if let Some(a) = action {
            self.button(
                rect(18., self.h - 54., self.w - 36., 36.),
                button,
                WHITE,
                0,
                13.,
                a,
            );
        } else {
            self.c.ring(
                self.w / 2.,
                115.,
                10.,
                self.a.now as f32,
                0.7,
                2.,
                WHITE,
                1.,
            );
        }
    }
}

pub(super) fn sky(c: &mut Canvas<'_>, x: f32, y: f32, h: Hour, size: f32) {
    let (ic, color) = match h.sky {
        Sky::Clear if h.night => ('\u{e708}', VIOLET),
        Sky::Clear => ('\u{e706}', 0xffd54a),
        Sky::Cloudy | Sky::Overcast => ('\u{e753}', 0xdce8fa),
        Sky::Rain => ('\u{e9c4}', BLUE),
        Sky::Fog => ('\u{e9c3}', SECOND),
        Sky::Snow => ('\u{e9c8}', WHITE),
        Sky::Storm => ('\u{e9c6}', 0xffd54a),
    };
    c.icon(x, y, ic, size, color);
}
