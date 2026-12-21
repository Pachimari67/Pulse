//! Import and export of DeathAdder V2 X profiles. Nothing in a profile file
//! is executed. Decode each selection separately, then reuse Book::import.
use crate::model::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value as V};
use std::{fs, path::Path};
pub type Choices = Vec<(String, Result<Bundle>)>;

fn key(s: &str) -> Result<u16> {
    let upper = s.to_ascii_uppercase();
    let v = upper.strip_prefix("KEY_").unwrap_or(&upper);
    let table = [
        ("1234567890", 2u16),
        ("QWERTYUIOP", 16),
        ("ASDFGHJKL", 30),
        ("ZXCVBNM", 44),
    ];
    if v.len() == 1 {
        for (letters, first) in table {
            if let Some(i) = letters.find(v) {
                return Ok(first + i as u16);
            }
        }
    }
    if let Some(f) = v.strip_prefix('F').and_then(|s| s.parse::<u16>().ok()) {
        match f {
            1..=10 => return Ok(58 + f),
            11 | 12 => return Ok(76 + f),
            _ => {}
        }
    }
    Ok(match v {
        "ESCAPE" | "ESC" => 1,
        "TAB" => 15,
        "ENTER" | "RETURN" => 28,
        "SPACE" => 57,
        "BACKSPACE" => 14,
        "LEFT_CTRL" | "LCTRL" | "CTRL" | "CONTROL" | "LEFT_CONTROL" => 29,
        "RIGHT_CTRL" | "RIGHT_CONTROL" => 285,
        "LEFT_SHIFT" | "SHIFT" | "LSHIFT" => 42,
        "RIGHT_SHIFT" => 54,
        "LEFT_ALT" | "ALT" | "LALT" => 56,
        "RIGHT_ALT" => 312,
        "LEFT_GUI" | "WIN" | "LEFT_WINDOWS" => 347,
        "RIGHT_GUI" => 348,
        "CAPS_LOCK" => 58,
        "UP" | "UP_ARROW" => 328,
        "DOWN" | "DOWN_ARROW" => 336,
        "LEFT" | "LEFT_ARROW" => 331,
        "RIGHT" | "RIGHT_ARROW" => 333,
        "HOME" => 327,
        "END" => 335,
        "DELETE" => 339,
        "INSERT" => 338,
        "PAGE_UP" => 329,
        "PAGE_DOWN" => 337,
        "NUMPAD_0" => 82,
        "NUMPAD_1" => 79,
        "NUMPAD_2" => 80,
        "NUMPAD_3" => 81,
        "NUMPAD_4" => 75,
        "NUMPAD_5" => 76,
        "NUMPAD_6" => 77,
        "NUMPAD_7" => 71,
        "NUMPAD_8" => 72,
        "NUMPAD_9" => 73,
        "MINUS" => 12,
        "EQUAL" | "EQUALS" => 13,
        "LEFT_BRACKET" => 26,
        "RIGHT_BRACKET" => 27,
        "COMMA" => 51,
        "PERIOD" => 52,
        "SLASH" => 53,
        "BACKSLASH" => 43,
        "SEMICOLON" => 39,
        _ => {
            return Err(tr_format!(
                "Unsupported key “{s}”.",
                "Клавиша «{s}» не поддерживается."
            ))
        }
    })
}
fn required<'a>(v: &'a V, k: &str) -> Result<&'a str> {
    v[k].as_str().ok_or_else(|| {
        tr_format!(
            "Missing Synapse profile field {k}.",
            "В профиле Synapse отсутствует поле {k}."
        )
    })
}
fn number(v: &V) -> Result<u16> {
    v.as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .or_else(|| v.as_str()?.parse().ok())
        .ok_or(
            tr!(
                "Invalid number in Synapse profile.",
                "Неверное число в профиле Synapse."
            )
            .into(),
        )
}
fn mapping(m: &V, i: usize) -> Result<Action> {
    let ty = required(m, "outputType")?;
    Ok(match ty {
        "defaultGroup" | "default" => Action::Default,
        "disableGroup" => Action::Off,
        "hyperShiftGroup" => Action::Shift,
        "mouseGroup" => {
            let a = required(&m["mouseGroup"], "mouseAssignment")?;
            let mouse = match a {
                "LeftClick" | "Left" => 1,
                "RightClick" | "Right" => 2,
                "MiddleClick" | "Middle" => 3,
                "Previous" | "Back" => 4,
                "Next" | "Forward" => 5,
                "DoubleClick" => return Ok(Action::Double),
                "ScrollUp" => return Ok(Action::Scroll(120)),
                "ScrollDown" => return Ok(Action::Scroll(-120)),
                "ScrollLeft" => return Ok(Action::Horizontal(-120)),
                "ScrollRight" => return Ok(Action::Horizontal(120)),
                _ => {
                    return Err(tr_format!(
                        "Unsupported mouse action “{a}”.",
                        "Действие мыши «{a}» не поддерживается."
                    ))
                }
            };
            if (2..=6).contains(&i) && [4, 5, 3, 2, 1][i - 2] == mouse {
                Action::Default
            } else {
                Action::Mouse(mouse)
            }
        }
        "sensitivityGroup" => match required(&m[ty], "sensitivityAssignment")? {
            "DPI_CycleUp" => Action::Dpi(0),
            "DPI_OnTheFly" => Action::DpiWheel,
            "DPI_Up" => Action::Dpi(1),
            "DPI_Down" => Action::Dpi(-1),
            "SensitivityClutch" => Action::Clutch(number(&m[ty]["x"])?),
            _ => return Err(tr!("Unknown DPI assignment.", "Неизвестное назначение DPI.").into()),
        },
        "keyboardGroup" => {
            let group = &m[ty];
            let mut keys = Vec::new();
            if let Some(mods) = group["modifiers"].as_array() {
                for modifier in mods {
                    keys.push(key(modifier
                        .as_str()
                        .ok_or(tr!("Invalid modifier.", "Неверный модификатор."))?)?);
                }
            }
            keys.push(key(required(group, "key")?)?);
            Action::Keys(keys)
        }
        "multimediaGroup" | "multiMediaGroup" | "mediaGroup" => Action::Media(
            [
                "multimediaAssignment",
                "multiMediaAssignment",
                "mediaAssignment",
                "key",
            ]
            .into_iter()
            .find_map(|k| media(&m[ty][k]))
            .ok_or(tr!(
                "Unknown media action.",
                "Неизвестное действие мультимедиа."
            ))?,
        ),
        "textGroup" | "textFunctionGroup" => Action::Text(required(&m[ty], "text")?.into()),
        "macroGroup" => {
            let group = &m[ty];
            let name = required(group, "name")?;
            let mode = match required(group, "macroPlaybackOption")? {
                "ContinuousHeld" | "WhilePressed" => Mode::Hold,
                "ContinuousToggle" | "Toggle" => Mode::Toggle,
                "Once" => Mode::Once,
                "Multiple" | "Repeat" | "MultipleTimes" => {
                    Mode::Count(number(&group["repeatCount"])?)
                }
                other => {
                    return Err(tr_format!(
                        "Unknown macro mode “{other}”.",
                        "Неизвестный режим макроса «{other}»."
                    ))
                }
            };
            Action::Macro(name.into(), mode)
        }
        _ => {
            return Err(tr_format!(
                "Unsupported assignment “{ty}”. The profile was not changed.",
                "Назначение «{ty}» не поддерживается. Профиль не изменён."
            ))
        }
    })
}
fn profile(v: &V, macros: &[Macro]) -> Result<Bundle> {
    let mut p = Profile::new(required(v, "name")?.to_owned());
    let levels = &v["dpiStages"];
    if let Some(arr) = levels["stages"].as_array() {
        if arr.is_empty() || arr.len() > 5 {
            return Err(tr!(
                "1 to 5 DPI stages supported.",
                "Поддерживается от 1 до 5 уровней DPI."
            )
            .into());
        }
        p.count = if levels["count"].is_null() {
            arr.len()
        } else {
            number(&levels["count"])? as usize
        };
        if p.count > arr.len() {
            return Err(tr!("Missing DPI values.", "Не хватает значений DPI.").into());
        }
        p.stage = number(&levels["active"])?.checked_sub(1).ok_or(tr!(
            "DPI stage numbering must start at 1.",
            "Номер уровня DPI должен начинаться с 1."
        ))? as usize;
        p.stages_on = levels["enable"].as_bool().unwrap_or(true);
        for (i, d) in arr.iter().enumerate() {
            if d["independent"].as_bool() == Some(true) {
                p.y_stages[i] = Some(number(&d["y"])?);
            }
            p.stages[i] = number(&d["x"])?;
        }
    } else {
        p.stages[0] = number(&v["dpi"]["x"])?;
        if v["dpi"]["independent"].as_bool() == Some(true) {
            p.y_stages[0] = Some(number(&v["dpi"]["y"])?);
        }
        p.stage = 0;
        p.count = 1;
        p.stages_on = false;
    }
    p.rate = number(if v["pollingRateWireless"].is_null() {
        &v["pollingRate"]
    } else {
        &v["pollingRateWireless"]
    })?;
    let mut used = Vec::<Macro>::new();
    for m in v["mappings"].as_array().ok_or(tr!(
        "Missing Synapse mouse button mappings.",
        "Нет назначений кнопок мыши Synapse."
    ))? {
        let input = required(m, "inputID")?;
        let i = match input {
            "DKM_M_01" => 0,
            "DKM_M_02" => 1,
            "Button4" => 2,
            "Button5" => 3,
            "Button3" | "ScrollButton" => 4,
            "Button2" | "RightClick" => 5,
            "Button1" | "LeftClick" => 6,
            "ScrollUp" | "WheelUp" => 7,
            "ScrollDown" | "WheelDown" => 8,
            _ => {
                return Err(tr_format!(
                    "DeathAdder V2 X has no “{input}” button.",
                    "Кнопка «{input}» отсутствует у DeathAdder V2 X."
                ))
            }
        };
        let layer = m["isHyperShift"].as_bool().unwrap_or(false) as usize;
        let a = mapping(m, i)?;
        if let Action::Macro(name, _) = &a {
            let mac = macros
                .iter()
                .rev()
                .find(|m| m.name == *name)
                .ok_or_else(|| {
                    tr_format!(
                        "Import “{name}” in the Macros tab first.",
                        "Сначала импортируйте макрос «{name}» на вкладке «Макросы»."
                    )
                })?;
            if !used.contains(mac) {
                used.push(mac.clone());
            }
        }
        p.binds[layer][i] = a;
    }
    p.validate(&used)?;
    Ok(Bundle {
        profile: p,
        macros: used,
    })
}
fn unpack(v: &V) -> Result<V> {
    if let Some(id) = v.get("productId").or_else(|| v.get("productID")) {
        if !id.is_null() && number(id)? != 156 {
            return Err(tr!(
                "Profile for a different model.",
                "Профиль предназначен для другой модели."
            )
            .into());
        }
    }
    if let Some(data) = v["payload"].as_str() {
        let bytes = STANDARD.decode(data.trim()).map_err(|_| {
            tr!(
                "Cannot read Synapse 4 profile data.",
                "Не удалось прочитать данные профиля Synapse 4."
            )
        })?;
        let mut item: V = serde_json::from_slice(&bytes).map_err(|_| {
            tr!(
                "Synapse 4 profile contains no JSON data.",
                "Внутри профиля Synapse 4 нет данных JSON."
            )
        })?;
        if item["profile"].is_object() {
            item = item["profile"].take();
        }
        if item.is_object() && item["name"].is_null() {
            item["name"] = v["name"].clone();
        }
        Ok(item)
    } else {
        Ok(v.clone())
    }
}
fn tokens(name: &str, values: &V) -> Result<Macro> {
    let mut steps = Vec::new();
    for v in values.as_array().ok_or(tr!(
        "Expected a list of actions.",
        "Ожидается список действий."
    ))? {
        if steps.len() >= LIMIT {
            return Err(tr!("Macro too large.", "Макрос слишком большой.").into());
        }
        let s = v
            .as_str()
            .ok_or(tr!("Invalid event.", "Неверное событие."))?;
        steps.push(match s {
            "L+" => Step::Mouse(1, true),
            "L-" => Step::Mouse(1, false),
            _ if s.starts_with('W') => Step::Delay(
                s[1..]
                    .parse()
                    .map_err(|_| tr!("Invalid delay.", "Неверная пауза."))?,
            ),
            _ if s.starts_with(['D', 'U']) => Step::Key(
                s[1..]
                    .parse()
                    .map_err(|_| tr!("Invalid key.", "Неверная клавиша."))?,
                s.starts_with('D'),
            ),
            _ => return Err(tr!("Unknown macro event.", "Неизвестное событие макроса.").into()),
        });
    }
    let m = Macro {
        name: name.into(),
        steps,
    };
    m.validate()?;
    Ok(m)
}
pub fn choices(data: &V, book: &Book) -> Result<Choices> {
    parse_choices(data, book, &mut vec![])
}
// Device exports carry profile GUIDs. Synapse keeps game associations separately.
fn game_links() -> Vec<(String, String)> {
    let Some(root) = std::env::var_os("LOCALAPPDATA") else {
        return vec![];
    };
    let root = Path::new(&root).join(r"Razer\RazerAppEngine\User Data\Logs");
    let mut logs: Vec<_> = (0..10)
        .filter_map(|i| {
            let name = if i == 0 {
                "profiles.log".to_string()
            } else {
                format!("profiles{i}.log")
            };
            let p = root.join(name);
            let meta = p.metadata().ok()?;
            (meta.len() <= 12_000_000).then_some((meta.modified().ok()?, p))
        })
        .collect();
    logs.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut links = None;
    let mut games = std::collections::HashMap::new();
    for (_, p) in logs {
        let Ok(bytes) = fs::read(p) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        for line in text.lines().rev() {
            let Some((_, json)) = line.split_once("linkedGamesReducer log ") else {
                continue;
            };
            if !["GAME_LIST", "LINKED_GAMES", "UPDATE_LINKED_DEVICES"]
                .iter()
                .any(|k| json.starts_with(&format!("{{\"type\":\"{k}\"")))
            {
                continue;
            }
            let Ok(val) = serde_json::from_str::<V>(json) else {
                continue;
            };
            let Some(rows) = val["payload"].as_array() else {
                continue;
            };
            if val["type"] == "GAME_LIST" {
                for row in rows {
                    let (Some(id), Some(path)) = (row["id"].as_str(), row["location"].as_str())
                    else {
                        continue;
                    };
                    let Some(exe) = Path::new(path).file_name().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    if !id.is_empty()
                        && exe.len() <= 300
                        && exe.to_ascii_lowercase().ends_with(".exe")
                        && !exe.contains([':', '/', '\\', '\0'])
                    {
                        games.entry(id.to_owned()).or_insert_with(|| exe.to_owned());
                    }
                }
            } else if links.is_none() {
                links = Some(rows.clone());
            }
        }
        if links.as_ref().is_some_and(|rows| {
            rows.iter()
                .all(|g| games.contains_key(g["gameID"].as_str().unwrap_or("")))
        }) {
            break;
        }
    }
    let mut result = vec![];
    for g in links.unwrap_or_default() {
        let Some(exe) = g["gameID"].as_str().and_then(|id| games.get(id)) else {
            continue;
        };
        for d in g["devices"].as_array().into_iter().flatten() {
            if number(&d["pid"]) == Ok(156) {
                if let Some(id) = d["profileID"].as_str().filter(|s| !s.is_empty()) {
                    result.push((id.to_owned(), exe.clone()));
                }
            }
        }
    }
    result
}
fn parse_choices(data: &V, book: &Book, unused: &mut Vec<Macro>) -> Result<Choices> {
    if let Some(id) = data.get("productId") {
        if !id.is_null() && number(id)? != 156 {
            return Err(tr!(
                "Profile for a different mouse model.",
                "Профиль другой модели мыши."
            )
            .into());
        }
    }
    let mut macros = book.macros.clone();
    if data["macros"].as_array().is_some_and(|v| !v.is_empty()) {
        macros.extend(embedded(data)?);
    }
    if let Some(map) = data["macros"].as_object() {
        if map.len() > 200 {
            return Err(tr!("Too many macros.", "Слишком много макросов.").into());
        }
        for (name, events) in map {
            macros.push(tokens(name, events)?);
        }
    }
    let profiles = data["profiles"]
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or_else(|| std::slice::from_ref(data));
    if profiles.is_empty() || profiles.len() > 200 {
        return Err(tr!("Select 1 to 200 profiles.", "Нужно от 1 до 200 профилей.").into());
    }
    let links = game_links();
    let choices: Choices = profiles
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let result = unpack(v).and_then(|p| {
                let mut pack = profile(&p, &macros)?;
                if let Some(id) = p["guid"].as_str() {
                    for (_, exe) in links
                        .iter()
                        .filter(|(guid, _)| guid.eq_ignore_ascii_case(id))
                    {
                        if !pack.profile.apps.iter().any(|a| same_exe(a, exe)) {
                            pack.profile.apps.push(exe.clone());
                            pack.profile.game_switch = true;
                        }
                    }
                }
                Ok(pack)
            });
            let name = result
                .as_ref()
                .map(|p| p.profile.name.clone())
                .unwrap_or_else(|_| {
                    v["name"]
                        .as_str()
                        .map(String::from)
                        .unwrap_or_else(|| tr_format!("Profile {}", "Профиль {}", i + 1))
                });
            (name, result)
        })
        .collect();
    unused.extend(macros.into_iter().skip(book.macros.len()).filter(|m| {
        !choices
            .iter()
            .filter_map(|(_, p)| p.as_ref().ok())
            .any(|b| b.macros.contains(m))
    }));
    Ok(choices)
}
#[derive(serde::Serialize, serde::Deserialize)]
pub struct LibraryExport {
    pulse_export: u8,
    profiles: Vec<Profile>,
    macros: Vec<Macro>,
}
pub fn library_export(book: &Book, profiles: bool) -> Result<(LibraryExport, bool)> {
    if !profiles && book.macros.is_empty() {
        return Err(tr!("No saved macros.", "Нет сохранённых макросов.").into());
    }
    let mut data = LibraryExport {
        pulse_export: 1,
        profiles: vec![],
        macros: vec![],
    };
    let mut omitted = false;
    if profiles {
        for (i, p) in book.profiles.iter().enumerate() {
            let part = book.bundle(i);
            omitted |= part.profile.binds != p.binds;
            data.profiles.push(part.profile);
        }
    }
    for m in &book.macros {
        if profiles
            && !data.profiles.iter().any(|p| {
                p.binds
                    .iter()
                    .flatten()
                    .any(|a| matches!(a,Action::Macro(n,_) if n==&m.name))
            })
        {
            continue;
        }
        let item = if m.steps.iter().any(|s| matches!(s, Step::Call(_))) {
            m.expand(&book.macros)?
        } else {
            m.clone()
        };
        item.portable().map_err(|e| format!("«{}» • {e}", m.name))?;
        item.validate()?;
        data.macros.push(item);
    }
    Ok((data, omitted))
}
fn library_read(data: V) -> Result<LibraryExport> {
    let pack: LibraryExport = serde_json::from_value(data).map_err(|_| {
        tr!(
            "Invalid Pulse export file.",
            "Неверный файл экспорта Pulse."
        )
    })?;
    if pack.pulse_export != 1 || pack.profiles.len() > 200 || pack.macros.len() > 200 {
        return Err(tr!(
            "Unsupported Pulse library.",
            "Неподдерживаемая библиотека Pulse."
        )
        .into());
    }
    for m in &pack.macros {
        m.portable()?;
        m.validate()?;
    }
    Ok(pack)
}
pub fn dropped(
    book: &Book,
    paths: &[std::path::PathBuf],
) -> Result<(Book, bool, Option<usize>, bool)> {
    let mut draft = book.clone();
    let mut profiles = vec![];
    let mut first = None;
    let mut review = false;
    let mut total = 0u64;
    // Load stand-alone macros first so that file order does not affect the
    // resolution of a Synapse profile's named references.
    for path in paths {
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        let meta = fs::metadata(path).map_err(|e| format!("«{file}» • {e}"))?;
        total = total.saturating_add(meta.len());
        if !meta.is_file() || total > 64 * 1024 * 1024 {
            return Err(tr!(
                "Select files totaling up to 64 MB.",
                "Выберите файлы общим размером до 64 МБ."
            )
            .into());
        }
        let ext = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        if !matches!(ext.as_str(), "xml" | "json" | "synapse4") {
            return Err(tr_format!(
                "“{file}” • Supported formats are .xml, .json and .synapse4.",
                "«{file}» • Поддерживаются .xml, .json и .synapse4."
            ));
        }
        if ext != "xml" {
            let data: V = read_json(path).map_err(|e| format!("«{file}» • {e}"))?;
            if data["profiles"].is_array() && data["format"].is_number() {
                let source: Book = serde_json::from_value(data).map_err(|_| {
                    tr_format!(
                        "“{file}” • Invalid Pulse library.",
                        "«{file}» • Неверная библиотека Pulse."
                    )
                })?;
                source.validate()?;
                let items = (0..source.profiles.len())
                    .map(|i| (source.profiles[i].name.clone(), Ok(source.bundle(i))))
                    .collect();
                profiles.push((path, items, source.macros));
                continue;
            }
            if data["profile"].is_object()
                || data["profiles"].as_array().is_some_and(|p| !p.is_empty())
                || data["dpiStages"].is_object()
                || (data["payload"].is_string() && unpack(&data)?["dpiStages"].is_object())
            {
                profiles.push((path, vec![], vec![]));
                continue;
            }
        }
        let macros = macro_file(path).map_err(|e| format!("«{file}» • {e}"))?;
        for m in macros {
            review |= m.needs_review();
            let name = merge_macro(&mut draft, &m).map_err(|e| format!("«{file}» • {e}"))?;
            if first.is_none() {
                first = draft.macros.iter().position(|m| m.name == name);
            }
            if draft.macros.len() > 200 {
                return Err(tr!(
                    "The library supports up to 200 macros.",
                    "В библиотеке может быть до 200 макросов."
                )
                .into());
            }
        }
    }
    let has_profiles = !profiles.is_empty();
    for (path, items, mut unused) in profiles {
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        let items = if items.is_empty() {
            read_import(path, &draft, &mut unused).map_err(|e| format!("«{file}» • {e}"))?
        } else {
            items
        };
        review |= unused.iter().any(Macro::needs_review)
            || items.iter().any(|(_, p)| {
                p.as_ref()
                    .is_ok_and(|b| b.macros.iter().any(Macro::needs_review))
            });
        merge_all(&mut draft, items, unused).map_err(|e| format!("«{file}» • {e}"))?;
    }
    draft.validate()?;
    Ok((draft, has_profiles, first, review))
}
pub fn read_import(path: &Path, book: &Book, unused: &mut Vec<Macro>) -> Result<Choices> {
    unused.clear();
    let v: V = read_json(path)?;
    if v.get("pulse_export").is_some() {
        let pack = library_read(v)?;
        if pack.profiles.is_empty() {
            return Err(tr!(
                "Import from the Macros tab.",
                "Выберите импорт на вкладке «Макросы»."
            )
            .into());
        }
        let items = pack
            .profiles
            .into_iter()
            .map(|profile| {
                let macros = pack
                    .macros
                    .iter()
                    .filter(|m| {
                        profile
                            .binds
                            .iter()
                            .flatten()
                            .any(|a| matches!(a,Action::Macro(n,_) if n==&m.name))
                    })
                    .cloned()
                    .collect();
                (profile.name.clone(), Ok(Bundle { profile, macros }))
            })
            .collect();
        return Ok(items);
    }
    if v.get("profile").is_some() && v.get("profiles").is_none() {
        let b: Bundle = serde_json::from_value(v).map_err(|_| {
            tr!(
                "Invalid Pulse profile file.",
                "Неверный файл профиля Pulse."
            )
        })?;
        return Ok(vec![(b.profile.name.clone(), Ok(b))]);
    }
    let mut choices = parse_choices(&v, book, unused)?;
    if choices.len() == 1 {
        if let Ok(pack) = &mut choices[0].1 {
            pack.macros.append(unused);
        }
    }
    Ok(choices)
}
fn copy_name(old: &str, incoming: &str) -> bool {
    if old == incoming {
        return true;
    }
    let Some((base, n)) = old.strip_suffix(')').and_then(|s| s.rsplit_once(" (")) else {
        return false;
    };
    base == incoming.chars().take(42).collect::<String>()
        && n.parse::<usize>().is_ok_and(|i| i >= 2)
}
fn merge_macro(book: &mut Book, m: &Macro) -> Result<String> {
    m.portable()?;
    m.validate()?;
    if let Some(prev) = book
        .macros
        .iter()
        .find(|p| p.steps == m.steps && copy_name(&p.name, &m.name))
    {
        return Ok(prev.name.clone());
    }
    let name = unique(&m.name, book.macros.iter().map(|v| v.name.as_str()));
    book.macros.push(Macro {
        name: name.clone(),
        steps: m.steps.clone(),
    });
    Ok(name)
}
// Work on a draft so a bad profile never changes the active library.
pub fn merge_all(book: &mut Book, items: Choices, unused: Vec<Macro>) -> Result<()> {
    let mut draft = book.clone();

    for (label, item) in items {
        let mut pack = item.map_err(|e| format!("«{label}»: {e}"))?;
        let mut renames = std::collections::HashMap::new();
        for m in &mut pack.macros {
            let original = m.name.clone();
            m.name = merge_macro(&mut draft, m)?;
            renames.insert(original, m.name.clone());
        }
        for a in pack.profile.binds.iter_mut().flatten() {
            if let Action::Macro(n, _) = a {
                if let Some(new) = renames.get(n) {
                    *n = new.clone()
                }
            }
        }
        // Re-importing an unchanged device profile must not duplicate it or
        // displace another owner. Add missing links, preserving local choices.
        if let Some(i) = draft.profiles.iter().position(|old| {
            if !copy_name(&old.name, &pack.profile.name) {
                return false;
            }
            let mut p = pack.profile.clone();
            p.name.clone_from(&old.name);
            p.apps.clone_from(&old.apps);
            p.game_switch = old.game_switch;
            *old == p
        }) {
            for exe in &pack.profile.apps {
                if draft.owner(exe).is_none() {
                    draft.profiles[i].apps.push(exe.clone());
                    draft.profiles[i].game_switch |= pack.profile.game_switch;
                }
            }
            continue;
        }
        draft.import(pack).map_err(|e| format!("«{label}»: {e}"))?;
    }
    for m in unused {
        merge_macro(&mut draft, &m)?;
    }
    draft.current = book.current;
    draft.validate()?;
    *book = draft;
    Ok(())
}
pub fn local(book: &Book) -> Result<Choices> {
    let root = std::env::var_os("LOCALAPPDATA").ok_or(tr!(
        "Windows local folder unavailable.",
        "Нет локальной папки Windows."
    ))?;
    let path = Path::new(&root).join(r"Razer\RazerAppEngine\User Data\Logs");
    let mut logs: Vec<_> = fs::read_dir(path)
        .map_err(|_| {
            tr!(
                "No local Synapse 4 data. Choose a profile file.",
                "Нет локальных данных Synapse 4. Выберите файл профиля."
            )
        })?
        .flatten()
        .filter(|f| {
            let name = f.file_name();
            let n = name.to_string_lossy();
            n.starts_with("products_156_mw ") && n.ends_with(".log")
        })
        .filter_map(|f| {
            let m = f.metadata().ok()?;
            (m.is_file() && m.len() <= 16 * 1024 * 1024).then_some((m.modified().ok()?, f.path()))
        })
        .collect();
    logs.sort_unstable_by_key(|e| std::cmp::Reverse(e.0));
    for (_, path) in logs.into_iter().take(8) {
        let Ok(bytes) = fs::read(path) else { continue };
        let content = String::from_utf8_lossy(&bytes);
        for line in content
            .lines()
            .rev()
            .filter(|l| l.contains("curDeviceData ") && l.contains("\"dpiStages\""))
        {
            let Some((_, raw)) = line.split_once("curDeviceData ") else {
                continue;
            };
            let Ok(data) = serde_json::from_str::<V>(raw.trim()) else {
                continue;
            };
            if data["productId"] == 156
                && data["profiles"].as_array().is_some_and(|a| !a.is_empty())
            {
                return choices(&data, book);
            }
        }
    }
    Err(tr!(
        "No saved Synapse profiles for this mouse. Choose a .synapse4 file.",
        "У Synapse нет сохранённого списка профилей этой мыши. Выберите файл .synapse4."
    )
    .into())
}

fn embedded(data: &V) -> Result<Vec<Macro>> {
    let single = std::slice::from_ref(data);
    let entries = data["macros"].as_array().map_or(single, |v| v.as_slice());
    if entries.is_empty() || entries.len() > 3600 {
        return Err(tr!(
            "No macros or too many entries.",
            "Нет макросов или слишком много записей."
        )
        .into());
    }
    let mut macros = vec![];
    let mut ids = std::collections::HashMap::new();
    for entry in entries {
        let mut item = unpack(entry)?;
        let outer_id = item["guid"]
            .as_str()
            .or_else(|| entry["guid"].as_str())
            .map(str::to_owned);
        if item["macro"].is_object() {
            let name = item["name"].clone();
            item = item["macro"].take();
            if item["name"].is_null() {
                item["name"] = name;
            }
        }
        let m = from_events(&item)?;
        // A device export repeats the same macro for each profile that uses it.
        let idx = macros
            .iter()
            .position(|existing| existing == &m)
            .unwrap_or(macros.len());
        for k in [
            item["guid"].as_str(),
            outer_id.as_deref(),
            Some(m.name.as_str()),
        ]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        {
            if ids.insert(k.to_lowercase(), idx).is_some_and(|i| i != idx) {
                return Err(tr!(
                    "Ambiguous macro name or GUID.",
                    "Неоднозначное имя или GUID макроса."
                )
                .into());
            }
        }
        if idx == macros.len() {
            if idx >= 200 {
                return Err(tr!(
                    "More than 200 distinct macros in file.",
                    "В файле больше 200 разных макросов."
                )
                .into());
            }
            macros.push(m)
        }
    }
    resolve_calls(&macros, &ids)
}
fn resolve_calls(
    macros: &[Macro],
    ids: &std::collections::HashMap<String, usize>,
) -> Result<Vec<Macro>> {
    fn append(
        i: usize,
        macros: &[Macro],
        ids: &std::collections::HashMap<String, usize>,
        stack: &mut Vec<usize>,
        out: &mut Vec<Step>,
    ) -> Result<()> {
        if stack.contains(&i) || stack.len() >= 16 {
            return Err(tr!(
                "Circular reference or more than 16 nested macros.",
                "Циклическая ссылка или более 16 вложенных макросов."
            )
            .into());
        }
        stack.push(i);
        for &s in &macros[i].steps {
            if let Step::Review(7, n) = s {
                if let Some(&child) = ids.get(&n.text().to_lowercase()) {
                    append(child, macros, ids, stack, out)?;
                    continue;
                }
            }
            if out.len() >= LIMIT {
                return Err(tr!(
                    "Nested macro exceeds 8192 events.",
                    "Вложенный макрос больше 8192 событий."
                )
                .into());
            }
            out.push(s);
        }
        stack.pop();
        Ok(())
    }
    (0..macros.len())
        .map(|i| {
            let mut steps = vec![];
            append(i, macros, ids, &mut vec![], &mut steps)?;
            let m = Macro {
                name: macros[i].name.clone(),
                steps,
            };
            m.validate()?;
            if m.structured() {
                m.expand(&[])?;
            }
            Ok(m)
        })
        .collect()
}
pub fn macro_file(path: &Path) -> Result<Vec<Macro>> {
    if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("synapse4"))
    {
        let data: V = read_json(path)?;
        return embedded(&data);
    }
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("xml"))
    {
        let data: V = read_json(path)?;
        if data.get("pulse_export").is_some() {
            let macros = library_read(data)?.macros;
            if macros.is_empty() {
                return Err(tr!("No macros in file.", "В файле нет макросов.").into());
            }
            return Ok(macros);
        }
        if data["macroEvents"].is_array()
            || data["appEngine"]["events"].is_array()
            || data["macros"].is_array()
            || data["payload"].is_string()
        {
            return embedded(&data);
        }
        return Ok(vec![serde_json::from_value(data).map_err(|_| {
            tr!("Unknown macro format.", "Неизвестный формат макроса.")
        })?]);
    }
    let text = xml_text(path)?;
    let m = xml(&text)?;
    if !m.steps.iter().any(|s| matches!(s, Step::Review(7, _))) {
        return Ok(vec![m]);
    }
    let mut ids = std::collections::HashMap::new();
    let mut macros = vec![m];
    if let Some(id) = xml_id(&text) {
        ids.insert(id, 0);
    }
    // Only load matching GUIDs in adjacent XML exports. Never follow a path supplied by a macro.
    let mut rest = vec![];
    let mut budget = 16 * 1024 * 1024u64;
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten().take(4096) {
                let p = entry.path();
                if p == path
                    || !p.extension().is_some_and(|s| s.eq_ignore_ascii_case("xml"))
                    || !entry.file_type().is_ok_and(|t| t.is_file())
                {
                    continue;
                }
                let Ok(meta) = entry.metadata() else { continue };
                if meta.len() > budget {
                    continue;
                }
                budget -= meta.len();
                if let Ok(t) = xml_text(&p) {
                    if let Some(id) = xml_id(&t) {
                        rest.push((id, t));
                    }
                }
                if rest.len() >= 199 {
                    break;
                }
            }
        }
    }
    let mut i = 0;
    while i < macros.len() {
        let links = macros[i]
            .steps
            .iter()
            .filter_map(|s| {
                if let Step::Review(7, n) = s {
                    Some(n.text().to_lowercase())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        for id in links {
            if ids.contains_key(&id) {
                continue;
            }
            let mut found = rest.iter().filter(|(k, _)| k == &id);
            if let Some((_, t)) = found.next() {
                if found.next().is_some() {
                    return Err(tr!(
                        "Two XML files have the same GUID.",
                        "Два XML с одинаковым GUID."
                    )
                    .into());
                }
                let sub = xml(t)?;
                ids.insert(id, macros.len());
                macros.push(sub)
            }
        }
        i += 1;
    }
    let mut resolved = resolve_calls(&macros, &ids)?;
    Ok(vec![resolved.remove(0)])
}
fn xml_id(text: &str) -> Option<String> {
    let doc = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 200000,
        },
    )
    .ok()?;
    let id = doc
        .root_element()
        .children()
        .find(|n| n.has_tag_name("Guid"))?
        .text()?
        .trim();
    (id.len() <= 64 && !id.is_empty()).then(|| id.to_lowercase())
}
fn xml_text(path: &Path) -> Result<String> {
    if fs::metadata(path).map_err(|e| e.to_string())?.len() > 8 * 1024 * 1024 {
        return Err(tr!("XML exceeds 8 MB.", "XML больше 8 МБ.").into());
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let text = if bytes.starts_with(&[255, 254]) || bytes.starts_with(&[254, 255]) {
        if !bytes.len().is_multiple_of(2) {
            return Err(tr!("Truncated UTF-16 XML.", "Оборванный XML UTF-16.").into());
        }
        String::from_utf16(
            &bytes[2..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|a| u16::from_le_bytes([a[0], a[1]]))
                .collect::<Vec<_>>(),
        )
        .map_err(|_| tr!("Invalid UTF-16 encoding.", "Ошибка кодировки UTF-16."))?
    } else {
        String::from_utf8(bytes).map_err(|_| {
            tr!(
                "Choose UTF-8 or UTF-16 LE XML.",
                "Укажите XML в UTF-8 или UTF-16 LE."
            )
        })?
    };
    Ok(text.trim_start_matches('\u{feff}').to_owned())
}
fn xml(text: &str) -> Result<Macro> {
    let doc = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 200000,
        },
    )
    .map_err(|e| tr_format!("XML error. {e}", "Ошибка XML. {e}"))?;
    let root = doc.root_element();
    let attr = |key: &str| {
        root.children()
            .find(|x| x.has_tag_name(key))
            .and_then(|x| x.text())
            .unwrap_or("")
            .trim()
    };
    let v4 = attr("Version").starts_with('4')
        || root.descendants().any(|n| {
            n.has_tag_name("selected") || n.has_tag_name("isPairing") || n.has_tag_name("ScanCode")
        });
    let mut events = vec![];
    for event in root.descendants().filter(|n| n.has_tag_name("MacroEvent")) {
        let field = |k: &str| {
            event
                .descendants()
                .find(|x| x.has_tag_name(k) && !x.children().any(|c| c.is_element()))
                .and_then(|x| x.text())
        };
        let ty = event
            .children()
            .find(|x| x.has_tag_name("Type"))
            .and_then(|n| n.text())
            .unwrap_or("")
            .trim();
        if let Some(ms) = event
            .children()
            .find(|n| n.has_tag_name("Delay"))
            .and_then(|n| n.text())
        {
            let d = ms
                .trim()
                .parse::<u32>()
                .map_err(|_| tr!("Invalid XML delay.", "Некорректная пауза XML."))?;
            if d > 0 {
                events.push(json!({"Type":0,"Number":crate::view::seconds_value(d.into())}));
            }
            if ty == "0" && field("Number").is_none() {
                continue;
            }
        }
        let mut e = json!({"Type":ty});
        for n in event
            .descendants()
            .filter(|n| n.is_element() && !n.children().any(|c| c.is_element()))
        {
            let key = n.tag_name().name();
            if key != "Type" {
                if let Some(t) = n.text() {
                    e[key] = json!(if matches!(key, "Text" | "TextCommand" | "Command") {
                        t
                    } else {
                        t.trim()
                    });
                }
            }
        }
        match ty {
            "actionBar" => e["recordProfile"] = json!({"mmtSetting":field("mmtSetting")}),
            "1" => {
                e["KeyEvent"] = json!({"Makecode":field("Makecode").or_else(||field("MakeCode")),"State":field("State")});
                if !v4 && e["ScanCode"].is_null() {
                    e["ScanCode"] = e["Makecode"].clone();
                }
            }
            "2" => {
                e["MouseEvent"] = json!({"MouseButton":field("MouseButton"),"State":field("State")})
            }
            "3" => {
                let mut points = vec![];
                for p in event.descendants().filter(|n| {
                    n.has_tag_name("Buffer")
                        || n.has_tag_name("MouseMovementEvent")
                        || n.has_tag_name("MouseMoveEvent")
                }) {
                    let coord = |k: &str| {
                        p.children()
                            .find(|x| x.tag_name().name().eq_ignore_ascii_case(k))
                            .and_then(|x| x.text())
                            .map(str::trim)
                    };
                    if coord("x").is_some() {
                        points.push(json!({"x":coord("x"),"y":coord("y"),"time":coord("time").or_else(||coord("Delay")).unwrap_or("0")}));
                    }
                }
                e["MouseEvent"] = json!({"Buffer":points});
            }
            "5" => e["TextCommand"] = json!(field("TextCommand").or_else(|| field("Command"))),
            "6" => {
                let end = event.descendants().any(|n| {
                    n.has_tag_name("Loop")
                        && n.children()
                            .any(|c| c.has_tag_name("Type") && c.text() == Some("1"))
                });
                e["LoopEvent"] = json!({"State":field("State").unwrap_or(if end{"1"}else{"0"})});
                e["Number"] = json!(field("Number").or_else(|| field("Count")));
            }
            "7" => {
                e["guid"] = json!(field("guid")
                    .or_else(|| field("Guid"))
                    .or_else(|| field("GUID")))
            }
            _ => (),
        }
        events.push(e);
        if events.len() > LIMIT + 1 {
            return Err(tr!("Too many XML events.", "Слишком много событий XML.").into());
        }
    }
    from_events(
        &json!({"name":attr("Name"),"macroEvents":events,"legacy":!v4,"mouseMoveType":attr("MouseMoveType")}),
    )
}
#[cfg(test)]
#[allow(clippy::items_after_test_module)]
mod tests {
    use super::*;
    #[test]
    fn import_xml() {
        let m=xml("<Macro><Name>Клик</Name><MacroEvents><MacroEvent><Type>2</Type><MouseEvent><MouseButton>-1</MouseButton><State>0</State></MouseEvent></MacroEvent><MacroEvent><Type>0</Type><Number>0.010</Number></MacroEvent><MacroEvent><Type>2</Type><MouseEvent><MouseButton>-1</MouseButton><State>1</State></MouseEvent></MacroEvent></MacroEvents></Macro>").unwrap();
        assert_eq!(
            m.steps,
            [Step::Mouse(1, true), Step::Delay(10), Step::Mouse(1, false)]
        );
        let m=xml("<Macro><Name>Shift</Name><MacroEvent><Type>1</Type><KeyEvent><Makecode>16</Makecode><State>0</State></KeyEvent><ScanCode>42</ScanCode></MacroEvent><MacroEvent><Type>1</Type><Delay>50</Delay><KeyEvent><Makecode>16</Makecode><State>1</State></KeyEvent><ScanCode>42</ScanCode></MacroEvent></Macro>").unwrap();
        assert_eq!(
            m.steps,
            [Step::Key(42, true), Step::Delay(50), Step::Key(42, false)]
        );
        assert!(
            xml("<Macro><Name>A</Name><MacroEvent><Type>9</Type></MacroEvent></Macro>").is_err()
        );
    }
}

fn guid() -> Result<String> {
    use windows_sys::Win32::System::Com::CoCreateGuid;
    let mut g = windows_sys::core::GUID::default();
    if unsafe { CoCreateGuid(&mut g) } < 0 {
        return Err(tr!("Could not create ID.", "Не удалось создать идентификатор.").into());
    }
    Ok(format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:012x}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        u64::from_be_bytes(g.data4) & 0xffffffffffff
    ))
}
fn event_values(m: &Macro) -> Result<Vec<V>> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MapVirtualKeyW, MAPVK_VSC_TO_VK_EX};
    m.validate()?;
    let mut events =
        vec![json!({"Type":"actionBar","recordProfile":{"mmtSetting":0},"selected":false})];
    for (i, step) in m.steps.iter().enumerate() {
        let val = match *step {
            Step::Delay(n) => {
                json!({"Type":0,"Number":crate::view::seconds_value(n.into()),"selected":false})
            }
            Step::Mouse(b, down) => {
                json!({"Type":2,"Id":i,"MouseEvent":{"MouseButton":-i32::from(b),"State":u8::from(!down)},"selected":false,"isPairing":false})
            }
            Step::Key(k, down) => {
                let scan = if k > 255 { 0xe000 | (k & 255) } else { k };
                let vk = unsafe { MapVirtualKeyW(scan.into(), MAPVK_VSC_TO_VK_EX) };
                json!({"Type":1,"Id":i,"KeyEvent":{"Makecode":vk,"State":u8::from(!down)},"ScanCode":k&255,"flag":k>>8,"selected":false,"isPairing":false})
            }
            _ => {
                return Err(tr_format!(
                    "Event {} is unsupported by Razer export. Choose Pulse JSON.",
                    "Событие {} не поддерживается при экспорте в Razer. Выберите JSON Pulse.",
                    i + 1
                ))
            }
        };
        events.push(val);
    }
    Ok(events)
}
fn media(v: &V) -> Option<u16> {
    let key = v
        .as_str()
        .map(|v| v.to_ascii_lowercase().replace([' ', '_', '-'], ""))
        .unwrap_or_default();
    Some(match key.as_str() {
        "mute" | "volumemute" | "mutevolume" | "speakermute" => 0xad,
        "volumedown" | "speakervolumedown" => 0xae,
        "volumeup" | "speakervolumeup" => 0xaf,
        "nexttrack" | "medianexttrack" | "next" => 0xb0,
        "prevtrack" | "previoustrack" | "mediaprevtrack" | "previous" => 0xb1,
        "stop" | "mediastop" => 0xb2,
        "play" | "playpause" | "mediaplaypause" => 0xb3,
        _ => number(v)
            .ok()
            .filter(|n| media_labels().iter().any(|e| e.0 == *n))?,
    })
}
fn scalar(v: &V) -> Result<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.trim().replace(',', ".").parse().ok())
        .filter(|f| f.is_finite())
        .ok_or(tr!("Invalid number in event.", "Неверное число в событии.").into())
}
fn mouse_steps(out: &mut Vec<Step>, event: &V, legacy: bool) -> Result<()> {
    let b = scalar(&event["MouseButton"])?;
    if b.fract() != 0. || !(-5.0..=10.0).contains(&b) {
        return Err(tr!("Unknown mouse button.", "Неизвестная кнопка мыши.").into());
    }
    let b = b as i32;
    let state = if event["State"].is_null() {
        None
    } else {
        Some(number(&event["State"])?)
    };
    if state.is_some_and(|n| n > 1) {
        return Err(tr!("Invalid button state.", "Неверное состояние кнопки.").into());
    }
    let b = if b < 0 {
        -b - 1
    } else if legacy {
        match b {
            1..=5 => b - 1,
            9 => 6,
            10 => 7,
            _ => b,
        }
    } else {
        b
    };
    if b <= 4 {
        let button = (b + 1) as u8;
        if state != Some(1) {
            out.push(Step::Mouse(button, true))
        }
        if state != Some(0) {
            out.push(Step::Mouse(button, false))
        }
    } else if state != Some(1) {
        match b {
            5 => out.extend([
                Step::Mouse(1, true),
                Step::Mouse(1, false),
                Step::Delay(10),
                Step::Mouse(1, true),
                Step::Mouse(1, false),
            ]),
            6 => out.push(Step::Horizontal(-120)),
            7 => out.push(Step::Horizontal(120)),
            8 => out.push(Step::Wheel(120)),
            9 => out.push(Step::Wheel(-120)),
            _ => return Err(tr!("Unknown mouse button.", "Неизвестная кнопка мыши.").into()),
        }
    }
    Ok(())
}
fn from_events(raw: &V) -> Result<Macro> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MapVirtualKeyW, MAPVK_VK_TO_VSC_EX};
    let name = required(raw, "name")?.trim().to_owned();
    let events = raw["macroEvents"]
        .as_array()
        .or_else(|| raw["appEngine"]["events"].as_array())
        .ok_or(tr!(
            "No macro events in file.",
            "В файле нет событий макроса."
        ))?;
    if events.len() > LIMIT + 1 {
        return Err(tr!("Too many events.", "Слишком много событий.").into());
    }
    let mut mode = match raw["mouseMoveType"]
        .as_str()
        .or_else(|| raw["appEngine"]["mouseMoveType"].as_str())
        .unwrap_or("")
        .trim()
        .to_lowercase()
        .as_str()
    {
        "absolute" | "1" => 1,
        "foreground" | "2" => 2,
        "relative" | "3" => 3,
        _ => 0,
    };
    let mut steps = vec![];
    let mut residual = 0.;
    for e in events {
        if e["Type"] == "actionBar" {
            if let Ok(m @ 1..=3) = number(&e["recordProfile"]["mmtSetting"]) {
                mode = m;
            }
            continue;
        }
        let kind = number(&e["Type"])?;
        let symbol = |s: &str| -> Result<Symbol> {
            if s.is_empty() || s.len() > 4096 || s.contains('\0') {
                return Err(tr!(
                    "Empty or overly long event value.",
                    "Пустое или слишком длинное значение события."
                )
                .into());
            }
            Ok(Symbol::new(s))
        };
        match kind {
            0 => {
                let n = scalar(&e["Number"])?;
                if !(0.0..=600.0).contains(&n) {
                    return Err(tr!(
                        "Delay outside 0–600 seconds.",
                        "Пауза вне диапазона 0–600 секунд."
                    )
                    .into());
                }
                steps.push(Step::Delay((n * 1000.).round() as u32));
            }
            1 => {
                let g = &e["KeyEvent"];
                let mut scan = number(&e["ScanCode"]).unwrap_or(0);
                let state = if g["State"].is_null() {
                    None
                } else {
                    Some(number(&g["State"])?)
                };
                if state.is_some_and(|s| s > 1) {
                    return Err(tr!("Invalid key state.", "Неверное состояние клавиши.").into());
                }
                let make = if g["Makecode"].is_null() {
                    &g["MakeCode"]
                } else {
                    &g["Makecode"]
                };
                let media = media(make);
                if scan == 0 && media.is_none() {
                    let vk = number(make)?;
                    scan = unsafe { MapVirtualKeyW(vk.into(), MAPVK_VK_TO_VSC_EX) } as u16;
                }
                if scan >> 8 == 0xe0 || number(&e["flag"]) == Ok(1) {
                    scan = (scan & 255) | 256;
                }
                let key = |d| media.map_or(Step::Key(scan, d), |v| Step::Media(v, d));
                if state != Some(1) {
                    steps.push(key(true))
                }
                if state != Some(0) {
                    steps.push(key(false))
                }
            }
            2 => mouse_steps(&mut steps, &e["MouseEvent"], raw["legacy"] == true)?,
            3 => {
                let points = e["MouseEvent"]["Buffer"]
                    .as_array()
                    .filter(|p| !p.is_empty())
                    .ok_or(tr!(
                        "Missing mouse coordinates.",
                        "Нет координат перемещения мыши."
                    ))?;
                for p in points {
                    let pos = |v: &V| -> Result<i32> {
                        let n = scalar(v)?;
                        if n.abs() > 65535. {
                            return Err(tr!(
                                "Mouse offset too large.",
                                "Слишком большое смещение мыши."
                            )
                            .into());
                        }
                        Ok(n.round() as i32)
                    };
                    let (x, y) = (pos(&p["x"])?, pos(&p["y"])?);
                    steps.push(match mode {
                        1 | 2 => Step::Position(x, y, mode == 2),
                        3 => Step::Move(x, y),
                        _ => {
                            return Err(tr!(
                                "Missing mouse coordinate mode.",
                                "Для движения мыши не указан режим координат."
                            )
                            .into())
                        }
                    });
                    let time = if p["time"].is_null() {
                        0.
                    } else {
                        scalar(&p["time"])?
                    };
                    if !(0.0..=600000.0).contains(&time) {
                        return Err(tr!(
                            "Invalid movement delay.",
                            "Недопустимая задержка перемещения."
                        )
                        .into());
                    }
                    let ms = (time + residual).round();
                    residual += time - ms;
                    if ms > 0. {
                        steps.push(Step::Delay(ms as u32))
                    }
                    if steps.len() > LIMIT {
                        return Err(tr!(
                            "Too many movement points.",
                            "Слишком много точек движения."
                        )
                        .into());
                    }
                }
            }
            4 => steps.push(Step::TextInput(symbol(required(e, "Text")?)?)),
            5 => steps.push(Step::Review(5, symbol(required(e, "TextCommand")?)?)),
            6 => steps.push(match number(&e["LoopEvent"]["State"])? {
                0 => Step::Loop(number(&e["Number"])?),
                1 => Step::EndLoop,
                _ => return Err(tr!("Unknown loop type.", "Неизвестный тип цикла.").into()),
            }),
            7 => steps.push(Step::Review(
                7,
                symbol(
                    e["guid"]
                        .as_str()
                        .or_else(|| e["name"].as_str())
                        .ok_or(tr!("Missing nested macro.", "Не указан вложенный макрос."))?,
                )?,
            )),
            9 => {
                let index = &e["MIndex"];
                if let Some(v) = media(index) {
                    steps.extend([Step::Media(v, true), Step::Media(v, false)])
                } else if !index.is_null() {
                    steps.push(Step::Review(9, symbol(&index.to_string())?))
                } else {
                    return Err(tr!(
                        "No media action selected.",
                        "Не выбрано мультимедийное действие."
                    )
                    .into());
                }
            }
            10 => {
                let key = match number(&e["RadioIndex"])? {
                    0 => "Content0",
                    1 => "Content1",
                    _ => return Err(tr!("Unknown launch type.", "Неизвестный тип запуска.").into()),
                };
                steps.push(Step::Review(
                    if key == "Content1" { 12 } else { 10 },
                    symbol(required(e, key)?)?,
                ))
            }
            8 | 11 => steps.push(Step::Review(kind as u8, symbol(&e.to_string())?)),
            _ => {
                return Err(tr_format!(
                    "Unknown Synapse event #{kind}.",
                    "Неизвестное событие Synapse №{kind}."
                ))
            }
        }
        if steps.len() > LIMIT {
            return Err(tr!(
                "Macro event limit exceeded.",
                "Превышен лимит событий макроса."
            )
            .into());
        }
    }
    let m = Macro { name, steps };
    m.validate()?;
    if m.structured() {
        m.expand(&[])?;
    }
    Ok(m)
}
pub fn export_xml(m: &Macro) -> Result<String> {
    let escaped = m
        .name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let mut out=format!("<Macro><Name>{escaped}</Name><MacroEvents><MacroEvent><Type>actionBar</Type><recordProfile><mmtSetting>0</mmtSetting></recordProfile><selected>false</selected></MacroEvent>");
    for e in event_values(m)? {
        if e["Type"] == "actionBar" {
            continue;
        }
        out.push_str("<MacroEvent>");
        out.push_str(&format!("<Type>{}</Type>", e["Type"]));
        if let Some(id) = e["Id"].as_u64() {
            out.push_str(&format!("<Id>{}</Id>", id + 1));
        }
        if let Some(n) = e["Number"].as_str() {
            out.push_str(&format!("<Number>{n}</Number>"));
        } else if e["KeyEvent"].is_object() {
            let g = &e["KeyEvent"];
            out.push_str(&format!("<KeyEvent><Makecode>{}</Makecode><State>{}</State></KeyEvent><ScanCode>{}</ScanCode><flag>{}</flag>",g["Makecode"],g["State"],e["ScanCode"],e["flag"]));
        } else {
            let g = &e["MouseEvent"];
            out.push_str(&format!(
                "<MouseEvent><MouseButton>{}</MouseButton><State>{}</State></MouseEvent>",
                g["MouseButton"], g["State"]
            ));
        }
        if e["Id"].is_number() {
            out.push_str("<isPairing>false</isPairing>");
        }
        out.push_str("<selected>false</selected></MacroEvent>\n");
    }
    out.push_str(&format!("</MacroEvents><DelaySetting>0</DelaySetting><Guid>{}</Guid><Version>4</Version><MouseMoveType>none</MouseMoveType></Macro>",guid()?));
    if xml(&out)? != *m {
        return Err(tr!(
            "XML did not preserve all events.",
            "XML не сохранил все события."
        )
        .into());
    }
    Ok(out)
}
fn key_id(scan: u16) -> Result<String> {
    let mut ids:Vec<String>="ESCAPE TAB ENTER SPACE BACKSPACE LEFT_CTRL RIGHT_CTRL LEFT_SHIFT RIGHT_SHIFT LEFT_ALT RIGHT_ALT LEFT_GUI RIGHT_GUI CAPS_LOCK UP DOWN LEFT RIGHT HOME END DELETE INSERT PAGE_UP PAGE_DOWN MINUS EQUAL LEFT_BRACKET RIGHT_BRACKET COMMA PERIOD SLASH BACKSLASH SEMICOLON".split_whitespace().map(str::to_owned).collect();
    ids.extend(
        "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
            .chars()
            .map(|c| c.to_string()),
    );
    ids.extend((1..=12).map(|v| format!("F{v}")));
    ids.extend((0..10).map(|v| format!("NUMPAD_{v}")));
    ids.into_iter()
        .find(|s| key(s) == Ok(scan))
        .map(|s| format!("KEY_{s}"))
        .ok_or_else(|| {
            tr_format!(
                "Key {} unsupported by Razer export.",
                "Клавиша {} не поддерживается экспортом Razer.",
                key_name(scan)
            )
        })
}
fn envelope(name: &str, value: V) -> Result<V> {
    let raw = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
    Ok(json!({"name":name,"payload":STANDARD.encode(raw)}))
}
pub fn export_profile(bundle: &Bundle) -> Result<V> {
    pack_profile(bundle, &mut std::collections::HashMap::new())
}
pub fn export_all(book: &Book) -> Result<V> {
    let mut ids = std::collections::HashMap::new();
    let mut profiles = vec![];
    let mut macros = vec![];
    for (i, p) in book.profiles.iter().enumerate() {
        let b = book.bundle(i);
        if b.profile.binds != p.binds {
            return Err(tr_format!(
                "“{}” launches a program. Export canceled.",
                "«{}» содержит запуск программы. Экспорт отменён.",
                p.name
            ));
        }
        let mut item = pack_profile(&b, &mut ids).map_err(|e| format!("«{}»: {e}", p.name))?;
        profiles.push(item["profiles"][0].take());
        if let Some(v) = item["macros"].as_array_mut() {
            macros.append(v);
        }
    }
    Ok(
        json!({"productId":156,"deviceName":"Razer DeathAdder V2 X HyperSpeed","category":"MOUSE","profiles":profiles,"macros":macros}),
    )
}
fn pack_profile(bundle: &Bundle, ids: &mut std::collections::HashMap<String, String>) -> Result<V> {
    let p = &bundle.profile;
    p.validate(&bundle.macros)?;
    let mut macros = vec![];
    for m in &bundle.macros {
        if ids.contains_key(&m.name) {
            continue;
        }
        let id = guid()?;
        let events = event_values(m)?;
        let mut data = json!({"guid":id,"name":m.name,"macroPlaybackOption":"","delaySetting":0,"macroEvents":events});
        let native = m
            .steps
            .iter()
            .map(|s| match *s {
                Step::Mouse(1, down) => Some(json!({"type":"mouse","id":if down{1}else{2}})),
                Step::Delay(n) => Some(json!({"type":"delay","ms":n})),
                Step::Key(n, down) if n < 256 => {
                    Some(json!({"type":"keyboard","scancode":n,"flag":u8::from(!down)}))
                }
                _ => None,
            })
            .collect::<Option<Vec<_>>>();
        if let Some(rows) = native {
            data["appEngine"] = json!({"events":rows,"mouseMoveType":"none"});
        }

        ids.insert(m.name.clone(), id);
        macros.push(envelope(&m.name, data)?);
    }
    let buttons = [
        "DKM_M_01",
        "DKM_M_02",
        "Button4",
        "Button5",
        "Button3",
        "Button2",
        "Button1",
        "ScrollUp",
        "ScrollDown",
    ];
    let mut mappings = Vec::new();
    for (layer, row) in p.binds.iter().enumerate() {
        for (i, a) in row.iter().enumerate() {
            let mut m = json!({"inputID":buttons[i],"inputType":if i<2{"DKMInput"}else{"MouseInput"},"isHyperShift":layer==1});
            let ty = match a {
                Action::Default => continue,
                Action::Off => "disableGroup",
                Action::Shift => "hyperShiftGroup",
                Action::Keys(keys) => {
                    let mut names = keys
                        .iter()
                        .copied()
                        .map(key_id)
                        .collect::<Result<Vec<_>>>()?;
                    let k = names.pop().ok_or(tr!("Empty key.", "Пустая клавиша."))?;
                    m["keyboardGroup"] = json!({"keyGroup":0,"key":k,"modifiers":names});
                    "keyboardGroup"
                }
                Action::Mouse(_) | Action::Scroll(_) | Action::Double => {
                    let id = match a {
                        Action::Mouse(n) => {
                            ["LeftClick", "RightClick", "MiddleClick", "Previous", "Next"]
                                [*n as usize - 1]
                        }
                        Action::Double => "DoubleClick",
                        Action::Scroll(120) => "ScrollUp",
                        _ => "ScrollDown",
                    };
                    m["mouseGroup"] = json!({"mouseAssignment":id});
                    "mouseGroup"
                }
                Action::Macro(name, mode) => {
                    let (option, n) = match mode {
                        Mode::Once => ("Once", 1),
                        Mode::Toggle => ("ContinuousToggle", 1),
                        Mode::Hold => ("ContinuousHeld", 1),
                        Mode::Count(n) => ("Multiple", *n),
                    };
                    m["macroGroup"] = json!({"name":name,"guid":ids.get(name).ok_or(tr!("Missing macro.","Макрос отсутствует."))?,"macroPlaybackOption":option,"repeatCount":n});
                    "macroGroup"
                }
                Action::Clutch(_) | Action::Dpi(1 | -1) => {
                    let (kind, v) = match a {
                        Action::Clutch(v) => ("SensitivityClutch", *v),
                        Action::Dpi(1) => ("DPI_Up", 800),
                        _ => ("DPI_Down", 800),
                    };
                    m["sensitivityGroup"] =
                        json!({"sensitivityAssignment":kind,"independent":false,"x":v,"y":v});
                    "sensitivityGroup"
                }
                _ => {
                    return Err(tr_format!(
                        "Use Pulse JSON for “{}”.",
                        "Для «{}» используйте JSON Pulse.",
                        a.title(i)
                    ))
                }
            };
            m["outputType"] = json!(ty);
            mappings.push(m);
        }
    }
    let stages=p.stages.iter().enumerate().map(|(i,&x)|json!({"x":x,"y":p.y_stages[i].unwrap_or(x),"independent":p.y_stages[i].is_some(),"visible":i<p.count})).collect::<Vec<_>>();
    let profile = json!({"guid":guid()?,"name":p.name,"dpi":{"x":p.dpi(),"y":p.dpi_y()},"pollingRate":p.rate,"pollingRateWireless":p.rate,"sidePanelMappings":{},"mappings":mappings,"dpiStages":{"active":p.stage+1,"enable":p.stages_on,"count":p.count,"stages":stages}});
    Ok(
        json!({"productId":156,"deviceName":"Razer DeathAdder V2 X HyperSpeed","category":"MOUSE","profiles":[envelope(&p.name,profile)?],"macros":macros}),
    )
}
#[test]
fn export_round_trip() {
    let mut book = Book::fixture();
    book.profiles[0].y_stages[0] = Some(1200);
    for m in &book.macros {
        assert_eq!(xml(&export_xml(m).unwrap()).unwrap(), *m);
    }
    let all = export_all(&book).unwrap();
    let mut blank = book.clone();
    blank.macros.clear();
    let imported = choices(&all, &blank).unwrap();
    assert_eq!(imported.len(), book.profiles.len());
    for ((_, got), p) in imported.into_iter().zip(&book.profiles) {
        assert_eq!(got.unwrap().profile.binds, p.binds);
    }
    let loaded = embedded(&all).unwrap();
    assert_eq!(loaded.len(), book.macros.len());
    assert!(loaded.iter().all(|m| book.macros.contains(m)));
    for i in 0..book.profiles.len() {
        let pack = book.bundle(i);
        let data = export_profile(&pack).unwrap();
        let mut blank = book.clone();
        blank.macros.clear();
        let restored = choices(&data, &blank).unwrap().remove(0).1.unwrap();
        assert_eq!(restored.profile.binds, pack.profile.binds);
        assert_eq!(restored.profile.y_stages, pack.profile.y_stages);
        assert_eq!(restored.profile.stages, pack.profile.stages);
        assert_eq!(restored.macros.len(), pack.macros.len());
        assert!(pack.macros.iter().all(|m| restored.macros.contains(m)));
    }
}

#[test]
fn extended_event_import() {
    let m=xml(r#"<Macro><Name>Проверка</Name><Version>4</Version><MouseMoveType>relative</MouseMoveType><MacroEvents>
 <MacroEvent><Type>6</Type><LoopEvent><State>0</State></LoopEvent><Number>2</Number></MacroEvent>
 <MacroEvent><Type>3</Type><MouseEvent><Buffer><x>12</x><y>-4</y><time>1.3</time></Buffer><Buffer><x>1</x><y>0</y><time>1.3</time></Buffer></MouseEvent></MacroEvent>
 <MacroEvent><Type>2</Type><MouseEvent><MouseButton>8</MouseButton></MouseEvent></MacroEvent>
 <MacroEvent><Type>6</Type><LoopEvent><State>1</State></LoopEvent></MacroEvent>
 <MacroEvent><Type>4</Type><Text> Привет &amp; test </Text></MacroEvent></MacroEvents></Macro>"#).unwrap();
    assert_eq!(
        m.steps,
        [
            Step::Loop(2),
            Step::Move(12, -4),
            Step::Delay(1),
            Step::Move(1, 0),
            Step::Delay(2),
            Step::Wheel(120),
            Step::EndLoop,
            Step::TextInput(Symbol::new(" Привет & test "))
        ]
    );
    assert_eq!(m.expand(&[]).unwrap().steps.len(), 11);
    for (n, expected) in [(0, 1), (1, 2), (2, 3), (3, 4), (4, 5), (-1, 1)] {
        let mut out = vec![];
        mouse_steps(&mut out, &json!({"MouseButton":n}), false).unwrap();
        assert_eq!(
            out,
            [Step::Mouse(expected, true), Step::Mouse(expected, false)]
        );
    }
    let events = json!({"name":"Other","macroEvents":[{"Type":"actionBar","recordProfile":{"mmtSetting":2}},{"Type":3,"MouseEvent":{"Buffer":[{"x":11,"y":12}]}},{"Type":9,"MIndex":"Play"},{"Type":5,"TextCommand":"echo test"},{"Type":10,"RadioIndex":0,"Content0":"test.exe"},{"Type":8,"DPIndex":2},{"Type":11,"LIndex":4}]});
    let other = from_events(&events).unwrap();
    assert!(other.needs_review());
    assert_eq!(other.steps[0], Step::Position(11, 12, true));
    assert_eq!(other.steps[1], Step::Media(0xb3, true));
    let mut b = Book::fixture();
    b.profiles[0].binds[0][1] = Action::Macro(other.name.clone(), Mode::Once);
    let mut e = crate::engine::Engine::default();
    e.button(1, true, &b.profiles[0], &[other], 0);
    assert!(!e.running(1) && e.effects.is_empty());
    e.button(1, false, &b.profiles[0], &[], 1);
    assert!(!e.busy() && e.effects.is_empty());
}
#[test]
fn nested_imports() {
    let data = json!({"macros":[{"name":"Nested","guid":"a","macroEvents":[{"Type":7,"guid":"B"}]},{"name":"B","guid":"b","macroEvents":[{"Type":2,"MouseEvent":{"MouseButton":6}}]}]});
    let m = embedded(&data).unwrap();
    assert_eq!(m[0].steps, [Step::Horizontal(-120)]);
    let wrapped = json!({"macros":[{"name":"A","macroEvents":[{"Type":7,"guid":"id-b"}]},{"name":"B","guid":"ID-B","macro":{"appEngine":{"events":[{"Type":1,"KeyEvent":{"MakeCode":"VolumeUp"}}]}}}]});
    let resolved = embedded(&wrapped).unwrap();
    assert_eq!(
        resolved[0].steps,
        [Step::Media(0xaf, true), Step::Media(0xaf, false)]
    );
    let mut looped = data.clone();
    looped["macros"][1]["macroEvents"][0] = json!({"Type":7,"guid":"a"});
    assert!(embedded(&looped).is_err());
    let dir = std::env::temp_dir().join(format!("pulse-macro-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let file = dir.join("a.xml");
    let link = dir.join("b.xml");
    fs::write(&file,"<Macro><Name>A</Name><Guid>a</Guid><MacroEvent><Type>7</Type><guid>b</guid></MacroEvent></Macro>").unwrap();
    assert!(macro_file(&file).unwrap()[0].needs_review());
    fs::write(&link,"<Macro><Name>B</Name><Guid>b</Guid><MacroEvent><Type>4</Type><Text>test</Text></MacroEvent></Macro>").unwrap();
    assert_eq!(
        macro_file(&file).unwrap()[0].steps,
        [Step::TextInput(Symbol::new("test"))]
    );
    fs::remove_file(link).unwrap();
    fs::remove_file(file).unwrap();
    fs::remove_dir(dir).unwrap();
}
#[test]
fn event_variants_and_limits() {
    for (id, target) in [
        (6, Step::Horizontal(-120)),
        (7, Step::Horizontal(120)),
        (8, Step::Wheel(120)),
        (9, Step::Wheel(-120)),
    ] {
        let mut out = vec![];
        for state in [0, 1] {
            mouse_steps(&mut out, &json!({"MouseButton":id,"State":state}), false).unwrap();
        }
        assert_eq!(out, [target]);
    }
    let t=from_events(&json!({"name":"Test","mouseMoveType":"absolute","macroEvents":[{"Type":3,"MouseEvent":{"Buffer":[{"x":57,"y":80,"time":0}]}},{"Type":10,"RadioIndex":1,"Content1":"example.org"}]})).unwrap();
    assert_eq!(t.steps[0], Step::Position(57, 80, false));
    assert!(matches!(t.steps[1], Step::Review(12, _)));
    assert!(from_events(&json!({"name":"bad","macroEvents":[{"Type":999}]})).is_err());
    assert!(from_events(
        &json!({"name":"bad","macroEvents":[{"Type":6,"Number":3,"LoopEvent":{"State":0}}]})
    )
    .is_err());
    assert_eq!(mapping(&json!({"outputType":"multimediaGroup","multimediaGroup":{"multimediaAssignment":"PrevTrack"}}),1).unwrap(),Action::Media(0xb1));
    let mut p = Profile::new("Temp".into());
    let text =
        from_events(&json!({"name":"Unicode","macroEvents":[{"Type":4,"Text":"Я"}]})).unwrap();
    p.binds[0][1] = Action::Macro(text.name.clone(), Mode::Once);
    let mut e = crate::engine::Engine::default();
    e.button(1, true, &p, &[text], 0);
    use crate::engine::Effect;
    assert_eq!(
        e.effects,
        vec![
            Effect::Send(Step::Char(1071, true)),
            Effect::Send(Step::Char(1071, false))
        ]
    );
}

#[test]
fn repeated_and_unused() {
    let same = json!({"name":"Shared","guid":"abc","macroEvents":[{"Type":2,"MouseEvent":{"MouseButton":0}}]});
    let other = json!({"name":"Unused","guid":"def","macroEvents":[{"Type":2,"MouseEvent":{"MouseButton":9}}]});
    let mut input = json!({"macros":[same.clone(),same.clone(),other.clone()]});
    assert_eq!(embedded(&input).unwrap().len(), 2);
    input["macros"][1]["macroEvents"][0]["MouseEvent"]["MouseButton"] = json!(9);
    assert!(embedded(&input).is_err());
    let mut b = Book::fixture();
    let mut profiles = vec![];
    for name in ["Imported1", "Imported2"] {
        let mut p = Profile::new(name.into());
        p.binds[0][1] = Action::Macro("Shared".into(), Mode::Once);
        profiles.push(
            export_profile(&Bundle {
                profile: p,
                macros: vec![from_events(&same).unwrap()],
            })
            .unwrap()["profiles"][0]
                .clone(),
        );
    }
    let mut extra = vec![];
    let list = parse_choices(
        &json!({"profiles":profiles,"macros":[same.clone(),same,other]}),
        &b,
        &mut extra,
    )
    .unwrap();
    assert_eq!(extra.len(), 1);
    assert_eq!(extra[0].name, "Unused");
    let count = b.macros.len();
    merge_all(&mut b, list, extra).unwrap();
    assert_eq!(b.macros.len(), count + 2);
}

#[test]
fn library_files_roundtrip() {
    let mut src = Book::fixture();
    src.link("Example.exe", Some(0));
    src.profiles[0].game_switch = true;
    let dir = std::env::temp_dir().join(format!("pulse-library-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let macros = dir.join("Pulse.macros.json");
    let profiles = dir.join("Pulse.profiles.json");
    write_json(&library_export(&src, false).unwrap().0, &macros).unwrap();
    write_json(&library_export(&src, true).unwrap().0, &profiles).unwrap();
    assert_eq!(macro_file(&macros).unwrap(), src.macros);
    let mut blank = src.clone();
    blank.profiles = vec![Profile::new("Clean".into())];
    blank.current = 0;
    blank.macros.clear();
    let (a, has, _, _) = dropped(&blank, &[macros.clone(), profiles.clone()]).unwrap();
    assert!(has);
    assert_eq!(a.macros, src.macros);
    assert_eq!(&a.profiles[1..], src.profiles.as_slice());
    let (b, _, _, _) = dropped(&blank, std::slice::from_ref(&profiles)).unwrap();
    assert_eq!(&b.profiles[1..], src.profiles.as_slice());
    assert_eq!(b.foreground_profile(Some("Example.exe")), 1);
    for file in [macros, profiles] {
        fs::remove_file(file).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}
