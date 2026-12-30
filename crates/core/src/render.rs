//! Dibujo de anotaciones. La pantalla y la exportación usan `sprite`,
//! así que lo que se ve es lo que se exporta.

use std::f32::consts::PI;

use image::{Rgba, RgbaImage, imageops};
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform,
};

use crate::annotation::{arrow_line, cloud_outline};
use crate::erase::Fill;
use crate::{
    Annotation, ArrowStyle, Border, Color, Frame, HideStyle, Point, Shape, StampKind, TextStyle,
    text,
};

/// Un trozo de dibujo (alfa sin premultiplicar) y dónde va, en píxeles de salida.
pub struct Sprite {
    pub image: RgbaImage,
    pub x: i32,
    pub y: i32,
}

/// Qué parte de la imagen se dibuja y a qué tamaño.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub frame: Frame,
    /// Píxeles de salida por píxel de la imagen.
    pub scale: f32,
    /// Tamaño de la salida; fuera de ella no se dibuja.
    pub output: (u32, u32),
}

impl View {
    fn map(&self, p: Point) -> Point {
        Point::new(
            (p.x - self.frame.x as f32) * self.scale,
            (p.y - self.frame.y as f32) * self.scale,
        )
    }
}

const SHADOW_ALPHA: f32 = 0.38;
/// Resaltador sobre fondo oscuro: tiñe todo por igual.
const MARKER_ALPHA: f32 = 0.45;
/// Sobre fondo claro puede ser más intenso, porque las letras oscuras no se tiñen.
const MARKER_ON_LIGHT: f32 = 0.6;

/// Una figura de un solo color.
struct Layer {
    path: Path,
    color: Color,
    fill: bool,
    /// Lo que el trazo sobresale a cada lado del contorno, en píxeles de salida.
    half: f32,
}

/// Borde de contraste y sombra, que siguen a la primera capa.
struct Relief {
    border: f32,
    blur: usize,
    offset: f32,
}

/// Dibuja una anotación. `number` es el de los contadores; `source`, la imagen original.
pub fn sprite(
    annotation: &Annotation,
    number: usize,
    source: &RgbaImage,
    view: &View,
) -> Option<Sprite> {
    if let Shape::Hide {
        from,
        to,
        style,
        seed,
    } = annotation.shape
    {
        return hide(annotation, (from, to), style, seed, source, view);
    }
    if let Shape::Erase { points } = &annotation.shape {
        return erase(points, source, view);
    }

    let width = annotation.width * view.scale;
    let layers = layers(annotation, number, view)?;
    let border = match annotation.shape {
        Shape::Text { border, .. } => border,
        _ => Border::default(),
    };
    let relief = match annotation.shape {
        Shape::Marker { .. }
        | Shape::Text {
            style: TextStyle::Plain,
            ..
        } => None,
        _ => Some(Relief {
            border: (width * 0.34 * border.width).max(1.25),
            blur: ((width * 0.22).round() as usize).max(1),
            offset: width * 0.2,
        }),
    };

    let base = layers.first()?;
    // Tres pasadas de desenfoque se extienden como mucho 3 × blur.
    let margin = base.half
        + 2.0
        + relief
            .as_ref()
            .map_or(0.0, |r| r.border + r.blur as f32 * 3.0 + r.offset);
    let b = base.path.bounds();
    let x0 = (b.left() - margin).floor().max(0.0) as i32;
    let y0 = (b.top() - margin).floor().max(0.0) as i32;
    let x1 = (b.right() + margin).ceil().min(view.output.0 as f32) as i32;
    let y1 = (b.bottom() + margin).ceil().min(view.output.1 as f32) as i32;
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
    let origin = Transform::from_translate(-x0 as f32, -y0 as f32);
    let mut pixmap = Pixmap::new(w, h)?;

    if let Some(relief) = &relief {
        let outer = base.half + relief.border;
        let shadow_at = origin.post_translate(0.0, relief.offset);
        draw(
            &mut pixmap,
            &base.path,
            Color::INK,
            base.fill,
            outer,
            shadow_at,
        );
        shadow(&mut pixmap, relief.blur);
        let border = border.color_for(annotation.color);
        draw(&mut pixmap, &base.path, border, base.fill, outer, origin);
    }
    for layer in &layers {
        draw(
            &mut pixmap,
            &layer.path,
            layer.color,
            layer.fill,
            layer.half,
            origin,
        );
    }

    let light = match annotation.shape {
        Shape::Marker { from, to } => Some(is_light(source, from, to)),
        _ => None,
    };
    let mut data = Vec::with_capacity(pixmap.data().len());
    for (i, p) in pixmap.pixels().iter().enumerate() {
        let c = p.demultiply();
        let opacity = match light {
            _ if c.alpha() == 0 => 0.0,
            None => 1.0,
            Some(false) => MARKER_ALPHA,
            // Como la tinta de un marcador: tiñe el papel y deja oscuro lo oscuro.
            Some(true) => {
                let (x, y) = (x0 as u32 + i as u32 % w, y0 as u32 + i as u32 / w);
                MARKER_ON_LIGHT * brightness_under(source, view, x, y)
            }
        };
        let alpha = (c.alpha() as f32 * opacity).round() as u8;
        data.extend_from_slice(&[c.red(), c.green(), c.blue(), alpha]);
    }
    Some(Sprite {
        image: RgbaImage::from_raw(w, h, data)?,
        x: x0,
        y: y0,
    })
}

/// Claridad de un píxel, de 0 a 1. Lo transparente cuenta como blanco.
fn brightness(p: &Rgba<u8>) -> f32 {
    let [r, g, b, a] = p.0.map(|v| v as f32 / 255.0);
    1.0 - a + a * (0.299 * r + 0.587 * g + 0.114 * b)
}

/// Claridad media de la imagen bajo un píxel de salida. Al reducir se promedia,
/// igual que la imagen en pantalla.
fn brightness_under(source: &RgbaImage, view: &View, x: u32, y: u32) -> f32 {
    let samples = ((1.0 / view.scale).ceil() as u32).clamp(1, 4);
    let find = |out: u32, sample: u32, start: u32, size: u32| {
        let at = (out as f32 + (sample as f32 + 0.5) / samples as f32) / view.scale;
        (start + at as u32).min(size - 1)
    };
    let mut sum = 0.0;
    for row in 0..samples {
        for column in 0..samples {
            sum += brightness(source.get_pixel(
                find(x, column, view.frame.x, source.width()),
                find(y, row, view.frame.y, source.height()),
            ));
        }
    }
    sum / (samples * samples) as f32
}

/// Si lo que hay entre dos esquinas es claro en conjunto. No depende del zoom.
fn is_light(source: &RgbaImage, from: Point, to: Point) -> bool {
    const SAMPLES: u32 = 48;
    let find = |a: f32, b: f32, i: u32, size: u32| {
        let at = a + (b - a) * (i as f32 + 0.5) / SAMPLES as f32;
        at.clamp(0.0, size as f32 - 1.0) as u32
    };
    let mut sum = 0.0;
    for row in 0..SAMPLES {
        for column in 0..SAMPLES {
            sum += brightness(source.get_pixel(
                find(from.x, to.x, column, source.width()),
                find(from.y, to.y, row, source.height()),
            ));
        }
    }
    sum / (SAMPLES * SAMPLES) as f32 >= 0.5
}

fn layers(annotation: &Annotation, number: usize, view: &View) -> Option<Vec<Layer>> {
    let color = annotation.color;
    let width = annotation.width * view.scale;
    let half = (width * 0.42).max(0.6);
    let stroke = |path: Path, half: f32| Layer {
        path,
        color,
        fill: false,
        half,
    };
    let solid = |path: Path, color: Color, half: f32| Layer {
        path,
        color,
        fill: true,
        half,
    };
    let mapped = |points: &[Point]| points.iter().map(|p| view.map(*p)).collect::<Vec<_>>();

    Some(match &annotation.shape {
        Shape::Arrow { from, to, style } => {
            let line = Line::new(mapped(&arrow_line(*from, *to, *style)))?;
            if *style == ArrowStyle::Thin {
                vec![stroke(thin_arrow(&line, width)?, (width * 0.27).max(0.6))]
            } else {
                let path = fat_arrow(&line, width, *style == ArrowStyle::Double)?;
                vec![solid(path, color, (width * 0.28).max(0.5))]
            }
        }
        Shape::Line { from, to } => vec![stroke(smooth_path(&mapped(&[*from, *to]))?, half)],
        Shape::Rect { from, to, filled } => {
            let b = bounds(view.map(*from), view.map(*to))?;
            let path = rounded_rect(b, width * 0.9)?;
            if *filled {
                vec![solid(path, color, 0.0)]
            } else {
                vec![stroke(path, half)]
            }
        }
        Shape::Ellipse { from, to } => {
            let b = bounds(view.map(*from), view.map(*to))?;
            vec![stroke(PathBuilder::from_oval(b)?, half)]
        }
        Shape::Cloud { from, to } => {
            let outline = mapped(&cloud_outline(*from, *to, annotation.width));
            vec![stroke(polygon(&outline)?, half)]
        }
        Shape::Pencil { points } => vec![stroke(smooth_path(&mapped(points))?, half)],
        Shape::Marker { from, to } => {
            let b = bounds(view.map(*from), view.map(*to))?;
            vec![solid(rounded_rect(b, width * 0.3)?, color, 0.0)]
        }
        Shape::Counter { at } => {
            let center = view.map(*at);
            let radius = annotation.radius() * view.scale;
            let digits = number.to_string();
            let size = radius * [1.35, 1.35, 1.1, 0.85][digits.len().min(3)];
            vec![
                solid(
                    PathBuilder::from_circle(center.x, center.y, radius)?,
                    color,
                    0.0,
                ),
                solid(centered_text(&digits, size, center)?, color.contrast(), 0.0),
            ]
        }
        Shape::Stamp { at, kind } => {
            let center = view.map(*at);
            let radius = annotation.radius() * view.scale;
            let place = |points: &[(f32, f32)]| {
                let at =
                    |(x, y): &(f32, f32)| Point::new(center.x + x * radius, center.y + y * radius);
                points.iter().map(at).collect::<Vec<_>>()
            };
            let symbol = match kind {
                // Estas dos figuras son el sello entero, sin círculo.
                StampKind::Star => {
                    let tips = (0..10).map(|i| {
                        let (sin, cos) = (i as f32 * PI / 5.0).sin_cos();
                        let r = if i % 2 == 0 { 0.98 } else { 0.5 };
                        (sin * r, 0.06 - cos * r)
                    });
                    let star = polygon(&place(&tips.collect::<Vec<_>>()))?;
                    return Some(vec![solid(star, color, radius * 0.1)]);
                }
                StampKind::Heart => {
                    return Some(vec![solid(heart(center, radius)?, color, radius * 0.06)]);
                }
                StampKind::Check => {
                    lines(&[&place(&[(-0.44, 0.04), (-0.12, 0.36), (0.46, -0.32)])])?
                }
                StampKind::Cross => lines(&[
                    &place(&[(-0.35, -0.35), (0.35, 0.35)]),
                    &place(&[(0.35, -0.35), (-0.35, 0.35)]),
                ])?,
                StampKind::Question => centered_text("?", radius * 1.5, center)?,
                StampKind::Warning => centered_text("!", radius * 1.5, center)?,
            };
            let drawn = matches!(kind, StampKind::Check | StampKind::Cross);
            vec![
                solid(
                    PathBuilder::from_circle(center.x, center.y, radius)?,
                    color,
                    0.0,
                ),
                Layer {
                    path: symbol,
                    color: color.contrast(),
                    fill: !drawn,
                    half: if drawn { radius * 0.13 } else { 0.0 },
                },
            ]
        }
        Shape::Text {
            at, text, style, ..
        } => {
            let size = annotation.font_size() * view.scale;
            let origin = view.map(*at);
            let layout = text::layout(text, size);
            let place = Transform::from_translate(origin.x, origin.y);
            let letters = layout.path?.transform(place)?;
            if *style == TextStyle::Boxed {
                let (px, py) = (size * 0.32, size * 0.1);
                let b = Rect::from_ltrb(
                    origin.x - px,
                    origin.y - py,
                    origin.x + layout.width + px,
                    origin.y + layout.height + py,
                )?;
                vec![
                    solid(rounded_rect(b, size * 0.28)?, color, 0.0),
                    solid(letters, color.contrast(), 0.0),
                ]
            } else {
                vec![solid(letters, color, 0.0)]
            }
        }
        Shape::Hide { .. } | Shape::Erase { .. } => return None,
    })
}

/// Tapa una zona con un dibujo opaco. Pixelado y desenfoque parten de los mismos
/// bloques: pocos promedios, con el color alterado al azar. El detalle se pierde
/// antes de difuminar, así que no hay nada que recuperar.
fn hide(
    annotation: &Annotation,
    (from, to): (Point, Point),
    style: HideStyle,
    seed: u64,
    source: &RgbaImage,
    view: &View,
) -> Option<Sprite> {
    let limit = |v: f32, max: u32| v.clamp(0.0, max as f32) as u32;
    let x0 = limit(from.x.min(to.x).floor(), source.width());
    let y0 = limit(from.y.min(to.y).floor(), source.height());
    let x1 = limit(from.x.max(to.x).ceil(), source.width());
    let y1 = limit(from.y.max(to.y).ceil(), source.height());
    if x1 <= x0 || y1 <= y0 {
        return None;
    }

    // Se redondea hacia fuera: no debe asomar ni medio píxel de lo tapado.
    let a = view.map(Point::new(x0 as f32, y0 as f32));
    let b = view.map(Point::new(x1 as f32, y1 as f32));
    let (left, top) = (a.x.floor() as i32, a.y.floor() as i32);
    let (w, h) = (
        (b.x.ceil() as i32 - left).max(1) as u32,
        (b.y.ceil() as i32 - top).max(1) as u32,
    );

    let full = if style == HideStyle::Solid {
        let c = annotation.color;
        RgbaImage::from_pixel(w, h, Rgba([c.r, c.g, c.b, 255]))
    } else {
        let block = ((annotation.width * 1.5).round() as u32).max(12);
        let mosaic = mosaic(source, (x0, y0, x1, y1), block, seed);
        if style == HideStyle::Blur {
            imageops::resize(&mosaic, w, h, imageops::FilterType::Gaussian)
        } else {
            let step = block as f32 * view.scale;
            RgbaImage::from_fn(w, h, |x, y| {
                let column = ((x as f32 / step) as u32).min(mosaic.width() - 1);
                let row = ((y as f32 / step) as u32).min(mosaic.height() - 1);
                *mosaic.get_pixel(column, row)
            })
        }
    };

    // Recortar lo que cae fuera de la salida.
    let (cx, cy) = (left.max(0), top.max(0));
    let right = (left + w as i32).min(view.output.0 as i32);
    let bottom = (top + h as i32).min(view.output.1 as i32);
    if right <= cx || bottom <= cy {
        return None;
    }
    let image = imageops::crop_imm(
        &full,
        (cx - left) as u32,
        (cy - top) as u32,
        (right - cx) as u32,
        (bottom - cy) as u32,
    )
    .to_image();
    Some(Sprite {
        image,
        x: cx,
        y: cy,
    })
}

/// Rellena un contorno con los colores de alrededor. Es opaco hasta el borde: no debe
/// asomar ni medio píxel de lo borrado.
fn erase(points: &[Point], source: &RgbaImage, view: &View) -> Option<Sprite> {
    /// En cuántas partes se calcula el color; entre ellas cambia poco a poco.
    const PARTS: usize = 40;
    let mapped: Vec<Point> = points.iter().map(|p| view.map(*p)).collect();
    let path = polygon(&mapped)?;
    let grow = (view.scale * 0.5).max(0.5);
    let end = view.map(Point::new(source.width() as f32, source.height() as f32));
    let b = path.bounds();
    let x0 = (b.left() - grow - 1.0).floor().max(0.0) as i32;
    let y0 = (b.top() - grow - 1.0).floor().max(0.0) as i32;
    let x1 = (b.right() + grow + 1.0)
        .min(view.output.0 as f32)
        .min(end.x)
        .ceil() as i32;
    let y1 = (b.bottom() + grow + 1.0)
        .min(view.output.1 as f32)
        .min(end.y)
        .ceil() as i32;
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
    let mut pixmap = Pixmap::new(w, h)?;
    let origin = Transform::from_translate(-x0 as f32, -y0 as f32);
    draw(&mut pixmap, &path, Color::INK, true, grow, origin);

    // La cuadrícula va con la zona entera, no con lo visible: así el color no cambia
    // al mover la vista ni al exportar.
    let fill = Fill::new(points, source);
    let (left, top) = (b.left(), b.top());
    let step = |size: f32| (size / PARTS as f32).max(0.001);
    let (sx, sy) = (step(b.width()), step(b.height()));
    let colors: Vec<[f32; 3]> = (0..=PARTS)
        .flat_map(|row| (0..=PARTS).map(move |column| (column as f32, row as f32)))
        .map(|(column, row)| {
            fill.at(Point::new(
                (left + column * sx) / view.scale + view.frame.x as f32,
                (top + row * sy) / view.scale + view.frame.y as f32,
            ))
        })
        .collect();
    let color = |x: f32, y: f32| {
        let place = |v: f32, step: f32| {
            let v = (v / step).clamp(0.0, PARTS as f32);
            let cell = (v as usize).min(PARTS - 1);
            (cell, v - cell as f32)
        };
        let ((column, fx), (row, fy)) = (place(x - left, sx), place(y - top, sy));
        let node = |c: usize, r: usize| colors[(row + r) * (PARTS + 1) + column + c];
        let (a, b, c, d) = (node(0, 0), node(1, 0), node(0, 1), node(1, 1));
        [0, 1, 2].map(|i| {
            let up = a[i] + (b[i] - a[i]) * fx;
            let down = c[i] + (d[i] - c[i]) * fx;
            (up + (down - up) * fy).round() as u8
        })
    };
    let image = RgbaImage::from_fn(w, h, |x, y| {
        let covered = pixmap.pixel(x, y).is_some_and(|p| p.alpha() > 0);
        if !covered {
            return Rgba([0; 4]);
        }
        let [r, g, b] = color((x0 as u32 + x) as f32 + 0.5, (y0 as u32 + y) as f32 + 0.5);
        Rgba([r, g, b, 255])
    });
    Some(Sprite {
        image,
        x: x0,
        y: y0,
    })
}

/// Un píxel opaco por bloque: su color medio, alterado al azar.
fn mosaic(
    source: &RgbaImage,
    (x0, y0, x1, y1): (u32, u32, u32, u32),
    block: u32,
    seed: u64,
) -> RgbaImage {
    let mut random = seed;
    RgbaImage::from_fn(
        (x1 - x0).div_ceil(block),
        (y1 - y0).div_ceil(block),
        |column, row| {
            let (left, top) = (x0 + column * block, y0 + row * block);
            let mut sum = [0u64; 3];
            let mut count = 0;
            for y in top..(top + block).min(y1) {
                for x in left..(left + block).min(x1) {
                    let p = source.get_pixel(x, y);
                    let alpha = p[3] as u64;
                    for (s, v) in sum.iter_mut().zip(p.0) {
                        // Lo transparente cuenta como blanco.
                        *s += (v as u64 * alpha + 255 * (255 - alpha)) / 255;
                    }
                    count += 1;
                }
            }
            let color = sum.map(|s| {
                // splitmix64
                random = random.wrapping_add(0x9E37_79B9_7F4A_7C15);
                let mut z = random;
                z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
                let noise = ((z ^ (z >> 31)) % 25) as i64 - 12;
                ((s / count) as i64 + noise).clamp(0, 255) as u8
            });
            Rgba([color[0], color[1], color[2], 255])
        },
    )
}

/// Línea que se puede recorrer por distancia desde su inicio.
struct Line {
    points: Vec<Point>,
    length: f32,
}

impl Line {
    fn new(points: Vec<Point>) -> Option<Self> {
        let length = points.windows(2).map(|p| p[0].distance(p[1])).sum();
        (length >= 0.5).then_some(Self { points, length })
    }

    /// Punto a `along` del inicio y apartado `side` del eje.
    fn at(&self, along: f32, side: f32) -> Point {
        let mut left = along;
        let last = self.points.len() - 2;
        for (i, pair) in self.points.windows(2).enumerate() {
            let (a, b) = (pair[0], pair[1]);
            let size = a.distance(b);
            if (left <= size || i == last) && size > 0.0 {
                let (dx, dy) = ((b.x - a.x) / size, (b.y - a.y) / size);
                return Point::new(a.x + dx * left - dy * side, a.y + dy * left + dx * side);
            }
            left -= size;
        }
        self.points[0]
    }
}

/// Flecha rellena. La clásica tiene la cola fina; la doble, una punta en cada extremo.
/// Las cortas se encogen enteras.
fn fat_arrow(line: &Line, width: f32, double: bool) -> Option<Path> {
    let length = line.length;
    let w = width.min(length / if double { 7.5 } else { 4.0 });
    let head = w * 3.2;
    let neck = head * 0.86;
    let start = if double { neck } else { 0.0 };
    let end = length - neck;
    let steps = line.points.len().max(2);
    let body: Vec<(f32, f32)> = (0..steps)
        .map(|i| {
            let t = i as f32 / (steps - 1) as f32;
            let half = if double { 0.55 } else { 0.16 + 0.62 * t };
            (start + (end - start) * t, w * half)
        })
        .collect();

    let mut outline = Vec::new();
    if double {
        outline.push(line.at(0.0, 0.0));
        outline.push(line.at(head, w * 1.9));
    }
    outline.extend(body.iter().map(|(along, half)| line.at(*along, *half)));
    outline.push(line.at(length - head, w * 1.9));
    outline.push(line.at(length, 0.0));
    outline.push(line.at(length - head, -w * 1.9));
    outline.extend(
        body.iter()
            .rev()
            .map(|(along, half)| line.at(*along, -half)),
    );
    if double {
        outline.push(line.at(head, -w * 1.9));
    }
    polygon(&outline)
}

/// Un texto con su dibujo, no su línea, centrado en un punto.
fn centered_text(text: &str, size: f32, center: Point) -> Option<Path> {
    let path = text::layout(text, size).path?;
    let b = path.bounds();
    path.transform(Transform::from_translate(
        center.x - (b.left() + b.right()) / 2.0,
        center.y - (b.top() + b.bottom()) / 2.0,
    ))
}

/// Trazos rectos sueltos, cada uno por sus puntos.
fn lines(strokes: &[&[Point]]) -> Option<Path> {
    let mut p = PathBuilder::new();
    for stroke in strokes {
        let (first, rest) = stroke.split_first()?;
        p.move_to(first.x, first.y);
        for point in rest {
            p.line_to(point.x, point.y);
        }
    }
    p.finish()
}

fn heart(center: Point, radius: f32) -> Option<Path> {
    let x = |v: f32| center.x + v * radius;
    let y = |v: f32| center.y + v * radius;
    let mut p = PathBuilder::new();
    p.move_to(x(0.0), y(-0.45));
    p.cubic_to(x(0.2), y(-1.0), x(0.94), y(-0.98), x(0.94), y(-0.28));
    p.cubic_to(x(0.94), y(0.3), x(0.3), y(0.58), x(0.0), y(0.9));
    p.cubic_to(x(-0.3), y(0.58), x(-0.94), y(0.3), x(-0.94), y(-0.28));
    p.cubic_to(x(-0.94), y(-0.98), x(-0.2), y(-1.0), x(0.0), y(-0.45));
    p.close();
    p.finish()
}

/// Une los puntos y cierra la figura.
fn polygon(points: &[Point]) -> Option<Path> {
    let (first, rest) = points.split_first()?;
    let mut p = PathBuilder::new();
    p.move_to(first.x, first.y);
    for point in rest {
        p.line_to(point.x, point.y);
    }
    p.close();
    p.finish()
}

fn thin_arrow(line: &Line, width: f32) -> Option<Path> {
    let length = line.length;
    let head = (width * 2.2).min(length * 0.45);
    let (a, b) = (line.at(0.0, 0.0), line.at(length, 0.0));
    let wings = [
        line.at(length - head, head * 0.72),
        line.at(length - head, -head * 0.72),
    ];
    let mut p = PathBuilder::new();
    p.move_to(a.x, a.y);
    p.line_to(b.x, b.y);
    p.move_to(wings[0].x, wings[0].y);
    p.line_to(b.x, b.y);
    p.line_to(wings[1].x, wings[1].y);
    p.finish()
}

fn bounds(a: Point, b: Point) -> Option<Rect> {
    let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
    let (y0, y1) = (a.y.min(b.y), a.y.max(b.y));
    // Una figura aplastada sigue siendo visible.
    Rect::from_ltrb(x0, y0, x1.max(x0 + 0.5), y1.max(y0 + 0.5))
}

fn rounded_rect(b: Rect, radius: f32) -> Option<Path> {
    let r = radius.min(b.width() / 2.0).min(b.height() / 2.0);
    let (l, t, right, bottom) = (b.left(), b.top(), b.right(), b.bottom());
    let mut p = PathBuilder::new();
    p.move_to(l + r, t);
    p.line_to(right - r, t);
    p.quad_to(right, t, right, t + r);
    p.line_to(right, bottom - r);
    p.quad_to(right, bottom, right - r, bottom);
    p.line_to(l + r, bottom);
    p.quad_to(l, bottom, l, bottom - r);
    p.line_to(l, t + r);
    p.quad_to(l, t, l + r, t);
    p.close();
    p.finish()
}

/// Curva que pasa por el medio de cada par de puntos, para quitar el temblor de la mano.
fn smooth_path(points: &[Point]) -> Option<Path> {
    let (first, last) = (points.first()?, points.last()?);
    let mut p = PathBuilder::new();
    p.move_to(first.x, first.y);
    for pair in points.windows(2).skip(1) {
        let [a, b] = pair else { continue };
        p.quad_to(a.x, a.y, (a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    }
    p.line_to(last.x, last.y);
    p.finish()
}

/// Convierte lo dibujado en una sombra negra difuminada.
fn shadow(pixmap: &mut Pixmap, blur: usize) {
    let width = pixmap.width() as usize;
    let (pixels, _) = pixmap.data_mut().as_chunks_mut::<4>();
    let mut alpha: Vec<u8> = pixels.iter().map(|p| p[3]).collect();
    for _ in 0..3 {
        blur_rows(&mut alpha, width, blur);
        blur_columns(&mut alpha, width, blur);
    }
    for (pixel, a) in pixels.iter_mut().zip(alpha) {
        *pixel = [0, 0, 0, (a as f32 * SHADOW_ALPHA).round() as u8];
    }
}

/// Traza la figura `grow` a cada lado, con esquinas redondas, y opcionalmente la rellena.
fn draw(
    pixmap: &mut Pixmap,
    path: &Path,
    color: Color,
    fill: bool,
    grow: f32,
    transform: Transform,
) {
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.r, color.g, color.b, 255);
    paint.anti_alias = true;
    let stroke = Stroke {
        width: grow * 2.0,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    if fill {
        pixmap.fill_path(path, &paint, FillRule::Winding, transform, None);
    }
    if grow > 0.0 {
        pixmap.stroke_path(path, &paint, &stroke, transform, None);
    }
}

fn blur_rows(alpha: &mut [u8], width: usize, radius: usize) {
    let mut line = vec![0; width];
    for row in alpha.chunks_exact_mut(width) {
        line.copy_from_slice(row);
        blur_line(&line, radius, |i, v| row[i] = v);
    }
}

/// Suma filas enteras a la vez: mucho más rápido que recorrer columna por columna.
fn blur_columns(alpha: &mut [u8], width: usize, radius: usize) {
    let source = alpha.to_vec();
    let rows: Vec<&[u8]> = source.chunks_exact(width).collect();
    let mut sums = vec![0u32; width];
    let add = |sums: &mut [u32], row: Option<&&[u8]>| {
        for (sum, v) in sums.iter_mut().zip(row.into_iter().flat_map(|r| r.iter())) {
            *sum += *v as u32;
        }
    };
    for row in rows.iter().take(radius) {
        add(&mut sums, Some(row));
    }
    let window = (radius * 2 + 1) as f32;
    for (y, out) in alpha.chunks_exact_mut(width).enumerate() {
        add(&mut sums, rows.get(y + radius));
        for (v, sum) in out.iter_mut().zip(&sums) {
            *v = (*sum as f32 / window) as u8;
        }
        if y >= radius {
            for (sum, v) in sums.iter_mut().zip(rows[y - radius]) {
                *sum -= *v as u32;
            }
        }
    }
}

/// Promedio móvil; su coste no depende del radio.
fn blur_line(line: &[u8], radius: usize, mut set: impl FnMut(usize, u8)) {
    let window = (radius * 2 + 1) as u32;
    let mut sum: u32 = line.iter().take(radius).map(|v| *v as u32).sum();
    for i in 0..line.len() {
        sum += line.get(i + radius).copied().unwrap_or(0) as u32;
        set(i, (sum / window) as u8);
        if i >= radius {
            sum -= line[i - radius] as u32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Tool;

    const BLUE: [u8; 4] = [0x2F, 0x7D, 0xF6, 255];

    fn view(width: u32, height: u32) -> View {
        View {
            frame: Frame {
                x: 0,
                y: 0,
                width,
                height,
            },
            scale: 1.0,
            output: (width, height),
        }
    }

    fn render(a: &Annotation) -> Option<Sprite> {
        sprite(a, 1, &RgbaImage::new(200, 120), &view(200, 120))
    }

    fn annotation(tool: Tool, points: &[(f32, f32)]) -> Annotation {
        let at = |p: &(f32, f32)| Point::new(p.0, p.1);
        let mut a = Annotation::start(tool, at(&points[0]), Color::BLUE, 10.0);
        points[1..].iter().for_each(|p| a.extend(at(p)));
        a
    }

    fn arrow(style: ArrowStyle) -> Annotation {
        annotation(Tool::Arrow(style), &[(20.0, 50.0), (180.0, 50.0)])
    }

    fn at(s: &Sprite, x: i32, y: i32) -> [u8; 4] {
        s.image.get_pixel((x - s.x) as u32, (y - s.y) as u32).0
    }

    /// Altura de color azul en una columna.
    fn thickness(s: &Sprite, x: i32) -> usize {
        (0..s.image.height() as i32)
            .filter(|y| at(s, x, s.y + y) == BLUE)
            .count()
    }

    #[test]
    fn classic_arrow_tapers_towards_the_tail() {
        let s = render(&arrow(ArrowStyle::Classic)).unwrap();
        let (tail, middle, head) = (thickness(&s, 30), thickness(&s, 120), thickness(&s, 152));
        assert!(tail > 0 && tail < middle && middle < head);
    }

    #[test]
    fn double_arrow_is_symmetric() {
        let s = render(&arrow(ArrowStyle::Double)).unwrap();
        assert!(thickness(&s, 46) > thickness(&s, 100));
        assert!(thickness(&s, 46).abs_diff(thickness(&s, 153)) <= 2);
    }

    #[test]
    fn curved_arrow_leaves_the_straight_line() {
        let mut a = arrow(ArrowStyle::Curved);
        a.translate(0.0, 40.0);
        let s = render(&a).unwrap();
        assert_ne!(at(&s, 100, 90), BLUE);
        assert!(thickness(&s, 100) > 0);
    }

    #[test]
    fn every_arrow_has_white_border_and_shadow() {
        use ArrowStyle::*;
        for style in [Classic, Thin, Double, Curved] {
            let s = render(&arrow(style)).unwrap();
            assert!(s.image.pixels().any(|p| p.0 == [255, 255, 255, 255]));
            assert!(
                s.image
                    .pixels()
                    .any(|p| p[0] == 0 && p[3] > 20 && p[3] < 120)
            );
        }
    }

    #[test]
    fn shapes_are_hollow_unless_filled() {
        let points = [(30.0, 30.0), (150.0, 90.0)];
        for tool in [Tool::Rect, Tool::Ellipse] {
            let s = render(&annotation(tool, &points)).unwrap();
            assert_eq!(at(&s, 90, 30), BLUE);
            assert_eq!(at(&s, 90, 60)[3], 0);
        }
        let s = render(&annotation(Tool::FilledRect, &points)).unwrap();
        assert_eq!(at(&s, 90, 60), BLUE);
        let s = render(&annotation(Tool::Cloud, &points)).unwrap();
        assert_eq!(at(&s, 90, 60)[3], 0);
        assert!(thickness(&s, 90) > 0);
    }

    #[test]
    fn marker_lets_the_image_show_through() {
        // De abajo arriba también vale.
        let s = render(&annotation(Tool::Marker, &[(150.0, 70.0), (30.0, 30.0)])).unwrap();
        assert_eq!(at(&s, 90, 50)[..3], BLUE[..3]);
        assert_eq!(at(&s, 90, 50)[3], at(&s, 140, 32)[3]);
        assert!((100..200).contains(&at(&s, 90, 50)[3]));
    }

    #[test]
    fn marker_keeps_dark_letters_but_shows_on_dark_pages() {
        let marker = annotation(Tool::Marker, &[(30.0, 30.0), (150.0, 70.0)]);
        let page = |paper: u8, ink: u8| {
            RgbaImage::from_fn(200, 120, |x, _| {
                let v = if x % 20 < 4 { ink } else { paper };
                Rgba([v, v, v, 255])
            })
        };
        for scale in [1.0, 0.5] {
            let view = View {
                scale,
                output: ((200.0 * scale) as u32, (120.0 * scale) as u32),
                ..view(200, 120)
            };
            let alpha = |page: &RgbaImage, x: f32| {
                let s = sprite(&marker, 1, page, &view).unwrap();
                at(&s, (x * scale) as i32, (50.0 * scale) as i32)[3]
            };
            let light = page(255, 0);
            assert_eq!(alpha(&light, 82.0), 0, "la letra sigue negra");
            assert!(alpha(&light, 92.0) > 140, "el papel se tiñe");
            let dark = page(0, 255);
            assert!(alpha(&dark, 92.0) > 100, "se ve sobre negro");
        }
    }

    #[test]
    fn text_and_counter_are_drawn() {
        for style in [TextStyle::Outline, TextStyle::Boxed, TextStyle::Plain] {
            let mut a = annotation(Tool::Text(style), &[(20.0, 20.0)]);
            assert!(render(&a).is_none());
            let Shape::Text { text, .. } = &mut a.shape else {
                unreachable!()
            };
            *text = "Año".into();
            let s = render(&a).unwrap();
            assert!(s.image.pixels().any(|p| p.0 == BLUE));
            let white = s.image.pixels().any(|p| p.0 == [255; 4]);
            assert_eq!(white, style != TextStyle::Plain);
        }
        let s = render(&annotation(Tool::Counter, &[(60.0, 60.0)])).unwrap();
        assert_eq!(at(&s, 48, 60), BLUE);
        assert!(s.image.pixels().any(|p| p.0 == [255; 4]));
    }

    #[test]
    fn stamps_fill_their_box_with_a_white_border() {
        for kind in StampKind::ALL {
            let a = annotation(Tool::Stamp(kind), &[(60.0, 60.0)]);
            let s = render(&a).unwrap();
            assert!(s.image.pixels().any(|p| p.0 == [255; 4]), "{kind:?}");
            // El color llega cerca de los cuatro lados de su caja, sin salirse.
            let colored = |x: i32, y: i32| at(&s, x, y) == BLUE;
            let (mut low, mut high) = ((999, 999), (0, 0));
            for y in s.y..s.y + s.image.height() as i32 {
                for x in s.x..s.x + s.image.width() as i32 {
                    if colored(x, y) {
                        low = (low.0.min(x), low.1.min(y));
                        high = (high.0.max(x), high.1.max(y));
                    }
                }
            }
            for edge in [60 - low.0, 60 - low.1, high.0 - 59, high.1 - 59] {
                assert!((16..=22).contains(&edge), "{kind:?}: {low:?} {high:?}");
            }
        }
    }

    #[test]
    fn text_border_can_change_color_and_width() {
        let count = |border: Border, color: [u8; 4]| {
            let mut a = annotation(Tool::Text(TextStyle::Outline), &[(20.0, 20.0)]);
            if let Shape::Text {
                text, border: b, ..
            } = &mut a.shape
            {
                *text = "Hola".into();
                *b = border;
            }
            let s = render(&a).unwrap();
            s.image.pixels().filter(|p| p.0 == color).count()
        };
        let green = Color::GREEN;
        let pixels = [green.r, green.g, green.b, 255];
        let with = |width| Border {
            color: Some(green),
            width,
        };
        assert_eq!(count(Border::default(), pixels), 0);
        assert!(count(with(1.0), pixels) > 0);
        assert!(count(with(1.8), pixels) > count(with(1.0), pixels));
        assert_eq!(count(with(1.0), [255; 4]), 0);
    }

    #[test]
    fn hiding_is_opaque_and_loses_the_detail() {
        // Rayas de un píxel, transparentes en parte: el peor caso para que se cuele algo.
        let source = RgbaImage::from_fn(200, 120, |x, y| {
            let v = if x % 2 == 0 { 0 } else { 255 };
            Rgba([v, v, v, if y < 60 { 255 } else { 90 }])
        });
        for style in [HideStyle::Pixelate, HideStyle::Blur, HideStyle::Solid] {
            let a = annotation(Tool::Hide(style), &[(20.3, 20.7), (150.2, 100.1)]);
            let s = sprite(&a, 0, &source, &view(200, 120)).unwrap();
            assert_eq!((s.x, s.y), (20, 20));
            assert_eq!(s.image.dimensions(), (131, 81));
            assert!(s.image.pixels().all(|p| p[3] == 255));
            // Dentro de un bloque no queda rastro de las rayas.
            let row: Vec<i32> = (1..11).map(|x| s.image.get_pixel(x, 5)[0] as i32).collect();
            assert!(row.windows(2).all(|p| (p[0] - p[1]).abs() < 12), "{row:?}");
        }
    }

    #[test]
    fn the_eraser_covers_whole_pixels_and_only_its_shape() {
        let paper = Rgba([240, 230, 220, 255]);
        let source = RgbaImage::from_fn(200, 120, |x, y| {
            let hidden = (30..100).contains(&x) && (30..80).contains(&y);
            if hidden { Rgba([0, 0, 0, 255]) } else { paper }
        });
        let a = annotation(Tool::Erase, &[(29.6, 29.6), (100.4, 80.4)]);
        for scale in [1.0, 0.37, 2.5] {
            let output = ((200.0 * scale) as u32, (120.0 * scale) as u32);
            let view = View {
                scale,
                output,
                ..view(200, 120)
            };
            let s = sprite(&a, 0, &source, &view).unwrap();
            for x in (30.0 * scale) as i32..(100.0 * scale) as i32 {
                for y in (30.0 * scale) as i32..(80.0 * scale) as i32 {
                    assert_eq!(at(&s, x, y), paper.0, "{x},{y} a {scale}");
                }
            }
        }
        // Un triángulo deja intacta la otra mitad del recuadro que lo contiene.
        let mut a = a;
        a.shape = Shape::Erase {
            points: [(20.0, 20.0), (120.0, 20.0), (20.0, 100.0)]
                .map(|(x, y)| Point::new(x, y))
                .to_vec(),
        };
        let s = sprite(&a, 0, &source, &view(200, 120)).unwrap();
        assert_eq!(at(&s, 30, 30)[3], 255);
        assert_eq!(at(&s, 110, 90)[3], 0);
    }

    #[test]
    fn pixelated_colors_are_not_exact_averages() {
        let source = RgbaImage::from_pixel(200, 120, Rgba([128, 128, 128, 255]));
        let a = annotation(
            Tool::Hide(HideStyle::Pixelate),
            &[(0.0, 0.0), (200.0, 120.0)],
        );
        let s = sprite(&a, 0, &source, &view(200, 120)).unwrap();
        let mut colors: Vec<_> = s.image.pixels().map(|p| p.0).collect();
        colors.sort();
        colors.dedup();
        assert!(colors.len() > 20);
    }

    #[test]
    fn sprite_stays_inside_the_output() {
        let a = annotation(
            Tool::Arrow(ArrowStyle::Classic),
            &[(-50.0, -50.0), (500.0, 500.0)],
        );
        let s = render(&a).unwrap();
        assert!(s.x >= 0 && s.y >= 0);
        assert!(s.x as u32 + s.image.width() <= 200 && s.y as u32 + s.image.height() <= 120);
        let out = annotation(
            Tool::Arrow(ArrowStyle::Classic),
            &[(900.0, 900.0), (990.0, 990.0)],
        );
        assert!(render(&out).is_none());
    }
}
