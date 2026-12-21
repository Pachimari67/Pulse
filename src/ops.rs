use crate::{
    draw::R, editor::chord, editor::Binding, model::*, platform::file_dialog, view::*, App,
};

use windows_sys::Win32::UI::{
    Controls::EM_SETSEL, Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::*,
};
fn range(s: &str, a: u32, b: u32) -> Result<u32> {
    s.trim()
        .parse::<u32>()
        .ok()
        .filter(|x| *x >= a && *x <= b)
        .ok_or_else(|| {
            tr_format!(
                "Enter a number from {a} to {b}.",
                "Введите число от {a} до {b}."
            )
        })
}
pub(crate) fn delay_ms(s: &str) -> Result<u32> {
    let err = tr!(
        "Enter 0–600 seconds with up to three decimal places, e.g. 0.010.",
        "Введите от 0 до 600 секунд, например 0.010. Допустимо до трёх знаков после точки."
    );
    let (whole, frac) = s.split_once(['.', ',']).unwrap_or((s, ""));
    if (whole.is_empty() && frac.is_empty())
        || frac.len() > 3
        || !whole
            .bytes()
            .chain(frac.bytes())
            .all(|c| c.is_ascii_digit())
    {
        return Err(err.into());
    }
    let seconds = if whole.is_empty() {
        0
    } else {
        range(whole, 0, 600)?
    };
    let ms = seconds * 1000 + format!("{frac:0<3}").parse::<u32>().map_err(|_| err)?;
    if ms > 600000 {
        return Err(err.into());
    }
    Ok(ms)
}
fn movement(s: &str, mode: usize) -> Result<Step> {
    let mut parts = s.split_whitespace();
    let max = if mode == 0 { 32767 } else { 65535 };
    let parse = |v: Option<&str>| {
        v.and_then(|n| n.replace('−', "-").parse::<i32>().ok())
            .filter(|n| n.unsigned_abs() <= max)
    };
    if let (Some(x), Some(y), None) = (parse(parts.next()), parse(parts.next()), parts.next()) {
        return Ok(if mode == 0 {
            Step::Move(x, y)
        } else {
            Step::Position(x, y, mode == 2)
        });
    }
    Err(tr_format!(
        "Enter X and Y separated by a space, from −{max} to {max}.",
        "Введите X и Y через пробел, от −{max} до {max}."
    ))
}
impl App {
    pub fn info(&mut self, s: impl Into<String>, error: bool) {
        self.ui.message = s.into();
        self.ui.error = error;
        self.ui.until = self.clock.now() + if error { 10500 } else { 4200 };
        self.redraw();
    }
    pub fn refresh(&mut self) -> Result<()> {
        self.rt.refresh()?;
        self.sync_power();
        self.rt.blocked.clear();
        Ok(())
    }
    pub fn sync_power(&mut self) {
        if let Some(s) = &self.rt.status {
            if (60..=900).contains(&s.idle) {
                self.ui.idle = s.idle;
            }
            if (5..=50).contains(&s.low) {
                self.ui.low = s.low;
            }
        }
    }
    fn edit(&mut self, book: Book) -> Result<()> {
        let index = self.index;
        self.commit_to(book, index)
    }
    pub fn commit(&mut self, book: Book) -> Result<()> {
        let index = book.current;
        self.commit_to(book, index)
    }
    fn commit_to(&mut self, mut book: Book, selected: usize) -> Result<()> {
        let mut once = std::collections::HashSet::new();
        for m in &book.macros {
            if m.local() || (m.structured() && m.expand(&book.macros)?.local()) {
                once.insert(m.name.clone());
            }
        }
        let mut adjusted = false;
        for p in &mut book.profiles {
            for a in p.binds.iter_mut().flatten() {
                if let Action::Macro(name, mode) = a {
                    if once.contains(name) && *mode != Mode::Once {
                        *mode = Mode::Once;
                        adjusted = true;
                    }
                }
            }
        }
        book.validate()?;
        let old = &self.book.profiles[self.index];
        let new = &book.profiles[selected];
        let changed = self.index != selected
            || old.name != new.name
            || old.binds != new.binds
            || self.book.macros != book.macros;
        let sensitivity = old.dpi() != new.dpi()
            || old.y_stages != new.y_stages
            || old.rate != new.rate
            || old.stage != new.stage;
        book.save()?;
        let prev = &self.book.profiles[self.book.current];
        let next = &book.profiles[book.current];
        let mask = crate::mouse::memory_changes(prev, next, self.book.current != book.current);
        self.queue_memory(mask);
        if self.index != selected {
            self.ui.query.clear();
            self.ui.scroll_grab = None;
        }
        self.index = selected;
        self.book = book;
        crate::i18n::set(self.book.language);
        self.deleted = None;
        self.ui.undo_delete = false;
        self.persist_at = None;
        self.ui.link_scroll = 0;
        self.ui.profile_scroll = self
            .ui
            .profile_scroll
            .min(self.index)
            .max(self.index.saturating_sub(9))
            .min(self.book.profiles.len().saturating_sub(10));
        self.info(
            if adjusted {
                tr!(
                    "Macros that run commands or programs play once.",
                    "Макросы с запуском команд или программ выполняются один раз."
                )
            } else {
                tr!("Saved", "Сохранено")
            },
            false,
        );
        if self.rt.active() {
            let p = &self.book.profiles[self.index];
            let result = if changed {
                self.was_shift = false;
                self.rt.engine.last = None;
                self.clock.schedule(None)?;
                self.rt.configure(p)
            } else if sensitivity && !self.rt.test {
                self.rt.apply(p)
            } else {
                Ok(())
            };
            if let Err(e) = result {
                self.failed(tr_format!(
                    "Saved. Could not apply settings. {e}",
                    "Сохранено. Не удалось применить настройки. {e}"
                ));
            }
        }
        self.update_tray();
        Ok(())
    }
    fn assign(&mut self, a: Action) -> Result<()> {
        let mut b = self.book.clone();
        let i = self.ui.button;
        if i >= 7
            && matches!(
                a,
                Action::Shift | Action::Clutch(_) | Action::Macro(_, Mode::Hold)
            )
        {
            return Err(tr!(
                "Choose a scroll action that does not require holding.",
                "Для прокрутки выберите действие без удержания."
            )
            .into());
        }
        let previous = Binding {
            layer: self.ui.layer,
            button: i,
            value: self.binding(),
        };
        if previous.value == a {
            return Ok(());
        }
        b.profiles[self.index].binds[self.ui.layer][i] = a;
        self.edit(b)?;
        self.ui.bindings.record(self.index, previous);
        Ok(())
    }
    fn restore_binding(&mut self, redo: bool) -> Result<()> {
        while let Some(slot) = self.ui.bindings.peek(self.index, redo).cloned() {
            let mut b = self.book.clone();
            let target = &mut b.profiles[self.index].binds[slot.layer][slot.button];
            if *target == slot.value {
                // A deleted macro/profile can turn a formerly distinct action into the default.
                self.ui.bindings.travel(self.index, redo, slot);
                continue;
            }
            let previous = Binding {
                layer: slot.layer,
                button: slot.button,
                value: std::mem::replace(target, slot.value),
            };
            // Keep history intact if validation or writing the profile fails.
            self.edit(b)?;
            self.ui.bindings.travel(self.index, redo, previous);
            self.ui.button = slot.button;
            self.ui.layer = slot.layer;
            break;
        }
        Ok(())
    }
    fn binding(&self) -> Action {
        self.book.profiles[self.index].binds[self.ui.layer][self.ui.button].clone()
    }
    fn set_dpi(&mut self, v: u16) -> Result<()> {
        if !v.is_multiple_of(100) {
            return Err(tr!(
                "This mouse uses 100 DPI increments.",
                "Шаг чувствительности этой мыши — 100 DPI."
            )
            .into());
        }
        let mut b = self.book.clone();
        let p = &mut b.profiles[self.index];
        p.stages[p.stage] = v;
        self.edit(b)
    }
    pub fn slider(&mut self, x: i32, commit: bool) -> Result<()> {
        let tick = ((x - DPI_TRACK.0).clamp(0, DPI_TRACK.2) * 139 + DPI_TRACK.2 / 2) / DPI_TRACK.2;
        let value = (100 + 100 * tick) as u16;
        if commit {
            let result = self.set_dpi(value);
            if result.is_err() {
                self.cancel_slide();
            } else {
                self.ui.sliding = None;
                let p = &self.book.profiles[self.index];
                self.rt
                    .live_apply(value, p.y_stages[p.stage].unwrap_or(value), p.rate)?;
            }
            result
        } else {
            self.ui.sliding = Some(value);
            let p = &self.book.profiles[self.index];
            self.rt
                .live_apply(value, p.y_stages[p.stage].unwrap_or(value), p.rate)?;
            Ok(())
        }
    }
    fn menu(&mut self, op: Op, items: Vec<String>, chosen: usize) -> Result<()> {
        if items.is_empty() {
            return Err(tr!("The list is empty.", "Список пока пуст.").into());
        }
        let anchor = match op {
            Op::EditBtn | Op::EditMedia => self.ui.anchor(Op::SelectStep(self.ed.focus)),
            Op::AddCall(_) => self.ui.anchor(Op::QuickAdd(3)),
            Op::TrackMotion | Op::RecKey | Op::Append | Op::RecOptions | Op::DelayMode => {
                R(454, 224, 336, 36)
            }
            Op::MacroActions | Op::MacroExport => R(352, 144, 290, 38),
            Op::Edges(id) => self.ui.anchor(Op::QuickAdd(id)),
            _ => self.ui.anchor(op),
        };
        self.ui.popup = Some(Popup::new(op, anchor, items, chosen));
        self.ui.focus = None;
        self.ui.hot = None;
        Ok(())
    }
    fn choices(&mut self, op: Op, labels: &[&str], chosen: usize) -> Result<()> {
        self.menu(op, labels.iter().map(|s| s.to_string()).collect(), chosen)
    }
    fn confirm(&mut self, op: Op, title: &str, hint: &str) {
        self.ui.modal = Some(Modal::Confirm {
            op,
            title: title.into(),
            hint: hint.into(),
        });
        self.ui.focus = None;
    }
    pub fn clear_modal(&mut self) {
        if let Some(Modal::Prompt { edit, .. }) = self.ui.modal.take() {
            unsafe {
                DestroyWindow(edit);
            }
        }
        unsafe {
            SetFocus(self.wnd);
        }
        self.ui.focus = None;
    }
    fn prompt(&mut self, op: Op, title: &str, hint: &str, value: &str) -> Result<()> {
        let inline = op == Op::EditWait;
        let rect = if inline {
            self.ed.select(self.ed.focus);
            self.paint();
            delay_rect(self.ui.anchor(Op::SelectStep(self.ed.focus)))
        } else {
            R(EDIT_R.0 + 10, EDIT_R.1, EDIT_R.2 - 20, EDIT_R.3)
        };
        let edit = self.text_input(rect, if inline { DELAY_ID } else { PROMPT_ID }, value)?;
        unsafe {
            SendMessageW(edit, EM_SETSEL, 0, -1);
            self.ui.modal = Some(Modal::Prompt {
                op,
                title: title.into(),
                hint: hint.into(),
                edit,
            });
            self.ui.focus = None;
            SetFocus(edit);
        }
        Ok(())
    }
    fn learn(&mut self, op: Op) -> Result<()> {
        self.ui.modal = Some(Modal::Keys { op, keys: vec![] });
        self.ui.focus = None;
        Ok(())
    }
    fn ok(&mut self) -> Result<()> {
        if let Some(Modal::Prompt {
            op: Op::EditWait,
            edit,
            ..
        }) = &self.ui.modal
        {
            let edit = *edit;
            let mut buf = [0u16; 32];
            let len = unsafe { GetWindowTextW(edit, buf.as_mut_ptr(), 32) };
            let text = String::from_utf16_lossy(&buf[..len.max(0) as usize]);
            if let Err(e) = self.accept(Op::EditWait, &text) {
                unsafe {
                    SetFocus(edit);
                    SendMessageW(edit, EM_SETSEL, 0, -1);
                }
                return Err(e);
            }
            self.clear_modal();
            self.ui.message.clear();
            self.ui.error = false;
            return Ok(());
        }
        let Some(modal) = self.ui.modal.take() else {
            return Ok(());
        };
        self.ui.focus = None;
        match modal {
            Modal::Prompt { op, edit, .. } => {
                if matches!(op, Op::CommandText(_)) && unsafe { GetWindowTextLengthW(edit) } > 1000
                {
                    unsafe {
                        DestroyWindow(edit);
                        SetFocus(self.wnd);
                    }
                    return Err(tr!("Maximum 1000 characters.", "Максимум 1000 символов.").into());
                }
                let mut buf = [0u16; 4097];
                let size = unsafe { GetWindowTextW(edit, buf.as_mut_ptr(), 4097) };
                unsafe {
                    DestroyWindow(edit);
                    SetFocus(self.wnd);
                }
                let s = String::from_utf16_lossy(&buf[..size.max(0) as usize]);
                self.accept(op, &s)
            }
            Modal::Confirm { op, .. } => self.action(op, true),
            Modal::Keys { op, keys } => {
                if keys.is_empty() {
                    return Err(tr!(
                        "Press a key to assign it.",
                        "Нажмите клавишу для назначения."
                    )
                    .into());
                }
                let n = *keys.last().unwrap();
                match op {
                    Op::Key => return self.assign(Action::Keys(keys)),
                    Op::InsertKey => self.ed.add(chord(&keys))?,
                    Op::InsertKeyDown => self.ed.add(vec![Step::Key(n, true)])?,
                    Op::InsertKeyUp => self.ed.add(vec![Step::Key(n, false)])?,
                    Op::EditKey => {
                        if let Some(&Step::Key(_, d)) = self.ed.draft.steps.get(self.ed.focus) {
                            self.ed.replace(Step::Key(n, d))
                        }
                    }
                    _ => {}
                }
                Ok(())
            }
        }
    }
    fn macro_order(&self) -> Vec<usize> {
        let q = self.ui.macro_query.to_lowercase();
        let mut order: Vec<_> = (0..self.book.macros.len())
            .filter(|&i| self.book.macros[i].name.to_lowercase().contains(&q))
            .collect();
        if self.ui.macro_sort > 0 {
            order.sort_by_key(|&i| self.book.macros[i].name.to_lowercase());
            if self.ui.macro_sort == 2 {
                order.reverse()
            }
        }
        order
    }
    fn special(&mut self, step: Step, edit: bool) -> Result<()> {
        if edit {
            self.ed.replace(step);
            Ok(())
        } else {
            self.ed.add(vec![step])
        }
    }
    fn special_program(&mut self, edit: bool) -> Result<()> {
        if let Some(f) = file_dialog(self.wnd, false, true, "") {
            let name = f
                .to_str()
                .ok_or(tr!("Could not read the path.", "Не удалось прочесть путь."))?;
            if !valid_program(name) || !f.is_file() || name.len() > 4096 {
                return Err(tr!(
                    "Choose a local .exe program.",
                    "Выберите локальную программу .exe."
                )
                .into());
            }
            self.special(Step::Program(Symbol::new(name)), edit)?;
        }
        Ok(())
    }
    fn accept(&mut self, op: Op, raw: &str) -> Result<()> {
        let t = raw.trim();
        if matches!(
            op,
            Op::MacroNew | Op::MacroName | Op::ProfileNew | Op::ProfileName
        ) && !valid_name(t)
        {
            return Err(tr!(
                "Enter a name of 1–52 characters.",
                "Укажите имя длиной от 1 до 52 символов."
            )
            .into());
        }
        match op {
            Op::TurboRate => {
                if let Action::Turbo(a, _) = self.binding() {
                    self.assign(Action::Turbo(a, range(t, 1, 20)? as u8))?;
                }
            }
            Op::Axes => {
                let axes = t
                    .split_whitespace()
                    .map(|v| range(v, 100, 14000).map(|d| d as u16))
                    .collect::<Result<Vec<_>>>()?;
                if !(1..=2).contains(&axes.len()) || axes.iter().any(|v| !v.is_multiple_of(100)) {
                    return Err(tr!(
                        "Enter one or two values in steps of 100.",
                        "Укажите одно или два значения с шагом 100."
                    )
                    .into());
                }
                let mut b = self.book.clone();
                let p = &mut b.profiles[self.index];
                p.stages[p.stage] = axes[0];
                p.y_stages[p.stage] = axes.get(1).copied();
                self.edit(b)?;
            }
            Op::DpiValue => self.set_dpi(range(t, 100, 14000)? as u16)?,
            Op::Count => {
                if let Action::Macro(n, _) = self.binding() {
                    self.assign(Action::Macro(n, Mode::Count(range(t, 1, 999)? as u16)))?
                }
            }
            Op::ClutchVal => {
                let dpi = range(t, 100, 14000)? as u16;
                if !dpi.is_multiple_of(100) {
                    return Err(
                        tr!("Enter DPI in steps of 100.", "Укажите DPI с шагом 100.").into(),
                    );
                }
                self.assign(Action::Clutch(dpi))?
            }
            Op::Text => {
                if raw.is_empty() || raw.chars().count() > 256 {
                    return Err(
                        tr!("Enter 1–256 characters.", "Введите от 1 до 256 символов.").into(),
                    );
                }
                self.assign(Action::Text(raw.into()))?;
            }
            Op::MacroNew => self.ed.fresh(Macro {
                name: t.into(),
                steps: vec![],
            }),
            Op::MacroName => {
                if self.ed.draft.name != t {
                    self.ed.remember();
                    self.ed.draft.name = t.into();
                }
            }
            Op::MacroSearch => {
                self.ui.macro_query = t.into();
                if self.macro_order().is_empty() {
                    self.ui.macro_query.clear();
                    return Err(tr!("No macros found.", "Макросы не найдены.").into());
                }
                return self.action(Op::MacroPick, false);
            }
            Op::TypeText(edit) => {
                if raw.is_empty() || raw.len() > 4096 {
                    return Err(tr!("Check the text.", "Проверьте текст.").into());
                }
                self.special(Step::TextInput(Symbol::new(raw)), edit)?
            }
            Op::CommandText(edit) => {
                if t.is_empty()
                    || t.chars().any(char::is_control)
                    || t.encode_utf16().count() > 1000
                {
                    return Err(tr!(
                        "Enter a single command of up to 1000 characters.",
                        "Введите одну команду до 1000 символов."
                    )
                    .into());
                }
                self.special(Step::Run(Symbol::new(t)), edit)?;
            }
            Op::LoopCount(edit) => {
                let n = range(t, 1, 999)? as u16;
                if edit {
                    self.ed.replace(Step::Loop(n))
                } else {
                    self.ed.wrap_loop(n)?;
                }
            }
            Op::InsertWait => self.ed.add(vec![Step::Delay(delay_ms(t)?)])?,
            Op::RepeatBlock => self.ed.repeat_selection(range(t, 1, 999)? as usize)?,
            Op::GroupDelay => self.ed.change_delays(delay_ms(t)?)?,
            Op::EditWait => self.ed.replace(Step::Delay(delay_ms(t)?)),
            Op::FixedTime => {
                let n = delay_ms(t)?;
                if n == 0 {
                    return Err(tr!(
                        "Minimum delay is 0.001 s.",
                        "Минимальная задержка — 0.001 с."
                    )
                    .into());
                }
                self.ed.fixed = Some(n);
            }
            Op::InsertMove(mode) => self.ed.add(vec![movement(t, mode)?])?,
            Op::EditMove => {
                let mode = match self.ed.draft.steps.get(self.ed.focus) {
                    Some(Step::Position(_, _, w)) => 1 + usize::from(*w),
                    _ => 0,
                };
                self.ed.replace(movement(t, mode)?)
            }
            Op::EditWheel => {
                let n = t
                    .parse::<i16>()
                    .ok()
                    .filter(|x| *x != 0 && x.unsigned_abs() <= 1200)
                    .ok_or(tr!(
                        "Enter a nonzero value between −1200 and 1200.",
                        "Введите значение от −1200 до 1200, кроме нуля."
                    ))?;
                self.ed.replace(
                    if matches!(
                        self.ed.draft.steps.get(self.ed.focus),
                        Some(Step::Horizontal(_))
                    ) {
                        Step::Horizontal(n)
                    } else {
                        Step::Wheel(n)
                    },
                );
            }
            Op::ProfileNew => {
                let mut b = self.book.clone();
                b.current = b.profiles.len();
                b.profiles.push(Profile::new(t.into()));
                self.commit(b)?;
            }
            Op::ProfileName => {
                let mut b = self.book.clone();
                let old = self.book.profiles[self.index].name.clone();
                b.redirect(&old, Some(t));
                b.profiles[self.index].name = t.into();
                self.edit(b)?;
                self.ui.bindings.redirect(&old, Some(t), false);
            }
            _ => {}
        }
        Ok(())
    }
    fn toggle_game(&mut self, i: usize) -> Result<()> {
        if !self.book.profiles[self.index].game_switch {
            return Ok(());
        }
        let exe = self
            .ui
            .games
            .get(i)
            .ok_or(tr!(
                "Select a game from the list.",
                "Выберите игру в списке."
            ))?
            .exe
            .clone();
        let mut b = self.book.clone();
        let target = (b.owner(&exe) != Some(self.index)).then_some(self.index);
        b.link(&exe, target);
        let previous = self.ui.link_scroll;
        self.edit(b)?;
        let games = self.ui.game_rows(&self.book, self.index);
        let row = games.iter().position(|&id| id == i);
        self.ui.link_scroll = match (target, row) {
            (Some(_), Some(n)) => previous
                .min(n)
                .max((n + 1).saturating_sub(crate::games::PROFILE_PAGE)),
            _ => previous,
        }
        .min(games.len().saturating_sub(crate::games::PROFILE_PAGE));
        self.ui.focus = None;
        self.ui.hot = None;
        Ok(())
    }
    fn choice(&mut self, op: Op, i: usize) -> Result<()> {
        let old = self.binding();
        match op {
            Op::Language => {
                let mut b = self.book.clone();
                b.language = if i == 1 {
                    crate::i18n::Language::Russian
                } else {
                    crate::i18n::Language::English
                };
                if b.language != self.book.language {
                    self.edit(b)?;
                    self.ui.message.clear();
                    if !self.ed.dirty && self.ed.index.is_none() && self.ed.draft.steps.is_empty() {
                        self.ed.draft.name = tr!("New macro", "Новый макрос").into();
                    }
                }
            }
            Op::ReviewProfile => self.ed.replace(Step::ProfileTarget(Symbol::new(
                &self.book.profiles[i].name,
            ))),
            Op::Profile => return self.action(Op::PickProfile(i), false),
            Op::ImportPick if i == self.imports.len() && i > 1 => {
                let mut b = self.book.clone();
                let before = b.profiles.len();
                let macros_before = b.macros.len();
                let review = self.unused_macros.iter().any(Macro::needs_review)
                    || self.imports.iter().any(|(_, p)| {
                        p.as_ref()
                            .is_ok_and(|b| b.macros.iter().any(Macro::needs_review))
                    });
                crate::synapse::merge_all(
                    &mut b,
                    std::mem::take(&mut self.imports),
                    std::mem::take(&mut self.unused_macros),
                )?;
                let added = b.profiles.len() - before;
                let new_macros = b.macros.len() - macros_before;
                self.commit(b)?;
                crate::games::include_linked(&mut self.ui.games, &self.book);
                self.scan_games();
                if !self.ed.dirty && self.ed.index.is_none() {
                    self.ed.load(&self.book, 0);
                }
                if review {
                    self.info(
                        tr!(
                            "Profiles added. Macros marked ! are disabled pending review.",
                            "Профили добавлены. Макросы с ! отключены до проверки."
                        ),
                        true,
                    )
                } else {
                    self.info(
                        tr_format!(
                            "Added {added} profiles and {new_macros} macros. Matches — {}.",
                            "Добавлено профилей: {added}, макросов: {new_macros}. Совпадений: {}.",
                            i - added
                        ),
                        false,
                    );
                }
            }
            Op::ImportPick => self.import_profile(i)?,
            Op::PickImportedMacro => {
                let mut m = std::mem::take(&mut self.macro_imports)
                    .into_iter()
                    .nth(i)
                    .ok_or(tr!("Select a macro.", "Выберите макрос."))?;
                m.portable()?;
                m.validate()?;
                m.name = unique(&m.name, self.book.macros.iter().map(|v| v.name.as_str()));
                self.ed.fresh(m);
                if self.ed.draft.needs_review() {
                    self.info(
                        tr!(
                            "Macro blocked. Double-click events marked ! to review them.",
                            "Макрос заблокирован. Проверьте события с ! двойным щелчком."
                        ),
                        true,
                    )
                } else {
                    self.info(
                        tr!(
                            "Review the events and click Save.",
                            "Проверьте события и нажмите «Сохранить»."
                        ),
                        false,
                    );
                }
            }
            Op::Append => self.ed.position = crate::editor::RecordPosition::ALL[i],
            Op::EventMenu => match i {
                0 => return self.action(Op::Edit, false),
                1 => {
                    self.ed.copy_selection()?;
                }
                2 => {
                    self.ed.copy_selection()?;
                    self.ed.remove();
                }
                3 => self.ed.paste_before()?,
                4 => self.ed.paste()?,
                5 => self.ed.repeat_selection(1)?,
                6 => self.ed.remove(),
                _ => return self.action(Op::Group, false),
            },
            Op::ProfileExport => {
                if i == 2 {
                    let data = crate::synapse::export_all(&self.book)?;
                    return self.export(&data, "DeathAdder.synapse4");
                }
                let pack = self.book.bundle(self.index);
                for m in &pack.macros {
                    m.portable()?;
                }
                if i == 0 {
                    self.export(&pack, &format!("{}.profile.json", pack.profile.name))?;
                    if self.ui.message == tr!("File saved", "Файл сохранён")
                        && pack.profile.binds != self.book.profiles[self.index].binds
                    {
                        self.info(
                            tr!(
                                "Profile saved without local program launches.",
                                "Профиль сохранён без запуска локальных программ."
                            ),
                            false,
                        );
                    }
                } else {
                    if pack.profile.binds != self.book.profiles[self.index].binds {
                        return Err(tr!(
                            "Razer export does not support program launches.",
                            "Экспорт Razer не поддерживает запуск программ."
                        )
                        .into());
                    }
                    let data = crate::synapse::export_profile(&pack)?;
                    self.export(&data, &format!("{}.synapse4", pack.profile.name))?;
                }
            }
            Op::MacroExport => {
                let m = self.ed.draft.expand(&self.book.macros)?;
                m.portable()?;
                if i == 0 {
                    self.export(&m, &format!("{}.macro.json", m.name))?;
                } else {
                    let xml = crate::synapse::export_xml(&m)?;
                    if let Some(path) =
                        file_dialog(self.wnd, true, false, &format!("{}.xml", m.name))
                    {
                        if path
                            .extension()
                            .is_none_or(|s| !s.eq_ignore_ascii_case("xml"))
                        {
                            return Err(tr!("Choose an XML file.", "Выберите файл XML.").into());
                        }
                        write_bytes(xml.as_bytes(), &path)?;
                        self.info(tr!("File saved", "Файл сохранён"), false);
                    }
                }
            }
            Op::Kind => match i {
                0 => self.assign(Action::Default)?,
                1 => {
                    if self.book.macros.is_empty() {
                        self.ui.tab = 1;
                        self.action(Op::MacroNew, false)?
                    } else {
                        let name = self.book.macros[0].name.clone();
                        self.assign(Action::Macro(
                            name,
                            if self.ui.button >= 7 {
                                Mode::Once
                            } else {
                                Mode::Hold
                            },
                        ))?;
                    }
                }
                2 => self.learn(Op::Key)?,
                3 => self.mouse_options(Op::ChooseMouse)?,
                4 => self.assign(Action::Shift)?,
                5 => self.dpi_options()?,
                6 => self.action(Op::ChooseProfile, false)?,
                7 => self.media_options()?,
                8 => self.prompt(
                    Op::Text,
                    tr!("Insert text", "Вставить текст"),
                    tr!(
                        "Up to 256 characters. Text is stored in the profile.",
                        "До 256 символов. Текст хранится в профиле."
                    ),
                    "",
                )?,
                9 => self.action(Op::ChooseProgram, false)?,
                _ => self.assign(Action::Off)?,
            },
            Op::ChooseProfile => self.assign(match i {
                0 => Action::NextProfile,
                1 => Action::PreviousProfile,
                _ => Action::Go(self.book.profiles[i - 2].name.clone()),
            })?,
            Op::ChooseMacro => {
                if let Action::Macro(_, m) = old {
                    if let Some(x) = self.book.macros.get(i) {
                        self.assign(Action::Macro(x.name.clone(), m))?
                    }
                }
            }
            Op::Play => {
                if let Action::Macro(n, _) = old {
                    if i == 3 {
                        self.prompt(
                            Op::Count,
                            tr!("Repeat count", "Сколько раз повторить"),
                            tr!("Enter 1–999 repeats.", "Число повторов от 1 до 999."),
                            "2",
                        )?
                    } else {
                        self.assign(Action::Macro(n, [Mode::Hold, Mode::Toggle, Mode::Once][i]))?
                    }
                }
            }
            Op::ChooseDpi => {
                if i == 4 {
                    self.assign(Action::DpiWheel)?;
                } else if i == 3 {
                    self.prompt(
                        Op::ClutchVal,
                        tr!("DPI while held", "DPI при удержании"),
                        tr!(
                            "Releasing restores the previous sensitivity.",
                            "После отпускания вернётся прежняя чувствительность."
                        ),
                        "800",
                    )?
                } else {
                    self.assign(Action::Dpi([1, -1, 0][i]))?
                }
            }
            Op::ChooseMedia => self.assign(Action::Media(media_labels()[i].0))?,
            Op::ChooseMouse => self.assign(match i {
                0..=4 => Action::Mouse(i as u8 + 1),
                5 => Action::Scroll(120),
                6 => Action::Scroll(-120),
                8 => Action::Horizontal(-120),
                9 => Action::Horizontal(120),
                _ => Action::Double,
            })?,
            Op::Group => match i {
                0 => self.ed.select_all(),
                1 => {
                    let n = self.ed.copy_selection()?;
                    self.info(
                        tr_format!("Copied events — {n}", "Скопировано событий — {n}"),
                        false,
                    );
                }
                2 => {
                    self.ed.copy_selection()?;
                    self.ed.remove();
                }
                3 => self.ed.paste()?,
                4 => self.ed.repeat_selection(1)?,
                5 => self.prompt(
                    Op::RepeatBlock,
                    tr!("Repeat selection", "Повторить выделенный блок"),
                    tr!(
                        "How many copies should follow the selection?",
                        "Сколько копий добавить после выделения?"
                    ),
                    "2",
                )?,
                6 => self.prompt(
                    Op::GroupDelay,
                    tr!("Edit delays", "Изменить паузы"),
                    tr!(
                        "Duration of each delay in seconds.",
                        "Длительность каждой паузы в секундах."
                    ),
                    "0.010",
                )?,
                8 => self.prompt(
                    Op::LoopCount(false),
                    tr!("Loop", "Цикл"),
                    tr!(
                        "How many times should the selection repeat?",
                        "Сколько раз повторить выделенные события?"
                    ),
                    "2",
                )?,
                _ => self.ed.remove(),
            },
            Op::MacroPick => {
                let idx = *self
                    .macro_order()
                    .get(i)
                    .ok_or(tr!("Select a macro.", "Выберите макрос."))?;
                self.ed.load(&self.book, idx);
                self.ui.macro_query.clear();
            }
            Op::MacroSort => {
                self.ui.macro_query.clear();
                self.ui.macro_sort = i;
                return self.action(Op::MacroPick, false);
            }
            Op::AddCall(edit) => {
                let m = self
                    .book
                    .macros
                    .get(i)
                    .ok_or(tr!("Select a macro.", "Выберите макрос."))?;
                if Some(i) == self.ed.index {
                    return Err(tr!(
                        "A macro cannot call itself.",
                        "Макрос не может вызвать себя."
                    )
                    .into());
                }
                self.special(Step::Call(Symbol::new(&m.name)), edit)?;
            }
            Op::DelayMode => match i {
                0 => self.ed.fixed = None,
                1 => self.prompt(
                    Op::FixedTime,
                    tr!("Fixed delay", "Фиксированная задержка"),
                    tr!("Seconds between events.", "В секундах между событиями."),
                    &seconds_value(self.ed.fixed.filter(|n| *n > 0).unwrap_or(50).into()),
                )?,
                _ => self.ed.fixed = Some(0),
            },
            Op::MacroActions => {
                return self.action(
                    [
                        Op::MacroName,
                        Op::MacroCopy,
                        Op::MacroImport,
                        Op::MacroExport,
                        Op::AllMacros,
                        Op::MacroDelete,
                    ][i],
                    false,
                )
            }
            Op::Edges(10) => self.prompt(
                Op::InsertMove(i),
                [
                    tr!("Mouse offset", "Смещение мыши"),
                    tr!("Screen position", "Позиция на экране"),
                    tr!("Window position", "Позиция в окне"),
                ][i],
                tr!(
                    "Enter X and Y separated by a space.",
                    "Введите X и Y через пробел."
                ),
                "0 0",
            )?,
            Op::Edges(id) => {
                return self.choice(
                    Op::Insert,
                    match id {
                        1 => [11, 12][i],
                        2 => [13, 14][i],
                        _ => [8, 9, 15, 16][i],
                    },
                )
            }
            Op::TrackMotion => {
                self.ed.moves = crate::editor::Motion::ALL[i];
                return self.action(Op::RecOptions, false);
            }
            Op::RecKey => {
                self.ed.rec_key = i as u16 + 1;
                return self.action(Op::RecOptions, false);
            }
            Op::RecOptions => {
                let target = [
                    Op::DelayMode,
                    Op::Append,
                    Op::TrackMotion,
                    Op::External,
                    Op::RecKey,
                    Op::StartDelay,
                ][i];
                self.action(target, false)?;
                if matches!(target, Op::External | Op::StartDelay) {
                    return self.action(Op::RecOptions, false);
                }
            }
            Op::Insert => match i {
                0 => self.prompt(
                    Op::InsertWait,
                    tr!("Add delay", "Добавить паузу"),
                    tr!("Duration in seconds.", "Длительность в секундах."),
                    "0.100",
                )?,
                1 => self.learn(Op::InsertKey)?,
                2 => self.mouse_options(Op::InsertBtn)?,
                7 => self.prompt(
                    Op::TypeText(false),
                    tr!("Insert text", "Вставить текст"),
                    tr!(
                        "Text will be typed during playback.",
                        "Текст будет введён при воспроизведении."
                    ),
                    "",
                )?,
                8 => self.ed.add(vec![Step::Wheel(120)])?,
                9 => self.ed.add(vec![Step::Wheel(-120)])?,
                10 => self.prompt(
                    Op::InsertMove(0),
                    tr!("Mouse offset", "Смещение мыши"),
                    tr!(
                        "Enter X and Y separated by a space.",
                        "Введите X и Y через пробел."
                    ),
                    "10 0",
                )?,
                11 => self.learn(Op::InsertKeyDown)?,
                12 => self.learn(Op::InsertKeyUp)?,
                13 => self.mouse_options(Op::InsertDown)?,
                3 => return self.action(Op::AddCall(false), false),
                4 => self.special_program(false)?,
                5 => self.prompt(
                    Op::CommandText(false),
                    tr!("Run command", "Выполнить команду"),
                    tr!(
                        "Windows command (cmd). Local use only.",
                        "Команда Windows (cmd). Только для локального запуска."
                    ),
                    "",
                )?,
                6 => self.prompt(
                    Op::LoopCount(false),
                    tr!("Loop", "Цикл"),
                    tr!(
                        "Repeat the selected events 1–999 times.",
                        "Число повторов выделенных событий от 1 до 999."
                    ),
                    "2",
                )?,
                15 => self.ed.add(vec![Step::Horizontal(-120)])?,
                16 => self.ed.add(vec![Step::Horizontal(120)])?,
                _ => self.mouse_options(Op::InsertUp)?,
            },
            Op::InsertBtn => self.ed.add(vec![
                Step::Mouse(i as u8 + 1, true),
                Step::Delay(30),
                Step::Mouse(i as u8 + 1, false),
            ])?,
            Op::InsertDown | Op::InsertUp => self
                .ed
                .add(vec![Step::Mouse(i as u8 + 1, op == Op::InsertDown)])?,
            Op::EditMedia => {
                if matches!(
                    self.ed.draft.steps.get(self.ed.focus),
                    Some(Step::Review(9, _))
                ) {
                    let code = media_labels()[i].0;
                    let k = self.ed.focus;
                    if self.ed.draft.steps.len() >= LIMIT {
                        return Err(tr!("Too many events.", "Слишком много событий.").into());
                    }
                    self.ed.remember();
                    self.ed
                        .draft
                        .steps
                        .splice(k..=k, [Step::Media(code, true), Step::Media(code, false)]);
                } else if let Some(&Step::Media(_, d)) = self.ed.draft.steps.get(self.ed.focus) {
                    self.ed.replace(Step::Media(media_labels()[i].0, d))
                }
            }
            Op::EditBtn => {
                if let Some(&Step::Mouse(_, d)) = self.ed.draft.steps.get(self.ed.focus) {
                    self.ed.replace(Step::Mouse(i as u8 + 1, d))
                }
            }
            Op::StageCount => {
                let mut b = self.book.clone();
                let p = &mut b.profiles[self.index];
                p.set_stage_count(i.saturating_add(2))?;
                self.edit(b)?
            }
            Op::PowerIdle | Op::PowerLow => {
                let mut idle = self.ui.idle;
                let mut low = self.ui.low;
                if op == Op::PowerIdle {
                    idle = (i as u16 + 1) * 60;
                } else {
                    low = (i as u8 + 1) * 5;
                }
                if !self.rt.active() {
                    return Err(tr!("Connect your mouse.", "Подключите мышь.").into());
                }
                self.rt.power(idle, low)?;
                self.sync_power();
            }
            _ => {}
        }
        Ok(())
    }
    fn mouse_options(&mut self, op: Op) -> Result<()> {
        let mut a = button_names().to_vec();
        if op == Op::ChooseMouse {
            a.extend([
                tr!("Scroll up", "Прокрутка вверх"),
                tr!("Scroll down", "Прокрутка вниз"),
                tr!("Double click", "Двойной щелчок"),
                tr!("Scroll left", "Прокрутка влево"),
                tr!("Scroll right", "Прокрутка вправо"),
            ]);
        }
        let selected = match self.binding().base_action().clone() {
            Action::Mouse(b) => b as usize - 1,
            Action::Scroll(x) => {
                if x > 0 {
                    5
                } else {
                    6
                }
            }
            Action::Double => 7,
            Action::Horizontal(n) => {
                if n < 0 {
                    8
                } else {
                    9
                }
            }
            _ => 0,
        };
        let target = if op == Op::ChooseMouse {
            Op::Kind
        } else {
            Op::Insert
        };
        let r = if self.ui.hits.iter().any(|p| p.1 == op) {
            self.ui.anchor(op)
        } else {
            match target {
                Op::Kind => R(734, 286, 340, 39),
                _ => R(32, 342, 238, 36),
            }
        };
        self.ui.popup = Some(Popup::new(
            op,
            r,
            a.iter().map(|t| t.to_string()).collect(),
            selected,
        ));
        Ok(())
    }
    fn dpi_options(&mut self) -> Result<()> {
        let mut items = vec![
            tr!("DPI up", "DPI выше"),
            tr!("DPI down", "DPI ниже"),
            tr!("Cycle", "Смена по кругу"),
        ];
        if self.ui.button < 7 {
            items.extend([
                tr!("Temporary sensitivity", "Временная чувствительность"),
                tr!("DPI on scroll", "DPI колёсиком"),
            ])
        }
        let sel = match self.binding() {
            Action::Dpi(-1) => 1,
            Action::Dpi(0) => 2,
            Action::Clutch(_) => 3,
            Action::DpiWheel => 4,
            _ => 0,
        };
        self.choices(Op::ChooseDpi, &items, sel)
    }
    fn media_options(&mut self) -> Result<()> {
        let chosen = media_labels()
            .iter()
            .position(|m| self.binding() == Action::Media(m.0))
            .unwrap_or(0);
        self.menu(
            Op::ChooseMedia,
            media_labels().iter().map(|v| v.1.into()).collect(),
            chosen,
        )
    }
    pub fn drop_import(&mut self, paths: &[std::path::PathBuf]) -> Result<()> {
        if self.ui.modal.is_some()
            || self.ed.recording.is_some()
            || self.ui.step_drag.is_some()
            || self.ui.sliding.is_some()
        {
            return Err(tr!(
                "Finish the current action and drop the files again.",
                "Завершите текущее действие и перетащите файлы ещё раз."
            )
            .into());
        }
        self.ui.popup = None;
        let (book, profiles, first, review) = crate::synapse::dropped(&self.book, paths)?;
        let added = book.profiles.len() - self.book.profiles.len();
        let macros = book.macros.len() - self.book.macros.len();
        let changed = book != self.book;
        if changed {
            self.edit(book)?;
        }
        self.action(Op::Tab(if profiles { 2 } else { 1 }), false)?;
        if profiles {
            crate::games::include_linked(&mut self.ui.games, &self.book);
            self.ui.profile_scroll = self.book.profiles.len().saturating_sub(10);
        } else if !self.ed.dirty {
            if let Some(i) = first {
                self.ed.load(&self.book, i);
                self.ui.macro_query.clear();
            }
        }
        let message = if review {
            tr!(
                "Macros marked ! are disabled pending review.",
                "Макросы с ! отключены до проверки."
            )
            .to_string()
        } else if !changed {
            tr!(
                "Already in your Pulse library.",
                "Уже есть в библиотеке Pulse."
            )
            .to_string()
        } else if !profiles && self.ed.dirty {
            tr_format!(
                "Added {macros} macros. Your draft is still in the editor.",
                "Добавлено макросов: {macros}. Текущий черновик сохранён в редакторе."
            )
        } else {
            tr_format!(
                "Added {added} profiles and {macros} macros.",
                "Добавлено профилей: {added}, макросов: {macros}."
            )
        };
        self.info(message, review);
        Ok(())
    }
    fn import_profile(&mut self, i: usize) -> Result<()> {
        if i >= self.imports.len() {
            return Err(tr!("Select a profile.", "Выберите профиль.").into());
        }
        self.unused_macros.clear();
        let pack = self.imports.swap_remove(i).1;
        self.imports.clear();
        let mut b = self.book.clone();
        let pack = pack?;
        let review = pack.macros.iter().any(Macro::needs_review);
        b.import(pack)?;
        self.commit(b)?;
        crate::games::include_linked(&mut self.ui.games, &self.book);
        self.scan_games();
        if !self.ed.dirty && self.ed.index.is_none() {
            self.ed.load(&self.book, 0);
        }
        if review {
            self.info(
                tr!(
                    "Review events marked ! to enable these macros.",
                    "В макросах есть события с !. До проверки эти макросы отключены."
                ),
                true,
            );
            return Ok(());
        }
        self.info(
            tr_format!(
                "Added profile “{}”.",
                "Добавлен профиль «{}».",
                self.book.profiles[self.index].name
            ),
            false,
        );
        Ok(())
    }
    fn export<T: serde::Serialize>(&mut self, t: &T, name: &str) -> Result<()> {
        if let Some(path) = file_dialog(self.wnd, true, false, name) {
            let ext = if name.ends_with(".synapse4") {
                "synapse4"
            } else {
                "json"
            };
            if path
                .extension()
                .is_none_or(|x| !x.eq_ignore_ascii_case(ext))
            {
                return Err(tr_format!(
                    "Choose a .{ext} file.",
                    "Выберите расширение .{ext}."
                ));
            }
            let here = std::env::current_dir().map_err(|e| e.to_string())?;
            if path.parent() == Some(here.as_path())
                && ["pulse.json", "pulse.previous.json", "synapse.json"]
                    .iter()
                    .any(|s| path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(s)))
            {
                return Err(tr!(
                    "Use a different name to avoid overwriting your settings.",
                    "Выберите другое имя, чтобы не заменить рабочие настройки."
                )
                .into());
            }
            write_json(t, &path)?;
            self.info(tr!("File saved", "Файл сохранён"), false);
        }
        Ok(())
    }
}

impl App {
    fn deletion_snapshot(&self) -> Box<crate::app::Deleted> {
        Box::new(crate::app::Deleted {
            book: self.book.clone(),
            index: self.index,
            editor: self.ed.clone(),
            bindings: self.ui.bindings.clone(),
            tab: self.ui.tab,
        })
    }
    pub fn action(&mut self, op: Op, confirmed: bool) -> Result<()> {
        if op == Op::Undo
            && self
                .deleted
                .as_ref()
                .is_some_and(|d| d.tab == self.ui.tab && (d.tab == 2 || !self.ed.dirty))
        {
            let snap = self.deleted.take().unwrap();
            if let Err(e) = self.commit_to(snap.book.clone(), snap.index) {
                self.deleted = Some(snap);
                return Err(e);
            }
            if snap.tab == 1 {
                self.ed = snap.editor;
            }
            self.ui.bindings = snap.bindings;
            crate::games::include_linked(&mut self.ui.games, &self.book);
            self.info(tr!("Deletion undone", "Удаление отменено"), false);
            return Ok(());
        }
        let dirty = self.ed.dirty;
        if dirty
            && !confirmed
            && matches!(
                op,
                Op::MacroNew | Op::MacroPick | Op::MacroImport | Op::ToMacro | Op::Quit
            )
        {
            self.confirm(
                op,
                tr!("Discard macro changes?", "Отменить изменения макроса?"),
                tr!(
                    "There are unsaved events in the editor.",
                    "В редакторе остались несохранённые события."
                ),
            );
            return Ok(());
        }
        if confirmed && dirty && matches!(op, Op::MacroPick | Op::Quit | Op::ToMacro) {
            self.ed.load(&self.book, self.ed.index.unwrap_or(0));
        }
        let eidx = self.ed.index.unwrap_or(0);
        let idx = self.index;
        match op {
            Op::Cancel => {
                self.ui.popup = None;
                self.clear_modal();
            }
            Op::Ok => self.ok()?,
            Op::Choice(i) => {
                if let Some(menu) = self.ui.popup.take() {
                    self.ui.hot = None;
                    self.ui.focus = None;
                    if i < menu.items.len() {
                        let index = if menu.op == Op::ImportPick && self.imports.len() > 1 {
                            if i == 0 {
                                self.imports.len()
                            } else {
                                i - 1
                            }
                        } else {
                            i
                        };
                        self.choice(menu.op, index)?;
                    }
                }
            }
            Op::Tab(i) => {
                self.close_search();
                if self.rt.test && i != 0 {
                    self.test_mode()?;
                }
                self.ui.tab = i;
                if i == 2 {
                    self.scan_games();
                }
                self.ui.focus = None;
                if i == 4 && !self.rt.active() {
                    self.refresh()?
                }
                if i == 3 {
                    self.ui.profile_scroll = self
                        .index
                        .saturating_sub(8)
                        .min(self.book.profiles.len().saturating_sub(10));
                }
            }
            Op::LinkGame(i) => self.toggle_game(i)?,
            Op::GameSearch if self.ui.tab == 2 && self.book.profiles[self.index].game_switch => {
                self.open_search()?
            }
            Op::ClearSearch => {
                self.close_search();
                self.ui.query.clear();
                self.ui.link_scroll = 0;
                self.open_search()?;
            }
            Op::Profile => self.menu(
                op,
                self.book.profiles.iter().map(|p| p.name.clone()).collect(),
                idx,
            )?,
            Op::PickProfile(i) => {
                let mut b = self.book.clone();
                b.current = i;
                self.commit(b)?;
                self.ui.layer = 0;
                self.ui.link_scroll = 0;
                self.rt.engine.last = None;
            }
            Op::ShiftHelp => {}
            Op::Layer(l) => self.ui.layer = l,
            Op::Button(i) => self.ui.button = i,
            Op::Kind => {
                let labels = [
                    tr!("Default", "По умолчанию"),
                    tr!("Macro", "Макрос"),
                    tr!("Keyboard", "Клавиатура"),
                    tr!("Mouse function", "Функция мыши"),
                    "HyperShift",
                    tr!("Sensitivity", "Чувствительность"),
                    tr!("Switch profile", "Сменить профиль"),
                    tr!("Multimedia", "Мультимедиа"),
                    tr!("Text", "Текст"),
                    tr!("Launch program", "Запустить программу"),
                    tr!("Disable", "Отключить"),
                ];
                let n = labels
                    .iter()
                    .position(|s| *s == self.binding().kind())
                    .unwrap_or(0);
                self.choices(op, &labels, n)?
            }
            Op::ChooseProgram => {
                if let Some(f) = file_dialog(self.wnd, false, true, "") {
                    let name = f
                        .to_str()
                        .ok_or(tr!("Could not read the path.", "Не удалось прочесть путь."))?;
                    if !valid_program(name) || !f.is_file() {
                        return Err(tr!(
                            "Choose a local .exe program.",
                            "Выберите локальную программу .exe."
                        )
                        .into());
                    }
                    self.assign(Action::Launch(name.to_string()))?;
                }
            }
            Op::ChooseProfile => {
                let mut names = vec![
                    tr!("Next profile", "Следующий профиль").into(),
                    tr!("Previous profile", "Предыдущий профиль").into(),
                ];
                names.extend(self.book.profiles.iter().map(|p| p.name.clone()));
                let index = match self.binding() {
                    Action::PreviousProfile => 1,
                    Action::Go(name) => names.iter().position(|n| *n == name).unwrap_or(0),
                    _ => 0,
                };
                self.menu(op, names, index)?;
            }
            Op::Reset => self.assign(Action::Default)?,
            Op::ChooseMouse => self.mouse_options(op)?,
            Op::ChooseMedia => self.media_options()?,
            Op::ChooseDpi => self.dpi_options()?,
            Op::Text => {
                let val = match self.binding() {
                    Action::Text(t) => t,
                    _ => String::new(),
                };
                self.prompt(
                    op,
                    tr!("Insert text", "Вставить текст"),
                    tr!(
                        "Up to 256 characters. Text is stored in the profile.",
                        "До 256 символов. Текст хранится в профиле."
                    ),
                    &val,
                )?
            }
            Op::ClutchVal => {
                if let Action::Clutch(n) = self.binding() {
                    self.prompt(
                        op,
                        tr!("DPI while held", "DPI при удержании"),
                        tr!(
                            "100–14,000 in steps of 100.",
                            "От 100 до 14 000 с шагом 100."
                        ),
                        &n.to_string(),
                    )?
                }
            }
            Op::Turbo => match self.binding() {
                Action::Turbo(a, _) => self.assign(*a)?,
                a if a.can_repeat() && self.ui.button < 7 => {
                    self.assign(Action::Turbo(Box::new(a), 10))?
                }
                _ => {}
            },
            Op::TurboRate => {
                if let Action::Turbo(_, rate) = self.binding() {
                    self.prompt(
                        op,
                        tr!("Turbo rate", "Частота Turbo"),
                        tr!("1–20 repeats per second.", "От 1 до 20 повторов в секунду."),
                        &rate.to_string(),
                    )?;
                }
            }
            Op::Key => self.learn(op)?,
            Op::ChooseMacro => {
                let name = match self.binding() {
                    Action::Macro(n, _) => n,
                    _ => String::new(),
                };
                let sel = self
                    .book
                    .macros
                    .iter()
                    .position(|m| m.name == name)
                    .unwrap_or(0);
                self.menu(
                    op,
                    self.book.macros.iter().map(|m| m.name.clone()).collect(),
                    sel,
                )?;
            }
            Op::Play => {
                let sel = match self.binding() {
                    Action::Macro(_, m) => match m {
                        Mode::Hold => 0,
                        Mode::Toggle => 1,
                        Mode::Once => 2,
                        _ => 3,
                    },
                    _ => 0,
                };
                self.choices(
                    op,
                    &[
                        tr!("While held", "Пока кнопка нажата"),
                        tr!("Toggle", "Переключатель"),
                        tr!("Once", "Один раз"),
                        tr!("Repeat a set number of times", "Заданное число раз"),
                    ],
                    sel,
                )?;
            }
            Op::Count => {
                if let Action::Macro(_, Mode::Count(n)) = self.binding() {
                    self.prompt(
                        op,
                        tr!("Repeat count", "Сколько раз повторить"),
                        tr!(
                            "Enter a number from 1 to 999.",
                            "Введите число от 1 до 999."
                        ),
                        &n.to_string(),
                    )?
                }
            }
            Op::ToMacro => {
                if let Action::Macro(name, _) = self.binding() {
                    if let Some(i) = self.book.macros.iter().position(|m| m.name == name) {
                        self.ed.load(&self.book, i);
                        self.ui.tab = 1;
                    }
                }
            }
            Op::MacroPick => {
                let order = self.macro_order();
                let pos = order.iter().position(|&i| i == eidx).unwrap_or(0);
                self.menu(
                    op,
                    order
                        .iter()
                        .map(|&i| self.book.macros[i].name.clone())
                        .collect(),
                    pos,
                )?;
            }
            Op::MacroSort => self.choices(
                op,
                &[
                    tr!("Date added", "По порядку добавления"),
                    tr!("Name A → Z", "По имени А → Я"),
                    tr!("Name Z → A", "По имени Я → А"),
                ],
                self.ui.macro_sort,
            )?,
            Op::MacroSearch => self.prompt(
                op,
                tr!("Search macros", "Поиск макросов"),
                tr!("Enter part of the name.", "Введите часть названия."),
                &self.ui.macro_query.clone(),
            )?,
            Op::AddCall(_) => self.menu(
                op,
                self.book.macros.iter().map(|m| m.name.clone()).collect(),
                0,
            )?,
            Op::MacroNew => {
                let val = unique(
                    tr!("New macro", "Новый макрос"),
                    self.book.macros.iter().map(|m| m.name.as_str()),
                );
                self.prompt(
                    op,
                    tr!("New macro", "Новый макрос"),
                    tr!(
                        "Record events and click Save.",
                        "Запишите события и нажмите «Сохранить»."
                    ),
                    &val,
                )?
            }
            Op::MacroName => {
                let name = self.ed.draft.name.clone();
                self.prompt(
                    op,
                    tr!("Macro name", "Название макроса"),
                    tr!(
                        "Profile references will update when you save.",
                        "Ссылки в профилях обновятся при сохранении."
                    ),
                    &name,
                )?
            }
            Op::MacroCopy => {
                let mut m = self.ed.draft.clone();
                m.name = unique(
                    &tr_format!("{} • copy", "{} • копия", m.name),
                    self.book.macros.iter().map(|m| m.name.as_str()),
                );
                self.ed.fresh(m);
                self.info(
                    tr!(
                        "Copy opened in editor. Click Save.",
                        "Копия открыта в редакторе. Нажмите «Сохранить»."
                    ),
                    false,
                );
            }
            Op::MacroSave => {
                let mut b = self.book.clone();
                let i = self.ed.merge(&mut b)?;
                let old = self.book.macros.get(i).map(|m| m.name.clone());
                self.edit(b)?;
                if let Some(name) = old {
                    self.ui
                        .bindings
                        .redirect(&name, Some(&self.ed.draft.name), true);
                }
                self.ed.saved(i);
                if self.ed.draft.needs_review() {
                    self.info(
                        tr!(
                            "Saved. Resolve events marked ! before playback.",
                            "Сохранено. Макрос не запустится, пока есть события с !."
                        ),
                        true,
                    )
                }
            }
            Op::MacroDelete => {
                if !confirmed {
                    self.confirm(
                        op,
                        tr!("Delete macro?", "Удалить макрос?"),
                        tr!(
                            "Assigned buttons will return to their default actions.",
                            "Привязанные кнопки вернутся к обычным действиям."
                        ),
                    );
                    return Ok(());
                }
                if let Some(i) = self.ed.index {
                    let mut b = self.book.clone();
                    let snap = self.deletion_snapshot();
                    let name = b.macros.remove(i).name;
                    for p in &mut b.profiles {
                        for a in p.binds.iter_mut().flatten() {
                            if matches!(a,Action::Macro(n,_)if *n==name) {
                                *a = Action::Default
                            }
                        }
                    }
                    self.edit(b)?;
                    self.ui.bindings.redirect(&name, None, true);
                    self.ed.deleted(i);
                    self.deleted = Some(snap);
                    self.ui.undo_delete = true;
                }
                self.ed.load(&self.book, 0);
            }
            Op::Undo | Op::Redo => match self.ui.tab {
                0 => self.restore_binding(op == Op::Redo)?,
                1 => self.ed.restore(&self.book, op == Op::Redo),
                _ => {}
            },
            Op::AllMacros | Op::AllProfiles => {
                let profiles = op == Op::AllProfiles;
                let (pack, omitted) = crate::synapse::library_export(&self.book, profiles)?;
                self.export(
                    &pack,
                    if profiles {
                        "Pulse.profiles.json"
                    } else {
                        "Pulse.macros.json"
                    },
                )?;
                if self.ui.message == tr!("File saved", "Файл сохранён") {
                    if omitted {
                        self.info(
                            tr!(
                                "File saved without program launch assignments.",
                                "Файл сохранён без назначений запуска программ."
                            ),
                            false,
                        );
                    } else if self.ed.dirty {
                        self.info(tr!("Saved macro versions exported. Your draft is still in the editor.","В файл вошли сохранённые версии макросов. Черновик остался в редакторе."),false);
                    }
                }
            }
            Op::MacroImport => {
                if let Some(file) = file_dialog(self.wnd, false, false, "@macro") {
                    self.macro_imports = crate::synapse::macro_file(&file)?;
                    if self.macro_imports.len() == 1 {
                        return self.choice(Op::PickImportedMacro, 0);
                    }
                    let labels = self
                        .macro_imports
                        .iter()
                        .map(|m| format!("{}   ·   {}", m.name, seconds_value(m.duration())))
                        .collect();
                    self.ui.popup = Some(Popup::new(
                        Op::PickImportedMacro,
                        R(452, 145, 360, 38),
                        labels,
                        0,
                    ));
                }
            }
            Op::MacroExport => self.choices(op, &["Pulse (.json)", "Razer (.xml)"], 0)?,
            Op::SelectStep(i) => self.ed.extend(i, crate::platform::shift_down()),
            Op::Group => self.choices(
                op,
                &[
                    tr!("Select all     Ctrl+A", "Выделить всё     Ctrl+A"),
                    tr!("Copy     Ctrl+C", "Копировать     Ctrl+C"),
                    tr!("Cut     Ctrl+X", "Вырезать     Ctrl+X"),
                    tr!("Paste     Ctrl+V", "Вставить     Ctrl+V"),
                    tr!("Duplicate     Ctrl+D", "Дублировать     Ctrl+D"),
                    tr!("Repeat block…", "Повторить блок…"),
                    tr!("Change all delays…", "Изменить все паузы…"),
                    tr!("Delete     Del", "Удалить     Del"),
                    tr!("Loop selection…", "Цикл по выделению…"),
                ],
                0,
            )?,

            Op::MacroActions => self.choices(
                op,
                &[
                    tr!("Rename", "Переименовать"),
                    tr!("Duplicate", "Создать копию"),
                    tr!("Import", "Импортировать"),
                    tr!("Export", "Экспортировать"),
                    tr!("Export all macros", "Экспортировать все макросы"),
                    tr!("Delete macro", "Удалить макрос"),
                ],
                0,
            )?,
            Op::RecOptions => {
                let mode = match self.ed.fixed {
                    None => tr!("Actual", "Фактическая").into(),
                    Some(0) => tr!("No delay", "Без задержек").into(),
                    Some(n) => seconds_value(n.into()) + tr!(" s", " с"),
                };
                let mark = |on: bool| {
                    if on {
                        tr!("On", "Вкл.")
                    } else {
                        tr!("Off", "Выкл.")
                    }
                };
                let mut items = vec![
                    tr_format!("Delay    ·    {mode}", "Задержка    ·    {mode}"),
                    tr_format!(
                        "Recording    ·    {}",
                        "Запись    ·    {}",
                        self.ed.position.label()
                    ),
                    tr_format!(
                        "Mouse movement    ·    {}",
                        "Движения мыши    ·    {}",
                        self.ed.moves.label()
                    ),
                    tr_format!(
                        "Another window    ·    {}",
                        "В другом окне    ·    {}",
                        mark(self.ed.external)
                    ),
                    tr_format!(
                        "Recording key    ·    F{}",
                        "Клавиша записи    ·    F{}",
                        self.ed.rec_key
                    ),
                ];
                if !self.ed.external {
                    items.push(tr_format!(
                        "3-second countdown    ·    {}",
                        "Отсчёт 3 секунды    ·    {}",
                        mark(self.ed.delay_start)
                    ))
                }
                self.menu(op, items, 0)?;
            }
            Op::QuickAdd(8) => self.choices(
                Op::Edges(8),
                &[
                    tr!("Up", "Вверх"),
                    tr!("Down", "Вниз"),
                    tr!("Left", "Влево"),
                    tr!("Right", "Вправо"),
                ],
                0,
            )?,
            Op::Edges(10) => self.choices(
                op,
                &[
                    tr!("From start point", "От начальной точки"),
                    tr!("Screen", "От экрана"),
                    tr!("Window", "От окна"),
                ],
                0,
            )?,
            Op::QuickAdd(id) => return self.choice(Op::Insert, id),
            Op::Edges(_) => self.choices(
                op,
                &[tr!("Press", "Нажать"), tr!("Release", "Отпустить")],
                0,
            )?,
            Op::Remove => self.ed.remove(),
            Op::Move(n) => self.ed.move_step(n),
            Op::Edit => {
                if self.ed.selection().len() > 1 {
                    return self.action(Op::Group, false);
                }
                if let Some(&s) = self.ed.draft.steps.get(self.ed.focus) {
                    match s {
                        Step::Delay(ms) => self.prompt(
                            Op::EditWait,
                            tr!("Edit delay", "Изменить паузу"),
                            tr!("0–600 seconds.", "От 0 до 600 секунд."),
                            &seconds_value(ms.into()),
                        )?,
                        Step::TextInput(t) => self.prompt(
                            Op::TypeText(true),
                            tr!("Edit text", "Изменить текст"),
                            tr!("Text to type.", "Текст для ввода."),
                            &t.text(),
                        )?,
                        Step::Review(7, _) => return self.action(Op::AddCall(true), false),
                        Step::Review(5, n) => {
                            if n.text().chars().any(char::is_control)
                                || n.text().encode_utf16().count() > 1000
                            {
                                return Err(tr!(
                                    "Replace the command manually.",
                                    "Замените команду вручную."
                                )
                                .into());
                            }
                            self.prompt(
                                Op::CommandText(true),
                                tr!("Allow command from file?", "Разрешить команду из файла?"),
                                tr!(
                                    "Review the entire command. Saving allows it to run.",
                                    "Проверьте всю команду. Сохранение разрешит запуск."
                                ),
                                &n.text(),
                            )?
                        }
                        Step::Review(8, _) | Step::ProfileTarget(_) => self.menu(
                            Op::ReviewProfile,
                            self.book.profiles.iter().map(|p| p.name.clone()).collect(),
                            self.index,
                        )?,
                        Step::Review(12, _) => {
                            return Err(tr!(
                                "Links disabled. Delete or replace this event.",
                                "Ссылки отключены. Удалите или замените это событие."
                            )
                            .into())
                        }
                        Step::Review(10, _) => self.special_program(true)?,
                        Step::Review(9, _) => self.menu(
                            Op::EditMedia,
                            media_labels().iter().map(|v| v.1.into()).collect(),
                            0,
                        )?,
                        Step::Review(..) => {
                            return Err(tr!(
                                "This action requires Razer hardware. Replace or delete it.",
                                "Это действие требует устройства Razer. Замените его или удалите."
                            )
                            .into())
                        }
                        Step::Call(_) => return self.action(Op::AddCall(true), false),
                        Step::Run(n) => self.prompt(
                            Op::CommandText(true),
                            tr!("Run command", "Выполнить команду"),
                            tr!(
                                "Windows command (cmd). Local use only.",
                                "Команда Windows (cmd). Только для локального запуска."
                            ),
                            &n.text(),
                        )?,
                        Step::Program(_) => self.special_program(true)?,
                        Step::Loop(n) => self.prompt(
                            Op::LoopCount(true),
                            tr!("Edit loop", "Изменить цикл"),
                            tr!("Enter 1–999 repeats.", "Число повторов от 1 до 999."),
                            &n.to_string(),
                        )?,
                        Step::EndLoop => {
                            return Err(tr!(
                                "Change the repeat count at the start of the loop.",
                                "Измените число повторов в начале цикла."
                            )
                            .into())
                        }
                        Step::Key(..) => self.learn(Op::EditKey)?,
                        Step::Mouse(n, _) => self.menu(
                            Op::EditBtn,
                            button_names().iter().map(|v| v.to_string()).collect(),
                            n as usize - 1,
                        )?,
                        Step::Media(n, _) => self.menu(
                            Op::EditMedia,
                            media_labels().iter().map(|v| v.1.into()).collect(),
                            media_labels().iter().position(|m| m.0 == n).unwrap_or(0),
                        )?,
                        Step::Position(x, y, _) => self.prompt(
                            Op::EditMove,
                            tr!("Mouse position", "Позиция мыши"),
                            tr!(
                                "Enter X and Y separated by a space.",
                                "Введите X и Y через пробел."
                            ),
                            &format!("{x} {y}"),
                        )?,
                        Step::Move(x, y) => self.prompt(
                            Op::EditMove,
                            tr!("Mouse offset", "Смещение мыши"),
                            tr!(
                                "Enter X and Y separated by a space.",
                                "Введите X и Y через пробел."
                            ),
                            &format!("{x} {y}"),
                        )?,
                        Step::Horizontal(n) | Step::Wheel(n) => self.prompt(
                            Op::EditWheel,
                            tr!("Scroll", "Прокрутка"),
                            tr!(
                                "One step is 120. The sign sets the direction.",
                                "Один шаг — 120. Знак задаёт направление."
                            ),
                            &n.to_string(),
                        )?,
                        _ => {}
                    }
                }
            }
            Op::Clear => {
                if self.ed.draft.steps.is_empty() {
                    return Ok(());
                }
                if confirmed {
                    self.ed.remember();
                    self.ed.draft.steps.clear();
                    self.ed.select(0);
                } else {
                    self.confirm(
                        op,
                        tr!("Clear event list?", "Очистить список событий?"),
                        tr!(
                            "Press Ctrl+Z in the editor to restore events.",
                            "Чтобы вернуть события, нажмите Ctrl+Z в редакторе."
                        ),
                    );
                }
            }
            Op::External => self.ed.external = !self.ed.external,
            Op::StartDelay => self.ed.delay_start = !self.ed.delay_start,
            Op::Record => {
                let session = if self.ed.external && !self.demo {
                    Some(crate::capture::Session::arm(
                        self.wnd,
                        self.clock.now(),
                        self.ed.rec_key,
                    )?)
                } else {
                    None
                };
                self.halt()?;
                self.external = session;
                self.ui.message.clear();
                self.ed.begin_recording(self.clock.now());
                self.ui.focus = None;
            }
            Op::RecStop => {
                let outside = self.external.take().is_some();
                let r = self.ed.finish();
                if outside {
                    self.show();
                }
                self.resume();
                r?;
                self.info(
                    tr!(
                        "Recording ready. Click Save to apply.",
                        "Запись в редакторе. Нажмите «Сохранить», чтобы применить."
                    ),
                    false,
                );
            }
            Op::RecCancel => {
                if self.external.take().is_some() {
                    self.show();
                }
                self.ed.recording = None;
                self.resume();
                self.info(tr!("Recording canceled", "Запись отменена"), false);
            }
            Op::DelayMode => self.choices(
                op,
                &[
                    tr!("Actual", "Фактическая"),
                    tr!("Fixed", "Фиксированная"),
                    tr!("No delay", "Без задержек"),
                ],
                match self.ed.fixed {
                    None => 0,
                    Some(0) => 2,
                    _ => 1,
                },
            )?,
            Op::TrackMotion => self.menu(
                op,
                crate::editor::Motion::ALL
                    .iter()
                    .map(|m| m.label().into())
                    .collect(),
                self.ed.moves as usize,
            )?,
            Op::RecKey => self.menu(
                op,
                (1..=11).map(|n| format!("F{n}")).collect(),
                self.ed.rec_key as usize - 1,
            )?,

            Op::Append => {
                let all = crate::editor::RecordPosition::ALL;
                self.choices(
                    op,
                    &all.map(|v| v.label()),
                    all.iter().position(|p| *p == self.ed.position).unwrap_or(0),
                )?;
            }
            Op::EventMenu => {}
            Op::Axes => {
                let p = &self.book.profiles[idx];
                let text = if p.y_stages[p.stage].is_some() {
                    format!("{} {}", p.dpi(), p.dpi_y())
                } else {
                    p.dpi().to_string()
                };
                self.prompt(
                    op,
                    tr!("X and Y DPI", "DPI по осям X и Y"),
                    tr!(
                        "Separate X and Y with a space. One value links both axes.",
                        "X и Y через пробел. Одно число связывает оси."
                    ),
                    &text,
                )?;
            }
            Op::DpiValue => self.prompt(
                op,
                tr!("Sensitivity", "Чувствительность"),
                tr!(
                    "100–14,000 DPI in steps of 100.",
                    "От 100 до 14 000 DPI, шаг 100."
                ),
                &self.book.profiles[idx].dpi().to_string(),
            )?,
            Op::DpiDelta(d) => {
                self.set_dpi((self.book.profiles[idx].dpi() as i32 + d).clamp(100, 14000) as u16)?
            }
            Op::DpiSlide => {}
            Op::StageCount => {
                let p = &self.book.profiles[idx];
                if p.multi_dpi() {
                    self.menu(op, (2..=5).map(|n| n.to_string()).collect(), p.count - 2)?;
                }
            }
            Op::DpiStep(_) | Op::Stages | Op::Rate(_) => {
                let mut b = self.book.clone();
                let p = &mut b.profiles[idx];
                match op {
                    Op::DpiStep(i) if p.multi_dpi() && i < p.count => p.stage = i,
                    Op::DpiStep(_) => return Ok(()),
                    Op::Stages => p.toggle_stages(),
                    Op::Rate(n) => p.rate = n,
                    _ => {}
                }
                self.edit(b)?;
            }
            Op::ProfileNew => {
                let name = unique(
                    tr!("New profile", "Новый профиль"),
                    self.book.profiles.iter().map(|p| p.name.as_str()),
                );
                self.prompt(
                    op,
                    tr!("New profile", "Новый профиль"),
                    tr!("Name in the profile list", "Имя для списка профилей"),
                    &name,
                )?
            }
            Op::ProfileName => {
                let name = self.book.profiles[idx].name.clone();
                self.prompt(
                    op,
                    tr!("Rename profile", "Переименовать профиль"),
                    tr!("Enter a unique name.", "Укажите уникальное имя."),
                    &name,
                )?
            }
            Op::ProfileCopy => {
                let mut b = self.book.clone();
                let mut p = b.profiles[idx].clone();
                p.name = unique(
                    &tr_format!("{} • copy", "{} • копия", p.name),
                    b.profiles.iter().map(|p| p.name.as_str()),
                );
                p.apps.clear();
                p.game_switch = false;
                b.current = b.profiles.len();
                b.profiles.push(p);
                self.commit(b)?;
            }
            Op::ProfileDelete => {
                if self.book.profiles.len() == 1 {
                    return Err(tr!(
                        "Keep at least one profile.",
                        "Оставьте хотя бы один профиль."
                    )
                    .into());
                }
                if confirmed {
                    let mut b = self.book.clone();
                    let snap = self.deletion_snapshot();
                    let gone = b.profiles.remove(idx);
                    b.redirect(&gone.name, None);
                    b.current = if idx < b.current {
                        b.current - 1
                    } else {
                        b.current.min(b.profiles.len() - 1)
                    };
                    self.commit(b)?;
                    self.ui.bindings.removed(idx);
                    self.ui.bindings.redirect(&gone.name, None, false);
                    self.deleted = Some(snap);
                } else {
                    self.confirm(
                        op,
                        tr!("Delete selected profile?", "Удалить выбранный профиль?"),
                        tr!(
                            "Macros will remain in your Pulse library.",
                            "Макросы останутся в библиотеке Pulse."
                        ),
                    );
                }
            }
            Op::ProfileExport => self.choices(
                op,
                &[
                    "Pulse (.json)",
                    tr!("Synapse 4 · current (test)", "Synapse 4 · текущий (тест)"),
                    tr!("Synapse 4 · all (test)", "Synapse 4 · все (тест)"),
                ],
                0,
            )?,
            Op::ProfileImport | Op::FromSynapse => {
                self.unused_macros.clear();
                self.imports = if op == Op::FromSynapse {
                    crate::synapse::local(&self.book)?
                } else if let Some(f) = file_dialog(self.wnd, false, false, "") {
                    crate::synapse::read_import(&f, &self.book, &mut self.unused_macros)?
                } else {
                    return Ok(());
                };
                if self.imports.len() == 1 && op != Op::FromSynapse {
                    self.import_profile(0)?;
                } else {
                    let mut names: Vec<String> = self
                        .imports
                        .iter()
                        .map(|(n, result)| {
                            result
                                .as_ref()
                                .map(|p| format!("{}   /   {} DPI", n, p.profile.dpi()))
                                .unwrap_or_else(|_| {
                                    tr_format!("{n}   /   review", "{n}   /   проверить")
                                })
                        })
                        .collect();
                    if names.len() > 1 {
                        names.insert(
                            0,
                            tr_format!("Import all ({})", "Импортировать все ({})", names.len()),
                        );
                    }
                    let anchor = self.ui.anchor(op);
                    self.ui.popup = Some(Popup::new(
                        Op::ImportPick,
                        R(anchor.0.min(700), anchor.1, 375, anchor.3),
                        names,
                        0,
                    ));
                    self.info(
                        tr!("Select one profile or import all. Different versions get numbered copies.","Выберите профиль или импортируйте все. Отличающиеся версии получат номер копии."),
                        false,
                    );
                }
            }
            Op::Auto => {
                let mut b = self.book.clone();
                b.profiles[idx].game_switch = !b.profiles[idx].game_switch;
                self.edit(b)?;
                self.ui.query.clear();
                self.ui.scroll_grab = None;
                if self.book.profiles[self.index].game_switch {
                    self.scan_games();
                }
            }
            Op::Startup => {
                if self.demo {
                    self.ui.startup = !self.ui.startup;
                } else {
                    crate::startup::set(!self.ui.startup)?;
                    self.ui.startup = crate::startup::enabled()?;
                }
                self.info(
                    if self.ui.startup {
                        tr!("Start with Windows enabled", "Запуск с Windows включён")
                    } else {
                        tr!("Start with Windows disabled", "Запуск с Windows выключен")
                    },
                    false,
                );
            }
            Op::NotifyGame | Op::NotifyTray => {
                let mut b = self.book.clone();
                if op == Op::NotifyGame {
                    b.notify_game = !b.notify_game;
                } else {
                    b.notify_tray = !b.notify_tray;
                }
                self.edit(b)?;
            }
            Op::StartTray | Op::Notify => {
                let mut b = self.book.clone();
                if op == Op::StartTray {
                    b.start_tray = !b.start_tray;
                } else {
                    b.notifications = !b.notifications;
                }
                self.edit(b)?;
            }
            Op::CloseToTray => {
                let mut b = self.book.clone();
                b.close_to_tray = !b.close_to_tray;
                self.edit(b)?;
            }
            Op::Language => self.choices(
                op,
                &["English", "Русский"],
                usize::from(self.book.language == crate::i18n::Language::Russian),
            )?,
            Op::PowerIdle => self.menu(
                op,
                (1..=15).map(|i| tr_format!("{i} min", "{i} мин")).collect(),
                (self.ui.idle / 60).saturating_sub(1) as usize,
            )?,
            Op::PowerLow => self.menu(
                op,
                (1..=10).map(|i| format!("{}%", i * 5)).collect(),
                self.ui.low.saturating_sub(5) as usize / 5,
            )?,
            Op::Recover => {
                if self.rt.active() {
                    return Ok(());
                }
                if crate::platform::synapse_running() {
                    return Err(tr!(
                        "Exit Synapse from the system tray first.",
                        "Сначала закройте Synapse в трее."
                    )
                    .into());
                }
                if !confirmed {
                    self.confirm(
                        op,
                        tr!("Reconnect mouse?", "Восстановить подключение?"),
                        tr!(
                            "Pulse will reset receiver mode and reconnect to the mouse.",
                            "Pulse сбросит режим приёмника и снова подключится к мыши."
                        ),
                    );
                } else {
                    self.rt.recover()?;
                    self.resume();
                    if !self.rt.active() {
                        return Err(self.rt.blocked.clone());
                    }
                    self.info(tr!("Mouse connected.", "Мышь подключена."), false);
                }
            }
            Op::Quit => {
                self.finish_memory();
                let _ = self.halt();
                self.quit = true;
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::games;
    use crate::platform::wide;
    use std::{env, fs, process::Command};

    fn assert_control(a: &mut App, op: Op, enabled: bool) {
        a.paint();
        assert_eq!(a.ui.hits.iter().any(|(_, id)| *id == op), enabled, "{op:?}");
        if enabled {
            let r = a.ui.anchor(op);
            assert_eq!(a.ui.hit(r.0 + r.2 / 2, r.1 + r.3 / 2), Some(op));
        }
    }

    #[test]
    fn seconds_round_trip() {
        for n in [0, 1, 10, 45, 100, 999, 1000, 12345, 599999, 600000] {
            assert_eq!(delay_ms(&seconds_value(n.into())).unwrap(), n);
        }
        assert_eq!(delay_ms("0,01").unwrap(), 10);
        assert_eq!(delay_ms("10").unwrap(), 10000);
        for v in ["0.0001", "600.001", "-1", "1.2.3", ""] {
            assert!(delay_ms(v).is_err());
        }
    }
    #[test]
    fn editing_session() {
        // Exercise actual disk commits in a private working directory, never
        // changing the working directory of any parallel test or a live app.
        if env::var_os("PULSE_TEST_CHILD").is_none() {
            let dir = env::temp_dir().join(format!("pulse-edit-{}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            let result = Command::new(env::current_exe().unwrap())
                .current_dir(&dir)
                .args(["--exact", "ops::tests::editing_session", "--nocapture"])
                .env("PULSE_TEST_CHILD", &dir)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{} {}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            for file in ["pulse.json", "pulse.previous.json"] {
                fs::remove_file(dir.join(file)).unwrap();
            }
            fs::remove_dir(&dir).unwrap();
            return;
        }
        let dir = env::current_dir().unwrap();
        assert_eq!(
            dir,
            std::path::PathBuf::from(env::var_os("PULSE_TEST_CHILD").unwrap())
        );
        assert!(!dir.join("pulse.json").exists());
        let (wnd, module, icon, frame) = unsafe { crate::window(true) }.unwrap();
        let mut a = App::new(wnd, module, icon, Book::fixture(), frame, true).unwrap();
        let initial = a.book.clone();
        let xml = dir.join("Клик один.XML");
        let json = dir.join("Второй макрос.json");
        let profile = dir.join("Профиль.json");
        let broken = dir.join("Ошибка.json");
        fs::write(&xml,r#"<Macro><Name>Клик</Name><MacroEvent><Type>4</Type><Text>Привет</Text></MacroEvent></Macro>"#).unwrap();
        let mut m = initial.macros[0].clone();
        m.name = "Быстрый клик".into();
        write_json(&m, &json).unwrap();
        let mut pack = initial.bundle(0);
        pack.profile.name = "Игровой тест".into();
        write_json(&pack, &profile).unwrap();
        fs::write(&broken, "{").unwrap();
        assert!(a.drop_import(&[xml.clone(), broken.clone()]).is_err());
        assert_eq!(a.book, initial);
        assert!(!dir.join("pulse.json").exists());
        // Pass a Unicode DROPFILES block through the same handler as Explorer.
        unsafe {
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::System::Memory::*;
            let names: Vec<u16> = xml.as_os_str().encode_wide().chain([0, 0]).collect();
            let handle = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, 20 + 2 * names.len());
            assert!(!handle.is_null());
            let ptr = GlobalLock(handle).cast::<u32>();
            assert!(!ptr.is_null());
            *ptr = 20;
            *ptr.add(4) = 1;
            std::ptr::copy_nonoverlapping(names.as_ptr(), ptr.add(5).cast(), names.len());
            GlobalUnlock(handle);
            a.event(WM_DROPFILES, handle as usize, 0);
        }
        assert_eq!(a.ui.tab, 1, "{}", a.ui.message);
        assert_eq!(a.ed.draft.name, "Клик");
        a.ed.add(vec![Step::Delay(100)]).unwrap();
        let draft = a.ed.draft.clone();
        let batch = [profile.clone(), xml.clone(), json.clone()];
        a.drop_import(&batch).unwrap();
        assert_eq!(a.ui.tab, 2);
        assert_eq!(a.ed.draft, draft);
        assert!(a.ed.dirty);
        assert_eq!(a.book.profiles.len(), initial.profiles.len() + 1);
        assert_eq!(a.book.macros.len(), initial.macros.len() + 2);
        let once = a.book.clone();
        a.drop_import(&batch).unwrap();
        assert_eq!(a.book, once);
        assert_eq!(Book::load().unwrap(), once);
        for path in [xml, json, profile, broken] {
            fs::remove_file(path).unwrap();
        }
        a.commit(initial.clone()).unwrap();
        a.ed = crate::editor::Editor::new(&initial);
        a.ui.tab = 1;
        a.ed.load(&a.book, 0);
        a.action(Op::MacroDelete, true).unwrap();
        assert_eq!(a.book.macros.len() + 1, initial.macros.len());
        a.action(Op::Undo, false).unwrap();
        assert_eq!(a.book, initial);
        assert_eq!(Book::load().unwrap(), initial);
        assert_eq!(a.ed.index, Some(0));
        a.ui.tab = 2;
        let mut linked = initial.clone();
        linked.profiles[a.index].game_switch = true;
        linked.link("Overwatch.exe", Some(a.index));
        a.commit(linked.clone()).unwrap();
        a.action(Op::ProfileDelete, true).unwrap();
        assert_eq!(a.book.profiles.len() + 1, initial.profiles.len());
        a.action(Op::Undo, false).unwrap();
        assert_eq!(Book::load().unwrap(), linked);
        a.ui.tab = 3;
        a.action(Op::NotifyGame, false).unwrap();
        let prefs = Book::load().unwrap();
        assert!(!prefs.notify_game && prefs.notify_tray);
        a.action(Op::NotifyTray, false).unwrap();
        let prefs = Book::load().unwrap();
        assert!(!prefs.notify_game && !prefs.notify_tray);
        a.ui.tab = 0;
        a.commit(initial).unwrap();
        input_styles(&mut a);
        button_history(&mut a);
        editor_history(&mut a);
        dpi_controls(&mut a);
        game_links(&mut a);
        let before = a.book.clone();
        a.imports = vec![
            ("A".into(), Ok(a.book.bundle(0))),
            ("B".into(), Err("bad".into())),
        ];
        assert!(a.choice(Op::ImportPick, 2).is_err());
        assert_eq!(a.book, before);
        assert_eq!(Book::load().unwrap(), before);
        a.imports = vec![
            ("A".into(), Ok(a.book.bundle(0))),
            ("B".into(), Ok(a.book.bundle(1))),
        ];
        a.ui.popup = Some(Popup::new(
            Op::ImportPick,
            R(0, 0, 375, 38),
            vec!["Все".into(), "A".into(), "B".into()],
            0,
        ));
        a.action(Op::Choice(0), false).unwrap();
        assert_eq!(a.book.current, before.current);
        assert_eq!(a.book.profiles.len(), before.profiles.len());
        assert_eq!(a.book.macros, before.macros);
        assert_eq!(Book::load().unwrap(), a.book);
        macro_tools(&mut a);
        let previous = a.book.clone();
        a.action(Op::Tab(3), false).unwrap();
        assert_control(&mut a, Op::Language, true);
        for (index, tab) in [(1, "Настройки"), (0, "Settings")] {
            a.action(Op::Language, false).unwrap();
            a.action(Op::Choice(index), false).unwrap();
            a.paint();
            let loaded = Book::load().unwrap();
            assert_eq!(loaded.profiles, previous.profiles);
            assert_eq!(loaded.macros, previous.macros);
            assert_eq!(
                loaded.language == crate::i18n::Language::Russian,
                index == 1
            );
            crate::i18n::set(loaded.language);
            assert_eq!(tabs()[3], tab);
        }
        drop(a);
        unsafe {
            DestroyWindow(wnd);
        }
    }

    fn macro_tools(a: &mut App) {
        a.action(Op::Tab(1), false).unwrap();
        a.ed.load(&a.book, 0);
        a.ed.fresh(Macro {
            name: "Nested test".into(),
            steps: vec![],
        });
        a.paint();
        for id in [0, 1, 2, 3, 4, 5, 6, 7, 8, 10] {
            assert_control(a, Op::QuickAdd(id), true);
        }
        a.action(Op::RecOptions, false).unwrap();
        a.action(Op::Choice(2), false).unwrap();
        assert_eq!(a.ui.popup.as_ref().unwrap().op, Op::TrackMotion);
        a.action(Op::Choice(3), false).unwrap();
        assert_eq!(a.ed.moves, crate::editor::Motion::Window);
        a.action(Op::Choice(2), false).unwrap();
        a.action(Op::Choice(0), false).unwrap();
        a.action(Op::Choice(4), false).unwrap();
        a.action(Op::Choice(7), false).unwrap();
        assert_eq!(a.ed.rec_key, 8);
        a.action(Op::Choice(4), false).unwrap();
        a.action(Op::Choice(9), false).unwrap();
        assert_eq!(a.ui.popup.as_ref().unwrap().op, Op::RecOptions);
        a.ui.popup = None;
        a.action(Op::QuickAdd(3), false).unwrap();
        a.action(Op::Choice(0), false).unwrap();
        a.accept(Op::LoopCount(false), "2").unwrap();
        a.accept(Op::LoopCount(true), "3").unwrap();
        assert_eq!(a.ed.draft.steps[0], Step::Loop(3));
        a.action(Op::MacroSave, false).unwrap();
        let loaded = Book::load().unwrap();
        let m = loaded.macros.last().unwrap();
        assert_eq!(
            m.expand(&loaded.macros).unwrap().steps,
            loaded.macros[0].steps.repeat(3)
        );
        a.choice(Op::MacroSort, 2).unwrap();
        a.ui.popup = None;
        a.accept(Op::MacroSearch, "nEsTeD").unwrap();
        a.action(Op::Choice(0), false).unwrap();
        assert_eq!(a.ed.draft.name, "Nested test");
        let mut b = a.book.clone();
        for l in 0..2 {
            b.profiles[0].binds[l][1] = Action::Macro(m.name.clone(), Mode::Hold);
        }
        a.commit(b).unwrap();
        a.paint();
        a.accept(Op::CommandText(false), "echo Pulse").unwrap();
        a.action(Op::MacroSave, false).unwrap();
        let disk = Book::load().unwrap();
        assert!(disk.macros.last().unwrap().portable().is_err());
        assert!(matches!(
            disk.profiles[0].binds[0][1],
            Action::Macro(_, Mode::Once)
        ));
        assert!(a.choice(Op::MacroExport, 0).is_err());
    }
    fn input_styles(a: &mut App) {
        use windows_sys::Win32::{
            Graphics::Gdi::*,
            UI::Controls::{EM_GETSEL, EM_REPLACESEL},
        };
        for id in [PROMPT_ID, SEARCH_ID, DELAY_ID] {
            let edit = if id == SEARCH_ID {
                a.open_search().unwrap();
                a.ui.search
            } else {
                a.prompt(
                    if id == DELAY_ID {
                        Op::EditWait
                    } else {
                        Op::ProfileName
                    },
                    "Имя",
                    "Проверка",
                    "0.010",
                )
                .unwrap();
                let Some(Modal::Prompt { edit, .. }) = a.ui.modal else {
                    panic!()
                };
                edit
            };
            unsafe {
                assert_eq!(GetDlgCtrlID(edit), id as i32);
                assert_ne!(GetWindowLongW(edit, GWL_STYLE) & ES_CENTER, 0);
                assert_eq!(
                    GetWindowLongW(edit, GWL_EXSTYLE) as u32 & WS_EX_CLIENTEDGE,
                    0
                );
                let dc = GetDC(edit);
                SendMessageW(a.wnd, WM_CTLCOLOREDIT, dc as usize, edit as isize);
                assert_eq!(GetTextColor(dc), 0xffffff);
                assert_eq!(GetBkColor(dc), crate::draw::rgb(crate::draw::BG));
                ReleaseDC(edit, dc);
                SetWindowTextW(edit, wide("Текст").as_ptr());
                SendMessageW(edit, EM_SETSEL, 0, -1);
                assert_eq!(SendMessageW(edit, EM_GETSEL, 0, 0), 5 << 16);
                SendMessageW(edit, EM_REPLACESEL, 1, wide("Профиль 1").as_ptr() as isize);
                let mut buf = [0u16; 40];
                let n = GetWindowTextW(edit, buf.as_mut_ptr(), 40);
                assert_eq!(String::from_utf16_lossy(&buf[..n as usize]), "Профиль 1");
            }
            if id == SEARCH_ID {
                a.close_search();
                a.ui.query.clear();
            } else {
                a.clear_modal();
            }
        }
    }
    fn button_history(a: &mut App) {
        a.action(Op::ShiftHelp, false).unwrap();
        assert!(a.ui.modal.is_none());
        let home = a.index;
        assert_control(a, Op::Undo, false);
        assert_control(a, Op::Redo, false);
        let original = a.binding();
        a.action(Op::Reset, false).unwrap();
        assert_control(a, Op::Undo, true);
        a.action(Op::Layer(1), false).unwrap();
        a.action(Op::Button(2), false).unwrap();
        let shifted = a.binding();
        a.assign(Action::Keys(vec![29])).unwrap();
        a.action(Op::PickProfile(0), false).unwrap();
        assert_control(a, Op::Undo, false);
        a.assign(Action::Off).unwrap();
        a.action(Op::PickProfile(home), false).unwrap();
        a.action(Op::Undo, false).unwrap();
        assert_eq!((a.ui.layer, a.ui.button), (1, 2));
        assert_eq!(a.binding(), shifted);
        assert_control(a, Op::Undo, true);
        assert_control(a, Op::Redo, true);
        a.action(Op::Undo, false).unwrap();
        assert_eq!(a.binding(), original);
        assert_eq!(a.book.profiles[0].binds[0][2], Action::Off);
        assert_eq!(Book::load().unwrap(), a.book);
        a.action(Op::Redo, false).unwrap();
        assert_eq!(a.binding(), Action::Default);
        // A rejected edit or unchanged value must leave redo available.
        a.action(Op::Button(6), false).unwrap();
        assert!(a.assign(Action::Off).is_err());
        a.action(Op::Button(1), false).unwrap();
        a.assign(Action::Default).unwrap();
        assert_control(a, Op::Redo, true);
        a.assign(Action::Off).unwrap();
        assert_control(a, Op::Redo, false);
        a.action(Op::Undo, false).unwrap();
    }

    fn editor_history(a: &mut App) {
        a.action(Op::Tab(1), false).unwrap();
        assert_control(a, Op::Undo, false);
        let original = a.ed.draft.clone();
        a.action(Op::Append, false).unwrap();
        a.action(Op::Choice(2), false).unwrap();
        assert_eq!(a.ed.position.label(), "Before selection");
        a.action(Op::Append, false).unwrap();
        a.action(Op::Choice(0), false).unwrap();
        a.paint();
        let coord = |r: R| ((r.1 + 12) as isize) << 16 | (r.0 + 105) as isize;
        let first = coord(a.ui.anchor(Op::SelectStep(0)));
        let third = coord(a.ui.anchor(Op::SelectStep(2)));
        a.ed.select(0);
        a.ed.extend(1, true);
        a.event(WM_LBUTTONDOWN, 0, first);
        a.event(WM_MOUSEMOVE, 1, third);
        let v = a.ui.step_drag.as_mut().unwrap();
        assert!(v.active);
        v.advance(v.tick + 16, 0, original.steps.len());
        assert!(v.gap > 0. && v.gap < 1.);
        a.paint();
        assert_eq!(a.ed.draft, original);
        assert!(a.key(
            windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE,
            0,
            true
        ));
        assert!(a.ui.step_drag.is_none());
        a.event(WM_LBUTTONUP, 0, third);
        assert_eq!(a.ed.draft, original);
        a.paint();
        a.event(WM_LBUTTONDOWN, 0, first);
        a.event(WM_MOUSEMOVE, 1, third);
        a.event(WM_LBUTTONUP, 0, third);
        assert!(a.ui.step_drag.is_none());
        assert_eq!(&a.ed.draft.steps[1..3], &original.steps[..2]);
        a.action(Op::Undo, false).unwrap();
        assert_eq!(a.ed.draft, original);
        a.ed.select(0);
        a.paint();
        let r = a.ui.anchor(Op::SelectStep(0));
        a.event(
            WM_RBUTTONUP,
            0,
            ((r.1 + 8) as isize) << 16 | (r.0 + 84) as isize,
        );
        assert!(matches!(
            a.ui.popup.as_ref().map(|v| v.op),
            Some(Op::EventMenu)
        ));
        a.action(Op::Choice(1), false).unwrap();
        assert_eq!(a.ed.draft, original);
        let i = original
            .steps
            .iter()
            .position(|s| matches!(s, Step::Delay(_)))
            .unwrap();
        let row = a.ui.anchor(Op::SelectStep(i));
        let point = ((row.1 + 14) as isize) << 16 | (row.0 + 65) as isize;
        a.event(WM_LBUTTONDOWN, 0, point);
        a.event(WM_LBUTTONUP, 0, point);
        assert!(a.ui.editing_delay());
        let Some(Modal::Prompt { edit, .. }) = a.ui.modal else {
            panic!()
        };
        unsafe {
            let mut text = [0u16; 32];
            let len = GetWindowTextW(edit, text.as_mut_ptr(), 32);
            assert_eq!(String::from_utf16_lossy(&text[..len as usize]), "0.010");
            SetWindowTextW(edit, wide("600.001").as_ptr());
        }
        assert!(a.ok().is_err());
        assert!(a.ui.editing_delay());
        unsafe {
            SetWindowTextW(edit, wide("0.137").as_ptr());
        }
        a.ok().unwrap();
        assert_eq!(a.ed.draft.steps[i], Step::Delay(137));
        a.action(Op::MacroSave, false).unwrap();
        assert_eq!(
            Book::load().unwrap().macros[a.ed.index.unwrap()].steps[i],
            Step::Delay(137)
        );
        a.action(Op::Undo, false).unwrap();
        a.action(Op::MacroSave, false).unwrap();
        assert_eq!(original, a.ed.draft);
        a.ed.select_all();
        a.accept(Op::GroupDelay, "0.045").unwrap();
        a.accept(Op::MacroName, "Клик").unwrap();
        a.action(Op::MacroSave, false).unwrap();
        assert!(!a.ed.dirty);
        assert_control(a, Op::Undo, true);
        a.action(Op::Undo, false).unwrap();
        assert!(a.ed.dirty);
        a.action(Op::Undo, false).unwrap();
        assert_eq!(a.ed.draft, original);
        assert_eq!(a.ed.selection(), 0..4);
        a.action(Op::Redo, false).unwrap();
        a.action(Op::Redo, false).unwrap();
        assert!(!a.ed.dirty);
        a.action(Op::Clear, true).unwrap();
        assert!(a.ed.draft.steps.is_empty());
        a.action(Op::Undo, false).unwrap();
        assert_eq!(a.ed.draft.duration(), 90);
        assert_eq!(a.ed.selection(), 0..4);
        a.action(Op::Tab(0), false).unwrap();
        a.action(Op::Undo, false).unwrap();
        assert_eq!(a.binding(), Action::Macro("Клик".into(), Mode::Hold));
        a.action(Op::Redo, false).unwrap();
        assert_eq!(a.binding(), Action::Default);
    }

    fn dpi_controls(a: &mut App) {
        a.action(Op::Tab(0), false).unwrap();
        let current = a.index;
        let original = a.book.profiles[current].clone();
        assert!(!original.multi_dpi());
        assert_control(a, Op::Axes, true);
        a.action(Op::Tab(3), false).unwrap();
        assert_control(a, Op::Startup, true);
        a.action(Op::Tab(0), false).unwrap();
        a.accept(Op::Axes, "2100 1500").unwrap();
        let restored = Book::load().unwrap();
        assert_eq!(restored.profiles[current].dpi_y(), 1500);
        assert_eq!(restored.profiles[current].dpi(), 2100);
        assert!(a.accept(Op::Axes, "2100 999").is_err());
        a.accept(Op::Axes, &original.dpi().to_string()).unwrap();
        assert_eq!(a.book.profiles[current], original);
        assert_control(a, Op::Stages, true);
        assert_control(a, Op::DpiStep(0), false);
        assert_control(a, Op::StageCount, false);
        assert_control(a, Op::DpiSlide, true);
        a.action(Op::DpiStep(0), false).unwrap();
        assert_eq!(a.book.profiles[current].dpi(), original.dpi());
        a.accept(Op::DpiValue, "2300").unwrap();
        assert_eq!(Book::load().unwrap().profiles[current].dpi(), 2300);
        for (i, v) in original.stages.iter().enumerate() {
            if i != original.stage {
                assert_eq!(a.book.profiles[current].stages[i], *v);
            }
        }
        a.action(Op::Stages, false).unwrap();
        assert_control(a, Op::StageCount, true);
        assert_eq!(a.book.profiles[current].dpi(), 2300);
        let selector = a.ui.anchor(Op::StageCount);
        a.action(Op::StageCount, false).unwrap();
        assert_eq!(a.ui.popup.as_ref().unwrap().rect.2, selector.2);
        assert_eq!(a.ui.popup.as_ref().unwrap().items, ["2", "3", "4", "5"]);
        a.action(Op::Choice(0), false).unwrap();
        assert_eq!(a.book.profiles[current].count, 2);
        assert_eq!(a.book.profiles[current].dpi(), 2300);
        assert_control(a, Op::DpiStep(1), true);
        assert_control(a, Op::DpiStep(2), false);
        a.action(Op::DpiStep(0), false).unwrap();
        a.action(Op::Stages, false).unwrap();
        assert_control(a, Op::StageCount, false);
        assert_control(a, Op::DpiStep(0), false);
        assert_eq!(a.book.profiles[current].dpi(), original.stages[0]);
        a.action(Op::DpiDelta(100), false).unwrap();
        let restored = Book::load().unwrap();
        assert!(!restored.profiles[current].multi_dpi());
        assert_eq!(restored.profiles[current].dpi(), original.stages[0] + 100);
        assert_eq!(restored.profiles[current].count, 2);
    }

    fn game_links(a: &mut App) {
        a.action(Op::Tab(2), false).unwrap();
        let home = a.book.current;
        let old = a.book.owner("bf6.exe").unwrap();
        for exe in ["dota2.exe", "cs2.exe", "r5apex.exe", "rocketleague.exe"] {
            games::push(&mut a.ui.games, games::running(exe).unwrap());
        }
        let bf =
            a.ui.games
                .iter()
                .position(|g| same_exe(&g.exe, "bf6.exe"))
                .unwrap();
        let cs =
            a.ui.games
                .iter()
                .position(|g| same_exe(&g.exe, "cs2.exe"))
                .unwrap();
        assert!(!a.book.profiles[a.index].game_switch);
        assert_control(a, Op::Tab(4), false);
        assert_control(a, Op::GameSearch, false);
        assert_control(a, Op::GameBar, false);
        assert_control(a, Op::LinkGame(bf), false);
        a.action(Op::Auto, false).unwrap();
        assert!(Book::load().unwrap().profiles[a.index].game_switch);
        assert_control(a, Op::GameSearch, true);
        assert_control(a, Op::GameBar, true);
        a.action(Op::PickProfile(2), false).unwrap();
        assert_control(a, Op::GameSearch, false);
        a.action(Op::Auto, false).unwrap();
        assert_control(a, Op::LinkGame(bf), true);
        a.action(Op::LinkGame(bf), false).unwrap();
        assert!(a.ui.modal.is_none());
        assert_eq!(a.book.owner("BF6.exe"), Some(2));
        assert!(a.book.profiles[old].apps.is_empty());
        assert_eq!(a.book.for_app("BF6.exe"), 2);
        assert_control(a, Op::LinkGame(bf), true);
        a.action(Op::LinkGame(bf), false).unwrap();
        assert_eq!(a.book.owner("bf6.exe"), None);
        assert_eq!(a.book.for_app("bf6.exe"), 2);
        assert_control(a, Op::LinkGame(cs), true);
        a.action(Op::LinkGame(cs), false).unwrap();
        assert_eq!(a.ui.games[cs].linked(&a.book), Some(2));
        assert_eq!(a.book.for_app("cs2.exe"), 2);
        assert_eq!(a.book.foreground_profile(None), 2);
        a.action(Op::PickProfile(old), false).unwrap();
        assert_control(a, Op::GameSearch, false);
        a.action(Op::Auto, false).unwrap();
        a.action(Op::LinkGame(cs), false).unwrap();
        assert_eq!(a.book.owner("cs2.exe"), Some(old));
        assert!(a.book.profiles[2].apps.is_empty());
        a.action(Op::Auto, false).unwrap();
        assert!(!a.book.profiles[a.index].game_switch);
        assert_control(a, Op::GameSearch, false);
        assert_control(a, Op::LinkGame(cs), false);
        assert_eq!(a.book.for_app("xdt.exe"), old);
        let loaded = Book::load().unwrap();
        assert_eq!(loaded.for_app("cs2.exe"), old);
        assert_eq!(loaded.owner("cs2.exe"), Some(old));
        assert!(loaded.profiles[2].game_switch);
        assert!(!loaded.profiles[old].game_switch);
        a.action(Op::Auto, false).unwrap();
        assert_eq!(a.book.owner("cs2.exe"), Some(old));
        a.action(Op::LinkGame(cs), false).unwrap();
        assert_eq!(a.book.for_app("cs2.exe"), old);
        assert_eq!(a.book.profiles[home].name, "Desktop");
    }
}
