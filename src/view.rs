use crate::{
    draw::*,
    editor::{Binding, Editor, History},
    model::*,
    platform::Runtime,
};
use windows_sys::Win32::{Foundation::HWND, Graphics::Gdi::*};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    MacroActions,
    RecOptions,
    QuickAdd(usize),
    Edges(usize),
    MacroSearch,
    MacroSort,
    AddCall(bool),
    ReviewProfile,
    TypeText(bool),
    CommandText(bool),
    LoopCount(bool),
    Tab(usize),
    Profile,
    Layer(usize),
    ShiftHelp,
    Button(usize),
    Kind,
    Play,
    Count,
    Key,
    ToMacro,
    Reset,
    MacroPick,
    MacroNew,
    MacroCopy,
    MacroName,
    MacroDelete,
    MacroImport,
    PickImportedMacro,
    MacroExport,
    MacroSave,
    Undo,
    Redo,
    Group,
    RepeatBlock,
    GroupDelay,
    SelectStep(usize),
    Insert,
    Edit,
    Remove,
    Move(isize),
    Clear,
    Record,
    StartDelay,
    External,
    DelayMode,
    TrackMotion,
    RecKey,
    Append,
    EventMenu,
    DpiStep(usize),
    DpiValue,
    Axes,
    DpiDelta(i32),
    DpiSlide,
    Stages,
    StageCount,
    Rate(u16),
    PickProfile(usize),
    ProfileNew,
    GameSearch,
    ClearSearch,
    ProfileCopy,
    ProfileName,
    ProfileDelete,
    ProfileImport,
    AllProfiles,
    AllMacros,
    FromSynapse,
    ImportPick,
    ProfileExport,
    Auto,
    LinkGame(usize),
    GameBar,
    CloseToTray,
    Startup,
    StartTray,
    Notify,
    Language,
    NotifyTray,
    NotifyGame,
    PowerIdle,
    PowerLow,
    Recover,
    Choice(usize),
    Cancel,
    Ok,
    RecStop,
    RecCancel,
    InsertWait,
    InsertKey,
    InsertKeyDown,
    InsertKeyUp,
    InsertMove(usize),
    InsertBtn,
    InsertDown,
    InsertUp,
    EditWait,
    EditMove,
    EditWheel,
    EditMedia,
    EditKey,
    EditBtn,
    FixedTime,
    ChooseMacro,
    ChooseMouse,
    ChooseDpi,
    ChooseMedia,
    ChooseProfile,
    ChooseProgram,
    ClutchVal,
    Turbo,
    TurboRate,
    Text,
    Quit,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Normal,
    Good,
    Green,
    Warn,
    Quiet,
}
#[derive(Clone)]
pub struct Popup {
    above: bool,
    pub op: Op,
    pub rect: R,
    pub items: Vec<String>,
    pub chosen: usize,
    pub scroll: usize,
}
impl Popup {
    pub fn new(op: Op, anchor: R, items: Vec<String>, chosen: usize) -> Self {
        let w = if op == Op::StageCount {
            anchor.2
        } else {
            anchor.2.max(235)
        };
        let h = items.len().min(10) as i32 * 34 + 12;
        let x = anchor.0.min(WIDTH - w - 12).max(12);
        let below = anchor.1 + anchor.3 + 5;
        let y = if below + h < HEIGHT - 10 {
            below
        } else {
            (anchor.1 - h - 5).max(10)
        };
        let chosen = chosen.min(items.len().saturating_sub(1));
        let scroll = chosen.saturating_sub(5).min(items.len().saturating_sub(10));
        Self {
            op,
            items,
            above: y < anchor.1,
            rect: R(x, y, w, h),
            chosen,
            scroll,
        }
    }
    pub fn step(&mut self, dir: isize) {
        self.chosen = self
            .chosen
            .saturating_add_signed(dir)
            .min(self.items.len().saturating_sub(1));
        self.scroll = self
            .scroll
            .min(self.chosen)
            .max(self.chosen.saturating_sub(9));
    }
}
pub enum Modal {
    Prompt {
        op: Op,
        title: String,
        hint: String,
        edit: HWND,
    },
    Confirm {
        op: Op,
        title: String,
        hint: String,
    },
    Keys {
        op: Op,
        keys: Vec<u16>,
    },
}
pub const PROFILE_FIELD: R = R(765, 18, 280, 42);
pub const PROMPT_ID: usize = 4409;
pub const DELAY_ID: usize = 4408;
const ROW_LEFT: i32 = 307;
const ROW_WIDTH: i32 = 764;
const ROW_HEIGHT: i32 = 40;
fn row_rect(y: i32) -> R {
    R(ROW_LEFT, y, ROW_WIDTH, ROW_HEIGHT)
}
pub fn delay_rect(row: R) -> R {
    R(row.0 + 47, row.1 + 6, 94, 28)
}
pub const SEARCH_ID: usize = 4407;
pub const SEARCH_EDIT: R = R(477, 368, 550, 38);
pub const EDIT_R: R = R(330, 346, 460, 39);
pub struct StepDrag {
    pub rows: std::ops::Range<usize>,
    pub start_y: i32,
    pub y: i32,
    pub grab: i32,
    pub gap: f64,
    pub active: bool,
    pub inside: bool,
    pub tick: u64,
    pub scroll_at: u64,
}
impl StepDrag {
    pub fn destination(&self, scroll: usize, len: usize) -> usize {
        if !self.inside || self.rows.end > len {
            return self.rows.start;
        }
        let row =
            (scroll + ((self.y - 276).clamp(0, 319) / 40) as usize).min(len.saturating_sub(1));
        if row < self.rows.start {
            row
        } else if row >= self.rows.end {
            row + 1 - self.rows.len()
        } else {
            self.rows.start
        }
    }
    pub fn advance(&mut self, now: u64, scroll: usize, len: usize) {
        let dest = self.destination(scroll, len) as f64;
        let dt = now.saturating_sub(self.tick) as f64;
        self.tick = now;
        self.gap = dest + (self.gap - dest) * (-dt / 39.).exp();
        if (self.gap - dest).abs() < 0.01 {
            self.gap = dest;
        }
    }
}
const TAB_RECTS: [(i32, i32); 4] = [(24, 94), (128, 112), (250, 114), (374, 128)];
#[derive(Default)]
pub struct Transitions {
    pub toggle: Option<(Op, u64)>,
    last_tab: Option<usize>,
    tab: Option<(i32, i32, u64)>,
    popup: Option<Popup>,
    closing: bool,
    started: u64,
    now: u64,
    pub running: bool,
}
impl Transitions {
    fn progress(&self, start: u64, duration: u64) -> f64 {
        let t = (self.now.saturating_sub(start) as f64 / duration as f64).min(1.);
        t * t * (3. - 2. * t)
    }
    fn underline(&self, i: usize) -> (i32, i32) {
        let (x, w) = TAB_RECTS[i];
        if let Some((a, b, t)) = self.tab {
            let k = self.progress(t, 155);
            return (
                a + ((x - a) as f64 * k).round() as i32,
                b + ((w - b) as f64 * k).round() as i32,
            );
        }
        (x, w)
    }
    pub fn update(&mut self, now: u64, tab: usize, list: Option<&Popup>) -> bool {
        self.now = now;
        if let Some(prev) = self.last_tab.replace(tab) {
            if prev != tab && prev < 4 && tab < 4 {
                let (x, w) = self.underline(prev);
                self.tab = Some((x, w, now));
                self.toggle = None;
            }
        }
        self.tab = self.tab.filter(|&(_, _, t)| now.saturating_sub(t) < 155);
        self.toggle = self.toggle.filter(|&(_, t)| now.saturating_sub(t) < 135);
        if let Some(p) = list {
            if self.closing || self.popup.as_ref().map(|v| v.op) != Some(p.op) {
                self.started = now;
                self.popup = Some(p.clone());
                self.closing = false;
            } else if let Some(old) = &mut self.popup {
                old.scroll = p.scroll;
                old.chosen = p.chosen;
            }
        } else if self.popup.is_some() && !self.closing {
            self.started = now;
            self.closing = true;
        }
        let menu = self.popup.is_some()
            && now.saturating_sub(self.started) < if self.closing { 88 } else { 120 };
        if self.closing && !menu {
            self.popup = None;
            self.closing = false;
        }
        menu || self.tab.is_some() || self.toggle.is_some()
    }
}
pub struct Ui {
    pub transitions: Transitions,
    pub macro_query: String,
    pub macro_sort: usize,
    pub tab: usize,
    pub layer: usize,
    pub button: usize,
    pub bindings: History<Binding>,
    pub hot: Option<Op>,
    pub pressed: Option<Op>,
    pub step_drag: Option<StepDrag>,
    pub focus: Option<Op>,
    pub popup: Option<Popup>,
    pub modal: Option<Modal>,
    pub profile_scroll: usize,
    pub link_scroll: usize,
    pub scroll_grab: Option<i32>,
    pub games: Vec<crate::games::Game>,
    pub query: String,
    pub search: HWND,
    pub scanning: bool,
    pub idle: u16,
    pub low: u8,
    pub message: String,
    pub error: bool,
    pub until: u64,
    pub startup: bool,
    pub undo_delete: bool,
    pub waiting: bool,
    pub sliding: Option<u16>,
    pub hits: Vec<(R, Op)>,
    pub art: MouseArt,
}
impl Default for Ui {
    fn default() -> Self {
        Self {
            transitions: Transitions::default(),
            macro_query: String::new(),
            macro_sort: 0,
            tab: 0,
            layer: 0,
            button: 1,
            bindings: History::default(),
            hot: None,
            pressed: None,
            step_drag: None,
            focus: None,
            popup: None,
            modal: None,
            profile_scroll: 0,
            link_scroll: 0,
            scroll_grab: None,
            games: vec![],
            query: String::new(),
            search: std::ptr::null_mut(),
            scanning: false,
            idle: 300,
            low: 5,
            message: String::new(),
            error: false,
            until: 0,
            startup: false,
            undo_delete: false,
            waiting: false,
            sliding: None,
            hits: vec![],
            art: mouse_art(),
        }
    }
}
pub const GAME_TRACK: R = R(1053, 422, 19, 223);
pub struct GameScroll {
    pub top: usize,
    pub max: usize,
    pub y: i32,
    pub height: i32,
}
impl GameScroll {
    pub fn new(len: usize, offset: usize) -> Self {
        let R(_, start, _, span) = GAME_TRACK;
        let max = len.saturating_sub(crate::games::PROFILE_PAGE);
        let top = offset.min(max);
        let height = if max == 0 {
            span
        } else {
            (span * crate::games::PROFILE_PAGE as i32 / len as i32).max(22)
        };
        let y = start + ((span - height) as usize * top / max.max(1)) as i32;
        Self {
            top,
            max,
            height,
            y,
        }
    }
    pub fn position(&self, y: i32, grab: i32) -> usize {
        let span = GAME_TRACK.3 - self.height;
        if span == 0 {
            return 0;
        }
        let px = (y - grab - GAME_TRACK.1).clamp(0, span);
        (px as usize * self.max + span as usize / 2) / span as usize
    }
}
impl Ui {
    pub fn game_rows(&self, b: &Book, index: usize) -> Vec<usize> {
        crate::games::profile_games(&self.games, b, index, &self.query)
    }
    pub fn game_bar(&self, b: &Book, index: usize) -> GameScroll {
        let len = if self.query.is_empty() {
            self.games.len()
        } else {
            self.game_rows(b, index).len()
        };
        GameScroll::new(len, self.link_scroll)
    }
    pub fn editing_delay(&self) -> bool {
        matches!(
            self.modal,
            Some(Modal::Prompt {
                op: Op::EditWait,
                ..
            })
        )
    }
    pub fn hit(&self, x: i32, y: i32) -> Option<Op> {
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| r.hit(x, y))
            .map(|p| p.1)
    }
    pub fn anchor(&self, op: Op) -> R {
        self.hits
            .iter()
            .find(|p| p.1 == op)
            .map_or(R(734, 286, 340, 39), |p| p.0)
    }
    pub fn paint(&mut self, frame: &mut Frame, b: &Book, index: usize, rt: &Runtime, ed: &Editor) {
        if self.tab == 0 {
            self.art.highlight(if let Some(Op::Button(i)) = self.hot {
                i
            } else {
                self.button
            });
        }
        let mut hits = std::mem::take(&mut self.hits);
        hits.clear();
        let mut page = View {
            f: frame,
            b,
            p: &b.profiles[index],
            index,
            rt,
            ed,
            u: self,
            tip: None,
            hits: &mut hits,
        };
        page.draw();
        if page.u.modal.is_none() && page.u.popup.is_none() && ed.recording.is_none() {
            if page.u.tab == 0 && page.u.hot.or(page.u.focus) == Some(Op::ShiftHelp) {
                page.f.round(R(352, 151, 348, 116), CONTROL_RADIUS, BG, BG);
                page.f
                    .round(R(352, 148, 348, 116), CONTROL_RADIUS, RAISED, EDGE);
                page.f.bold(368, 157, 316, "HyperShift", 16, GREEN);
                for (i, text) in [
                    tr!(
                        "Assign HyperShift to a mouse button.",
                        "Назначьте HyperShift одной из кнопок."
                    ),
                    tr!(
                        "Hold it to use the alternate actions",
                        "Пока вы её держите, остальные кнопки"
                    ),
                    tr!(
                        "set up on the HyperShift tab.",
                        "выполняют действия с вкладки HyperShift."
                    ),
                ]
                .iter()
                .enumerate()
                {
                    page.f.t(368, 186 + 21 * i as i32, 316, text, 14, TEXT);
                }
            } else if let Some((r, text)) = page.tip {
                let w = 26 + text.chars().count() as i32 * 8;
                let box_r = R(
                    (r.0 + r.2 / 2 - w / 2).clamp(8, WIDTH - w - 8),
                    if r.1 >= 47 { r.1 - 39 } else { r.1 + r.3 + 7 },
                    w,
                    32,
                );
                page.f.round(box_r, CONTROL_RADIUS, 0x343a43, 0x535b67);
                page.f.center(box_r, &text, 14, TEXT);
            }
        }
        self.hits = hits;
    }
}
struct View<'a> {
    f: &'a mut Frame,
    b: &'a Book,
    p: &'a Profile,
    index: usize,
    rt: &'a Runtime,
    ed: &'a Editor,
    u: &'a Ui,
    tip: Option<(R, String)>,
    hits: &'a mut Vec<(R, Op)>,
}
pub const DPI_TRACK: R = R(744, 484, 320, 26);
pub fn tabs() -> [&'static str; 4] {
    [
        tr!("Buttons", "Кнопки"),
        tr!("Macros", "Макросы"),
        tr!("Profiles", "Профили"),
        tr!("Settings", "Настройки"),
    ]
}
pub fn seconds_value(ms: u64) -> String {
    format!("{}.{:03}", ms / 1000, ms % 1000)
}
fn seconds(ms: u64) -> String {
    tr_format!("{} s", "{} с", seconds_value(ms))
}
fn events(n: usize) -> String {
    if !crate::i18n::russian() {
        return format!("{n} {}", if n == 1 { "event" } else { "events" });
    }
    let word = match (n % 10, n % 100) {
        (_, 11..=14) => tr!("events", "событий"),
        (1, _) => tr!("event", "событие"),
        (2..=4, _) => tr!("events", "события"),
        _ => tr!("events", "событий"),
    };
    format!("{n} {word}")
}
impl View<'_> {
    fn hover(&self, op: Op) -> bool {
        self.u.hot == Some(op) || self.u.focus == Some(op)
    }
    fn hit(&mut self, r: R, op: Op) {
        if self.u.focus == Some(op) {
            self.f.rect(R(r.0 + 8, r.1 + r.3 - 3, r.2 - 16, 2), BLUE);
        }
        self.hits.push((r, op));
    }
    fn tip(&mut self, r: R, op: Op, label: &str) {
        if self.u.hot.or(self.u.focus) == Some(op) {
            self.tip = Some((r, label.into()));
        }
    }
    fn btn(&mut self, r: R, op: Op, label: &str, style: Style) {
        let hover = self.hover(op);
        let (bg, border, fg) = match style {
            Style::Good => (if hover { 0x76ee52 } else { GREEN }, GREEN, INK),
            Style::Green => (if hover { 0x254519 } else { DEEP }, DEEP, GREEN),
            Style::Normal => (
                if hover { EDGE } else { RAISED },
                if hover { DIM } else { RAISED },
                TEXT,
            ),
            Style::Quiet => (
                if hover { RAISED } else { PANEL },
                if hover { RAISED } else { PANEL },
                if hover { TEXT } else { MUTED },
            ),
            Style::Warn => (
                if hover { 0x49272b } else { PANEL },
                if hover { RED } else { PANEL },
                RED,
            ),
        };
        let bg = if self.u.pressed == Some(op) {
            mix(bg, BG, 40)
        } else {
            bg
        };
        self.f.round(r, CONTROL_RADIUS, bg, border);
        let glyph = match op {
            Op::MacroActions => "\u{e712}",
            Op::MacroSearch => "\u{e721}",
            Op::MacroSort => "\u{e8cb}",
            Op::ProfileNew | Op::MacroNew | Op::Insert => "\u{e710}",
            Op::ProfileName | Op::MacroName | Op::Edit => "\u{e70f}",
            Op::ProfileCopy | Op::MacroCopy => "\u{e8c8}",
            Op::ProfileImport | Op::MacroImport => "\u{e896}",
            Op::AllProfiles | Op::ProfileExport | Op::MacroExport => "\u{e898}",
            Op::FromSynapse => "\u{e8b7}",
            Op::ProfileDelete | Op::MacroDelete | Op::Remove => "\u{e74d}",
            Op::Move(-1) => "\u{e74a}",
            Op::Move(1) => "\u{e74b}",
            Op::Clear => "\u{e75c}",
            Op::Reset => "\u{e72c}",
            Op::MacroSave => "\u{e74e}",
            Op::ToMacro => "\u{e8a7}",
            _ => "",
        };
        if glyph.is_empty() {
            self.f.center(r, label, if r.3 >= 40 { 16 } else { 14 }, fg);
        } else {
            self.f.center(r, glyph, 18, fg);
            self.tip(r, op, label);
        }
        self.hit(r, op)
    }
    fn field(&mut self, r: R, op: Op, label: &str) {
        self.f.round(
            r,
            CONTROL_RADIUS,
            if self.hover(op) { RAISED } else { BG },
            if self.hover(op) { GREEN } else { EDGE },
        );
        self.f.label(
            R(r.0 + 12, r.1, r.2 - 42, r.3),
            label,
            15,
            500,
            TEXT,
            DT_LEFT,
        );
        let x = r.0 + r.2 - 19;
        let y = r.1 + r.3 / 2;
        self.f.line(x - 4, y - 2, x, y + 2, MUTED, 2);
        self.f.line(x, y + 2, x + 4, y - 2, MUTED, 2);
        self.hit(r, op);
    }
    fn toggle(&mut self, r: R, op: Op, text: &str, on: bool) {
        let x = r.0 + r.2 - 40;
        let y = r.1 + r.3 / 2;
        self.f.label(
            R(r.0, r.1, r.2 - 44, r.3),
            text,
            15,
            500,
            if self.hover(op) { GREEN } else { TEXT },
            DT_LEFT,
        );
        let anim = &self.u.transitions;
        let k = anim
            .toggle
            .filter(|v| v.0 == op)
            .map_or(1., |(_, t)| anim.progress(t, 135));
        let pos = if on { k } else { 1. - k };
        let bg = mix(0x565656, GREEN, (255. * pos) as u32);
        self.f.round(R(x, y - 11, 40, 22), 11, bg, bg);
        self.f.dot(
            x + 11 + (18. * pos).round() as i32,
            y,
            8,
            mix(TEXT, INK, (255. * pos) as u32),
        );
        self.hit(r, op)
    }
    fn header(&mut self) {
        let f = &mut self.f;
        f.rect(R(0, 0, WIDTH, HEIGHT), BG);
        f.rect(R(0, 0, WIDTH, 78), HEADER);
        waveform(f, 26, 22);
        f.bold(72, 17, 82, "Pulse", 27, TEXT);
        f.rect(R(155, 22, 1, 34), EDGE);
        f.bold(180, 24, 270, "DeathAdder V2 X HyperSpeed", 18, TEXT);
        let info = self.rt.status.as_ref();
        if let Some(pct) = info.and_then(|v| v.battery) {
            let color = if pct <= 10 { WARN } else { MUTED };
            f.round(R(456, 33, 21, 11), 2, HEADER, color);
            f.rect(R(478, 36, 2, 5), color);
            f.rect(R(459, 36, (15 * pct as i32 / 100).max(1), 5), color);
            f.t(488, 27, 66, &format!("{pct}%"), 14, color);
        } else if info.is_none() && self.u.waiting {
            f.t(456, 26, 190, tr!("Disconnected", "Нет связи"), 15, WARN);
        }
        f.t(
            615,
            26,
            148,
            tr!("Current profile", "Текущий профиль"),
            15,
            MUTED,
        );
        self.field(PROFILE_FIELD, Op::Profile, &self.p.name);
        self.btn(
            R(1054, 18, 42, 42),
            Op::ProfileNew,
            tr!("Create profile", "Создать профиль"),
            Style::Green,
        );
        self.f.rect(R(24, 78, 1072, 1), RIM);
        self.f.rect(R(0, 128, WIDTH, 1), RIM);
        for (i, (x, w)) in TAB_RECTS.into_iter().enumerate() {
            let op = Op::Tab(i);
            let r = R(x, 79, w, 49);
            let on = i == self.u.tab;
            let col = if on {
                GREEN
            } else if self.hover(op) {
                TEXT
            } else {
                MUTED
            };
            self.f.center(r, tabs()[i], 16, col);
            if on {
                let (x, w) = self.u.transitions.underline(i);
                self.f.round(R(x + 6, 126, w - 12, 3), 1, GREEN, GREEN)
            }
            self.hit(r, op)
        }
        self.f.label(
            R(788, 79, 304, 49),
            &info.map_or_else(
                || "".into(),
                |s| {
                    if s.dpi == s.dpi_y {
                        tr_format!(
                            "{} DPI     ·     {} Hz",
                            "{} DPI     ·     {} Гц",
                            s.dpi,
                            s.rate
                        )
                    } else {
                        tr_format!(
                            "{} × {} DPI   ·   {} Hz",
                            "{} × {} DPI   ·   {} Гц",
                            s.dpi,
                            s.dpi_y,
                            s.rate
                        )
                    }
                },
            ),
            15,
            600,
            MUTED,
            DT_RIGHT,
        );
    }
    fn footer(&mut self) {
        self.f.rect(R(0, 669, WIDTH, 1), RIM);
        let (note, color) = if !self.u.message.is_empty() {
            (
                self.u.message.clone(),
                if self.u.error { WARN } else { GREEN },
            )
        } else if let Some(e) = &self.rt.sync_error {
            (
                tr_format!(
                    "Mouse settings not confirmed. {e}",
                    "Мышь не подтвердила настройки. {e}"
                ),
                WARN,
            )
        } else if !self.rt.blocked.is_empty() {
            (self.rt.blocked.clone(), WARN)
        } else {
            ("RAZER DEATHADDER V2 X HYPERSPEED".into(), DIM)
        };
        self.f.label(
            R(
                28,
                675,
                match self.u.tab {
                    0 | 1 => 760,
                    _ => 1068,
                },
                39,
            ),
            &note,
            14,
            400,
            color,
            DT_LEFT,
        );
        if self.u.tab == 0 {
            for (x, op, name) in [
                (996, Op::Undo, tr!("Undo", "Отменить")),
                (1044, Op::Redo, tr!("Redo", "Повторить")),
            ] {
                let redo = op == Op::Redo;
                let enabled = if self.u.tab == 0 {
                    self.u.bindings.peek(self.index, redo).is_some()
                } else {
                    self.ed.can_restore(redo)
                };
                let rect = R(x, 679, 42, 36);
                let fg = if enabled { TEXT } else { 0x808692 };
                let bg = if !enabled {
                    BG
                } else if self.u.pressed == Some(op) {
                    PANEL
                } else if self.hover(op) {
                    EDGE
                } else {
                    RAISED
                };
                self.f
                    .round(rect, CONTROL_RADIUS, bg, if enabled { bg } else { RIM });
                history_arrow(self.f, x + 21, 697, redo, fg);
                self.tip(rect, op, name);
                if enabled {
                    self.hit(rect, op);
                }
            }
        }
    }
    fn buttons(&mut self) {
        let layer = self.u.layer;
        let n = self.u.button;
        let row = &self.p.binds[layer];
        let a = &row[n];
        self.f.rect(R(0, 129, 370, 540), PANEL);
        self.f.rect(R(710, 129, 410, 540), PANEL);
        for (i, name) in [tr!("Standard", "Основной"), "HyperShift"]
            .iter()
            .enumerate()
        {
            self.btn(
                R(24 + 142 * i as i32, 155, 136, 40),
                Op::Layer(i),
                name,
                if layer == i {
                    Style::Green
                } else {
                    Style::Quiet
                },
            )
        }
        let hot = self.hover(Op::ShiftHelp);
        help_icon(self.f, hot);
        self.hit(R(308, 155, 38, 40), Op::ShiftHelp);
        for (order, i) in [6, 5, 4, 7, 8, 0, 1, 3, 2].into_iter().enumerate() {
            let act = &row[i];
            let y = 211
                + order as i32 * 45
                + if order >= 7 {
                    24
                } else if order >= 5 {
                    12
                } else {
                    0
                };
            if order == 5 || order == 7 {
                self.f.rect(R(28, y - 8, 312, 1), EDGE);
            }
            let r = R(18, y, 334, 43);
            let op = Op::Button(i);
            let sel = n == i;
            let live = self.rt.active() && (self.rt.engine.held(i) || self.rt.engine.running(i));
            if sel || self.hover(op) || live {
                let col = if sel || live { DEEP } else { RAISED };
                self.f.round(r, 4, col, if live { GREEN } else { col });
            }
            self.f.center(
                R(25, y + 8, 40, 27),
                short_labels()[i],
                14,
                if sel || live { GREEN } else { DIM },
            );
            let label = [
                tr!("Top front", "Верхняя передняя"),
                tr!("Top rear", "Верхняя задняя"),
                tr!("Side back", "Боковая назад"),
                tr!("Side forward", "Боковая вперёд"),
                tr!("Wheel click", "Нажатие колеса"),
                tr!("Right button", "Правая кнопка"),
                tr!("Left button", "Левая кнопка"),
                tr!("Scroll up", "Колесо вверх"),
                tr!("Scroll down", "Колесо вниз"),
            ][i];
            self.f.label(
                R(70, y, 147, 43),
                label,
                15,
                500,
                if sel { GREEN } else { TEXT },
                DT_LEFT,
            );
            self.f.end(
                R(220, y, 118, 43),
                &if matches!(act, Action::Default) && i >= 2 {
                    tr!("Default", "Стандарт").to_string()
                } else {
                    act.title(i)
                },
                14,
                if sel {
                    GREEN
                } else if matches!(act, Action::Default) {
                    DIM
                } else {
                    TEXT
                },
            );
            self.hit(r, op);
        }
        if self.rt.engine.shift() || self.u.layer == 1 {
            self.f.center(R(388, 148, 300, 28), "HyperShift", 16, GREEN);
        }
        let x = 400;
        let y = 178;
        self.f
            .image(R(x, y, MW, MH), &self.u.art.pixels, MW * 2, MH * 2);
        // Hit-test the larger shells first so M1, M2 and the wheel win overlaps.
        for (i, r) in [
            (6, R(463, 192, 60, 119)),
            (5, R(554, 192, 67, 119)),
            (4, R(523, 219, 30, 56)),
            (0, R(436, 213, 23, 30)),
            (1, R(446, 243, 23, 32)),
            (2, R(444, 331, 23, 62)),
            (3, R(444, 279, 23, 52)),
        ] {
            self.hit(r, Op::Button(i));
        }
        for (i, (ax, ay, bx, by)) in [
            (448, 230, 408, 208),
            (459, 255, 408, 258),
            (456, 362, 408, 365),
            (454, 305, 408, 312),
            (538, 247, 670, 260),
            (580, 279, 670, 387),
            (500, 285, 408, 442),
            (538, 224, 670, 202),
            (538, 270, 670, 317),
        ]
        .into_iter()
        .enumerate()
        {
            let hot = self.hover(Op::Button(i));
            let live = self.rt.active() && (self.rt.engine.held(i) || self.rt.engine.running(i));
            let selected = n == i || live || hot;
            let color = if selected { GREEN } else { 0x828282 };
            let bx2 = if bx < ax { bx + 21 } else { bx - 21 };
            self.f
                .line(ax, ay, bx2, by, color, if selected { 2 } else { 1 });
            self.f.dot(
                ax,
                ay,
                if selected { 4 } else { 3 },
                if selected { TEXT } else { color },
            );
            let r = R(bx - 21, by - 14, 42, 28);
            if selected {
                self.f.round(r, CONTROL_RADIUS, GREEN, GREEN);
            }
            self.f
                .center(r, short_labels()[i], 14, if selected { INK } else { MUTED });
            self.hit(r, Op::Button(i));
        }
        let title = [
            tr!("M1 · Front", "M1 · Передняя"),
            tr!("M2 · Rear", "M2 · Задняя"),
            tr!("M4 · Back", "M4 · Назад"),
            tr!("M5 · Forward", "M5 · Вперёд"),
            tr!("Wheel click", "Нажатие колеса"),
            tr!("Right button", "Правая кнопка"),
            tr!("Left button", "Левая кнопка"),
            tr!("Scroll up", "Прокрутка вверх"),
            tr!("Scroll down", "Прокрутка вниз"),
        ][n];
        self.f.bold(734, 152, 288, title, 22, TEXT);
        self.field(R(734, 211, 340, 39), Op::Kind, a.kind());
        match a {
            Action::Macro(name, mode) => {
                self.f.t(
                    734,
                    254,
                    340,
                    tr!("Macro name", "Название макроса"),
                    14,
                    MUTED,
                );
                self.field(R(734, 281, 290, 39), Op::ChooseMacro, name);
                self.f
                    .t(734, 325, 340, tr!("Playback", "Воспроизведение"), 14, MUTED);
                let count = matches!(mode, Mode::Count(_));
                self.field(
                    R(734, 352, if count { 251 } else { 340 }, 39),
                    Op::Play,
                    &mode.label(),
                );
                if let Mode::Count(x) = mode {
                    self.btn(
                        R(996, 352, 78, 39),
                        Op::Count,
                        &format!("×{x}"),
                        Style::Normal,
                    )
                }
                self.btn(
                    R(1032, 281, 42, 39),
                    Op::ToMacro,
                    tr!("Open in editor", "Открыть в редакторе"),
                    Style::Green,
                );
            }
            Action::Default | Action::Off | Action::Shift => {
                if matches!(a, Action::Default) && n < 2 && !self.p.multi_dpi() {
                    self.f.t(
                        734,
                        265,
                        340,
                        tr!("DPI stages are off", "Уровни DPI выключены"),
                        14,
                        MUTED,
                    );
                }
            }
            _ => {
                self.f
                    .t(735, 255, 335, tr!("Action", "Действие"), 14, MUTED);
                let op = match a.base_action() {
                    Action::Launch(_) => Op::ChooseProgram,
                    Action::NextProfile | Action::PreviousProfile | Action::Go(_) => {
                        Op::ChooseProfile
                    }
                    Action::Keys(_) => Op::Key,
                    Action::Text(_) => Op::Text,
                    Action::Media(_) => Op::ChooseMedia,
                    Action::DpiWheel | Action::Clutch(_) | Action::Dpi(_) => Op::ChooseDpi,
                    _ => Op::ChooseMouse,
                };
                let name = if let Action::Text(t) = a {
                    t.clone()
                } else {
                    a.title(n)
                };
                self.field(R(734, 282, 340, 41), op, &name);
                if let Action::Clutch(v) = a {
                    self.btn(
                        R(734, 336, 340, 40),
                        Op::ClutchVal,
                        &tr_format!("Edit   ·   {v} DPI", "Изменить   ·   {v} DPI"),
                        Style::Normal,
                    )
                }
                if n < 7 && a.base_action().can_repeat() {
                    self.toggle(
                        R(734, 328, 340, 40),
                        Op::Turbo,
                        tr!("Turbo while held", "Turbo при удержании"),
                        matches!(a, Action::Turbo(..)),
                    );
                    if let Action::Turbo(_, rate) = a {
                        self.f.t(
                            734,
                            378,
                            219,
                            tr!("Repeats per second", "Повторов в секунду"),
                            15,
                            MUTED,
                        );
                        self.btn(
                            R(970, 371, 104, 39),
                            Op::TurboRate,
                            &rate.to_string(),
                            Style::Normal,
                        );
                    }
                }
            }
        }
        self.btn(
            R(1032, 148, 42, 36),
            Op::Reset,
            tr!("Reset assignment", "Сбросить назначение"),
            Style::Quiet,
        );
        self.sensitivity();
    }
}

impl View<'_> {
    fn event_row(&mut self, j: usize, y: i32, sel: bool, dragging: bool) {
        let step = &self.ed.draft.steps[j];
        let op = Op::SelectStep(j);
        let bg = if sel {
            DEEP
        } else if !dragging && self.hover(op) {
            RAISED
        } else {
            BG
        };
        if bg != BG && !dragging {
            self.f.rect(row_rect(y), bg);
        }
        if !sel || !dragging {
            self.f
                .rect(R(ROW_LEFT, y + ROW_HEIGHT - 1, ROW_WIDTH, 1), RIM);
        }
        if let Step::Delay(ms) = *step {
            event_icon(self.f, 330, y + 20, *step, bg);
            if self.u.editing_delay() && j == self.ed.focus {
                self.f
                    .round(R(352, y + 4, 98, 32), CONTROL_RADIUS, BG, EDGE);
                self.f.t(458, y + 7, 90, tr!("s", "с"), 15, TEXT);
            } else {
                let label = seconds(ms as u64);
                self.f.label(
                    R(354, y, 156, ROW_HEIGHT),
                    &label,
                    15,
                    500,
                    if sel { GREEN } else { TEXT },
                    DT_LEFT,
                );
                if !dragging && self.hover(op) {
                    self.f
                        .rect(R(354, y + 30, label.chars().count() as i32 * 7, 1), GREEN);
                }
            }
        } else {
            event_icon(self.f, 330, y + 20, *step, bg);
            let label = if step.edge().is_some() {
                step.desc()
            } else {
                format!("{}  {}", step.verb(), step.desc())
            };
            self.f.label(
                R(354, y, 704, ROW_HEIGHT),
                &label,
                15,
                500,
                if matches!(step, Step::Review(..)) {
                    WARN
                } else if sel {
                    GREEN
                } else {
                    TEXT
                },
                DT_LEFT,
            );
        }
    }
    fn macros(&mut self) {
        let d = &self.ed.draft;
        self.f.rect(R(0, 129, WIDTH, 68), PANEL);
        self.field(
            R(24, 143, 275, 40),
            Op::MacroPick,
            &format!("{}{}", d.name, if self.ed.dirty { "  •" } else { "" }),
        );
        for (x, op, label) in [
            (307, Op::MacroNew, tr!("Create macro", "Создать макрос")),
            (
                352,
                Op::MacroActions,
                tr!("Macro actions", "Действия с макросом"),
            ),
            (410, Op::MacroSearch, tr!("Search macros", "Поиск макросов")),
            (
                455,
                Op::MacroSort,
                tr!("Sort macros", "Сортировка макросов"),
            ),
        ] {
            self.btn(R(x, 144, 40, 38), op, label, Style::Quiet);
        }
        self.f.rect(R(401, 152, 1, 22), EDGE);
        self.f.rect(R(0, 197, WIDTH, 472), PANEL);
        self.f.round(R(24, 213, 254, 440), 4, BG, BG);
        self.f.round(R(294, 213, 802, 440), 4, BG, BG);
        self.f.bold(44, 226, 209, tr!("Add", "Добавить"), 17, TEXT);
        self.f.rect(R(42, 260, 218, 1), RIM);
        for (row, (id, label, icon, color)) in [
            (0, tr!("Delay", "Пауза"), "\u{e823}", MUTED),
            (1, tr!("Key", "Клавиша"), "\u{e765}", GREEN),
            (2, tr!("Mouse button", "Кнопка мыши"), "\u{e962}", 0xffa339),
            (8, tr!("Scroll", "Прокрутка"), "\u{e8cb}", 0xffa339),
            (
                10,
                tr!("Mouse movement", "Движение мыши"),
                "\u{e7c2}",
                0xffa339,
            ),
            (3, tr!("Macro", "Макрос"), "\u{e8a7}", GREEN),
            (
                4,
                tr!("Launch program", "Запуск программы"),
                "\u{e8a1}",
                BLUE,
            ),
            (5, tr!("Command", "Команда"), "\u{e756}", BLUE),
            (7, tr!("Text", "Текст"), "\u{e8d2}", BLUE),
            (6, tr!("Loop", "Цикл"), "\u{e8ee}", 0xc6a0ff),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 266 + row as i32 * 38;
            let op = Op::QuickAdd(id);
            let r = R(32, y, 238, 36);
            let split = matches!(id, 1 | 2 | 10);
            if self.hover(op) || self.hover(Op::Edges(id)) {
                self.f.round(r, CONTROL_RADIUS, RAISED, RAISED);
            }
            self.f.center(R(40, y, 25, 36), icon, 17, color);
            self.f
                .label(R(77, y, 183, 36), label, 15, 500, TEXT, DT_LEFT);
            self.hit(R(32, y, if split { 198 } else { 238 }, 36), op);
            if split || id == 8 {
                let arrow = R(230, y, 40, 36);
                let edge = Op::Edges(id);
                let c = if self.hover(edge) { GREEN } else { MUTED };
                self.f.line(244, y + 16, 249, y + 21, c, 2);
                self.f.line(249, y + 21, 254, y + 16, c, 2);
                if split {
                    self.hit(arrow, edge);
                    self.tip(
                        arrow,
                        edge,
                        if id == 10 {
                            tr!("Coordinate mode", "Режим координат")
                        } else {
                            tr!("Press or release", "Нажатие или отпускание")
                        },
                    );
                }
            }
        }
        let selected = self.ed.selection().len();
        self.f
            .bold(316, 229, 134, tr!("Events", "События"), 18, TEXT);
        event_icon(self.f, 438, 242, Step::Delay(0), BG);
        let duration = if d.structured() {
            d.expand(&self.b.macros)
                .map(|m| seconds(m.duration()))
                .unwrap_or_else(|_| "—".into())
        } else {
            seconds(d.duration())
        };
        self.f
            .label(R(458, 224, 125, 36), &duration, 15, 500, MUTED, DT_LEFT);
        let record = R(594, 224, 158, 36);
        self.f.round(
            record,
            CONTROL_RADIUS,
            if self.hover(Op::Record) { EDGE } else { RAISED },
            EDGE,
        );
        let external_label = tr_format!("Record · F{}", "Запись · F{}", self.ed.rec_key);
        self.f.dot(612, 242, 5, 0xff5151);
        self.f.center(
            R(623, 224, 124, 36),
            if self.ed.external {
                &external_label
            } else {
                tr!("Record", "Записать")
            },
            15,
            TEXT,
        );
        self.hit(record, Op::Record);
        self.tip(
            record,
            Op::Record,
            if self.ed.external {
                tr!(
                    "Prepare to record in another window",
                    "Подготовить запись в другом окне"
                )
            } else {
                tr!("Start recording", "Начать запись")
            },
        );
        let opts = R(754, 224, 36, 36);
        self.f.round(
            opts,
            CONTROL_RADIUS,
            if self.hover(Op::RecOptions) {
                EDGE
            } else {
                RAISED
            },
            EDGE,
        );
        self.f.line(767, 240, 772, 245, TEXT, 2);
        self.f.line(772, 245, 777, 240, TEXT, 2);
        self.hit(opts, Op::RecOptions);
        self.tip(
            opts,
            Op::RecOptions,
            tr!("Recording options", "Параметры записи"),
        );
        for (x, op, title) in [
            (803, Op::Undo, tr!("Undo", "Отменить")),
            (847, Op::Redo, tr!("Redo", "Повторить")),
        ] {
            let redo = op == Op::Redo;
            let enabled =
                self.ed.can_restore(redo) || (!redo && self.u.undo_delete && !self.ed.dirty);
            let r = R(x, 224, 40, 36);
            if enabled {
                if self.hover(op) {
                    self.f.round(r, CONTROL_RADIUS, RAISED, RAISED)
                }
                self.hit(r, op);
            }
            history_arrow(
                self.f,
                x + 20,
                242,
                redo,
                if enabled { TEXT } else { 0x686868 },
            );
            self.tip(r, op, title);
        }
        let save = R(909, 224, 167, 36);
        self.f.round(
            save,
            CONTROL_RADIUS,
            if self.hover(Op::MacroSave) {
                0x70e94b
            } else {
                GREEN
            },
            GREEN,
        );
        self.f.center(save, tr!("Save", "Сохранить"), 15, INK);
        self.hit(save, Op::MacroSave);
        self.tip(
            save,
            Op::MacroSave,
            tr!("Save macro   Ctrl+S", "Сохранить макрос   Ctrl+S"),
        );
        self.f.rect(R(294, 271, 802, 1), RIM);
        if d.steps.is_empty() {
            self.f.center(
                R(305, 402, 780, 36),
                tr!(
                    "Add an event on the left or start recording",
                    "Добавьте событие слева или начните запись"
                ),
                17,
                MUTED,
            );
        }
        let drag = self
            .u
            .step_drag
            .as_ref()
            .filter(|v| v.active && v.rows.end <= d.steps.len());
        let top = self.ed.scroll;
        for j in top..(top + 8).min(d.steps.len()) {
            self.hit(
                row_rect(276 + (j - top) as i32 * ROW_HEIGHT),
                Op::SelectStep(j),
            );
        }
        if let Some(v) = drag {
            let clip = R(296, 272, 784, 326).native(self.f.scale);
            let dc = unsafe {
                let id = SaveDC(self.f.dc);
                IntersectClipRect(self.f.dc, clip.left, clip.top, clip.right, clip.bottom);
                id
            };
            let count = v.rows.len();
            // Index the remaining rows without the lifted block. A fractional gap
            // moves the neighbouring rows without changing the hit rectangles.
            for i in top.saturating_sub(count + 1)..(top + 9).min(d.steps.len() - count) {
                let j = if i < v.rows.start { i } else { i + count };
                let shift = (i as f64 + 1. - v.gap).clamp(0., 1.) * count as f64;
                let y = 276 + ((i as f64 - top as f64 + shift) * 40.).round() as i32;
                if (235..598).contains(&y) {
                    self.event_row(j, y, false, true);
                }
            }
            let dest = v.destination(top, d.steps.len());
            let line = 276 + (dest as i32 - top as i32) * 40;
            if v.inside {
                self.f.rect(R(ROW_LEFT, line - 1, ROW_WIDTH, 1), GREEN);
            }
            let lift = v.y - v.grab;
            let height = count as i32 * ROW_HEIGHT;
            self.f
                .rect(R(ROW_LEFT, lift + 3, ROW_WIDTH, height), 0x060606);
            self.f.rect(
                R(ROW_LEFT, lift - 1, ROW_WIDTH, height + 1),
                if v.inside { GREEN } else { DIM },
            );
            self.f
                .rect(R(ROW_LEFT + 1, lift, ROW_WIDTH - 2, height - 1), DEEP);
            for (i, j) in v.rows.clone().enumerate() {
                let y = lift + i as i32 * 40;
                if (235..598).contains(&y) {
                    self.event_row(j, y, true, true);
                    for k in 0..3 {
                        for x in [1051, 1057] {
                            self.f.dot(x, y + 13 + k * 6, 1, GREEN);
                        }
                    }
                }
            }
            unsafe {
                RestoreDC(self.f.dc, dc);
            }
        } else {
            for j in top..(top + 8).min(d.steps.len()) {
                self.event_row(
                    j,
                    276 + (j - top) as i32 * 40,
                    self.ed.selection().contains(&j),
                    false,
                );
            }
        }
        if d.steps.len() > 8 {
            let len = d.steps.len() as i32;
            self.f.round(R(1083, 276, 4, 318), 2, RIM, RIM);
            let h = (2544 / len).max(14);
            self.f.round(
                R(
                    1083,
                    276 + (318 - h) * self.ed.scroll as i32 / (len - 8),
                    4,
                    h,
                ),
                2,
                DIM,
                DIM,
            );
        }
        self.f.rect(R(294, 599, 802, 1), RIM);
        self.field(
            R(312, 607, 214, 38),
            Op::Group,
            &if selected > 1 {
                tr_format!("Selected  {selected}", "Выделено  {selected}")
            } else {
                tr!("Group actions", "Действия с блоком").into()
            },
        );
        for (x, op, title) in [
            (832, Op::Edit, tr!("Edit event", "Изменить событие")),
            (880, Op::Move(-1), tr!("Move up", "Переместить выше")),
            (924, Op::Move(1), tr!("Move down", "Переместить ниже")),
            (981, Op::Remove, tr!("Delete event", "Удалить событие")),
            (1025, Op::Clear, tr!("Clear list", "Очистить список")),
        ] {
            self.btn(
                R(x, 608, 40, 36),
                op,
                title,
                if matches!(op, Op::Clear | Op::Remove) {
                    Style::Warn
                } else {
                    Style::Normal
                },
            );
        }
    }
    fn sensitivity(&mut self) {
        let p = self.p;
        let dpi = self.u.sliding.unwrap_or_else(|| p.dpi());
        self.f.rect(R(734, 425, 340, 1), EDGE);
        self.f.bold(
            734,
            444,
            164,
            tr!("Sensitivity", "Чувствительность"),
            17,
            TEXT,
        );
        self.btn(R(901, 438, 34, 34), Op::DpiDelta(-100), "−", Style::Normal);
        self.btn(R(1040, 438, 34, 34), Op::DpiDelta(100), "+", Style::Normal);
        let val = R(938, 438, 99, 34);
        self.f.center(
            val,
            &if p.y_stages[p.stage].is_some() {
                format!("X  {dpi}")
            } else {
                format!("{dpi} DPI")
            },
            16,
            GREEN,
        );
        self.hit(val, Op::DpiValue);
        let R(x, y, w, h) = DPI_TRACK;
        let mid = y + h / 2;
        let offset = |d: u16| ((d as i32 - 100) * w + 6950) / 13900;
        let bar = offset(dpi);
        self.f.round(R(x, mid - 2, w, 4), 2, EDGE, EDGE);
        self.f.round(R(x, mid - 2, bar.max(2), 4), 2, GREEN, GREEN);
        if p.multi_dpi() {
            for d in p.stages.iter().take(p.count) {
                let at = offset(*d);
                if (at - bar).abs() > 10 {
                    self.f.dot(x + at, mid, 3, TEXT);
                }
            }
        }
        self.f.dot(x + bar, mid, 8, GREEN);
        self.f.dot(x + bar, mid, 3, INK);
        self.hit(R(x - 10, y, w + 20, h), Op::DpiSlide);
        self.toggle(
            R(734, 517, 148, 34),
            Op::Stages,
            tr!("DPI stages", "Уровни DPI"),
            p.multi_dpi(),
        );
        let independent = p.y_stages[p.stage].is_some();
        self.btn(
            R(892, 517, 96, 34),
            Op::Axes,
            &if independent {
                format!("Y  {}", p.dpi_y())
            } else {
                "X / Y".into()
            },
            if independent {
                Style::Green
            } else {
                Style::Normal
            },
        );
        if p.multi_dpi() {
            self.field(R(997, 517, 77, 34), Op::StageCount, &p.count.to_string());
            for i in 0..p.count {
                let left = 734 + i as i32 * 346 / p.count as i32;
                let right = 734 + (i + 1) as i32 * 346 / p.count as i32 - 6;
                let sel = i == p.stage;
                let d = if sel { dpi } else { p.stages[i] };
                self.btn(
                    R(left, 561, right - left, 34),
                    Op::DpiStep(i),
                    &d.to_string(),
                    if sel { Style::Green } else { Style::Normal },
                );
            }
        }
        let row = if p.multi_dpi() { 610 } else { 566 };
        self.f.t(
            734,
            row + 4,
            132,
            tr!("Polling rate", "Частота опроса"),
            14,
            MUTED,
        );
        for (i, n) in [125, 500, 1000].into_iter().enumerate() {
            self.btn(
                R(862 + i as i32 * 72, row, 68, 34),
                Op::Rate(n),
                &tr_format!("{n} Hz", "{n} Гц"),
                if p.rate == n {
                    Style::Green
                } else {
                    Style::Normal
                },
            );
        }
        if self.rt.pending().is_none() && self.rt.sync_error.is_some() {
            self.f.t(
                734,
                644,
                340,
                tr!(
                    "Mouse did not confirm changes",
                    "Мышь не подтвердила изменения"
                ),
                13,
                WARN,
            );
        }
    }
    fn profiles(&mut self) {
        self.f.rect(R(0, 129, 404, 540), PANEL);
        self.f.bold(
            44,
            166,
            221,
            &tr_format!("Profiles · {}", "Профили · {}", self.b.profiles.len()),
            21,
            TEXT,
        );
        self.btn(
            R(332, 161, 40, 40),
            Op::AllProfiles,
            tr!("Export all profiles", "Экспортировать все профили"),
            Style::Quiet,
        );
        for (i, p) in self
            .b
            .profiles
            .iter()
            .enumerate()
            .skip(self.u.profile_scroll)
            .take(10)
        {
            let y = 215 + (i - self.u.profile_scroll) as i32 * 42;
            let op = Op::PickProfile(i);
            let r = R(37, y, 336, 39);
            let sel = self.index == i;
            if sel || self.hover(op) {
                let c = if sel { DEEP } else { RAISED };
                self.f.round(r, CONTROL_RADIUS, c, c)
            }
            if sel {
                self.f.dot(55, y + 19, 4, GREEN)
            }
            self.f.label(
                R(70, y, 288, 39),
                &p.name,
                15,
                500,
                if sel { GREEN } else { TEXT },
                DT_LEFT,
            );
            self.hit(r, op);
        }
        if self.b.profiles.len() > 10 {
            let h = 4150 / self.b.profiles.len() as i32;
            self.f.round(
                R(
                    381,
                    215 + (415 - h) * self.u.profile_scroll as i32
                        / (self.b.profiles.len() as i32 - 10),
                    4,
                    h,
                ),
                2,
                DIM,
                DIM,
            )
        }
        self.f.bold(435, 167, 360, &self.p.name, 24, TEXT);
        self.f.end(
            R(799, 165, 271, 37),
            &tr_format!(
                "{} DPI    •    {} Hz",
                "{} DPI    •    {} Гц",
                self.p.dpi_label(),
                self.p.rate
            ),
            15,
            MUTED,
        );
        for (x, w, op, label) in [
            (435, 42, Op::ProfileName, tr!("Rename", "Переименовать")),
            (483, 42, Op::ProfileCopy, tr!("Duplicate", "Создать копию")),
            (
                541,
                42,
                Op::ProfileImport,
                tr!("Import profile", "Импорт профиля"),
            ),
            (
                589,
                42,
                Op::FromSynapse,
                tr!("Import from Synapse", "Импорт из Synapse"),
            ),
            (
                637,
                42,
                Op::ProfileExport,
                tr!("Export profile", "Экспорт профиля"),
            ),
            (
                695,
                42,
                Op::ProfileDelete,
                tr!("Delete profile", "Удалить профиль"),
            ),
        ] {
            self.btn(
                R(x, 221, w, 36),
                op,
                label,
                if op == Op::FromSynapse {
                    Style::Green
                } else if op == Op::ProfileDelete {
                    Style::Warn
                } else {
                    Style::Normal
                },
            )
        }
        self.f.rect(R(435, 282, 635, 1), EDGE);
        self.toggle(
            R(435, 296, 635, 40),
            Op::Auto,
            tr!("Switch profile for games", "Переключение профиля для игры"),
            self.p.game_switch,
        );
        if !self.p.game_switch {
            return;
        }
        self.profile_links();
    }
    fn profile_links(&mut self) {
        let active = !self.u.search.is_null();
        self.f.round(
            R(435, 368, 635, 38),
            CONTROL_RADIUS,
            BG,
            if !active && self.hover(Op::GameSearch) {
                GREEN
            } else {
                EDGE
            },
        );
        self.f.round(R(449, 378, 14, 14), 7, BG, MUTED);
        self.f.line(461, 390, 466, 395, MUTED, 2);
        if !active {
            let blank = self.u.query.is_empty();
            self.f.center(
                SEARCH_EDIT,
                if blank {
                    tr!("Search games or profiles", "Поиск игры или профиля")
                } else {
                    &self.u.query
                },
                17,
                if blank { DIM } else { 0xffffff },
            );
        }
        let clear = !self.u.query.is_empty() || active;
        self.hit(
            R(435, 368, if clear { 597 } else { 635 }, 38),
            Op::GameSearch,
        );
        if clear {
            let r = R(1032, 368, 38, 38);
            self.f.center(
                r,
                "×",
                22,
                if self.hover(Op::ClearSearch) {
                    TEXT
                } else {
                    MUTED
                },
            );
            self.hit(r, Op::ClearSearch);
        }
        let games = self.u.game_rows(self.b, self.index);
        if games.is_empty() {
            self.f.center(
                R(435, 494, 635, 38),
                if self.u.scanning {
                    tr!("Finding games…", "Поиск игр…")
                } else if !self.u.query.is_empty() {
                    tr!("No matches", "Ничего не найдено")
                } else {
                    tr!("No games found", "Игры не найдены")
                },
                16,
                MUTED,
            );
            return;
        }
        let bar = GameScroll::new(games.len(), self.u.link_scroll);
        let right = if bar.max > 0 {
            let active = self.hover(Op::GameBar) || self.u.scroll_grab.is_some();
            let w = if active { 6 } else { 4 };
            self.f
                .round(R(1060, GAME_TRACK.1, 4, GAME_TRACK.3), 2, RIM, RIM);
            let c = if active { GREEN } else { DIM };
            self.f
                .round(R(1062 - w / 2, bar.y, w, bar.height), w / 2, c, c);
            self.hit(GAME_TRACK, Op::GameBar);
            1046
        } else {
            1070
        };
        for (row, &i) in games
            .iter()
            .skip(bar.top)
            .take(crate::games::PROFILE_PAGE)
            .enumerate()
        {
            let y = 420 + row as i32 * 46;
            let g = &self.u.games[i];
            let owner = g.linked(self.b);
            let mine = owner == Some(self.index);
            let op = Op::LinkGame(i);
            let hot = self.hover(op);
            if mine || hot {
                let bg = if mine { DEEP } else { PANEL };
                self.f
                    .round(R(435, y, right - 435, 42), CONTROL_RADIUS, bg, bg);
            }
            g.draw_icon(self.f, R(444, y + 6, 30, 30));
            self.f
                .label(R(487, y, right - 762, 42), &g.name, 15, 500, TEXT, DT_LEFT);
            let link = owner.map_or(tr!("No profile", "Без профиля"), |i| {
                self.b.profiles[i].name.as_str()
            });
            self.f.end(
                R(right - 258, y, 192, 42),
                link,
                14,
                if mine {
                    GREEN
                } else if owner.is_some() {
                    MUTED
                } else {
                    DIM
                },
            );
            let r = R(right - 49, y + 3, 43, 36);
            let (bg, fg) = match (mine, hot) {
                (true, true) => (0x49272b, RED),
                (true, false) => (0x244619, GREEN),
                (false, true) => (GREEN, INK),
                (false, false) => (RAISED, GREEN),
            };
            let bg = if self.u.pressed == Some(op) {
                mix(bg, BG, 50)
            } else {
                bg
            };
            self.f.round(r, CONTROL_RADIUS, bg, bg);
            self.f.line(right - 34, y + 21, right - 22, y + 21, fg, 2);
            if !mine {
                self.f.line(right - 28, y + 15, right - 28, y + 27, fg, 2);
            }
            self.hit(r, op);
        }
    }
    fn device(&mut self) {
        self.f.rect(R(0, 129, 560, 540), PANEL);
        self.f
            .bold(40, 155, 491, "DeathAdder V2 X HyperSpeed", 23, TEXT);
        if !self.rt.active() && !self.rt.blocked.is_empty() {
            self.btn(
                R(40, 210, 480, 42),
                Op::Recover,
                tr!("Reconnect", "Восстановить подключение"),
                Style::Normal,
            );
        }
        let settings = if !self.rt.active() && !self.rt.blocked.is_empty() {
            276
        } else {
            205
        };
        self.f.rect(R(40, settings, 480, 1), EDGE);
        self.f.bold(
            40,
            settings + 23,
            480,
            tr!("Startup and notifications", "Запуск и уведомления"),
            19,
            TEXT,
        );
        for (i, (what, label, value)) in [
            (
                Op::Startup,
                tr!("Start with Windows", "Запускать с Windows"),
                self.u.startup,
            ),
            (
                Op::StartTray,
                tr!("Start in system tray", "Запускать в трее"),
                self.b.start_tray,
            ),
            (
                Op::CloseToTray,
                tr!(
                    "Close to system tray",
                    "Скрывать в трей при нажатии на крестик"
                ),
                self.b.close_to_tray,
            ),
            (
                Op::NotifyTray,
                tr!(
                    "Notify when hidden in the tray",
                    "Уведомлять о сворачивании в трей"
                ),
                self.b.notify_tray,
            ),
            (
                Op::NotifyGame,
                tr!(
                    "Show active profile in games",
                    "Показывать активный профиль в игре"
                ),
                self.b.notify_game,
            ),
            (
                Op::Notify,
                tr!("Show low battery alerts", "Уведомлять о низком заряде мыши"),
                self.b.notifications,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            self.toggle(
                R(40, settings + 70 + 46 * i as i32, 480, 40),
                what,
                label,
                value,
            );
        }
        self.f.bold(
            594,
            155,
            475,
            tr!("Power saving", "Энергосбережение"),
            23,
            TEXT,
        );
        self.f.rect(R(594, 446, 475, 1), EDGE);
        self.f
            .bold(594, 470, 475, tr!("Language", "Язык"), 19, TEXT);
        self.field(
            R(594, 513, 475, 42),
            Op::Language,
            if self.b.language == crate::i18n::Language::Russian {
                "Русский"
            } else {
                "English"
            },
        );
        self.f.t(
            594,
            228,
            470,
            tr!("Sleep after inactivity", "Сон при бездействии"),
            15,
            MUTED,
        );
        self.field(
            R(594, 260, 475, 42),
            Op::PowerIdle,
            &tr_format!("After {} min", "Через {} мин", self.u.idle / 60),
        );
        self.f.t(
            594,
            332,
            450,
            tr!("Low power threshold", "Порог энергосбережения"),
            15,
            MUTED,
        );
        self.field(
            R(594, 364, 475, 42),
            Op::PowerLow,
            &format!("{}%", self.u.low),
        );
    }
}

impl View<'_> {
    fn draw(&mut self) {
        self.header();
        match self.u.tab {
            0 => self.buttons(),
            1 => self.macros(),
            2 => self.profiles(),
            _ => self.device(),
        }
        self.footer();
        if let Some(r) = &self.ed.recording {
            self.hits.clear();
            self.f.rect(R(0, 0, WIDTH, HEIGHT), BG);
            if self.ed.external {
                self.f.center(
                    R(100, 174, 920, 60),
                    tr!("Record in another window", "Запись в другом окне"),
                    30,
                    TEXT,
                );
                self.f.center(
                    R(100, 265, 920, 36),
                    &tr_format!(
                        "Switch to the target app and press F{}.",
                        "Перейдите в нужное приложение и нажмите F{}.",
                        self.ed.rec_key
                    ),
                    20,
                    GREEN,
                );
                self.f.center(
                    R(100, 317, 920, 34),
                    tr!(
                        "Only keyboard and mouse input in that window will be recorded.",
                        "Запишутся нажатия клавиш и мыши только в выбранном окне."
                    ),
                    17,
                    TEXT,
                );
                self.f.center(R(84,365,952,34),&tr_format!("F{} stops recording. Esc cancels. Switching windows or reaching two minutes stops recording.","F{} завершит запись. Esc отменит. При смене окна или через две минуты запись остановится.",self.ed.rec_key),16,MUTED);
                self.f.center(
                    R(100, 415, 920, 34),
                    tr!(
                        "Do not enter passwords or personal data.",
                        "Не вводите пароли и личные данные."
                    ),
                    16,
                    WARN,
                );
                self.btn(
                    R(445, 536, 230, 48),
                    Op::RecCancel,
                    tr!("Cancel   Esc", "Отменить   Esc"),
                    Style::Normal,
                );
                return;
            }
            self.f.round(R(24, 24, 1072, 676), 4, PANEL, 0x496457);
            if r.remaining > 0 {
                self.f.center(
                    R(90, 187, 940, 48),
                    tr!("Recording starts in", "До начала записи"),
                    26,
                    TEXT,
                );
                self.f
                    .center(R(90, 246, 940, 140), &r.remaining.to_string(), 88, GREEN);
                self.f.center(
                    R(90, 405, 940, 40),
                    tr!(
                        "Keys and mouse movements are not being recorded yet",
                        "Клавиши и движения мыши пока не записываются"
                    ),
                    16,
                    MUTED,
                );
                self.btn(
                    R(445, 536, 230, 48),
                    Op::RecCancel,
                    tr!("Cancel   Esc", "Отменить   Esc"),
                    Style::Normal,
                );
                return;
            }
            self.f.dot(63, 64, 7, RED);
            self.f.bold(
                84,
                47,
                650,
                tr!("Recording macro", "Запись макроса"),
                23,
                TEXT,
            );
            self.f.end(R(700, 45, 368, 35), &events(r.len()), 17, GREEN);
            self.f.round(R(57, 107, 1005, 463), 4, HEADER, EDGE);
            self.f.center(
                R(75, 237, 970, 46),
                tr!(
                    "Press keys and mouse buttons here",
                    "Нажимайте клавиши и кнопки мыши здесь"
                ),
                26,
                TEXT,
            );
            self.f.center(
                R(75, 296, 970, 31),
                tr!(
                    "Do not enter passwords or personal data. Only this window is recorded.",
                    "Не вводите пароли и личные данные. Запись доступна только в этом окне."
                ),
                16,
                MUTED,
            );
            self.f.center(
                R(75, 340, 970, 32),
                if r.moves != crate::editor::Motion::Off {
                    tr!("Recording mouse movement", "Записываются движения мыши")
                } else {
                    tr!("Mouse movement is off", "Движения мыши не записываются")
                },
                15,
                GREEN,
            );
            self.f.center(
                R(75, 409, 970, 28),
                tr!(
                    "Switching windows stops recording.",
                    "При переходе в другое окно запись остановится."
                ),
                15,
                DIM,
            );
            self.btn(
                R(343, 602, 190, 48),
                Op::RecCancel,
                tr!("Cancel  ·  Esc", "Отменить  ·  Esc"),
                Style::Normal,
            );
            self.btn(
                R(548, 602, 234, 48),
                Op::RecStop,
                &tr_format!("Stop  ·  F{}", "Завершить  ·  F{}", self.ed.rec_key),
                Style::Good,
            );
        } else if self.u.editing_delay() {
            // The native edit field occupies the delay cell.
        } else if let Some(m) = &self.u.modal {
            self.hits.clear();
            self.f.round(R(283, 212, 554, 304), 4, BG, BG);
            self.f.round(R(292, 220, 536, 284), 4, PANEL, EDGE);
            let (title, hint, label) = match m {
                Modal::Prompt { title, hint, .. } => {
                    (title.as_str(), hint.as_str(), tr!("Save", "Сохранить"))
                }
                Modal::Confirm { title, hint, .. } => {
                    (title.as_str(), hint.as_str(), tr!("Continue", "Продолжить"))
                }
                Modal::Keys { .. } => (
                    tr!("Key or shortcut", "Клавиша или сочетание"),
                    tr!(
                        "Press the keys to assign. Esc cancels.",
                        "Нажмите нужные клавиши. Esc отменяет выбор."
                    ),
                    tr!("Assign", "Назначить"),
                ),
            };
            self.f.bold(330, 249, 464, title, 21, TEXT);
            self.f.t(330, 292, 464, hint, 15, MUTED);
            if matches!(m, Modal::Keys { .. } | Modal::Prompt { .. }) {
                self.f.round(EDIT_R, CONTROL_RADIUS, BG, EDGE);
            }
            if let Modal::Keys { keys, .. } = m {
                self.f.center(
                    EDIT_R,
                    &if keys.is_empty() {
                        tr!("Waiting for input", "Ожидание клавиши").into()
                    } else {
                        key_list(keys)
                    },
                    17,
                    0xffffff,
                );
            }
            self.btn(
                R(470, 430, 144, 43),
                Op::Cancel,
                tr!("Cancel", "Отмена"),
                Style::Normal,
            );
            self.btn(R(625, 430, 165, 43), Op::Ok, label, Style::Good);
        } else if let Some(list) = self.u.popup.as_ref().or(self.u.transitions.popup.as_ref()) {
            let anim = &self.u.transitions;
            let live = self.u.popup.is_some();
            if live {
                self.hits.clear();
            }
            let r = list.rect;
            let k = if anim.popup.is_none() {
                1.
            } else if live {
                anim.progress(anim.started, 120)
            } else {
                1. - anim.progress(anim.started, 88)
            };
            let h = ((r.3 + 9) as f64 * k).round() as i32;
            let clip = R(
                r.0 - 4,
                if list.above {
                    r.1 + r.3 + 6 - h
                } else {
                    r.1 - 3
                },
                r.2 + 8,
                h,
            )
            .native(self.f.scale);
            let dc = unsafe {
                let id = SaveDC(self.f.dc);
                IntersectClipRect(self.f.dc, clip.left, clip.top, clip.right, clip.bottom);
                id
            };
            self.f
                .round(R(r.0 - 4, r.1 - 3, r.2 + 8, r.3 + 9), 5, 0x090c0d, 0x090c0d);
            self.f.round(r, 4, RAISED, EDGE);
            for (i, t) in list.items.iter().enumerate().skip(list.scroll).take(10) {
                let item = R(
                    r.0 + 5,
                    r.1 + 6 + (i - list.scroll) as i32 * 34,
                    r.2 - 10,
                    33,
                );
                let op = Op::Choice(i);
                let sel = list.chosen == i;
                if sel || self.hover(op) {
                    let bg = if self.hover(op) { EDGE } else { DEEP };
                    self.f.round(item, CONTROL_RADIUS, bg, bg);
                }
                self.f.label(
                    R(item.0 + 11, item.1, item.2 - 23, 33),
                    t,
                    15,
                    500,
                    if sel { GREEN } else { TEXT },
                    DT_LEFT,
                );
                if live {
                    self.hit(item, op);
                }
            }
            if list.items.len() > 10 {
                let h = (3380 / list.items.len() as i32).max(15);
                self.f.round(
                    R(
                        r.0 + r.2 - 6,
                        r.1 + 6 + (338 - h) * list.scroll as i32 / (list.items.len() as i32 - 10),
                        3,
                        h,
                    ),
                    2,
                    DIM,
                    DIM,
                );
            }
            unsafe {
                RestoreDC(self.f.dc, dc);
            }
        }
    }
}

#[test]
fn animated_controls_settle() {
    let mut t = Transitions::default();
    assert!(!t.update(0, 0, None));
    assert!(t.update(10, 1, None));
    assert!(t.update(80, 1, None));
    let pos = t.underline(1).0;
    assert!(pos > 24 && pos < 128);
    assert!(!t.update(200, 1, None));
    assert_eq!(t.underline(1), TAB_RECTS[1]);
    let p = Popup::new(Op::Profile, PROFILE_FIELD, vec!["Desktop".into()], 0);
    assert!(t.update(210, 1, Some(&p)));
    assert!(!t.update(370, 1, Some(&p)));
    assert!(t.update(380, 1, None));
    assert!(!t.update(490, 1, None));
    assert!(t.popup.is_none());
    t.toggle = Some((Op::NotifyTray, 500));
    assert!(t.update(510, 1, None));
    assert!(!t.update(650, 1, None));
}
