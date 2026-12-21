use crate::model::*;
use crate::mouse::button_mask;
use std::array;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Effect {
    Send(Step),
    Dpi(u16, u16),
    SetSensitivity(u16),
    Stage(usize, u16, Option<u16>),
    Command(Action),
}
struct Task {
    steps: Vec<Step>,
    pos: usize,
    remaining: u16,
    when: u64,
    started: u64,
}
impl Task {
    fn new(steps: Vec<Step>, mode: Mode, now: u64) -> Self {
        let remaining = match mode {
            Mode::Hold | Mode::Toggle => 0,
            Mode::Once => 1,
            Mode::Count(n) => n,
        };
        Self {
            steps,
            pos: 0,
            remaining,
            when: now,
            started: now,
        }
    }
}
#[derive(Default)]
struct Slot {
    down: Option<Action>,
    task: Option<Task>,
    releases: Vec<Step>,
    restore: Option<(u16, u16)>,
}
pub struct Engine {
    slots: [Slot; N],
    pub mask: u8,
    wheel_delta: i32,
    pub dpi: u16,
    pub dpi_y: u16,
    pub independent: bool,
    pub stage: usize,
    pub effects: Vec<Effect>,
    pub last: Option<(usize, String)>,
    pub hits: u64,
    pub clicks: u64,
    pub emitted: u64,
    pub last_event: Option<Step>,
}
impl Default for Engine {
    fn default() -> Self {
        Self {
            slots: array::from_fn(|_| Slot::default()),
            mask: 0,
            wheel_delta: 0,
            dpi: 0,
            dpi_y: 0,
            independent: false,
            stage: 0,
            effects: vec![],
            last: None,
            hits: 0,
            clicks: 0,
            emitted: 0,
            last_event: None,
        }
    }
}
fn turbo_steps(action: &Action, rate: u8) -> Vec<Step> {
    let period = 1000 / u32::from(rate.clamp(1, 20));
    let down = (period / 2).min(25);
    match action {
        Action::Keys(keys) => keys
            .iter()
            .map(|&k| Step::Key(k, true))
            .chain([Step::Delay(down)])
            .chain(keys.iter().rev().map(|&k| Step::Key(k, false)))
            .chain([Step::Delay(period - down)])
            .collect(),
        Action::Mouse(b) => vec![
            Step::Mouse(*b, true),
            Step::Delay(down),
            Step::Mouse(*b, false),
            Step::Delay(period - down),
        ],
        Action::Double => vec![
            Step::Mouse(1, true),
            Step::Delay(10),
            Step::Mouse(1, false),
            Step::Delay(20),
            Step::Mouse(1, true),
            Step::Delay(10),
            Step::Mouse(1, false),
            Step::Delay(period - 40),
        ],
        Action::Scroll(n) => vec![Step::Wheel(*n), Step::Delay(period)],
        Action::Horizontal(n) => vec![Step::Horizontal(*n), Step::Delay(period)],
        _ => vec![],
    }
}
impl Engine {
    pub fn adjusting(&self) -> bool {
        self.slots
            .iter()
            .any(|slot| slot.down == Some(Action::DpiWheel))
    }
    pub fn adjust_wheel(&mut self, delta: i16) {
        if !self.adjusting() || self.slots.iter().any(|s| s.restore.is_some()) {
            return;
        }
        self.wheel_delta += i32::from(delta);
        let ticks = self.wheel_delta / 120;
        self.wheel_delta %= 120;
        let next = (i32::from(self.dpi) + ticks * 100).clamp(100, 14000) as u16;
        if ticks != 0 && next != self.dpi {
            self.dpi = next;
            self.effects.push(Effect::SetSensitivity(next));
        }
    }
    pub fn shift(&self) -> bool {
        self.slots.iter().any(|v| v.down == Some(Action::Shift))
    }
    pub fn held(&self, i: usize) -> bool {
        self.slots[i].down.is_some()
    }
    pub fn running(&self, i: usize) -> bool {
        self.slots[i].task.is_some()
    }
    pub fn busy(&self) -> bool {
        self.slots
            .iter()
            .any(|s| s.task.is_some() || s.down.is_some())
    }
    pub fn deadline(&self) -> Option<u64> {
        self.slots
            .iter()
            .filter_map(|v| v.task.as_ref().map(|t| t.when))
            .min()
    }
    fn emit(&mut self, i: usize, s: Step) {
        if let Some((release, down)) = s.edge() {
            if down {
                if self.slots[i].releases.contains(&release) {
                    return;
                }
                let shared = self.slots.iter().any(|q| q.releases.contains(&release));
                self.slots[i].releases.push(release);
                if shared {
                    return;
                }
            } else {
                let q = &mut self.slots[i].releases;
                if let Some(index) = q.iter().position(|x| *x == release) {
                    q.remove(index);
                } else {
                    return;
                }
                if self.slots.iter().any(|q| q.releases.contains(&release)) {
                    return;
                }
            }
        }
        if s == Step::Mouse(1, true) {
            self.clicks += 1
        }
        self.emitted += 1;
        self.last_event = Some(s);
        if let Step::ProfileTarget(n) = s {
            self.effects.push(Effect::Command(Action::Go(n.text())))
        } else {
            self.effects.push(Effect::Send(s));
        }
    }
    fn cancel(&mut self, i: usize) {
        self.slots[i].task = None;
        while let Some(&step) = self.slots[i].releases.last() {
            self.emit(i, step);
        }
        if let Some((v, y)) = self.slots[i].restore.take() {
            self.dpi = v;
            self.dpi_y = y;
            self.effects.push(Effect::Dpi(v, y))
        }
    }
    pub fn stop(&mut self) {
        for i in 0..N {
            self.slots[i].down = None;
            self.cancel(i);
        }
        self.mask = 0;
        self.wheel_delta = 0;
    }
    fn cycle_dpi(&mut self, p: &Profile, dir: i8) {
        if !p.multi_dpi() {
            return;
        }
        // Two presets may share a DPI value. Prefer the active slot so the
        // next press can still advance beyond a duplicate.
        let stage = if self.stage < p.count && p.stages[self.stage] == self.dpi {
            self.stage
        } else {
            p.stages[..p.count]
                .iter()
                .position(|&x| x == self.dpi)
                .unwrap_or(self.stage.min(p.count - 1))
        };
        self.stage = match dir {
            1 => (stage + 1).min(p.count - 1),
            -1 => stage.saturating_sub(1),
            _ => (stage + 1) % p.count,
        };
        self.dpi = p.stages[self.stage];
        self.dpi_y = p.y_stages[self.stage].unwrap_or(self.dpi);
        self.independent = p.y_stages[self.stage].is_some();
        self.effects
            .push(Effect::Stage(self.stage, self.dpi, p.y_stages[self.stage]));
    }
    pub fn report(&mut self, packet: &[u8], p: &Profile, macros: &[Macro], now: u64) {
        if let Some(bits) = button_mask(packet) {
            self.top(bits, p, macros, now)
        }
    }
    pub fn top(&mut self, bits: u8, p: &Profile, macros: &[Macro], now: u64) {
        let diff = self.mask ^ bits;
        self.mask = bits;
        for i in 0..2 {
            if diff & (1 << i) != 0 && bits & (1 << i) == 0 {
                self.button(i, false, p, macros, now)
            }
        }
        // If both buttons appear in a single report, the modifier takes priority.
        for modifier in [true, false] {
            for i in 0..2 {
                if diff & (1 << i) != 0
                    && bits & (1 << i) != 0
                    && (p.binds[0][i] == Action::Shift) == modifier
                {
                    self.button(i, true, p, macros, now)
                }
            }
        }
    }
    pub fn button(&mut self, i: usize, down: bool, p: &Profile, macros: &[Macro], now: u64) {
        if i >= N {
            return;
        }
        if !down {
            let Some(a) = self.slots[i].down.take() else {
                return;
            };
            if !matches!(
                a,
                Action::Macro(_, Mode::Toggle | Mode::Once | Mode::Count(_))
                    | Action::Double
                    | Action::Text(_)
            ) {
                self.cancel(i)
            }
            return;
        }
        if self.slots[i].down.is_some() {
            return;
        }
        let a = p.binds[self.shift() as usize][i].clone();
        self.hits += 1;
        self.last = Some((i, a.title(i)));
        if self.running(i) {
            if matches!(a, Action::Macro(_, Mode::Toggle)) {
                self.cancel(i);
                self.slots[i].down = Some(a);
                return;
            } else if matches!(a, Action::Macro(_, Mode::Once | Mode::Count(_))) {
                return;
            } else {
                self.cancel(i)
            }
        }
        self.slots[i].down = Some(a.clone());
        match a {
            Action::Default if i < 2 => self.cycle_dpi(p, if i == 0 { 1 } else { -1 }),
            Action::Default | Action::Off | Action::Shift => {}
            Action::Keys(keys) => {
                for n in keys {
                    self.emit(i, Step::Key(n, true))
                }
            }
            Action::Mouse(n) => self.emit(i, Step::Mouse(n, true)),
            Action::Scroll(n) => self.emit(i, Step::Wheel(n)),
            Action::Horizontal(n) => self.emit(i, Step::Horizontal(n)),
            Action::DpiWheel => self.wheel_delta = 0,
            Action::Turbo(a, n) => {
                self.slots[i].task = Some(Task::new(turbo_steps(&a, n), Mode::Hold, now))
            }
            Action::Media(n) => self.emit(i, Step::Media(n, true)),
            Action::Double => {
                self.slots[i].task = Some(Task::new(
                    vec![
                        Step::Mouse(1, true),
                        Step::Delay(15),
                        Step::Mouse(1, false),
                        Step::Delay(45),
                        Step::Mouse(1, true),
                        Step::Delay(15),
                        Step::Mouse(1, false),
                    ],
                    Mode::Once,
                    now,
                ))
            }
            Action::Dpi(dir) => self.cycle_dpi(p, dir),
            Action::Clutch(v) => {
                self.slots[i].restore = Some((self.dpi, self.dpi_y));
                self.dpi_y = v;
                self.dpi = v;
                self.effects.push(Effect::Dpi(v, v));
            }
            Action::NextProfile | Action::PreviousProfile | Action::Go(_) | Action::Launch(_) => {
                self.effects.push(Effect::Command(a))
            }
            Action::Macro(name, mode) => {
                if let Some(m) = macros.iter().find(|m| m.name == name) {
                    let Ok(run) = (if m.structured() {
                        m.expand(macros)
                    } else {
                        Ok(m.clone())
                    }) else {
                        return;
                    };
                    let mode = if run.local() { Mode::Once } else { mode };
                    if run.needs_review() {
                        return;
                    }
                    let mut steps = Vec::new();
                    for s in run.steps {
                        if let Step::TextInput(t) = s {
                            for c in t.text().encode_utf16() {
                                steps.extend([Step::Char(c, true), Step::Char(c, false)]);
                            }
                        } else {
                            steps.push(s)
                        }
                        if steps.len() > LIMIT * 2 {
                            return;
                        }
                    }
                    self.slots[i].task = Some(Task::new(steps, mode, now))
                }
            }
            Action::Text(t) => {
                let steps = t
                    .encode_utf16()
                    .flat_map(|n| [Step::Char(n, true), Step::Char(n, false)])
                    .collect();
                self.slots[i].task = Some(Task::new(steps, Mode::Once, now));
            }
        }
        self.tick(now);
        if i >= 7 {
            self.button(i, false, p, macros, now);
        }
    }
    pub fn tick(&mut self, now: u64) {
        for i in 0..N {
            for _ in 0..128 {
                let Some(t) = self.slots[i].task.as_mut() else {
                    break;
                };
                if t.when > now {
                    break;
                }
                if t.pos == t.steps.len() {
                    if t.remaining == 1 || t.steps.is_empty() {
                        self.cancel(i);
                        break;
                    }
                    if t.remaining > 1 {
                        t.remaining -= 1;
                    }
                    t.pos = 0;
                    t.when = now.max(t.started + 10);
                    t.started = t.when;
                    continue;
                }
                let step = t.steps[t.pos];
                t.pos += 1;
                if let Step::Delay(ms) = step {
                    t.when = now + ms as u64;
                } else {
                    self.emit(i, step);
                }
            }
        }
    }
}
pub fn encode(step: Step) -> Option<INPUT> {
    let mut a = INPUT::default();
    match step {
        Step::Delay(_)
        | Step::Run(_)
        | Step::Program(_)
        | Step::Loop(_)
        | Step::EndLoop
        | Step::Call(_) => return None,
        Step::Key(..) | Step::Media(..) | Step::Char(..) => {
            let mut k = KEYBDINPUT::default();
            let up = match step {
                Step::Key(n, down) => {
                    k.wScan = n & 255;
                    k.dwFlags = KEYEVENTF_SCANCODE
                        | if n & 0x100 != 0 {
                            KEYEVENTF_EXTENDEDKEY
                        } else {
                            0
                        };
                    !down
                }
                Step::Media(v, down) => {
                    k.wVk = v;
                    k.dwFlags = KEYEVENTF_EXTENDEDKEY;
                    !down
                }
                Step::Char(v, down) => {
                    k.wScan = v;
                    k.dwFlags = KEYEVENTF_UNICODE;
                    !down
                }
                _ => unreachable!(),
            };
            if up {
                k.dwFlags |= KEYEVENTF_KEYUP;
            }
            a.r#type = INPUT_KEYBOARD;
            a.Anonymous.ki = k;
        }
        _ => {
            let mut m = MOUSEINPUT::default();
            m.dwFlags = match step {
                Step::Mouse(1, true) => MOUSEEVENTF_LEFTDOWN,
                Step::Mouse(1, false) => MOUSEEVENTF_LEFTUP,
                Step::Mouse(2, true) => MOUSEEVENTF_RIGHTDOWN,
                Step::Mouse(2, false) => MOUSEEVENTF_RIGHTUP,
                Step::Mouse(3, true) => MOUSEEVENTF_MIDDLEDOWN,
                Step::Mouse(3, false) => MOUSEEVENTF_MIDDLEUP,
                Step::Mouse(b @ (4 | 5), d) => {
                    m.mouseData = (b - 3) as u32;
                    if d {
                        MOUSEEVENTF_XDOWN
                    } else {
                        MOUSEEVENTF_XUP
                    }
                }
                Step::Horizontal(n) => {
                    m.mouseData = n as i32 as u32;
                    MOUSEEVENTF_HWHEEL
                }
                Step::Wheel(n) => {
                    m.mouseData = n as i32 as u32;
                    MOUSEEVENTF_WHEEL
                }
                Step::Position(x, y, window) => unsafe {
                    use windows_sys::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};
                    let mut rect = RECT::default();
                    if window && GetWindowRect(GetForegroundWindow(), &mut rect) == 0 {
                        return None;
                    }
                    let scale = |v: i32, start: i32, dim: i32| {
                        (((v - start) as f64 * 65535. / (dim - 1).max(1) as f64).round() as i32)
                            .clamp(0, 65535)
                    };
                    m.dx = scale(
                        x + rect.left,
                        GetSystemMetrics(SM_XVIRTUALSCREEN),
                        GetSystemMetrics(SM_CXVIRTUALSCREEN),
                    );
                    m.dy = scale(
                        y + rect.top,
                        GetSystemMetrics(SM_YVIRTUALSCREEN),
                        GetSystemMetrics(SM_CYVIRTUALSCREEN),
                    );
                    MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK
                },
                Step::Move(x, y) => {
                    m.dx = x;
                    m.dy = y;
                    MOUSEEVENTF_MOVE
                }
                _ => return None,
            };
            a.r#type = INPUT_MOUSE;
            a.Anonymous.mi = m;
        }
    }
    Some(a)
}
pub fn send(steps: &[Step]) -> Result<()> {
    let batch: Vec<_> = steps.iter().filter_map(|s| encode(*s)).collect();
    if batch.is_empty() {
        return Ok(());
    }
    let n = unsafe {
        SendInput(
            batch.len() as u32,
            batch.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        )
    };
    if n != batch.len() as u32 {
        return Err(tr!(
            "Windows rejected input. Check the active app's permissions and restrictions.",
            "Windows отклонила ввод. Проверьте права и ограничения открытого приложения."
        )
        .into());
    }
    Ok(())
}
pub fn validate_engine() -> Result<String> {
    let mut b = Book::base();
    b.macros.push(Macro {
        name: "Test".into(),
        steps: vec![
            Step::Mouse(1, true),
            Step::Delay(10),
            Step::Mouse(1, false),
            Step::Delay(10),
        ],
    });
    b.profiles[0].binds[0][1] = Action::Macro("Test".into(), Mode::Hold);
    b.validate()?;
    let desktop = &b.profiles[b.current];
    let mut e = Engine::default();
    let mut packet = [0u8; 16];
    packet[0] = 4;
    packet[1] = 33;
    e.report(&packet, desktop, &b.macros, 0);
    for n in 1..=99 {
        e.tick(n);
    }
    packet[1] = 0;
    e.report(&packet, desktop, &b.macros, 100);
    if e.busy() || e.clicks != 5 || e.effects.len() != 10 {
        return Err(tr!("M2 test failed.", "Проверка M2 не пройдена.").into());
    }
    let mut k = 0;
    for (i, eff) in e.effects.drain(..).enumerate() {
        if let Effect::Send(step) = eff {
            let input =
                encode(step).ok_or(tr!("Could not encode click", "Не удалось собрать щелчок"))?;
            if input.r#type != INPUT_MOUSE
                || unsafe { input.Anonymous.mi.dwFlags }
                    != if i % 2 == 0 {
                        MOUSEEVENTF_LEFTDOWN
                    } else {
                        MOUSEEVENTF_LEFTUP
                    }
            {
                return Err(tr!("Mouse event mismatch.", "Не совпадает событие мыши.").into());
            }
            k += 1;
        }
    }
    Ok(format!("M2: {k} events in 100 ms"))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn single_dpi_ignores_stage_buttons_and_handles_equal_values() {
        let mut p = Profile::new("Тест".into());
        p.stages = [400, 800, 800, 2000, 3200];
        p.stage = 1;
        let mut e = Engine {
            stage: p.stage,
            dpi: p.dpi(),
            ..Engine::default()
        };
        for dir in [-1, 0, 1] {
            e.cycle_dpi(&p, dir);
            assert!(e.effects.is_empty());
            assert_eq!((e.stage, e.dpi), (1, 800));
        }
        p.toggle_stages();
        e.cycle_dpi(&p, 1);
        e.cycle_dpi(&p, 1);
        assert_eq!(
            e.effects,
            vec![Effect::Stage(2, 800, None), Effect::Stage(3, 2000, None)]
        );
        p.toggle_stages();
        e.cycle_dpi(&p, -1);
        assert_eq!((e.stage, e.dpi), (3, 2000));
    }
    #[test]
    fn stage_and_clutch_restore_both_axes() {
        let mut p = Profile::new("xy".into());
        p.stages_on = true;
        p.y_stages[3] = Some(2300);
        p.binds[0][1] = Action::Clutch(500);
        let mut e = Engine {
            stage: p.stage,
            dpi: p.dpi(),
            dpi_y: p.dpi_y(),
            ..Engine::default()
        };
        e.cycle_dpi(&p, 1);
        e.button(1, true, &p, &[], 1);
        e.button(1, false, &p, &[], 2);
        assert_eq!(
            e.effects,
            vec![
                Effect::Stage(3, 3200, Some(2300)),
                Effect::Dpi(500, 500),
                Effect::Dpi(3200, 2300)
            ]
        );
    }
    #[test]
    fn turbo_and_horizontal() {
        let mut p = Profile::new("Test".into());
        p.binds[0][1] = Action::Turbo(Box::new(Action::Mouse(1)), 10);
        let mut e = Engine::default();
        e.button(1, true, &p, &[], 0);
        for t in 1..=201 {
            e.tick(t);
        }
        assert_eq!(e.clicks, 3);
        e.button(1, false, &p, &[], 202);
        assert!(!e.busy());
        assert_eq!(e.effects.last(), Some(&Effect::Send(Step::Mouse(1, false))));
        for n in [-120, 120] {
            let v = unsafe { encode(Step::Horizontal(n)).unwrap().Anonymous.mi };
            assert_eq!(v.dwFlags, MOUSEEVENTF_HWHEEL);
            assert_eq!(v.mouseData as i32, n as i32);
        }
    }
    #[test]
    fn hold_to_adjust() {
        let mut p = Profile::new("Test".into());
        p.binds[0][0] = Action::DpiWheel;
        let mut e = Engine {
            dpi: 2000,
            ..Engine::default()
        };
        e.button(0, true, &p, &[], 1);
        e.adjust_wheel(40);
        e.adjust_wheel(80);
        assert_eq!(e.dpi, 2100);
        e.adjust_wheel(-240);
        assert_eq!(e.dpi, 1900);
        e.button(0, false, &p, &[], 2);
        e.adjust_wheel(120);
        assert_eq!(e.dpi, 1900);
        assert!(!e.adjusting());
    }
    #[test]
    fn full_macros() {
        println!("{}", validate_engine().unwrap())
    }
    #[test]
    fn snapshot_hold_release_and_modifier() {
        let b = Book::fixture();
        let p = &b.profiles[b.current];
        let mut e = Engine::default();
        e.top(3, p, &b.macros, 1);
        assert!(e.shift());
        assert_eq!(e.clicks, 0);
        e.top(0, p, &b.macros, 3);
        assert!(!e.shift());
        e.top(2, p, &b.macros, 4);
        e.top(2, p, &b.macros, 5);
        assert_eq!(e.clicks, 1);
        e.top(3, p, &b.macros, 6);
        e.top(1, p, &b.macros, 7);
        assert!(e.shift());
        assert!(!e.running(1));
        assert_eq!(
            e.effects,
            vec![
                Effect::Send(Step::Mouse(1, true)),
                Effect::Send(Step::Mouse(1, false))
            ]
        );
        e.top(0, p, &b.macros, 8);
        assert!(!e.busy());
    }
    #[test]
    fn toggle_hypershift() {
        let b = Book::fixture();
        let p = b.profiles.iter().find(|p| p.name == "Example 3").unwrap();
        let mut e = Engine::default();
        e.top(3, p, &b.macros, 0);
        e.top(1, p, &b.macros, 1);
        e.tick(10);
        e.tick(20);
        assert_eq!(e.clicks, 2);
        e.top(3, p, &b.macros, 22);
        assert!(!e.running(1));
        e.stop();
        assert!(!e.busy());
    }
    #[test]
    fn counted_and_cancel() {
        let b = Book::fixture();
        let mut p = b.profiles[b.current].clone();
        p.binds[0][1] = Action::Macro("Click".into(), Mode::Count(3));
        let mut e = Engine::default();
        e.top(2, &p, &b.macros, 0);
        e.top(0, &p, &b.macros, 1);
        for i in 1..1000 {
            e.tick(i);
        }
        assert_eq!(e.clicks, 3);
        assert!(!e.busy());
        e.top(2, &p, &b.macros, 1500);
        e.stop();
        assert_eq!(e.effects.last(), Some(&Effect::Send(Step::Mouse(1, false))));
    }
    #[test]
    fn direct_and_extended() {
        let b = Book::fixture();
        let mut p = b.profiles[b.current].clone();
        p.binds[0][1] = Action::Keys(vec![29, 46]);
        let mut e = Engine::default();
        e.top(2, &p, &b.macros, 0);
        e.stop();
        assert_eq!(
            e.effects,
            [(29, true), (46, true), (46, false), (29, false)]
                .map(|(n, d)| Effect::Send(Step::Key(n, d)))
        );
        let k = encode(Step::Key(0x14d, false)).unwrap();
        unsafe {
            assert_eq!(k.Anonymous.ki.wScan, 0x4d);
            assert_eq!(
                k.Anonymous.ki.dwFlags,
                KEYEVENTF_SCANCODE | KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP
            )
        }
    }
}

#[test]
fn nested_playback() {
    let mut b = Book::fixture();
    let mut e = Engine::default();
    let a = Macro {
        name: "Sub".into(),
        steps: vec![Step::Key(33, true), Step::Delay(10), Step::Key(33, false)],
    };
    let m = Macro {
        name: "Outer".into(),
        steps: vec![
            Step::Loop(2),
            Step::Call(Symbol::new("Sub")),
            Step::EndLoop,
            Step::Run(Symbol::new("echo Pulse")),
        ],
    };
    let p = &mut b.profiles[0];
    p.binds[0][1] = Action::Macro(m.name.clone(), Mode::Once);
    e.button(1, true, p, &[a, m], 0);
    e.tick(10);
    e.tick(20);
    assert_eq!(
        e.effects,
        vec![
            Effect::Send(Step::Key(33, true)),
            Effect::Send(Step::Key(33, false)),
            Effect::Send(Step::Key(33, true)),
            Effect::Send(Step::Key(33, false)),
            Effect::Send(Step::Run(Symbol::new("echo Pulse")))
        ]
    );
}
