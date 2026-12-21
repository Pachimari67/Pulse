use crate::{draw::*, editor::Editor, model::*, platform::*, view::*};
use std::ptr::null_mut;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

fn drop_paths(handle: HDROP) -> Result<Vec<std::path::PathBuf>> {
    use std::os::windows::ffi::OsStringExt;
    if handle.is_null() {
        return Err(tr!("Missing file data.", "Нет данных файла.").into());
    }
    unsafe {
        let count = DragQueryFileW(handle, u32::MAX, null_mut(), 0);
        let result = (|| {
            if !(1..=200).contains(&count) {
                return Err(tr!("Drop 1–200 files.", "Перетащите от 1 до 200 файлов.").into());
            }
            let mut paths = Vec::with_capacity(count as usize);
            for i in 0..count {
                let len = DragQueryFileW(handle, i, null_mut(), 0);
                if !(1..=32767).contains(&len) {
                    return Err(tr!(
                        "Could not read file path.",
                        "Не удалось прочитать путь файла."
                    )
                    .into());
                }
                let mut buf = vec![0; len as usize + 1];
                if DragQueryFileW(handle, i, buf.as_mut_ptr(), len + 1) != len {
                    return Err(tr!("Invalid file path.", "Ошибка пути файла.").into());
                }
                paths.push(std::ffi::OsString::from_wide(&buf[..len as usize]).into());
            }
            Ok(paths)
        })();
        DragFinish(handle);
        result
    }
}

#[derive(Default)]
struct MemoryQueue {
    due: u64,
    mask: u8,
    attempts: u8,
    worker: Option<(u8, std::thread::JoinHandle<Result<()>>)>,
}
impl MemoryQueue {
    fn ready(&self, book: &Book, index: usize, now: u64) -> bool {
        self.mask != 0 && self.worker.is_none() && index == book.current && now >= self.due
    }
    fn schedule(&mut self, mask: u8, now: u64) {
        if mask != 0 {
            self.mask |= mask;
            self.due = now + 850;
            self.attempts = 0;
        }
    }
    fn collect(&mut self, wait: bool, now: u64) -> Result<()> {
        if self
            .worker
            .as_ref()
            .is_some_and(|(_, h)| wait || h.is_finished())
        {
            let (mask, worker) = self.worker.take().unwrap();
            if let Err(msg) = worker.join().unwrap_or_else(|_| {
                Err(tr!("Background write failed.", "Ошибка фоновой записи.").into())
            }) {
                if self.attempts < 1 {
                    self.mask |= mask;
                    self.attempts += 1;
                    self.due = now + 3000;
                }
                return Err(msg);
            }
        }
        Ok(())
    }
}
pub struct Deleted {
    pub book: Book,
    pub index: usize,
    pub editor: Editor,
    pub bindings: crate::editor::History<crate::editor::Binding>,
    pub tab: usize,
}
pub struct App {
    pub deleted: Option<Box<Deleted>>,
    notice: Option<(crate::capture::Banner, u64)>,
    game_notice: Option<String>,
    pub wnd: HWND,
    pub instance: HINSTANCE,
    pub icon: HICON,
    pub edit_font: HFONT,
    pub frame: Frame,
    pub book: Book,
    pub imports: crate::synapse::Choices,
    pub unused_macros: Vec<Macro>,
    pub macro_imports: Vec<Macro>,
    pub external: Option<crate::capture::Session>,
    games_rx: Option<Receiver<Vec<crate::games::Game>>>,
    candidate: Option<Receiver<Option<crate::games::Game>>>,
    pub index: usize,
    pub ui: Ui,
    pub ed: Editor,
    pub rt: Runtime,
    pub clock: Clock,
    pub quit: bool,
    pub dirty: bool,
    pub last_fg: HWND,
    profile_wheel: i32,
    pub hidden: bool,
    pub tray_on: bool,
    pub demo: bool,
    last_update: u64,
    pub last_poll: u64,
    probe: Option<Receiver<Result<u8>>>,
    pub was_shift: bool,
    memory: MemoryQueue,
    pub retry_at: u64,
    pub persist_at: Option<u64>,
    pub sleeping: bool,
    pub low_warned: bool,
    pub retry_dpi: u64,
    pub retry_count: u8,
}
impl App {
    pub fn new(
        wnd: HWND,
        instance: HINSTANCE,
        icon: HICON,
        book: Book,
        frame: Frame,
        demo: bool,
    ) -> Result<Self> {
        crate::i18n::set(book.language);
        let f = unsafe {
            CreateFontW(
                -(17. * frame.client).round() as i32,
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                wide("Segoe UI").as_ptr(),
            )
        };
        let mut a = Self {
            wnd,
            instance,
            icon,
            edit_font: f,
            index: if demo {
                book.current
            } else {
                book.foreground_profile(None)
            },
            deleted: None,
            notice: None,
            game_notice: None,
            ed: Editor::new(&book),
            imports: vec![],
            unused_macros: vec![],
            macro_imports: vec![],
            external: None,
            games_rx: None,
            candidate: None,
            book,
            frame,
            ui: Ui::default(),
            rt: Runtime::new(wnd),
            clock: Clock::new()?,
            quit: false,
            dirty: true,
            last_fg: null_mut(),
            profile_wheel: 0,
            hidden: false,
            tray_on: false,
            demo,
            last_update: 0,
            last_poll: 0,
            probe: None,
            was_shift: false,
            memory: MemoryQueue::default(),
            retry_at: 0,
            persist_at: None,
            sleeping: false,
            low_warned: false,
            retry_dpi: 0,
            retry_count: 0,
        };
        crate::games::include_linked(&mut a.ui.games, &a.book);
        if a.book.profiles.iter().any(|p| p.game_switch) {
            a.scan_games();
        }
        a.ui.startup = crate::startup::enabled().unwrap_or(false);
        if demo {
            if let Err(e) = a.refresh() {
                a.rt.blocked = e;
            }
        }
        a.ui.profile_scroll = a
            .index
            .saturating_sub(8)
            .min(a.book.profiles.len().saturating_sub(10));
        Ok(a)
    }
    pub fn scan_games(&mut self) {
        if self.demo || self.games_rx.is_some() || !self.book.profiles.iter().any(|p| p.game_switch)
        {
            return;
        }
        let (tx, rx) = mpsc::channel();
        if std::thread::Builder::new()
            .name("games".into())
            .spawn(move || {
                let _ = tx.send(crate::games::discover());
            })
            .is_ok()
        {
            self.games_rx = Some(rx);
            self.ui.scanning = true;
        }
    }
    pub fn paint(&mut self) {
        if self.hidden && !self.demo {
            return;
        }
        if !self.demo {
            let running =
                self.ui
                    .transitions
                    .update(self.clock.now(), self.ui.tab, self.ui.popup.as_ref());
            if running != self.ui.transitions.running {
                unsafe {
                    if running {
                        SetTimer(self.wnd, 4, 15, None);
                    } else {
                        KillTimer(self.wnd, 4);
                    }
                }
                self.ui.transitions.running = running;
            }
        }
        self.ui.waiting = !self.demo && !self.rt.active() && self.ed.recording.is_none();
        self.ui
            .paint(&mut self.frame, &self.book, self.index, &self.rt, &self.ed);
        self.dirty = false;
    }
    pub fn render(&mut self) {
        if self.hidden || !self.dirty || self.demo {
            return;
        }
        unsafe {
            if IsIconic(self.wnd) != 0 {
                return;
            }
            self.paint();
            let dc = GetDC(self.wnd);
            if !dc.is_null() {
                self.frame.copy(dc);
                ReleaseDC(self.wnd, dc);
            }
        }
    }
    pub fn redraw(&mut self) {
        self.dirty = true;
    }
    pub fn update_tray(&mut self) {
        if self.demo {
            return;
        }
        let status = if self.rt.test {
            tr!("Testing", "Проверка")
        } else if self.rt.active() {
            tr!("Active", "Активно")
        } else if self.ed.recording.is_some() {
            tr!("Recording macro", "Запись макроса")
        } else {
            tr!("Connecting", "Подключение")
        };
        let title = format!(
            "Pulse  •  {}  •  {}",
            self.book.profiles[self.index].name, status
        );
        if !self.tray_on || !tray(self.wnd, NIM_MODIFY, self.icon, &title) {
            self.tray_on = tray(self.wnd, NIM_ADD, self.icon, &title);
        }
    }
    pub fn hide(&mut self) {
        self.close_search();
        if self.ed.recording.is_some() && self.external.is_none() {
            self.do_action(Op::RecStop);
        }
        self.update_tray();
        if self.tray_on {
            unsafe {
                ShowWindow(self.wnd, SW_HIDE);
            }
            self.hidden = true;
            unsafe {
                KillTimer(self.wnd, 4);
            }
            self.ui.transitions = Transitions::default();
            self.frame.compact(true);
        } else if !self.demo {
            self.info(
                tr!(
                    "Windows could not show the tray icon.",
                    "Windows не показала значок в трее."
                ),
                true,
            );
        }
    }
    fn flash(&mut self, text: &str) {
        if !self.demo {
            self.notice = crate::capture::Banner::notice(text)
                .ok()
                .map(|b| (b, self.clock.now() + 2100));
        }
    }
    pub fn show(&mut self) {
        self.notice = None;
        self.hidden = false;
        self.frame.compact(false);
        if !self.demo {
            unsafe {
                ShowWindow(self.wnd, SW_RESTORE);
                SetForegroundWindow(self.wnd);
            }
        }
        self.redraw();
    }
    pub fn queue_memory(&mut self, mask: u8) {
        if !self.demo && !self.rt.test {
            self.memory.schedule(mask, self.clock.now());
        }
    }
    fn sync_memory(&mut self, wait: bool) {
        let now = self.clock.now();
        if let Err(e) = self.memory.collect(wait, now) {
            self.info(tr_format!("Mouse memory · {e}", "Память мыши: {e}"), true);
        }
        if self.demo
            || self.rt.test
            || !self.rt.active()
            || self.memory.worker.is_some()
            || self.memory.mask == 0
        {
            return;
        }
        if !wait
            && (!self.memory.ready(&self.book, self.index, now)
                || self.rt.engine.busy()
                || self.ui.sliding.is_some()
                || self.rt.pending().is_some()
                || self.probe.is_some())
        {
            return;
        }
        let Some(target) = self.rt.memory_target() else {
            return;
        };
        let p = self.book.profiles[self.book.current].clone();
        let mask = self.memory.mask;
        if wait {
            self.rt.drain_live();
        }
        let work = move || {
            let c = crate::mouse::Control::open_for_capture()?;
            if !c.same_receiver(&target) {
                return Err(tr!("Receiver changed.", "Приёмник изменился.").into());
            }
            c.save_onboard(&p, mask)
        };
        if wait {
            match work() {
                Ok(()) => self.memory.mask = 0,
                Err(e) => self.info(tr_format!("Mouse memory · {e}", "Память мыши: {e}"), true),
            }
        } else {
            match std::thread::Builder::new()
                .name("Pulse memory".into())
                .spawn(work)
            {
                Ok(handle) => {
                    self.memory.worker = Some((mask, handle));
                    self.memory.mask = 0;
                }
                Err(e) => {
                    self.memory.due = now + 3000;
                    self.info(e.to_string(), true);
                }
            }
        }
    }
    pub fn finish_memory(&mut self) {
        self.sync_memory(true);
    }
    pub fn halt(&mut self) -> Result<()> {
        if let Err(e) = self.memory.collect(true, self.clock.now()) {
            self.info(e, true);
        }
        self.save_changes();
        self.probe = None;
        let active = self.rt.active();
        let r = self.rt.stop();
        self.clock.schedule(None)?;
        self.last_fg = null_mut();
        if active {
            self.index = self.book.current;
            self.was_shift = false;
            self.ui.layer = 0;
            self.update_tray();
            self.redraw();
        }
        r
    }
    pub fn resume(&mut self) {
        if self.rt.active() || self.sleeping || self.ed.recording.is_some() || self.quit {
            return;
        }
        let now = self.clock.now();
        let h = foreground();
        self.index = if self.demo || h.is_null() || own_window(h) {
            self.book.current
        } else {
            self.book.for_app(&process_name(h))
        };
        match self.rt.enable(&self.book.profiles[self.index], false) {
            Ok(()) => {
                self.ui.message.clear();
                self.ui.error = false;
                self.ui.layer = 0;
                self.last_fg = null_mut();
                self.last_poll = now;
                self.retry_at = 0;
                self.retry_count = 0;
                self.sync_power();
                if let Err(e) = self.sync_focus() {
                    self.failed(e);
                    return;
                }
                self.check_battery();
            }
            Err(e) => {
                self.rt.status = None;
                self.rt.blocked = e;
                self.retry_at = self.clock.now() + 3000;
            }
        }
        self.update_tray();
        self.redraw();
    }
    pub fn test_mode(&mut self) -> Result<()> {
        if !self.rt.active() {
            self.rt.enable(&self.book.profiles[self.index], true)?;
        } else {
            self.rt.cancel()?;
            self.rt.test = !self.rt.test;
            self.rt.preview = true;
            self.rt.configure(&self.book.profiles[self.index])?;
        }
        self.ui.message.clear();
        self.ui.layer = 0;
        self.ui.tab = 0;
        self.last_fg = null_mut();
        self.last_poll = self.clock.now();
        self.sync_focus()?;
        self.update_tray();
        Ok(())
    }
    fn written(&mut self) {
        if !self.rt.poll_writes() {
            return;
        }
        if self.rt.pending().is_none() {
            if let Some(msg) = self.rt.sync_error.clone() {
                self.info(
                    tr_format!(
                        "DPI and polling rate not confirmed. {msg}",
                        "DPI и частота не подтверждены. {msg}"
                    ),
                    true,
                );
                if self.retry_count < 2 {
                    self.retry_dpi = self.clock.now() + 800;
                }
            } else {
                self.retry_count = 0;
                self.retry_dpi = 0;
                if self.ui.error && self.ui.message.starts_with("DPI") {
                    self.ui.message.clear();
                }
            }
        }
        self.redraw();
    }
    pub fn cancel_slide(&mut self) {
        if self.ui.sliding.take().is_some() {
            let p = &self.book.profiles[self.index];
            if self.rt.active() && !self.rt.test {
                let _ = self.rt.apply(p);
            }
        }
    }
    pub fn failed(&mut self, msg: String) {
        let _ = self.halt();
        self.rt.status = None;
        self.retry_at = self.clock.now() + 2400;
        self.rt.blocked = msg.clone();
        self.info(msg, true);
    }
    pub fn do_action(&mut self, op: Op) {
        if op != Op::GameSearch && !self.ui.search.is_null() {
            self.close_search();
        }
        let via_key = self.ui.focus == Some(op);
        self.ui.pressed = None;
        self.ui.focus = None;
        self.ui.hot = None;
        if self.ui.modal.is_none() {
            self.ui.message.clear();
            self.ui.error = false;
        }
        if let Err(e) = self.action(op, false) {
            self.info(e, true)
        } else if !self.demo
            && matches!(
                op,
                Op::Turbo
                    | Op::Stages
                    | Op::Auto
                    | Op::Notify
                    | Op::NotifyTray
                    | Op::NotifyGame
                    | Op::StartTray
                    | Op::CloseToTray
                    | Op::Startup
            )
        {
            self.ui.transitions.toggle = Some((op, self.clock.now()));
        }
        if via_key
            && self.ui.modal.is_none()
            && self.ui.popup.is_none()
            && self.ed.recording.is_none()
        {
            self.ui.focus = Some(op);
        }
        self.redraw();
    }
    fn switch_active(&mut self, index: usize) -> Result<()> {
        if self.index == index {
            return Ok(());
        }
        self.rt.configure(&self.book.profiles[index])?;
        self.close_search();
        self.ui.query.clear();
        self.ui.scroll_grab = None;
        self.index = index;
        self.ui.layer = 0;
        self.ui.link_scroll = 0;
        self.ui.profile_scroll = self
            .index
            .saturating_sub(8)
            .min(self.book.profiles.len().saturating_sub(10));
        self.rt.engine.last = None;
        self.was_shift = false;
        self.update_tray();
        self.redraw();
        Ok(())
    }
    fn sync_focus(&mut self) -> Result<()> {
        if !self.rt.active() {
            return Ok(());
        }
        let h = foreground();
        if h == self.last_fg && (!h.is_null() || self.rt.preview) {
            return Ok(());
        }
        let ours = h == self.wnd
            || h.is_null()
            || own_window(h)
            || self.rt.test
            || self.demo
            || self.ui.modal.is_some();
        if self.rt.engine.busy() {
            self.rt.cancel()?;
        }
        let was_ours = self.rt.preview && !self.last_fg.is_null();
        self.rt.preview = ours;
        self.rt.focus = h;
        self.last_fg = h;
        if !self.rt.test && !self.demo && !h.is_null() {
            // A real return to Pulse ends an automatic game override too.
            // Ignore transient null focus during Alt+Tab.
            let path = if ours { None } else { Some(process_path(h)) };
            let exe = path.as_deref().map(image_name);
            if let Some(name) = exe
                .as_ref()
                .filter(|_| self.book.profiles.iter().any(|p| p.game_switch))
            {
                if let Some(game) = crate::games::running(name) {
                    crate::games::push(&mut self.ui.games, game);
                } else if self.candidate.is_none()
                    && !name.is_empty()
                    && !self.ui.games.iter().any(|g| same_exe(&g.exe, name))
                {
                    if let Some(p) = path {
                        let (tx, rx) = mpsc::channel();
                        if std::thread::Builder::new()
                            .name("game-window".into())
                            .spawn(move || {
                                let _ = tx
                                    .send(crate::games::foreground_game(std::path::Path::new(&p)));
                            })
                            .is_ok()
                        {
                            self.candidate = Some(rx);
                        }
                    }
                }
            }
            if !ours || !was_ours {
                let next = self.book.foreground_profile(exe.as_deref());
                self.switch_active(next)?;
                let linked = exe.filter(|name| {
                    self.book.owner(name) == Some(next) && self.book.profiles[next].game_switch
                });
                if linked != self.game_notice {
                    if linked.is_some() && self.book.notify_game && self.rt.active() {
                        self.flash(&tr_format!(
                            "Profile  ·  {}",
                            "Профиль  ·  {}",
                            self.book.profiles[next].name
                        ));
                    } else if self.game_notice.is_some() {
                        self.notice = None;
                    }
                    self.game_notice = linked;
                }
            }
        }
        self.rt.update_mask(&self.book.profiles[self.index]);
        self.redraw();
        Ok(())
    }
    fn save_changes(&mut self) {
        if self.persist_at.take().is_some() {
            if let Err(e) = self.book.save() {
                self.info(
                    tr_format!(
                        "Could not save selection. {e}",
                        "Не удалось сохранить выбор. {e}"
                    ),
                    true,
                );
            }
        }
    }
    fn choose_button_profile(&mut self, index: usize) -> Result<()> {
        self.switch_active(index)?;
        if self.book.current != index {
            self.book.current = index;
            self.queue_memory(crate::mouse::ALL_SETTINGS);
            self.persist_at = Some(self.clock.now() + 500);
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<()> {
        if let Some(command) = self.rt.flush()? {
            let len = self.book.profiles.len();
            match command {
                Action::Launch(path) => {
                    if valid_program(&path) && std::path::Path::new(&path).is_file() {
                        if let Err(e) = std::process::Command::new(&path).spawn() {
                            self.info(
                                tr_format!(
                                    "Could not launch program. {e}",
                                    "Не удалось открыть программу. {e}"
                                ),
                                true,
                            );
                        }
                    } else {
                        self.info(
                            tr!(
                                "Program not found. Choose the file again.",
                                "Программа не найдена. Выберите файл заново."
                            ),
                            true,
                        );
                    }
                }
                Action::NextProfile => self.choose_button_profile((self.index + 1) % len)?,
                Action::PreviousProfile => {
                    self.choose_button_profile((self.index + len - 1) % len)?
                }
                Action::Go(name) => {
                    if let Some(i) = self.book.profiles.iter().position(|p| p.name == name) {
                        self.choose_button_profile(i)?;
                    } else {
                        self.info(
                            tr!(
                                "Target profile not found. Choose another.",
                                "Целевой профиль не найден. Выберите другой."
                            ),
                            true,
                        );
                    }
                }
                _ => {}
            }
        }
        if let Some(dpi) = self.rt.wheel_dpi.take() {
            let p = &mut self.book.profiles[self.index];
            p.stages[p.stage] = dpi;
            if self.index == self.book.current {
                self.queue_memory(crate::mouse::LEVELS);
            }
            self.persist_at = Some(self.clock.now() + 500);
            self.redraw();
        }
        if let Some(stage) = self.rt.new_stage.take() {
            let p = &mut self.book.profiles[self.index];
            if p.multi_dpi() && stage < p.count && p.stage != stage {
                p.stage = stage;
                if self.index == self.book.current {
                    self.queue_memory(crate::mouse::LEVELS);
                }
                self.persist_at = Some(self.clock.now() + 500);
                self.redraw();
            }
        }
        self.rt.update_mask(&self.book.profiles[self.index]);
        let shift = self.rt.engine.shift();
        if self.was_shift != shift {
            self.ui.layer = usize::from(shift);
            self.was_shift = shift;
        }
        self.clock.schedule(self.rt.engine.deadline())?;
        Ok(())
    }
    fn input(&mut self, top: Option<u8>, normal: Option<(usize, bool, i16)>) -> Result<()> {
        if !self.rt.active() {
            return Ok(());
        }
        self.sync_focus()?;
        let now = self.clock.now();
        let p = &self.book.profiles[self.index];
        let engine = &mut self.rt.engine;
        if let Some(mask) = top {
            if self.rt.last_state != Some(mask) {
                self.rt.traces += 1;
            }
            self.rt.last_state = Some(mask);
            if self.ui.tab == 0 && (self.rt.test || self.rt.preview) {
                let pressed = mask & !engine.mask;
                if pressed & 2 != 0 {
                    self.ui.button = 1;
                } else if pressed & 1 != 0 {
                    self.ui.button = 0;
                }
            }
            engine.top(mask, p, &self.book.macros, now);
        }
        if let Some((i, down, delta)) = normal {
            if self.rt.test && down {
                self.ui.button = i;
            }
            if i >= 7 && engine.adjusting() {
                if down {
                    engine.adjust_wheel(delta);
                }
            } else {
                engine.button(i, down, p, &self.book.macros, now);
            }
        }
        self.flush()?;
        if self.rt.preview {
            self.redraw();
        }
        Ok(())
    }
    pub fn on_reader(&mut self) {
        let Some(r) = self.rt.reader.as_mut() else {
            return;
        };
        let result = match r.take() {
            Ok(Some(mask)) => self.input(Some(mask), None),
            Ok(None) => Ok(()),
            Err(e) => Err(e),
        };
        if let Err(e) = result {
            self.failed(e)
        }
    }
    pub fn on_clock(&mut self) {
        self.clock.scheduled = None;
        if !self.rt.active() {
            return;
        }
        if let Err(e) = self.sync_focus() {
            self.failed(e);
            return;
        }
        let now = self.clock.now();
        self.rt.engine.tick(now);
        if let Err(e) = self.flush() {
            self.failed(e);
            return;
        }
        if self.rt.preview && self.rt.engine.deadline().is_none() {
            self.redraw();
        }
    }
    pub fn record_hotkey(&mut self, id: i32) {
        let Some(session) = self.external.as_mut() else {
            return;
        };
        if id == crate::capture::CANCEL {
            self.do_action(Op::RecCancel);
        } else if session.active() {
            self.do_action(Op::RecStop);
        } else if let Err(e) = session.begin(self.clock.now()) {
            self.do_action(Op::RecCancel);
            self.info(e, true);
        } else if let Some(r) = &mut self.ed.recording {
            if r.moves == crate::editor::Motion::Relative {
                r.motion(0, 0, self.clock.now());
            }
        }
    }
    pub fn record_input(&mut self, l: isize) {
        if let (Some(session), Some(rec)) = (&mut self.external, &mut self.ed.recording) {
            if !session.input(l, self.clock.now(), rec) {
                self.do_action(Op::RecStop);
            }
        }
    }
    pub fn periodic(&mut self) {
        if self
            .notice
            .as_ref()
            .is_some_and(|(_, end)| self.clock.now() >= *end)
        {
            self.notice = None;
        }
        if let Some(rx) = &self.candidate {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => (),
                v => {
                    self.candidate = None;
                    if let Ok(Some(g)) = v {
                        crate::games::push(&mut self.ui.games, g);
                        self.redraw();
                    }
                }
            }
        }
        if let Some(rx) = &self.games_rx {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {}
                result => {
                    self.games_rx = None;
                    self.ui.scanning = false;
                    for game in result.unwrap_or_default() {
                        crate::games::push(&mut self.ui.games, game);
                    }
                    self.redraw();
                }
            }
        }
        let now = self.clock.now();
        if self.persist_at.is_some_and(|t| now >= t) && !self.rt.engine.busy() {
            self.save_changes();
        }
        if let (Some(session), Some(rec)) = (&self.external, &self.ed.recording) {
            if !session.tick(now, rec.len()) {
                self.do_action(if session.active() {
                    Op::RecStop
                } else {
                    Op::RecCancel
                });
                return;
            }
        }
        self.written();
        self.sync_memory(false);
        if !self.rt.active() && now >= self.retry_at && !self.demo {
            self.resume();
        }
        if self.rt.active()
            && self.retry_dpi != 0
            && now >= self.retry_dpi
            && !self.rt.engine.busy()
            && self.ui.sliding.is_none()
        {
            self.retry_count += 1;
            self.retry_dpi = 0;
            let p = &self.book.profiles[self.index];
            if !self.rt.test && self.rt.pending().is_none() {
                let _ = self.rt.apply(p);
            }
        }
        if !self.ui.message.is_empty() && now >= self.ui.until {
            self.ui.message.clear();
            self.redraw();
        }
        if self.rt.active() {
            if let Err(e) = self.sync_focus() {
                self.failed(e);
                return;
            }
            // An unplugged USB receiver fails its pending ReadFile. A wireless
            // mouse can separately lose power while a button is held.
            let busy = self.rt.engine.busy();
            if let Some(rx) = &self.probe {
                let response = rx.try_recv();
                match response {
                    Err(TryRecvError::Empty) if now.saturating_sub(self.last_poll) < 1800 => (),
                    Ok(Ok(level)) => {
                        self.probe = None;
                        if let Some(st) = &mut self.rt.status {
                            if st.battery != Some(level) {
                                st.battery = Some(level);
                                self.redraw()
                            }
                        }
                    }
                    _ => {
                        self.probe = None;
                        self.failed(tr!("Mouse unresponsive. Actions stopped. Check the battery and receiver.","Мышь не ответила. Действия остановлены. Проверьте батарейку и приёмник.").into());
                        return;
                    }
                }
            }
            if now.saturating_sub(self.last_poll) > if busy { 3000 } else { 30000 }
                && self.probe.is_none()
            {
                self.last_poll = now;
                let (tx, rx) = mpsc::channel();
                self.probe = Some(rx);
                let _ = std::thread::Builder::new()
                    .name("Pulse HID".into())
                    .spawn(move || {
                        let status = crate::mouse::Control::open().and_then(|d| {
                            if d.mode()? != 3 {
                                return Err(
                                    tr!("Mouse mode changed.", "Режим мыши изменился.").into()
                                );
                            }
                            d.battery()
                        });
                        let _ = tx.send(status);
                    });
            }
            self.check_battery();
        }
        if self.ed.recording.is_some() && now - self.last_update >= 90 {
            if let Some(r) = &mut self.ed.recording {
                r.countdown(now);
            }
            self.redraw();
            self.last_update = now;
        }
    }
    fn check_battery(&mut self) {
        let Some(s) = self.rt.status.as_ref() else {
            return;
        };
        let Some(b) = s.battery else { return };
        let low = s.low.max(10);
        if b <= low && !self.low_warned && self.book.notifications && !self.demo {
            self.low_warned = true;
            notify(
                self.wnd,
                tr!("Low mouse battery", "Низкий заряд мыши"),
                &tr_format!(
                    "DeathAdder V2 X — {b}%. Replace the battery.",
                    "DeathAdder V2 X — {b}%. Замените батарейку."
                ),
            );
        }
        if b > low.saturating_add(2) {
            self.low_warned = false;
        }
    }
    fn stop_drag(&mut self) -> Option<StepDrag> {
        let drag = self.ui.step_drag.take()?;
        if drag.active && !self.demo {
            unsafe {
                KillTimer(self.wnd, 3);
            }
        }
        self.redraw();
        Some(drag)
    }
    fn animate_drag(&mut self) {
        let now = self.clock.now();
        let Some(v) = self.ui.step_drag.as_mut().filter(|v| v.active) else {
            return;
        };
        let len = self.ed.draft.steps.len();
        let old_scroll = self.ed.scroll;
        if v.inside && now >= v.scroll_at {
            let dir = if v.y < 292 {
                -1
            } else if v.y >= 580 {
                1
            } else {
                0
            };
            if dir != 0 {
                self.ed.scroll = self
                    .ed
                    .scroll
                    .saturating_add_signed(dir)
                    .min(len.saturating_sub(8));
                v.scroll_at = now + 115;
            }
        }
        let before = v.gap;
        v.advance(now, self.ed.scroll, len);
        if before != v.gap || self.ed.scroll != old_scroll {
            self.redraw();
        }
    }
    pub fn key(&mut self, vk: u16, l: isize, down: bool) -> bool {
        if self.ui.step_drag.is_some() {
            if down && vk == VK_ESCAPE {
                self.stop_drag();
                self.ui.pressed = None;
                unsafe {
                    ReleaseCapture();
                }
            }
            return true;
        }
        let repeat = (l & (1 << 30)) != 0 && down;
        let scan = ((l as usize >> 16) & 0x1ff) as u16;
        if self.external.is_some() {
            if down && vk == VK_ESCAPE {
                self.do_action(Op::RecCancel);
            }
            return true;
        }
        if self.ed.recording.is_some() {
            if vk == VK_ESCAPE || vk == VK_F1 + self.ed.rec_key - 1 {
                if down && !repeat {
                    self.do_action(if vk == VK_ESCAPE {
                        Op::RecCancel
                    } else {
                        Op::RecStop
                    });
                }
            } else if !repeat && scan & 0xff != 0 {
                self.ed
                    .recording
                    .as_mut()
                    .unwrap()
                    .event(Step::Key(scan, down), self.clock.now());
            }
            return true;
        }
        if down && vk == 0x41 && unsafe { GetKeyState(VK_CONTROL as i32) } < 0 {
            let edit = match &self.ui.modal {
                Some(Modal::Prompt { edit, .. }) => *edit,
                _ => self.ui.search,
            };
            if !edit.is_null() && unsafe { GetFocus() } == edit {
                unsafe {
                    SendMessageW(edit, windows_sys::Win32::UI::Controls::EM_SETSEL, 0, -1);
                }
                return true;
            }
        }
        if let Some(Modal::Keys { keys, .. }) = &mut self.ui.modal {
            if vk == VK_ESCAPE && down {
                self.do_action(Op::Cancel)
            } else if down && !repeat && scan & 255 != 0 && !keys.contains(&scan) && keys.len() < 6
            {
                keys.push(scan);
                self.redraw();
            }
            return true;
        }
        if self.ui.editing_delay()
            && down
            && (vk == VK_TAB || (vk == 0x53 && unsafe { GetKeyState(VK_CONTROL as i32) } < 0))
        {
            self.do_action(Op::Ok);
            if self.ui.modal.is_none() && vk == 0x53 {
                self.do_action(Op::MacroSave);
            }
            return true;
        }
        if self.ui.modal.is_some() {
            if !down {
                return false;
            }
            if vk == VK_RETURN {
                self.do_action(Op::Ok);
                return true;
            }
            if vk == VK_ESCAPE {
                self.do_action(Op::Cancel);
                return true;
            }
            return false;
        }
        if !down {
            return false;
        }
        if self.ui.tab == 2 && self.book.profiles[self.index].game_switch && self.ui.popup.is_none()
        {
            if vk == 0x46 && unsafe { GetKeyState(VK_CONTROL as i32) } < 0 {
                self.do_action(Op::GameSearch);
                return true;
            }
            if !self.ui.search.is_null() {
                if vk == VK_ESCAPE || vk == VK_RETURN || vk == VK_TAB {
                    self.close_search();
                    if vk == VK_ESCAPE {
                        self.ui.query.clear();
                        self.ui.link_scroll = 0;
                    }
                    self.ui.focus = self.ui.hits.iter().find_map(|(_, op)| {
                        if matches!(op, Op::LinkGame(_)) {
                            Some(*op)
                        } else {
                            None
                        }
                    });
                    self.redraw();
                    return true;
                }
                return false;
            }
        }
        if let Some(list) = &mut self.ui.popup {
            match vk {
                VK_ESCAPE => self.ui.popup = None,
                VK_UP => list.step(-1),
                VK_DOWN => list.step(1),
                VK_HOME => list.step(-1000),
                VK_END => list.step(1000),
                VK_RETURN | VK_SPACE => {
                    let i = list.chosen;
                    self.do_action(Op::Choice(i));
                }
                _ => {}
            }
            self.redraw();
            return true;
        }
        if self.ui.tab == 2
            && self.book.profiles[self.index].game_switch
            && matches!(vk, VK_NEXT | VK_PRIOR)
        {
            let step = crate::games::PROFILE_PAGE as isize;
            self.scroll_games(if vk == VK_NEXT { step } else { -step });
            return true;
        }
        let ctrl = unsafe { GetKeyState(VK_CONTROL as i32) } < 0;
        if self.ui.tab == 2 && ctrl && vk == 0x5a && !shift_down() && self.ui.search.is_null() {
            if !repeat {
                self.do_action(Op::Undo);
            }
            return true;
        }
        if self.ui.tab <= 1 && ctrl && matches!(vk, 0x5a | 0x59) {
            if !repeat {
                self.do_action(if vk == 0x59 || shift_down() {
                    Op::Redo
                } else {
                    Op::Undo
                });
            }
            return true;
        }
        if self.ui.tab == 1 && ctrl {
            if repeat {
                return true;
            }
            let result = match vk {
                0x41 => {
                    self.ed.select_all();
                    Ok(())
                }
                0x43 => self.ed.copy_selection().map(|n| {
                    self.info(
                        tr_format!("Copied events — {n}", "Скопировано событий — {n}"),
                        false,
                    )
                }),
                0x58 => self.ed.copy_selection().map(|_| self.ed.remove()),
                0x56 => self.ed.paste(),
                0x44 => self.ed.repeat_selection(1),
                0x53 => self.action(Op::MacroSave, false),
                _ => return false,
            };
            if let Err(e) = result {
                self.info(e, true);
            }
            self.redraw();
            return true;
        }
        match vk {
            VK_ESCAPE => {
                self.ui.focus = None;
                self.redraw()
            }
            VK_TAB => {
                let mut ids = Vec::new();
                for &(_, op) in &self.ui.hits {
                    if !ids.contains(&op) {
                        ids.push(op)
                    }
                }
                let n = ids.len();
                if n == 0 {
                    return true;
                }
                let back = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
                let next = self
                    .ui
                    .focus
                    .and_then(|f| ids.iter().position(|x| *x == f))
                    .map_or(if back { n - 1 } else { 0 }, |i| {
                        if back {
                            (i + n - 1) % n
                        } else {
                            (i + 1) % n
                        }
                    });
                self.ui.focus = Some(ids[next]);
                self.redraw();
            }
            VK_RETURN
                if !repeat
                    && self.ui.tab == 1
                    && matches!(self.ui.focus, None | Some(Op::SelectStep(_))) =>
            {
                if let Some(Op::SelectStep(i)) = self.ui.focus {
                    self.ed.select(i);
                }
                self.do_action(Op::Edit);
            }
            VK_RETURN | VK_SPACE if !repeat => {
                if let Some(op) = self.ui.focus {
                    self.do_action(op)
                }
            }
            VK_UP | VK_DOWN | VK_HOME | VK_END if self.ui.tab == 1 => {
                let next = match vk {
                    VK_HOME => 0,
                    VK_END => self.ed.draft.steps.len(),
                    VK_UP => self.ed.focus.saturating_sub(1),
                    _ => self.ed.focus + 1,
                };
                self.ed.extend(next, shift_down());
                self.redraw();
            }
            VK_LEFT | VK_RIGHT
                if self.ui.tab == 0
                    && matches!(
                        self.ui.focus.or(self.ui.hot),
                        Some(Op::DpiValue | Op::DpiSlide | Op::DpiDelta(_) | Op::DpiStep(_))
                    ) =>
            {
                let focused = self.ui.focus;
                self.do_action(Op::DpiDelta(if vk == VK_LEFT { -100 } else { 100 }));
                self.ui.focus = focused.or(Some(Op::DpiValue));
            }
            VK_DELETE if self.ui.tab == 1 && !repeat => self.do_action(Op::Remove),
            VK_F2 if self.ui.tab == 1 => self.do_action(Op::MacroName),
            VK_F2 if self.ui.tab == 2 => self.do_action(Op::ProfileName),
            _ => return false,
        }
        true
    }
    fn scroll_games(&mut self, d: isize) {
        let bar = self.ui.game_bar(&self.book, self.index);
        self.ui.link_scroll = bar.top.saturating_add_signed(d).min(bar.max);
        self.ui.hot = None;
        self.ui.focus = None;
        self.redraw();
    }
    fn drag_games(&mut self, y: i32) {
        let bar = self.ui.game_bar(&self.book, self.index);
        let grab = *self.ui.scroll_grab.get_or_insert_with(|| {
            if y >= bar.y && y < bar.y + bar.height {
                y - bar.y
            } else {
                bar.height / 2
            }
        });
        self.ui.link_scroll = bar.position(y, grab);
        self.redraw();
    }
    pub(crate) fn text_input(&self, area: R, id: usize, value: &str) -> Result<HWND> {
        let r = area.native(self.frame.client);
        unsafe {
            let dc = GetDC(self.wnd);
            if dc.is_null() {
                return Err(tr!("Could not measure font.", "Не удалось измерить шрифт.").into());
            }
            let old = SelectObject(dc, self.edit_font);
            let mut tm = TEXTMETRICW::default();
            let measured = GetTextMetricsW(dc, &mut tm);
            SelectObject(dc, old);
            ReleaseDC(self.wnd, dc);
            let h = if measured != 0 {
                tm.tmHeight + 1
            } else {
                r.bottom - r.top
            };
            let h = h.min(r.bottom - r.top);
            let edit = CreateWindowExW(
                0,
                wide("EDIT").as_ptr(),
                wide(value).as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | (ES_AUTOHSCROLL | ES_CENTER) as u32,
                r.left,
                r.top + (r.bottom - r.top - h) / 2,
                r.right - r.left,
                h,
                self.wnd,
                id as HMENU,
                self.instance,
                null_mut(),
            );
            if edit.is_null() {
                return Err(tr!(
                    "Could not open input field.",
                    "Не удалось открыть поле ввода."
                )
                .into());
            }
            SendMessageW(edit, WM_SETFONT, self.edit_font as usize, 1);
            Ok(edit)
        }
    }
    pub fn open_search(&mut self) -> Result<()> {
        use windows_sys::Win32::UI::Controls::{EM_LIMITTEXT, EM_SETSEL};
        unsafe {
            if self.ui.search.is_null() {
                let edit = self.text_input(SEARCH_EDIT, SEARCH_ID, &self.ui.query)?;
                self.ui.search = edit;
                SendMessageW(edit, EM_LIMITTEXT, 96, 0);
            }
            SetFocus(self.ui.search);
            SendMessageW(self.ui.search, EM_SETSEL, 0, -1);
        }
        self.redraw();
        Ok(())
    }
    fn update_search(&mut self) {
        if self.ui.search.is_null() {
            return;
        }
        let mut buf = [0u16; 100];
        let n = unsafe { GetWindowTextW(self.ui.search, buf.as_mut_ptr(), 100) };
        let text = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        if text != self.ui.query {
            self.ui.query = text;
            self.ui.link_scroll = 0;
            self.ui.hot = None;
            self.redraw();
        }
    }
    pub fn close_search(&mut self) {
        if !self.ui.search.is_null() {
            self.update_search();
            let edit = std::mem::replace(&mut self.ui.search, null_mut());
            unsafe {
                if GetFocus() == edit {
                    SetFocus(self.wnd);
                }
                DestroyWindow(edit);
            }
            self.redraw();
        }
    }
    fn wheel(&mut self, x: i32, y: i32, delta: i16) {
        if delta == 0 {
            return;
        }
        let picker = self
            .ui
            .popup
            .as_ref()
            .is_none_or(|list| list.op == Op::Profile);
        if PROFILE_FIELD.hit(x, y)
            && picker
            && self.ui.modal.is_none()
            && self.ui.sliding.is_none()
            && self.ui.pressed.is_none()
            && self.ed.recording.is_none()
            && !self.hidden
        {
            // High-resolution wheels can split a single notch over several messages.
            self.profile_wheel += i32::from(delta);
            let ticks = self.profile_wheel / WHEEL_DELTA as i32;
            self.profile_wheel %= WHEEL_DELTA as i32;
            if ticks == 0 {
                return;
            }
            self.ui.popup = None;
            self.ui.hot = Some(Op::Profile);
            let next =
                (self.index as i32 - ticks).rem_euclid(self.book.profiles.len() as i32) as usize;
            if next != self.index {
                self.ui.message.clear();
                if let Err(error) = self.choose_button_profile(next) {
                    self.failed(error);
                }
            }
            self.redraw();
        } else {
            self.profile_wheel = 0;
            self.scroll(x, y, if delta > 0 { -1 } else { 1 });
        }
    }
    fn scroll(&mut self, x: i32, y: i32, d: isize) {
        if let Some(list) = &mut self.ui.popup {
            list.scroll = list
                .scroll
                .saturating_add_signed(d * 2)
                .min(list.items.len().saturating_sub(10));
        } else if self.ui.modal.is_some() {
            return;
        } else if self.ui.tab == 1 && (294..1096).contains(&x) {
            self.ed.scroll = self
                .ed
                .scroll
                .saturating_add_signed(d * 3)
                .min(self.ed.draft.steps.len().saturating_sub(8));
        } else if self.ui.tab == 2 && x < 400 {
            self.ui.profile_scroll = self
                .ui
                .profile_scroll
                .saturating_add_signed(d * 2)
                .min(self.book.profiles.len().saturating_sub(10));
        } else if self.ui.tab == 2
            && y >= 368
            && self.book.profiles[self.index].game_switch
            && self.ui.scroll_grab.is_none()
        {
            self.scroll_games(d);
        }
        self.redraw()
    }
    fn mouse(&mut self, msg: u32, w: usize, l: isize) {
        let mut pt = POINT {
            x: l as i16 as i32,
            y: (l >> 16) as i16 as i32,
        };
        if matches!(msg, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) {
            unsafe {
                ScreenToClient(self.wnd, &mut pt);
            }
        }
        let (x, y) = (
            (pt.x as f64 / self.frame.client).floor() as i32,
            (pt.y as f64 / self.frame.client).floor() as i32,
        );
        if self.ui.editing_delay()
            && matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_MOUSEWHEEL)
        {
            self.do_action(Op::Ok);
            if self.ui.modal.is_some() {
                return;
            }
        }
        let hit = self.ui.hit(x, y);
        let now = self.clock.now();
        if self.external.is_some() {
            if msg == WM_LBUTTONUP && hit == Some(Op::RecCancel) {
                self.do_action(Op::RecCancel);
            }
            return;
        }
        if let Some(rec) = &mut self.ed.recording {
            let absolute = matches!(
                rec.moves,
                crate::editor::Motion::Screen | crate::editor::Motion::Window
            );
            if absolute && !matches!(hit, Some(Op::RecStop | Op::RecCancel)) {
                crate::capture::record_pointer(self.wnd, rec, now, msg != WM_MOUSEMOVE);
            }
            if msg == WM_MOUSEMOVE {
                if !absolute {
                    rec.motion(pt.x, pt.y, now);
                }
            } else if matches!(msg, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) {
                let amount = ((w >> 16) as i16).clamp(-1200, 1200);
                if amount != 0 {
                    rec.event(
                        if msg == WM_MOUSEHWHEEL {
                            Step::Horizontal(amount)
                        } else {
                            Step::Wheel(amount)
                        },
                        now,
                    );
                }
                return;
            } else if hit.is_none() && self.ui.pressed.is_none() {
                let b = match msg {
                    WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_LBUTTONUP => 1,
                    WM_RBUTTONDOWN | WM_RBUTTONUP => 2,
                    WM_MBUTTONDOWN | WM_MBUTTONUP => 3,
                    WM_XBUTTONDOWN | WM_XBUTTONUP => {
                        if w >> 16 == 1 {
                            4
                        } else {
                            5
                        }
                    }
                    _ => return,
                };
                let down = matches!(
                    msg,
                    WM_LBUTTONDOWN
                        | WM_LBUTTONDBLCLK
                        | WM_RBUTTONDOWN
                        | WM_MBUTTONDOWN
                        | WM_XBUTTONDOWN
                );
                rec.event(Step::Mouse(b, down), now);
                self.redraw();
                return;
            }
        }
        match msg {
            WM_MOUSEMOVE => {
                if let Some(v) = self.ui.step_drag.as_mut() {
                    if !v.active && (y - v.start_y).abs() >= 4 {
                        v.active = true;
                        v.tick = now;
                        v.scroll_at = now + 260;
                        if !self.demo {
                            unsafe {
                                SetTimer(self.wnd, 3, 15, None);
                            }
                        }
                    }
                    if v.active {
                        v.inside = (294..1096).contains(&x) && (272..599).contains(&y);
                        v.y = y.clamp(276, 593);
                        v.advance(now, self.ed.scroll, self.ed.draft.steps.len());
                        self.ui.hot = None;
                        self.redraw();
                        return;
                    }
                }
                if !PROFILE_FIELD.hit(x, y) {
                    self.profile_wheel = 0;
                }
                if self.ui.scroll_grab.is_some() {
                    self.drag_games(y);
                    return;
                }
                if self.ui.sliding.is_some() {
                    let _ = self.slider(x, false);
                    self.redraw();
                }
                let hit = hit.or_else(|| {
                    if self.ui.tab <= 1
                        && self.ui.modal.is_none()
                        && self.ui.popup.is_none()
                        && self.ed.recording.is_none()
                    {
                        let (left, right, top, w) = if self.ui.tab == 1 {
                            (803, 847, 224, 40)
                        } else {
                            (996, 1044, 679, 42)
                        };
                        [(left, Op::Undo), (right, Op::Redo)]
                            .into_iter()
                            .find(|(left, _)| R(*left, top, w, 36).hit(x, y))
                            .map(|(_, op)| op)
                    } else {
                        None
                    }
                });
                if self.ui.hot != hit {
                    self.ui.hot = hit;
                    self.redraw();
                }
            }
            WM_RBUTTONUP
                if self.ui.tab == 1
                    && self.ui.modal.is_none()
                    && self.ui.popup.is_none()
                    && self.ed.recording.is_none() =>
            {
                if let Some(Op::SelectStep(i)) = hit {
                    if !self.ed.selection().contains(&i) {
                        self.ed.select(i);
                    }
                    let edit = if self.ed.selection().len() == 1 {
                        tr!("Edit", "Изменить")
                    } else {
                        tr!("Group actions", "Действия с блоком")
                    };
                    self.ui.popup = Some(Popup::new(
                        Op::EventMenu,
                        R(x, y, 248, 1),
                        [
                            edit,
                            tr!("Copy", "Копировать"),
                            tr!("Cut", "Вырезать"),
                            tr!("Paste before", "Вставить перед"),
                            tr!("Paste after", "Вставить после"),
                            tr!("Duplicate", "Дублировать"),
                            tr!("Delete", "Удалить"),
                        ]
                        .into_iter()
                        .map(String::from)
                        .collect(),
                        0,
                    ));
                    self.ui.focus = None;
                    self.ui.hot = None;
                    self.redraw();
                }
            }
            WM_LBUTTONDBLCLK if matches!(hit, Some(Op::SelectStep(_))) => {
                if let Some(Op::SelectStep(i)) = hit {
                    self.ed.select(i);
                    self.ui.pressed = None;
                    self.do_action(Op::Edit);
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                if hit != Some(Op::GameSearch) {
                    self.close_search();
                }
                if self.ui.popup.is_some() && hit.is_none() {
                    self.ui.popup = None;
                    self.redraw();
                    return;
                }
                if let Some(Op::SelectStep(from)) = hit {
                    let selected = self.ed.selection();
                    let rows = if selected.contains(&from) {
                        selected
                    } else {
                        from..from + 1
                    };
                    let grab = y - 276 - (rows.start as i32 - self.ed.scroll as i32) * 40;
                    self.ui.step_drag = Some(StepDrag {
                        gap: rows.start as f64,
                        rows,
                        grab,
                        start_y: y,
                        y,
                        active: false,
                        inside: true,
                        tick: now,
                        scroll_at: now,
                    });
                }
                self.ui.pressed = hit;
                self.ui.focus = None;
                if hit == Some(Op::GameBar) {
                    self.drag_games(y);
                }
                if hit == Some(Op::DpiSlide) {
                    let _ = self.slider(x, false);
                }
                if hit.is_some() {
                    unsafe {
                        SetCapture(self.wnd);
                    }
                }
                self.redraw();
            }
            WM_LBUTTONUP => {
                let prior = self.ui.pressed.take();
                let drag = self.stop_drag();
                if prior.is_some() {
                    unsafe {
                        ReleaseCapture();
                    }
                }
                if let Some(mut v) = drag.filter(|v| v.active) {
                    if (294..1096).contains(&x)
                        && (272..599).contains(&y)
                        && v.rows.end <= self.ed.draft.steps.len()
                    {
                        v.y = y;
                        v.inside = true;
                        let dest = v.destination(self.ed.scroll, self.ed.draft.steps.len());
                        if self.ed.selection() != v.rows {
                            self.ed.select(v.rows.start);
                        }
                        self.ed.move_step(dest as isize - v.rows.start as isize);
                    }
                    self.redraw();
                    return;
                }
                if let (Some(Op::SelectStep(from)), Some(Op::SelectStep(to))) = (prior, hit) {
                    if from != to {
                        if !self.ed.selection().contains(&from) {
                            self.ed.select(from);
                        }
                        let range = self.ed.selection();
                        let dir = if to < range.start {
                            to as isize - range.start as isize
                        } else if to >= range.end {
                            to as isize + 1 - range.end as isize
                        } else {
                            0
                        };
                        self.ed.move_step(dir);
                        self.redraw();
                        return;
                    }
                }
                if self.ui.scroll_grab.is_some() {
                    self.drag_games(y);
                    self.ui.scroll_grab = None;
                } else if self.ui.sliding.is_some() {
                    if let Err(e) = self.slider(x, true) {
                        self.info(e, true)
                    }
                } else if let Some(op) = hit {
                    if Some(op) == prior {
                        self.do_action(op);
                        if let Op::SelectStep(i) = op {
                            if delay_rect(self.ui.anchor(op)).hit(x, y)
                                && !shift_down()
                                && matches!(self.ed.draft.steps.get(i), Some(Step::Delay(_)))
                            {
                                self.do_action(Op::Edit);
                            }
                        }
                    }
                }
                self.redraw();
            }
            WM_MOUSEWHEEL if self.ui.step_drag.is_some() => {}
            WM_MOUSEWHEEL => self.wheel(x, y, (w >> 16) as i16),
            _ => {}
        }
    }
    fn tray_command(&mut self, cmd: u32) {
        match cmd {
            1 => self.show(),
            3 => {
                if self.ed.dirty {
                    self.show();
                }
                self.do_action(Op::Quit);
            }
            _ => {}
        }
    }
    pub fn event(&mut self, msg: u32, w: usize, l: isize) {
        match msg {
            WM_PAINT => self.redraw(),
            WM_DROPFILES => {
                if let Err(e) = drop_paths(w as HDROP).and_then(|paths| self.drop_import(&paths)) {
                    self.info(e, true)
                }
            }
            WM_CANCELMODE | WM_CAPTURECHANGED => {
                self.stop_drag();
                if self.ui.scroll_grab.take().is_some() {
                    self.redraw();
                }
                if self.ui.sliding.is_some() {
                    self.cancel_slide();
                    self.redraw();
                }
                self.ui.pressed = None;
            }
            WM_COMMAND
                if w & 0xffff == SEARCH_ID
                    && (w >> 16) as u32 == EN_CHANGE
                    && l as HWND == self.ui.search =>
            {
                self.update_search()
            }
            WM_CLOSE => {
                self.close_search();
                if self.ed.recording.is_some() {
                    self.do_action(Op::RecStop);
                }
                if self.ui.modal.is_some() {
                    self.clear_modal();
                }
                self.ui.popup = None;
                if self.book.close_to_tray {
                    self.hide();
                    if self.hidden && self.book.notify_tray {
                        self.flash(tr!("Pulse is running in the tray", "Pulse работает в трее"));
                    }
                } else {
                    self.do_action(Op::Quit);
                }
            }
            WM_ENDSESSION if w != 0 => {
                self.finish_memory();
                let _ = self.halt();
                self.quit = true;
            }
            WM_SIZE | WM_SHOWWINDOW => self.redraw(),
            WM_ACTIVATEAPP => {
                self.profile_wheel = 0;
                if w == 0 {
                    if self.ed.recording.is_some() && self.external.is_none() {
                        self.do_action(Op::RecStop);
                    }
                    if matches!(self.ui.modal, Some(Modal::Keys { .. })) {
                        self.do_action(Op::Cancel);
                    }
                    self.ui.popup = None;
                    self.ui.pressed = None;
                    self.cancel_slide();
                }
                if let Err(e) = self.sync_focus() {
                    self.failed(e)
                }
            }
            MOUSE_MSG => {
                if let Some(ev) = tag_data(w) {
                    if let Err(e) = self.input(None, Some((ev.0, ev.1, l as i16))) {
                        self.failed(e)
                    }
                }
            }
            crate::live::UPDATED => self.written(),
            WM_TIMER if w == 4 => self.redraw(),
            WM_TIMER if w == 3 => self.animate_drag(),
            WM_TIMER => self.periodic(),
            WM_POWERBROADCAST if w == 4 => {
                self.sleeping = true;
                if self.ed.recording.is_some() {
                    self.do_action(Op::RecCancel);
                }
                let _ = self.halt();
            }
            WM_POWERBROADCAST if matches!(w, 7 | 18) => {
                self.sleeping = false;
                self.retry_at = self.clock.now() + 800;
            }
            TRAY_MSG => match l as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => self.show(),
                WM_RBUTTONUP if self.external.is_some() => self.do_action(Op::RecCancel),
                WM_RBUTTONUP => self.tray_command(tray_menu(self.wnd)),
                _ => {}
            },
            WM_MOUSEMOVE | WM_MOUSEWHEEL | WM_MOUSEHWHEEL | WM_LBUTTONUP | WM_LBUTTONDOWN
            | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONUP | WM_MBUTTONDOWN
            | WM_XBUTTONDOWN | WM_XBUTTONUP => self.mouse(msg, w, l),
            _ => {}
        }
    }
}
impl Drop for App {
    fn drop(&mut self) {
        self.close_search();
        let _ = self.memory.collect(true, self.clock.now());
        let _ = self.rt.stop();
        if self.tray_on {
            tray(self.wnd, NIM_DELETE, self.icon, "");
        }
        unsafe {
            DeleteObject(self.edit_font);
        }
    }
}

#[cfg(test)]
mod radio_tests {
    use super::*;
    #[test]
    fn scroll_drag_reaches_both_ends() {
        for count in [0, 5, 6, 20, 1000] {
            let bar = GameScroll::new(count, 0);
            assert_eq!(bar.position(0, 5), 0);
            assert_eq!(bar.position(700, 5), count.saturating_sub(5));
            let bottom = GameScroll::new(count, count);
            assert_eq!(bottom.y + bottom.height, GAME_TRACK.1 + GAME_TRACK.3);
        }
    }
    #[test]
    fn wheel_only_switches_inside_profile_picker() {
        let (wnd, module, icon, frame) = unsafe { crate::window(true) }.unwrap();
        let mut a = App::new(wnd, module, icon, Book::fixture(), frame, true).unwrap();
        let old = a.book.clone();
        let n = a.book.profiles.len();
        let home = a.index;
        a.ui.tab = 2;
        a.wheel(812, 38, -40);
        assert_eq!(a.index, home);
        a.wheel(812, 38, -80);
        assert_eq!(a.index, (home + 1) % n);
        a.wheel(960, 31, 120);
        assert_eq!(a.index, home);
        a.wheel(900, 180, -120);
        assert_eq!(a.index, home);
        a.choose_button_profile(0).unwrap();
        a.wheel(802, 39, 120);
        assert_eq!(a.index, n - 1);
        a.wheel(802, 39, -240);
        assert_eq!(a.index, 1);
        a.do_action(Op::Profile);
        a.wheel(802, 39, 120);
        assert!(a.ui.popup.is_none());
        assert_eq!(a.index, 0);
        a.choose_button_profile(home).unwrap();
        assert_eq!(old, a.book);
        a.persist_at = None;
        drop(a);
        unsafe {
            DestroyWindow(wnd);
        }
    }
    #[test]
    fn window_close_minimize_and_tray_exit() {
        let (wnd, module, icon, frame) = unsafe { crate::window(true) }.unwrap();
        let mut app = App::new(wnd, module, icon, Book::fixture(), frame, true).unwrap();
        app.tray_on = true;
        app.book.close_to_tray = true;
        app.event(WM_SIZE, SIZE_MINIMIZED as usize, 0);
        assert!(!app.hidden && !app.quit);
        app.event(WM_CLOSE, 0, 0);
        assert!(app.hidden && !app.quit);
        app.tray_command(1);
        assert!(!app.hidden && !app.quit);
        app.book.close_to_tray = false;
        app.event(WM_CLOSE, 0, 0);
        assert!(app.quit && !app.hidden);
        app.quit = false;
        app.book.close_to_tray = true;
        app.event(WM_CLOSE, 0, 0);
        app.tray_command(3);
        assert!(app.quit);
        app.tray_on = false;
        drop(app);
        unsafe {
            DestroyWindow(wnd);
        }
    }

    #[test]
    #[ignore = "One idle, attached receiver. Temporary +100 DPI, then restore."]
    fn live_profile_roundtrip() {
        use std::time::{Duration, Instant};
        let sandbox = std::env::temp_dir().join(format!("PulseQA-{}", std::process::id()));
        std::fs::create_dir(&sandbox).unwrap();
        let old_dir = std::env::current_dir().unwrap();
        std::env::set_current_dir(&sandbox).unwrap();
        let (wnd, module, icon, frame) = unsafe { crate::window(true) }.unwrap();
        let mut app = App::new(wnd, module, icon, Book::fixture(), frame, true).unwrap();
        let before = app.rt.status.clone().expect("idle receiver");
        assert_eq!(before.mode, 0);
        let adjusted = if before.dpi <= 13900 {
            before.dpi + 100
        } else {
            before.dpi - 100
        };
        let wait = |a: &mut App, expected: u16| {
            let start = Instant::now();
            while a.rt.pending().is_some() && start.elapsed().as_secs() < 3 {
                std::thread::sleep(Duration::from_millis(4));
                a.written();
            }
            assert!(a.rt.pending().is_none());
            assert_eq!(a.rt.sync_error, None);
            let st = a.rt.dev.as_ref().unwrap();
            assert_eq!(st.mode().unwrap(), 3);
            assert_eq!(st.dpi().unwrap(), expected);
            println!(
                "Confirmed {expected} DPI in {:?} including readback",
                start.elapsed()
            );
        };
        let verify = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for p in &mut app.book.profiles {
                p.rate = before.rate;
                p.stages[p.stage] = before.dpi;
            }
            let home = app.book.current;
            let stage = app.book.profiles[0].stage;
            app.book.profiles[0].stages[stage] = adjusted;
            app.resume();
            assert!(app.rt.active() && app.rt.preview && !app.rt.test);
            if let Some(path) = std::env::var_os("PULSE_QA_SHOTS") {
                let path = std::path::PathBuf::from(path);
                for i in 0..tabs().len() {
                    app.ui.tab = i;
                    app.paint();
                    app.frame
                        .save(path.join(format!("active{i}.bmp")).to_str().unwrap());
                }
                app.ui.tab = 0;
            }
            let signal = app.rt.reader.as_ref().unwrap().signal();
            app.action(Op::PickProfile(0), false).unwrap();
            wait(&mut app, adjusted);
            app.action(Op::DpiDelta(before.dpi as i32 - adjusted as i32), false)
                .unwrap();
            wait(&mut app, before.dpi);
            app.action(Op::PickProfile(home), false).unwrap();
            app.switch_active(0).unwrap();
            app.action(Op::MacroSave, false).unwrap();
            assert_eq!(app.book.current, home);
            assert_eq!(app.index, 0);
            app.switch_active(home).unwrap();
            app.action(Op::MacroSave, false).unwrap();
            app.action(Op::DpiValue, false).unwrap();
            app.action(Op::Cancel, false).unwrap();
            assert_eq!(signal, app.rt.reader.as_ref().unwrap().signal());
            app.input(Some(2), None).unwrap();
            assert!(app.rt.preview && app.rt.engine.running(1));
            app.input(Some(0), None).unwrap();
            assert!(!app.rt.engine.busy());
            app.test_mode().unwrap();
            assert!(app.rt.test);
            app.test_mode().unwrap();
            assert!(app.rt.active() && !app.rt.test);
            app.input(Some(2), None).unwrap();
            app.input(Some(0), None).unwrap();
            assert!(app.rt.active() && !app.rt.engine.busy());
            app.key(VK_ESCAPE, 0, true);
            assert!(app.rt.active());
            app.failed("simulated radio failure".into());
            assert!(!app.rt.active());
            app.resume();
            assert!(app.rt.active() && app.rt.preview && !app.rt.engine.busy());
        }));
        let _ = app.halt();
        let ctl = crate::mouse::Control::open().unwrap();
        assert_eq!(ctl.mode().unwrap(), 0);
        if ctl.dpi().unwrap() != before.dpi {
            ctl.set_dpi(before.dpi).unwrap();
        }
        assert_eq!(ctl.dpi().unwrap(), before.dpi);
        assert_eq!(ctl.rate().unwrap(), before.rate);
        println!(
            "Restored {} DPI / {} Hz, receiver released",
            before.dpi, before.rate
        );
        drop(app);
        unsafe {
            DestroyWindow(wnd);
        }
        std::env::set_current_dir(old_dir).unwrap();
        for name in ["pulse.json", "pulse.previous.json"] {
            let _ = std::fs::remove_file(sandbox.join(name));
        }
        let _ = std::fs::remove_dir(sandbox);
        if let Err(err) = verify {
            std::panic::resume_unwind(err);
        }
    }
    #[test]
    #[ignore = "Run with one idle 1532:009C receiver and Synapse closed"]
    fn held_button_disconnect() {
        let (wnd, module, icon, frame) = unsafe { crate::window(true) }.unwrap();
        let mut app = App::new(wnd, module, icon, Book::fixture(), frame, true).unwrap();
        let before = app.rt.status.clone().unwrap();
        assert_eq!(before.mode, 0);
        app.test_mode().unwrap();
        assert!(app.rt.preview && app.rt.test);
        app.input(Some(2), None).unwrap();
        let begin = app.clock.now();
        while app.clock.now() - begin < 3400 {
            assert!(app.rt.preview);
            if unsafe {
                windows_sys::Win32::System::Threading::WaitForSingleObject(app.clock.timer.0, 100)
            } == WAIT_OBJECT_0
            {
                app.on_clock();
            }
            app.periodic();
            assert!(app.rt.active());
        }
        assert!(app.rt.engine.clicks > 50);
        assert!(app.last_poll > begin + 2500 && app.probe.is_none());
        println!(
            "Dry hold: {} clicks, {} ms, live status read succeeded",
            app.rt.engine.clicks,
            app.clock.now() - begin
        );
        let (tx, rx) = mpsc::channel();
        app.probe = Some(rx);
        tx.send(Err("Simulated loss".to_string())).unwrap();
        app.periodic();
        assert!(!app.rt.active() && !app.rt.engine.busy() && app.clock.scheduled.is_none());
        assert!(app.ui.error);
        app.refresh().unwrap();
        let after = app.rt.status.clone().unwrap();
        assert_eq!(
            (before.dpi, before.rate, before.mode),
            (after.dpi, after.rate, after.mode)
        );
        drop(app);
        unsafe {
            DestroyWindow(wnd);
        }
    }
}

#[test]
fn debounce_memory_edits() {
    let mut q = MemoryQueue::default();
    q.schedule(4, 10);
    q.schedule(crate::mouse::LEVELS, 80);
    q.schedule(0, 120);
    assert_eq!((q.mask, q.due), (36, 930));
    q.worker = Some((1, std::thread::spawn(|| Err("нет ответа".into()))));
    assert!(q.collect(true, 100).is_err());
    assert_eq!((q.mask, q.due), (37, 3100));
}

#[test]
fn temporary_game_does_not_overwrite_manual_memory() {
    let mut b = Book::fixture();
    let game = b.owner("xdt.exe").unwrap();
    b.profiles[game].game_switch = true;
    let mut q = MemoryQueue::default();
    q.schedule(crate::mouse::LEVELS, 100);
    q.schedule(crate::mouse::LEVELS, 600);
    assert!(!q.ready(&b, b.current, 1000));
    assert!(!q.ready(&b, b.for_app("xdt.exe"), 1500));
    assert!(q.ready(&b, b.for_app("browser.exe"), 1500));
    assert_eq!(q.mask, crate::mouse::LEVELS);
}
