//! Marco alrededor de la zona que se está capturando y un aviso a su lado.

use std::cell::{Cell, RefCell};
use std::sync::Once;

use anyhow::Result;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{HSTRING, w};

use crate::capture::{font, grown, height, monitor_at, width};

/// Grosor del marco, por fuera de la zona.
const FRAME: i32 = 3;

#[derive(Clone, Copy)]
pub(crate) struct Look {
    pub back: COLORREF,
    pub text: COLORREF,
    /// Si no cabe fuera de la zona, ponerlo dentro. Windows lo deja fuera de la captura.
    pub always: bool,
}

struct Content {
    text: HSTRING,
    look: Look,
    /// Sitio del aviso dentro de su ventana.
    label: Option<RECT>,
    scale: f32,
}

thread_local! {
    static CONTENT: RefCell<Option<Content>> = const { RefCell::new(None) };
    static CLICKED: Cell<bool> = const { Cell::new(false) };
}

/// Se quita al soltarlo. Solo puede haber uno por hilo.
pub(crate) struct Sign(HWND);

impl Sign {
    /// `area` en píxeles de la pantalla. `widest` es el texto más largo que tendrá.
    pub fn show(area: RECT, text: &str, widest: &str, look: Look) -> Result<Self> {
        let class = w!("Nibshot-aviso");
        let (monitor, scale) = monitor_at(POINT {
            x: (area.left + area.right) / 2,
            y: (area.top + area.bottom) / 2,
        });
        let size = text_size(widest, scale);
        let outer = grown(area, FRAME);
        let outside = label_place(outer, size, monitor);
        let label = outside.or_else(|| look.always.then(|| inside_place(size, monitor)));
        let all = label.map_or(outer, |l| RECT {
            left: outer.left.min(l.left),
            top: outer.top.min(l.top),
            right: outer.right.max(l.right),
            bottom: outer.bottom.max(l.bottom),
        });
        let local = |r: RECT| RECT {
            left: r.left - all.left,
            top: r.top - all.top,
            right: r.right - all.left,
            bottom: r.bottom - all.top,
        };
        CLICKED.set(false);
        CONTENT.set(Some(Content {
            text: text.into(),
            look,
            label: label.map(local),
            scale,
        }));
        unsafe {
            let instance = GetModuleHandleW(None)?.into();
            static REGISTER: Once = Once::new();
            REGISTER.call_once(|| {
                RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(window_proc),
                    hInstance: instance,
                    hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                    lpszClassName: class,
                    ..Default::default()
                });
            });
            let window = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class,
                None,
                WS_POPUP,
                all.left,
                all.top,
                width(&all),
                height(&all),
                None,
                None,
                Some(instance),
                None,
            )?;
            // Con agujero en medio: por él se ve la zona y pasan el ratón y la rueda.
            let region = |r: RECT| {
                let r = local(r);
                CreateRectRgn(r.left, r.top, r.right, r.bottom)
            };
            let (shape, hole) = (region(outer), region(area));
            CombineRgn(Some(shape), Some(shape), Some(hole), RGN_DIFF);
            let _ = DeleteObject(hole.into());
            if let Some(label) = label {
                let label = region(label);
                CombineRgn(Some(shape), Some(shape), Some(label), RGN_OR);
                let _ = DeleteObject(label.into());
            }
            // Desde aquí la región es de Windows.
            SetWindowRgn(window, Some(shape), false);
            if outside.is_none() && label.is_some() {
                let _ = SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE);
            }
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            let _ = UpdateWindow(window);
            Ok(Self(window))
        }
    }

    pub fn set_text(&self, text: &str) {
        let changed = CONTENT.with_borrow_mut(|content| {
            let content = content.as_mut()?;
            let changed = content.text != text;
            content.text = text.into();
            changed.then_some(())
        });
        if changed.is_some() {
            unsafe {
                let _ = InvalidateRect(Some(self.0), None, false);
            }
        }
    }

    /// Si se hizo clic en él.
    pub fn clicked(&self) -> bool {
        CLICKED.get()
    }
}

impl Drop for Sign {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
        CONTENT.set(None);
    }
}

fn text_size(text: &str, scale: f32) -> SIZE {
    let mut size = SIZE::default();
    unsafe {
        let screen = GetDC(None);
        let font = font(scale);
        let previous = SelectObject(screen, font.into());
        let _ = GetTextExtentPoint32W(screen, &HSTRING::from(text), &mut size);
        SelectObject(screen, previous);
        let _ = DeleteObject(font.into());
        ReleaseDC(None, screen);
    }
    size.cx += (24.0 * scale).round() as i32;
    size.cy += (12.0 * scale).round() as i32;
    size
}

/// Arriba y en el centro del monitor.
fn inside_place(size: SIZE, monitor: RECT) -> RECT {
    let left = (monitor.left + monitor.right - size.cx) / 2;
    let top = monitor.top + 12;
    RECT {
        left,
        top,
        right: left + size.cx,
        bottom: top + size.cy,
    }
}

/// Sitio libre para el aviso: debajo, encima o a un lado. `None` si la zona lo ocupa todo.
fn label_place(outer: RECT, size: SIZE, monitor: RECT) -> Option<RECT> {
    let gap = 6;
    let left = (outer.left + outer.right - size.cx) / 2;
    let left = left.min(monitor.right - size.cx).max(monitor.left);
    let top = (outer.top + outer.bottom - size.cy) / 2;
    [
        (left, outer.bottom + gap),
        (left, outer.top - gap - size.cy),
        (outer.right + gap, top),
        (outer.left - gap - size.cx, top),
    ]
    .into_iter()
    .map(|(left, top)| RECT {
        left,
        top,
        right: left + size.cx,
        bottom: top + size.cy,
    })
    .find(|r| {
        r.left >= monitor.left
            && r.top >= monitor.top
            && r.right <= monitor.right
            && r.bottom <= monitor.bottom
    })
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_PAINT => {
            CONTENT.with_borrow(|content| unsafe {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(window, &mut paint);
                if let Some(content) = content {
                    draw(dc, &paint.rcPaint, content);
                }
                let _ = EndPaint(window, &paint);
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            CLICKED.set(true);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

unsafe fn draw(dc: HDC, dirty: &RECT, content: &Content) {
    unsafe {
        let brush = CreateSolidBrush(content.look.back);
        FillRect(dc, dirty, brush);
        let _ = DeleteObject(brush.into());
        let Some(label) = content.label else { return };
        let font = font(content.scale);
        let previous = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, content.look.text);
        let (dx, dy) = (12.0 * content.scale, 6.0 * content.scale);
        let (x, y) = (label.left + dx as i32, label.top + dy as i32);
        let _ = TextOutW(dc, x, y, &content.text);
        SelectObject(dc, previous);
        let _ = DeleteObject(font.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::intersection;

    #[test]
    fn the_sign_never_covers_the_area() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let monitor = rect(-1000, 0, 920, 1080);
        let size = SIZE { cx: 300, cy: 30 };
        for (area, fits) in [
            (rect(0, 100, 500, 600), true),
            (rect(0, 0, 500, 1080), true),
            (rect(-1000, 200, 920, 1080), true),
            (monitor, false),
        ] {
            let label = label_place(grown(area, FRAME), size, monitor);
            assert_eq!(label.is_some(), fits);
            if let Some(label) = label {
                let common = intersection(label, area);
                assert!(width(&common) == 0 || height(&common) == 0);
            }
        }
    }
}
