//! Español o inglés, según el idioma de Windows. Cada texto lleva los dos juntos.

use std::sync::OnceLock;

use windows::Win32::Globalization::GetUserDefaultUILanguage;

const LANG_SPANISH: u16 = 0x0A;

/// `NIBSHOT_LANG=en` o `es` lo cambia, para poder probar los dos.
pub fn spanish() -> bool {
    static SPANISH: OnceLock<bool> = OnceLock::new();
    *SPANISH.get_or_init(|| match std::env::var("NIBSHOT_LANG").as_deref() {
        Ok("es") => true,
        Ok("en") => false,
        // Los diez bits bajos son el idioma; el resto, el país.
        _ => (unsafe { GetUserDefaultUILanguage() }) & 0x3FF == LANG_SPANISH,
    })
}

pub fn t(es: &'static str, en: &'static str) -> &'static str {
    if spanish() { es } else { en }
}

/// Como `format!`, con el texto en español y en inglés.
#[macro_export]
macro_rules! tr {
    ($es:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::lang::spanish() {
            format!($es $(, $arg)*)
        } else {
            format!($en $(, $arg)*)
        }
    };
}
