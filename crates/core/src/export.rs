use std::io::Cursor;

use anyhow::Result;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{DynamicImage, RgbaImage};

use crate::Document;
use crate::document::numbers;
use crate::render::{self, View};

/// Imagen final: aplanada, recortada y en la resolución original.
pub fn flatten(document: &Document) -> RgbaImage {
    let frame = document.frame();
    let source = document.image();
    let mut out = image::imageops::crop_imm(&**source, frame.x, frame.y, frame.width, frame.height)
        .to_image();
    let view = View {
        frame,
        scale: 1.0,
        output: out.dimensions(),
    };
    let annotations = document.annotations();
    for (annotation, number) in annotations.iter().zip(numbers(annotations)) {
        if let Some(sprite) = render::sprite(annotation, number, source, &view) {
            image::imageops::overlay(&mut out, &sprite.image, sprite.x.into(), sprite.y.into());
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    /// Con su calidad, de 1 a 100.
    Jpg(u8),
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpg(_) => "jpg",
        }
    }
}

pub fn encode(image: RgbaImage, format: Format) -> Result<Vec<u8>> {
    match format {
        Format::Png => encode_png(image),
        Format::Jpg(quality) => {
            // JPG no tiene transparencia: se pone fondo blanco.
            let mut flat =
                RgbaImage::from_pixel(image.width(), image.height(), image::Rgba([255; 4]));
            image::imageops::overlay(&mut flat, &image, 0, 0);
            let mut bytes = Vec::new();
            JpegEncoder::new_with_quality(&mut bytes, quality)
                .encode_image(&DynamicImage::ImageRgba8(flat).into_rgb8())?;
            Ok(bytes)
        }
    }
}

pub fn encode_png(image: RgbaImage) -> Result<Vec<u8>> {
    let opaque = image.pixels().all(|p| p[3] == 255);
    let mut image = DynamicImage::ImageRgba8(image);
    if opaque {
        image = DynamicImage::ImageRgb8(image.into_rgb8());
    }
    let mut bytes = Cursor::new(Vec::new());
    image.write_with_encoder(PngEncoder::new_with_quality(
        &mut bytes,
        CompressionType::Fast,
        FilterType::Adaptive,
    ))?;
    Ok(bytes.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Annotation, ArrowStyle, Color, HideStyle, Point, Tool};

    const GRAY: image::Rgba<u8> = image::Rgba([90, 91, 92, 255]);

    fn with(tool: Tool, a: (f32, f32), b: (f32, f32)) -> Annotation {
        let mut annotation = Annotation::start(tool, Point::new(a.0, a.1), Color::CORAL, 8.0);
        annotation.extend(Point::new(b.0, b.1));
        annotation
    }

    #[test]
    fn export_keeps_size_and_untouched_pixels() {
        let mut doc = Document::new(RgbaImage::from_pixel(321, 123, GRAY));
        let tool = Tool::Arrow(ArrowStyle::Classic);
        doc.add(with(tool, (20.0, 60.0), (150.0, 60.0)));
        let png = encode_png(flatten(&doc)).unwrap();
        let back = image::load_from_memory(&png).unwrap().into_rgba8();
        assert_eq!(back.dimensions(), (321, 123));
        assert_eq!(back.get_pixel(320, 122), &GRAY);
        let c = Color::CORAL;
        assert_eq!(back.get_pixel(130, 60).0, [c.r, c.g, c.b, 255]);
        // El documento conserva su original intacto.
        assert_eq!(doc.image().get_pixel(130, 60), &GRAY);
    }

    #[test]
    fn jpg_keeps_size_and_turns_transparency_white() {
        let mut image = RgbaImage::from_pixel(64, 48, image::Rgba([0, 0, 0, 0]));
        for x in 0..32 {
            for y in 0..48 {
                image.put_pixel(x, y, GRAY);
            }
        }
        let jpg = encode(image, Format::Jpg(90)).unwrap();
        assert_eq!(jpg[..2], [0xFF, 0xD8]);
        let back = image::load_from_memory(&jpg).unwrap().into_rgb8();
        assert_eq!(back.dimensions(), (64, 48));
        assert!(back.get_pixel(60, 24)[0] > 250);
        assert!(back.get_pixel(4, 24)[0].abs_diff(90) < 5);
    }

    #[test]
    fn crop_moves_annotations_with_the_image() {
        let mut doc = Document::new(RgbaImage::from_pixel(300, 200, GRAY));
        doc.add(with(Tool::FilledRect, (100.0, 100.0), (140.0, 140.0)));
        assert!(doc.crop(Point::new(90.0, 80.0), Point::new(200.0, 180.0)));
        let out = flatten(&doc);
        assert_eq!(out.dimensions(), (110, 100));
        let c = Color::CORAL;
        assert_eq!(out.get_pixel(30, 40).0, [c.r, c.g, c.b, 255]);
        assert_eq!(out.get_pixel(100, 90), &GRAY);
    }

    #[test]
    fn hidden_pixels_do_not_reach_the_file() {
        let secret = image::Rgba([1, 254, 3, 255]);
        let mut image = RgbaImage::from_pixel(200, 200, GRAY);
        for i in 0..40 {
            image.put_pixel(60 + i, 60 + i * 7 % 40, secret);
        }
        for style in [HideStyle::Pixelate, HideStyle::Blur, HideStyle::Solid] {
            let mut doc = Document::new(image.clone());
            doc.add(with(Tool::Hide(style), (59.5, 59.5), (100.5, 100.5)));
            assert!(flatten(&doc).pixels().all(|p| *p != secret));
        }
        let mut doc = Document::new(image);
        doc.add(with(Tool::Erase, (59.5, 59.5), (100.5, 100.5)));
        assert!(flatten(&doc).pixels().all(|p| *p == GRAY));
    }
}
