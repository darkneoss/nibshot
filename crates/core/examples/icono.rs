//! Genera el icono de la app con el mismo motor de dibujo:
//! `cargo run -p nibshot-core --example icono -- crates/app/assets/icono.ico`

use std::io::Cursor;

use image::{ImageFormat, RgbaImage};
use nibshot_core::{Annotation, ArrowStyle, Color, Frame, Point, Shape, render};
use tiny_skia::{
    FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, SpreadMode, Transform,
};

fn icon(side: u32) -> RgbaImage {
    let s = side as f32;
    let mut pixmap = Pixmap::new(side, side).unwrap();
    let (a, b, r) = (s * 0.03, s * 0.97, s * 0.22);
    let mut path = PathBuilder::new();
    path.move_to(a + r, a);
    path.line_to(b - r, a);
    path.quad_to(b, a, b, a + r);
    path.line_to(b, b - r);
    path.quad_to(b, b, b - r, b);
    path.line_to(a + r, b);
    path.quad_to(a, b, a, b - r);
    path.line_to(a, a + r);
    path.quad_to(a, a, a + r, a);
    path.close();
    let color = |r, g, b| tiny_skia::Color::from_rgba8(r, g, b, 255);
    let paint = Paint {
        shader: LinearGradient::new(
            tiny_skia::Point::from_xy(0.0, 0.0),
            tiny_skia::Point::from_xy(0.0, s),
            vec![
                GradientStop::new(0.0, color(0x4A, 0x50, 0x5E)),
                GradientStop::new(1.0, color(0x22, 0x25, 0x2D)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap(),
        anti_alias: true,
        ..Paint::default()
    };
    let path = path.finish().unwrap();
    pixmap.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );

    let mut image = RgbaImage::from_raw(
        side,
        side,
        pixmap
            .pixels()
            .iter()
            .map(|p| p.demultiply())
            .flat_map(|c| [c.red(), c.green(), c.blue(), c.alpha()])
            .collect(),
    )
    .unwrap();
    let arrow = Annotation {
        shape: Shape::Arrow {
            from: Point::new(s * 0.22, s * 0.78),
            to: Point::new(s * 0.77, s * 0.23),
            style: ArrowStyle::Classic,
        },
        color: Color::AMBER,
        width: s * 0.092,
    };
    let sprite = render::sprite(
        &arrow,
        0,
        &image,
        &render::View {
            frame: Frame {
                x: 0,
                y: 0,
                width: side,
                height: side,
            },
            scale: 1.0,
            output: (side, side),
        },
    )
    .unwrap();
    image::imageops::overlay(&mut image, &sprite.image, sprite.x.into(), sprite.y.into());
    image
}

fn main() {
    let output = std::env::args().nth(1).expect("falta el archivo de salida");
    let sizes = [16u32, 20, 24, 32, 48, 64, 256];
    let images: Vec<Vec<u8>> = sizes
        .iter()
        .map(|side| {
            // Se dibuja en grande y se reduce para que los tamaños pequeños queden limpios.
            let big = icon((side * 4).max(256));
            let small =
                image::imageops::resize(&big, *side, *side, image::imageops::FilterType::Lanczos3);
            let mut png = Cursor::new(Vec::new());
            small.write_to(&mut png, ImageFormat::Png).unwrap();
            png.into_inner()
        })
        .collect();

    let mut ico = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut offset = 6 + 16 * sizes.len();
    for (side, png) in sizes.iter().zip(&images) {
        let side = if *side == 256 { 0 } else { *side as u8 };
        ico.extend([side, side, 0, 0, 1, 0, 32, 0]);
        ico.extend((png.len() as u32).to_le_bytes());
        ico.extend((offset as u32).to_le_bytes());
        offset += png.len();
    }
    ico.extend(images.concat());
    std::fs::write(&output, ico).unwrap();
    std::fs::write(
        std::path::Path::new(&output).with_extension("png"),
        images.last().unwrap(),
    )
    .unwrap();
}
