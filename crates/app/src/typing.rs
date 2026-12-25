//! Escribir con el teclado: el texto sobre la imagen y el nombre del archivo.

use std::ops::Range;

use gpui::{
    Bounds, ClipboardItem, Context, EntityInputHandler, Modifiers, Pixels, UTF16Selection, Window,
    point, px, size,
};
use nibshot_core::{Annotation, Point, Shape, text};

use crate::buffer::Buffer;
use crate::editor::Editor;

/// Un texto sobre la imagen que se está escribiendo.
pub struct TextEdit {
    /// `None` si es un texto nuevo.
    pub index: Option<usize>,
    pub annotation: Annotation,
    buffer: Buffer,
}

impl TextEdit {
    /// El clic marca el centro de la línea, no su borde superior.
    pub fn new(mut annotation: Annotation) -> Self {
        annotation.translate(0.0, -annotation.font_size() * 0.62);
        Self {
            index: None,
            annotation,
            buffer: Buffer::new("", true),
        }
    }

    pub fn existing(index: usize, annotation: Annotation) -> Self {
        let text = match &annotation.shape {
            Shape::Text { text, .. } => text,
            _ => "",
        };
        Self {
            index: Some(index),
            buffer: Buffer::new(text, true),
            annotation,
        }
    }

    pub fn edit(&mut self, change: impl FnOnce(&mut Buffer)) {
        change(&mut self.buffer);
        if let Shape::Text { text, .. } = &mut self.annotation.shape {
            text.clear();
            text.push_str(self.buffer.text());
        }
    }

    pub fn is_all_selected(&self) -> bool {
        self.buffer.is_all_selected()
    }

    fn origin(&self) -> Point {
        self.annotation.bounds().0
    }

    fn layout(&self) -> text::Layout {
        text::layout(self.buffer.text(), self.annotation.font_size())
    }

    /// Esquina superior del cursor, en la imagen, y su altura.
    fn caret_at(&self, index: usize) -> (Point, f32) {
        let (p, height) = self.layout().caret(index);
        let origin = self.origin();
        (Point::new(origin.x + p.x, origin.y + p.y), height)
    }

    pub fn caret(&self) -> (Point, f32) {
        self.caret_at(self.buffer.caret())
    }

    pub fn place_caret(&mut self, at: Point) {
        let origin = self.origin();
        let local = Point::new(at.x - origin.x, at.y - origin.y);
        self.buffer.set_caret(self.layout().index_at(local));
    }

    fn move_line(&mut self, direction: f32) {
        let layout = self.layout();
        let (p, height) = layout.caret(self.buffer.caret());
        let y = p.y + height * (0.5 + direction);
        if y >= 0.0 && y < layout.height {
            self.buffer.set_caret(layout.index_at(Point::new(p.x, y)));
        }
    }
}

impl Editor {
    /// Lo que recibe el teclado ahora: el nombre del archivo o el texto de la imagen.
    pub(crate) fn buffer(&self) -> Option<&Buffer> {
        let typing = self.typing.as_ref().map(|t| &t.buffer);
        self.naming.as_ref().or(typing)
    }

    pub(crate) fn edit_buffer(&mut self, change: impl FnOnce(&mut Buffer)) {
        if let Some(naming) = &mut self.naming {
            change(naming);
        } else if let Some(typing) = &mut self.typing {
            typing.edit(change);
        }
    }

    /// Teclas de edición. Devuelve si la tecla ya quedó atendida.
    pub(crate) fn typing_key(
        &mut self,
        key: &str,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(buffer) = self.buffer() else {
            return false;
        };
        if modifiers.control && !modifiers.alt {
            match key {
                "a" => self.edit_buffer(Buffer::select_all),
                "c" if buffer.is_all_selected() => {
                    cx.write_to_clipboard(ClipboardItem::new_string(buffer.text().to_string()));
                }
                _ => return false,
            }
        } else if modifiers.control || modifiers.alt {
            return false;
        } else {
            match (key, &mut self.typing) {
                ("escape", _) if self.naming.is_some() => self.naming = None,
                ("enter", _) if self.naming.is_some() => self.commit_name(),
                ("enter", _) if modifiers.shift => self.edit_buffer(|b| b.insert("\n")),
                ("enter" | "escape", _) => self.commit_text(),
                ("up", Some(typing)) if self.naming.is_none() => typing.move_line(-1.0),
                ("down", Some(typing)) if self.naming.is_none() => typing.move_line(1.0),
                _ => {
                    let mut used = false;
                    self.edit_buffer(|b| used = b.key(key));
                    if !used {
                        return false;
                    }
                }
            }
        }
        cx.notify();
        true
    }
}

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let buffer = self.buffer()?;
        let range = buffer.range_from_utf16(&range);
        *adjusted = Some(buffer.range_to_utf16(&range));
        Some(buffer.text()[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let buffer = self.buffer()?;
        let caret = buffer.to_utf16(buffer.caret());
        Some(UTF16Selection {
            range: caret..caret,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let buffer = self.buffer()?;
        buffer.marked.as_ref().map(|r| buffer.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.edit_buffer(|buffer| buffer.marked = None);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_buffer(|buffer| {
            if let Some(range) = range {
                buffer.marked = Some(buffer.range_from_utf16(&range));
            }
            buffer.insert(text);
        });
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace_text_in_range(range, new_text, window, cx);
        self.edit_buffer(|buffer| {
            let end = buffer.caret();
            let start = end - new_text.len().min(end);
            if let Some(selected) = selected {
                let caret = buffer.byte_at_utf16(buffer.to_utf16(start) + selected.end);
                buffer.set_caret(caret.min(end));
            }
            buffer.marked = (start < end).then_some(start..end);
        });
    }

    /// Dónde está el texto, para que la ventana de sugerencias salga a su lado.
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let typing = self.typing.as_ref()?;
        let (p, height) = typing.caret_at(typing.buffer.byte_at_utf16(range.start));
        let top = self.canvas.to_window(p)?;
        let bottom = self.canvas.to_window(Point::new(p.x, p.y + height))?;
        Some(Bounds {
            origin: point(top.x, top.y),
            size: size(px(1.), bottom.y - top.y),
        })
    }

    fn character_index_for_point(
        &mut self,
        _: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nibshot_core::{Color, TextStyle, Tool};

    #[test]
    fn arrows_move_between_lines() {
        let tool = Tool::Text(TextStyle::Outline);
        let at = Point::new(50.0, 50.0);
        let mut e = TextEdit::new(Annotation::start(tool, at, Color::CORAL, 10.0));
        e.edit(|b| b.insert("hola\nmundo"));
        assert!(e.annotation.is_meaningful());
        e.move_line(-1.0);
        assert!(e.buffer.caret() <= 4);
        e.move_line(1.0);
        assert!(e.buffer.caret() >= 5);
    }
}
