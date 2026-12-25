//! Leer el texto de una imagen con el OCR de Windows, sin conexión.

use crate::lang::t;
use anyhow::{Context, Result, anyhow};
use image::{RgbaImage, imageops};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};

/// Hasta este lado se amplía al doble: la letra de pantalla es pequeña para el OCR.
const SMALL: u32 = 2600;

/// Devuelve el texto por líneas, vacío si no hay. Tarda: llamar en segundo plano.
pub fn read(image: &RgbaImage) -> Result<String> {
    // En un hilo propio, para no cambiar cómo usa COM el que nos llama.
    std::thread::scope(|scope| {
        let reader = scope.spawn(|| unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
            let text = recognize(image);
            RoUninitialize();
            text
        });
        reader
            .join()
            .map_err(|_| anyhow!(t("el lector de texto falló", "the text reader failed")))?
    })
}

fn recognize(image: &RgbaImage) -> Result<String> {
    let engine = OcrEngine::TryCreateFromUserProfileLanguages().context(t(
        "Windows no tiene instalado el reconocimiento de texto para tu idioma",
        "Windows does not have text recognition installed for your language",
    ))?;
    let limit = OcrEngine::MaxImageDimension()?;
    let (w, h) = image.dimensions();
    let longest = w.max(h).max(1);
    let scale = if longest <= SMALL { 2.0f32 } else { 1.0 }.min(limit as f32 / longest as f32);
    let side = |v: u32| ((v as f32 * scale) as u32).clamp(1, limit);
    let image = imageops::resize(image, side(w), side(h), imageops::FilterType::Triangle);

    let mut bytes = Vec::with_capacity(image.len());
    for pixel in image.pixels() {
        let [r, g, b, a] = pixel.0.map(u32::from);
        let over_white = |c: u32| ((c * a + 255 * (255 - a)) / 255) as u8;
        bytes.extend([over_white(b), over_white(g), over_white(r), 255]);
    }
    let writer = DataWriter::new()?;
    writer.WriteBytes(&bytes)?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &writer.DetachBuffer()?,
        BitmapPixelFormat::Bgra8,
        image.width() as i32,
        image.height() as i32,
    )?;
    let result = engine.RecognizeAsync(&bitmap)?.join()?;
    let mut lines = Vec::new();
    for line in result.Lines()? {
        lines.push(line.Text()?.to_string());
    }
    Ok(lines.join("\r\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_two_lines_and_nothing_from_a_blank() {
        let image = crate::capture::sample_text(&["Factura 2026", "Total 48 euros"]);
        assert_eq!(read(&image).unwrap(), "Factura 2026\r\nTotal 48 euros");
        let blank = RgbaImage::from_pixel(300, 200, image::Rgba([255; 4]));
        assert_eq!(read(&blank).unwrap(), "");
    }
}
