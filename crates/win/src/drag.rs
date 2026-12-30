//! Arrastre OLE de un archivo hacia otras aplicaciones.

use crate::lang::t;
use std::cell::Cell;
use std::path::Path;

use anyhow::{Context, Result};
use image::RgbaImage;
use windows::Win32::Foundation::{
    COLORREF, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, HWND, LPARAM,
    POINT, S_OK, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, HBITMAP,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IDataObject};
use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, DoDragDrop, IDropSource, IDropSource_Impl,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MK_RBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_LBUTTON};
use windows::Win32::UI::Shell::{
    BHID_DataObject, CLSID_DragDropHelper, IDragSourceHelper, IShellItem,
    SHCreateItemFromParsingName, SHDRAGIMAGE,
};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, PostMessageW, WM_LBUTTONUP};
use windows::core::{BOOL, HRESULT, HSTRING, implement};

/// Soltar a menos de estos píxeles de donde empezó es un clic con temblor, no una entrega:
/// con el editor apartado, el archivo caería en la app de detrás.
const NEAR: i32 = 40;

#[implement(IDropSource)]
struct DropSource {
    start: POINT,
    /// Ya se alejó del inicio. Desde entonces puede volver y soltar ahí.
    left: Cell<bool>,
}

impl DropSource {
    fn new(start: POINT) -> Self {
        Self {
            start,
            left: Cell::new(false),
        }
    }

    fn moved_to(&self, at: POINT) {
        let far = (at.x - self.start.x).abs() > NEAR || (at.y - self.start.y).abs() > NEAR;
        self.left.set(self.left.get() || far);
    }
}

fn cursor() -> POINT {
    let mut at = POINT::default();
    let _ = unsafe { GetCursorPos(&mut at) };
    at
}

impl IDropSource_Impl for DropSource_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        self.moved_to(cursor());
        if escape.as_bool() || keys.contains(MK_RBUTTON) {
            DRAGDROP_S_CANCEL
        } else if !keys.contains(MK_LBUTTON) {
            if self.left.get() {
                DRAGDROP_S_DROP
            } else {
                DRAGDROP_S_CANCEL
            }
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

pub fn left_button_is_down() -> bool {
    unsafe { GetKeyState(VK_LBUTTON.0 as i32) < 0 }
}

/// Arrastra `path` con una miniatura junto al cursor. No vuelve hasta que se suelta
/// o se cancela; devuelve si alguien aceptó el archivo.
///
/// Procesa mensajes de Windows mientras dura: llamar en el hilo de la ventana y sin
/// tener prestado el estado de la interfaz.
pub fn drag_file(hwnd: isize, path: &Path, thumbnail: &RgbaImage) -> Result<bool> {
    let data = data_object(path)?;
    // Sin miniatura el arrastre sigue sirviendo.
    let _ = attach_thumbnail(&data, thumbnail);

    let source: IDropSource = DropSource::new(cursor()).into();
    let mut effect = DROPEFFECT_NONE;
    // Solo se permite copiar, así que ningún destino puede mover el archivo.
    let result = unsafe { DoDragDrop(&data, &source, DROPEFFECT_COPY, &mut effect) };

    // DoDragDrop se quedó con el «soltar botón». Se lo contamos a la ventana, en un
    // punto fuera de ella, para que no crea que sigue pulsado.
    let outside = LPARAM(((-30000i16 as u16 as u32) << 16 | (-30000i16 as u16 as u32)) as isize);
    let _ = unsafe { PostMessageW(Some(HWND(hwnd as _)), WM_LBUTTONUP, WPARAM(0), outside) };

    result
        .ok()
        .context(t("falló el arrastre", "the drag failed"))?;
    Ok(result == DRAGDROP_S_DROP && effect != DROPEFFECT_NONE)
}

/// El objeto del propio Explorador: ofrece CF_HDROP y los demás formatos de archivo.
fn data_object(path: &Path) -> Result<IDataObject> {
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        Ok(item.BindToHandler(None, &BHID_DataObject)?)
    }
}

fn attach_thumbnail(data: &IDataObject, thumbnail: &RgbaImage) -> Result<()> {
    let (w, h) = thumbnail.dimensions();
    unsafe {
        let helper: IDragSourceHelper =
            CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER)?;
        let bitmap = bitmap(thumbnail)?;
        let image = SHDRAGIMAGE {
            sizeDragImage: SIZE {
                cx: w as i32,
                cy: h as i32,
            },
            ptOffset: POINT { x: -14, y: -14 },
            hbmpDragImage: bitmap,
            crColorKey: COLORREF(0xFFFF_FFFF),
        };
        // Si funciona, el mapa de bits pasa a ser del ayudante.
        if let Err(e) = helper.InitializeFromBitmap(&image, data) {
            let _ = DeleteObject(bitmap.into());
            return Err(e.into());
        }
    }
    Ok(())
}

/// Mapa de bits de 32 bits con alfa premultiplicado, como lo pide el ayudante.
fn bitmap(image: &RgbaImage) -> Result<HBITMAP> {
    let (w, h) = image.dimensions();
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    unsafe {
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
        let target = std::slice::from_raw_parts_mut(bits.cast::<u8>(), (w * h * 4) as usize);
        for (out, p) in target.as_chunks_mut::<4>().0.iter_mut().zip(image.pixels()) {
            let a = p[3] as u16;
            let m = |c: u8| (c as u16 * a / 255) as u8;
            out.copy_from_slice(&[m(p[2]), m(p[1]), m(p[0]), p[3]]);
        }
        Ok(bitmap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
    use windows::Win32::System::Ole::{CF_HDROP, OleInitialize, ReleaseStgMedium};
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

    #[test]
    fn a_shaky_click_delivers_nothing() {
        let source = DropSource::new(POINT { x: 500, y: 500 });
        source.moved_to(POINT { x: 512, y: 490 });
        assert!(!source.left.get());
        source.moved_to(POINT { x: 500, y: 300 });
        source.moved_to(POINT { x: 500, y: 500 });
        assert!(source.left.get());
    }

    #[test]
    fn offers_the_file_as_cf_hdrop_with_thumbnail() {
        unsafe { OleInitialize(None).unwrap() };
        let path = std::env::temp_dir().join(format!("nibshot ñ {}.png", std::process::id()));
        std::fs::write(&path, b"x").unwrap();
        let data = data_object(&path).unwrap();
        attach_thumbnail(&data, &RgbaImage::new(20, 10)).unwrap();
        let format = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let name = unsafe {
            let mut medium = data.GetData(&format).unwrap();
            let mut buffer = [0u16; 1024];
            let n = DragQueryFileW(HDROP(medium.u.hGlobal.0), 0, Some(&mut buffer));
            ReleaseStgMedium(&mut medium);
            String::from_utf16_lossy(&buffer[..n as usize])
        };
        std::fs::remove_file(&path).unwrap();
        assert!(name.ends_with(path.file_name().unwrap().to_str().unwrap()));
    }
}
