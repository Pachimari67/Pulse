//! Local launcher metadata and bounded enumeration of installed game binaries.
//! No executable is loaded or launched by discovery.
use crate::model::Book;
use std::{
    fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, DrawIconEx, PrivateExtractIconsW, DI_NORMAL, HICON,
};
#[derive(Debug, Default)]
struct Icon(isize);
impl Drop for Icon {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe {
                DestroyIcon(self.0 as HICON);
            }
        }
    }
}
impl Icon {
    fn read(path: &Path) -> Self {
        if !local(path)
            || !fs::symlink_metadata(path)
                .is_ok_and(|m| m.is_file() && m.file_attributes() & 0x400 == 0)
        {
            return Self(0);
        }
        let mut icon = std::ptr::null_mut();
        // Extract the resource on the discovery thread. Never execute the game.
        let result = unsafe {
            PrivateExtractIconsW(
                crate::platform::wide(&path.to_string_lossy()).as_ptr(),
                0,
                96,
                96,
                &mut icon,
                std::ptr::null_mut(),
                1,
                0,
            )
        };
        Self(if result == 1 { icon as isize } else { 0 })
    }
}
#[derive(Debug)]
pub struct Game {
    pub name: String,
    pub exe: String,
    icon: Icon,
}
impl Game {
    pub fn draw_icon(&self, frame: &mut crate::draw::Frame, rect: crate::draw::R) {
        let r = rect.native(frame.scale);
        if self.icon.0 != 0
            && unsafe {
                DrawIconEx(
                    frame.dc,
                    r.left,
                    r.top,
                    self.icon.0 as HICON,
                    r.right - r.left,
                    r.bottom - r.top,
                    0,
                    std::ptr::null_mut(),
                    DI_NORMAL,
                )
            } != 0
        {
            return;
        }
        frame.round(rect, 9, crate::draw::RAISED, crate::draw::EDGE);
        frame.center(
            rect,
            &self.name.chars().take(1).collect::<String>(),
            21,
            crate::draw::TEXT,
        );
    }

    pub fn linked(&self, book: &Book) -> Option<usize> {
        book.owner(&self.exe)
    }
}
fn plain_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && m.file_attributes() & 0x400 == 0)
}
fn entries(p: &Path) -> impl Iterator<Item = PathBuf> {
    plain_dir(p)
        .then(|| fs::read_dir(p).ok())
        .flatten()
        .into_iter()
        .flatten()
        .flatten()
        .take(4096)
        .map(|e| e.path())
}
fn name(p: &Path) -> &str {
    p.file_name().and_then(|v| v.to_str()).unwrap_or("")
}
fn local(path: &Path) -> bool {
    matches!(path.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_)))
        && path.is_absolute()
        && !path
            .components()
            .any(|v| v == std::path::Component::ParentDir)
}
fn small(p: &Path) -> Option<String> {
    let m = fs::symlink_metadata(p).ok()?;
    if !m.is_file() || m.file_attributes() & 0x400 != 0 || m.len() > 4_194_304 {
        return None;
    }
    fs::read_to_string(p).ok()
}
fn values<'a>(v: &'a str, key: &'a str) -> impl Iterator<Item = String> + 'a {
    v.lines().filter_map(move |line| {
        let mut parts = line.trim().split('"');
        if parts.nth(1)?.eq_ignore_ascii_case(key) {
            Some(parts.nth(1)?.replace("\\\\", "\\"))
        } else {
            None
        }
    })
}
fn steam_root() -> PathBuf {
    use windows_sys::Win32::System::Registry::*;
    let mut data = [0u16; 1024];
    let mut len = 2048;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            crate::platform::wide(r"Software\Valve\Steam").as_ptr(),
            crate::platform::wide("SteamPath").as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            data.as_mut_ptr().cast(),
            &mut len,
        )
    };
    if result == 0 {
        let dir = PathBuf::from(String::from_utf16_lossy(
            &data[..data.iter().position(|c| *c == 0).unwrap_or(1024)],
        ));
        if local(&dir) {
            return dir;
        }
    }
    PathBuf::from(r"C:\Program Files (x86)\Steam")
}
fn normalized(n: &str) -> String {
    n.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
fn rank(title: &str, exe: &str) -> Option<i32> {
    let n = exe.to_lowercase();
    let stem = n.strip_suffix(".exe")?;
    if stem.is_empty()
        || n.len() > 300
        || matches!(
            n.as_str(),
            "cemu.exe"
                | "soundpad.exe"
                | "obs64.exe"
                | "obs32.exe"
                | "crosvm.exe"
                | "discord.exe"
                | "chrome.exe"
                | "msedge.exe"
                | "firefox.exe"
                | "steam.exe"
                | "minecraft.exe"
                | "javaw.exe"
                | "java.exe"
                | "cmd.exe"
                | "explorer.exe"
                | "powershell.exe"
                | "pwsh.exe"
                | "python.exe"
                | "battle.net.exe"
                | "leagueclient.exe"
                | "robloxstudio.exe"
                | "robloxstudiobeta.exe"
                | "unity.exe"
                | "rundll32.exe"
        )
        || n.contains(['/', '\\', ':'])
        || [
            "crash",
            "helper",
            "redist",
            "installer",
            "unins",
            "setup",
            "anticheat",
            "_eac",
            "-eac",
            "_be.",
            "launcher",
            "updater",
            "bootstrap",
            "benchmark",
            "errorreport",
            "troubleshoot",
            "reporter",
            "service",
            "editor",
            "-server",
            "modmanager",
            "_dev.",
            "-dev.",
            "workshop",
            "vanguard",
            "ue4editor",
            "wallpaper",
            "clientux",
            "uninstall",
            "webview",
            "overlay",
            "crashpad",
            "gameservices",
            "cefsubprocess",
            "updatetool",
            "dedicated",
            "_server",
            "gamebar",
            "browser",
            "overlay",
            "vc_redist",
            "dxsetup",
            "prereq",
            "vrad",
            "dotnet",
            "vcredist",
        ]
        .iter()
        .any(|k| n.contains(k))
    {
        return None;
    }
    let t = normalized(title);
    let e = normalized(stem);
    Some(if stem.ends_with("-shipping") {
        120
    } else if e == t {
        100
    } else if !e.is_empty() && t.starts_with(&e) {
        80
    } else if e.starts_with(&t) {
        60
    } else {
        10
    })
}
fn best(root: &Path, title: &str, preferred: Option<&str>) -> Option<PathBuf> {
    if !plain_dir(root) {
        return None;
    }
    let mut dirs = vec![
        root.to_path_buf(),
        root.join("Game"),
        root.join("_retail_"),
        root.join("Content"),
        root.join("bin"),
        root.join("bin/x64"),
        root.join("Game/Bin"),
        root.join("bin/win64"),
        root.join("x64"),
        root.join("Win64"),
        root.join("Binaries"),
        root.join("Binaries/WinGDK"),
        root.join("bin/x64/Release"),
        root.join("Game/Bin/Win64"),
        root.join("Release"),
        root.join("retail"),
        root.join("Game/Binaries/Win64"),
        root.join("Emulator"),
        root.join("bin/win_x64"),
        root.join("bin/win32"),
        root.join("game/bin/win64"),
        root.join("bin/x64_dx12"),
        root.join("Game/Client"),
        root.join("x64/Release"),
        root.join("Binaries/Win32"),
    ];
    for base in [root.to_owned(), root.join("live"), root.join("Live")]
        .iter()
        .take(if root.join("live").is_dir() { 2 } else { 1 })
    {
        if base != root {
            dirs.push(base.clone());
        }
        dirs.push(base.join("Binaries/Win64"));
        for p in entries(base).take(160) {
            if plain_dir(&p) && p.join("Binaries").is_dir() {
                dirs.push(p.join("Binaries/Win64"));
                dirs.push(p.join("Binaries/WinGDK"));
                dirs.push(p.join("Binaries/Win32"));
            }
        }
    }
    if let Some(rel) = preferred {
        let f = root.join(rel);
        if local(&f) && f.starts_with(root) && f.is_file() {
            dirs.push(f.parent()?.to_owned());
        }
    }
    if let Some(rel) = preferred {
        let p = root.join(rel);
        if local(&p) && p.starts_with(root) && p.is_file() && rank(title, name(&p)).is_some() {
            return Some(p);
        }
    }
    dirs.sort();
    dirs.dedup();
    let mut candidates = vec![];
    for dir in dirs {
        for p in entries(&dir) {
            let exe = name(&p);
            if let Some(score) = rank(title, exe) {
                let bonus =
                    if preferred.is_some_and(|v| name(Path::new(v)).eq_ignore_ascii_case(exe)) {
                        30
                    } else {
                        0
                    };
                if p.is_file() {
                    let evidence = if recognized(exe).is_some() {
                        220
                    } else if game_evidence(&p) {
                        80
                    } else {
                        0
                    };
                    candidates.push((score + bonus + evidence, p));
                }
            }
        }
    }
    candidates.into_iter().max().map(|(_, exe)| exe)
}
fn recognized(exe: &str) -> Option<&'static str> {
    Some(match exe.to_ascii_lowercase().as_str() {
        "minecraft-java.exe" => "Minecraft Java Edition",
        "robloxplayerbeta.exe" => "Roblox",
        "cyberpunk2077.exe" => "Cyberpunk 2077",
        "deadlock.exe" => "Deadlock",
        "eldenring.exe" => "ELDEN RING",
        "nms.exe" => "No Man’s Sky",
        "vrchat.exe" => "VRChat",
        "witcher3.exe" => "The Witcher 3",
        "rdr2.exe" => "Red Dead Redemption 2",
        "rustclient.exe" => "Rust",
        "terraria.exe" => "Terraria",
        "starrail.exe" => "Honkai: Star Rail",
        "wow.exe" => "World of Warcraft",
        "wowclassic.exe" => "World of Warcraft Classic",
        "pathofexile.exe" => "Path of Exile",
        "dontstarve_steam_x64.exe" => "Don't Starve Together",
        "bf6.exe" => "Battlefield 6",
        "fortniteclient-win64-shipping.exe" => "Fortnite",
        "valorant-win64-shipping.exe" => "VALORANT",
        "overwatch.exe" => "Overwatch",
        "league of legends.exe" => "League of Legends",
        "tftclient-win64-shipping.exe" => "Teamfight Tactics",
        "infamous second son.exe" => "inFAMOUS Second Son",
        "tsonic_win.exe" => "Sonic Heroes",
        "unleashedrecomp.exe" => "Sonic Unleashed",
        "minecraft.windows.exe" => "Minecraft",
        "xdt.exe" => "Heartopia",
        "palworld-win64-shipping.exe" => "Palworld",
        "super animal royale.exe" => "Super Animal Royale",
        "genshinimpact.exe" => "Genshin Impact",
        "rocketleague.exe" => "Rocket League",
        "gta5.exe" | "gta5_enhanced.exe" => "Grand Theft Auto V",
        "cs2.exe" => "Counter-Strike 2",
        "dota2.exe" => "Dota 2",
        "r5apex.exe" => "Apex Legends",
        _ => return None,
    })
}
pub fn push(out: &mut Vec<Game>, game: Game) {
    if let Some(old) = out
        .iter_mut()
        .find(|g| crate::model::same_exe(&g.exe, &game.exe))
    {
        if old.icon.0 == 0 {
            old.icon = game.icon;
        }
    } else {
        out.push(game);
    }
}
fn game_evidence(p: &Path) -> bool {
    let Some(dir) = p.parent() else { return false };
    let exe = name(p).to_lowercase();
    let stem = p.file_stem().unwrap_or_default().to_string_lossy();
    let data = dir.join(format!("{stem}_Data"));
    exe.ends_with("-shipping.exe")
        || exe.ends_with("-wingdk-shipping.exe")
        || (dir.join("UnityPlayer.dll").is_file()
            && data.join("globalgamemanagers").is_file()
            && data.join("level0").is_file())
        || (p.with_extension("pck").is_file() && !exe.contains("godot"))
        || dir.join("RPG_RT.ldb").is_file()
        || dir.join("www/data/System.json").is_file()
        || (dir.join("renpy").is_dir() && dir.join("game").is_dir())
        || dir.join("gameinfo.txt").is_file()
        || (dir.join("steam_api64.dll").is_file()
            && dir.join("steam_appid.txt").is_file()
            && !exe.contains("tool"))
}
fn reg_paths(machine: bool, key: &str, field: &str) -> Vec<PathBuf> {
    use crate::platform::wide;
    use std::ptr::null_mut;
    use windows_sys::Win32::System::Registry::*;
    let mut result = vec![];
    let field = wide(field);
    unsafe {
        let mut root = null_mut();
        if RegOpenKeyExW(
            if machine {
                HKEY_LOCAL_MACHINE
            } else {
                HKEY_CURRENT_USER
            },
            wide(key).as_ptr(),
            0,
            KEY_READ,
            &mut root,
        ) != 0
        {
            return result;
        }
        for i in 0..4096 {
            let mut sub = [0u16; 256];
            let mut len = 256;
            if RegEnumKeyExW(
                root,
                i,
                sub.as_mut_ptr(),
                &mut len,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            ) != 0
            {
                break;
            }
            let mut data = [0u16; 2048];
            let mut size = 4096;
            if RegGetValueW(
                root,
                sub.as_ptr(),
                field.as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                data.as_mut_ptr().cast(),
                &mut size,
            ) == 0
            {
                let path = PathBuf::from(String::from_utf16_lossy(
                    &data[..data.iter().position(|c| *c == 0).unwrap_or(2048)],
                ));
                if local(&path) {
                    result.push(path)
                }
            }
        }
        RegCloseKey(root);
    }
    result
}
pub fn java_game(path: &str) -> bool {
    let path = path.to_lowercase().replace('/', "\\");
    path.ends_with("\\javaw.exe")
        && (path.contains("\\.minecraft\\runtime\\")
            || path
                .contains("\\microsoft.4297127d64ec6_8wekyb3d8bbwe\\localcache\\local\\runtime\\")
            || path.contains("\\prismlauncher\\java\\"))
}
pub fn foreground_game(p: &Path) -> Option<Game> {
    if !local(p) || rank("", name(p)).is_none() || !p.is_file() {
        return None;
    }
    let exe = name(p);
    let path = p.to_string_lossy().to_lowercase();
    if !game_evidence(p)
        && ![
            "\\xboxgames\\",
            "\\ea games\\",
            "\\gog games\\",
            "\\ubisoft game launcher\\games\\",
            "\\origin games\\",
            "\\riot games\\",
        ]
        .iter()
        .any(|s| path.contains(s))
    {
        return None;
    }
    let title = p.file_stem()?.to_str()?.split("-Win64-Shipping").next()?;
    Some(Game {
        name: title.replace('_', " "),
        exe: exe.into(),
        icon: Icon::read(p),
    })
}
fn installed_history(out: &mut Vec<Game>) {
    for (key, field, source) in [
        (
            r"SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs",
            "InstallDir",
            "Ubisoft",
        ),
        (r"SOFTWARE\WOW6432Node\GOG.com\Games", "path", "GOG"),
        (r"SOFTWARE\GOG.com\Games", "path", "GOG"),
        (r"SOFTWARE\WOW6432Node\EA Games", "Install Dir", "EA"),
        (r"SOFTWARE\WOW6432Node\Origin Games", "Install Dir", "EA"),
    ] {
        for dir in reg_paths(true, key, field) {
            add(out, &dir, name(&dir), source, None)
        }
    }
    for p in reg_paths(
        false,
        r"System\GameConfigStore\Children",
        "MatchedExeFullPath",
    ) {
        if !p.is_file() {
            continue;
        }
        if java_game(&p.to_string_lossy()) {
            push(out, running("minecraft-java.exe").unwrap());
            continue;
        }
        if let Some(mut game) = running(name(&p)) {
            game.icon = Icon::read(&p);
            push(out, game)
        } else if let Some(game) = foreground_game(&p) {
            push(out, game)
        }
    }
}
fn add(
    found: &mut Vec<Game>,
    root: &Path,
    title: &str,
    source: &'static str,
    preferred: Option<&str>,
) {
    if title.is_empty()
        || title.chars().any(char::is_control)
        || !local(root)
        || title.to_lowercase().ends_with(" launcher")
    {
        return;
    }
    if let Some(path) = best(root, title, preferred) {
        let exe = name(&path).to_string();
        if !matches!(
            source,
            "Steam" | "GOG" | "Ubisoft" | "EA" | "Battle.net" | "Xbox" | "Epic manifest" | "Riot"
        ) && recognized(&exe).is_none()
            && !game_evidence(&path)
        {
            return;
        }
        let name = recognized(&exe).unwrap_or(title).replace(['™', '®'], "");
        if found.len() < 256 {
            push(
                found,
                Game {
                    name,
                    exe,
                    icon: Icon::read(&path),
                },
            );
        } else {
            push(
                found,
                Game {
                    name,
                    exe,
                    icon: Icon::default(),
                },
            );
        }
    }
}
// Only accept the Game type in the local Steam appinfo cache. Unknown
// versions are skipped, rather than presenting utilities as games.
fn is_game_record(bytes: &[u8]) -> bool {
    if bytes.len() < 15
        || !bytes.starts_with(&[2, 1, 0, 0, 0])
        || bytes[9..15] != [0, 2, 0, 0, 0, 1]
    {
        return false;
    }
    let Some(name) = bytes.get(19..) else {
        return false;
    };
    let Some(n) = name.iter().take(1024).position(|&v| v == 0) else {
        return false;
    };
    name.get(n + 1) == Some(&1)
        && name
            .get(n + 6..n + 11)
            .is_some_and(|t| t.eq_ignore_ascii_case(b"Game\0"))
}
fn steam_types(root: &Path) -> std::collections::HashSet<u32> {
    let mut ids = std::collections::HashSet::new();
    for f in entries(&root.join("appcache/appinfo"))
        .filter(|p| name(p).starts_with("appinfo_") && name(p).ends_with(".vdf"))
        .take(256)
    {
        if !fs::symlink_metadata(&f).is_ok_and(|m| m.is_file() && m.len() <= 8_388_608) {
            continue;
        }
        let Ok(bytes) = fs::read(f) else { continue };
        if !bytes.starts_with(&[0x2a, 0x44, 0x56, 0x07]) {
            continue;
        }
        for (pos, _) in bytes.iter().enumerate().filter(|(_, b)| **b == 2) {
            if is_game_record(&bytes[pos..]) {
                ids.insert(u32::from_le_bytes(
                    bytes[pos + 5..pos + 9].try_into().unwrap(),
                ));
            }
        }
    }
    ids
}
fn razer_signatures() -> Vec<Game> {
    let root =
        PathBuf::from(std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into()))
            .join("Razer/GameManager3/Data");
    let mut out = Vec::new();
    if !local(&root) {
        return out;
    }
    for file in entries(&root)
        .filter(|p| name(p).starts_with("rzr_"))
        .flat_map(|p| entries(&p))
        .filter(|p| name(p).starts_with("UserGameList_") && name(p).ends_with(".xml"))
        .take(40)
    {
        let Some(data) = small(&file) else { continue };
        let Ok(xml) = roxmltree::Document::parse(&data) else {
            continue;
        };
        for g in xml
            .descendants()
            .filter(|n| n.has_tag_name("GameSignature"))
        {
            let field = |key: &str| {
                g.children()
                    .find(|n| n.has_tag_name(key))
                    .and_then(|n| n.text())
                    .map(str::trim)
                    .unwrap_or("")
            };
            let title = field("DisplayName");
            if title.is_empty() || title.chars().any(char::is_control) {
                continue;
            }
            let exe = ["RunningExe", "DefaultExe", "DefaultFolderExe"]
                .iter()
                .map(|k| name(Path::new(field(k))))
                .find(|e| rank(title, e).is_some());
            if let Some(exe) = exe {
                // The Minecraft.exe entry is the launcher. The actual game is matched separately.
                if recognized(exe).is_none()
                    && [
                        "cemu.exe",
                        "soundpad.exe",
                        "obs64.exe",
                        "discord.exe",
                        "chrome.exe",
                        "firefox.exe",
                        "steam.exe",
                        "msedge.exe",
                    ]
                    .iter()
                    .any(|v| v.eq_ignore_ascii_case(exe))
                {
                    continue;
                }
                if exe.eq_ignore_ascii_case("Minecraft.exe")
                    || ["javaw.exe", "java.exe", "explorer.exe", "cmd.exe"]
                        .iter()
                        .any(|v| v.eq_ignore_ascii_case(exe))
                {
                    continue;
                }
                push(
                    &mut out,
                    Game {
                        name: title.replace(['™', '®'], ""),
                        exe: exe.into(),
                        icon: Icon::default(),
                    },
                );
            }
        }
    }
    out
}
pub fn running(exe: &str) -> Option<Game> {
    recognized(exe).map(|title| Game {
        name: title.into(),
        exe: exe.to_owned(),
        icon: Icon::default(),
    })
}
fn steam(found: &mut Vec<Game>) {
    let steam = steam_root();
    let ids = steam_types(&steam);
    let folders = small(&steam.join("steamapps/libraryfolders.vdf")).unwrap_or_default();
    let mut roots = vec![steam];
    for root in values(&folders, "path").take(40) {
        let root = PathBuf::from(root);
        if local(&root) && !roots.contains(&root) {
            roots.push(root)
        }
    }
    for lib in roots {
        let apps = lib.join("steamapps");
        for file in entries(&apps)
            .filter(|v| name(v).starts_with("appmanifest_") && name(v).ends_with(".acf"))
        {
            let Some(v) = small(&file) else { continue };
            let Some(dir) = values(&v, "installdir").next() else {
                continue;
            };
            if dir.contains(['/', '\\', ':']) || dir == ".." || dir.is_empty() {
                continue;
            }
            let title = values(&v, "name").next().unwrap_or_else(|| dir.clone());
            if values(&v, "appid")
                .next()
                .and_then(|id| id.parse::<u32>().ok())
                .is_some_and(|id| ids.contains(&id))
            {
                add(found, &apps.join("common").join(dir), &title, "Steam", None)
            } else if ids.is_empty() {
                add(
                    found,
                    &apps.join("common").join(dir),
                    &title,
                    "Cache unavailable",
                    None,
                )
            }
        }
    }
}
pub fn discover() -> Vec<Game> {
    let mut out = vec![];
    steam(&mut out);
    installed_history(&mut out);
    if let Some(home) = std::env::var_os("APPDATA") {
        let versions = PathBuf::from(home).join(".minecraft/versions");
        if local(&versions)
            && entries(&versions).any(|p| p.join(format!("{}.jar", name(&p))).is_file())
        {
            push(&mut out, running("minecraft-java.exe").unwrap())
        }
    }
    if let Some(local_app) = std::env::var_os("LOCALAPPDATA") {
        let root = PathBuf::from(local_app).join("Roblox/Versions");
        if local(&root) {
            for p in entries(&root) {
                if p.join("RobloxPlayerBeta.exe").is_file() {
                    add(
                        &mut out,
                        &p,
                        "Roblox",
                        tr!("Local", "Локально"),
                        Some("RobloxPlayerBeta.exe"),
                    );
                    break;
                }
            }
        }
    }
    for g in razer_signatures() {
        push(&mut out, g)
    }
    let epic =
        PathBuf::from(std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into()))
            .join("Epic/EpicGamesLauncher/Data/Manifests");
    if local(&epic) {
        for file in entries(&epic).filter(|v| name(v).ends_with(".item")) {
            let Some(data) = small(&file) else { continue };
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&data) else {
                continue;
            };
            if let (Some(dir), Some(title), Some(exe)) = (
                v["InstallLocation"].as_str(),
                v["DisplayName"].as_str(),
                v["LaunchExecutable"].as_str(),
            ) {
                let tags = v["AppCategories"].as_array();
                if v["bIsIncompleteInstall"] == true
                    || v["bIsApplication"] == false
                    || tags.is_some_and(|a| {
                        a.iter().any(|x| {
                            matches!(
                                x.as_str(),
                                Some(
                                    "plugins"
                                        | "engines"
                                        | "editors"
                                        | "mods"
                                        | "dlc"
                                        | "applications"
                                )
                            )
                        })
                    })
                {
                    continue;
                }
                let source = if tags.is_some_and(|a| a.iter().any(|x| x == "games" || x == "game"))
                {
                    "Epic manifest"
                } else {
                    "Epic Games"
                };
                add(&mut out, Path::new(dir), title, source, Some(exe))
            }
        }
    }
    for drive in b'C'..=b'Z' {
        let home = PathBuf::from(format!("{}:\\", drive as char));
        if unsafe {
            windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(
                crate::platform::wide(&home.to_string_lossy()).as_ptr(),
            )
        } != 3
        {
            continue;
        }
        for (folder, source) in [
            ("Riot Games", "Riot"),
            ("Games/Riot Games", "Riot"),
            ("XboxGames", "Xbox"),
            ("Program Files/Epic Games", "Epic Games"),
            ("Epic Games", "Epic Games"),
            ("GOG Games", "GOG"),
            ("Program Files/EA Games", "EA"),
            ("EA Games", "EA"),
            ("Games/EA Games", "EA"),
            ("Program Files (x86)/Origin Games", "EA"),
            ("Origin Games", "EA"),
            (
                "Program Files (x86)/Ubisoft/Ubisoft Game Launcher/games",
                "Ubisoft",
            ),
            ("Ubisoft/Ubisoft Game Launcher/games", "Ubisoft"),
            ("Program Files (x86)/GOG Galaxy/Games", "GOG"),
            ("Games/GOG Games", "GOG"),
            ("Games/Epic Games", "Epic Games"),
            ("Games/Battle.net", "Battle.net"),
            ("Battle.net/Games", "Battle.net"),
            ("Игры", tr!("Local", "Локально")),
            ("Games", tr!("Local", "Локально")),
        ] {
            for dir in entries(&home.join(folder)) {
                let n = name(&dir);
                if !matches!(
                    n,
                    "Riot Client"
                        | "Riot Games"
                        | "steamapps"
                        | "Launcher"
                        | "GameSave"
                        | "Shaders"
                        | "DirectX"
                        | "Redist"
                ) {
                    add(&mut out, &dir, n, source, None);
                }
            }
        }
    }
    out.sort_by_key(|g| g.name.to_lowercase());
    out
}
// Keep existing indices stable while the background scan is completing.
// An open menu or a pressed "+" still refers to the original executable.
pub fn include_linked(games: &mut Vec<Game>, book: &Book) {
    for exe in book.profiles.iter().flat_map(|p| &p.apps) {
        if let Some(game) = running(exe) {
            push(games, game);
        }
    }
}
pub const PROFILE_PAGE: usize = 5;
pub fn profile_games(games: &[Game], book: &Book, profile: usize, text: &str) -> Vec<usize> {
    let q = normalized(text);
    let mut found: Vec<_> = games
        .iter()
        .enumerate()
        .filter(|(_, g)| {
            q.is_empty()
                || normalized(&g.name).contains(&q)
                || normalized(&g.exe).contains(&q)
                || g.linked(book)
                    .is_some_and(|i| normalized(&book.profiles[i].name).contains(&q))
        })
        .map(|(i, _)| i)
        .collect();
    found.sort_by_cached_key(|&i| {
        (
            games[i].linked(book) != Some(profile),
            games[i].name.to_lowercase(),
        )
    });
    found
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn game_filter_and_priority() {
        let b = Book::fixture();
        let games = vec![
            running("dota2.exe").unwrap(),
            running("Overwatch.exe").unwrap(),
            running("bf6.exe").unwrap(),
        ];
        assert_eq!(profile_games(&games, &b, 0, ""), vec![2, 0, 1]);
        assert_eq!(profile_games(&games, &b, 0, "dOTa 2"), vec![0]);
        assert_eq!(profile_games(&games, &b, 0, "bf6"), vec![2]);
        assert!(profile_games(&games, &b, 0, "zzz").is_empty());
    }
    #[test]
    fn installed_and_portable() {
        assert!(java_game(r"C:\Games\.minecraft\runtime\java\bin\javaw.exe"));
        assert!(!java_game(r"C:\Other\Java\bin\javaw.exe"));
        let root = std::env::temp_dir().join(format!("pulse-game-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let exe = root.join("UnknownTitle.exe");
        let data = root.join("UnknownTitle.pck");
        fs::write(&exe, b"").unwrap();
        assert!(foreground_game(&exe).is_none());
        fs::write(&data, b"").unwrap();
        let mut out = vec![];
        add(&mut out, &root, "Unknown title", "Локально", None);
        assert_eq!(out.len(), 1);
        push(&mut out, foreground_game(&exe).unwrap());
        assert_eq!(out.len(), 1);
        fs::remove_file(data).unwrap();
        fs::remove_file(exe).unwrap();
        fs::remove_dir(root).unwrap();
    }
    #[test]
    fn library_and_ranking() {
        assert!(running("Cemu.exe").is_none() && running("Soundpad.exe").is_none());
        assert!(running("XDT.exe").is_some());
        assert!(is_game_record(
            b"\x02\x01\0\0\0abcd\0\x02\0\0\0\x01nameGame name\0\x01typeGame\0"
        ));
        assert!(!is_game_record(
            b"\x02\x01\0\0\0abcd\0\x02\0\0\0\x01nameUtility\0\x01typeApplication\0"
        ));
        assert_eq!(
            values(r#""path"    "D:\\SteamLibrary""#, "path")
                .next()
                .unwrap(),
            r"D:\SteamLibrary"
        );
        assert!(rank("Fortnite", "FortniteLauncher.exe").is_none());
        assert!(
            rank("Fortnite", "FortniteClient-Win64-Shipping.exe")
                > rank("Fortnite", "Fortnite.exe")
        );
        assert!(rank("Noita", "noita.exe") > rank("Noita", "noita_dev.exe"));
        assert!(!local(Path::new(r"\\remote\share\test")));
    }
    #[test]
    #[ignore = "Local game inventory"]
    fn inventory() {
        let list = discover();
        for g in &list {
            println!("{} | {} | icon {}", g.name, g.exe, g.icon.0 != 0);
        }
        assert!(!list.is_empty());
        assert!(!list.iter().any(|g| matches!(
            g.exe.as_str(),
            "Soundpad.exe" | "Cemu.exe" | "Minecraft.exe" | "Launcher.exe"
        )));
        assert!(list.iter().any(|g| g.exe == "bf6.exe"));
        assert!(list.iter().any(|g| g.exe == "Overwatch.exe"));
    }
}
