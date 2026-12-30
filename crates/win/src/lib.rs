//! Lo que GPUI no cubre en Windows: arrastrar hacia otras apps, copiar imágenes, temporales,
//! bandeja, atajo global y captura de pantalla.
#![cfg(windows)]

pub mod agent;
pub mod autostart;
mod capture;
pub mod clipboard;
pub mod drag;
pub mod hotkey;
pub mod lang;
pub mod ocr;
pub mod package;
pub mod record;
mod scroll;
mod sign;
pub mod temp;
pub mod video;
pub mod window;

use std::path::PathBuf;

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::{FOLDERID_Pictures, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

/// Nombre por defecto de un video.
pub fn default_video_name() -> String {
    let name = default_file_name();
    let time = name.split_once(' ').map_or("", |(_, time)| time);
    format!("Video {time}")
}

/// Nombre por defecto, sin caracteres prohibidos en archivos: `Captura 2026-01-31 16.05.09`.
pub fn default_file_name() -> String {
    let t = unsafe { GetLocalTime() };
    tr!(
        "Captura {:04}-{:02}-{:02} {:02}.{:02}.{:02}",
        "Screenshot {:04}-{:02}-{:02} {:02}.{:02}.{:02}",
        t.wYear,
        t.wMonth,
        t.wDay,
        t.wHour,
        t.wMinute,
        t.wSecond
    )
}

/// El año y el mes, para repartir en carpetas: `2026-01`.
pub fn month() -> String {
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}", t.wYear, t.wMonth)
}

/// Quita de un nombre lo que Windows no admite. `None` si no queda nada útil.
pub fn clean_file_name(name: &str) -> Option<String> {
    let clean: String = name
        .chars()
        .filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c))
        .take(150)
        .collect();
    let clean = clean.trim().trim_end_matches(['.', ' ']);
    if clean.is_empty() {
        return None;
    }
    // Nombres reservados desde MS-DOS, también con extensión.
    let stem = clean.split('.').next().unwrap_or(clean).trim_end();
    let stem = stem.to_ascii_uppercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix)
            .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
    };
    let reserved =
        ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || numbered("COM") || numbered("LPT");
    Some(if reserved {
        format!("_{clean}")
    } else {
        clean.to_string()
    })
}

/// La carpeta Imágenes, esté donde esté.
pub fn pictures_folder() -> Option<PathBuf> {
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None).ok()?;
        let folder = path.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(path.as_ptr().cast()));
        folder
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_made_valid() {
        let clean = |s| clean_file_name(s);
        assert_eq!(clean("Factura ñ 12").as_deref(), Some("Factura ñ 12"));
        assert_eq!(clean(r#"a/b\c:d*?"<>|.png. "#).as_deref(), Some("abcd.png"));
        assert_eq!(clean("..\\..\\x").as_deref(), Some("....x"));
        assert_eq!(clean(" ?? . "), None);
        assert_eq!(clean("con").as_deref(), Some("_con"));
        assert_eq!(clean("LPT1.txt").as_deref(), Some("_LPT1.txt"));
        assert_eq!(clean("Contrato").as_deref(), Some("Contrato"));
        assert!(clean(&default_file_name()).is_some());
    }

    #[test]
    fn pictures_folder_exists() {
        assert!(pictures_folder().is_some());
    }
}
