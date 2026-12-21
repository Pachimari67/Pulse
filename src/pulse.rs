#![windows_subsystem = "windows"]
#[macro_use]
mod i18n;
mod app;
mod capture;
mod draw;
mod editor;
mod engine;
mod games;
mod live;
mod model;
mod mouse;
mod ops;
mod platform;
mod startup;
mod synapse;
mod view;
use app::App;
use draw::{Frame, HEIGHT, WIDTH};
use model::{Book, Result};
use platform::*;
use std::{
    cell::RefCell,
    collections::VecDeque,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use view::Op;
#[cfg(test)]
use windows_sys::Win32::System::Threading::WaitForSingleObject;
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    System::{LibraryLoader::GetModuleHandleW, Threading::WaitForMultipleObjects},
    UI::{HiDpi::*, WindowsAndMessaging::*},
};

const TITLE: &str = "Pulse  /  DeathAdder V2 X";
const CLASS: &str = "PulseMouse";
thread_local! {static QUEUE:RefCell<VecDeque<(u32,usize,isize)>>=const{RefCell::new(VecDeque::new())};}
unsafe extern "system" fn procedure(h: HWND, msg: u32, w: usize, l: isize) -> isize {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            BeginPaint(h, &mut ps);
            EndPaint(h, &ps);
        }
        WM_ERASEBKGND => return 1,
        WM_DESTROY => {
            PostQuitMessage(0);
            return 0;
        }
        WM_QUERYENDSESSION => return 1,
        WM_CTLCOLOREDIT
            if matches!(
                GetDlgCtrlID(l as HWND) as usize,
                view::SEARCH_ID | view::DELAY_ID | view::PROMPT_ID
            ) =>
        {
            let dc = w as HDC;
            SetTextColor(dc, draw::rgb(0xffffff));
            SetBkColor(dc, draw::rgb(draw::BG));
            SetDCBrushColor(dc, draw::rgb(draw::BG));
            return GetStockObject(DC_BRUSH) as isize;
        }
        WM_COMMAND if w & 0xffff == view::SEARCH_ID => {}
        WM_CLOSE
        | WM_DROPFILES
        | WM_ENDSESSION
        | WM_SIZE
        | WM_SHOWWINDOW
        | WM_ACTIVATEAPP
        | MOUSE_MSG
        | live::UPDATED
        | WM_CANCELMODE
        | WM_CAPTURECHANGED
        | WM_HOTKEY
        | WM_TIMER
        | WM_POWERBROADCAST
        | TRAY_MSG
        | WM_MOUSEMOVE
        | WM_MOUSEWHEEL
        | WM_MOUSEHWHEEL
        | WM_LBUTTONUP
        | WM_LBUTTONDOWN
        | WM_LBUTTONDBLCLK
        | WM_RBUTTONDOWN
        | WM_RBUTTONUP
        | WM_MBUTTONUP
        | WM_MBUTTONDOWN
        | WM_XBUTTONDOWN
        | WM_XBUTTONUP => {}
        _ => return DefWindowProcW(h, msg, w, l),
    }
    QUEUE.with_borrow_mut(|q| {
        if (msg == WM_MOUSEMOVE || msg == WM_PAINT) && q.back().is_some_and(|m| m.0 == msg) {
            q.pop_back();
        }
        q.push_back((msg, w, l));
    });
    if matches!(msg, WM_XBUTTONUP | WM_XBUTTONDOWN | WM_POWERBROADCAST) {
        1
    } else {
        0
    }
}
unsafe fn window(demo: bool) -> Result<(HWND, HINSTANCE, HICON, Frame)> {
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let instance = GetModuleHandleW(null());
    let mut icon = LoadIconW(instance, 101usize as _);
    if icon.is_null() {
        icon = LoadIconW(null_mut(), IDI_APPLICATION)
    }
    let class = wide(if demo { "PulseDiagnostics" } else { CLASS });
    let wc = WNDCLASSW {
        style: CS_DBLCLKS,
        hInstance: instance,
        hIcon: icon,
        lpfnWndProc: Some(procedure),
        lpszClassName: class.as_ptr(),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        ..WNDCLASSW::default()
    };
    if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
        return Err(tr!(
            "Could not register Pulse window class.",
            "Не удалось создать класс окна Pulse."
        )
        .into());
    }
    let mut work = RECT::default();
    SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0);
    let dpi = GetDpiForSystem();
    let sc = if demo {
        1.
    } else {
        (dpi as f64 / 96.)
            .min((work.right - work.left - 28) as f64 / WIDTH as f64)
            .min((work.bottom - work.top - 62) as f64 / HEIGHT as f64)
            .clamp(0.65, 2.5)
    };
    let (w, h) = (
        (WIDTH as f64 * sc).round() as i32,
        (HEIGHT as f64 * sc).round() as i32,
    );
    let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
    let mut rc = RECT {
        right: w,
        bottom: h,
        ..Default::default()
    };
    AdjustWindowRectExForDpi(&mut rc, style, 0, 0, dpi);
    let (ww, hh) = (rc.right - rc.left, rc.bottom - rc.top);
    let wnd = CreateWindowExW(
        0,
        class.as_ptr(),
        wide(TITLE).as_ptr(),
        style,
        (work.right + work.left - ww) / 2,
        (work.bottom + work.top - hh) / 2,
        ww,
        hh,
        null_mut(),
        null_mut(),
        instance,
        null(),
    );
    if wnd.is_null() {
        return Err(tr_format!(
            "Could not open Pulse window • {}",
            "Не удалось открыть окно Pulse • {}",
            GetLastError()
        ));
    }
    let dark = 1i32;
    DwmSetWindowAttribute(
        wnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
        (&dark as *const i32).cast(),
        4,
    );
    let mut client = RECT::default();
    GetClientRect(wnd, &mut client);
    Ok((
        wnd,
        instance,
        icon,
        Frame::new(client.right.max(1), client.bottom.max(1)),
    ))
}
unsafe fn run(a: &mut App) -> Result<()> {
    windows_sys::Win32::UI::Shell::DragAcceptFiles(a.wnd, 1);
    let taskbar = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
    a.update_tray();
    if a.book.start_tray && a.tray_on {
        a.hide();
    } else {
        ShowWindow(a.wnd, SW_SHOW);
    }
    a.resume();
    SetTimer(a.wnd, 2, 180, None);
    let mut m = MSG::default();
    loop {
        for _ in 0..80 {
            if PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) == 0 {
                break;
            }
            if m.message == taskbar && taskbar != 0 {
                a.tray_on = false;
                a.update_tray();
                if a.hidden && !a.tray_on {
                    a.show();
                }
                continue;
            }
            if m.message == WM_QUIT {
                return Ok(());
            }
            if m.message == WM_INPUT && m.hwnd == a.wnd {
                a.record_input(m.lParam);
                DefWindowProcW(m.hwnd, m.message, m.wParam, m.lParam);
                continue;
            }
            if m.message == WM_HOTKEY
                && m.hwnd == a.wnd
                && matches!(m.wParam as i32, capture::REC | capture::CANCEL)
            {
                a.record_hotkey(m.wParam as i32);
                continue;
            }
            let key = matches!(
                m.message,
                WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP
            );
            if key
                && a.key(
                    m.wParam as u16,
                    m.lParam,
                    matches!(m.message, WM_KEYDOWN | WM_SYSKEYDOWN),
                )
            {
                continue;
            }
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        while let Some((id, w, l)) = QUEUE.with_borrow_mut(|q| q.pop_front()) {
            a.event(id, w, l);
            if a.quit {
                break;
            }
        }
        if a.quit {
            break;
        }
        a.render();
        let mut handles = [null_mut(); 2];
        let mut count = 0usize;
        if let Some(reader) = a.rt.reader.as_ref() {
            handles[0] = reader.signal();
            count = 1;
        }
        if a.clock.scheduled.is_some() {
            handles[count] = a.clock.timer.0;
            count += 1;
        }
        let res = MsgWaitForMultipleObjectsEx(
            count as u32,
            handles.as_ptr(),
            u32::MAX,
            QS_ALLINPUT,
            MWMO_INPUTAVAILABLE,
        );
        if res == WAIT_FAILED {
            return Err(tr_format!(
                "Windows message queue error • {}",
                "Ошибка очереди Windows • {}",
                GetLastError()
            ));
        }
        if (res as usize) < count {
            if handles[res as usize] == a.clock.timer.0 {
                a.on_clock()
            } else {
                a.on_reader()
            }
        }
    }
    KillTimer(a.wnd, 2);
    Ok(())
}
fn diagnostics(a: &mut App, args: &[String]) -> Result<()> {
    let has = |s: &str| args.iter().any(|v| v == s);
    let summary = engine::validate_engine()?;

    for i in 0..a.book.profiles.len() {
        a.index = i;
        for l in 0..2 {
            a.ui.layer = l;
            for b in 0..model::N {
                a.ui.button = b;
                a.paint();
            }
        }
    }
    a.index = a.book.current;
    a.ui.layer = 0;
    a.ui.button = 1;
    for i in 0..view::tabs().len() {
        a.ui.tab = i;
        a.paint();
        if has("--render") {
            a.frame.save(&format!("page{i}.bmp"));
        }
    }
    if has("--render") {
        a.ui.tab = 1;
        a.paint();
        a.ui.tab = 0;
        a.ui.hot = Some(Op::ProfileNew);
        a.paint();
        a.frame.save("new-profile-tip.bmp");
        a.ui.hot = None;
        let original = a.book.profiles[a.index].clone();
        let p = &mut a.book.profiles[a.index];
        p.stages_on = true;
        p.count = 5;
        p.y_stages[p.stage] = Some(1400);
        a.paint();
        a.frame.save("split-dpi.bmp");
        a.book.profiles[a.index] = original;
        a.ui.tab = 0;
        a.ui.hot = Some(Op::ShiftHelp);
        a.paint();
        a.frame.save("shift-help.bmp");
        let saved_lang = a.book.language;
        a.ui.hot = None;
        for (lang, tag) in [
            (i18n::Language::English, "en"),
            (i18n::Language::Russian, "ru"),
        ] {
            a.book.language = lang;
            i18n::set(lang);
            for tab in 0..4 {
                a.ui.tab = tab;
                a.paint();
                a.frame.save(&format!("{tag}-{tab}.bmp"));
            }
            a.action(Op::Language, false)?;
            a.paint();
            a.frame.save(&format!("{tag}-language.bmp"));
            a.ui.popup = None;
        }
        a.book.language = saved_lang;
        i18n::set(saved_lang);
        a.ui.tab = 0;
        capture::preview_notice(
            tr!("Profile  ·  Game", "Профиль  ·  Game"),
            "notice-game.bmp",
        );
        capture::preview_notice(
            tr!("Pulse is running in the tray", "Pulse работает в трее"),
            "notice-tray.bmp",
        );
        a.ui.hot = None;
        a.ui.tab = 1;
        a.ui.hot = Some(view::Op::MacroActions);
        a.paint();
        a.frame.save("tip.bmp");
        a.ui.hot = None;
        a.action(Op::MacroActions, false)?;
        a.paint();
        a.frame.save("all-macros.bmp");
        a.ui.popup = None;
        a.ui.tab = 2;
        a.ui.hot = Some(Op::AllProfiles);
        a.paint();
        a.frame.save("all-profiles.bmp");
        a.ui.hot = None;
        let old_auto = a.book.profiles[a.index].game_switch;
        a.ui.tab = 2;
        a.book.profiles[a.index].game_switch = true;
        a.paint();
        a.frame.save("games-on.bmp");
        a.book.profiles[a.index].game_switch = old_auto;
        a.ui.tab = 0;
        a.paint();
        a.action(Op::Kind, false)?;
        a.paint();
        a.frame.save("kinds.bmp");
        a.ui.popup = None;
        a.ui.tab = 1;
        a.ed.load(&a.book, 1);
        a.paint();
        a.frame.save("long.bmp");
        a.ui.hot = Some(Op::SelectStep(1));
        a.paint();
        a.frame.save("rows.bmp");
        a.ui.hot = None;
        if a.ed.draft.steps.len() >= 5 {
            a.ui.step_drag = Some(view::StepDrag {
                rows: 1..2,
                start_y: 333,
                y: 429,
                grab: 17,
                gap: 3.4,
                active: true,
                inside: true,
                tick: 0,
                scroll_at: 0,
            });
            a.paint();
            a.frame.save("drag.bmp");
            a.ui.step_drag = None;
        }
        a.action(Op::RecOptions, false)?;
        a.paint();
        a.frame.save("record-options.bmp");
        a.ui.popup = None;
        a.ed.start();
        a.paint();
        a.frame.save("recording.bmp");
        a.ed.delay_start = true;
        a.ed.begin_recording(a.clock.now());
        a.paint();
        a.frame.save("countdown.bmp");
        a.ed.delay_start = false;
        a.ed.start();
        a.ed.external = true;
        a.paint();
        a.frame.save("external.bmp");
        a.ed.external = false;
        a.ed.recording = None;
        if has("--scales") {
            for percent in [75, 100, 125, 150, 200] {
                a.frame = Frame::new(WIDTH * percent / 100, HEIGHT * percent / 100);
                for i in 0..view::tabs().len() {
                    a.ui.tab = i;
                    a.paint();
                    for &(r, op) in &a.ui.hits {
                        if r.0 < 0
                            || r.1 < 0
                            || r.2 < 1
                            || r.3 < 1
                            || r.0 + r.2 > WIDTH
                            || r.1 + r.3 > HEIGHT
                        {
                            return Err(format!("Control outside client area: {op:?} {r:?}"));
                        }
                        if a.ui.hit(r.0 + r.2 / 2, r.1 + r.3 / 2) != Some(op)
                            && !matches!(op, Op::Button(_))
                        {
                            return Err(format!("Overlapping control: {op:?} {r:?}"));
                        }
                    }
                    a.frame.save(&format!("scale{percent}-{i}.bmp"));
                }
            }
            a.frame = Frame::new(WIDTH, HEIGHT);
        }
        a.ui.tab = 0;
    }
    if has("--device-check") || has("--buttons") {
        let before =
            a.rt.status
                .clone()
                .ok_or(tr!("Mouse did not respond", "Мышь не ответила"))?;
        a.ui.tab = 0;
        a.ui.message.clear();
        a.test_mode()?;
        let ok = (|| {
            let end = Instant::now() + Duration::from_secs(if has("--buttons") { 100 } else { 2 });
            let mut log = vec![format!("Before: {before:?}"), summary.clone()];
            let mut saw_m1 = false;
            let mut saw_m2 = false;
            while Instant::now() < end {
                let r =
                    a.rt.reader
                        .as_ref()
                        .ok_or(tr!("Button channel closed.", "Закрыт канал кнопок."))?;
                let handles = [r.signal(), a.clock.timer.0];
                let event = unsafe {
                    WaitForMultipleObjects(
                        if a.clock.scheduled.is_some() { 2 } else { 1 },
                        handles.as_ptr(),
                        0,
                        100,
                    )
                };
                if event == WAIT_OBJECT_0 {
                    a.on_reader();
                    let bits = a.rt.last_state.unwrap_or(0);
                    saw_m1 |= bits & 1 != 0;
                    saw_m2 |= bits & 2 != 0;
                    log.push(format!(
                        "{} ms  mask {bits}  presses {}  clicks {}",
                        a.clock.now(),
                        a.rt.engine.hits,
                        a.rt.engine.clicks
                    ));
                    if !has("--buttons") || saw_m1 && saw_m2 && bits == 0 {
                        break;
                    }
                }
                if event == WAIT_OBJECT_0 + 1 {
                    a.on_clock();
                }
            }
            if a.rt.traces == 0 {
                return Err(tr!(
                    "No button report received from receiver.",
                    "Не получен отчёт кнопок от приёмника."
                )
                .to_string());
            }
            a.paint();
            if has("--render") {
                a.frame.save("capture.bmp")
            }
            Ok(log)
        })();
        a.halt()?;
        a.refresh()?;
        let mut log = ok?;
        log.push(format!("After: {:?}", a.rt.status));
        let after = a.rt.status.as_ref().ok_or(tr!(
            "Could not read the mouse again.",
            "Не удалось повторно прочитать мышь."
        ))?;
        if before.mode != after.mode
            || before.dpi != after.dpi
            || before.dpi_y != after.dpi_y
            || before.rate != after.rate
        {
            return Err(tr!(
                "Settings changed after the test.",
                "Параметры после проверки отличаются."
            )
            .into());
        }
        std::fs::write("pulse-check.txt", log.join("\n")).map_err(|e| e.to_string())?;
    }
    Ok(())
}
#[cfg(test)]
#[test]
fn os_timer_after_idle() {
    let mut c = Clock::new().unwrap();
    std::thread::sleep(Duration::from_millis(260));
    let start = c.now();
    let mut e = engine::Engine::default();
    let b = Book::fixture();
    let p = &b.profiles[b.current];
    e.top(2, p, &b.macros, start);
    while c.now() - start < 250 {
        c.schedule(e.deadline()).unwrap();
        assert_eq!(
            unsafe { WaitForSingleObject(c.timer.0, 120) },
            WAIT_OBJECT_0
        );
        c.scheduled = None;
        e.tick(c.now());
    }
    e.top(0, p, &b.macros, c.now());
    assert!(e.clicks >= 6 && e.clicks <= 16, "{} clicks", e.clicks);
    assert!(!e.busy());
    println!(
        "Windows timer after idle: {} clicks in {} ms",
        e.clicks,
        c.now() - start
    );
}
fn execute(args: &[String], demo: bool) -> Result<()> {
    if !demo {
        unsafe {
            let old = FindWindowW(wide(CLASS).as_ptr(), wide(TITLE).as_ptr());
            if !old.is_null() {
                if args.iter().any(|x| x == "--startup") {
                    return Ok(());
                }
                PostMessageW(old, TRAY_MSG, 0, WM_LBUTTONUP as isize);
                SetForegroundWindow(old);
                return Ok(());
            }
        }
    }
    let book = Book::load()?;
    i18n::set(book.language);
    if args.iter().any(|x| x == "--check") {
        engine::validate_engine()?;
        return Ok(());
    }
    let (wnd, instance, icon, frame) = unsafe { window(demo)? };
    let mut app = App::new(wnd, instance, icon, book, frame, demo)?;
    let result = if demo {
        diagnostics(&mut app, args)
    } else {
        unsafe { run(&mut app) }
    };
    drop(app);
    unsafe {
        DestroyWindow(wnd);
    }
    result
}
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let demo = args.iter().any(|s| {
        matches!(
            s.as_str(),
            "--check" | "--ui-test" | "--render" | "--device-check" | "--buttons"
        )
    });
    let result = std::env::current_exe()
        .and_then(|path| std::env::set_current_dir(path.parent().unwrap()))
        .map_err(|e| e.to_string())
        .and_then(|_| execute(&args, demo));
    if let Err(msg) = result {
        if demo {
            let _ = std::fs::write("pulse-error.txt", &msg);
        } else {
            unsafe {
                MessageBoxW(
                    null_mut(),
                    wide(&msg).as_ptr(),
                    wide("Pulse").as_ptr(),
                    MB_ICONERROR,
                );
            }
        }
        std::process::exit(2);
    }
}
