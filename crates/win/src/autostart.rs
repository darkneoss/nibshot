//! Iniciar con Windows, solo para este usuario y sin permisos de administrador.

use anyhow::Result;
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows_core::{HSTRING, PCWSTR, w};

/// Argumento con el que arranca sin abrir la ventana.
pub const HIDDEN: &str = "--bandeja";

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

fn command() -> Result<String> {
    Ok(format!(
        "\"{}\" {HIDDEN}",
        std::env::current_exe()?.display()
    ))
}

/// Si arranca este mismo programa; la entrada de una copia movida o borrada no cuenta.
pub fn is_on(name: &str) -> bool {
    let mut text = [0u16; 1024];
    let mut bytes = size_of_val(&text) as u32;
    let found = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            &HSTRING::from(name),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    let length = (bytes as usize / 2).saturating_sub(1).min(text.len());
    found.is_ok() && command().is_ok_and(|c| String::from_utf16_lossy(&text[..length]) == c)
}

pub fn set(name: &str, on: bool) -> Result<()> {
    let name = HSTRING::from(name);
    if on {
        let text: Vec<u16> = command()?.encode_utf16().chain([0]).collect();
        let data = Some(text.as_ptr().cast());
        let bytes = size_of_val(text.as_slice()) as u32;
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, RUN, &name, REG_SZ.0, data, bytes) }.ok()?;
    } else {
        let result = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, &name) };
        if result != ERROR_FILE_NOT_FOUND {
            result.ok()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_on_and_off() {
        let name = format!("Nibshot-prueba-{}", std::process::id());
        assert!(!is_on(&name));
        set(&name, true).unwrap();
        let on = is_on(&name);
        set(&name, false).unwrap();
        assert!(on && !is_on(&name));
        set(&name, false).unwrap();
    }
}
