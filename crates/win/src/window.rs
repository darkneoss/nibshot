//! Mostrar y apartar la ventana del editor. Llamar siempre fuera de un `update` de GPUI.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{
    IsIconic, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
};
use windows_core::BOOL;

pub fn show(hwnd: isize) {
    let window = HWND(hwnd as _);
    unsafe {
        let minimized = IsIconic(window).as_bool();
        let _ = ShowWindow(window, if minimized { SW_RESTORE } else { SW_SHOW });
        cloak(hwnd, false);
        let _ = SetForegroundWindow(window);
    }
}

/// La quita de la pantalla al instante, sin animación y sin cambiar su estado.
pub(crate) fn cloak(hwnd: isize, on: bool) {
    let on = BOOL::from(on);
    unsafe {
        let _ = DwmSetWindowAttribute(
            HWND(hwnd as _),
            DWMWA_CLOAK,
            (&raw const on).cast(),
            size_of::<BOOL>() as u32,
        );
    }
}
