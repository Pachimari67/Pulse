use crate::model::*;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Off,
    Relative,
    Screen,
    Window,
}
impl Motion {
    pub const ALL: [Self; 4] = [Self::Off, Self::Relative, Self::Screen, Self::Window];
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => tr!("Off", "Выкл."),
            Self::Relative => tr!("From start point", "От начальной точки"),
            Self::Screen => tr!("Screen", "От экрана"),
            Self::Window => tr!("Window", "От окна"),
        }
    }
}
#[derive(Clone)]
pub struct Recording {
    events: Vec<Step>,
    keys: Vec<Step>,
    time: Option<u64>,
    pub ready_at: u64,
    pub remaining: u64,
    pub fixed: Option<u32>,
    pub moves: Motion,
    pt: Option<(i32, i32)>,
}
impl Recording {
    pub fn new(fixed: Option<u32>, moves: Motion) -> Self {
        Self {
            events: vec![],
            keys: vec![],
            time: None,
            ready_at: 0,
            remaining: 0,
            fixed,
            moves,
            pt: None,
        }
    }
    pub fn len(&self) -> usize {
        self.events.len()
    }
    pub fn countdown(&mut self, now: u64) {
        self.remaining = self.ready_at.saturating_sub(now).div_ceil(1000);
    }
    pub fn event(&mut self, s: Step, now: u64) {
        if now < self.ready_at {
            return;
        }
        if self.events.len() + self.keys.len() + 4 >= LIMIT {
            return;
        }
        if let Some((up, d)) = s.edge() {
            if d {
                if self.keys.contains(&up) {
                    return;
                }
                self.keys.push(up)
            } else if let Some(i) = self.keys.iter().position(|k| *k == up) {
                self.keys.remove(i);
            } else {
                return;
            }
        }
        if let Some(previous) = self.time {
            let ms = self
                .fixed
                .unwrap_or(now.saturating_sub(previous).min(600000) as u32);
            if ms > 0 {
                self.events.push(Step::Delay(ms))
            }
        }
        self.events.push(s);
        self.time = Some(now);
    }
    pub fn motion(&mut self, x: i32, y: i32, now: u64) {
        self.sample(x, y, now, false);
    }
    pub fn sample(&mut self, x: i32, y: i32, now: u64, force: bool) {
        if now < self.ready_at || self.moves == Motion::Off || self.pt == Some((x, y)) {
            return;
        }
        if !force && self.pt.is_some() && self.time.is_some_and(|t| now.saturating_sub(t) < 12) {
            return;
        }
        if self.moves == Motion::Relative {
            if let Some((a, b)) = self.pt {
                self.event(Step::Move(x.saturating_sub(a), y.saturating_sub(b)), now);
            }
        } else {
            self.event(Step::Position(x, y, self.moves == Motion::Window), now);
        }
        self.pt = Some((x, y));
    }
    pub fn finish(mut self) -> Vec<Step> {
        self.events.extend(self.keys.into_iter().rev());
        self.events
    }
}
// Indices stay stable when a profile or macro is added. On deletion, shift
// the remaining indices along with the underlying library.
#[derive(Clone)]
pub struct History<T> {
    past: Vec<(usize, T)>,
    future: Vec<(usize, T)>,
}
impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            past: Vec::new(),
            future: Vec::new(),
        }
    }
}
impl<T> History<T> {
    pub fn record(&mut self, owner: usize, value: T) {
        self.clear_future(owner);
        // Bound the total number of snapshots across the whole library.
        if self.past.len() + self.future.len() >= 64 {
            if self.past.is_empty() {
                self.future.remove(0);
            } else {
                self.past.remove(0);
            }
        }
        self.past.push((owner, value));
    }
    fn clear_future(&mut self, owner: usize) {
        self.future.retain(|(i, _)| *i != owner);
    }
    pub fn peek(&self, owner: usize, redo: bool) -> Option<&T> {
        let stack = if redo { &self.future } else { &self.past };
        stack
            .iter()
            .rev()
            .find(|(i, _)| *i == owner)
            .map(|(_, v)| v)
    }
    pub fn travel(&mut self, owner: usize, redo: bool, current: T) -> Option<T> {
        let (from, to) = if redo {
            (&mut self.future, &mut self.past)
        } else {
            (&mut self.past, &mut self.future)
        };
        let at = from.iter().rposition(|(i, _)| *i == owner)?;
        to.push((owner, current));
        Some(from.remove(at).1)
    }
    fn discard(&mut self, owner: usize) {
        self.past.retain(|(i, _)| *i != owner);
        self.clear_future(owner);
    }
    pub fn removed(&mut self, owner: usize) {
        self.discard(owner);
        for (i, _) in self.past.iter_mut().chain(&mut self.future) {
            if *i > owner && *i != usize::MAX {
                *i -= 1;
            }
        }
    }
}
#[derive(Clone)]
pub struct Binding {
    pub layer: usize,
    pub button: usize,
    pub value: Action,
}
impl History<Binding> {
    pub fn redirect(&mut self, old: &str, new: Option<&str>, is_macro: bool) {
        for (_, slot) in self.past.iter_mut().chain(&mut self.future) {
            match &mut slot.value {
                Action::Macro(name, _) if is_macro && name == old => {
                    if let Some(s) = new {
                        *name = s.into()
                    } else {
                        slot.value = Action::Default;
                    }
                }
                Action::Go(name) if !is_macro && name == old => {
                    if let Some(s) = new {
                        *name = s.into()
                    } else {
                        slot.value = Action::NextProfile;
                    }
                }
                _ => {}
            }
        }
    }
}

#[derive(Clone)]
struct MacroState {
    draft: Macro,
    focus: usize,
    anchor: usize,
    scroll: usize,
}
const UNSAVED: usize = usize::MAX;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RecordPosition {
    Replace,
    End,
    Before,
    After,
}
impl RecordPosition {
    pub const ALL: [Self; 4] = [Self::Replace, Self::End, Self::Before, Self::After];
    pub fn label(self) -> &'static str {
        match self {
            Self::Replace => tr!("Replace all events", "Заменить все события"),
            Self::End => tr!("Append", "Добавить в конец"),
            Self::Before => tr!("Before selection", "Перед выделением"),
            Self::After => tr!("After selection", "После выделения"),
        }
    }
}
#[derive(Clone)]
pub struct Editor {
    pub index: Option<usize>,
    pub draft: Macro,
    pub focus: usize,
    anchor: usize,
    pub clipboard: Vec<Step>,
    pub scroll: usize,
    pub dirty: bool,
    pub fixed: Option<u32>,
    pub moves: Motion,
    pub rec_key: u16,
    pub position: RecordPosition,
    pub delay_start: bool,
    pub external: bool,
    pub recording: Option<Recording>,
    history: History<MacroState>,
}
impl Editor {
    pub fn new(book: &Book) -> Self {
        let mut out = Self {
            index: None,
            draft: Macro {
                name: tr!("New macro", "Новый макрос").into(),
                steps: vec![],
            },
            focus: 0,
            anchor: 0,
            clipboard: vec![],
            scroll: 0,
            dirty: false,
            fixed: None,
            moves: Motion::Off,
            rec_key: 10,
            position: RecordPosition::Replace,
            delay_start: false,
            external: false,
            recording: None,
            history: History::default(),
        };
        out.load(book, 0);
        out
    }
    pub fn load(&mut self, book: &Book, i: usize) {
        self.discard_draft();
        let m = book.macros.get(i);
        self.index = m.map(|_| i);
        self.draft = m.cloned().unwrap_or_else(|| Macro {
            name: tr!("New macro", "Новый макрос").into(),
            steps: vec![],
        });
        self.dirty = false;
        self.focus = 0;
        self.anchor = 0;
        self.scroll = 0;
    }
    fn discard_draft(&mut self) {
        if self.dirty || self.index.is_none() {
            self.history.discard(self.index.unwrap_or(UNSAVED));
        }
    }
    pub fn saved(&mut self, index: usize) {
        if self.index.is_none() {
            for (i, _) in self.history.past.iter_mut().chain(&mut self.history.future) {
                if *i == UNSAVED {
                    *i = index;
                }
            }
        }
        self.index = Some(index);
        self.dirty = false;
    }
    pub fn deleted(&mut self, index: usize) {
        self.history.removed(index);
        self.dirty = false;
        self.index = None;
    }
    pub fn fresh(&mut self, m: Macro) {
        self.discard_draft();
        self.index = None;
        self.draft = m;
        self.dirty = true;
        self.focus = 0;
        self.anchor = 0;
        self.scroll = 0;
    }
    pub fn select(&mut self, n: usize) {
        self.extend(n, false);
    }
    pub fn extend(&mut self, n: usize, shift: bool) {
        if !shift {
            self.anchor = n.min(self.draft.steps.len().saturating_sub(1));
        }
        self.focus = n.min(self.draft.steps.len().saturating_sub(1));
        self.scroll = self
            .scroll
            .min(self.draft.steps.len().saturating_sub(8))
            .min(self.focus);
        if self.focus >= self.scroll + 8 {
            self.scroll = self.focus - 7;
        }
    }
    pub fn selection(&self) -> std::ops::Range<usize> {
        let end = self.draft.steps.len();
        self.focus.min(self.anchor).min(end)..(self.focus.max(self.anchor) + 1).min(end)
    }
    pub fn select_all(&mut self) {
        if !self.draft.steps.is_empty() {
            self.select(0);
            self.extend(self.draft.steps.len() - 1, true);
        }
    }
    pub fn copy_selection(&mut self) -> Result<usize> {
        let range = self.selection();
        if range.is_empty() {
            return Err(tr!("Select events.", "Выберите события.").into());
        }
        self.clipboard = self.draft.steps[range].to_vec();
        Ok(self.clipboard.len())
    }
    pub fn paste(&mut self) -> Result<()> {
        if self.clipboard.is_empty() {
            return Err(tr!("Copy events first.", "Сначала скопируйте события.").into());
        }
        self.insert_block(self.clipboard.clone())
    }
    pub fn repeat_selection(&mut self, copies: usize) -> Result<()> {
        let range = self.selection();
        if range.is_empty() {
            return Err(tr!("Select events.", "Выберите события.").into());
        }
        if copies == 0 || copies > 999 || self.draft.steps.len() + range.len() * copies > LIMIT {
            return Err(tr!(
                "Macro limit is 8192 events.",
                "Лимит макроса — 8192 события."
            )
            .into());
        }
        self.insert_block(self.draft.steps[range].repeat(copies))
    }
    pub fn change_delays(&mut self, ms: u32) -> Result<()> {
        let range = self.selection();
        if !self.draft.steps[range.clone()]
            .iter()
            .any(|s| matches!(s, Step::Delay(_)))
        {
            return Err(tr!("No delays selected.", "В выделении нет пауз.").into());
        }
        if self.draft.steps[range.clone()]
            .iter()
            .all(|s| !matches!(s, Step::Delay(v) if *v != ms))
        {
            return Ok(());
        }
        self.remember();
        for v in &mut self.draft.steps[range] {
            if matches!(v, Step::Delay(_)) {
                *v = Step::Delay(ms);
            }
        }
        Ok(())
    }
    fn insert_block(&mut self, steps: Vec<Step>) -> Result<()> {
        self.insert_at(self.selection().end, steps)
    }
    fn insert_at(&mut self, start: usize, steps: Vec<Step>) -> Result<()> {
        let end = start + steps.len();
        if self.draft.steps.len() + steps.len() > LIMIT {
            return Err(tr!(
                "Macro limit is 8192 events.",
                "Лимит макроса — 8192 события."
            )
            .into());
        }
        self.remember();
        self.draft.steps.splice(start..start, steps);
        self.select(start);
        self.extend(end - 1, true);
        Ok(())
    }
    fn state(&self) -> MacroState {
        MacroState {
            draft: self.draft.clone(),
            focus: self.focus,
            anchor: self.anchor,
            scroll: self.scroll,
        }
    }
    pub fn remember(&mut self) {
        self.history
            .record(self.index.unwrap_or(UNSAVED), self.state());
        self.dirty = true;
    }
    pub fn can_restore(&self, redo: bool) -> bool {
        self.history
            .peek(self.index.unwrap_or(UNSAVED), redo)
            .is_some()
    }
    pub fn restore(&mut self, book: &Book, redo: bool) {
        if !self.can_restore(redo) {
            return;
        }
        if let Some(state) = self
            .history
            .travel(self.index.unwrap_or(UNSAVED), redo, self.state())
        {
            self.draft = state.draft;
            self.focus = state.focus;
            self.anchor = state.anchor;
            self.scroll = state.scroll;
            self.dirty = self.index.and_then(|i| book.macros.get(i)) != Some(&self.draft);
        }
    }
    pub fn wrap_loop(&mut self, n: u16) -> Result<()> {
        let r = self.selection();
        if r.is_empty() {
            return Err(tr!("Select events to loop.", "Выделите события для цикла.").into());
        }
        if self.draft.steps.len() + 2 > LIMIT {
            return Err(tr!("Limit of 8192 events.", "Лимит 8192 события.").into());
        }
        self.remember();
        self.draft.steps.insert(r.end, Step::EndLoop);
        self.draft.steps.insert(r.start, Step::Loop(n));
        self.select(r.start);
        Ok(())
    }
    pub fn add(&mut self, items: Vec<Step>) -> Result<()> {
        if self.draft.steps.len() + items.len() > LIMIT {
            return Err(tr!(
                "Macro limit is 8192 events.",
                "Лимит макроса — 8192 события."
            )
            .into());
        }
        if items.is_empty() {
            return Ok(());
        }
        self.remember();
        let idx = self.selection().end;
        let last = idx + items.len() - 1;
        self.draft.steps.splice(idx..idx, items);
        self.select(last);
        Ok(())
    }
    pub fn move_step(&mut self, dir: isize) {
        let r = self.selection();
        if r.is_empty() {
            return;
        }
        let dir = dir.clamp(
            -(r.start as isize),
            (self.draft.steps.len() - r.end) as isize,
        );
        if dir == 0 {
            return;
        }
        self.remember();
        if dir < 0 {
            self.draft.steps[r.start - dir.unsigned_abs()..r.end].rotate_left(dir.unsigned_abs());
        } else {
            self.draft.steps[r.start..r.end + dir as usize].rotate_right(dir as usize);
        }
        self.anchor = self.anchor.saturating_add_signed(dir);
        self.extend(self.focus.saturating_add_signed(dir), true);
    }
    pub fn remove(&mut self) {
        let r = self.selection();
        if !r.is_empty() {
            self.remember();
            let at = r.start;
            if r.len() == 1 && matches!(self.draft.steps[at], Step::Loop(_) | Step::EndLoop) {
                let mut stack = Vec::new();
                for (i, s) in self.draft.steps.iter().enumerate() {
                    match s {
                        Step::Loop(_) => stack.push(i),
                        Step::EndLoop => {
                            if let Some(start) = stack.pop() {
                                if start == at || i == at {
                                    self.draft.steps.remove(i);
                                    self.draft.steps.remove(start);
                                    self.select(start);
                                    return;
                                }
                            }
                        }
                        _ => (),
                    }
                }
            }
            self.draft.steps.drain(r);
            self.select(at);
        }
    }
    pub fn replace(&mut self, item: Step) {
        if self.focus < self.draft.steps.len() && self.draft.steps[self.focus] != item {
            self.remember();
            let steps = &mut self.draft.steps;
            if let Some((id, down)) = steps[self.focus].edge() {
                let counterpart = if down {
                    (self.focus + 1..steps.len())
                        .find(|&i| steps[i].edge().is_some_and(|e| e.0 == id))
                } else {
                    (0..self.focus)
                        .rev()
                        .find(|&i| steps[i].edge().is_some_and(|e| e.0 == id))
                };
                if let Some(i) = counterpart.filter(|&i| steps[i].edge() == Some((id, !down))) {
                    steps[i] = match item {
                        Step::Key(k, _) => Step::Key(k, !down),
                        Step::Mouse(k, _) => Step::Mouse(k, !down),
                        Step::Media(k, _) => Step::Media(k, !down),
                        _ => steps[i],
                    };
                }
            }
            steps[self.focus] = item;
        }
    }
    pub fn begin_recording(&mut self, now: u64) {
        self.start();
        if self.delay_start && !self.external {
            if let Some(r) = &mut self.recording {
                r.ready_at = now + 3000;
                r.countdown(now);
            }
        }
    }
    pub fn start(&mut self) {
        self.recording = Some(Recording::new(self.fixed, self.moves));
    }
    pub fn finish(&mut self) -> Result<()> {
        let Some(r) = self.recording.take() else {
            return Ok(());
        };
        let events = r.finish();
        if events.is_empty() {
            return Err(tr!(
                "Empty recording. Previous events kept.",
                "Запись пуста. Прежние события сохранены."
            )
            .into());
        }
        let range = match self.position {
            RecordPosition::Replace => 0..self.draft.steps.len(),
            RecordPosition::End => {
                let i = self.draft.steps.len();
                i..i
            }
            RecordPosition::Before => {
                let i = self.selection().start;
                i..i
            }
            RecordPosition::After => {
                let i = self.selection().end;
                i..i
            }
        };
        if self.draft.steps.len() - range.len() + events.len() > LIMIT {
            return Err(tr!(
                "Recording too long. Previous events kept.",
                "Запись не поместилась. Прежние события сохранены."
            )
            .into());
        }
        if self.draft.steps[range.clone()] == events {
            return Ok(());
        }
        let at = range.start;
        self.remember();
        self.draft.steps.splice(range, events);
        self.select(at);
        Ok(())
    }
    pub fn paste_before(&mut self) -> Result<()> {
        if self.clipboard.is_empty() {
            return Err(tr!("Copy events first.", "Сначала скопируйте события.").into());
        }
        let start = self.selection().start;
        self.insert_at(start, self.clipboard.clone())
    }
    pub fn merge(&self, b: &mut Book) -> Result<usize> {
        self.draft.validate()?;
        let i = if let Some(idx) = self.index {
            let old = b.macros[idx].name.clone();
            b.rename_macro(&old, &self.draft.name);
            b.macros[idx] = self.draft.clone();
            idx
        } else {
            b.macros.push(self.draft.clone());
            b.macros.len() - 1
        };
        b.validate()?;
        Ok(i)
    }
}
pub fn chord(keys: &[u16]) -> Vec<Step> {
    let mut uniq = HashSet::new();
    let keys: Vec<_> = keys.iter().filter(|k| uniq.insert(**k)).copied().collect();
    keys.iter()
        .map(|k| Step::Key(*k, true))
        .chain([Step::Delay(40)])
        .chain(keys.iter().rev().map(|k| Step::Key(*k, false)))
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn undo_redo_survives_save_and_switch() {
        let mut b = Book::fixture();
        let mut ed = Editor::new(&b);
        let before = ed.draft.clone();
        ed.select(3);
        ed.extend(1, true);
        ed.change_delays(55).unwrap();
        let updated = ed.draft.clone();
        let i = ed.merge(&mut b).unwrap();
        ed.saved(i);
        ed.load(&b, 1);
        assert!(!ed.can_restore(false));
        ed.load(&b, i);
        ed.restore(&b, false);
        assert_eq!(ed.draft, before);
        assert_eq!(ed.selection(), 1..4);
        assert_eq!(ed.focus, 1);
        assert!(ed.dirty && ed.can_restore(true));
        ed.restore(&b, true);
        assert_eq!(ed.draft, updated);
        assert!(!ed.dirty);
        ed.restore(&b, false);
        ed.replace(Step::Delay(10));
        assert!(ed.can_restore(true));
        ed.replace(Step::Delay(13));
        assert!(!ed.can_restore(true));
        ed.restore(&b, false);
        assert_eq!(ed.draft, before);
        ed.restore(&b, true);
        assert_eq!(ed.draft.steps[1], Step::Delay(13));
    }
    #[test]
    fn new_macro_history_recording_and_limits() {
        let mut b = Book::fixture();
        let mut e = Editor::new(&b);
        e.fresh(Macro {
            name: "Тест".into(),
            steps: vec![],
        });
        e.start();
        let rec = e.recording.as_mut().unwrap();
        rec.event(Step::Mouse(1, true), 5);
        rec.event(Step::Mouse(1, false), 15);
        e.finish().unwrap();
        let i = e.merge(&mut b).unwrap();
        e.saved(i);
        e.restore(&b, false);
        assert!(e.draft.steps.is_empty() && e.dirty);
        e.restore(&b, true);
        assert!(!e.dirty && e.draft == b.macros[i]);
        e.select(1);
        for n in 11..111 {
            e.replace(Step::Delay(n));
        }
        for _ in 0..64 {
            e.restore(&b, false);
        }
        assert_eq!(e.draft.steps[1], Step::Delay(46));
        assert!(!e.can_restore(false));
        assert!(e.can_restore(true));
        e.load(&b, 0);
        e.load(&b, i);
        assert_eq!(e.draft, b.macros[i]);
        assert!(!e.can_restore(true));
    }
    #[test]
    fn paired_edit_and_drag() {
        let b = Book::fixture();
        let mut e = Editor::new(&b);
        e.draft.steps = vec![
            Step::Mouse(1, true),
            Step::Delay(25),
            Step::Mouse(1, false),
            Step::Delay(30),
        ];
        e.select(2);
        e.replace(Step::Mouse(2, false));
        assert_eq!(e.draft.steps[0], Step::Mouse(2, true));
        e.draft.validate().unwrap();
        e.restore(&b, false);
        assert_eq!(e.draft.steps[2], Step::Mouse(1, false));
        e.select(0);
        e.replace(Step::Key(30, true));
        assert_eq!(e.draft.steps[2], Step::Key(30, false));
        e.select(3);
        e.move_step(-3);
        assert_eq!(e.draft.steps[0], Step::Delay(30));
        e.move_step(3);
        e.draft.validate().unwrap();
    }
    #[test]
    fn group_edit() {
        let mut ed = Editor::new(&Book::fixture());
        ed.select_all();
        assert_eq!(ed.copy_selection().unwrap(), 4);
        ed.paste().unwrap();
        assert_eq!(ed.selection(), 4..8);
        ed.change_delays(30).unwrap();
        assert_eq!(ed.draft.duration(), 80);
        ed.move_step(-1);
        assert_eq!(ed.selection(), 3..7);
        ed.move_step(1);
        ed.draft.validate().unwrap();
        ed.remove();
        assert_eq!(ed.draft.duration(), 20);
        ed.restore(&Book::fixture(), false);
        assert_eq!(ed.draft.duration(), 80);
        ed.select(3);
        ed.extend(0, true);
        ed.repeat_selection(2).unwrap();
        assert_eq!(ed.draft.duration(), 120);
        ed.select_all();
        assert!(ed.repeat_selection(999).is_err());
        ed.remove();
        assert!(ed.draft.steps.is_empty());
        ed.paste().unwrap();
        ed.draft.validate().unwrap();
        assert_eq!(ed.selection(), 0..4);
    }
    #[test]
    fn recording() {
        let mut rec = Recording::new(None, Motion::Off);
        rec.event(Step::Key(29, true), 10);
        rec.event(Step::Key(29, true), 20);
        rec.event(Step::Key(46, true), 50);
        rec.event(Step::Key(46, false), 65);
        assert_eq!(
            rec.finish(),
            vec![
                Step::Key(29, true),
                Step::Delay(40),
                Step::Key(46, true),
                Step::Delay(15),
                Step::Key(46, false),
                Step::Key(29, false)
            ]
        );
        let mut rec = Recording::new(Some(125), Motion::Relative);
        rec.motion(12, 10, 10);
        rec.motion(14, 14, 50);
        rec.event(Step::Mouse(2, true), 100);
        rec.event(Step::Wheel(120), 111);
        let mac = Macro {
            name: "Sample".into(),
            steps: rec.finish(),
        };
        mac.validate().unwrap();
        assert_eq!(mac.duration(), 250);
    }
    #[test]
    fn edit_and_rename() {
        let mut b = Book::fixture();
        let mut ed = Editor::new(&b);
        ed.remove();
        assert!(ed.draft.validate().is_err());
        ed.restore(&Book::fixture(), false);
        ed.draft.validate().unwrap();
        ed.draft.name = "Новый клик".into();
        ed.merge(&mut b).unwrap();
        assert_eq!(
            b.profiles[b.current].binds[0][1],
            Action::Macro("Новый клик".into(), Mode::Hold)
        );
        ed.select(3);
        ed.add(chord(&[29, 46])).unwrap();
        ed.merge(&mut b).unwrap();
    }
}

#[test]
fn record_placement() {
    let book = Book::fixture();
    for (pos, idx) in [
        (RecordPosition::Replace, 0),
        (RecordPosition::End, 4),
        (RecordPosition::Before, 1),
        (RecordPosition::After, 3),
    ] {
        let mut ed = Editor::new(&book);
        let original = ed.draft.clone();
        ed.select(1);
        ed.extend(2, true);
        ed.position = pos;
        ed.start();
        let r = ed.recording.as_mut().unwrap();
        r.event(Step::Key(30, true), 0);
        r.event(Step::Key(30, false), 10);
        ed.finish().unwrap();
        assert_eq!(ed.draft.steps[idx], Step::Key(30, true));
        ed.restore(&book, false);
        assert_eq!(ed.draft, original);
    }
}

#[test]
fn countdown_skips_early_events() {
    let mut ed = Editor::new(&Book::fixture());
    ed.delay_start = true;
    ed.moves = Motion::Relative;
    ed.begin_recording(100);
    let r = ed.recording.as_mut().unwrap();
    assert_eq!(r.remaining, 3);
    r.motion(0, 0, 100);
    r.motion(55, 55, 200);
    r.event(Step::Key(30, true), 3099);
    r.event(Step::Key(30, false), 3101);
    r.countdown(3102);
    assert_eq!(r.remaining, 0);
    assert_eq!(r.len(), 0);
    r.event(Step::Mouse(1, true), 3110);
    r.event(Step::Mouse(1, false), 3120);
    ed.finish().unwrap();
    assert_eq!(
        ed.draft.steps,
        vec![Step::Mouse(1, true), Step::Delay(10), Step::Mouse(1, false)]
    );
}

#[test]
fn absolute_recording_preserves_click_target() {
    for mode in [Motion::Screen, Motion::Window] {
        let mut rec = Recording::new(Some(0), mode);
        rec.motion(-123, 10, 0);
        rec.motion(-123, 10, 20);
        rec.sample(-120, 14, 21, true);
        rec.event(Step::Mouse(1, true), 21);
        let w = mode == Motion::Window;
        assert_eq!(
            rec.finish(),
            [
                Step::Position(-123, 10, w),
                Step::Position(-120, 14, w),
                Step::Mouse(1, true),
                Step::Mouse(1, false)
            ]
        );
    }
}
