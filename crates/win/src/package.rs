//! Lo que cambia cuando la app viene de la Microsoft Store (paquete MSIX).

use std::path::PathBuf;
use std::sync::OnceLock;

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFamilyName;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
use windows_core::PWSTR;

/// Nombre del paquete, o `None` si es el programa suelto.
pub fn family() -> Option<&'static str> {
    static FAMILY: OnceLock<Option<String>> = OnceLock::new();
    FAMILY
        .get_or_init(|| {
            let mut text = [0u16; 128];
            let mut length = text.len() as u32;
            let result =
                unsafe { GetCurrentPackageFamilyName(&mut length, Some(PWSTR(text.as_mut_ptr()))) };
            let end = (length as usize).saturating_sub(1).min(text.len());
            (result == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&text[..end]))
        })
        .as_deref()
}

/// Carpeta temporal que también ven los demás programas. Lo que un paquete escribe en `%TEMP%`
/// Windows lo guarda en un sitio propio: el destino de un arrastre no lo encontraría.
pub(crate) fn temp_folder() -> PathBuf {
    match (family(), std::env::var_os("LOCALAPPDATA")) {
        (Some(family), Some(local)) => PathBuf::from(local)
            .join("Packages")
            .join(family)
            .join("TempState"),
        _ => std::env::temp_dir(),
    }
}

/// Usa las API modernas de Windows en un hilo propio, para no cambiar cómo usa COM el que llama.
/// `None` si el hilo falló.
pub(crate) fn with_winrt<T: Send>(run: impl FnOnce() -> T + Send) -> Option<T> {
    std::thread::scope(|scope| {
        let thread = scope.spawn(|| unsafe {
            let ready = RoInitialize(RO_INIT_MULTITHREADED).is_ok();
            let result = run();
            if ready {
                RoUninitialize();
            }
            result
        });
        thread.join().ok()
    })
}
