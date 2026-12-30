//! Palabras leídas en una imagen y cómo se eligen con el ratón.

use crate::Point;

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    /// Línea a la que pertenece.
    pub line: usize,
    /// Esquinas superior izquierda e inferior derecha, en píxeles de la imagen original.
    pub from: Point,
    pub to: Point,
}

impl Word {
    fn contains(&self, p: Point, margin: f32) -> bool {
        p.x >= self.from.x - margin
            && p.x <= self.to.x + margin
            && p.y >= self.from.y - margin
            && p.y <= self.to.y + margin
    }

    /// Lo lejos que queda. Cambiar de línea cuesta más que moverse a lo largo de ella.
    fn distance(&self, p: Point) -> f32 {
        let gap = |v: f32, low: f32, high: f32| (low - v).max(v - high).max(0.0);
        gap(p.x, self.from.x, self.to.x) + gap(p.y, self.from.y, self.to.y) * 8.0
    }
}

/// En orden de lectura.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Words(pub Vec<Word>);

impl Words {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// La palabra bajo `p`.
    pub fn at(&self, p: Point, margin: f32) -> Option<usize> {
        // Primero sin holgura: en letra pequeña, las holguras se pisan.
        [0.0, margin]
            .into_iter()
            .find_map(|margin| self.0.iter().position(|w| w.contains(p, margin)))
    }

    /// Las palabras de la línea de `index`.
    pub fn line_of(&self, index: usize) -> Vec<usize> {
        let line = self.0[index].line;
        (0..self.0.len())
            .filter(|i| self.0[*i].line == line)
            .collect()
    }

    /// Lo elegido al arrastrar. Desde una palabra se elige texto seguido, como en una
    /// página web; desde un hueco, lo que toque el recuadro.
    pub fn between(&self, from: Point, to: Point, margin: f32) -> Vec<usize> {
        match self.at(from, margin) {
            Some(start) => self.flow(start, to),
            None => self.inside(from, to),
        }
    }

    fn flow(&self, start: usize, to: Point) -> Vec<usize> {
        let distance = |i: &usize| self.0[*i].distance(to);
        let end = (0..self.0.len())
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            .unwrap_or(start);
        // El ancho que ocupan las dos líneas de los extremos: lo de otra columna no entra.
        let ends = [self.line_of(start), self.line_of(end)].concat();
        let left = ends
            .iter()
            .map(|i| self.0[*i].from.x)
            .fold(f32::MAX, f32::min);
        let right = ends
            .iter()
            .map(|i| self.0[*i].to.x)
            .fold(f32::MIN, f32::max);
        let same_column = |i: &usize| {
            let line = self.line_of(*i);
            line.iter()
                .any(|i| self.0[*i].from.x < right && self.0[*i].to.x > left)
        };
        (start.min(end)..=start.max(end))
            .filter(same_column)
            .collect()
    }

    fn inside(&self, a: Point, b: Point) -> Vec<usize> {
        let (left, right) = (a.x.min(b.x), a.x.max(b.x));
        let (top, bottom) = (a.y.min(b.y), a.y.max(b.y));
        (0..self.0.len())
            .filter(|i| {
                let w = &self.0[*i];
                w.from.x < right && w.to.x > left && w.from.y < bottom && w.to.y > top
            })
            .collect()
    }

    /// Bandas que cubren esas palabras: una por línea, salvo donde hay huecos grandes.
    pub fn bands(&self, chosen: &[usize]) -> Vec<(Point, Point)> {
        // Todas las palabras de una línea se marcan a la misma altura.
        let mut heights: Vec<(f32, f32)> = Vec::new();
        for word in &self.0 {
            if heights.len() <= word.line {
                heights.resize(word.line + 1, (f32::MAX, f32::MIN));
            }
            let (top, bottom) = &mut heights[word.line];
            *top = top.min(word.from.y);
            *bottom = bottom.max(word.to.y);
        }
        let mut bands: Vec<(Point, Point)> = Vec::new();
        let mut last = None;
        for index in chosen {
            let word = &self.0[*index];
            let (top, bottom) = heights[word.line];
            let follows = index.checked_sub(1) == last && last.is_some();
            match bands.last_mut() {
                Some((from, to))
                    if follows
                        && from.y == top
                        && word.from.x >= from.x
                        && word.from.x - to.x < (bottom - top) * 1.5 =>
                {
                    to.x = to.x.max(word.to.x);
                }
                _ => bands.push((Point::new(word.from.x, top), Point::new(word.to.x, bottom))),
            }
            last = Some(*index);
        }
        bands
    }

    /// Como `bands`, con margen de sobra para que no asome ninguna letra.
    pub fn covers(&self, chosen: &[usize]) -> Vec<(Point, Point)> {
        let grow = |(a, b): (Point, Point)| {
            let margin = ((b.y - a.y) * 0.18).max(2.0);
            (
                Point::new(a.x - margin, a.y - margin),
                Point::new(b.x + margin, b.y + margin),
            )
        };
        self.bands(chosen).into_iter().map(grow).collect()
    }

    /// El texto de esas palabras, con sus saltos de línea.
    pub fn text(&self, chosen: &[usize]) -> String {
        let mut text = String::new();
        let mut last = None;
        for word in chosen.iter().map(|i| &self.0[*i]) {
            match last {
                Some(line) if line == word.line => text.push(' '),
                Some(_) => text.push_str("\r\n"),
                None => {}
            }
            text.push_str(&word.text);
            last = Some(word.line);
        }
        text
    }

    pub fn all_text(&self) -> String {
        self.text(&(0..self.0.len()).collect::<Vec<_>>())
    }

    /// Una sola palabra sin la puntuación de alrededor: «(ana@x.es),» es «ana@x.es».
    pub fn single(&self, index: usize) -> &str {
        let text = &self.0[index].text;
        let clean = text
            .trim_start_matches(|c: char| "([{<«\"“'¿¡".contains(c))
            .trim_end_matches(|c: char| ")]}>»\"”',.;:?!".contains(c));
        if clean.is_empty() { text } else { clean }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f32, y: f32) -> Point {
        Point::new(x, y)
    }

    /// Cada línea: dónde empieza y sus palabras, de 40 × 10 con 10 de separación.
    fn words(lines: &[(f32, f32, &str)]) -> Words {
        let mut list = Vec::new();
        for (line, (x, y, text)) in lines.iter().enumerate() {
            for (i, text) in text.split(' ').enumerate() {
                let x = x + 50.0 * i as f32;
                list.push(Word {
                    text: text.into(),
                    line,
                    from: p(x, *y),
                    to: p(x + 40.0, y + 10.0),
                });
            }
        }
        Words(list)
    }

    fn chosen(words: &Words, from: Point, to: Point) -> String {
        words.text(&words.between(from, to, 3.0))
    }

    #[test]
    fn dragging_from_a_word_follows_the_reading_order() {
        let w = words(&[(0.0, 0.0, "uno dos tres"), (0.0, 20.0, "cuatro cinco seis")]);
        assert_eq!(
            chosen(&w, p(60.0, 5.0), p(70.0, 25.0)),
            "dos tres\r\ncuatro cinco"
        );
        // Hacia atrás es lo mismo, y pasarse del final de la línea no salta a otra.
        assert_eq!(
            chosen(&w, p(70.0, 25.0), p(60.0, 5.0)),
            "dos tres\r\ncuatro cinco"
        );
        assert_eq!(chosen(&w, p(60.0, 5.0), p(900.0, 6.0)), "dos tres");
        assert_eq!(w.all_text(), "uno dos tres\r\ncuatro cinco seis");
    }

    #[test]
    fn the_other_column_stays_out() {
        let w = words(&[
            (0.0, 0.0, "a b"),
            (300.0, 0.0, "x y"),
            (0.0, 20.0, "c d"),
            (300.0, 20.0, "z w"),
        ]);
        assert_eq!(chosen(&w, p(5.0, 5.0), p(80.0, 25.0)), "a b\r\nc d");
    }

    #[test]
    fn dragging_from_a_gap_draws_a_box() {
        let w = words(&[(0.0, 0.0, "uno dos tres"), (0.0, 20.0, "cuatro cinco seis")]);
        assert_eq!(chosen(&w, p(95.0, -20.0), p(45.0, 40.0)), "dos\r\ncinco");
        assert_eq!(chosen(&w, p(500.0, 500.0), p(600.0, 600.0)), "");
        assert_eq!(chosen(&Words::default(), p(0.0, 0.0), p(9.0, 9.0)), "");
    }

    #[test]
    fn bands_join_words_of_the_same_line() {
        let mut w = words(&[(0.0, 0.0, "uno dos tres"), (0.0, 20.0, "cuatro cinco")]);
        w.0[1].to.y = 13.0;
        assert_eq!(
            w.bands(&[0, 1, 2, 3]),
            [(p(0.0, 0.0), p(140.0, 13.0)), (p(0.0, 20.0), p(40.0, 30.0))]
        );
        // Una palabra sin elegir o un hueco grande cortan la banda.
        assert_eq!(w.bands(&[0, 2]).len(), 2);
        w.0[2].from.x = 300.0;
        assert_eq!(w.bands(&[0, 1, 2]).len(), 2);
    }

    #[test]
    fn one_word_or_its_line() {
        let w = words(&[(0.0, 0.0, "Correo: (ana@x.es), ..."), (0.0, 20.0, "otra")]);
        let index = w.at(p(60.0, 5.0), 3.0).unwrap();
        assert_eq!(w.single(index), "ana@x.es");
        assert_eq!(w.single(2), "...");
        assert_eq!(w.line_of(index), [0, 1, 2]);
        assert_eq!(w.at(p(60.0, 60.0), 3.0), None);
    }
}
