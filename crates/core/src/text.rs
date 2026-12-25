//! Convierte texto en contornos con las fuentes de Windows, y dice dónde va el cursor.

use std::sync::OnceLock;

use rustybuzz::ttf_parser::{GlyphId, OutlineBuilder};
use rustybuzz::{Face, UnicodeBuffer};
use tiny_skia::{Path, PathBuilder};

use crate::Point;

/// En orden de preferencia; las siguientes aportan símbolos que falten en la primera.
const FONT_FILES: [&str; 4] = [
    "segoeuib.ttf",
    "seguisym.ttf",
    "arialbd.ttf",
    "seguiemj.ttf",
];

fn fonts() -> &'static [Vec<u8>] {
    static FONTS: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    FONTS.get_or_init(|| {
        let windows = std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into());
        let folder = std::path::Path::new(&windows).join("Fonts");
        FONT_FILES
            .iter()
            .filter_map(|name| std::fs::read(folder.join(name)).ok())
            .collect()
    })
}

pub struct Layout {
    pub path: Option<Path>,
    pub width: f32,
    pub height: f32,
    line_height: f32,
    lines: Vec<Line>,
}

struct Line {
    /// Posición de cada letra: byte en el texto y distancia al borde izquierdo.
    carets: Vec<(usize, f32)>,
}

impl Layout {
    /// Esquina superior del cursor situado antes del byte `index`, y su altura.
    pub fn caret(&self, index: usize) -> (Point, f32) {
        for (row, line) in self.lines.iter().enumerate() {
            let last = line.carets.last().map_or(0, |c| c.0);
            if index <= last {
                let x = line
                    .carets
                    .iter()
                    .rfind(|c| c.0 <= index)
                    .map_or(0.0, |c| c.1);
                return (
                    Point::new(x, row as f32 * self.line_height),
                    self.line_height,
                );
            }
        }
        (Point::new(0.0, 0.0), self.line_height)
    }

    /// Byte del texto más cercano a un punto.
    pub fn index_at(&self, p: Point) -> usize {
        let row = (p.y / self.line_height).floor().max(0.0) as usize;
        let line = &self.lines[row.min(self.lines.len() - 1)];
        line.carets
            .iter()
            .min_by(|a, b| (a.1 - p.x).abs().total_cmp(&(b.1 - p.x).abs()))
            .map_or(0, |c| c.0)
    }
}

pub fn layout(text: &str, size: f32) -> Layout {
    let faces: Vec<Face> = fonts()
        .iter()
        .filter_map(|data| Face::from_slice(data, 0))
        .collect();
    let line_height = size * 1.25;
    let mut builder = PathBuilder::new();
    let mut lines = Vec::new();
    let mut width = 0.0f32;
    let mut start = 0;
    for (row, line) in text.split('\n').enumerate() {
        let baseline = row as f32 * line_height + size * 0.98;
        let mut x = 0.0;
        let mut carets = Vec::new();
        for (offset, run, face) in runs(line, &faces) {
            let mut buffer = UnicodeBuffer::new();
            buffer.push_str(run);
            let glyphs = rustybuzz::shape(face, &[], buffer);
            let scale = size / face.units_per_em() as f32;
            for (info, position) in glyphs.glyph_infos().iter().zip(glyphs.glyph_positions()) {
                carets.push((start + offset + info.cluster as usize, x));
                let mut outline = Outline {
                    builder: &mut builder,
                    x: x + position.x_offset as f32 * scale,
                    y: baseline - position.y_offset as f32 * scale,
                    scale,
                };
                face.outline_glyph(GlyphId(info.glyph_id as u16), &mut outline);
                x += position.x_advance as f32 * scale;
            }
        }
        carets.push((start + line.len(), x));
        width = width.max(x);
        lines.push(Line { carets });
        start += line.len() + 1;
    }
    Layout {
        path: builder.finish(),
        width,
        height: lines.len() as f32 * line_height,
        line_height,
        lines,
    }
}

/// Parte una línea en tramos que usan la misma fuente.
fn runs<'t, 'f>(line: &'t str, faces: &'f [Face<'f>]) -> Vec<(usize, &'t str, &'f Face<'f>)> {
    let Some(first) = faces.first() else {
        return Vec::new();
    };
    let mut runs: Vec<(usize, usize, &Face)> = Vec::new();
    for (i, c) in line.char_indices() {
        let face = faces
            .iter()
            .find(|f| f.glyph_index(c).is_some())
            .unwrap_or(first);
        let end = i + c.len_utf8();
        match runs.last_mut() {
            Some(run) if std::ptr::eq(run.2, face) => run.1 = end,
            _ => runs.push((i, end, face)),
        }
    }
    runs.into_iter()
        .map(|(a, b, face)| (a, &line[a..b], face))
        .collect()
}

struct Outline<'a> {
    builder: &'a mut PathBuilder,
    x: f32,
    y: f32,
    scale: f32,
}

impl Outline<'_> {
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        // Las fuentes miden hacia arriba; las imágenes, hacia abajo.
        (self.x + x * self.scale, self.y - y * self.scale)
    }
}

impl OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.builder.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.builder.line_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let ((x1, y1), (x, y)) = (self.at(x1, y1), self.at(x, y));
        self.builder.quad_to(x1, y1, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let ((x1, y1), (x2, y2), (x, y)) = (self.at(x1, y1), self.at(x2, y2), self.at(x, y));
        self.builder.cubic_to(x1, y1, x2, y2, x, y);
    }
    fn close(&mut self) {
        self.builder.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spanish_text_and_lines_have_carets() {
        let text = "Año\n¿Qué?";
        let l = layout(text, 40.0);
        assert!(l.path.is_some());
        assert_eq!(l.height, 100.0);
        let (end, height) = l.caret(text.len());
        assert!(end.x > 40.0 && end.y == 50.0 && height == 50.0);
        // «ñ» ocupa dos bytes: el cursor de después está en el 3.
        assert!(l.caret(3).0.x > l.caret(1).0.x);
        assert_eq!(l.index_at(Point::new(999.0, 10.0)), "Año".len());
        assert_eq!(l.index_at(Point::new(-5.0, 60.0)), "Año\n".len());
    }

    #[test]
    fn empty_text_still_has_a_caret() {
        let l = layout("", 40.0);
        assert!(l.path.is_none());
        assert_eq!(l.caret(0).0, Point::new(0.0, 0.0));
    }
}
