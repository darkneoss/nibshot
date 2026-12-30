//! Leer el texto de una imagen con el OCR de Windows, sin conexión.

use crate::lang::t;
use anyhow::{Context, Result, anyhow};
use image::{RgbaImage, imageops};
use nibshot_core::{Point, Word, Words};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

/// Hasta este lado se amplía al doble: la letra de pantalla es pequeña para el OCR.
const SMALL: u32 = 2600;
/// Alto de los tramos en que se lee una captura larga, y lo que se pisan.
const STRIP: u32 = 2000;
const OVERLAP: u32 = 240;
const EDGE: f32 = 8.0;

/// Devuelve las palabras y dónde está cada una. Tarda: llamar en segundo plano.
pub fn read(image: &RgbaImage) -> Result<Words> {
    crate::package::with_winrt(|| recognize(image))
        .ok_or_else(|| anyhow!(t("el lector de texto falló", "the text reader failed")))?
}

fn recognize(image: &RgbaImage) -> Result<Words> {
    let engine = OcrEngine::TryCreateFromUserProfileLanguages().context(t(
        "Windows no tiene instalado el reconocimiento de texto para tu idioma",
        "Windows does not have text recognition installed for your language",
    ))?;
    let (w, h) = image.dimensions();
    let mut words: Vec<Word> = Vec::new();
    let mut line = 0;
    let mut top = 0;
    loop {
        // Entera, una captura larga habría que encogerla y la letra dejaría de leerse.
        let height = if h - top <= STRIP + OVERLAP {
            h - top
        } else {
            STRIP
        };
        let strip = imageops::crop_imm(image, 0, top, w, height).to_image();
        let first = if top == 0 { 0 } else { top + OVERLAP / 2 };
        let end = top + height;
        let last = if end == h { h } else { end - OVERLAP / 2 };
        let before = words.len();
        for mut content in recognize_strip(&engine, &strip)? {
            for word in &mut content {
                word.from.y += top as f32;
                word.to.y += top as f32;
            }
            // Cada línea es del tramo donde se ve entera. Las del límite, del primero que llegue.
            let Some(word) = content.first() else {
                continue;
            };
            let x = (word.from.x + word.to.x) / 2.0;
            let y = (word.from.y + word.to.y) / 2.0;
            let mine = y >= first as f32 - EDGE && y <= last as f32 + EDGE;
            let inside = |w: &Word| x > w.from.x && x < w.to.x && y > w.from.y && y < w.to.y;
            if !mine || words[..before].iter().any(inside) {
                continue;
            }
            words.extend(content.into_iter().map(|word| Word { line, ..word }));
            line += 1;
        }
        if end == h {
            return Ok(Words(words));
        }
        top = end - OVERLAP;
    }
}

fn recognize_strip(engine: &OcrEngine, image: &RgbaImage) -> Result<Vec<Vec<Word>>> {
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
    let back = (
        w as f32 / image.width() as f32,
        h as f32 / image.height() as f32,
    );
    let mut lines = Vec::new();
    for line in result.Lines()? {
        let mut words = Vec::new();
        for word in line.Words()? {
            let r = word.BoundingRect()?;
            words.push(Word {
                text: word.Text()?.to_string(),
                line: 0,
                from: Point::new(r.X * back.0, r.Y * back.1),
                to: Point::new((r.X + r.Width) * back.0, (r.Y + r.Height) * back.1),
            });
        }
        lines.push(words);
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_two_lines_and_nothing_from_a_blank() {
        let image = crate::capture::sample_text(&["Factura 2026", "Total 48 euros"]);
        let words = read(&image).unwrap();
        assert_eq!(words.all_text(), "Factura 2026\r\nTotal 48 euros");
        // Cada palabra está donde se escribió: a partir de 24, una línea cada 40.
        let (first, last) = (&words.0[0], &words.0[4]);
        assert!((20.0..32.0).contains(&first.from.x), "{first:?}");
        assert!(first.from.y > 20.0 && first.to.y < 64.0, "{first:?}");
        assert!(last.from.y > 60.0 && last.to.y < 104.0, "{last:?}");
        assert!(last.from.x > words.0[3].to.x);
        let blank = RgbaImage::from_pixel(300, 200, image::Rgba([255; 4]));
        assert!(read(&blank).unwrap().is_empty());
    }

    #[test]
    fn long_captures_are_read_whole_and_once() {
        // Una línea cada 97 píxeles: alguna cae en cada unión de tramos.
        let mut long = RgbaImage::from_pixel(420, 5200, image::Rgba([255; 4]));
        let wanted: Vec<String> = (0..52).map(|i| format!("Pedido {}", 7301 + i)).collect();
        for (i, text) in wanted.iter().enumerate() {
            let line = crate::capture::sample_text(&[text]);
            let line = imageops::crop_imm(&line, 0, 20, 420, 44).to_image();
            imageops::replace(&mut long, &line, 0, 20 + 97 * i as i64);
        }
        let words = read(&long).unwrap();
        assert_eq!(words.all_text(), wanted.join("\r\n"));
        let last = &words.0[words.0.len() - 1];
        assert!((4965.0..5031.0).contains(&last.from.y), "{last:?}");
    }
}
