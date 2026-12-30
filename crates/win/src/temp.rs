//! Archivos temporales para arrastrar. Cada arrastre usa su propia carpeta para
//! que el archivo pueda llevar el nombre exacto que verá el usuario.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;

const MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

fn root() -> PathBuf {
    crate::package::temp_folder().join("Nibshot-arrastre")
}

pub fn write(file_name: &str, bytes: &[u8]) -> Result<PathBuf> {
    write_in(&root(), file_name, bytes)
}

/// Un sitio para un archivo con ese nombre exacto, que aún no existe.
pub fn reserve(file_name: &str) -> Result<PathBuf> {
    reserve_in(&root(), file_name)
}

/// El mismo archivo con otro nombre, sin gastar más disco si se puede.
pub fn renamed(path: &Path, file_name: &str) -> Result<PathBuf> {
    if path.file_name().is_some_and(|name| name == file_name) {
        return Ok(path.to_path_buf());
    }
    let new = reserve(file_name)?;
    if fs::hard_link(path, &new).is_err() {
        fs::copy(path, &new)?;
    }
    Ok(new)
}

/// Borra lo de hace más de un día. Llamar al abrir la app, nunca al soltar:
/// el destino puede seguir leyendo el archivo.
pub fn clean_old() {
    clean_older_than(&root(), MAX_AGE);
}

fn write_in(root: &Path, file_name: &str, bytes: &[u8]) -> Result<PathBuf> {
    let path = reserve_in(root, file_name)?;
    fs::write(&path, bytes)?;
    Ok(path)
}

fn reserve_in(root: &Path, file_name: &str) -> Result<PathBuf> {
    let unique = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let folder = root.join(format!("{unique}-{}", std::process::id()));
    fs::create_dir_all(&folder)?;
    Ok(folder.join(file_name))
}

fn clean_older_than(root: &Path, max_age: Duration) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let age = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok());
        if age.is_some_and(|age| age > max_age) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_recent_files_and_deletes_old_ones() {
        let root = std::env::temp_dir().join(format!("nibshot-test-{}", std::process::id()));
        let path = write_in(&root, "Captura ñ.png", b"hola").unwrap();
        assert_eq!(path.file_name().unwrap(), "Captura ñ.png");
        clean_older_than(&root, MAX_AGE);
        assert_eq!(fs::read(&path).unwrap(), b"hola");
        std::thread::sleep(Duration::from_millis(30));
        clean_older_than(&root, Duration::from_millis(1));
        assert!(!path.exists());
        fs::remove_dir_all(&root).unwrap();
    }
}
