use std::f32::consts::FRAC_PI_2;
use std::hash::{BuildHasher, RandomState};

use crate::erase::contains;
use crate::text;

/// Un punto en píxeles de la imagen original.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn distance(self, other: Point) -> f32 {
        (self.x - other.x).hypot(self.y - other.y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color {
    pub const CORAL: Color = Color::hex(0xF23D4F);
    pub const AMBER: Color = Color::hex(0xFFB020);
    pub const GREEN: Color = Color::hex(0x1FB574);
    pub const BLUE: Color = Color::hex(0x2F7DF6);
    pub const INK: Color = Color::hex(0x20242C);
    pub const WHITE: Color = Color::hex(0xFFFFFF);

    /// Los seis colores que se ofrecen.
    pub const PALETTE: [Color; 6] = [
        Color::CORAL,
        Color::AMBER,
        Color::GREEN,
        Color::BLUE,
        Color::INK,
        Color::WHITE,
    ];

    pub const fn hex(rgb: u32) -> Self {
        Self {
            r: (rgb >> 16) as u8,
            g: (rgb >> 8) as u8,
            b: rgb as u8,
        }
    }

    /// Color legible para escribir encima de este.
    pub fn contrast(self) -> Color {
        let light = self.r as u32 * 299 + self.g as u32 * 587 + self.b as u32 * 114;
        if light > 160_000 {
            Color::INK
        } else {
            Color::WHITE
        }
    }

    pub const fn to_hex(self) -> u32 {
        (self.r as u32) << 16 | (self.g as u32) << 8 | self.b as u32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrowStyle {
    Classic,
    Thin,
    Double,
    Curved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextStyle {
    Outline,
    Boxed,
    Plain,
}

/// Borde de las letras, o del fondo cuando lo llevan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Border {
    /// `None` elige blanco, o negro si el texto ya es blanco.
    pub color: Option<Color>,
    /// Respecto al borde normal.
    pub width: f32,
}

impl Default for Border {
    fn default() -> Self {
        Self {
            color: None,
            width: 1.0,
        }
    }
}

impl Border {
    pub fn color_for(self, color: Color) -> Color {
        self.color.unwrap_or(if color == Color::WHITE {
            Color::INK
        } else {
            Color::WHITE
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HideStyle {
    Pixelate,
    Blur,
    Solid,
}

/// Dibujos listos que se ponen con un clic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StampKind {
    Check,
    Cross,
    Question,
    Warning,
    Star,
    Heart,
}

impl StampKind {
    pub const ALL: [StampKind; 6] = [
        StampKind::Check,
        StampKind::Cross,
        StampKind::Question,
        StampKind::Warning,
        StampKind::Star,
        StampKind::Heart,
    ];

    /// El color que se espera de cada uno mientras no se elija otro.
    pub const fn color(self) -> Color {
        match self {
            StampKind::Check => Color::GREEN,
            StampKind::Cross | StampKind::Heart => Color::CORAL,
            StampKind::Question => Color::BLUE,
            StampKind::Warning | StampKind::Star => Color::AMBER,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Arrow(ArrowStyle),
    Text(TextStyle),
    Rect,
    FilledRect,
    Ellipse,
    Cloud,
    Line,
    Pencil,
    Marker,
    Counter,
    Stamp(StampKind),
    Hide(HideStyle),
    Erase,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// `from` es la cola y `to` la punta.
    Arrow {
        from: Point,
        to: Point,
        style: ArrowStyle,
    },
    Line {
        from: Point,
        to: Point,
    },
    /// Esquinas opuestas, en cualquier orden.
    Rect {
        from: Point,
        to: Point,
        filled: bool,
    },
    /// Esquinas opuestas del rectángulo que la contiene.
    Ellipse {
        from: Point,
        to: Point,
    },
    /// Esquinas opuestas del rectángulo que la contiene.
    Cloud {
        from: Point,
        to: Point,
    },
    Pencil {
        points: Vec<Point>,
    },
    /// Franja translúcida entre dos esquinas opuestas.
    Marker {
        from: Point,
        to: Point,
    },
    /// Círculo numerado. El número lo da su orden en el documento.
    Counter {
        at: Point,
    },
    /// `at` es el centro.
    Stamp {
        at: Point,
        kind: StampKind,
    },
    /// `at` es la esquina superior izquierda del texto.
    Text {
        at: Point,
        text: String,
        style: TextStyle,
        border: Border,
    },
    /// Tapa la imagen. `seed` altera los colores para que no se pueda deducir lo tapado.
    Hide {
        from: Point,
        to: Point,
        style: HideStyle,
        seed: u64,
    },
    /// Borra lo que hay dentro del contorno, que se cierra solo, y pone los colores
    /// que lo rodean.
    Erase {
        points: Vec<Point>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Annotation {
    pub shape: Shape,
    pub color: Color,
    /// Grosor base en píxeles de la imagen original.
    pub width: f32,
}

const MIN_WIDTH: f32 = 2.0;

impl Annotation {
    pub fn start(tool: Tool, at: Point, color: Color, width: f32) -> Self {
        let (from, to) = (at, at);
        let shape = match tool {
            Tool::Arrow(style) => Shape::Arrow { from, to, style },
            Tool::Text(style) => Shape::Text {
                at,
                text: String::new(),
                style,
                border: Border::default(),
            },
            Tool::Line => Shape::Line { from, to },
            Tool::Rect | Tool::FilledRect => Shape::Rect {
                from,
                to,
                filled: tool == Tool::FilledRect,
            },
            Tool::Ellipse => Shape::Ellipse { from, to },
            Tool::Cloud => Shape::Cloud { from, to },
            Tool::Pencil => Shape::Pencil { points: vec![at] },
            Tool::Marker => Shape::Marker { from, to },
            Tool::Counter => Shape::Counter { at },
            Tool::Stamp(kind) => Shape::Stamp { at, kind },
            Tool::Hide(style) => Shape::Hide {
                from,
                to,
                style,
                // Azar del sistema, sin añadir otra librería.
                seed: RandomState::new().hash_one(0),
            },
            Tool::Erase => Shape::Erase {
                points: vec![at; 4],
            },
        };
        Self {
            shape,
            color,
            width,
        }
    }

    /// Continúa el dibujo hasta donde está ahora el ratón.
    pub fn extend(&mut self, at: Point) {
        match &mut self.shape {
            Shape::Arrow { to, .. }
            | Shape::Line { to, .. }
            | Shape::Rect { to, .. }
            | Shape::Ellipse { to, .. }
            | Shape::Cloud { to, .. }
            | Shape::Marker { to, .. }
            | Shape::Hide { to, .. } => *to = at,
            Shape::Pencil { points } => {
                // Los puntos demasiado juntos solo añaden temblor.
                let far = |p: &Point| p.distance(at) >= self.width * 0.2;
                if points.last().is_none_or(far) {
                    points.push(at);
                }
            }
            Shape::Counter { at: center } | Shape::Stamp { at: center, .. } => *center = at,
            // Arrastrando es un recuadro. Los polígonos se crean ya con sus puntos.
            Shape::Erase { points } => {
                if let Some(from) = points.first().copied() {
                    let corner = |x, y| Point::new(x, y);
                    *points = vec![from, corner(at.x, from.y), at, corner(from.x, at.y)];
                }
            }
            Shape::Text { .. } => {}
        }
    }

    /// Falso si es tan pequeña que solo fue un clic accidental.
    pub fn is_meaningful(&self) -> bool {
        match &self.shape {
            Shape::Arrow { from, to, .. }
            | Shape::Line { from, to }
            | Shape::Rect { from, to, .. }
            | Shape::Ellipse { from, to }
            | Shape::Cloud { from, to }
            | Shape::Marker { from, to }
            | Shape::Hide { from, to, .. } => from.distance(*to) >= self.width * 0.5,
            Shape::Pencil { points } => points.len() > 1,
            Shape::Erase { points } => {
                let (a, b) = around(points);
                points.len() > 2 && b.x - a.x >= 1.0 && b.y - a.y >= 1.0
            }
            Shape::Counter { .. } | Shape::Stamp { .. } => true,
            Shape::Text { text, .. } => !text.trim().is_empty(),
        }
    }

    pub fn font_size(&self) -> f32 {
        self.width * 3.0
    }

    /// Radio de los contadores y los sellos.
    pub fn radius(&self) -> f32 {
        self.width * self.radius_factor()
    }

    fn radius_factor(&self) -> f32 {
        match self.shape {
            Shape::Stamp { .. } => 2.0,
            _ => 1.6,
        }
    }

    /// Esquinas superior izquierda e inferior derecha, sin contar borde ni sombra.
    pub fn bounds(&self) -> (Point, Point) {
        match &self.shape {
            Shape::Arrow { from, to, style } => around(&arrow_line(*from, *to, *style)),
            Shape::Line { from, to }
            | Shape::Rect { from, to, .. }
            | Shape::Ellipse { from, to }
            | Shape::Cloud { from, to }
            | Shape::Marker { from, to }
            | Shape::Hide { from, to, .. } => around(&[*from, *to]),
            Shape::Pencil { points } | Shape::Erase { points } => around(points),
            Shape::Counter { at } | Shape::Stamp { at, .. } => {
                let r = self.radius();
                (
                    Point::new(at.x - r, at.y - r),
                    Point::new(at.x + r, at.y + r),
                )
            }
            Shape::Text { at, text, .. } => {
                let layout = text::layout(text, self.font_size());
                (*at, Point::new(at.x + layout.width, at.y + layout.height))
            }
        }
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        let shift = |p: &mut Point| {
            p.x += dx;
            p.y += dy;
        };
        match &mut self.shape {
            Shape::Arrow { from, to, .. }
            | Shape::Line { from, to }
            | Shape::Rect { from, to, .. }
            | Shape::Ellipse { from, to }
            | Shape::Cloud { from, to }
            | Shape::Marker { from, to }
            | Shape::Hide { from, to, .. } => {
                shift(from);
                shift(to);
            }
            Shape::Pencil { points } | Shape::Erase { points } => {
                points.iter_mut().for_each(shift);
            }
            Shape::Counter { at } | Shape::Stamp { at, .. } | Shape::Text { at, .. } => shift(at),
        }
    }

    /// Puntos de los que se tira para cambiar la forma o el tamaño.
    pub fn handles(&self) -> Vec<Point> {
        let (a, b) = self.bounds();
        match &self.shape {
            Shape::Arrow { from, to, .. } | Shape::Line { from, to } => vec![*from, *to],
            Shape::Counter { at } | Shape::Stamp { at, .. } => vec![Point::new(b.x, at.y)],
            Shape::Text { .. } => vec![b],
            _ => vec![a, Point::new(b.x, a.y), b, Point::new(a.x, b.y)],
        }
    }

    /// Cómo queda al llevar el punto `index` de `handles` hasta `at`.
    pub fn with_handle_at(&self, index: usize, at: Point) -> Self {
        let mut new = self.clone();
        let handles = self.handles();
        let opposite = handles[(index + 2) % handles.len()];
        match &mut new.shape {
            Shape::Arrow { from, to, .. } | Shape::Line { from, to } => {
                *(if index == 0 { from } else { to }) = at;
            }
            Shape::Rect { from, to, .. }
            | Shape::Ellipse { from, to }
            | Shape::Cloud { from, to }
            | Shape::Marker { from, to }
            | Shape::Hide { from, to, .. } => {
                *from = opposite;
                *to = at;
            }
            Shape::Pencil { points } | Shape::Erase { points } => {
                let grabbed = handles[index];
                let factor = |new: f32, old: f32, fixed: f32| {
                    let size = old - fixed;
                    // Un trazo recto no se puede estirar a lo ancho.
                    if size.abs() < 1.0 {
                        1.0
                    } else {
                        (new - fixed) / size
                    }
                };
                let fx = factor(at.x, grabbed.x, opposite.x);
                let fy = factor(at.y, grabbed.y, opposite.y);
                for p in points {
                    p.x = opposite.x + (p.x - opposite.x) * fx;
                    p.y = opposite.y + (p.y - opposite.y) * fy;
                }
            }
            Shape::Counter { at: center } | Shape::Stamp { at: center, .. } => {
                new.width = (center.distance(at) / self.radius_factor()).max(MIN_WIDTH);
            }
            Shape::Text { at: origin, .. } => {
                let (w, h) = (handles[0].x - origin.x, handles[0].y - origin.y);
                let (x, y) = (at.x - origin.x, at.y - origin.y);
                let factor = (x * w + y * h) / (w * w + h * h).max(1.0);
                new.width = (self.width * factor).max(MIN_WIDTH);
            }
        }
        new
    }

    /// Si `p` toca el dibujo. Con `inside`, también vale el interior de las figuras huecas.
    pub fn hit(&self, p: Point, tolerance: f32, inside: bool) -> bool {
        let reach = self.width * 0.8 + tolerance;
        let (a, b) = self.bounds();
        let within = |margin: f32| {
            p.x >= a.x - margin && p.x <= b.x + margin && p.y >= a.y - margin && p.y <= b.y + margin
        };
        match &self.shape {
            Shape::Arrow { from, to, style } => near(&arrow_line(*from, *to, *style), p, reach),
            Shape::Line { from, to } => near(&[*from, *to], p, reach),
            Shape::Pencil { points } => near(points, p, reach),
            Shape::Erase { points } => contains(points, p) || near(points, p, tolerance),
            Shape::Rect { filled: false, .. } => within(reach) && (inside || !within(-reach)),
            Shape::Ellipse { .. } => {
                let (rx, ry) = ((b.x - a.x) / 2.0, (b.y - a.y) / 2.0);
                let from_center = |grow: f32| {
                    let (rx, ry) = ((rx + grow).max(0.1), (ry + grow).max(0.1));
                    ((p.x - (a.x + b.x) / 2.0) / rx).hypot((p.y - (a.y + b.y) / 2.0) / ry)
                };
                from_center(reach) <= 1.0 && (inside || from_center(-reach) >= 1.0)
            }
            Shape::Cloud { from, to } => {
                near(&cloud_outline(*from, *to, self.width), p, reach) || (inside && within(0.0))
            }
            Shape::Counter { at } | Shape::Stamp { at, .. } => {
                at.distance(p) <= self.radius() + tolerance
            }
            _ => within(tolerance),
        }
    }
}

/// Línea central de una flecha: recta, o un arco suave.
pub(crate) fn arrow_line(from: Point, to: Point, style: ArrowStyle) -> Vec<Point> {
    if style != ArrowStyle::Curved {
        return vec![from, to];
    }
    const STEPS: usize = 32;
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let control = Point::new(
        (from.x + to.x) / 2.0 + dy * 0.28,
        (from.y + to.y) / 2.0 - dx * 0.28,
    );
    (0..=STEPS)
        .map(|i| {
            let t = i as f32 / STEPS as f32;
            let u = 1.0 - t;
            let mix = |a: f32, b: f32, c: f32| u * u * a + 2.0 * u * t * b + t * t * c;
            Point::new(mix(from.x, control.x, to.x), mix(from.y, control.y, to.y))
        })
        .collect()
}

/// Contorno cerrado de una nube que llena el rectángulo entre dos esquinas.
/// Son arcos iguales repartidos sobre un recuadro de esquinas muy redondas.
pub(crate) fn cloud_outline(from: Point, to: Point, width: f32) -> Vec<Point> {
    /// Cuánto sobresale cada onda, respecto a su ancho.
    const BULGE: f32 = 0.36;
    const STEPS: usize = 16;
    let (a, b) = around(&[from, to]);
    let (w, h) = ((b.x - a.x).max(0.5), (b.y - a.y).max(0.5));
    let short = w.min(h);
    // Ondas en proporción a la nube, pero que no se empasten con un trazo gordo.
    let wave = (short * 0.36).max(width * 2.6).min(short * 0.6);
    let inset = wave * BULGE;
    let (half_w, half_h) = (w / 2.0 - inset, h / 2.0 - inset);
    let radius = half_w.min(half_h) * 0.8;
    let (flat_w, flat_h) = (2.0 * (half_w - radius), 2.0 * (half_h - radius));
    let corner = radius * FRAC_PI_2;
    let perimeter = 2.0 * (flat_w + flat_h) + 4.0 * corner;
    let center = Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);

    // Punto del recuadro a esa distancia del centro de arriba, en el sentido del reloj.
    let on_base = |along: f32| {
        let mut left = (along + flat_w / 2.0).rem_euclid(perimeter);
        let (x, y) = (flat_w / 2.0, flat_h / 2.0);
        let sides = [
            (flat_w, (-x, -y), (1.0, 0.0)),
            (flat_h, (x, -y), (0.0, 1.0)),
            (flat_w, (x, y), (-1.0, 0.0)),
            (flat_h, (-x, y), (0.0, -1.0)),
        ];
        for (length, (sx, sy), (dx, dy)) in sides {
            // Hacia fuera de este lado.
            let (nx, ny) = (dy, -dx);
            if left <= length {
                return Point::new(
                    center.x + sx + dx * left + nx * radius,
                    center.y + sy + dy * left + ny * radius,
                );
            }
            left -= length;
            if left <= corner {
                let (sin, cos) = (left / radius).sin_cos();
                return Point::new(
                    center.x + sx + dx * length + (nx * cos + dx * sin) * radius,
                    center.y + sy + dy * length + (ny * cos + dy * sin) * radius,
                );
            }
            left -= corner;
        }
        Point::new(center.x - x, center.y - y - radius)
    };

    let waves = ((perimeter / wave).round() as usize).clamp(6, 400);
    let step = perimeter / waves as f32;
    // Media onda de desfase: así queda una centrada arriba.
    let valley = |i: usize| on_base((i as f32 - 0.5) * step);
    let mut outline = Vec::with_capacity(waves * STEPS + 1);
    for i in 0..waves {
        let (p, q) = (valley(i), valley(i + 1));
        let chord = p.distance(q).max(0.001);
        let (dx, dy) = ((q.x - p.x) / chord, (q.y - p.y) / chord);
        let r = (chord * chord / 4.0 + inset * inset) / (2.0 * inset);
        let middle = Point::new((p.x + q.x) / 2.0, (p.y + q.y) / 2.0);
        // Del centro del círculo a la cuerda, hacia fuera.
        let rise = r - inset;
        let sweep = (chord / 2.0).atan2(rise);
        for s in 0..STEPS {
            let (sin, cos) = (sweep * (2.0 * s as f32 / STEPS as f32 - 1.0)).sin_cos();
            let (along, out) = (r * sin, r * cos - rise);
            outline.push(Point::new(
                middle.x + dx * along + dy * out,
                middle.y + dy * along - dx * out,
            ));
        }
    }
    // Según cuántas ondas quepan, alguna no llega al borde: se ajusta a la caja exacta.
    let (low, high) = around(&outline);
    for p in &mut outline {
        p.x = center.x + (p.x - (low.x + high.x) / 2.0) * w / (high.x - low.x);
        p.y = center.y + (p.y - (low.y + high.y) / 2.0) * h / (high.y - low.y);
    }
    outline.push(outline[0]);
    outline
}

fn around(points: &[Point]) -> (Point, Point) {
    let first = points.first().copied().unwrap_or(Point::new(0.0, 0.0));
    points.iter().fold((first, first), |(a, b), p| {
        (
            Point::new(a.x.min(p.x), a.y.min(p.y)),
            Point::new(b.x.max(p.x), b.y.max(p.y)),
        )
    })
}

fn near(line: &[Point], p: Point, reach: f32) -> bool {
    line.windows(2).any(|pair| {
        let [a, b] = pair else { return false };
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let squared = dx * dx + dy * dy;
        let t = if squared == 0.0 {
            0.0
        } else {
            (((p.x - a.x) * dx + (p.y - a.y) * dy) / squared).clamp(0.0, 1.0)
        };
        Point::new(a.x + dx * t, a.y + dy * t).distance(p) <= reach
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f32, y: f32) -> Point {
        Point::new(x, y)
    }

    fn drawn(tool: Tool, a: Point, b: Point) -> Annotation {
        let mut annotation = Annotation::start(tool, a, Color::CORAL, 10.0);
        annotation.extend(b);
        annotation
    }

    #[test]
    fn hollow_shapes_are_hit_on_the_edge_first() {
        for tool in [Tool::Rect, Tool::Ellipse, Tool::Cloud] {
            let a = drawn(tool, p(0.0, 0.0), p(200.0, 200.0));
            assert!(a.hit(p(100.0, 2.0), 2.0, false));
            assert!(!a.hit(p(100.0, 100.0), 2.0, false));
            assert!(a.hit(p(100.0, 100.0), 2.0, true));
            assert!(!a.hit(p(300.0, 100.0), 2.0, true));
        }
    }

    #[test]
    fn clouds_fill_their_box_at_any_size() {
        for (w, h) in [
            (200.0, 200.0),
            (600.0, 80.0),
            (40.0, 500.0),
            (12.0, 9.0),
            (300.0, 0.0),
        ] {
            let outline = cloud_outline(p(w, h), p(0.0, 0.0), 10.0);
            assert!(outline.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
            let (a, b) = around(&outline);
            for (edge, wanted) in [(a.x, 0.0), (a.y, 0.0), (b.x, w), (b.y, h)] {
                assert!(
                    (edge - wanted).abs() <= 0.3,
                    "{w}×{h}: {edge} no es {wanted}"
                );
            }
        }
    }

    #[test]
    fn corners_resize_from_the_opposite_one() {
        let a = drawn(Tool::Rect, p(10.0, 10.0), p(110.0, 60.0));
        let b = a.with_handle_at(0, p(30.0, 20.0));
        assert_eq!(b.bounds(), (p(30.0, 20.0), p(110.0, 60.0)));
    }

    #[test]
    fn pencil_strokes_scale() {
        let mut a = drawn(Tool::Pencil, p(0.0, 0.0), p(50.0, 100.0));
        a.extend(p(100.0, 0.0));
        let b = a.with_handle_at(2, p(200.0, 50.0));
        assert_eq!(b.bounds(), (p(0.0, 0.0), p(200.0, 50.0)));
    }

    #[test]
    fn text_and_counter_change_size() {
        let mut a = Annotation::start(
            Tool::Text(TextStyle::Outline),
            p(5.0, 5.0),
            Color::CORAL,
            10.0,
        );
        if let Shape::Text { text, .. } = &mut a.shape {
            *text = "Hola".into();
        }
        let corner = a.handles()[0];
        let double = p(5.0 + (corner.x - 5.0) * 2.0, 5.0 + (corner.y - 5.0) * 2.0);
        assert!((a.with_handle_at(0, double).width - 20.0).abs() < 0.1);
        for tool in [Tool::Counter, Tool::Stamp(StampKind::Star)] {
            let c = Annotation::start(tool, p(50.0, 50.0), Color::CORAL, 10.0);
            let double = p(50.0 + c.radius() * 2.0, 50.0);
            assert!((c.with_handle_at(0, double).width - 20.0).abs() < 0.1);
        }
    }

    #[test]
    fn the_eraser_is_a_box_or_any_polygon() {
        let a = drawn(Tool::Erase, p(50.0, 10.0), p(10.0, 40.0));
        assert_eq!(a.bounds(), (p(10.0, 10.0), p(50.0, 40.0)));
        assert!(a.is_meaningful() && a.hit(p(30.0, 20.0), 1.0, false));
        assert!(!drawn(Tool::Erase, p(5.0, 5.0), p(5.0, 90.0)).is_meaningful());

        let mut b = a.clone();
        b.shape = Shape::Erase {
            points: vec![p(0.0, 0.0), p(100.0, 0.0), p(0.0, 100.0)],
        };
        assert!(b.hit(p(20.0, 20.0), 1.0, false) && !b.hit(p(90.0, 90.0), 1.0, false));
        let b = b.with_handle_at(2, p(200.0, 50.0));
        assert_eq!(b.bounds(), (p(0.0, 0.0), p(200.0, 50.0)));
    }

    #[test]
    fn moving_keeps_the_size() {
        let mut a = drawn(Tool::Arrow(ArrowStyle::Curved), p(0.0, 0.0), p(80.0, 40.0));
        let (a0, b0) = a.bounds();
        a.translate(10.0, -5.0);
        let (a1, b1) = a.bounds();
        assert!((a1.x - a0.x - 10.0).abs() < 0.01 && (b1.y - b0.y + 5.0).abs() < 0.01);
    }
}
