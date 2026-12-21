use crate::platform::wide;
use std::{collections::HashMap, ptr::null_mut};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*};
pub const WIDTH: i32 = 1120;
pub const HEIGHT: i32 = 724;
pub type Col = u32;
// Roles for the dark Windows surface. The green signal marks a live selection.
pub const BG: Col = 0x101010;
pub const HEADER: Col = 0x080808;
pub const PANEL: Col = 0x222222;
pub const RAISED: Col = 0x303030;
pub const EDGE: Col = 0x494949;
pub const RIM: Col = 0x303030;
pub const TEXT: Col = 0xf5f5f5;
pub const MUTED: Col = 0xbdbdbd;
pub const DIM: Col = 0xa0a0a0;
pub const GREEN: Col = 0x44d62c;
pub const DEEP: Col = 0x1b3815;
pub const INK: Col = 0x091108;
pub const WARN: Col = 0xffc67c;
pub const RED: Col = 0xff938e;
pub const BLUE: Col = 0x9ecbff;
pub const CONTROL_RADIUS: i32 = 3;
#[derive(Debug, Copy, Clone, Default, PartialEq, Eq)]
pub struct R(pub i32, pub i32, pub i32, pub i32);
impl R {
    pub fn hit(self, x: i32, y: i32) -> bool {
        x >= self.0 && y >= self.1 && x < self.0 + self.2 && y < self.1 + self.3
    }
    pub fn native(self, sc: f64) -> RECT {
        let f = |v: i32| (v as f64 * sc).round() as i32;
        RECT {
            left: f(self.0),
            top: f(self.1),
            right: f(self.0 + self.2),
            bottom: f(self.1 + self.3),
        }
    }
}
pub fn rgb(c: Col) -> u32 {
    ((c & 255) << 16) | (c & 0xff00) | ((c >> 16) & 255)
}
pub fn mix(a: Col, b: Col, t: u32) -> Col {
    let ch = |n: u32| ((((a >> n) & 255) * (255 - t) + ((b >> n) & 255) * t + 127) / 255) << n;
    ch(0) | ch(8) | ch(16)
}
pub struct Frame {
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    pub scale: f64,
    pub client: f64,
    storage: (i32, i32),
    w: i32,
    h: i32,
    data: *mut u8,
    fonts: HashMap<(i32, i32), HFONT>,
}
impl Frame {
    pub fn new(w: i32, h: i32) -> Self {
        Self::surface(w, h)
    }
    pub fn compact(&mut self, hidden: bool) {
        let (w, h) = self.storage;
        if hidden && self.w > 1 {
            let mut small = Self::surface(1, 1);
            small.storage = (w, h);
            small.client = self.client;
            *self = small;
        } else if !hidden && self.w <= 1 {
            *self = Self::new(w, h);
        }
    }
    fn surface(w: i32, h: i32) -> Self {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let mut data = null_mut();
            let info = bitmap(w, h);
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut data, null_mut(), 0);
            let old = SelectObject(dc, bmp);
            SetBkMode(dc, TRANSPARENT as i32);
            Self {
                dc,
                bmp,
                old,
                storage: (w, h),
                client: (w as f64 / WIDTH as f64).min(h as f64 / HEIGHT as f64),
                scale: (w as f64 / WIDTH as f64).min(h as f64 / HEIGHT as f64),
                w,
                h,
                data: data.cast(),
                fonts: HashMap::new(),
            }
        }
    }
    pub fn copy(&self, dest: HDC) {
        unsafe {
            // Keep GDI text at the device pixel size, including fractional Windows scales.
            BitBlt(dest, 0, 0, self.w, self.h, self.dc, 0, 0, SRCCOPY);
        }
    }
    pub fn bitmap_pixels(&mut self) -> Option<&mut [u32]> {
        if self.data.is_null() {
            return None;
        }
        // The DIB contains one BGRA word per pixel, top row first.
        unsafe {
            GdiFlush();
            Some(std::slice::from_raw_parts_mut(
                self.data.cast(),
                self.w as usize * self.h as usize,
            ))
        }
    }
    pub fn save(&self, path: &str) {
        unsafe {
            GdiFlush();
        }
        if self.data.is_null() {
            return;
        }
        let n = (self.w * self.h * 4) as usize;
        let mut bytes = Vec::with_capacity(n + 54);
        bytes.extend(b"BM");
        bytes.extend(((54 + n) as u32).to_le_bytes());
        bytes.extend([0u8; 4]);
        bytes.extend(54u32.to_le_bytes());
        bytes.extend(40u32.to_le_bytes());
        bytes.extend(self.w.to_le_bytes());
        bytes.extend((-self.h).to_le_bytes());
        bytes.extend([1, 0, 32, 0]);
        bytes.extend([0u8; 24]);
        bytes.extend(unsafe { std::slice::from_raw_parts(self.data, n) });
        std::fs::write(path, bytes).unwrap();
    }
    fn px(&self, n: i32) -> i32 {
        (n as f64 * self.scale).round() as i32
    }
    pub fn rect(&self, r: R, c: Col) {
        unsafe {
            let brush = GetStockObject(DC_BRUSH);
            SetDCBrushColor(self.dc, rgb(c));
            FillRect(self.dc, &r.native(self.scale), brush);
        }
    }
    pub fn round(&self, r: R, radius: i32, c: Col, border: Col) {
        if radius <= 0 {
            self.rect(r, c);
            return;
        }
        let a = r.native(self.scale);
        let mut clip = RECT::default();
        // The top-down DIB is shared with GDI. Finish queued text and fills
        // before reading the destination under partially covered pixels.
        unsafe {
            if self.data.is_null() || GetClipBox(self.dc, &mut clip) <= 1 {
                return;
            }
            GdiFlush();
        }
        let left = a.left.max(clip.left).max(0);
        let right = a.right.min(clip.right).min(self.w);
        let top = a.top.max(clip.top).max(0);
        let bottom = a.bottom.min(clip.bottom).min(self.h);
        if left >= right || top >= bottom {
            return;
        }
        let hw = (a.right - a.left) as f32 * 0.5;
        let hh = (a.bottom - a.top) as f32 * 0.5;
        let rad = (radius as f32 * self.scale as f32).min(hw).min(hh);
        let stroke = if c == border {
            0.
        } else {
            (self.scale as f32).max(1.)
        };
        let band = rad.ceil() as i32;
        let start = (a.left + band).clamp(left, right);
        let end = (a.right - band).clamp(start, right);
        for y in top..bottom {
            let dy = (y - a.top) as f32 + 0.5 - hh;
            // Rows and columns have already been intersected with the DIB.
            let row = unsafe {
                std::slice::from_raw_parts_mut(
                    self.data.cast::<u32>().add(y as usize * self.w as usize),
                    self.w as usize,
                )
            };
            let fill = (hh - dy.abs() + 0.5 - stroke).clamp(0., 1.);
            row[start as usize..end as usize].fill(mix(border, c, (fill * 255.).round() as u32));
            for x in (left..start).chain(end..right) {
                let dx = (x - a.left) as f32 + 0.5 - hw;
                let dist = rounded_box(dx, dy, hw, hh, rad);
                let outer = (0.5 - dist).clamp(0., 1.);
                if outer == 0. {
                    continue;
                }
                let inner = (0.5 - dist - stroke).clamp(0., 1.);
                let pixel = &mut row[x as usize];
                let edge = mix(*pixel, border, (outer * 255.).round() as u32);
                *pixel = mix(edge, c, (inner * 255.).round() as u32);
            }
        }
    }
    pub fn dot(&self, x: i32, y: i32, r: i32, c: Col) {
        self.round(R(x - r, y - r, r * 2, r * 2), r, c, c)
    }
    pub fn line(&self, x: i32, y: i32, x2: i32, y2: i32, c: Col, thick: i32) {
        unsafe {
            let pen = CreatePen(PS_SOLID, self.px(thick).max(1), rgb(c));
            let o = SelectObject(self.dc, pen);
            MoveToEx(self.dc, self.px(x), self.px(y), null_mut());
            LineTo(self.dc, self.px(x2), self.px(y2));
            SelectObject(self.dc, o);
            DeleteObject(pen);
        }
    }
    pub fn label(&mut self, r: R, s: &str, size: i32, weight: i32, col: Col, align: u32) {
        if s.is_empty() {
            return;
        }
        unsafe {
            let px = self.px(size).max(9);
            let weight = if matches!(s.as_bytes().first(), Some(0xee)) && s.chars().count() == 1 {
                401
            } else if weight >= 600 {
                600
            } else {
                400
            };
            let font = *self.fonts.entry((px, weight)).or_insert_with(|| {
                CreateFontW(
                    -px,
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET as u32,
                    0,
                    0,
                    if weight == 401 {
                        ANTIALIASED_QUALITY as u32
                    } else {
                        CLEARTYPE_NATURAL_QUALITY
                    },
                    0,
                    wide(if weight == 401 {
                        "Segoe MDL2 Assets"
                    } else if weight >= 600 {
                        "Segoe UI Semibold"
                    } else {
                        "Segoe UI"
                    })
                    .as_ptr(),
                )
            });
            let old = SelectObject(self.dc, font);
            SetTextColor(self.dc, rgb(col));
            let text = wide(s);
            let mut rect = r.native(self.scale);
            DrawTextW(
                self.dc,
                text.as_ptr(),
                text.len() as i32 - 1,
                &mut rect,
                DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX | DT_VCENTER | align,
            );
            SelectObject(self.dc, old);
        }
    }
    pub fn t(&mut self, x: i32, y: i32, w: i32, s: &str, size: i32, col: Col) {
        self.label(R(x, y, w, size + 9), s, size, 400, col, DT_LEFT)
    }
    pub fn bold(&mut self, x: i32, y: i32, w: i32, s: &str, size: i32, col: Col) {
        self.label(R(x, y, w, size + 10), s, size, 600, col, DT_LEFT)
    }
    pub fn center(&mut self, r: R, s: &str, size: i32, col: Col) {
        self.label(r, s, size, 600, col, DT_CENTER)
    }
    pub fn end(&mut self, r: R, s: &str, size: i32, col: Col) {
        self.label(r, s, size, 500, col, DT_RIGHT)
    }
    pub fn image(&self, r: R, data: &[u32], width: i32, height: i32) {
        let rc = r.native(self.scale);
        unsafe {
            SetStretchBltMode(self.dc, HALFTONE);
            SetBrushOrgEx(self.dc, 0, 0, null_mut());
            StretchDIBits(
                self.dc,
                rc.left,
                rc.top,
                rc.right - rc.left,
                rc.bottom - rc.top,
                0,
                0,
                width,
                height,
                data.as_ptr().cast(),
                &bitmap(width, height),
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        }
    }
}
fn bitmap(w: i32, h: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    }
}
impl Drop for Frame {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
            for f in self.fonts.values() {
                DeleteObject(*f);
            }
        }
    }
}
pub fn history_arrow(f: &Frame, x: i32, y: i32, redo: bool, color: Col) {
    let d = if redo { -1 } else { 1 };
    let points = [
        (-3, -7),
        (-8, -2),
        (-3, 3),
        (-8, -2),
        (1, -2),
        (4, -1),
        (6, 1),
        (7, 4),
        (7, 6),
    ];
    for a in points.windows(2) {
        f.line(
            x + d * a[0].0,
            y + a[0].1,
            x + d * a[1].0,
            y + a[1].1,
            color,
            2,
        );
    }
}

// Render at the actual backing scale, keeping the thin strokes and curved
// edges smooth on displays with a fractional scale.
fn segment(x: f32, y: f32, dx: f32, dy: f32) -> f32 {
    let t = ((x * dx + y * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
    ((x - t * dx).powi(2) + (y - t * dy).powi(2)).sqrt()
}
fn rounded_box(x: f32, y: f32, half_w: f32, half_h: f32, r: f32) -> f32 {
    let u = x.abs() - half_w + r;
    let v = y.abs() - half_h + r;
    (u.max(0.).powi(2) + v.max(0.).powi(2)).sqrt() + u.max(v).min(0.) - r
}
fn event_ink(step: crate::model::Step, x: f32, y: f32) -> f32 {
    use crate::model::Step;
    let arrow = |x: f32, down: bool| {
        let y = if down { y } else { -y };
        segment(x, y + 5., 0., 10.).min(segment(x.abs(), y - 5., 4., -4.)) - 0.9
    };
    match step {
        Step::Delay(_) => {
            let ring = ((x * x + y * y).sqrt() - 7.9).abs();
            ring.min(segment(x, y, 0., -4.5))
                .min(segment(x, y, 3.3, 2.1))
                - 0.84
        }
        Step::Mouse(..) | Step::Wheel(_) => {
            let down = match step {
                Step::Wheel(n) => n < 0,
                _ => matches!(step, Step::Mouse(_, true)),
            };
            let u = x + 6.;
            let mouse = rounded_box(u, y, 6.2, 8.55, 6.);
            let mut body = mouse.abs() - 0.86;
            match step {
                Step::Mouse(k @ (1 | 2), pressed) => {
                    let front =
                        segment(u, y + 8., 0., 7.).min(segment(u + 6., y + 1., 12., 0.)) - 0.65;
                    body = body.min(front);
                    if pressed {
                        let side = if k == 1 { u } else { -u };
                        body = body.min(mouse.max(side).max(y + 1.));
                    }
                }
                Step::Mouse(4 | 5, _) => body = body.min(segment(u + 7., y + 2., 0., 4.) - 1.25),
                _ => body = body.min(segment(u, y + 4.8, 0., 3.5) - 1.15),
            }
            body.min(arrow(x - 8.5, down))
        }
        Step::Key(_, down) | Step::Char(_, down) | Step::Media(_, down) => {
            let u = x + 6.;
            let frame = rounded_box(u, y, 8.3, 6.1, 2.4).abs() - 0.84;
            let keys = rounded_box(u.abs().min((u.abs() - 4.).abs()), y + 2., 1., 1., 0.35);
            let space = segment(u + 3.5, y - 2., 7., 0.) - 0.9;
            frame.min(keys).min(space).min(arrow(x - 10., down))
        }
        Step::ProfileTarget(_)
        | Step::TextInput(_)
        | Step::Review(..)
        | Step::Call(_)
        | Step::Program(_)
        | Step::Run(_)
        | Step::Loop(_)
        | Step::EndLoop => 99.,
        Step::Horizontal(n) => {
            let u = if n > 0 { x } else { -x };
            segment(u + 8., y, 16., 0.).min(segment(u - 8., y.abs(), -5., 5.)) - 0.92
        }
        Step::Position(..) | Step::Move(..) => {
            let u = x.abs();
            let v = y.abs();
            segment(u, v, 8.8, 0.)
                .min(segment(v, u, 8.8, 0.))
                .min(segment(u - 8.8, v, -3., 3.))
                .min(segment(v - 8.8, u, -3., 3.))
                - 0.82
        }
    }
}
pub fn event_icon(f: &mut Frame, x: i32, y: i32, step: crate::model::Step, bg: Col) {
    use crate::model::Step;
    let fg = match step {
        Step::ProfileTarget(_)
        | Step::TextInput(_)
        | Step::Review(..)
        | Step::Call(_)
        | Step::Program(_)
        | Step::Run(_)
        | Step::Loop(_)
        | Step::EndLoop => {
            let icon = match step {
                Step::Call(_) => "\u{e8a7}",
                Step::Program(_) => "\u{e8a1}",
                Step::ProfileTarget(_) => "↪",
                Step::Review(..) => "!",
                Step::TextInput(_) => "T",
                Step::Run(_) => ">_",
                Step::Loop(_) => "↻",
                _ => "└",
            };
            f.center(R(x - 16, y - 15, 32, 30), icon, 16, GREEN);
            return;
        }
        Step::Delay(_) => MUTED,
        Step::Mouse(..) => GREEN,
        Step::Key(..) | Step::Media(..) | Step::Char(..) => BLUE,
        Step::Position(..) | Step::Move(..) | Step::Wheel(_) | Step::Horizontal(_) => WARN,
    };
    let area = R(x - 17, y - 11, 34, 22);
    let rect = area.native(f.scale);
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    if w <= 0 || h <= 0 {
        return;
    }
    let scale = f.scale as f32;
    let mut pixels = Vec::with_capacity((w * h) as usize);
    for row in 0..h {
        let dy = (row as f32 + 0.5 - h as f32 * 0.5) / scale;
        for col in 0..w {
            let dx = (col as f32 + 0.5 - w as f32 * 0.5) / scale;
            let alpha = (0.5 - event_ink(step, dx, dy) * scale).clamp(0., 1.);
            pixels.push(mix(bg, fg, (alpha * 255.) as u32));
        }
    }
    f.image(area, &pixels, w, h);
}
pub fn help_icon(f: &mut Frame, hot: bool) {
    let area = R(315, 163, 24, 24);
    let rc = area.native(f.scale);
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    let mut pixels = Vec::with_capacity((w * h) as usize);
    let ink = if hot { GREEN } else { MUTED };
    for y in 0..h {
        for x in 0..w {
            let dx = x as f64 + 0.5 - w as f64 / 2.;
            let dy = y as f64 + 0.5 - h as f64 / 2.;
            let edge = (dx.hypot(dy) - 9.6 * f.scale).abs();
            let coverage = (0.5 + 0.72 * f.scale - edge).clamp(0., 1.);
            pixels.push(mix(PANEL, ink, (coverage * 255.) as u32));
        }
    }
    f.image(area, &pixels, w, h);
    f.center(R(315, 162, 24, 24), "?", 16, ink);
}
pub fn waveform(f: &Frame, x: i32, y: i32) {
    let pts = [
        (2, 16),
        (7, 16),
        (12, 5),
        (18, 28),
        (24, 11),
        (27, 16),
        (32, 16),
    ];
    for a in pts.windows(2) {
        f.line(x + a[0].0, y + a[0].1, x + a[1].0, y + a[1].1, GREEN, 3)
    }
}
// Shaded mouse silhouette. Render once at twice the display size and blit from memory.
pub const MW: i32 = 276;
pub const MH: i32 = 362;
pub struct MouseArt {
    base: Vec<u32>,
    zones: Vec<u8>,
    pub pixels: Vec<u32>,
    selection: usize,
}
impl MouseArt {
    pub fn highlight(&mut self, id: usize) {
        if self.selection == id {
            return;
        }
        self.selection = id;
        for ((c, base), zone) in self.pixels.iter_mut().zip(&self.base).zip(&self.zones) {
            let hit = *zone as usize == id || (id >= 7 && *zone == 4);
            *c = if hit {
                mix(
                    *base,
                    GREEN,
                    match id {
                        5 | 6 => 76,
                        4 | 7 | 8 => 104,
                        _ => 190,
                    },
                )
            } else {
                *base
            };
        }
    }
}
pub fn mouse_art() -> MouseArt {
    if let Some(png) = product_image() {
        return product_art(&png);
    }
    let mut zones = vec![255; (MW * MH * 4) as usize];
    let mut out = vec![0; (MW * MH * 4) as usize];
    let inside = |x: f32, y: f32, cx: f32, cy: f32, w: f32, h: f32, r: f32| {
        rounded_box(x - cx, y - cy, w * 0.5, h * 0.5, r)
    };
    let tone = |lo: u32, hi: u32, s: f32| mix(lo, hi, (s.clamp(0., 1.) * 255.) as u32);
    for yy in 0..MH * 2 {
        for xx in 0..MW * 2 {
            let x = xx as f32 * 0.5 - 138.;
            let y = yy as f32 * 0.5 - 12.;
            let v = (y / 320.).clamp(0., 1.);
            let u = x + 6. - 12. * v;
            let cap = if y < 42. {
                (1. - ((y - 42.) / 39.).powi(2)).max(0.).sqrt()
            } else if y > 235. {
                (1. - ((y - 235.) / 84.).powi(2)).max(0.).sqrt()
            } else {
                1.
            };
            let shell = if u < 0. {
                86. - 12. * (-((y - 133.) / 67.).powi(2)).exp() + 4. * v
            } else {
                87. - 7. * (-((y - 133.) / 72.).powi(2)).exp() + 5. * v
            };
            let ratio = u / (shell * cap).max(0.1);
            let dist = (1. - ratio.abs()) * shell * cap;
            let mut zone = 255;
            let mut c = BG;
            if dist < 0. && y > 2. && y < 321. {
                c = tone(c, 0x050709, (-((dist + 3.) / 14.).powi(2)).exp() * 0.66);
            }
            if y > 3.0 && y < 319. && dist >= 0. {
                let light = (1. - (ratio + 0.27).powi(2) * 0.55) * 0.9 - 0.21 * v
                    + 0.13 * (-((y - 45.) / 53.).powi(2)).exp();
                let noise = ((((xx * 47) ^ (yy * 823) ^ (xx * yy * 7)) % 31) as f32 - 15.) / 460.;
                c = tone(0x101113, 0x65686e, light + noise);
                if dist < 10. {
                    c = tone(0x0d0d10, 0x282a2e, dist / 11.);
                    if y > 110. && y < 217. && (xx + yy * 2) % 9 < 2 {
                        c = 0x0e1315
                    }
                }
                if dist < 1.4 {
                    c = 0x777b82
                }
                if (10.0..12.0).contains(&dist) {
                    c = 0x090d0e;
                }
                let split = (y - (138. + x.abs() * 0.29)).abs();
                if split < 1.3 && dist > 9. {
                    c = 0x0b0e10;
                }
                if (1.3..2.).contains(&split) && dist > 12. {
                    c = 0x535d5e;
                }
                if (x + 3.5).abs() < 1.55 && y < 138. {
                    c = 0x070a0b;
                }
                if dist > 12. && y < 136. + x.abs() * 0.29 && (x + 3.5).abs() > 1.6 {
                    zone = if x < -3.5 { 6 } else { 5 };
                }
                let wheel = inside(x, y, -3.5, 77., 31., 67., 14.);
                if wheel < 0. {
                    zone = 255;
                    c = 0x080b0d
                }
                if wheel < -3. {
                    zone = 4;
                    c = tone(0x171c1e, 0x495154, 1. - ((x + 5.) / 12.).abs());
                    if (yy % 9) < 3 {
                        c = tone(c, 0x060a0b, 0.76)
                    }
                }
                if wheel < -2. && wheel > -3.0 && (x + 3.5).abs() > 10. {
                    c = 0x88908f
                }
                if inside(x, y, -3., 122., 6., 6., 3.) < 0. {
                    c = 0x0b1112
                }
                if inside(x, y, -3., 122., 3., 3., 1.5) < 0. {
                    c = 0x61716c
                }
                for (k, cy) in [55., 90.].iter().enumerate() {
                    let b = inside(
                        x - 0.12 * (y - 65.),
                        y,
                        -61. + (k as f32) * 1.5,
                        *cy,
                        19.,
                        33.,
                        6.,
                    );
                    if b < 1.4 {
                        zone = 255;
                        c = 0x080b0d
                    }
                    if b < -0.5 {
                        zone = k as u8;
                        c = tone(0x222328, 0x61656b, (cy - y + 17.) / 30.);
                    }
                }
                for cy in [133., 174.] {
                    let b = inside(x, y, -75., cy, 10., 38., 4.);
                    if b < 1. {
                        c = 0x0d1012
                    }
                    if b < -0.5 {
                        zone = if cy < 150. { 3 } else { 2 };
                        c = 0x485053
                    }
                }
                if y > 200. && dist > 15. {
                    let xx = x + 1.;
                    let yy = y - 230.;
                    if xx.abs() < 17.
                        && ((yy - 3.).abs() < 1.2 && xx.abs() > 10.
                            || (yy - xx * 2.2).abs() < 2. && xx.abs() < 5.
                            || (yy + (xx + 9.) * 2.).abs() < 2. && xx > (-10.) && xx < -4.
                            || (yy + (xx - 9.) * 2.).abs() < 2. && xx > 4. && xx < 11.)
                    {
                        c = 0x252c2e
                    }
                }
            }
            zones[(yy * MW * 2 + xx) as usize] = zone;
            out[(yy * MW * 2 + xx) as usize] = c;
        }
    }
    MouseArt {
        pixels: out.clone(),
        base: out,
        zones,
        selection: 255,
    }
}

// Decode the bundled, unmodified top view from Razer using the OS PNG codec.
// The only input passed to GDI+ is a fixed resource, never an imported profile.
fn product_image() -> Option<Vec<u32>> {
    use windows_sys::Win32::{Graphics::GdiPlus as gd, UI::Shell::SHCreateMemStream};
    let bytes = include_bytes!("deathadder.png");
    let mut pixels = None;
    unsafe {
        let mut token = 0;
        let init = gd::GdiplusStartupInput {
            GdiplusVersion: 1,
            SuppressExternalCodecs: 1,
            ..Default::default()
        };
        if gd::GdiplusStartup(&mut token, &init, null_mut()) != 0 {
            return None;
        }
        let stream = SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32);
        if !stream.is_null() {
            let mut bitmap = null_mut();
            if gd::GdipCreateBitmapFromStream(stream, &mut bitmap) == 0 && !bitmap.is_null() {
                let rect = gd::Rect {
                    X: 0,
                    Y: 0,
                    Width: 500,
                    Height: 500,
                };
                let mut data = gd::BitmapData::default();
                if gd::GdipBitmapLockBits(bitmap, &rect, 1, 0x26200a, &mut data) == 0 {
                    if !data.Scan0.is_null()
                        && data.Width == 500
                        && data.Height == 500
                        && data.Stride.unsigned_abs() >= 2000
                    {
                        let mut image = Vec::with_capacity(250000);
                        for y in 0..500 {
                            let row = data
                                .Scan0
                                .cast::<u8>()
                                .offset(y * data.Stride as isize)
                                .cast::<u32>();
                            image.extend_from_slice(std::slice::from_raw_parts(row, 500));
                        }
                        pixels = Some(image);
                    }
                    gd::GdipBitmapUnlockBits(bitmap, &mut data);
                }
                gd::GdipDisposeImage(bitmap.cast());
            }
            // IStream inherits IUnknown. Release the one SHCreateMemStream reference.
            let vtable = *stream.cast::<*const usize>();
            let release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32 =
                std::mem::transmute(*vtable.add(2));
            release(stream);
        }
        gd::GdiplusShutdown(token);
    }
    pixels
}
fn product_art(image: &[u32]) -> MouseArt {
    let mut base = Vec::with_capacity((MW * MH * 4) as usize);
    let mut zones = Vec::with_capacity(base.capacity());
    let pixel = |i: usize| mix(BG, image[i] & 0xffffff, image[i] >> 24);
    for row in 0..2 * MH {
        let y = 67. + (row as f32 * 0.5 - 7.) / 0.905;
        for col in 0..2 * MW {
            let x = 250. + (col as f32 * 0.5 - 138.) / 0.905;
            let i = y as usize * 500 + x as usize;
            let frac = (255. * x.fract()) as u32;
            let a = mix(pixel(i), pixel(i + 1), frac);
            let b = mix(pixel(i + 500), pixel(i + 501), frac);
            let v = mix(a, b, (255. * y.fract()) as u32);
            let tilted = x - 0.38 * (y - 115.);
            let z = if (image[i] >> 24) < 150 {
                255
            } else if (106.0..134.).contains(&y)
                && (143.0..158.).contains(&tilted)
                && y < 132. - (x - 149.) * 0.65
            {
                0
            } else if (127.0..164.).contains(&y)
                && (144.0..159.).contains(&tilted)
                && y > 134. - (x - 149.) * 0.65
                && y < 163. - (x - 154.) * 0.62
            {
                1
            } else if (231.0..294.).contains(&y) && x < 164. {
                2
            } else if (176.0..228.).contains(&y) && x < 162. {
                3
            } else if (108.0..164.).contains(&y) && (238.0..263.).contains(&x) {
                4
            } else if y < 193. && x > 268. {
                5
            } else if y < 194. && x < 232. && x > 171. + (y - 140.) * 0.20 {
                6
            } else {
                255
            };
            base.push(v);
            zones.push(z);
        }
    }
    MouseArt {
        pixels: base.clone(),
        base,
        zones,
        selection: 255,
    }
}
#[test]
fn embedded_mouse() {
    let img = product_image().unwrap();
    let art = product_art(&img);
    assert_eq!(art.pixels.len(), (MW * MH * 4) as usize);
    for z in 0..7 {
        assert!(art.zones.contains(&z));
    }
}

#[test]
fn smooth_corners_respect_background_and_clip() {
    for scale in [75, 100, 125, 150, 200] {
        let frame = Frame::new(WIDTH * scale / 100, HEIGHT * scale / 100);
        let r = R(20, 20, 40, 24);
        let a = r.native(frame.scale);
        frame.rect(R(0, 0, 100, 100), 0);
        frame.round(r, 6, 0xffffff, 0xffffff);
        let pixel = |x, y| unsafe { GetPixel(frame.dc, x, y) };
        let mut blended = false;
        for y in 0..(a.bottom - a.top) / 2 {
            for x in 0..(a.right - a.left) / 2 {
                let val = pixel(a.left + x, a.top + y);
                assert_eq!(val, pixel(a.right - 1 - x, a.bottom - 1 - y));
                blended |= val > 0 && val < 0xffffff;
            }
        }
        assert!(blended);
        unsafe {
            IntersectClipRect(frame.dc, a.left, a.top, a.left + 4, a.bottom);
        }
        frame.round(r, 4, 0, 0);
        unsafe {
            SelectClipRgn(frame.dc, null_mut());
        }
        assert_eq!(pixel(a.left + 10, a.top + 10), 0xffffff);
    }
}
