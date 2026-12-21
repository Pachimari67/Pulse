//! A visible, bounded macro capture. Armed sessions receive only F10/Esc.
//! Raw input is registered only between explicit F10 and stop, for one HWND.
use crate::{
    editor::{Motion, Recording},
    model::{Result, Step, LIMIT},
    platform::{foreground, own_window, process_name, wide},
};
use std::{
    mem::size_of,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Input::{KeyboardAndMouse::*, *},
        WindowsAndMessaging::*,
    },
};
pub const REC: i32 = 944;
pub const CANCEL: i32 = 945;
pub struct Banner(HWND);
unsafe extern "system" fn paint(h: HWND, m: u32, w: usize, l: isize) -> isize {
    if m == WM_NCHITTEST {
        return HTTRANSPARENT as isize;
    }
    if m != WM_PAINT {
        return DefWindowProcW(h, m, w, l);
    }
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(h, &mut ps);
    if GetWindowLongPtrW(h, GWLP_USERDATA) != 1 {
        let mut rect = RECT::default();
        GetClientRect(h, &mut rect);
        let mut text = [0u16; 320];
        let count = GetWindowTextW(h, text.as_mut_ptr(), 320);
        draw_banner(dc, rect, &text, count, false);
    }
    EndPaint(h, &ps);
    0
}
// Render text at 4x using grayscale antialiasing. Average only covered
// samples so a transparent corner never contributes a black halo.
fn notice_frame(label: &str, w: i32, h: i32) -> Result<crate::draw::Frame> {
    if !(1..=2048).contains(&w) || !(1..=256).contains(&h) {
        return Err(tr!(
            "Invalid notification size.",
            "Недопустимый размер уведомления."
        )
        .into());
    }
    let mut large = crate::draw::Frame::new(w * 4, h * 4);
    let mut result = crate::draw::Frame::new(w, h);
    let text = wide(label);
    unsafe {
        draw_banner(
            large.dc,
            RECT {
                left: 0,
                top: 0,
                right: w * 4,
                bottom: h * 4,
            },
            &text,
            text.len() as i32 - 1,
            true,
        );
    }
    let src = large.bitmap_pixels().ok_or(tr!(
        "Notification buffer unavailable.",
        "Нет буфера уведомления."
    ))?;
    let dst = result.bitmap_pixels().ok_or(tr!(
        "Notification buffer unavailable.",
        "Нет буфера уведомления."
    ))?;
    let radius = h * 4 / 8;
    for y in 0..h {
        for x in 0..w {
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            for j in y * 4..y * 4 + 4 {
                for i in x * 4..x * 4 + 4 {
                    let dx = (radius - i.min(w * 4 - 1 - i)).max(0);
                    let dy = (radius - j.min(h * 4 - 1 - j)).max(0);
                    if dx > 0
                        && dy > 0
                        && (2 * dx - 1).pow(2) + (2 * dy - 1).pow(2) > (2 * radius).pow(2)
                    {
                        continue;
                    }
                    let pixel = src[(j * w * 4 + i) as usize];
                    r += (pixel >> 16) & 255;
                    g += (pixel >> 8) & 255;
                    b += pixel & 255;
                    n += 1;
                }
            }
            let avg = |v: u32| (v + 8) / 16;
            dst[(y * w + x) as usize] =
                (avg(n * 255) << 24) | (avg(r) << 16) | (avg(g) << 8) | avg(b);
        }
    }
    Ok(result)
}
pub fn preview_notice(label: &str, path: &str) {
    if let Ok(mut frame) = notice_frame(label, notice_width(label), 40) {
        if let Some(pixels) = frame.bitmap_pixels() {
            for p in pixels {
                let bg = (255 - (*p >> 24)) * 16 / 255;
                *p = (*p & 0xffffff) + bg * 0x10101;
            }
        }
        frame.save(path)
    }
}
unsafe fn upload_notice(h: HWND, label: &str, width: i32, height: i32) -> Result<()> {
    let frame = notice_frame(label, width, height)?;
    let size = SIZE {
        cx: width,
        cy: height,
    };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 248,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    if UpdateLayeredWindow(
        h,
        null_mut(),
        null(),
        &size,
        frame.dc,
        &POINT::default(),
        0,
        &blend,
        ULW_ALPHA,
    ) == 0
    {
        return Err(tr_format!(
            "Cannot display notification • {}",
            "Ошибка показа уведомления • {}",
            GetLastError()
        ));
    }
    Ok(())
}
fn notice_width(label: &str) -> i32 {
    (label.chars().count() as i32 * 8 + 36).clamp(190, 320)
}
unsafe fn draw_banner(dc: HDC, mut rect: RECT, text: &[u16], count: i32, notice: bool) {
    let brush = GetStockObject(DC_BRUSH);
    SetDCBrushColor(dc, crate::draw::rgb(crate::draw::PANEL));
    FillRect(dc, &rect, brush);
    if notice {
        let mut bar = rect;
        bar.right = (rect.bottom / 12).max(2);
        SetDCBrushColor(dc, crate::draw::rgb(crate::draw::GREEN));
        FillRect(dc, &bar, brush);
    }
    let size = if notice {
        (rect.bottom * 15 / 40).max(11)
    } else {
        (rect.bottom * 15 / 50).max(13)
    };
    let font = CreateFontW(
        -size,
        0,
        0,
        0,
        500,
        0,
        0,
        0,
        1,
        0,
        0,
        if notice {
            ANTIALIASED_QUALITY as u32
        } else {
            5
        },
        0,
        wide(if notice {
            "Segoe UI Semibold"
        } else {
            "Segoe UI"
        })
        .as_ptr(),
    );
    let old = SelectObject(dc, font);
    SetTextColor(
        dc,
        crate::draw::rgb(if notice {
            crate::draw::TEXT
        } else if text[0] == 0x25cf {
            crate::draw::RED
        } else {
            crate::draw::GREEN
        }),
    );
    SetBkMode(dc, TRANSPARENT as i32);
    let inset = if notice { rect.bottom * 12 / 40 } else { 12 };
    rect.left += inset;
    rect.right -= inset;
    DrawTextW(
        dc,
        text.as_ptr(),
        count,
        &mut rect,
        DT_NOPREFIX | DT_SINGLELINE | DT_CENTER | DT_VCENTER | DT_END_ELLIPSIS,
    );
    SelectObject(dc, old);
    DeleteObject(font);
}
impl Banner {
    fn new(label: &str) -> Result<Self> {
        Self::create(label, false)
    }
    pub fn notice(label: &str) -> Result<Self> {
        Self::create(label, true)
    }
    fn create(label: &str, notice: bool) -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(null());
            let class = wide("PulseStatusOverlay040");
            let wc = WNDCLASSW {
                hInstance: instance,
                lpszClassName: class.as_ptr(),
                lpfnWndProc: Some(paint),
                ..Default::default()
            };
            RegisterClassW(&wc);
            let monitor = MonitorFromWindow(foreground(), MONITOR_DEFAULTTOPRIMARY);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(monitor, &mut info);
            let r = info.rcWork;
            let (mut dx, mut dy) = (0, 0);
            use windows_sys::Win32::UI::HiDpi::*;
            let dpi =
                if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) == 0 && dx > 0 {
                    dx as i32
                } else {
                    GetDpiForSystem() as i32
                };
            let width = ((if notice { notice_width(label) } else { 520 }) * dpi / 96)
                .min(r.right - r.left - 32);
            let height = if notice { 40 } else { 50 } * dpi / 96;
            let h = CreateWindowExW(
                WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT,
                class.as_ptr(),
                wide(label).as_ptr(),
                WS_POPUP,
                r.right - width - 16,
                if notice {
                    r.bottom - height - 16
                } else {
                    r.top + 16
                },
                width,
                height,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if h.is_null() {
                return Err(tr!(
                    "Windows could not show the recording indicator.",
                    "Windows не показала индикатор записи."
                )
                .into());
            }
            let out = Self(h);
            if notice {
                SetWindowLongPtrW(h, GWLP_USERDATA, 1);
                upload_notice(h, label, width, height)?;
            } else if SetLayeredWindowAttributes(h, 0, 246, LWA_ALPHA) == 0 {
                return Err(tr!(
                    "Recording indicator unavailable.",
                    "Индикатор записи недоступен."
                )
                .into());
            }
            ShowWindow(h, SW_SHOWNOACTIVATE);
            UpdateWindow(h);
            if IsWindowVisible(h) == 0 {
                return Err(tr!("Recording indicator hidden.", "Индикатор записи скрыт.").into());
            }
            Ok(out)
        }
    }
    fn set(&self, text: &str) {
        unsafe {
            SetWindowTextW(self.0, wide(text).as_ptr());
            InvalidateRect(self.0, null(), 0);
            UpdateWindow(self.0);
        }
    }
}
impl Drop for Banner {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}
pub struct Session {
    key: u16,
    wnd: HWND,
    banner: Banner,
    target: HWND,
    start: u64,
    label: String,
    pub until: u64,
    pos: (i32, i32),
}
fn bind(wnd: HWND, on: bool) -> bool {
    let devices = [2, 6].map(|usage| RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: usage,
        dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if on { wnd } else { null_mut() },
    });
    unsafe { RegisterRawInputDevices(devices.as_ptr(), 2, size_of::<RAWINPUTDEVICE>() as u32) != 0 }
}
fn eligible(h: HWND) -> bool {
    if h.is_null() || own_window(h) {
        return false;
    }
    unsafe {
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        if GetGUIThreadInfo(0, &mut info) == 0 || info.hwndActive != h {
            return false;
        }
        if !info.hwndFocus.is_null() {
            let mut cls = [0u16; 80];
            let n = GetClassNameW(info.hwndFocus, cls.as_mut_ptr(), 80);
            let class = String::from_utf16_lossy(&cls[..n.max(0) as usize]).to_ascii_lowercase();
            if class.contains("edit")
                && GetWindowLongW(info.hwndFocus, GWL_STYLE) & ES_PASSWORD != 0
            {
                return false;
            }
        }
    }
    true
}
impl Session {
    pub fn arm(wnd: HWND, now: u64, key: u16) -> Result<Self> {
        let banner = Banner::new(&tr_format!(
            "Pulse    Switch to the target window     F{key} — record     Esc — cancel",
            "Pulse    Откройте нужное окно     F{key} — запись     Esc — отмена"
        ))?;
        unsafe {
            if RegisterHotKey(wnd, REC, MOD_NOREPEAT, (VK_F1 + key - 1) as u32) == 0 {
                return Err(tr_format!(
                    "F{key} is in use. Choose another recording key.",
                    "F{key} занята. Выберите другую клавишу записи."
                ));
            }
            if RegisterHotKey(wnd, CANCEL, MOD_NOREPEAT, VK_ESCAPE as u32) == 0 {
                UnregisterHotKey(wnd, REC);
                return Err(tr!(
                    "Esc is in use. Free it to allow recording to be canceled.",
                    "Esc занята. Освободите её для отмены записи."
                )
                .into());
            }
        }
        Ok(Self {
            key,
            wnd,
            banner,
            target: null_mut(),
            start: now,
            until: now + 30000,
            label: String::new(),
            pos: (0, 0),
        })
    }
    pub fn active(&self) -> bool {
        !self.target.is_null()
    }
    pub fn begin(&mut self, now: u64) -> Result<()> {
        let target = foreground();
        if !eligible(target) {
            return Err(tr_format!(
                "Recording canceled. Switch to another window before pressing F{}.",
                "Запись отменена. Выберите другое окно перед нажатием F{}.",
                self.key
            ));
        }
        let label = process_name(target);
        if label.is_empty() {
            return Err(tr!(
                "Could not identify the target app.",
                "Не удалось определить приложение для записи."
            )
            .into());
        }
        self.label = label;
        self.banner.set(&tr_format!(
            "●   Pulse    Recording    F{} — stop     Esc — cancel",
            "●   Pulse    Идёт запись    F{} — стоп     Esc — отмена",
            self.key
        ));
        if !bind(self.wnd, true) {
            return Err(tr!(
                "Windows denied input recording.",
                "Windows не разрешила запись ввода."
            )
            .into());
        }
        self.target = target;
        self.start = now;
        self.until = now + 120000;
        Ok(())
    }
    fn valid(&self, now: u64) -> bool {
        now < self.until
            && unsafe { IsWindowVisible(self.banner.0) != 0 }
            && (!self.active() || (foreground() == self.target && eligible(self.target)))
    }
    pub fn tick(&self, now: u64, n: usize) -> bool {
        if !self.valid(now) || n >= LIMIT - 16 {
            return false;
        }
        if self.active() {
            self.banner.set(&tr_format!(
                "●   Pulse    F{} — stop     Esc — cancel     {} s     {}",
                "●   Pulse    F{} — стоп     Esc — отмена     {} с     {}",
                self.key,
                (now - self.start) / 1000,
                self.label
            ));
        }
        true
    }
    pub fn input(&mut self, l: isize, now: u64, rec: &mut Recording) -> bool {
        if !self.active() {
            return true;
        }
        if !self.valid(now) {
            return false;
        }
        let mut raw = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        unsafe {
            let n = GetRawInputData(
                l as HRAWINPUT,
                RID_INPUT,
                (&mut raw as *mut RAWINPUT).cast(),
                &mut size,
                size_of::<RAWINPUTHEADER>() as u32,
            );
            if n == u32::MAX || n < size_of::<RAWINPUTHEADER>() as u32 {
                return true;
            }
            self.consume(&raw, now, rec)
        }
    }
    fn consume(&mut self, raw: &RAWINPUT, now: u64, rec: &mut Recording) -> bool {
        if raw.header.dwType == RIM_TYPEMOUSE
            && matches!(rec.moves, Motion::Screen | Motion::Window)
        {
            record_pointer(self.target, rec, now, unsafe {
                raw.data.mouse.Anonymous.Anonymous.usButtonFlags != 0
            });
        }
        consume_raw(&mut self.pos, raw, now, rec, self.key)
    }
}
pub fn record_pointer(wnd: HWND, rec: &mut Recording, now: u64, force: bool) {
    let mut pt = POINT::default();
    let mut rect = RECT::default();
    unsafe {
        if GetCursorPos(&mut pt) == 0
            || (rec.moves == Motion::Window && GetWindowRect(wnd, &mut rect) == 0)
        {
            return;
        }
    }
    rec.sample(pt.x - rect.left, pt.y - rect.top, now, force);
}
fn consume_raw(
    pos: &mut (i32, i32),
    raw: &RAWINPUT,
    now: u64,
    rec: &mut Recording,
    key: u16,
) -> bool {
    unsafe {
        match raw.header.dwType {
            RIM_TYPEKEYBOARD => {
                let k = raw.data.keyboard;
                if k.VKey == VK_F1 + key - 1
                    || matches!(k.VKey, VK_ESCAPE | 255)
                    || !(1..=127).contains(&k.MakeCode)
                {
                    return true;
                }
                let code = k.MakeCode | if k.Flags & 2 != 0 { 256 } else { 0 };
                rec.event(Step::Key(code, k.Flags & 1 == 0), now);
            }
            RIM_TYPEMOUSE => {
                let m = raw.data.mouse;
                let buttons = m.Anonymous.Anonymous;
                if rec.moves == Motion::Relative && m.usFlags & 1 == 0 {
                    let (x, y) = *pos;
                    *pos = (x.saturating_add(m.lLastX), y.saturating_add(m.lLastY));
                    rec.sample(pos.0, pos.1, now, buttons.usButtonFlags != 0);
                }
                for i in 0..10 {
                    if buttons.usButtonFlags & (1 << i) != 0 {
                        rec.event(Step::Mouse(1 + i / 2, i % 2 == 0), now);
                    }
                }
                if buttons.usButtonFlags & 0xc00 != 0 && buttons.usButtonData != 0 {
                    rec.event(
                        if buttons.usButtonFlags & 0x800 != 0 {
                            Step::Horizontal((buttons.usButtonData as i16).clamp(-1200, 1200))
                        } else {
                            Step::Wheel((buttons.usButtonData as i16).clamp(-1200, 1200))
                        },
                        now,
                    );
                }
            }
            _ => {}
        }
    }
    true
}
impl Drop for Session {
    fn drop(&mut self) {
        if self.active() {
            bind(self.wnd, false);
        }
        unsafe {
            UnregisterHotKey(self.wnd, REC);
            UnregisterHotKey(self.wnd, CANCEL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn custom_record_key_is_excluded() {
        let mut rec = Recording::new(None, Motion::Off);
        let mut raw = RAWINPUT::default();
        raw.header.dwType = RIM_TYPEKEYBOARD;
        for (vk, scan) in [(VK_F8, 66), (VK_F10, 68)] {
            raw.data.keyboard = RAWKEYBOARD {
                VKey: vk,
                MakeCode: scan,
                ..Default::default()
            };
            consume_raw(&mut (0, 0), &raw, 0, &mut rec, 8);
        }
        assert_eq!(rec.finish(), [Step::Key(68, true), Step::Key(68, false)]);
    }
    #[test]
    fn recorded_raw_data() {
        let mut rec = Recording::new(None, Motion::Relative);
        let mut pos = (0, 0);
        rec.motion(0, 0, 0);
        let mut raw = RAWINPUT::default();
        raw.header.dwType = RIM_TYPEKEYBOARD;
        for (i, (vk, key, flags)) in [
            (VK_F10, 68, 0),
            (VK_ESCAPE, 1, 0),
            (VK_A, 30, 0),
            (VK_A, 30, 0),
            (VK_A, 30, 1),
        ]
        .into_iter()
        .enumerate()
        {
            raw.data.keyboard = RAWKEYBOARD {
                VKey: vk,
                MakeCode: key,
                Flags: flags,
                ..Default::default()
            };
            consume_raw(&mut pos, &raw, i as u64 * 20, &mut rec, 10);
        }
        raw.header.dwType = RIM_TYPEMOUSE;
        raw.data.mouse = RAWMOUSE {
            lLastX: 20,
            lLastY: -50,
            ..Default::default()
        };
        consume_raw(&mut pos, &raw, 170, &mut rec, 10);
        for (t, f) in [(180, 1), (195, 2)] {
            raw.data.mouse = RAWMOUSE {
                Anonymous: RAWMOUSE_0 { ulButtons: f },
                ..Default::default()
            };
            consume_raw(&mut pos, &raw, t, &mut rec, 10);
        }
        assert_eq!(
            rec.finish(),
            vec![
                Step::Key(30, true),
                Step::Delay(40),
                Step::Key(30, false),
                Step::Delay(90),
                Step::Move(20, -50),
                Step::Delay(10),
                Step::Mouse(1, true),
                Step::Delay(15),
                Step::Mouse(1, false)
            ]
        );
    }
}

#[test]
fn notification_alpha_edges() {
    for h in [30, 40, 50, 60, 80] {
        let mut frame = notice_frame("Pulse", h * 5, h).unwrap();
        let p = frame.bitmap_pixels().unwrap();
        assert_eq!(p[0], 0);
        assert_eq!(p[(h * 2) as usize] >> 24, 255);
        assert!(p.iter().any(|v| (1..255).contains(&(v >> 24))));
        for (&a, &b) in p.iter().zip(p.iter().rev()) {
            assert_eq!(a >> 24, b >> 24);
            for shift in [0, 8, 16] {
                assert!(((a >> shift) & 255) <= a >> 24);
            }
        }
    }
}

#[test]
fn notification_upload_hidden_window() {
    unsafe {
        let wnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            wide("STATIC").as_ptr(),
            null(),
            WS_POPUP,
            0,
            0,
            204,
            40,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!wnd.is_null());
        let result = upload_notice(wnd, "Pulse работает в трее", 204, 40);
        assert_eq!(IsWindowVisible(wnd), 0);
        DestroyWindow(wnd);
        result.unwrap();
    }
}
