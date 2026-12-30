//! Copia en PNG (conserva transparencia) y en CF_DIB (lo entienden todos los programas).

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use crate::lang::t;
use anyhow::{Context, Result};
use image::RgbaImage;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP};
use windows::core::w;

struct OpenedClipboard;

impl Drop for OpenedClipboard {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

pub fn copy_image(hwnd: isize, png: &[u8], image: &RgbaImage) -> Result<()> {
    let dib = dib(image);
    let _clipboard = open(HWND(hwnd as _))?;
    unsafe {
        EmptyClipboard()?;
        let png_format = RegisterClipboardFormatW(w!("PNG"));
        set(png_format, png)?;
        set(CF_DIB.0 as u32, &dib)?;
    }
    Ok(())
}

/// Copia un archivo, como hace el Explorador.
pub fn copy_file(hwnd: isize, path: &Path) -> Result<()> {
    let list = file_list(path);
    let _clipboard = open(HWND(hwnd as _))?;
    unsafe {
        EmptyClipboard()?;
        set(CF_HDROP.0 as u32, &list)
    }
}

/// `DROPFILES` y las rutas en UTF-16, acabadas en dos ceros.
fn file_list(path: &Path) -> Vec<u8> {
    let mut out = Vec::new();
    // Dónde empiezan las rutas, punto (x, y), zona del punto y si son UTF-16.
    for field in [20u32, 0, 0, 0, 1] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    let path = path.as_os_str().encode_wide().chain([0, 0]);
    out.extend(path.flat_map(u16::to_le_bytes));
    out
}

/// Otro programa puede tener el portapapeles abierto un instante: reintentar.
fn open(hwnd: HWND) -> Result<OpenedClipboard> {
    let mut tries = 0;
    loop {
        match unsafe { OpenClipboard(Some(hwnd)) } {
            Ok(()) => return Ok(OpenedClipboard),
            Err(_) if tries < 10 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(e) => {
                return Err(e).context(t("el portapapeles está ocupado", "the clipboard is busy"));
            }
        }
    }
}

unsafe fn set(format: u32, bytes: &[u8]) -> Result<()> {
    unsafe {
        let memory = global(bytes)?;
        // Si funciona, la memoria pasa a ser de Windows.
        if let Err(e) = SetClipboardData(format, Some(HANDLE(memory.0))) {
            let _ = GlobalFree(Some(memory));
            return Err(e.into());
        }
    }
    Ok(())
}

unsafe fn global(bytes: &[u8]) -> Result<HGLOBAL> {
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
        let target = GlobalLock(memory);
        if target.is_null() {
            let _ = GlobalFree(Some(memory));
            anyhow::bail!(t(
                "sin memoria para copiar la imagen",
                "not enough memory to copy the image"
            ));
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), target.cast(), bytes.len());
        let _ = GlobalUnlock(memory);
        Ok(memory)
    }
}

/// BITMAPINFOHEADER + filas de abajo arriba en BGR, sobre fondo blanco.
fn dib(image: &RgbaImage) -> Vec<u8> {
    let (w, h) = image.dimensions();
    let stride = (w as usize * 3).next_multiple_of(4);
    let size = stride * h as usize;
    let mut out = Vec::with_capacity(40 + size);
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    for row in image.as_raw().chunks_exact(w as usize * 4).rev() {
        for p in row.as_chunks::<4>().0 {
            let a = p[3] as u32;
            let on_white = |c: u8| ((c as u32 * a + 255 * (255 - a)) / 255) as u8;
            out.extend_from_slice(&[on_white(p[2]), on_white(p[1]), on_white(p[0])]);
        }
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_understands_the_file_list() {
        use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
        let path = Path::new("C:\\Carpeta ñ\\Video 1.mp4");
        let mut buffer = [0u16; 100];
        let (count, length) = unsafe {
            let memory = global(&file_list(path)).unwrap();
            let drop = HDROP(memory.0);
            let count = DragQueryFileW(drop, u32::MAX, None);
            let length = DragQueryFileW(drop, 0, Some(&mut buffer));
            let _ = GlobalFree(Some(memory));
            (count, length as usize)
        };
        assert_eq!(count, 1);
        assert_eq!(
            String::from_utf16_lossy(&buffer[..length]),
            path.to_str().unwrap()
        );
    }

    #[test]
    fn dib_is_bottom_up_bgr_over_white() {
        let mut image = RgbaImage::new(1, 2);
        image.put_pixel(0, 0, image::Rgba([10, 20, 30, 255]));
        image.put_pixel(0, 1, image::Rgba([0, 0, 0, 0]));
        let dib = dib(&image);
        assert_eq!(dib.len(), 48);
        assert_eq!(&dib[40..], &[255, 255, 255, 0, 30, 20, 10, 0]);
    }
}
