//! Texto que se está escribiendo, con su cursor. Lo usan el texto sobre la imagen y el
//! nombre del archivo.

use std::ops::Range;

#[derive(Default)]
pub struct Buffer {
    text: String,
    /// Posición del cursor, en bytes.
    caret: usize,
    /// Letras provisionales de un teclado con composición (chino, japonés…).
    pub marked: Option<Range<usize>>,
    /// Todo está seleccionado: lo siguiente que se escriba lo reemplaza.
    all: bool,
    multiline: bool,
}

impl Buffer {
    pub fn new(text: &str, multiline: bool) -> Self {
        Self {
            text: text.to_string(),
            caret: text.len(),
            multiline,
            ..Self::default()
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    pub fn set_caret(&mut self, caret: usize) {
        self.caret = caret;
        self.marked = None;
        self.all = false;
    }

    pub fn select_all(&mut self) {
        self.set_caret(self.text.len());
        self.all = !self.text.is_empty();
    }

    pub fn is_all_selected(&self) -> bool {
        self.all
    }

    pub fn insert(&mut self, new: &str) {
        let marked = self.marked.take();
        let range = if self.all {
            0..self.text.len()
        } else {
            marked.unwrap_or(self.caret..self.caret)
        };
        self.replace(range, new);
    }

    fn replace(&mut self, range: Range<usize>, new: &str) {
        let new: String = new
            .replace("\r\n", "\n")
            .chars()
            .filter(|c| (*c == '\n' && self.multiline) || !c.is_control())
            .collect();
        self.text.replace_range(range.clone(), &new);
        self.set_caret(range.start + new.len());
    }

    /// Teclas de edición de una línea. Devuelve si la tecla era una de ellas.
    pub fn key(&mut self, key: &str) -> bool {
        match key {
            "backspace" | "delete" if self.all => self.insert(""),
            "backspace" => self.replace(self.previous()..self.caret, ""),
            "delete" => self.replace(self.caret..self.next(), ""),
            "left" if self.all => self.set_caret(0),
            "right" if self.all => self.set_caret(self.text.len()),
            "left" => self.set_caret(self.previous()),
            "right" => self.set_caret(self.next()),
            "home" => {
                let line = self.text[..self.caret].rfind('\n');
                self.set_caret(line.map_or(0, |i| i + 1));
            }
            "end" => {
                let line = self.text[self.caret..].find('\n');
                self.set_caret(line.map_or(self.text.len(), |i| self.caret + i));
            }
            _ => return false,
        }
        true
    }

    fn previous(&self) -> usize {
        let before = self.text[..self.caret].char_indices().next_back();
        before.map_or(0, |(i, _)| i)
    }

    fn next(&self) -> usize {
        let after = self.text[self.caret..].chars().next();
        self.caret + after.map_or(0, char::len_utf8)
    }

    pub fn byte_at_utf16(&self, offset: usize) -> usize {
        let mut units = 0;
        for (i, c) in self.text.char_indices() {
            if units >= offset {
                return i;
            }
            units += c.len_utf16();
        }
        self.text.len()
    }

    pub fn to_utf16(&self, offset: usize) -> usize {
        self.text[..offset].encode_utf16().count()
    }

    pub fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.byte_at_utf16(range.start)..self.byte_at_utf16(range.end)
    }

    pub fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.to_utf16(range.start)..self.to_utf16(range.end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str, multiline: bool) -> Buffer {
        let mut buffer = Buffer::new("", multiline);
        buffer.insert(text);
        buffer
    }

    #[test]
    fn accents_are_edited_as_whole_letters() {
        let mut b = typed("año", true);
        b.key("left");
        b.key("backspace");
        assert_eq!(b.text(), "ao");
        b.insert("ñ😀");
        assert_eq!(b.text(), "añ😀o");
        assert_eq!(b.to_utf16(b.caret()), 4);
        assert_eq!(b.byte_at_utf16(4), b.caret());
        b.key("home");
        b.key("delete");
        assert_eq!(b.text(), "ñ😀o");
    }

    #[test]
    fn control_characters_are_dropped() {
        assert_eq!(typed("a\r\nb\u{8}\tc", true).text(), "a\nbc");
        assert_eq!(typed("a\nb", false).text(), "ab");
    }

    #[test]
    fn typing_replaces_the_selection() {
        let mut b = Buffer::new("Captura 2026", false);
        b.select_all();
        b.insert("F");
        b.insert("actura");
        assert_eq!(b.text(), "Factura");
        b.select_all();
        b.key("left");
        b.insert("Mi ");
        assert_eq!(b.text(), "Mi Factura");
        b.select_all();
        b.key("backspace");
        assert_eq!(b.text(), "");
    }
}
