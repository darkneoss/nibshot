//! Une en una sola imagen larga las capturas de una zona que se va desplazando hacia abajo.

use image::RgbaImage;

/// Diferencia de claridad que todavía cuenta como el mismo píxel.
const TOLERANCE: u8 = 16;
/// Parte de una fila que puede cambiar y seguir siendo la misma: la barra de desplazamiento.
const ROW_NOISE: f32 = 0.03;
/// Píxeles con detalle que se comparan como mucho; más no mejora el resultado.
const MAX_POINTS: usize = 20_000;
/// Con menos detalle que esto no se puede saber cuánto se movió.
const MIN_POINTS: usize = 30;
/// Un fallo resta esto por cada acierto: así gana el desplazamiento que encaja en todo.
const MISS: i64 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// No se movió nada.
    Still,
    /// Avanzó estos píxeles, que ya están añadidos.
    Moved(u32),
    /// Cambió, pero no se reconoce cuánto se movió. No se añade.
    Lost,
}

pub struct Stitcher {
    width: usize,
    height: usize,
    /// Lo unido hasta ahora, sin lo que está fijo abajo.
    canvas: Vec<u8>,
    last: Shot,
    /// Lo que se ha desplazado en total.
    offset: usize,
    /// Filas fijas arriba y abajo, como una cabecera o una barra de escribir.
    fixed: Option<(usize, usize)>,
    /// Columnas que alguna vez cambiaron.
    active: Vec<bool>,
    /// Lo que debería avanzar la próxima vez.
    expected: usize,
}

struct Shot {
    image: RgbaImage,
    /// Claridad de cada píxel.
    light: Vec<u8>,
}

impl Shot {
    fn new(image: RgbaImage) -> Self {
        let light = image.pixels().map(|p| {
            let [r, g, b, _] = p.0.map(u32::from);
            ((r * 77 + g * 150 + b * 29) >> 8) as u8
        });
        Self {
            light: light.collect(),
            image,
        }
    }
}

fn differ(a: u8, b: u8) -> bool {
    a.abs_diff(b) > TOLERANCE
}

impl Stitcher {
    pub fn new(first: RgbaImage) -> Self {
        let (width, height) = (first.width() as usize, first.height() as usize);
        Self {
            width,
            height,
            canvas: first.as_raw().clone(),
            last: Shot::new(first),
            offset: 0,
            fixed: None,
            active: vec![false; width],
            expected: 0,
        }
    }

    /// Alto que tendría la imagen si se terminara ahora.
    pub fn height(&self) -> u32 {
        (self.offset + self.height) as u32
    }

    /// Lo que debería avanzar la próxima captura. Si no se dice, lo mismo que la anterior.
    /// Decide cuando lo que hay en común se repite y encaja en varios sitios.
    pub fn expect(&mut self, step: u32) {
        self.expected = step as usize;
    }

    /// Añade una captura del mismo tamaño que la primera.
    pub fn add(&mut self, image: RgbaImage) -> Step {
        if image.dimensions() != self.last.image.dimensions() {
            return Step::Lost;
        }
        let new = Shot::new(image);
        let (w, h) = (self.width, self.height);
        let mut changed_columns = vec![false; w];
        let mut changed_rows = vec![0usize; h];
        for (y, count) in changed_rows.iter_mut().enumerate() {
            let row = y * w..(y + 1) * w;
            let pairs = self.last.light[row.clone()].iter().zip(&new.light[row]);
            for ((a, b), column) in pairs.zip(&mut changed_columns) {
                if differ(*a, *b) {
                    *column = true;
                    *count += 1;
                }
            }
        }
        // Menos de una milésima es un cursor que parpadea o un reloj.
        if changed_rows.iter().sum::<usize>() * 1000 < w * h {
            return Step::Still;
        }

        let noise = (w as f32 * ROW_NOISE) as usize;
        let same = |count: &&usize| **count <= noise;
        let top = changed_rows.iter().take_while(same).count().min(h / 2);
        let bottom = changed_rows.iter().rev().take_while(same).count();
        // Un fondo liso parece fijo sin serlo: no fiarse de una franja muy alta.
        let bottom = bottom.min(h / 3);
        let bottom = self.fixed.map_or(bottom, |(_, old)| old.min(bottom));
        let Some(step) = self.find_step(&new, &changed_columns, top, bottom) else {
            return Step::Lost;
        };

        let stride = w * 4;
        if self.fixed.is_none() {
            self.canvas.truncate((h - bottom) * stride);
        }
        self.offset += step;
        // Si la franja fija resultó más baja, de aquí sale también lo que faltaba.
        let from = self.canvas.len() / stride - self.offset;
        let rows = from * stride..(h - bottom) * stride;
        self.canvas.extend_from_slice(&new.image.as_raw()[rows]);

        let old_top = self.fixed.map_or(top, |(old, _)| old.min(top));
        self.fixed = Some((old_top, bottom));
        for (active, changed) in self.active.iter_mut().zip(changed_columns) {
            *active |= changed;
        }
        self.expected = step;
        self.last = new;
        Step::Moved(step as u32)
    }

    /// Cuánto subió el contenido: lo que estaba en `y + paso` ahora está en `y`.
    fn find_step(&self, new: &Shot, columns: &[bool], top: usize, bottom: usize) -> Option<usize> {
        let (w, h) = (self.width, self.height);
        let end = h - bottom;
        let content = end.checked_sub(top)?;
        let largest = content.checked_sub((content / 8).max(24))?;
        let old = &self.last.light;

        // Solo cuentan los bordes: el fondo liso encaja con cualquier desplazamiento.
        let mut points = Vec::new();
        for y in top + 1..end {
            for (x, changed) in columns.iter().enumerate() {
                let at = y * w + x;
                if *changed && differ(old[at], old[at - w]) {
                    points.push((y, x, old[at - w], old[at]));
                }
            }
        }
        let skip = points.len().div_ceil(MAX_POINTS).max(1);
        // Un salto fijo podría caer siempre en las mismas columnas.
        let points: Vec<_> = points
            .chunks(skip)
            .enumerate()
            .map(|(i, chunk)| chunk[i * 7 % chunk.len()])
            .collect();

        let score = |step: usize| {
            let (mut hits, mut misses) = (0i64, 0i64);
            // Van de arriba abajo: las primeras ya salieron de la vista.
            let first = points.partition_point(|(y, ..)| *y <= top + step);
            for &(y, x, above, light) in &points[first..] {
                let at = (y - step) * w + x;
                // Los dos lados del borde: con uno solo encajaría también un poco más arriba.
                if differ(new.light[at], light) || differ(new.light[at - w], above) {
                    misses += 1;
                } else {
                    hits += 1;
                }
            }
            let enough = hits >= MIN_POINTS as i64 && hits * 10 >= (hits + misses) * 7;
            (hits, misses, enough)
        };
        // A igualdad, el paso más corto: es el que deja más contenido en común.
        let (best, step) = (1..=largest)
            .filter_map(|step| {
                let (hits, misses, enough) = score(step);
                enough.then_some((hits - MISS * misses, step))
            })
            .max_by_key(|(score, step)| (*score, std::cmp::Reverse(*step)))?;
        // En algo que se repite, como una tabla vacía, decide lo que se esperaba.
        if (1..=largest).contains(&self.expected) {
            let (hits, misses, enough) = score(self.expected);
            if enough && misses * 50 <= hits && hits * 3 >= best {
                return Some(self.expected);
            }
        }
        Some(step)
    }

    /// La imagen completa. Quita los lados que no se movieron, como un menú lateral,
    /// porque saldrían repetidos.
    pub fn finish(mut self) -> RgbaImage {
        let Some((top, bottom)) = self.fixed else {
            return self.last.image;
        };
        let stride = self.width * 4;
        let footer = (self.height - bottom) * stride..;
        self.canvas
            .extend_from_slice(&self.last.image.as_raw()[footer]);
        let height = self.canvas.len() / stride;
        let image = RgbaImage::from_raw(self.width as u32, height as u32, self.canvas)
            .unwrap_or(self.last.image);

        let light = &self.last.light;
        let has_detail = |x: usize| {
            (top + 1..self.height - bottom)
                .any(|y| differ(light[y * self.width + x], light[(y - 1) * self.width + x]))
        };
        let first = self.active.iter().position(|a| *a).unwrap_or(0);
        let last = self.active.iter().rposition(|a| *a);
        let last = last.unwrap_or(self.width - 1);
        // Donde el fondo cambia de color de arriba abajo empieza otra parte de la ventana.
        let zone = top..self.height - bottom;
        let is_edge = |x: usize| {
            let changes = |y: &usize| {
                let at = y * self.width + x;
                light[at].abs_diff(light[at - 1]) > 2
            };
            zone.clone().filter(changes).count() * 10 >= zone.len() * 9
        };
        let left = (0..first).rev().find(|x| has_detail(*x)).map_or(0, |x| {
            let edge = (x + 1..=first).rev().find(|x| is_edge(*x));
            edge.unwrap_or(x + 1)
        });
        let right = (last + 1..self.width).find(|x| has_detail(*x));
        let right = right.map_or(self.width, |x| {
            let edge = (last + 1..=x).find(|x| is_edge(*x));
            edge.unwrap_or(x)
        });
        // Si lo que se mueve es muy estrecho, será un detalle y no la zona entera.
        if (left, right) == (0, self.width) || (right - left) * 10 < self.width * 3 {
            return image;
        }
        let (x, width) = (left as u32, (right - left) as u32);
        image::imageops::crop_imm(&image, x, 0, width, height as u32).to_image()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    const WIDTH: u32 = 300;

    /// Una página inventada con líneas de «letras», todas distintas, y huecos en blanco.
    fn page(height: u32) -> RgbaImage {
        RgbaImage::from_fn(WIDTH, height, |x, y| {
            let (line, inside) = (y / 24, y % 24);
            let ink = (6..18).contains(&inside)
                && (40..260).contains(&x)
                && line % 9 != 8
                && hash(line, x / 5, inside / 3).is_multiple_of(3);
            let v = if ink { 30 } else { 250 };
            Rgba([v, v, (v as u32 + line % 5) as u8, 255])
        })
    }

    fn hash(a: u32, b: u32, c: u32) -> u32 {
        let mut z = a.wrapping_mul(0x9E37_79B9) ^ b.wrapping_mul(0x85EB_CA6B) ^ c;
        z = (z ^ (z >> 15)).wrapping_mul(0x2C1B_3C6D);
        z ^ (z >> 13)
    }

    /// Lo que se vería con la página desplazada, con una cabecera y un pie fijos.
    fn screen(page: &RgbaImage, at: u32, height: u32, header: u32, footer: u32) -> RgbaImage {
        RgbaImage::from_fn(WIDTH, height, |x, y| {
            if y < header {
                Rgba([20, 60, if (x + y) % 11 < 4 { 220 } else { 90 }, 255])
            } else if y >= height - footer {
                Rgba([90, if (x + y) % 7 < 3 { 200 } else { 40 }, 60, 255])
            } else {
                *page.get_pixel(x, at + y - header)
            }
        })
    }

    fn part(image: &RgbaImage, y: u32, height: u32) -> RgbaImage {
        image::imageops::crop_imm(image, 0, y, image.width(), height).to_image()
    }

    #[test]
    fn pieces_make_exactly_the_whole_page() {
        let page = page(1500);
        // El último paso es más corto, como al llegar al final.
        let stops = [0, 130, 260, 471, 800, 1100];
        let mut stitcher = Stitcher::new(screen(&page, 0, 400, 0, 0));
        for pair in stops.windows(2) {
            let step = stitcher.add(screen(&page, pair[1], 400, 0, 0));
            assert_eq!(step, Step::Moved(pair[1] - pair[0]));
        }
        assert_eq!(stitcher.add(screen(&page, 1100, 400, 0, 0)), Step::Still);
        assert_eq!(stitcher.height(), 1500);
        assert!(stitcher.finish() == page);
    }

    #[test]
    fn fixed_header_and_footer_appear_once() {
        let page = page(1600);
        let shot = |at| screen(&page, at, 400, 50, 38);
        let mut stitcher = Stitcher::new(shot(0));
        for at in [150, 300, 450, 520] {
            assert!(matches!(stitcher.add(shot(at)), Step::Moved(_)));
        }
        let whole = stitcher.finish();
        assert_eq!(whole.height(), 400 + 520);
        assert!(part(&whole, 0, 50) == part(&shot(0), 0, 50));
        assert!(part(&whole, 50, 312 + 520) == part(&page, 0, 312 + 520));
        assert!(part(&whole, 882, 38) == part(&shot(0), 362, 38));
    }

    #[test]
    fn a_moving_scrollbar_and_a_still_menu_do_not_confuse_it() {
        let page = page(1500);
        let shot = |at: u32| {
            let mut image = screen(&page, at, 400, 0, 0);
            for (x, y, p) in image.enumerate_pixels_mut() {
                let thumb = at * 400 / 1500;
                if x >= 294 {
                    let on = (thumb..thumb + 100).contains(&y);
                    *p = Rgba(if on { [120; 4] } else { [235; 4] });
                } else if x < 30 {
                    // El menú, con sus propias letras.
                    let ink = hash(y / 9, x / 4, 5).is_multiple_of(2) && x > 4;
                    *p = Rgba(if ink { [70, 70, 90, 255] } else { [225; 4] });
                }
            }
            image
        };
        let mut stitcher = Stitcher::new(shot(0));
        for at in [200, 400, 600] {
            assert_eq!(stitcher.add(shot(at)), Step::Moved(200));
        }
        let whole = stitcher.finish();
        // Sin el menú, pero con todas las letras de la página.
        assert_eq!(whole.dimensions(), (WIDTH - 30, 1000));
        let letters = image::imageops::crop_imm(&whole, 10, 0, 220, 1000).to_image();
        let expected = image::imageops::crop_imm(&page, 40, 0, 220, 1000).to_image();
        assert!(letters == expected);
    }

    #[test]
    fn an_empty_table_moves_what_was_expected() {
        // Filas idénticas cada 30 píxeles, y letras solo al principio y al final.
        let letters = page(2000);
        let page = RgbaImage::from_fn(WIDTH, 2000, |x, y| {
            if (300..1200).contains(&y) {
                let line = y % 30 == 0 || x % 90 == 0;
                Rgba(if line { [120, 120, 120, 255] } else { [255; 4] })
            } else {
                *letters.get_pixel(x, y)
            }
        });
        let mut stitcher = Stitcher::new(screen(&page, 0, 400, 0, 0));
        assert_eq!(
            stitcher.add(screen(&page, 100, 400, 0, 0)),
            Step::Moved(100)
        );
        for at in (300..=1500).step_by(200) {
            stitcher.expect(200);
            assert_eq!(stitcher.add(screen(&page, at, 400, 0, 0)), Step::Moved(200));
        }
        // El último paso es más corto, pero ya hay letras que lo aclaran.
        assert_eq!(
            stitcher.add(screen(&page, 1600, 400, 0, 0)),
            Step::Moved(100)
        );
        assert!(stitcher.finish() == page);
    }

    #[test]
    fn something_unrelated_is_not_added() {
        let page = page(3000);
        let mut stitcher = Stitcher::new(screen(&page, 0, 400, 0, 0));
        assert_eq!(stitcher.add(screen(&page, 2000, 400, 0, 0)), Step::Lost);
        // Y puede seguir donde estaba.
        assert_eq!(stitcher.add(screen(&page, 90, 400, 0, 0)), Step::Moved(90));
        assert_eq!(stitcher.finish().height(), 490);
    }

    #[test]
    fn one_shot_stays_as_it_was() {
        let page = page(400);
        assert!(Stitcher::new(page.clone()).finish() == page);
    }
}
