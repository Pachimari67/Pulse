//! Per-user Windows login setting. Opening the UI never changes startup.
use crate::{model::Result, platform::wide};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{Foundation::*, System::Registry::*};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "Pulse.DeathAdderV2X";

fn command() -> Result<String> {
    let p = std::env::current_exe().map_err(|e| e.to_string())?;
    let s = format!("\"{}\" --startup", p.display());
    if s.encode_utf16().count() > 259 {
        return Err(tr!(
            "Move Pulse to a shorter path to enable startup.",
            "Для автозапуска переместите Pulse в папку с более коротким путём."
        )
        .into());
    }
    Ok(s)
}
fn query() -> Result<Option<String>> {
    let mut data = [0u16; 1024];
    let mut len = std::mem::size_of_val(&data) as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(RUN).as_ptr(),
            wide(NAME).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            data.as_mut_ptr().cast(),
            &mut len,
        )
    };
    match rc {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(None),
        ERROR_SUCCESS => Ok(Some(String::from_utf16_lossy(
            &data[..data.iter().position(|v| *v == 0).unwrap_or(data.len())],
        ))),
        _ => Err(tr_format!(
            "Windows denied access to startup settings ({rc}).",
            "Windows не разрешила прочитать автозапуск ({rc})."
        )),
    }
}
pub fn enabled() -> Result<bool> {
    Ok(query()?.is_some_and(|s| command().is_ok_and(|own| own.eq_ignore_ascii_case(&s))))
}
pub fn set(on: bool) -> Result<()> {
    let line = command()?;
    if let Some(existing) = query()? {
        if !line.eq_ignore_ascii_case(&existing) {
            return Err(tr!(
                "Startup is configured for another copy of Pulse. Disable it there first.",
                "Уже настроен запуск из другой папки Pulse. Сначала отключите его там."
            )
            .into());
        }
    } else if !on {
        return Ok(());
    }
    let data = wide(&line);
    let name = wide(NAME);
    let mut key = null_mut();
    let rc = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            wide(RUN).as_ptr(),
            0,
            null(),
            0,
            KEY_SET_VALUE,
            null(),
            &mut key,
            null_mut(),
        )
    };
    if rc != ERROR_SUCCESS {
        return Err(tr_format!(
            "Cannot access startup settings ({rc}).",
            "Нет доступа к настройкам автозапуска ({rc})."
        ));
    }
    let rc = unsafe {
        let res = if on {
            RegSetValueExW(
                key,
                name.as_ptr(),
                0,
                REG_SZ,
                data.as_ptr().cast(),
                (data.len() * 2) as u32,
            )
        } else {
            RegDeleteValueW(key, name.as_ptr())
        };
        RegCloseKey(key);
        res
    };
    if rc == ERROR_SUCCESS && enabled()? == on {
        Ok(())
    } else {
        Err(tr_format!(
            "Windows did not confirm the startup change ({rc}).",
            "Windows не подтвердила автозапуск ({rc})."
        ))
    }
}
#[cfg(test)]
#[test]
fn quoted_path_no_shell() {
    let s = command().unwrap();
    assert!(s.starts_with('"') && s.ends_with("\" --startup"));
    assert_eq!(
        &s[1..s.len() - 11],
        std::env::current_exe().unwrap().to_str().unwrap()
    );
}
