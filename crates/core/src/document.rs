use std::sync::Arc;

use image::RgbaImage;

use crate::{Annotation, Point, Shape};

/// Zona visible de la imagen, en sus propios píxeles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Lo que cambia al editar y se puede deshacer.
#[derive(Clone, Default)]
struct State {
    annotations: Vec<Annotation>,
    crop: Option<Frame>,
}

/// La imagen original, que nunca se modifica, y lo hecho encima.
#[derive(Clone)]
pub struct Document {
    image: Arc<RgbaImage>,
    state: State,
    undo: Vec<State>,
    redo: Vec<State>,
}

/// Lado mínimo de un recorte; menos que esto fue un clic accidental.
const MIN_CROP: f32 = 8.0;

impl Document {
    pub fn new(mut image: RgbaImage) -> Self {
        // Algunas apps copian imágenes con el canal alfa vacío: serían invisibles.
        if image.pixels().all(|p| p[3] == 0) {
            image.pixels_mut().for_each(|p| p[3] = 255);
        }
        Self {
            image: Arc::new(image),
            state: State::default(),
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn image(&self) -> &Arc<RgbaImage> {
        &self.image
    }

    pub fn annotations(&self) -> &[Annotation] {
        &self.state.annotations
    }

    /// Lo que se ve y se exporta: el recorte o la imagen entera.
    pub fn frame(&self) -> Frame {
        self.state.crop.unwrap_or(Frame {
            x: 0,
            y: 0,
            width: self.image.width(),
            height: self.image.height(),
        })
    }

    /// Si se perdería algo al cerrarla, aunque ahora esté deshecho.
    pub fn is_edited(&self) -> bool {
        self.can_undo() || self.can_redo()
    }

    pub fn is_cropped(&self) -> bool {
        self.state.crop.is_some()
    }

    /// Grosor que se ve bien en esta imagen sin configurar nada.
    pub fn default_width(&self) -> f32 {
        let frame = self.frame();
        let (w, h) = (frame.width as f32, frame.height as f32);
        // Una captura muy larga no necesita flechas más gordas que una normal.
        let (w, h) = (w.min(h * 2.5), h.min(w * 2.5));
        (w.hypot(h) / 100.0).clamp(7.0, 70.0)
    }

    /// Si se ven igual: la misma imagen con lo mismo encima.
    pub fn shows_the_same(&self, other: &Document) -> bool {
        Arc::ptr_eq(&self.image, &other.image)
            && self.frame() == other.frame()
            && self.annotations() == other.annotations()
    }

    fn edit(&mut self) -> &mut State {
        self.undo.push(self.state.clone());
        self.redo.clear();
        &mut self.state
    }

    pub fn add(&mut self, annotation: Annotation) {
        self.edit().annotations.push(annotation);
    }

    /// Varias a la vez, que se deshacen de un solo paso.
    pub fn add_all(&mut self, annotations: Vec<Annotation>) {
        if !annotations.is_empty() {
            self.edit().annotations.extend(annotations);
        }
    }

    pub fn replace(&mut self, index: usize, annotation: Annotation) {
        if self
            .annotations()
            .get(index)
            .is_some_and(|a| *a != annotation)
        {
            self.edit().annotations[index] = annotation;
        }
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.annotations().len() {
            self.edit().annotations.remove(index);
        }
    }

    /// Recorta a la zona entre dos esquinas, sin salirse de lo visible.
    pub fn crop(&mut self, a: Point, b: Point) -> bool {
        let crop = self.crop_between(a, b);
        if let Some(crop) = crop {
            self.edit().crop = Some(crop);
        }
        crop.is_some()
    }

    /// El recorte que saldría de `crop`, sin aplicarlo.
    pub fn crop_between(&self, a: Point, b: Point) -> Option<Frame> {
        let frame = self.frame();
        let clip = |a: f32, b: f32, start: u32, size: u32| {
            let (low, high) = (start as f32, (start + size) as f32);
            let from = a.min(b).clamp(low, high).round();
            let to = a.max(b).clamp(low, high).round();
            (to - from >= MIN_CROP).then_some((from as u32, (to - from) as u32))
        };
        let (x, width) = clip(a.x, b.x, frame.x, frame.width)?;
        let (y, height) = clip(a.y, b.y, frame.y, frame.height)?;
        Some(Frame {
            x,
            y,
            width,
            height,
        })
    }

    pub fn remove_crop(&mut self) {
        if self.is_cropped() {
            self.edit().crop = None;
        }
    }

    /// La anotación más alta bajo `p`. Los bordes tienen prioridad sobre los interiores
    /// huecos, para poder alcanzar lo que hay dentro de un recuadro.
    pub fn hit(&self, p: Point, tolerance: f32) -> Option<usize> {
        [false, true].into_iter().find_map(|inside| {
            self.annotations()
                .iter()
                .rposition(|a| a.hit(p, tolerance, inside))
        })
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        if let Some(state) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.state, state));
        }
    }

    pub fn redo(&mut self) {
        if let Some(state) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.state, state));
        }
    }
}

/// Número de cada contador según su orden; las demás anotaciones llevan 0.
pub fn numbers<'a>(annotations: impl IntoIterator<Item = &'a Annotation>) -> Vec<usize> {
    let mut count = 0;
    annotations
        .into_iter()
        .map(|a| match a.shape {
            Shape::Counter { .. } => {
                count += 1;
                count
            }
            _ => 0,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ArrowStyle, Color, Tool};

    fn arrow(x: f32) -> Annotation {
        let tool = Tool::Arrow(ArrowStyle::Classic);
        let mut a = Annotation::start(tool, Point::new(0.0, 0.0), Color::CORAL, 8.0);
        a.extend(Point::new(x, 0.0));
        a
    }

    fn counter(x: f32) -> Annotation {
        Annotation::start(Tool::Counter, Point::new(x, 50.0), Color::CORAL, 8.0)
    }

    #[test]
    fn undo_covers_every_kind_of_edit() {
        let mut doc = Document::new(RgbaImage::new(100, 100));
        doc.add(arrow(50.0));
        doc.replace(0, arrow(60.0));
        assert!(doc.crop(Point::new(10.0, 10.0), Point::new(60.0, 50.0)));
        doc.remove(0);
        assert!(doc.annotations().is_empty());
        doc.undo();
        assert_eq!(doc.annotations(), &[arrow(60.0)]);
        doc.undo();
        assert!(!doc.is_cropped());
        doc.undo();
        assert_eq!(doc.annotations(), &[arrow(50.0)]);
        doc.undo();
        assert!(!doc.can_undo());
        for _ in 0..4 {
            doc.redo();
        }
        assert!(doc.is_cropped() && doc.annotations().is_empty() && !doc.can_redo());
    }

    #[test]
    fn a_new_edit_forgets_what_was_undone() {
        let mut doc = Document::new(RgbaImage::new(100, 100));
        doc.add(arrow(50.0));
        doc.undo();
        doc.add(arrow(70.0));
        assert!(!doc.can_redo());
    }

    #[test]
    fn replacing_with_the_same_is_not_an_edit() {
        let mut doc = Document::new(RgbaImage::new(100, 100));
        doc.add(arrow(50.0));
        doc.replace(0, arrow(50.0));
        doc.undo();
        assert!(!doc.can_undo());
    }

    #[test]
    fn counters_renumber_when_one_is_removed() {
        let mut doc = Document::new(RgbaImage::new(300, 100));
        doc.add(counter(20.0));
        doc.add(arrow(50.0));
        doc.add(counter(80.0));
        doc.add(counter(160.0));
        assert_eq!(numbers(doc.annotations()), [1, 0, 2, 3]);
        doc.remove(0);
        assert_eq!(numbers(doc.annotations()), [0, 1, 2]);
    }

    #[test]
    fn crop_stays_inside_and_ignores_clicks() {
        let mut doc = Document::new(RgbaImage::new(100, 80));
        assert!(!doc.crop(Point::new(10.0, 10.0), Point::new(12.0, 60.0)));
        assert!(doc.crop(Point::new(150.0, 90.0), Point::new(40.0, -20.0)));
        let frame = doc.frame();
        assert_eq!(
            (frame.x, frame.y, frame.width, frame.height),
            (40, 0, 60, 80)
        );
    }

    #[test]
    fn what_is_inside_a_rectangle_can_be_picked() {
        let mut doc = Document::new(RgbaImage::new(300, 300));
        doc.add(counter(100.0));
        let mut rect = Annotation::start(Tool::Rect, Point::new(0.0, 0.0), Color::BLUE, 8.0);
        rect.extend(Point::new(250.0, 250.0));
        doc.add(rect);
        assert_eq!(doc.hit(Point::new(100.0, 50.0), 2.0), Some(0));
        assert_eq!(doc.hit(Point::new(200.0, 200.0), 2.0), Some(1));
        assert_eq!(doc.hit(Point::new(290.0, 290.0), 2.0), None);
    }

    #[test]
    fn empty_alpha_becomes_opaque() {
        let doc = Document::new(RgbaImage::from_pixel(2, 2, image::Rgba([9, 8, 7, 0])));
        assert_eq!(doc.image().get_pixel(0, 0).0, [9, 8, 7, 255]);
    }

    #[test]
    fn accidental_clicks_are_ignored() {
        assert!(!arrow(1.0).is_meaningful());
        assert!(arrow(40.0).is_meaningful());
    }
}
