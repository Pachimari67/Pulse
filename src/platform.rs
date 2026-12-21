use crate::{
    engine::{send, Effect, Engine},
    model::*,
    mouse::{Control, Handle, Reader, Status},
};
use std::{
    path::PathBuf,
    ptr::{null, null_mut},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{LibraryLoader::GetModuleHandleW, Threading::*},
    UI::{Controls::Dialogs::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};
pub const MOUSE_MSG: u32 = WM_APP + 10;
pub const TRAY_MSG: u32 = WM_APP + 11;
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub fn shift_down() -> bool {
    unsafe { GetKeyState(VK_SHIFT as i32) < 0 }
}
pub fn foreground() -> HWND {
    unsafe { GetForegroundWindow() }
}
pub fn synapse_running() -> bool {
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return true;
        }
        let mut item = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut next = Process32FirstW(snapshot, &mut item);
        let mut busy = next == 0;
        while next != 0 {
            let len = item
                .szExeFile
                .iter()
                .position(|v| *v == 0)
                .unwrap_or(item.szExeFile.len());
            let name = String::from_utf16_lossy(&item.szExeFile[..len]);
            if name.eq_ignore_ascii_case("RazerAppEngine.exe")
                || name.eq_ignore_ascii_case("Razer Synapse.exe")
            {
                busy = true;
                break;
            }
            next = Process32NextW(snapshot, &mut item);
        }
        CloseHandle(snapshot);
        busy
    }
}
pub fn own_window(h: HWND) -> bool {
    let mut pid = 0;
    unsafe {
        !h.is_null() && GetWindowThreadProcessId(h, &mut pid) != 0 && pid == GetCurrentProcessId()
    }
}
pub fn process_name(h: HWND) -> String {
    image_name(&process_path(h))
}
pub fn image_name(path: &str) -> String {
    if crate::games::java_game(path) {
        return "minecraft-java.exe".into();
    }
    path.rsplit('\\').next().unwrap_or("").to_string()
}
pub fn process_path(h: HWND) -> String {
    unsafe {
        let mut id = 0u32;
        if h.is_null() || GetWindowThreadProcessId(h, &mut id) == 0 {
            return String::new();
        }
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
        if p.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 2048];
        let mut n = 2048u32;
        let ok = QueryFullProcessImageNameW(p, 0, buf.as_mut_ptr(), &mut n);
        CloseHandle(p);
        if ok == 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..n as usize])
    }
}
static TARGET: AtomicUsize = AtomicUsize::new(0);
static BLOCK: AtomicUsize = AtomicUsize::new(0);
static PRESSED: AtomicUsize = AtomicUsize::new(0);
static GENERATION: AtomicUsize = AtomicUsize::new(0);
unsafe extern "system" fn hook(code: i32, w: usize, l: isize) -> isize {
    let next = || CallNextHookEx(null_mut(), code, w, l);
    if code != HC_ACTION as i32 || w as u32 == WM_MOUSEMOVE || l == 0 {
        return next();
    }
    let e = &*(l as *const MSLLHOOKSTRUCT);
    if e.flags & LLMHF_INJECTED != 0 {
        return next();
    }
    let msg = w as u32;
    let i = match msg {
        WM_XBUTTONDOWN | WM_XBUTTONUP => match e.mouseData >> 16 {
            1 => 2,
            2 => 3,
            _ => return next(),
        },
        WM_MBUTTONDOWN | WM_MBUTTONUP => 4,
        WM_RBUTTONDOWN | WM_RBUTTONUP => 5,
        WM_LBUTTONDOWN | WM_LBUTTONUP => 6,
        WM_MOUSEWHEEL => {
            if (e.mouseData >> 16) as i16 > 0 {
                7
            } else {
                8
            }
        }
        _ => return next(),
    };
    let down = !matches!(
        msg,
        WM_XBUTTONUP | WM_LBUTTONUP | WM_MBUTTONUP | WM_RBUTTONUP
    );
    let target = TARGET.load(Relaxed) as HWND;
    if target.is_null() {
        return next();
    }
    let bit = 1usize << i;
    let ours = GetForegroundWindow() == target || own_window(GetForegroundWindow());
    let block = if !down {
        PRESSED.fetch_and(!bit, Relaxed) & bit != 0
    } else {
        // Keep the editor itself and its controls operable.
        let intercept = BLOCK.load(Relaxed) & bit != 0
            && (!ours || (i <= 3 && GetForegroundWindow() == target))
            && GetAncestor(WindowFromPoint(e.pt), GA_ROOT) != target;
        if intercept && i < 7 {
            PRESSED.fetch_or(bit, Relaxed);
        }
        intercept
    };
    if block || (ours && i <= 3) {
        let tag = (GENERATION.load(Relaxed) << 9) | ((down as usize) << 8) | i;
        let delta = if msg == WM_MOUSEWHEEL {
            (e.mouseData >> 16) as i16 as isize
        } else {
            0
        };
        if PostMessageW(target, MOUSE_MSG, tag, delta) != 0 && block {
            return 1;
        }
    }
    next()
}
pub fn map_mask(p: &Profile, shift: bool) -> usize {
    p.binds[shift as usize]
        .iter()
        .enumerate()
        .skip(2)
        .fold(0, |v, (i, a)| {
            if *a != Action::Default {
                v | (1 << i)
            } else {
                v
            }
        })
}
pub fn tag_data(w: usize) -> Option<(usize, bool)> {
    (w >> 9 == GENERATION.load(Relaxed)).then_some((w & 255, (w & 256) != 0))
}

pub struct Runtime {
    pub wnd: HWND,
    pub dev: Option<Control>,
    pub status: Option<Status>,
    pub reader: Option<Box<Reader>>,
    pub engine: Engine,
    hook: HHOOK,
    pub test: bool,
    pub preview: bool,
    pub focus: HWND,
    pub blocked: String,
    pub traces: u64,
    pub last_state: Option<u8>,
    pub new_stage: Option<usize>,
    pub wheel_dpi: Option<u16>,
    live: Option<crate::live::Live>,
    owned: Option<Vec<u16>>,
    pub sync_error: Option<String>,
}
impl Runtime {
    pub fn new(wnd: HWND) -> Self {
        Self {
            wnd,
            dev: None,
            status: None,
            reader: None,
            engine: Engine::default(),
            hook: null_mut(),
            test: false,
            preview: true,
            focus: null_mut(),
            blocked: String::new(),
            traces: 0,
            last_state: None,
            new_stage: None,
            wheel_dpi: None,
            live: None,
            owned: None,
            sync_error: None,
        }
    }
    pub fn active(&self) -> bool {
        self.reader.is_some()
    }
    pub fn refresh(&mut self) -> Result<()> {
        if !self.active() {
            self.dev = None;
            self.status = None;
        }
        if self.dev.is_none() {
            self.dev = Some(Control::open()?);
        }
        let value = self.device()?.status()?;
        if self.pending().is_none() {
            self.live = None;
            self.sync_error = None;
        }
        self.status = Some(value);
        Ok(())
    }
    fn device(&self) -> Result<&Control> {
        self.dev.as_ref().ok_or(
            tr!(
                "Connect the mouse and refresh.",
                "Подключите мышь и нажмите «Обновить»."
            )
            .into(),
        )
    }
    pub fn pending(&self) -> Option<crate::live::Values> {
        self.live.as_ref().and_then(|w| w.pending)
    }
    pub fn poll_writes(&mut self) -> bool {
        let mut changed = false;
        if let Some(w) = &mut self.live {
            while let Some(report) = w.receive() {
                changed = true;
                match report.result {
                    Ok(v) => {
                        if let Some(st) = &mut self.status {
                            st.dpi = v.dpi;
                            st.dpi_y = v.y;
                            st.rate = v.rate;
                        }
                        if w.pending.is_none() {
                            self.sync_error = None;
                        }
                    }
                    Err(s) => {
                        if w.pending.is_none() {
                            self.sync_error = Some(s);
                        }
                    }
                }
            }
        }
        changed
    }
    pub fn live_apply(&mut self, dpi: u16, y: u16, rate: u16) -> Result<()> {
        if !self.active() || self.test {
            return Ok(());
        }
        let v = crate::live::Values { dpi, y, rate };
        let st = self.status.as_ref().ok_or(tr!(
            "Lost connection to the mouse.",
            "Связь с мышью потеряна."
        ))?;
        self.engine.dpi = dpi;
        self.engine.dpi_y = y;
        if self.pending().is_none()
            && self.sync_error.is_none()
            && st.dpi == dpi
            && st.dpi_y == y
            && st.rate == rate
        {
            return Ok(());
        }
        if self.live.is_none() {
            self.live = Some(crate::live::Live::start(
                self.wnd,
                crate::live::Values {
                    dpi: st.dpi,
                    y: st.dpi_y,
                    rate: st.rate,
                },
            )?);
        }
        self.live.as_mut().unwrap().send(v)
    }
    pub fn change_dpi(&mut self, v: u16, y: u16) -> Result<()> {
        if self.active() && !self.test {
            let rate = self
                .pending()
                .map_or_else(|| self.status.as_ref().map_or(1000, |s| s.rate), |v| v.rate);
            return self.live_apply(v, y, rate);
        }
        if self
            .status
            .as_ref()
            .is_some_and(|s| s.dpi == v && s.dpi_y == y)
        {
            self.engine.dpi = v;
            return Ok(());
        }
        self.device()?.set_axes(v, y)?;
        self.engine.dpi_y = y;
        if let Some(s) = &mut self.status {
            s.dpi = v;
            s.dpi_y = y;
        }
        self.engine.dpi = v;
        Ok(())
    }
    pub fn apply(&mut self, p: &Profile) -> Result<()> {
        self.engine.stage = p.stage;
        self.engine.independent = p.y_stages[p.stage].is_some();
        self.live_apply(p.dpi(), p.dpi_y(), p.rate)
    }
    pub fn memory_target(&self) -> Option<Vec<u16>> {
        self.dev.as_ref()?.pending_release()
    }
    pub fn drain_live(&mut self) {
        self.live = None;
    }
    pub fn power(&mut self, idle: u16, low: u8) -> Result<()> {
        self.device()?.set_power(idle, low)?;
        self.refresh()
    }
    pub fn recover(&mut self) -> Result<()> {
        if self.active() {
            self.stop()?
        }
        let mut dev = Control::open()?;
        dev.normal_mode()?;
        self.owned = None;
        self.refresh()
    }
    pub fn enable(&mut self, p: &Profile, test: bool) -> Result<()> {
        if self.active() {
            self.stop()?
        }
        self.refresh()?;
        if self.status.as_ref().is_some_and(|s| s.mode != 0) {
            let owns = self
                .owned
                .as_ref()
                .is_some_and(|path| self.dev.as_ref().is_some_and(|d| d.same_receiver(path)));
            if !owns || synapse_running() {
                return Err(tr!("Exit Synapse from the tray. If already closed, reconnect under Settings.","Закройте Synapse в трее. Если он уже закрыт, откройте «Настройки» и восстановите подключение.").into());
            }
            if let (Some(device), Some(path)) = (&mut self.dev, &self.owned) {
                device.resume_owned(path)?;
            }
        }
        self.owned = None;
        self.blocked.clear();
        let result = (|| {
            let reader = self
                .dev
                .as_mut()
                .ok_or(tr!("Device not found.", "Нет устройства."))?
                .capture()?;
            self.reader = Some(reader);
            if let Some(s) = &mut self.status {
                s.mode = 3;
            }
            self.test = test;
            self.focus = foreground();
            self.preview =
                test || self.focus.is_null() || self.focus == self.wnd || own_window(self.focus);
            self.engine = Engine::default();
            self.traces = 0;
            self.last_state = None;
            self.configure(p)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = self.stop();
        }
        result
    }
    pub fn configure(&mut self, p: &Profile) -> Result<()> {
        self.cancel()?;
        self.engine.dpi = self.status.as_ref().map_or(p.dpi(), |s| s.dpi);
        self.engine.stage = p.stage;
        if !self.active() {
            return Ok(());
        }
        if !self.test {
            self.apply(p)?;
        }
        GENERATION.fetch_add(1, Relaxed);
        self.update_mask(p);
        let needed = map_mask(p, false) | map_mask(p, true) != 0
            || self.test
            || p.binds
                .iter()
                .flatten()
                .any(|a| matches!(a, Action::DpiWheel));
        unsafe {
            if !needed && !self.hook.is_null() {
                UnhookWindowsHookEx(self.hook);
                self.hook = null_mut();
                TARGET.store(0, Relaxed);
            }
            if needed && self.hook.is_null() {
                PRESSED.store(0, Relaxed);
                TARGET.store(self.wnd as usize, Relaxed);
                self.hook = SetWindowsHookExW(WH_MOUSE_LL, Some(hook), GetModuleHandleW(null()), 0);
                if self.hook.is_null() {
                    TARGET.store(0, Relaxed);
                    return Err(tr!(
                        "Windows could not connect the side buttons.",
                        "Windows не подключила боковые кнопки."
                    )
                    .into());
                }
            }
        }
        Ok(())
    }
    pub fn update_mask(&self, p: &Profile) {
        BLOCK.store(
            if self.test || self.preview && self.focus != self.wnd {
                0
            } else {
                map_mask(p, self.engine.shift())
                    | if self.engine.adjusting() {
                        (1 << 7) | (1 << 8)
                    } else {
                        0
                    }
            },
            Relaxed,
        );
    }
    pub fn cancel(&mut self) -> Result<()> {
        let last = self.engine.mask;
        self.engine.stop();
        self.engine.mask = last;
        self.flush().map(|_| ())
    }
    pub fn stop(&mut self) -> Result<()> {
        let was_active = self.active();
        TARGET.store(0, Relaxed);
        GENERATION.fetch_add(1, Relaxed);
        BLOCK.store(0, Relaxed);
        PRESSED.store(0, Relaxed);
        unsafe {
            if !self.hook.is_null() {
                UnhookWindowsHookEx(self.hook);
                self.hook = null_mut();
            }
        }
        let release = self.cancel();
        self.reader = None;
        self.engine.mask = 0;
        self.live = None;
        self.sync_error = None;
        let normal = if let Some(d) = self.dev.as_mut() {
            let normal = d.release();
            if was_active {
                self.owned = d.pending_release();
            }
            normal
        } else {
            Ok(())
        };
        if normal.is_ok() {
            if let Some(s) = &mut self.status {
                if was_active {
                    s.mode = 0
                }
            }
        }
        self.preview = true;
        self.test = false;
        self.focus = null_mut();
        normal.and(release)
    }
    pub fn flush(&mut self) -> Result<Option<Action>> {
        let effects = std::mem::take(&mut self.engine.effects);
        let mut batch = Vec::new();
        let mut cycle = None;
        for eff in effects {
            match eff {
                Effect::Send(s @ (Step::Program(_) | Step::Run(_))) => {
                    if !self.preview && !self.test {
                        if !batch.is_empty() {
                            send(&batch)?;
                            batch.clear();
                        }
                        use std::os::windows::process::CommandExt;
                        let mut cmd = match s {
                            Step::Program(n) => {
                                let path = n.text();
                                if !valid_program(&path) || !std::path::Path::new(&path).is_file() {
                                    return Err(
                                        tr!("Program not found.", "Программа не найдена.").into()
                                    );
                                }
                                let mut child = std::process::Command::new(path);
                                child.creation_flags(0x08000000);
                                child
                            }
                            Step::Run(n) => {
                                let mut cmd = std::process::Command::new(
                                    std::path::PathBuf::from(
                                        std::env::var_os("SystemRoot").ok_or(tr!(
                                            "SystemRoot unavailable.",
                                            "Нет SystemRoot."
                                        ))?,
                                    )
                                    .join("System32")
                                    .join("cmd.exe"),
                                );
                                cmd.args(["/d", "/s", "/c"])
                                    .raw_arg(format!("\"{}\"", n.text()))
                                    .creation_flags(0x08000000);
                                cmd
                            }
                            _ => unreachable!(),
                        };
                        let _child = cmd.spawn().map_err(|e| {
                            tr_format!("Could not launch • {e}", "Ошибка запуска: {e}")
                        })?;
                    }
                }
                Effect::Send(s) => {
                    if !self.preview {
                        batch.push(s)
                    }
                }
                Effect::Stage(stage, dpi, y) => {
                    if !self.preview {
                        self.engine.independent = y.is_some();
                        self.change_dpi(dpi, y.unwrap_or(dpi))?;
                        self.new_stage = Some(stage);
                    }
                }
                Effect::SetSensitivity(dpi) => {
                    if !self.preview {
                        self.change_dpi(
                            dpi,
                            if self.engine.independent {
                                self.engine.dpi_y
                            } else {
                                dpi
                            },
                        )?;
                        self.wheel_dpi = Some(dpi);
                    }
                }
                Effect::Dpi(v, y) => {
                    if !self.preview {
                        self.change_dpi(v, y)?
                    }
                }
                Effect::Command(action) => {
                    if !self.preview {
                        cycle = Some(action)
                    }
                }
            }
        }
        if !batch.is_empty() {
            send(&batch)?
        }
        Ok(cycle)
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

pub struct Clock {
    pub timer: Handle,
    pub scheduled: Option<u64>,
    start: std::time::Instant,
}
impl Clock {
    pub fn new() -> Result<Self> {
        let mut h = unsafe {
            CreateWaitableTimerExW(
                null(),
                null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            )
        };
        if h.is_null() {
            h = unsafe { CreateWaitableTimerExW(null(), null(), 0, TIMER_ALL_ACCESS) }
        }
        if h.is_null() {
            return Err(tr!(
                "Windows could not create a timer.",
                "Windows не смогла создать таймер."
            )
            .into());
        }
        Ok(Self {
            timer: Handle(h),
            scheduled: None,
            start: std::time::Instant::now(),
        })
    }
    pub fn now(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
    pub fn schedule(&mut self, when: Option<u64>) -> Result<()> {
        if self.scheduled == when {
            return Ok(());
        }
        unsafe {
            if let Some(ms) = when {
                // Windows takes a relative duration in 100 ns units. Subtract the
                // monotonic elapsed time before converting it to those units.
                let remaining =
                    std::time::Duration::from_millis(ms).saturating_sub(self.start.elapsed());
                let ticks = (remaining.as_nanos() / 100).max(1) as i64;
                if SetWaitableTimer(self.timer.0, &(-ticks), 0, None, null(), 0) == 0 {
                    return Err(tr!("Windows timer error.", "Ошибка таймера Windows.").into());
                }
            } else {
                CancelWaitableTimer(self.timer.0);
            }
        }
        self.scheduled = when;
        Ok(())
    }
}
pub fn file_dialog(wnd: HWND, save: bool, exe: bool, name: &str) -> Option<PathBuf> {
    let filter = wide(if exe {
        tr!("Programs (*.exe)\0*.exe\0", "Программы (*.exe)\0*.exe\0")
    } else {
        if save && name.ends_with(".xml") {
            "Razer (*.xml)\0*.xml\0"
        } else if save && name.ends_with(".synapse4") {
            "Synapse 4 (*.synapse4)\0*.synapse4\0"
        } else if save {
            "Pulse (*.json)\0*.json\0"
        } else if name == "@macro" {
            tr!(
                "Pulse and Razer macros\0*.json;*.xml;*.synapse4\0",
                "Макросы Pulse и Razer\0*.json;*.xml;*.synapse4\0"
            )
        } else {
            tr!("Pulse and Synapse 4 profiles (*.json, *.synapse4)\0*.json;*.synapse4\0Synapse 4 (*.synapse4)\0*.synapse4\0","Профили Pulse и Synapse 4 (*.json, *.synapse4)\0*.json;*.synapse4\0Synapse 4 (*.synapse4)\0*.synapse4\0")
        }
    });
    let ext = wide(if exe {
        "exe"
    } else if save && name.ends_with(".xml") {
        "xml"
    } else if save && name.ends_with(".synapse4") {
        "synapse4"
    } else {
        "json"
    });
    let name = if name == "@macro" { "" } else { name };
    let pass = wide(&name.replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], "_"));
    let mut buf = vec![0u16; 32768];
    if pass.len() < 250 {
        buf[..pass.len()].copy_from_slice(&pass)
    }
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: wnd,
        lpstrFile: buf.as_mut_ptr(),
        nMaxFile: buf.len() as u32,
        lpstrFilter: filter.as_ptr(),
        lpstrDefExt: ext.as_ptr(),
        Flags: OFN_EXPLORER
            | OFN_NOCHANGEDIR
            | OFN_PATHMUSTEXIST
            | if save {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            },
        ..Default::default()
    };
    let ok = unsafe {
        if save {
            GetSaveFileNameW(&mut dialog)
        } else {
            GetOpenFileNameW(&mut dialog)
        }
    };
    (ok != 0).then(|| {
        PathBuf::from(String::from_utf16_lossy(
            &buf[..buf.iter().position(|n| *n == 0).unwrap_or(buf.len())],
        ))
    })
}
pub fn tray(h: HWND, op: u32, icon: HICON, text: &str) -> bool {
    let mut n = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: h,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: TRAY_MSG,
        hIcon: icon,
        ..Default::default()
    };
    for (a, b) in n.szTip.iter_mut().take(127).zip(text.encode_utf16()) {
        *a = b
    }
    unsafe { Shell_NotifyIconW(op, &n) != 0 }
}
pub fn notify(h: HWND, title: &str, detail: &str) {
    let mut n = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: h,
        uID: 1,
        uFlags: NIF_INFO | NIF_REALTIME,
        dwInfoFlags: NIIF_INFO | NIIF_NOSOUND,
        ..Default::default()
    };
    for (a, b) in n.szInfoTitle.iter_mut().take(63).zip(title.encode_utf16()) {
        *a = b;
    }
    for (a, b) in n.szInfo.iter_mut().take(255).zip(detail.encode_utf16()) {
        *a = b;
    }
    unsafe {
        Shell_NotifyIconW(NIM_MODIFY, &n);
    }
}
pub fn tray_menu(h: HWND) -> u32 {
    unsafe {
        let m = CreatePopupMenu();
        AppendMenuW(
            m,
            MF_STRING,
            1,
            wide(tr!("Open Pulse", "Открыть Pulse")).as_ptr(),
        );
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        AppendMenuW(m, MF_STRING, 3, wide(tr!("Exit", "Выйти")).as_ptr());
        let mut pt = POINT::default();
        GetCursorPos(&mut pt);
        SetForegroundWindow(h);
        let id = TrackPopupMenu(
            m,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            h,
            null(),
        );
        DestroyMenu(m);
        id as u32
    }
}

#[test]
fn local_command_preview_and_execution() {
    let mut rt = Runtime::new(null_mut());
    let dir = std::env::temp_dir().join(format!("pulse-command-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let marker = dir.join("test file.txt");
    let step = Step::Run(Symbol::new(&format!(
        r#"echo Pulse>"{}""#,
        marker.display()
    )));
    rt.engine.effects.push(Effect::Send(step));
    rt.flush().unwrap();
    assert!(!marker.exists());
    rt.preview = false;
    let exe = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join("System32")
        .join("where.exe");
    rt.engine
        .effects
        .push(Effect::Send(Step::Program(Symbol::new(
            exe.to_str().unwrap(),
        ))));
    rt.engine.effects.push(Effect::Send(step));
    rt.flush().unwrap();
    for _ in 0..100 {
        if std::fs::read_to_string(&marker).is_ok_and(|s| s.trim() == "Pulse") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20))
    }
    assert_eq!(std::fs::read_to_string(&marker).unwrap().trim(), "Pulse");
    std::fs::remove_file(marker).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
