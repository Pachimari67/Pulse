use std::{
    ptr::{null, null_mut},
    sync::Mutex,
    thread,
    time::Duration,
};
use windows_sys::{
    core::GUID,
    Win32::{
        Devices::{DeviceAndDriverInstallation::*, HumanInterfaceDevice::*},
        Foundation::*,
        Storage::FileSystem::*,
        System::{Threading::*, IO::*},
    },
};

type Res<T> = Result<T, String>;
static TRANSACTION: Mutex<()> = Mutex::new(());
const USB: &str = "vid_1532&pid_009c";
const MOUSE: &str = "vid_1532&pid_009c&mi_00";
const BUTTONS: &str = "vid_1532&pid_009c&mi_01&col05";
fn no_receiver() -> &'static str {
    tr!(
        "DeathAdder V2 X receiver not found. Connect it and select 2.4 GHz.",
        "Приёмник DeathAdder V2 X не найден. Подключите его и выберите 2,4 ГГц."
    )
}
fn no_reply() -> &'static str {
    tr!(
        "Mouse did not respond. Move it and check the battery.",
        "Мышь не ответила. Подвигайте её и проверьте батарейку."
    )
}
fn busy() -> &'static str {
    tr!(
        "Mouse is in Synapse mode. Exit Synapse from the tray and retry.",
        "Мышь в режиме Synapse. Закройте Synapse в трее и повторите."
    )
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Status {
    pub dpi: u16,
    pub dpi_y: u16,
    pub rate: u16,
    pub battery: Option<u8>,
    pub idle: u16,
    pub low: u8,
    pub mode: u8,
}
fn paths() -> Res<(Vec<u16>, Vec<u16>)> {
    unsafe {
        let mut guid = GUID::default();
        HidD_GetHidGuid(&mut guid);
        let mut n = 0;
        if CM_Get_Device_Interface_List_SizeW(&mut n, &guid, null(), 0) != CR_SUCCESS || n == 0 {
            return Err(no_receiver().into());
        }
        let mut buf = vec![0u16; n as usize];
        if CM_Get_Device_Interface_ListW(&guid, null(), buf.as_mut_ptr(), n, 0) != CR_SUCCESS {
            return Err(no_receiver().into());
        }
        let mut ctl = vec![];
        let mut input = vec![];
        for name in buf.split(|&x| x == 0).filter(|s| !s.is_empty()) {
            let lower = String::from_utf16_lossy(name).to_ascii_lowercase();
            if !lower.starts_with(r"\\?\hid#") || !lower.contains(USB) {
                continue;
            }
            let path = || name.iter().copied().chain([0]).collect::<Vec<_>>();
            match lower.split('#').nth(1) {
                Some(MOUSE) => ctl.push(path()),
                Some(BUTTONS) => input.push(path()),
                _ => {}
            }
        }
        if ctl.len() > 1 || input.len() > 1 {
            return Err(tr!(
                "Multiple matching receivers detected. Leave one connected.",
                "Подключено несколько одинаковых приёмников. Оставьте один."
            )
            .into());
        }
        Ok((
            ctl.pop().ok_or(no_receiver())?,
            input.pop().ok_or(tr!(
                "M1 and M2 button interface unavailable.",
                "Интерфейс кнопок M1 и M2 недоступен."
            ))?,
        ))
    }
}
pub struct Handle(pub HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
impl Handle {
    fn open(path: &[u16], read: bool) -> Res<Self> {
        unsafe {
            let h = CreateFileW(
                path.as_ptr(),
                if read { GENERIC_READ } else { 0 },
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                if read { FILE_FLAG_OVERLAPPED } else { 0 },
                null_mut(),
            );
            if h == INVALID_HANDLE_VALUE {
                return Err(tr_format!(
                    "Cannot open receiver. Windows code {}",
                    "Не удалось открыть приёмник. Код Windows {}",
                    GetLastError()
                ));
            }
            Ok(Self(h))
        }
    }
}
fn sum(a: &[u8]) -> u8 {
    a.iter().fold(0, |x, b| x ^ b)
}
fn request(group: u8, cmd: u8, len: usize, params: &[u8]) -> [u8; 91] {
    assert!(len <= 80 && params.len() <= len);
    let mut buf = [0u8; 91];
    buf[2] = if (group, cmd) == (2, 0x0c) {
        0x10
    } else {
        0x1f
    };
    buf[6..9].copy_from_slice(&[len as u8, group, cmd]);
    buf[9..9 + params.len()].copy_from_slice(params);
    buf[89] = sum(&buf[3..89]);
    buf
}
fn decode(buf: &[u8; 91], group: u8, cmd: u8, expected: usize) -> Res<[u8; 80]> {
    if buf[0] != 0
        || buf[2]
            != if (group, cmd) == (2, 0x0c) {
                0x10
            } else {
                0x1f
            }
        || buf[7] != group
        || buf[8] != cmd
        || buf[89] != sum(&buf[3..89])
    {
        return Err(tr!(
            "Receiver response changed. Exit Synapse and retry.",
            "Ответ приёмника изменился. Закройте Synapse и повторите."
        )
        .into());
    }
    match buf[1] {
        2 if buf[6] as usize >= expected && buf[6] <= 80 => Ok(buf[9..89].try_into().unwrap()),
        1 => Err(tr!(
            "Mouse is busy. Try again.",
            "Мышь занята. Повторите попытку."
        )
        .into()),
        4 => Err(no_reply().into()),
        _ => Err(tr_format!(
            "Mouse rejected command {group:02X}/{cmd:02X} ({:02X}).",
            "Мышь отклонила команду {group:02X}/{cmd:02X} ({:02X}).",
            buf[1]
        )),
    }
}
pub struct Control {
    h: Handle,
    buttons: Vec<u16>,
    restore: bool,
    live_write: bool,
}
impl Control {
    pub fn open() -> Res<Self> {
        let (ctl, buttons) = paths()?;
        let h = Handle::open(&ctl, false)?;
        unsafe {
            let mut pre = 0isize;
            if !HidD_GetPreparsedData(h.0, &mut pre) {
                return Err(no_receiver().into());
            }
            let mut caps = HIDP_CAPS::default();
            let result = HidP_GetCaps(pre, &mut caps);
            HidD_FreePreparsedData(pre);
            if result < 0
                || caps.UsagePage != 1
                || caps.Usage != 2
                || caps.FeatureReportByteLength != 91
            {
                return Err(
                    tr!("Unknown receiver format.", "Неизвестный формат приёмника.").into(),
                );
            }
        }
        Ok(Self {
            h,
            buttons,
            restore: false,
            live_write: false,
        })
    }
    pub(super) fn open_for_capture() -> Res<Self> {
        let mut control = Self::open()?;
        control.live_write = true;
        Ok(control)
    }
    fn call(&self, group: u8, cmd: u8, len: usize, data: &[u8]) -> Res<[u8; 80]> {
        if !matches!(
            (group, cmd),
            (0, 0x81 | 0x84 | 0x04 | 0x85 | 0x05)
                | (4, 0x85 | 0x05 | 0x86 | 0x06)
                | (2, 0x8c | 0x0c)
                | (11, 0x85)
                | (5, 0x80 | 0x81)
                | (7, 0x80 | 0x83 | 0x03 | 0x81 | 0x01)
        ) {
            return Err(tr!("Unknown command.", "Неизвестная команда.").into());
        }
        // The receiver has one command/response slot. Keep a background
        // wireless status read separate from a user-requested settings change.
        let _slot = TRANSACTION.lock().map_err(|_| no_reply())?;
        let packet = request(group, cmd, len, data);
        unsafe {
            if !HidD_SetFeature(self.h.0, packet.as_ptr().cast(), 91) {
                return Err(no_reply().into());
            }
            for attempt in 0..4 {
                thread::sleep(Duration::from_millis(if attempt == 0 { 24 } else { 34 }));
                let mut buf = [0u8; 91];
                if !HidD_GetFeature(self.h.0, buf.as_mut_ptr().cast(), 91) {
                    return Err(no_reply().into());
                }
                if attempt < 3 && (buf[1] == 1 || buf[7] != group || buf[8] != cmd) {
                    continue;
                }
                return decode(&buf, group, cmd, if cmd & 128 != 0 { len } else { 0 });
            }
        }
        Err(no_reply().into())
    }
    pub fn mode(&self) -> Res<u8> {
        Ok(self.call(0, 0x84, 2, &[])?[0])
    }
    fn change_mode(&self, n: u8) -> Res<()> {
        let sent = self.call(0, 4, 2, &[n, 0]);
        if self.mode()? == n {
            Ok(())
        } else {
            sent?;
            Err(no_reply().into())
        }
    }
    #[cfg(test)]
    pub fn dpi(&self) -> Res<u16> {
        Ok(self.axes()?.0)
    }
    pub fn axes(&self) -> Res<(u16, u16)> {
        let a = self.call(4, 0x85, 7, &[0])?;
        let v = u16::from_be_bytes([a[1], a[2]]);
        let y = u16::from_be_bytes([a[3], a[4]]);
        if !(100..=14000).contains(&v) || !(100..=14000).contains(&y) {
            return Err(no_reply().into());
        }
        Ok((v, y))
    }
    pub fn rate(&self) -> Res<u16> {
        match self.call(0, 0x85, 1, &[])?[0] {
            1 => Ok(1000),
            2 => Ok(500),
            8 => Ok(125),
            _ => Err(no_reply().into()),
        }
    }
    pub fn idle(&self) -> Res<u16> {
        let a = self.call(7, 0x83, 2, &[])?;
        Ok(u16::from_be_bytes([a[0], a[1]]))
    }
    pub fn low(&self) -> Res<u8> {
        Ok(((self.call(7, 0x81, 1, &[])?[0] as u16 * 100 + 127) / 255) as u8)
    }
    pub fn battery(&self) -> Res<u8> {
        Ok((self.call(7, 0x80, 2, &[])?[1] as u16 * 100 / 255) as u8)
    }
    pub fn status(&self) -> Res<Status> {
        let mode = self.mode()?;
        let (dpi, dpi_y) = self.axes()?;
        let rate = self.rate()?;
        Ok(Status {
            mode,
            dpi,
            dpi_y,
            rate,
            battery: self.battery().ok(),
            idle: self.idle().unwrap_or(0),
            low: self.low().unwrap_or(0),
        })
    }
    fn can_edit(&self) -> Res<()> {
        let mode = self.mode()?;
        let allowed = if self.live_write {
            mode == 3
        } else {
            mode == 0 || (mode == 3 && self.restore)
        };
        if !allowed {
            return Err(busy().into());
        }
        Ok(())
    }
    #[cfg(test)]
    pub fn set_dpi(&self, v: u16) -> Res<()> {
        self.set_axes(v, v)
    }
    pub fn set_axes(&self, v: u16, y: u16) -> Res<()> {
        if !(100..=14000).contains(&v)
            || !v.is_multiple_of(100)
            || !(100..=14000).contains(&y)
            || !y.is_multiple_of(100)
        {
            return Err(tr!(
                "Choose 100–14,000 DPI in steps of 100.",
                "Выберите от 100 до 14 000 DPI с шагом 100."
            )
            .into());
        }
        self.can_edit()?;
        let [a, b] = v.to_be_bytes();
        let [c, d] = y.to_be_bytes();
        self.call(4, 5, 7, &[0, a, b, c, d, 0, 0])?;
        if self.axes()? != (v, y) {
            return Err(tr!(
                "Mouse did not confirm DPI.",
                "Мышь не подтвердила значение DPI."
            )
            .into());
        }
        Ok(())
    }
    pub fn set_rate(&self, v: u16) -> Res<()> {
        let code = match v {
            1000 => 1,
            500 => 2,
            125 => 8,
            _ => {
                return Err(tr!(
                    "Choose 125, 500 or 1000 Hz.",
                    "Выберите 125, 500 или 1000 Гц."
                )
                .into())
            }
        };
        self.can_edit()?;
        self.call(0, 5, 1, &[code])?;
        if self.rate()? != v {
            return Err(tr!(
                "Mouse did not confirm polling rate.",
                "Мышь не подтвердила частоту опроса."
            )
            .into());
        }
        Ok(())
    }
    pub fn set_power(&self, seconds: u16, percent: u8) -> Res<()> {
        if !(60..=900).contains(&seconds)
            || !seconds.is_multiple_of(60)
            || !(5..=50).contains(&percent)
        {
            return Err(tr!("Check power settings.", "Проверьте параметры питания.").into());
        }
        self.can_edit()?;
        if self.idle()? != seconds {
            self.call(7, 3, 2, &seconds.to_be_bytes())?;
            if self.idle()? != seconds {
                return Err(tr!(
                    "Mouse did not confirm sleep timer.",
                    "Мышь не подтвердила таймер сна."
                )
                .into());
            }
        }
        if self.low()? != percent {
            let val = ((percent as u16 * 255 + 50) / 100) as u8;
            self.call(7, 1, 1, &[val])?;
            if self.low()? != percent {
                return Err(tr!(
                    "Mouse did not confirm battery threshold.",
                    "Мышь не подтвердила порог заряда."
                )
                .into());
            }
        }
        Ok(())
    }
    pub fn pending_release(&self) -> Option<Vec<u16>> {
        self.restore.then(|| self.buttons.clone())
    }
    pub fn same_receiver(&self, buttons: &[u16]) -> bool {
        self.buttons == buttons
    }
    pub fn resume_owned(&mut self, buttons: &[u16]) -> Res<()> {
        // The previous Control could not release this same receiver while it
        // slept. Re-open the input interface, without writing any new mode.
        if !self.same_receiver(buttons) || self.mode()? != 3 {
            return Err(busy().into());
        }
        self.restore = true;
        Ok(())
    }
    pub fn capture(&mut self) -> Res<Box<Reader>> {
        let mode = self.mode()?;
        if mode == 3 && self.restore {
            return Reader::start(&self.buttons);
        }
        if mode != 0 {
            return Err(busy().into());
        }
        let reader = Reader::start(&self.buttons)?;
        self.restore = true;
        if let Err(e) = self.change_mode(3) {
            let _ = self.release();
            return Err(e);
        }
        Ok(reader)
    }
    pub fn release(&mut self) -> Res<()> {
        if self.restore {
            self.change_mode(0)?;
            self.restore = false;
        }
        Ok(())
    }
    pub fn normal_mode(&mut self) -> Res<()> {
        if self.mode()? == 3 {
            self.change_mode(0)?;
        }
        self.restore = false;
        Ok(())
    }
}
impl Drop for Control {
    fn drop(&mut self) {
        let _ = self.release();
    }
}
pub fn button_mask(packet: &[u8]) -> Option<u8> {
    if packet.len() != 16 || packet[0] != 4 {
        return None;
    }
    // 0x04 is a snapshot of all held Razer keys, not a make/break pair.
    Some((packet[1..].contains(&0x20) as u8) | ((packet[1..].contains(&0x21) as u8) << 1))
}
pub struct Reader {
    input: Handle,
    event: Handle,
    ov: OVERLAPPED,
    packet: [u8; 16],
    pending: bool,
}
impl Reader {
    fn start(path: &[u16]) -> Res<Box<Self>> {
        unsafe {
            let input = Handle::open(path, true)?;
            let event = Handle(CreateEventW(null(), 1, 0, null()));
            if event.0.is_null() {
                return Err(tr!(
                    "Could not create button queue.",
                    "Не удалось создать очередь кнопок."
                )
                .into());
            }
            let mut reader = Box::new(Self {
                input,
                event,
                ov: OVERLAPPED::default(),
                packet: [0; 16],
                pending: false,
            });
            HidD_FlushQueue(reader.input.0);
            reader.schedule()?;
            Ok(reader)
        }
    }
    pub fn signal(&self) -> HANDLE {
        self.event.0
    }
    fn schedule(&mut self) -> Res<()> {
        unsafe {
            ResetEvent(self.event.0);
            self.ov = OVERLAPPED {
                hEvent: self.event.0,
                ..OVERLAPPED::default()
            };
            if ReadFile(
                self.input.0,
                self.packet.as_mut_ptr(),
                16,
                null_mut(),
                &mut self.ov,
            ) == 0
            {
                if GetLastError() != ERROR_IO_PENDING {
                    return Err(no_reply().into());
                }
            } else {
                SetEvent(self.event.0);
            }
            self.pending = true;
            Ok(())
        }
    }
    pub fn take(&mut self) -> Res<Option<u8>> {
        let mut size = 0;
        if unsafe { GetOverlappedResult(self.input.0, &self.ov, &mut size, 0) } == 0 {
            return Err(tr!(
                "Lost connection to M1 and M2. Check your receiver.",
                "Связь с M1 и M2 потеряна. Проверьте приёмник."
            )
            .into());
        }
        self.pending = false;
        let result = button_mask(&self.packet[..(size as usize).min(16)]);
        self.schedule()?;
        Ok(result)
    }
}
impl Drop for Reader {
    fn drop(&mut self) {
        unsafe {
            if self.pending {
                CancelIoEx(self.input.0, &self.ov);
                let mut n = 0;
                GetOverlappedResult(self.input.0, &self.ov, &mut n, 1);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshot_both_buttons() {
        let mut r = [0; 16];
        r[0] = 4;
        assert_eq!(button_mask(&r), Some(0));
        r[1] = 33;
        assert_eq!(button_mask(&r), Some(2));
        r[6] = 32;
        assert_eq!(button_mask(&r), Some(3));
        r[1] = 0;
        assert_eq!(button_mask(&r), Some(1));
        r[0] = 5;
        assert_eq!(button_mask(&r), None);
        assert_eq!(button_mask(&r[..3]), None);
    }
    #[test]
    fn real_packet() {
        let mut b = request(4, 0x85, 7, &[0, 7, 208, 7, 208]);
        b[1] = 2;
        assert_eq!(decode(&b, 4, 0x85, 7).unwrap()[1], 7);
        b[10] ^= 1;
        assert!(decode(&b, 4, 0x85, 7).is_err());
    }
}

#[test]
#[ignore]
fn read_only_axes_and_stages() {
    let c = Control::open().unwrap();
    eprintln!("axes {:?}", &c.call(4, 0x85, 7, &[0]).unwrap()[..7]);
    let st = c.call(4, 0x86, 38, &[1]).unwrap();
    eprintln!("levels {:?}", &st[..38]);
    for id in [1, 2, 3, 4, 5, 9, 10, 11, 12] {
        eprintln!(
            "{id} {:?}",
            c.call(2, 0x8c, 10, &[1, id, 0])
                .map(|raw| raw[..10].to_vec())
        );
    }
    eprintln!(
        "sensor {:?}",
        c.call(11, 0x85, 5, &[]).map(|raw| raw[..10].to_vec())
    );
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MemoryLevels {
    active: u8,
    stages: Vec<(u16, u16)>,
}
impl MemoryLevels {
    fn from_profile(p: &crate::model::Profile) -> Self {
        let (start, count, active) = if p.multi_dpi() {
            (0, p.count, p.stage + 1)
        } else {
            (p.stage, 1, 1)
        };
        Self {
            active: active as u8,
            stages: (start..start + count)
                .map(|i| (p.stages[i], p.y_stages[i].unwrap_or(p.stages[i])))
                .collect(),
        }
    }
    fn bytes(&self) -> [u8; 38] {
        let mut out = [0u8; 38];
        out[..3].copy_from_slice(&[1, self.active, self.stages.len() as u8]);
        for (i, &(x, y)) in self.stages.iter().enumerate() {
            let n = 3 + i * 7;
            out[n] = i as u8;
            out[n + 1..n + 3].copy_from_slice(&x.to_be_bytes());
            out[n + 3..n + 5].copy_from_slice(&y.to_be_bytes());
        }
        out
    }
    fn parse(a: &[u8]) -> Res<Self> {
        let err = tr!(
            "Mouse returned invalid DPI stages.",
            "Мышь не вернула корректные уровни DPI."
        );
        if a.len() < 38 || a[0] != 1 || !(1..=5).contains(&a[2]) || !(1..=a[2]).contains(&a[1]) {
            return Err(err.into());
        }
        let mut stages = vec![];
        for r in a[3..38].as_chunks::<7>().0.iter().take(a[2] as usize) {
            let (x, y) = (
                u16::from_be_bytes([r[1], r[2]]),
                u16::from_be_bytes([r[3], r[4]]),
            );
            if !(100..=14000).contains(&x) || !(100..=14000).contains(&y) {
                return Err(err.into());
            }
            stages.push((x, y));
        }
        Ok(Self {
            active: a[1],
            stages,
        })
    }
}
pub const LEVELS: u8 = 1 << 5;
pub const ALL_SETTINGS: u8 = LEVELS | 31;
pub fn memory_changes(
    old: &crate::model::Profile,
    new: &crate::model::Profile,
    switched: bool,
) -> u8 {
    if switched {
        return ALL_SETTINGS;
    }
    let mut mask = if MemoryLevels::from_profile(old) != MemoryLevels::from_profile(new) {
        LEVELS
    } else {
        0
    };
    for (i, id) in [11, 12, 4, 5, 3].into_iter().enumerate() {
        if old.binds[0][i] != new.binds[0][i] && basic_binding(id, &new.binds[0][i]).is_some() {
            mask |= 1 << i;
        }
    }
    mask
}
fn basic_binding(id: u8, action: &crate::model::Action) -> Option<[u8; 10]> {
    use crate::model::Action::*;
    if !matches!(id, 3..=5 | 11 | 12) {
        return None;
    }
    if let Keys(keys) = action {
        let (&key, mods) = keys.split_last()?;
        let mut mask = 0u8;
        for k in mods {
            let bit = [29u16, 42, 56, 347, 285, 54, 312, 348]
                .iter()
                .position(|v| v == k)?;
            mask |= 1 << bit;
        }
        let code = match key {
            2..=11 => key as u8 + 28,
            59..=68 => key as u8 - 1,
            87 | 88 => key as u8 - 19,
            28 => 40,
            1 => 41,
            14 => 42,
            15 => 43,
            57 => 44,
            79..=81 => key as u8 + 10,
            75..=77 => key as u8 + 17,
            71..=73 => key as u8 + 24,
            82 => 98,
            328 => 82,
            336 => 81,
            331 => 80,
            333 => 79,
            _ => {
                4 + [
                    30u16, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31,
                    20, 22, 47, 17, 45, 21, 44,
                ]
                .iter()
                .position(|k| *k == key)? as u8
            }
        };
        return Some([1, id, 0, 2, 2, mask, code, 0, 0, 0]);
    }
    let (kind, value) = match action {
        Default if id >= 11 => (6, id - 10),
        Default => (1, id),
        Mouse(k @ 1..=5) => (1, *k),
        Double => (11, 1),
        Scroll(120) => (1, 9),
        Scroll(-120) => (1, 10),
        Dpi(1) => (6, 1),
        Dpi(-1) => (6, 2),
        Shift => (12, 1),
        _ => return None,
    };
    Some([1, id, 0, kind, 1, value, 0, 0, 0, 0])
}
impl Control {
    fn levels(&self) -> Res<MemoryLevels> {
        MemoryLevels::parse(&self.call(4, 0x86, 38, &[1])?)
    }
    fn write_levels(&self, v: &MemoryLevels) -> Res<()> {
        self.can_edit()?;
        self.call(4, 6, 38, &v.bytes())?;
        if self.levels()? != *v {
            return Err(tr!(
                "Mouse did not confirm DPI stages.",
                "Мышь не подтвердила уровни DPI."
            )
            .into());
        }
        Ok(())
    }
    fn binding(&self, id: u8) -> Res<[u8; 10]> {
        let a = self.call(2, 0x8c, 10, &[1, id, 0])?;
        if a[..3] != [1, id, 0] || a[4] > 5 {
            return Err(tr!(
                "Unexpected button layer in mouse memory.",
                "Другой слой кнопки в памяти мыши."
            )
            .into());
        }
        Ok(a[..10].try_into().unwrap())
    }
    fn write_binding(&self, a: &[u8; 10]) -> Res<()> {
        if !matches!(a[1], 3..=5 | 11 | 12) || a[0] != 1 || a[2] != 0 {
            return Err(tr!("Invalid button.", "Неверная кнопка.").into());
        }
        self.can_edit()?;
        self.call(2, 12, 10, a)?;
        if self.binding(a[1])? != *a {
            return Err(tr!(
                "Mouse did not confirm assignment.",
                "Мышь не подтвердила назначение."
            )
            .into());
        }
        Ok(())
    }
    pub fn save_onboard(&self, p: &crate::model::Profile, mask: u8) -> Res<()> {
        self.can_edit()?;
        let old = self.levels()?;
        let new = if mask & LEVELS != 0 {
            MemoryLevels::from_profile(p)
        } else {
            old.clone()
        };
        let mut changes = vec![];
        if mask & 31 != 0 {
            for (i, id) in [11, 12, 4, 5, 3].into_iter().enumerate() {
                if mask & (1 << i) == 0 {
                    continue;
                }
                let Some(next) = basic_binding(id, &p.binds[0][i]) else {
                    continue;
                };
                let raw = self.call(2, 0x8c, 10, &[1, id, 0])?;
                if raw[..3] != [1, id, 0] || raw[4] > 5 {
                    continue;
                }
                let prev: [u8; 10] = raw[..10].try_into().unwrap();
                if prev != next {
                    changes.push((prev, next));
                }
            }
        }
        if changes.is_empty() && old == new {
            return Ok(());
        }
        let backup = serde_json::json!({"active":old.active,"stages":old.stages,"buttons":changes.iter().map(|c|c.0).collect::<Vec<_>>()});
        crate::model::write_json(&backup, std::path::Path::new("mouse-before-save.json"))?;
        let mut attempted = 0;
        let result = (|| -> Res<()> {
            if old != new {
                self.write_levels(&new)?;
            }
            for (_, after) in &changes {
                attempted += 1;
                self.write_binding(after)?;
            }
            Ok(())
        })();
        if let Err(err) = result {
            let mut restored = true;
            for (before, _) in changes[..attempted].iter().rev() {
                restored &= self.write_binding(before).is_ok();
            }
            if old != new {
                restored &= self.write_levels(&old).is_ok();
            }
            return Err(if restored {
                tr_format!(
                    "{err} Previous values restored.",
                    "{err} Возвращены прежние значения."
                )
            } else {
                tr!(
                    "Write failed. Check mouse memory. Backup in mouse-before-save.json.",
                    "Сбой записи. Проверьте память мыши. Копия в mouse-before-save.json."
                )
                .into()
            });
        }
        Ok(())
    }
}
#[test]
fn memory_roundtrip() {
    let mut p = crate::model::Profile::new("X".into());
    p.stage = 2;
    p.count = 5;
    p.stages_on = true;
    p.y_stages[2] = Some(700);
    for multi in [false, true] {
        p.stages_on = multi;
        let levels = MemoryLevels::from_profile(&p);
        assert_eq!(levels.stages[levels.active as usize - 1], (1600, 700));
        assert_eq!(MemoryLevels::parse(&levels.bytes()).unwrap(), levels);
    }
    assert!(MemoryLevels::parse(&[0; 38]).is_err());
    use crate::model::Action;
    assert_eq!(
        basic_binding(4, &Action::Mouse(5)).unwrap(),
        [1, 4, 0, 1, 1, 5, 0, 0, 0, 0]
    );
    assert_eq!(
        basic_binding(4, &Action::Keys(vec![29, 48])).unwrap(),
        [1, 4, 0, 2, 2, 1, 5, 0, 0, 0]
    );
    assert_eq!(basic_binding(5, &Action::Keys(vec![72])).unwrap()[6], 96);
    assert!(basic_binding(1, &Action::Off).is_none());
    assert!(basic_binding(5, &Action::Launch("test".into())).is_none());
}

#[test]
#[ignore = "Temporary DPI readback on the connected receiver"]
fn check_temporary_y() {
    let c = Control::open_for_capture().unwrap();
    assert_eq!(c.mode().unwrap(), 3);
    let original = c.axes().unwrap();
    assert!(original.0.is_multiple_of(100) && original.1.is_multiple_of(100));
    let before = c.levels().unwrap();
    let y = if original.1 < 14000 {
        original.1 + 100
    } else {
        original.1 - 100
    };
    let applied = c.set_axes(original.0, y).and_then(|_| c.axes());
    for _ in 0..3 {
        if c.axes() == Ok(original) || c.set_axes(original.0, original.1).is_ok() {
            break;
        }
    }
    let after = c.axes().unwrap();
    eprintln!("Before {original:?}, applied {applied:?}, after {after:?}");
    assert_eq!(original, after);
    assert_eq!(c.levels().unwrap(), before);
    assert_eq!(applied, Ok((original.0, y)));
}

#[test]
#[ignore = "Explicit receiver test, reapply only the existing DPI and unmodified default back button"]
fn check_same_onboard() {
    let c = Control::open_for_capture().unwrap();
    let before = c.axes().unwrap();
    let levels = c.levels().unwrap();
    let btn = c.binding(4).unwrap();
    assert_eq!(btn, [1, 4, 0, 1, 1, 4, 0, 0, 0, 0]);
    assert_eq!(levels.stages.as_slice(), &[before]);
    assert_eq!(levels.active, 1);
    assert_eq!(c.mode().unwrap(), 3);
    let backup = serde_json::json!({"stages":levels.stages,"active":levels.active,"button":btn});
    let path = std::path::PathBuf::from(std::env::var_os("PULSE_TEST_MEMORY_BACKUP").unwrap());
    assert!(!path.exists());
    crate::model::write_json(&backup, &path).unwrap();
    let l = c.write_levels(&levels);
    let b = c.write_binding(&btn);
    eprintln!("Reapplied identical levels {l:?}, M4 {b:?}");
    assert_eq!(c.axes().unwrap(), before);
    assert_eq!(c.levels().unwrap(), levels);
    assert_eq!(c.binding(4).unwrap(), btn);
    l.unwrap();
    b.unwrap();
}

#[test]
fn automatic_changes_are_scoped() {
    use crate::model::{Action, Mode, Profile};
    let a = Profile::new("A".into());
    let mut b = a.clone();
    b.name = "B".into();
    b.binds[1][2] = Action::Mouse(5);
    b.binds[0][1] = Action::Macro("Test".into(), Mode::Hold);
    assert_eq!(memory_changes(&a, &b, false), 0);
    b.y_stages[b.stage] = Some(700);
    assert_eq!(memory_changes(&a, &b, false), LEVELS);
    b.binds[0][2] = Action::Mouse(5);
    assert_eq!(memory_changes(&a, &b, false), LEVELS | 4);
    assert_eq!(memory_changes(&a, &b, true), ALL_SETTINGS);
}
