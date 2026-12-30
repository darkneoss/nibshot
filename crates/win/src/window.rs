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
pub fn cloak(hwnd: isize, on: bool) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WS_EX_NOACTIVATE, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
        WindowFromPoint,
    };
    use windows::core::w;

    /// Al arrastrar, Windows entrega el archivo a la ventana que hay bajo el ratón.
    #[test]
    fn a_hidden_window_does_not_cover_what_is_behind() {
        unsafe {
            let window = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!(""),
                // SS_NOTIFY: sin él, un STATIC siempre deja pasar el ratón.
                WS_POPUP
                    | WS_VISIBLE
                    | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(0x100),
                40,
                40,
                80,
                80,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let under = || WindowFromPoint(POINT { x: 80, y: 80 });
            let before = under();
            cloak(window.0 as isize, true);
            let hidden = under();
            cloak(window.0 as isize, false);
            let after = under();
            let _ = DestroyWindow(window);
            assert_eq!(before, window);
            assert_ne!(hidden, window);
            assert_eq!(after, window);
        }
    }
}
