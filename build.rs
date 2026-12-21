use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};
fn icon() -> Vec<u8> {
    let sizes = [16u32, 20, 24, 32, 40, 48, 64, 96, 128, 256];
    let mut b = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut offset = 6 + 16 * sizes.len() as u32;
    for n in sizes {
        let len = 40 + 4 * n * n + 4 * n * n.div_ceil(32);
        b.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        b.extend(len.to_le_bytes());
        b.extend(offset.to_le_bytes());
        offset += len;
    }
    for n in sizes {
        b.extend(40u32.to_le_bytes());
        b.extend(n.to_le_bytes());
        b.extend((n * 2).to_le_bytes());
        b.extend([1, 0, 32, 0]);
        b.extend([0; 24]);
        let unit = 64. / n as f32;
        let stride = 4 * n.div_ceil(32);
        let mut mask = vec![0; (stride * n) as usize];
        for y in (0..n).rev() {
            for x in 0..n {
                let u = (x as f32 + 0.5) * unit - 32.;
                let v = (y as f32 + 0.5) * unit - 32.;
                let r = u.hypot(v);
                let alpha = ((0.5 + (31. - r) / unit).clamp(0., 1.) * 255.) as u8;
                if alpha == 0 {
                    mask[((n - 1 - y) * stride + x / 8) as usize] |= 128 >> (x % 8);
                }
                let wave = [
                    (-22., 0.),
                    (-13., 0.),
                    (-7., -15.),
                    (2., 15.),
                    (10., -7.),
                    (15., 0.),
                    (22., 0.),
                ];
                let mut d = 64f32;
                for seg in wave.windows(2) {
                    let (x0, y0) = seg[0];
                    let dx = seg[1].0 - x0;
                    let dy = seg[1].1 - y0;
                    let t = (((u - x0) * dx + (v - y0) * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
                    d = d.min((u - x0 - t * dx).hypot(v - y0 - t * dy));
                }
                let border = 2.0_f32.max(unit * 0.85);
                let stroke = 2.35_f32.max(unit * 0.74);
                let k = (0.5 + (stroke - d).max(r - 31. + border) / unit).clamp(0., 1.);
                b.extend([
                    (20. + k * 24.) as u8,
                    (18. + k * 196.) as u8,
                    (16. + k * 52.) as u8,
                    alpha,
                ]);
            }
        }
        b.extend(mask);
    }
    b
}
fn rc() -> Option<PathBuf> {
    let base = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut opts = fs::read_dir(base)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path().join(r"x64\rc.exe"))
        .filter(|p| p.is_file())
        .collect::<Vec<_>>();
    opts.sort();
    opts.pop()
}
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(dir.join("pulse.ico"), icon()).unwrap();
    fs::write(dir.join("pulse.rc"), "101 ICON \"pulse.ico\"\r\n").unwrap();
    if let Some(bin) = rc() {
        let ok = Command::new(bin)
            .current_dir(&dir)
            .args(["/nologo", "/fo", "pulse.res", "pulse.rc"])
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            println!(
                "cargo:rustc-link-arg-bin=Pulse={}",
                dir.join("pulse.res").display()
            );
        }
    }
}
