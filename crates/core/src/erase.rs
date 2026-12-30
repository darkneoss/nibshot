//! El relleno del borrador: borra una zona con los colores que la rodean.
//!
//! Solo mira fuera de la zona, así que lo borrado no influye en el resultado.

use image::RgbaImage;

use crate::Point;

/// A cuántos píxeles del borde se toman los colores: más cerca queda el halo de lo borrado.
const APART: f32 = 2.5;
const MAX_SAMPLES: f32 = 400.0;
/// Diferencia por canal con la que un color aún es «el fondo» (de 0 a 255).
const CLOSE: f32 = 10.0;
/// Si al menos esta parte del borde es fondo, lo demás (una letra cortada, una línea)
/// no se tiene en cuenta.
const MOSTLY: f32 = 0.6;

type Rgb = [f32; 3];

struct Sample {
    /// Posición respecto al centro de la zona, de -1 a 1 más o menos.
    x: f32,
    y: f32,
    color: Rgb,
}

/// Un plano por canal: constante, cambio a lo ancho y cambio a lo alto.
#[derive(Clone, Copy)]
struct Plane([Rgb; 3]);

impl Plane {
    fn at(&self, x: f32, y: f32) -> Rgb {
        self.0.map(|[base, dx, dy]| base + dx * x + dy * y)
    }

    /// El que mejor sigue esos colores.
    fn fit<'a>(samples: impl Iterator<Item = &'a Sample>) -> Self {
        let mut m = [[0.0f64; 3]; 3];
        let mut v = [[0.0f64; 3]; 3];
        for s in samples {
            let row = [1.0, s.x as f64, s.y as f64];
            for i in 0..3 {
                for j in 0..3 {
                    m[i][j] += row[i] * row[j];
                }
                for (channel, value) in v.iter_mut().zip(s.color) {
                    channel[i] += row[i] * value as f64;
                }
            }
        }
        // Con todos los puntos en fila, la otra inclinación no se conoce: que sea cero.
        let small = m[0][0] * 1e-4 + 1e-9;
        m[1][1] += small;
        m[2][2] += small;
        Self(v.map(|v| solve(m, v).map(|n| n as f32)))
    }

    fn error(&self, s: &Sample) -> f32 {
        let c = self.at(s.x, s.y);
        (0..3).fold(0.0, |most, i| (c[i] - s.color[i]).abs().max(most))
    }
}

/// Eliminación de Gauss. La matriz es simétrica y positiva: no hace falta pivotar.
fn solve(mut m: [[f64; 3]; 3], mut v: [f64; 3]) -> [f64; 3] {
    for i in 0..3 {
        for j in i + 1..3 {
            let f = m[j][i] / m[i][i];
            for k in i..3 {
                m[j][k] -= f * m[i][k];
            }
            v[j] -= f * v[i];
        }
    }
    for i in (0..3).rev() {
        for k in i + 1..3 {
            v[i] -= m[i][k] * v[k];
        }
        v[i] /= m[i][i];
    }
    v
}

/// De qué color queda cada punto de la zona.
pub(crate) struct Fill {
    center: Point,
    half: f32,
    /// Con el color ya cambiado por lo que se aparta de `plane`.
    samples: Vec<Sample>,
    plane: Plane,
    low: Rgb,
    high: Rgb,
}

impl Fill {
    pub fn new(points: &[Point], source: &RgbaImage) -> Self {
        let edge = |pick: fn(&Point) -> f32, choose: fn(f32, f32) -> f32| {
            points.iter().map(pick).reduce(choose).unwrap_or(0.0)
        };
        let (x0, x1) = (edge(|p| p.x, f32::min), edge(|p| p.x, f32::max));
        let (y0, y1) = (edge(|p| p.y, f32::min), edge(|p| p.y, f32::max));
        let center = Point::new((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let half = ((x1 - x0).max(y1 - y0) / 2.0).max(1.0);

        let mut samples = around(points, source);
        for s in &mut samples {
            s.x = (s.x - center.x) / half;
            s.y = (s.y - center.y) / half;
        }
        let plane = keep_background(&mut samples);
        let limit = |start: f32, choose: fn(f32, f32) -> f32| {
            samples.iter().fold([start; 3], |all, s| {
                [0, 1, 2].map(|i| choose(all[i], s.color[i]))
            })
        };
        // Sin nada alrededor (se borró la imagen entera), blanco.
        let (low, high) = if samples.is_empty() {
            ([255.0; 3], [255.0; 3])
        } else {
            (limit(255.0, f32::min), limit(0.0, f32::max))
        };
        for s in &mut samples {
            let base = plane.at(s.x, s.y);
            s.color = [0, 1, 2].map(|i| s.color[i] - base[i]);
        }
        Self {
            center,
            half,
            samples,
            plane,
            low,
            high,
        }
    }

    /// El plano da el fondo o su degradado; lo que cada muestra se aparta de él
    /// se reparte según lo cerca que esté.
    pub fn at(&self, p: Point) -> Rgb {
        let x = (p.x - self.center.x) / self.half;
        let y = (p.y - self.center.y) / self.half;
        let (mut sum, mut total) = ([0.0; 3], 0.0);
        for s in &self.samples {
            let weight = 1.0 / ((s.x - x).powi(2) + (s.y - y).powi(2) + 1e-4);
            total += weight;
            for (sum, v) in sum.iter_mut().zip(s.color) {
                *sum += v * weight;
            }
        }
        let base = self.plane.at(x, y);
        [0, 1, 2].map(|i| {
            let color = base[i] + sum[i] / f32::max(total, 1e-9);
            color.clamp(self.low[i], self.high[i])
        })
    }
}

/// Colores a lo largo del contorno, por fuera.
fn around(points: &[Point], source: &RgbaImage) -> Vec<Sample> {
    let sides = || points.iter().zip(points.iter().cycle().skip(1));
    let length: f32 = sides().map(|(a, b)| a.distance(*b)).sum();
    let step = (length / MAX_SAMPLES).max(1.0);
    let mut samples = Vec::new();
    for (a, b) in sides() {
        let side = a.distance(*b);
        if side < 0.01 {
            continue;
        }
        let (dx, dy) = ((b.x - a.x) / side, (b.y - a.y) / side);
        let count = (side / step).ceil().max(1.0);
        for i in 0..count as u32 {
            let along = (i as f32 + 0.5) / count * side;
            let (x, y) = (a.x + dx * along, a.y + dy * along);
            // Cuál de los dos lados es «fuera» depende de cómo se dibujó.
            for out in [APART, -APART] {
                let p = Point::new(x - dy * out, y + dx * out);
                let (w, h) = (source.width() as f32, source.height() as f32);
                if p.x < 0.0 || p.y < 0.0 || p.x >= w || p.y >= h || contains(points, p) {
                    continue;
                }
                let [r, g, b, alpha] = source.get_pixel(p.x as u32, p.y as u32).0;
                let alpha = alpha as f32 / 255.0;
                samples.push(Sample {
                    x: p.x,
                    y: p.y,
                    // Lo transparente cuenta como blanco.
                    color: [r, g, b].map(|c| c as f32 * alpha + 255.0 * (1.0 - alpha)),
                });
            }
        }
    }
    samples
}

/// Deja solo las muestras del fondo, si se reconoce uno, y devuelve su plano.
fn keep_background(samples: &mut Vec<Sample>) -> Plane {
    let all = Plane::fit(samples.iter());
    if samples.is_empty() {
        return Plane([[255.0, 0.0, 0.0]; 3]);
    }
    // Un color liso…
    let median = |i: usize| {
        let mut values: Vec<f32> = samples.iter().map(|s| s.color[i]).collect();
        values.sort_by(f32::total_cmp);
        values[values.len() / 2]
    };
    let flat = Plane([0, 1, 2].map(|i| [median(i), 0.0, 0.0]));
    // …o un degradado: se ajusta varias veces, sin lo que más se aparta.
    let mut slope = all;
    for _ in 0..8 {
        let mut errors: Vec<f32> = samples.iter().map(|s| slope.error(s)).collect();
        errors.sort_by(f32::total_cmp);
        let limit = errors[errors.len() * 3 / 4];
        slope = Plane::fit(samples.iter().filter(|s| slope.error(s) <= limit));
    }
    let share = |plane: &Plane| {
        let close = samples.iter().filter(|s| plane.error(s) <= CLOSE).count();
        close as f32 / samples.len() as f32
    };
    let best = if share(&slope) > share(&flat) {
        slope
    } else {
        flat
    };
    if share(&best) < MOSTLY {
        return all;
    }
    samples.retain(|s| best.error(s) <= CLOSE);
    Plane::fit(samples.iter())
}

/// Si `p` está dentro de la figura cerrada, aunque se cruce consigo misma.
pub(crate) fn contains(points: &[Point], p: Point) -> bool {
    let mut turns = 0;
    for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
        let side = (b.x - a.x) * (p.y - a.y) - (p.x - a.x) * (b.y - a.y);
        if a.y <= p.y && b.y > p.y && side > 0.0 {
            turns += 1;
        } else if a.y > p.y && b.y <= p.y && side < 0.0 {
            turns -= 1;
        }
    }
    turns != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn square(a: f32, b: f32) -> Vec<Point> {
        [(a, a), (b, a), (b, b), (a, b)]
            .map(|(x, y)| Point::new(x, y))
            .to_vec()
    }

    #[test]
    fn a_plain_background_is_matched_exactly() {
        let paper = [250, 243, 231, 255];
        let mut image = RgbaImage::from_pixel(200, 200, Rgba(paper));
        // Lo que se borra, y una línea de texto que asoma por un lado.
        for (x, y) in (60..190).flat_map(|x| (90..104).map(move |y| (x, y))) {
            if x % 3 != 0 {
                image.put_pixel(x, y, Rgba([10, 20, 30, 255]));
            }
        }
        let fill = Fill::new(&square(50.0, 150.0), &image);
        for p in [(51.0, 51.0), (100.0, 97.0), (149.0, 97.0)] {
            let color = fill.at(Point::new(p.0, p.1)).map(|c| c.round() as u8);
            assert_eq!(color, paper[..3], "{p:?}");
        }
    }

    #[test]
    fn a_gradient_goes_on_under_what_was_erased() {
        let shade = |x: u32, y: u32| [40 + x as u8, 200 - y as u8 / 2, 90, 255];
        let mut image = RgbaImage::from_fn(200, 200, |x, y| Rgba(shade(x, y)));
        for (x, y) in (70..130).flat_map(|x| (70..130).map(move |y| (x, y))) {
            image.put_pixel(x, y, Rgba([255, 0, 0, 255]));
        }
        let fill = Fill::new(&square(60.0, 140.0), &image);
        for (x, y) in [(62, 62), (100, 100), (138, 80)] {
            let color = fill.at(Point::new(x as f32 + 0.5, y as f32 + 0.5));
            for (got, wanted) in color.into_iter().zip(shade(x, y)) {
                assert!((got - wanted as f32).abs() < 2.0, "{color:?} en {x},{y}");
            }
        }
    }

    #[test]
    fn what_was_erased_does_not_matter() {
        let image = |inside: u8| {
            RgbaImage::from_fn(120, 120, |x, y| {
                let hidden = (30..90).contains(&x) && (30..90).contains(&y);
                // Alrededor, ruido: que no haya un fondo que reconocer.
                let v = if hidden {
                    inside
                } else {
                    (x * 37 + y * 91) as u8
                };
                Rgba([v, v, v, 255])
            })
        };
        let points = square(30.0, 90.0);
        let (a, b) = (
            Fill::new(&points, &image(0)),
            Fill::new(&points, &image(255)),
        );
        for i in 30..90 {
            let p = Point::new(i as f32, 60.0);
            assert_eq!(a.at(p), b.at(p));
        }
    }

    #[test]
    fn odd_shapes_do_not_break_it() {
        let image = RgbaImage::from_pixel(50, 50, Rgba([9, 9, 9, 255]));
        let p = Point::new(5.0, 5.0);
        for points in [vec![], vec![p], vec![p, p, p], square(-20.0, 90.0)] {
            assert!(
                Fill::new(&points, &image)
                    .at(p)
                    .iter()
                    .all(|c| c.is_finite())
            );
        }
        // Un lazo cruzado: sus dos mitades son «dentro».
        let bow = [(0.0, 0.0), (40.0, 40.0), (40.0, 0.0), (0.0, 40.0)];
        let bow = bow.map(|(x, y)| Point::new(x, y));
        assert!(contains(&bow, Point::new(5.0, 20.0)) && contains(&bow, Point::new(35.0, 20.0)));
        assert!(!contains(&bow, Point::new(20.0, 5.0)));
    }
}
