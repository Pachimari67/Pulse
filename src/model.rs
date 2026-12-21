use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs, path::Path};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyNameTextW;

pub type Result<T> = std::result::Result<T, String>;
pub const N: usize = 9;
pub fn button_labels() -> [&'static str; N] {
    [
        tr!("M1 · front", "M1 · передняя"),
        tr!("M2 · rear", "M2 · задняя"),
        tr!("Back", "Назад"),
        tr!("Forward", "Вперёд"),
        tr!("Wheel", "Колесо"),
        tr!("Right button", "Правая кнопка"),
        tr!("Left button", "Левая кнопка"),
        tr!("Scroll up", "Прокрутка вверх"),
        tr!("Scroll down", "Прокрутка вниз"),
    ]
}
pub fn short_labels() -> [&'static str; N] {
    [
        "M1",
        "M2",
        "M4",
        "M5",
        tr!("MMB", "СКМ"),
        tr!("RMB", "ПКМ"),
        tr!("LMB", "ЛКМ"),
        "↑",
        "↓",
    ]
}
pub fn button_names() -> [&'static str; 5] {
    [
        tr!("Left button", "Левая кнопка"),
        tr!("Right button", "Правая кнопка"),
        tr!("Middle button", "Средняя кнопка"),
        tr!("Back", "Назад"),
        tr!("Forward", "Вперёд"),
    ]
}
pub const FILE: &str = "pulse.json";
pub const LIMIT: usize = 8192;
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Copy)]
pub enum Mode {
    Hold,
    Toggle,
    Once,
    Count(u16),
}
impl Mode {
    pub fn label(self) -> String {
        match self {
            Self::Hold => tr!("While held", "Пока кнопка нажата").into(),
            Self::Toggle => tr!("Toggle", "Переключатель").into(),
            Self::Once => tr!("Once", "Один раз").into(),
            Self::Count(n) => tr_format!("Repeat × {n}", "Повторить × {n}"),
        }
    }
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub enum Action {
    #[default]
    Default,
    Off,
    Shift,
    Keys(Vec<u16>),
    Mouse(u8),
    Scroll(i16),
    Horizontal(i16),
    Turbo(Box<Action>, u8),
    DpiWheel,
    Double,
    Macro(String, Mode),
    Dpi(i8),
    Clutch(u16),
    NextProfile,
    PreviousProfile,
    Go(String),
    Launch(String),
    Media(u16),
    Text(String),
}
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    ProfileTarget(Symbol),
    TextInput(Symbol),
    Position(i32, i32, bool),
    Review(u8, Symbol),
    Call(Symbol),
    Program(Symbol),
    Run(Symbol),
    Loop(u16),
    EndLoop,
    Delay(u32),
    Key(u16, bool),
    Mouse(u8, bool),
    Wheel(i16),
    Horizontal(i16),
    Move(i32, i32),
    Media(u16, bool),
    Char(u16, bool),
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct Macro {
    pub name: String,
    pub steps: Vec<Step>,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub binds: [[Action; N]; 2],
    pub stages: [u16; 5],
    #[serde(default)]
    pub y_stages: [Option<u16>; 5],
    pub stage: usize,
    pub count: usize,
    pub stages_on: bool,
    pub rate: u16,
    pub apps: Vec<String>,
    #[serde(default)]
    pub game_switch: bool,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Book {
    #[serde(default)]
    pub language: crate::i18n::Language,
    pub format: u16,
    pub current: usize,
    #[serde(default = "enabled", alias = "minimize")]
    pub close_to_tray: bool,
    #[serde(default)]
    pub start_tray: bool,
    #[serde(default = "enabled")]
    pub notifications: bool,
    #[serde(default = "enabled")]
    pub notify_tray: bool,
    #[serde(default = "enabled")]
    pub notify_game: bool,
    pub profiles: Vec<Profile>,
    pub macros: Vec<Macro>,
}
#[derive(Serialize, Deserialize)]
pub struct Bundle {
    pub profile: Profile,
    pub macros: Vec<Macro>,
}
fn enabled() -> bool {
    true
}
pub fn key_name(scan: u16) -> String {
    let mut buf = [0u16; 80];
    let len = unsafe { GetKeyNameTextW((scan as i32) << 16, buf.as_mut_ptr(), 80) };
    if len > 0 {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        format!("SC {scan:02X}")
    }
}
pub fn key_list(keys: &[u16]) -> String {
    keys.iter()
        .map(|s| key_name(*s))
        .collect::<Vec<_>>()
        .join(" + ")
}
pub fn media_labels() -> [(u16, &'static str); 7] {
    [
        (0xAD, tr!("Mute", "Без звука")),
        (0xAE, tr!("Volume down", "Тише")),
        (0xAF, tr!("Volume up", "Громче")),
        (0xB0, tr!("Next track", "Следующий трек")),
        (0xB1, tr!("Previous track", "Предыдущий трек")),
        (0xB2, tr!("Stop", "Стоп")),
        (0xB3, tr!("Play / pause", "Старт / пауза")),
    ]
}
fn media_name(v: u16) -> &'static str {
    media_labels()
        .iter()
        .find(|x| x.0 == v)
        .map_or(tr!("Media", "Медиа"), |x| x.1)
}
pub fn mouse_name(b: u8) -> &'static str {
    button_names()
        .get(b.wrapping_sub(1) as usize)
        .copied()
        .unwrap_or(tr!("Button", "Кнопка"))
}
fn valid_key(n: u16) -> bool {
    (1..=0x7f).contains(&(n & 255)) && n <= 0x17f
}
pub fn valid_name(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= 52 && !s.chars().any(|c| c.is_control())
}
pub fn unique<'a>(s: &str, it: impl Iterator<Item = &'a str>) -> String {
    let names: Vec<_> = it.map(str::to_lowercase).collect();
    for i in 1usize.. {
        let n = if i == 1 {
            s.chars().take(52).collect::<String>()
        } else {
            format!("{} ({i})", s.chars().take(42).collect::<String>())
        };
        if !names.contains(&n.to_lowercase()) {
            return n;
        }
    }
    unreachable!()
}
impl Step {
    pub fn desc(self) -> String {
        match self {
            Self::ProfileTarget(s) | Self::TextInput(s) | Self::Review(_, s) => s.text(),
            Self::Position(x, y, _) => format!("X {x}     Y {y}"),
            Self::Call(s) | Self::Run(s) => s.text(),
            Self::Program(s) => Path::new(&s.text())
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            Self::Loop(n) => format!("× {n}"),
            Self::EndLoop => String::new(),
            Self::Delay(n) => tr_format!("{n} ms", "{n} мс"),
            Self::Key(k, _) => key_name(k),
            Self::Mouse(k, _) => mouse_name(k).into(),
            Self::Move(x, y) => format!("X {x:+}     Y {y:+}"),
            Self::Horizontal(n) => {
                if n > 0 {
                    tr!("Right", "Вправо").into()
                } else {
                    tr!("Left", "Влево").into()
                }
            }
            Self::Wheel(n) => {
                if n > 0 {
                    tr!("Up", "Вверх").into()
                } else {
                    tr!("Down", "Вниз").into()
                }
            }
            Self::Media(v, _) => media_name(v).into(),
            Self::Char(c, _) => String::from_utf16_lossy(&[c]),
        }
    }
    pub fn verb(self) -> &'static str {
        match self {
            Self::ProfileTarget(_) => tr!("Switch profile", "Переключить профиль"),
            Self::Review(8, _) => tr!("Choose profile", "Указать профиль"),
            Self::Review(12, _) => tr!("Link disabled", "Ссылка отключена"),
            Self::Review(9, _) => tr!("Choose media key", "Указать медиаклавишу"),
            Self::Review(11, _) => tr!("Razer lighting", "Подсветка Razer"),
            Self::TextInput(_) => tr!("Text", "Текст"),
            Self::Position(_, _, true) => tr!("Window position", "Позиция в окне"),
            Self::Position(_, _, false) => tr!("Screen position", "Позиция на экране"),
            Self::Review(5, _) => tr!("Review command", "Проверить команду"),
            Self::Review(10, _) => tr!("Review launch", "Проверить запуск"),
            Self::Review(7, _) => tr!("Choose macro", "Указать макрос"),
            Self::Review(_, _) => tr!("Replace this event", "Требует замены"),
            Self::Call(_) => tr!("Macro", "Макрос"),
            Self::Program(_) => tr!("Launch", "Запуск"),
            Self::Run(_) => tr!("Command", "Команда"),
            Self::Loop(_) => tr!("Loop", "Цикл"),
            Self::EndLoop => tr!("End loop", "Конец цикла"),
            Self::Delay(_) => tr!("Delay", "Пауза"),
            Self::Move(..) => tr!("Offset", "Смещение"),
            Self::Wheel(_) | Self::Horizontal(_) => tr!("Scroll", "Прокрутка"),
            Self::Key(_, true)
            | Self::Mouse(_, true)
            | Self::Media(_, true)
            | Self::Char(_, true) => tr!("Press", "Нажать"),
            _ => tr!("Release", "Отпустить"),
        }
    }
    pub fn edge(self) -> Option<(Step, bool)> {
        match self {
            Self::Key(n, d) => Some((Self::Key(n, false), d)),
            Self::Mouse(n, d) => Some((Self::Mouse(n, false), d)),
            Self::Media(n, d) => Some((Self::Media(n, false), d)),
            Self::Char(n, d) => Some((Self::Char(n, false), d)),
            _ => None,
        }
    }
    fn valid(self) -> bool {
        match self {
            Self::Key(v, _) => valid_key(v),
            Self::Mouse(n, _) => (1..=5).contains(&n),
            Self::Delay(v) => v <= 600000,
            Self::Move(x, y) => x.unsigned_abs() <= 32767 && y.unsigned_abs() <= 32767,
            Self::Wheel(t) | Self::Horizontal(t) => t != 0 && t.unsigned_abs() <= 1200,
            Self::Media(v, _) => media_labels().iter().any(|x| x.0 == v),
            Self::ProfileTarget(s) => valid_name(&s.text()),
            Self::TextInput(s) => {
                let t = s.text();
                !t.is_empty() && t.len() <= 4096 && !t.contains('\0')
            }
            Self::Review(_, s) => !s.text().is_empty(),
            Self::Position(x, y, _) => x.unsigned_abs() <= 65535 && y.unsigned_abs() <= 65535,
            Self::Call(n) => valid_name(&n.text()),
            Self::Program(n) => valid_program(&n.text()),
            Self::Run(n) => {
                let t = n.text();
                !t.trim().is_empty() && t.len() <= 4096 && !t.chars().any(char::is_control)
            }
            Self::Loop(n) => (1..=999).contains(&n),
            Self::EndLoop => true,
            Self::Char(..) => false,
        }
    }
}
impl Macro {
    pub fn duration(&self) -> u64 {
        self.steps
            .iter()
            .map(|s| {
                if let Step::Delay(ms) = s {
                    *ms as u64
                } else {
                    0
                }
            })
            .sum()
    }
    pub fn validate(&self) -> Result<()> {
        if !valid_name(&self.name) {
            return Err(tr!("Enter a macro name.", "Введите имя макроса.").into());
        }
        if self.steps.is_empty() {
            return Err(tr!(
                "Add an event or record a macro.",
                "Добавьте событие или запишите макрос."
            )
            .into());
        }
        if self.steps.len() > LIMIT {
            return Err(tr!(
                "Too many events. The limit is 8192.",
                "Слишком много событий. Максимум 8192."
            )
            .into());
        }
        let mut held = HashSet::new();
        let mut active = false;
        let mut units = 0;
        for (i, &evt) in self.steps.iter().enumerate() {
            units += if let Step::TextInput(t) = evt {
                t.text().encode_utf16().count() * 2
            } else {
                1
            };
            if units > LIMIT * 2 {
                return Err(tr!(
                    "Too much text in the macro.",
                    "Слишком большой объём текста в макросе."
                )
                .into());
            }
            if !evt.valid() {
                return Err(tr_format!(
                    "Check event #{}.",
                    "Проверьте событие №{}.",
                    i + 1
                ));
            }
            if !matches!(evt, Step::Delay(_)) {
                active = true
            }
            if let Some((id, down)) = evt.edge() {
                if down {
                    if !held.insert(id) {
                        return Err(tr_format!(
                            "#{} • {} is already pressed",
                            "№{} • {} уже нажата",
                            i + 1,
                            id.desc()
                        ));
                    }
                } else if !held.remove(&id) {
                    return Err(tr_format!(
                        "#{} • {} has no matching press",
                        "№{} • Для {} нет нажатия",
                        i + 1,
                        id.desc()
                    ));
                }
            }
        }
        if let Some(v) = held.iter().next() {
            return Err(tr_format!(
                "Add a release for “{}”.",
                "Добавьте отпускание для «{}».",
                v.desc()
            ));
        }
        if !active {
            return Err(tr!(
                "The macro only contains delays.",
                "Макрос содержит только паузы."
            )
            .into());
        }
        Ok(())
    }
}
impl Action {
    pub fn base_action(&self) -> &Self {
        if let Self::Turbo(action, _) = self {
            action
        } else {
            self
        }
    }
    pub fn can_repeat(&self) -> bool {
        matches!(
            self,
            Self::Keys(_) | Self::Mouse(_) | Self::Scroll(_) | Self::Horizontal(_) | Self::Double
        )
    }
    pub fn title(&self, i: usize) -> String {
        match self {
            Self::Default => [
                tr!("DPI up", "DPI выше"),
                tr!("DPI down", "DPI ниже"),
                tr!("Back", "Назад"),
                tr!("Forward", "Вперёд"),
                tr!("Wheel click", "Нажатие колеса"),
                tr!("Right button", "Правая кнопка"),
                tr!("Left button", "Левая кнопка"),
                tr!("Up", "Вверх"),
                tr!("Down", "Вниз"),
            ][i]
                .into(),
            Self::Off => tr!("Disabled", "Отключено").into(),
            Self::Shift => "HyperShift".into(),
            Self::Keys(v) => key_list(v),
            Self::Mouse(b) => mouse_name(*b).into(),
            Self::Double => tr!("Double click", "Двойной щелчок").into(),
            Self::DpiWheel => tr!("DPI on scroll", "DPI колёсиком").into(),
            Self::Turbo(a, _) => a.title(i),
            Self::Horizontal(d) => {
                if *d > 0 {
                    tr!("Scroll right", "Прокрутка вправо").into()
                } else {
                    tr!("Scroll left", "Прокрутка влево").into()
                }
            }
            Self::Scroll(d) => {
                if *d > 0 {
                    tr!("Scroll up", "Прокрутка вверх").into()
                } else {
                    tr!("Scroll down", "Прокрутка вниз").into()
                }
            }
            Self::Macro(n, _) => n.clone(),
            Self::Dpi(d) => match d {
                1 => tr!("DPI up", "DPI выше"),
                -1 => tr!("DPI down", "DPI ниже"),
                _ => tr!("Cycle DPI", "Смена DPI по кругу"),
            }
            .into(),
            Self::Clutch(n) => tr_format!("Hold · {n} DPI", "Удержание · {n} DPI"),
            Self::NextProfile => tr!("Next profile", "Следующий профиль").into(),
            Self::PreviousProfile => tr!("Previous profile", "Предыдущий профиль").into(),
            Self::Go(name) => name.clone(),
            Self::Launch(path) => Path::new(path)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            Self::Media(v) => media_name(*v).into(),
            Self::Text(_) => tr!("Insert text", "Вставить текст").into(),
        }
    }
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Default => tr!("Default", "По умолчанию"),
            Self::Off => tr!("Disable", "Отключить"),
            Self::Shift => "HyperShift",
            Self::Keys(_) => tr!("Keyboard", "Клавиатура"),
            Self::Mouse(_) | Self::Scroll(_) | Self::Horizontal(_) | Self::Double => {
                tr!("Mouse function", "Функция мыши")
            }
            Self::Macro(..) => tr!("Macro", "Макрос"),
            Self::Turbo(a, _) => a.kind(),
            Self::Dpi(_) | Self::Clutch(_) | Self::DpiWheel => {
                tr!("Sensitivity", "Чувствительность")
            }
            Self::NextProfile | Self::PreviousProfile | Self::Go(_) => {
                tr!("Switch profile", "Сменить профиль")
            }
            Self::Launch(_) => tr!("Launch program", "Запустить программу"),
            Self::Media(_) => tr!("Multimedia", "Мультимедиа"),
            Self::Text(_) => tr!("Text", "Текст"),
        }
    }
    pub fn valid(&self, i: usize, macros: &[Macro]) -> bool {
        let wheel = i >= 7;
        match self {
            Self::Macro(name, m) => {
                macros.iter().any(|v| v.name == *name)
                    && !matches!(m, Mode::Count(0 | 1000..=u16::MAX))
                    && !(wheel && *m == Mode::Hold)
            }
            Self::Keys(k) => {
                !k.is_empty()
                    && k.len() <= 6
                    && k.iter().all(|v| valid_key(*v))
                    && k.iter().collect::<HashSet<_>>().len() == k.len()
            }
            Self::Mouse(b) => (1..=5).contains(b),
            Self::Shift => !wheel,
            Self::Dpi(d) => (-1..=1).contains(d),
            Self::Turbo(a, n) => {
                !wheel && (1..=20).contains(n) && a.can_repeat() && a.valid(i, macros)
            }
            Self::DpiWheel => !wheel,
            Self::Scroll(n) | Self::Horizontal(n) => n.unsigned_abs() == 120,
            Self::Clutch(v) => !wheel && valid_dpi(*v),
            Self::Media(v) => media_labels().iter().any(|x| x.0 == *v),
            Self::Go(name) => valid_name(name),
            Self::Launch(path) => valid_program(path),
            Self::Text(t) => !t.is_empty() && t.chars().count() <= 256,
            _ => true,
        }
    }
}
pub fn valid_program(path: &str) -> bool {
    let p = Path::new(path);
    let v = path.as_bytes();
    p.is_absolute()
        && v.len() > 3
        && v[0].is_ascii_alphabetic()
        && v[1] == b':'
        && v[2] == b'\\'
        && !path.chars().any(|c| c.is_control() || c == '"')
        && !path[2..].contains(':')
        && p.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
}
fn valid_dpi(n: u16) -> bool {
    (100..=14000).contains(&n) && n.is_multiple_of(100)
}
impl Profile {
    pub fn new(name: String) -> Self {
        Self {
            name,
            binds: Default::default(),
            y_stages: [None; 5],
            stages: [400, 800, 1600, 3200, 6400],
            stage: 2,
            count: 5,
            stages_on: false,
            rate: 1000,
            apps: vec![],
            game_switch: false,
        }
    }
    pub fn dpi(&self) -> u16 {
        self.stages[self.stage]
    }
    // The Synapse stage switch is independent of the saved list. A single
    // sensitivity uses the current value and leaves the other slots alone.
    pub fn dpi_y(&self) -> u16 {
        self.y_stages[self.stage].unwrap_or(self.dpi())
    }
    pub fn dpi_label(&self) -> String {
        if self.dpi() == self.dpi_y() {
            self.dpi().to_string()
        } else {
            format!("{} × {}", self.dpi(), self.dpi_y())
        }
    }
    pub fn multi_dpi(&self) -> bool {
        self.stages_on && self.count > 1
    }
    pub fn toggle_stages(&mut self) {
        self.stages_on = !self.multi_dpi();
        if self.stages_on && self.count == 1 {
            // Old Pulse and single-DPI imports may have one visible slot.
            self.count = self.stages.len();
        }
    }
    pub fn set_stage_count(&mut self, n: usize) -> Result<()> {
        if !self.multi_dpi() || !(2..=self.stages.len()).contains(&n) {
            return Err(tr!(
                "Choose 2 to 5 DPI stages.",
                "Выберите от 2 до 5 уровней DPI."
            )
            .into());
        }
        if self.stage >= n {
            // Keep the active DPI visible and park the displaced value
            // outside the selected range instead of overwriting it.
            self.stages.swap(self.stage, n - 1);
            self.y_stages.swap(self.stage, n - 1);
            self.stage = n - 1;
        }
        self.count = n;
        Ok(())
    }
    pub fn validate(&self, macros: &[Macro]) -> Result<()> {
        if !valid_name(&self.name)
            || !(1..=5).contains(&self.count)
            || self.stage >= self.count
            || !self.y_stages.iter().flatten().all(|n| valid_dpi(*n))
            || !self.stages.iter().all(|n| valid_dpi(*n))
            || !matches!(self.rate, 125 | 500 | 1000)
        {
            return Err(tr!(
                "Check the name, DPI stages and polling rate.",
                "Проверьте имя, уровни DPI и частоту опроса."
            )
            .into());
        }
        if self.apps.len() > 100
            || self.apps.iter().any(|s| {
                s.len() > 300
                    || !s.to_ascii_lowercase().ends_with(".exe")
                    || s.contains(['/', '\\', ':'])
            })
        {
            return Err(tr!(
                "Enter an application name ending in .exe.",
                "Укажите имя приложения с расширением .exe."
            )
            .into());
        }
        for row in &self.binds {
            if !matches!(row[6], Action::Default | Action::Mouse(1))
                && !row[0..6].contains(&Action::Mouse(1))
            {
                return Err(tr!(
                    "Assign left click to another button first.",
                    "Сначала назначьте левый щелчок другой кнопке."
                )
                .into());
            }
            for (i, act) in row.iter().enumerate() {
                if !act.valid(i, macros) {
                    return Err(tr_format!(
                        "Check the assignment for “{}”.",
                        "Проверьте назначение «{}».",
                        button_labels()[i]
                    ));
                }
            }
        }
        Ok(())
    }
}
pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let m = fs::metadata(path).map_err(|e| e.to_string())?;
    if m.len() > 16 * 1024 * 1024 {
        return Err(tr!("File exceeds 16 MB.", "Файл больше 16 МБ.").into());
    }
    let contents = fs::read(path).map_err(|e| e.to_string())?;
    serde_json::from_slice(&contents)
        .map_err(|e| tr_format!("Invalid JSON • {e}", "Ошибка формата JSON • {e}"))
}
pub fn write_json<T: Serialize>(obj: &T, path: &Path) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(obj).map_err(|e| e.to_string())?;
    write_bytes(&bytes, path)
}
pub fn write_bytes(bytes: &[u8], path: &Path) -> Result<()> {
    use std::io::Write;
    if bytes.len() > 16 * 1024 * 1024 {
        return Err(tr!("File exceeds 16 MB.", "Файл больше 16 МБ.").into());
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&tmp)
        .map_err(|e| e.to_string())?;
    let result = f.write_all(bytes).and_then(|_| f.sync_all());
    drop(f);
    let result = result.and_then(|_| fs::rename(&tmp, path));
    if let Err(e) = result {
        let _ = fs::remove_file(tmp);
        return Err(tr_format!(
            "Could not save changes • {e}",
            "Не удалось сохранить изменения • {e}"
        ));
    }
    Ok(())
}
pub fn same_exe(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
        || ((!a.is_ascii() || !b.is_ascii()) && a.to_lowercase() == b.to_lowercase())
}
impl Book {
    pub fn base() -> Self {
        Self {
            language: crate::i18n::Language::English,
            format: 4,
            current: 0,
            close_to_tray: true,
            start_tray: false,
            notifications: true,
            notify_game: true,
            notify_tray: true,
            profiles: vec![Profile::new("Desktop".into())],
            macros: vec![],
        }
    }
    #[cfg(test)]
    pub fn fixture() -> Self {
        let mut book = Self::base();
        book.profiles = (0..11)
            .map(|i| Profile::new(format!("Example {i}")))
            .collect();
        book.current = 7;
        let p = &mut book.profiles[7];
        p.name = "Desktop".into();
        p.binds[0][0] = Action::Shift;
        p.binds[0][1] = Action::Macro("Click".into(), Mode::Hold);
        p.binds[1][1] = Action::Off;
        book.profiles[0].apps.push("bf6.exe".into());
        book.profiles[1].apps.push("xdt.exe".into());
        book.profiles[1].binds[0][2] = Action::Macro("Key".into(), Mode::Once);
        book.profiles[3].binds[0][0] = Action::Shift;
        book.profiles[3].binds[1][1] = Action::Macro("Click".into(), Mode::Toggle);
        book.macros = vec![
            Macro {
                name: "Click".into(),
                steps: vec![
                    Step::Mouse(1, true),
                    Step::Delay(10),
                    Step::Mouse(1, false),
                    Step::Delay(10),
                ],
            },
            Macro {
                name: "Key".into(),
                steps: vec![Step::Key(30, true), Step::Delay(50), Step::Key(30, false)],
            },
        ];
        book
    }
    fn upgrade(&mut self) {
        // Serde ignores the obsolete per-profile "apply" flag from v3/v4.
        if self.format == 3 {
            self.format = 4;
        }
        // Older libraries resolve conflicting links to the first profile. Keep that
        // same winner and drop redundant links so both views agree with the engine.
        let mut linked = HashSet::new();
        for p in &mut self.profiles {
            p.apps.retain(|exe| linked.insert(exe.to_lowercase()));
        }
    }
    pub fn load() -> Result<Self> {
        let path = Path::new(FILE);
        let mut book: Self = if path.exists() {
            read_json(path)?
        } else {
            Self::base()
        };
        book.upgrade();
        book.validate()?;
        Ok(book)
    }
    pub fn validate(&self) -> Result<()> {
        if self.format != 4
            || self.profiles.is_empty()
            || self.profiles.len() > 200
            || self.current >= self.profiles.len()
            || self.macros.len() > 200
        {
            return Err(tr!(
                "Check the profile library format.",
                "Проверьте формат библиотеки профилей."
            )
            .into());
        }
        let mut names = HashSet::new();
        for m in &self.macros {
            if !names.insert(m.name.to_lowercase()) {
                return Err(tr!(
                    "A macro with this name already exists.",
                    "Макрос с таким именем уже есть."
                )
                .into());
            }
            m.validate()?;
        }
        for m in &self.macros {
            if m.structured() || m.local() {
                m.expand(&self.macros)?;
            }
        }
        names.clear();
        let mut linked = HashSet::new();
        for p in &self.profiles {
            if p.apps.iter().any(|exe| !linked.insert(exe.to_lowercase())) {
                return Err(tr!(
                    "A game can only have one profile.",
                    "Одну игру можно привязать только к одному профилю."
                )
                .into());
            }
            if !names.insert(p.name.to_lowercase()) {
                return Err(tr!(
                    "A profile with this name already exists.",
                    "Профиль с таким именем уже есть."
                )
                .into());
            }
            p.validate(&self.macros)?;
        }
        Ok(())
    }
    pub fn save(&self) -> Result<()> {
        self.validate()?;
        let path = Path::new(FILE);
        if path.is_file() {
            fs::copy(path, "pulse.previous.json").map_err(|e| {
                tr_format!(
                    "Could not save the previous version • {e}",
                    "Не удалось сохранить предыдущую версию • {e}"
                )
            })?;
        }
        write_json(self, path)
    }
    pub fn foreground_profile(&self, exe: Option<&str>) -> usize {
        exe.and_then(|name| self.owner(name))
            .filter(|&i| self.profiles[i].game_switch)
            .unwrap_or(self.current)
    }
    pub fn owner(&self, exe: &str) -> Option<usize> {
        self.profiles
            .iter()
            .position(|p| p.apps.iter().any(|v| same_exe(v, exe)))
    }
    pub fn for_app(&self, exe: &str) -> usize {
        self.foreground_profile(Some(exe))
    }
    pub fn link(&mut self, exe: &str, profile: Option<usize>) {
        for p in &mut self.profiles {
            p.apps.retain(|s| !same_exe(s, exe));
        }
        if let Some(i) = profile {
            self.profiles[i].apps.push(exe.to_string());
        }
    }
    pub fn redirect(&mut self, old: &str, new: Option<&str>) {
        for m in &mut self.macros {
            for step in &mut m.steps {
                if let Step::ProfileTarget(n) = *step {
                    if n.text() == old {
                        *step =
                            new.map_or(Step::Review(8, n), |s| Step::ProfileTarget(Symbol::new(s)));
                    }
                }
            }
        }
        for p in &mut self.profiles {
            for a in p.binds.iter_mut().flatten() {
                if matches!(a,Action::Go(n) if *n==old) {
                    *a = new.map_or(Action::NextProfile, |s| Action::Go(s.into()));
                }
            }
        }
    }
    pub fn rename_macro(&mut self, old: &str, new: &str) {
        if old != new {
            for m in &mut self.macros {
                for step in &mut m.steps {
                    if matches!(step,Step::Call(n) if n.text()==old) {
                        *step = Step::Call(Symbol::new(new));
                    }
                }
            }
        }
        for p in &mut self.profiles {
            for a in p.binds.iter_mut().flatten() {
                if let Action::Macro(n, _) = a {
                    if n == old {
                        *n = new.into()
                    }
                }
            }
        }
    }
    pub fn bundle(&self, index: usize) -> Bundle {
        let mut profile = self.profiles[index].clone();
        for a in profile.binds.iter_mut().flatten() {
            if matches!(a, Action::Launch(_)) {
                *a = Action::Default;
            }
        }
        let macros = self
            .macros
            .iter()
            .filter(|m| {
                profile
                    .binds
                    .iter()
                    .flatten()
                    .any(|a| matches!(a,Action::Macro(n,_)if n==&m.name))
            })
            .map(|m| m.expand(&self.macros).unwrap_or_else(|_| m.clone()))
            .collect();
        Bundle { profile, macros }
    }
    pub fn import(&mut self, mut b: Bundle) -> Result<()> {
        b.profile.validate(&b.macros)?;
        b.profile.name = unique(
            &b.profile.name,
            self.profiles.iter().map(|p| p.name.as_str()),
        );
        // An imported file may not silently grant permission to run a program.
        if b.profile
            .binds
            .iter()
            .flatten()
            .any(|a| matches!(a, Action::Launch(_)))
        {
            return Err(tr!(
                "This profile launches a program. Remove that assignment before sharing.",
                "Профиль запускает программу. Удалите это назначение перед передачей файла."
            )
            .into());
        }
        for m in &b.macros {
            m.portable()?;
        }
        let mut rename = std::collections::HashMap::new();
        for mut m in b.macros {
            m.validate()?;
            if self.macros.contains(&m) {
                continue;
            }
            let new = unique(&m.name, self.macros.iter().map(|v| v.name.as_str()));
            rename.insert(m.name.clone(), new.clone());
            m.name = new;
            self.macros.push(m);
        }
        for act in b.profile.binds.iter_mut().flatten() {
            if let Action::Macro(n, _) = act {
                if let Some(new) = rename.get(n) {
                    *n = new.clone()
                }
            }
        }
        let mut unique_apps = HashSet::new();
        b.profile
            .apps
            .retain(|exe| self.owner(exe).is_none() && unique_apps.insert(exe.to_lowercase()));
        self.current = self.profiles.len();
        self.profiles.push(b.profile);
        self.validate()
    }
}
// Intern variable-length event data so Step remains Copy in the input loop.
// Only the string, never its process-local index, is persisted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct Symbol(usize);
static WORDS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
impl Symbol {
    pub fn new(s: &str) -> Self {
        let mut v = WORDS.lock().unwrap();
        if let Some(i) = v.iter().position(|x| x == s) {
            return Self(i);
        }
        v.push(s.into());
        Self(v.len() - 1)
    }
    pub fn text(self) -> String {
        WORDS.lock().unwrap()[self.0].clone()
    }
}
impl From<Symbol> for String {
    fn from(n: Symbol) -> Self {
        n.text()
    }
}
impl TryFrom<String> for Symbol {
    type Error = String;
    fn try_from(s: String) -> Result<Self> {
        if s.len() > 4096 || WORDS.lock().unwrap().len() > 32768 {
            return Err(tr!(
                "Too many lines in the macros.",
                "Слишком много строк в макросах."
            )
            .into());
        }
        Ok(Self::new(&s))
    }
}
impl Macro {
    pub fn needs_review(&self) -> bool {
        self.steps.iter().any(|s| matches!(s, Step::Review(..)))
    }
    pub fn structured(&self) -> bool {
        self.steps
            .iter()
            .any(|s| matches!(s, Step::Call(_) | Step::Loop(_) | Step::EndLoop))
    }
    pub fn local(&self) -> bool {
        self.steps
            .iter()
            .any(|s| matches!(s, Step::ProfileTarget(_) | Step::Run(_) | Step::Program(_)))
    }
    pub fn portable(&self) -> Result<()> {
        if self.local() || self.steps.iter().any(|s| matches!(s, Step::Call(_))) {
            return Err(tr!(
                "Program launches, commands and external links are only available in local macros.",
                "Запуск программ, команды и внешние ссылки доступны только в локальных макросах."
            )
            .into());
        }
        Ok(())
    }
    pub fn expand(&self, all: &[Macro]) -> Result<Macro> {
        fn walk(
            m: &Macro,
            all: &[Macro],
            stack: &mut Vec<String>,
            out: &mut Vec<Step>,
            budget: &mut usize,
        ) -> Result<()> {
            if stack.len() >= 16 || stack.contains(&m.name) {
                return Err(tr_format!(
                    "Circular call or more than 16 levels in {}",
                    "Циклический вызов или более 16 уровней: {}",
                    m.name
                ));
            }
            stack.push(m.name.clone());
            let mut starts = Vec::new();
            for &s in &m.steps {
                if *budget == 0 {
                    return Err(tr!("Macro is too complex.", "Слишком сложный макрос.").into());
                }
                *budget -= 1;
                match s {
                    Step::Call(n) => {
                        let name = n.text();
                        let sub = all.iter().find(|x| x.name == name).ok_or_else(|| {
                            tr_format!(
                                "Missing macro “{name}” required by “{}”.",
                                "Нет макроса «{name}». Он нужен для «{}».",
                                m.name
                            )
                        })?;
                        walk(sub, all, stack, out, budget)?;
                    }
                    Step::Loop(n) if (1..=999).contains(&n) => starts.push((out.len(), n)),
                    Step::Loop(_) => {
                        return Err(
                            tr!("Enter 1 to 999 repeats.", "Введите от 1 до 999 повторов.").into(),
                        )
                    }
                    Step::EndLoop => {
                        let (start, n) = starts
                            .pop()
                            .ok_or(tr!("Missing loop start.", "Нет начала цикла."))?;
                        let end = out.len();
                        if end == start {
                            return Err(tr!("Empty loop.", "Пустой цикл.").into());
                        }
                        if end + (end - start) * (n as usize - 1) > LIMIT {
                            return Err(tr!(
                                "Loop exceeds 8192 events.",
                                "В цикле больше 8192 событий."
                            )
                            .into());
                        }
                        for _ in 1..n {
                            out.extend_from_within(start..end)
                        }
                    }
                    _ => out.push(s),
                }
                if out.len() > LIMIT {
                    return Err(tr!(
                        "Macro exceeds 8192 events.",
                        "В макросе больше 8192 событий."
                    )
                    .into());
                }
            }
            if !starts.is_empty() {
                return Err(tr!("Missing loop end.", "Нет конца цикла.").into());
            }
            stack.pop();
            Ok(())
        }
        let mut steps = vec![];
        let mut budget = LIMIT * 2;
        walk(self, all, &mut vec![], &mut steps, &mut budget)?;
        let m = Macro {
            name: self.name.clone(),
            steps,
        };
        m.validate()?;
        if m.steps
            .iter()
            .filter(|s| matches!(s, Step::ProfileTarget(_) | Step::Run(_) | Step::Program(_)))
            .count()
            > 8
        {
            return Err(tr!(
                "Up to 8 launches per run.",
                "До 8 запусков за одно выполнение."
            )
            .into());
        }
        Ok(m)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn toggling_dpi_levels_preserves_active_dpi_and_hidden_presets() {
        let b = Book::fixture();
        for p in &b.profiles {
            let mut edited = p.clone();
            let active = edited.dpi();
            edited.toggle_stages();
            assert_eq!(edited.dpi(), active);
            assert_eq!(edited.stages, p.stages);
            assert_ne!(edited.multi_dpi(), p.multi_dpi());
            edited.toggle_stages();
            assert_eq!(edited, *p);
        }
        let mut old = Profile::new("Старый".into());
        old.count = 1;
        old.stage = 0;
        old.stages_on = true;
        assert!(!old.multi_dpi());
        old.toggle_stages();
        assert!(old.multi_dpi());
        assert_eq!(old.dpi(), 400);
        for active in 0..5 {
            for n in 2..=5 {
                let mut edited = old.clone();
                edited.stage = active;
                let value = edited.dpi();
                edited.set_stage_count(n).unwrap();
                assert_eq!(edited.dpi(), value);
                assert!(edited.stage < n);
                assert_eq!(edited.count, n);
                assert!(edited.set_stage_count(1).is_err());
                assert!(edited.set_stage_count(6).is_err());
                edited.set_stage_count(5).unwrap();
                edited.stages.sort();
                assert_eq!(edited.stages, old.stages);
                edited.validate(&[]).unwrap();
            }
        }
    }
    #[test]
    fn only_one_game_owner_after_import_move_and_upgrade() {
        let mut b = Book::fixture();
        b.profiles[1].game_switch = true;
        let home = b.current;
        assert_eq!(b.profiles[home].name, "Desktop");
        b.link("Гонка.EXE", Some(0));
        b.link("гонка.exe", Some(1));
        assert_eq!(b.owner("ГОНКА.exe"), Some(1));
        assert_eq!(b.for_app("ГОНКА.exe"), 1);
        b.profiles[2].apps.push("Гонка.exe".into());
        b.profiles[1].apps.push("ГОнка.EXE".into());
        assert!(b.validate().is_err());
        b.upgrade();
        b.validate().unwrap();
        assert_eq!(b.owner("Гонка.exe"), Some(1));
        let mut imported = b.bundle(1);
        imported
            .profile
            .apps
            .extend(["New.exe".into(), "NEW.EXE".into()]);
        b.import(imported).unwrap();
        let home = b.current;
        assert_eq!(b.profiles.last().unwrap().apps, vec!["New.exe"]);
        assert_eq!(b.owner("гонка.exe"), Some(1));
        b.link("Гонка.exe", None);
        assert_eq!(b.for_app("гонка.exe"), home);
        assert_eq!(b.foreground_profile(None), home);
        assert_eq!(b.for_app("browser.exe"), home);
    }
    #[test]
    fn clean_install() {
        let b = Book::base();
        b.validate().unwrap();
        assert_eq!(b.profiles, vec![Profile::new("Desktop".into())]);
        assert!(b.macros.is_empty());
        assert_eq!(b.current, 0);
        assert_eq!(
            serde_json::from_slice::<Book>(&serde_json::to_vec(&b).unwrap()).unwrap(),
            b
        );
    }
    #[test]
    fn game_override_preserves_manual_choice_without_desktop() {
        let mut book = Book::fixture();
        let desktop = book.current;
        let game = book
            .profiles
            .iter()
            .position(|p| p.name == "Example 1")
            .unwrap();
        assert_ne!(game, desktop);
        book.profiles[game].game_switch = true;
        for (exe, target) in [
            (Some("XDT.exe"), game),
            (Some("explorer.exe"), desktop),
            (Some("xdt.exe"), game),
            (None, desktop), // Pulse
            (Some("xdt.exe"), game),
            (Some(""), desktop),
        ] {
            assert_eq!(book.foreground_profile(exe), target);
            assert_eq!(book.current, desktop);
        }
        book.profiles[desktop].name = "Manual".into();
        let manual = (game + 1) % book.profiles.len();
        book.current = manual;
        book.upgrade();
        assert_eq!(book.for_app("browser.exe"), manual);
        assert_eq!(book.for_app("xdt.exe"), game);
        assert_eq!(book.foreground_profile(None), manual);
        assert_eq!(book.for_app("browser.exe"), manual);
        book.profiles[game].game_switch = false;
        assert_eq!(book.for_app("xdt.exe"), manual);
        assert_eq!(book.for_app("browser.exe"), manual);
    }
    #[test]
    fn close_preference_preserves_existing_choice() {
        let mut old: serde_json::Value = serde_json::to_value(Book::base()).unwrap();
        old.as_object_mut().unwrap().remove("close_to_tray");
        for value in [false, true] {
            old["minimize"] = value.into();
            let b: Book = serde_json::from_value(old.clone()).unwrap();
            assert_eq!(b.close_to_tray, value);
            let current = serde_json::to_value(b).unwrap();
            assert_eq!(current["close_to_tray"], value);
            assert!(current.get("minimize").is_none());
        }
    }
    #[test]
    fn upgrade_once() {
        let mut old: Book = Book::fixture();
        old.format = 3;
        let initial = old.clone();
        old.upgrade();
        assert_eq!(old.format, 4);
        assert_eq!(old.macros, initial.macros);
        assert_eq!(old.current, initial.current);
        for (p, q) in old.profiles.iter().zip(initial.profiles) {
            assert_eq!(p.binds, q.binds);
            assert_eq!(p.stages, q.stages);
            assert_eq!(p.apps, q.apps);
        }
        assert!(old.notifications && !old.start_tray);
        let mut v = serde_json::to_value(&old).unwrap();
        v["profiles"][0]["apply"] = false.into();
        let restored: Book = serde_json::from_value(v).unwrap();
        assert_eq!(restored, old);
        assert!(serde_json::to_value(restored).unwrap()["profiles"][0]
            .get("apply")
            .is_none());
    }
    #[test]
    fn safe_edit() {
        let mut b = Book::fixture();
        let mut m = b.macros[0].clone();
        m.steps.remove(2);
        assert!(m.validate().is_err());
        let pack = b.bundle(b.current);
        b.import(pack).unwrap();
        assert_eq!(b.profiles.len(), 12);
        assert_eq!(b.macros.len(), 2);
        b.profiles[0].binds[0][6] = Action::Off;
        assert!(b.validate().is_err());
    }
}

#[test]
fn nested_steps_guards() {
    let mut b = Book::fixture();
    let n = Symbol::new("Nested");
    let mut m = Macro {
        name: n.text(),
        steps: vec![Step::Call(n)],
    };
    assert!(m.expand(std::slice::from_ref(&m)).is_err());
    m.steps = vec![
        Step::Loop(999),
        Step::Loop(999),
        Step::Wheel(120),
        Step::EndLoop,
        Step::EndLoop,
    ];
    assert!(m.expand(&[]).is_err());
    m.steps = vec![Step::Loop(3), Step::Wheel(120)];
    assert!(m.expand(&[]).is_err());
    let old = b.macros[0].name.clone();
    m.steps = vec![Step::Call(Symbol::new(&old))];
    b.macros.push(m);
    b.rename_macro(&old, "Renamed");
    b.macros[0].name = "Renamed".into();
    assert_eq!(
        b.macros.last().unwrap().expand(&b.macros).unwrap(),
        Macro {
            name: "Nested".into(),
            steps: b.macros[0].steps.clone()
        }
    );
    let mut p = b.bundle(0);
    p.macros.push(Macro {
        name: "Blocked".into(),
        steps: vec![Step::Program(Symbol::new(r"C:\Windows\notepad.exe"))],
    });
    assert!(b.import(p).is_err());
}
