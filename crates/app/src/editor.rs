use nibshot_win::lang::t;
use nibshot_win::tr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use gpui::{
    ClipboardEntry, ClipboardItem, Context, ExternalPaths, FocusHandle, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, PathPromptOptions, Pixels, RenderImage, SharedString, Task,
    Window, WindowBounds, prelude::*,
};
use image::RgbaImage;
use nibshot_core::export::Format;
use nibshot_core::{
    Annotation, ArrowStyle, Border, Color, Document, HideStyle, Point, Shape, TextStyle, Tool,
    document, export, load,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use nibshot_win::agent::Agent;

use crate::buffer::Buffer;
use crate::canvas::{Canvas, resize, to_gpui};
use crate::settings::{BORDERS, Settings};
use crate::typing::TextEdit;

/// Cuánto hay que mover el ratón para que un clic en la pestaña sea un arrastre.
const DRAG_THRESHOLD: f32 = 5.0;

const MESSAGE_TIME: Duration = Duration::from_millis(2600);

/// Los tres grosores, respecto al que mejor le va a la imagen.
pub const WIDTHS: [f32; 3] = [0.6, 1.0, 1.7];

/// Lo que se puede elegir en la columna.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Select,
    Draw(Tool),
    Crop,
}

/// Los botones de la columna y sus variantes; la primera es la inicial.
pub const GROUPS: [&[Mode]; 8] = [
    &[Mode::Select],
    &[
        Mode::Draw(Tool::Arrow(ArrowStyle::Classic)),
        Mode::Draw(Tool::Arrow(ArrowStyle::Thin)),
        Mode::Draw(Tool::Arrow(ArrowStyle::Double)),
        Mode::Draw(Tool::Arrow(ArrowStyle::Curved)),
    ],
    &[
        Mode::Draw(Tool::Text(TextStyle::Outline)),
        Mode::Draw(Tool::Text(TextStyle::Boxed)),
        Mode::Draw(Tool::Text(TextStyle::Plain)),
    ],
    &[
        Mode::Draw(Tool::Rect),
        Mode::Draw(Tool::Ellipse),
        Mode::Draw(Tool::Line),
        Mode::Draw(Tool::FilledRect),
        Mode::Draw(Tool::Cloud),
    ],
    &[Mode::Draw(Tool::Pencil), Mode::Draw(Tool::Marker)],
    &[Mode::Draw(Tool::Counter)],
    &[
        Mode::Draw(Tool::Hide(HideStyle::Pixelate)),
        Mode::Draw(Tool::Hide(HideStyle::Blur)),
        Mode::Draw(Tool::Hide(HideStyle::Solid)),
    ],
    &[Mode::Crop],
];

pub const SELECT_GROUP: usize = 0;
pub const TEXT_GROUP: usize = 2;
pub const CROP_GROUP: usize = 7;

/// Radio, en pantalla, para agarrar un punto de ajuste.
const GRAB: f32 = 10.0;
/// Holgura, en pantalla, para acertar a una anotación.
const TOLERANCE: f32 = 5.0;

/// Lo que se hace mientras el botón del ratón sigue pulsado.
pub enum Action {
    Draw(Annotation),
    Edit {
        index: usize,
        original: Annotation,
        current: Annotation,
        grab: Grab,
    },
    Crop {
        from: Point,
        to: Point,
    },
}

pub enum Grab {
    Move(Point),
    Handle(usize),
}

struct ExportedFile {
    path: PathBuf,
    thumbnail: RgbaImage,
}

struct TabPress {
    start: gpui::Point<Pixels>,
    /// Se prepara desde que se pulsa, para que el arrastre salga sin espera.
    file: Task<Result<ExportedFile>>,
}

pub struct Editor {
    pub(crate) focus: FocusHandle,
    pub(crate) document: Option<Document>,
    pub(crate) canvas: Canvas,
    pub(crate) action: Option<Action>,
    pub(crate) selected: Option<usize>,
    pub(crate) typing: Option<TextEdit>,
    /// Grupo con el que se dibujaba antes de pulsar Esc; vuelve con la imagen siguiente.
    resume: Option<usize>,
    /// Grupo cuyas variantes están desplegadas.
    pub(crate) menu: Option<usize>,
    pub(crate) settings: Settings,
    pub(crate) settings_open: bool,
    /// Sin extensión: la pone el formato elegido.
    pub(crate) file_name: String,
    /// El nombre, mientras se está cambiando.
    pub(crate) naming: Option<Buffer>,
    tab_press: Option<TabPress>,
    /// Hay un arrastre nuestro en curso: no abrir nuestro propio archivo.
    dragging_out: bool,
    pub(crate) message: Option<SharedString>,
    message_timer: Option<Task<()>>,
    pub(crate) logo: Option<Arc<RenderImage>>,
    /// La imagen que había antes de la actual: una captura nueva no debe perder lo dibujado.
    previous: Option<Image>,
    /// La que había después, si se volvió atrás.
    next: Option<Image>,
    /// Bandeja, atajo y captura. `None` si no pudo arrancar.
    pub(crate) agent: Option<Agent>,
    pub(crate) hotkey_works: bool,
    /// Se está esperando el atajo nuevo.
    pub(crate) recording: bool,
    pub(crate) autostart: bool,
    /// Dónde estaba la ventana al cerrarla.
    pub(crate) placement: Option<WindowBounds>,
}

struct Image {
    document: Document,
    file_name: String,
}

impl Editor {
    pub fn new(file: Option<PathBuf>, agent: Option<Agent>, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let mut editor = Self {
            focus,
            document: None,
            canvas: Canvas::default(),
            action: None,
            selected: None,
            typing: None,
            resume: None,
            menu: None,
            settings: Settings::load(),
            settings_open: false,
            file_name: nibshot_win::default_file_name(),
            naming: None,
            tab_press: None,
            dragging_out: false,
            message: None,
            message_timer: None,
            logo: logo(),
            previous: None,
            next: None,
            agent,
            hotkey_works: true,
            recording: false,
            autostart: false,
            placement: None,
        };
        nibshot_win::agent::set_aids(editor.settings.aids);
        editor.apply_tray_icon(cx);
        editor.apply_hotkey(cx);
        if let Some(path) = file {
            editor.open_path(path, cx);
        }
        editor
    }

    /// La ventana es de quita y pon: el editor sigue vivo sin ella.
    pub(crate) fn attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        nibshot_win::agent::set_editor(hwnd(window).unwrap_or_default());
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| this.close(window, cx))
                .unwrap_or(true)
        });
    }

    /// Suelta lo que no hace falta sin ventana. Las imágenes con algo dibujado se conservan.
    pub(crate) fn rest(&mut self) {
        self.commit_text();
        self.commit_name();
        self.canvas = Canvas::default();
        self.action = None;
        self.selected = None;
        self.menu = None;
        self.message = None;
        self.tab_press = None;
        for image in [&mut self.previous, &mut self.next] {
            image.take_if(|image| !image.document.is_edited());
        }
        self.document.take_if(|document| !document.is_edited());
    }

    pub(crate) fn say(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.message = Some(message.into());
        self.message_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MESSAGE_TIME).await;
            let _ = this.update(cx, |this, cx| {
                this.message = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(crate) fn choose_file(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| this.open_path(path, cx));
            }
        })
        .detach();
    }

    pub(crate) fn undo(&mut self, cx: &mut Context<Self>) {
        self.commit_text();
        self.selected = None;
        match &mut self.document {
            Some(document) if document.can_undo() => document.undo(),
            _ => {
                if let Some(image) = self.previous.take() {
                    self.next = self.swap_image(image);
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn redo(&mut self, cx: &mut Context<Self>) {
        self.commit_text();
        self.selected = None;
        match &mut self.document {
            Some(document) if document.can_redo() => document.redo(),
            _ => {
                if let Some(image) = self.next.take() {
                    self.previous = self.swap_image(image);
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn can_undo(&self) -> bool {
        self.previous.is_some() || self.document.as_ref().is_some_and(Document::can_undo)
    }

    pub(crate) fn can_redo(&self) -> bool {
        self.next.is_some() || self.document.as_ref().is_some_and(Document::can_redo)
    }

    /// Pone otra imagen y devuelve la que había.
    fn swap_image(&mut self, image: Image) -> Option<Image> {
        self.action = None;
        self.selected = None;
        self.typing = None;
        self.naming = None;
        let file_name = std::mem::replace(&mut self.file_name, image.file_name);
        let document = self.document.replace(image.document)?;
        Some(Image {
            document,
            file_name,
        })
    }

    pub(crate) fn set_image(&mut self, image: RgbaImage, cx: &mut Context<Self>) {
        self.commit_text();
        self.commit_name();
        self.previous = self.swap_image(Image {
            document: Document::new(image),
            file_name: nibshot_win::default_file_name(),
        });
        self.next = None;
        // En una imagen nueva no hay nada que seleccionar.
        if let Some(group) = self.resume.take() {
            self.settings.drawing.group = group;
        }
        cx.notify();
    }

    pub(crate) fn remove_crop(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        self.document.as_mut().map(Document::remove_crop);
        cx.notify();
    }

    pub(crate) fn mode(&self) -> Mode {
        GROUPS[self.settings.drawing.group]
            [self.settings.drawing.variants[self.settings.drawing.group]]
    }

    /// Elige un grupo y, si tiene variantes, las despliega o las recoge.
    pub(crate) fn choose_group(&mut self, group: usize, cx: &mut Context<Self>) {
        self.commit_text();
        let has_menu = GROUPS[group].len() > 1
            || group == CROP_GROUP && self.document.as_ref().is_some_and(Document::is_cropped);
        self.menu = (has_menu && self.menu != Some(group)).then_some(group);
        self.settings.drawing.group = group;
        self.resume = None;
        if self.mode() != Mode::Select {
            self.selected = None;
        }
        self.save_settings(cx);
    }

    pub(crate) fn choose_variant(&mut self, group: usize, variant: usize, cx: &mut Context<Self>) {
        self.settings.drawing.group = group;
        self.settings.drawing.variants[group] = variant;
        self.resume = None;
        self.menu = None;
        self.save_settings(cx);
    }

    pub(crate) fn save_settings(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = self.settings.save() {
            self.say(
                tr!(
                    "No se pudieron guardar las preferencias: {e}",
                    "Couldn't save the preferences: {e}"
                ),
                cx,
            );
        }
        cx.notify();
    }

    /// Cambia una preferencia y la guarda.
    pub(crate) fn set(&mut self, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        change(&mut self.settings);
        self.save_settings(cx);
    }

    /// Aspecto del texto que se está usando, si se está usando alguno.
    pub(crate) fn text_look(&self) -> Option<(TextStyle, Color, Border)> {
        let annotation = match &self.typing {
            Some(typing) => Some(&typing.annotation),
            None => self.selection().map(|(_, annotation)| annotation),
        };
        match annotation {
            Some(annotation) => match annotation.shape {
                Shape::Text { style, border, .. } => Some((style, annotation.color, border)),
                _ => None,
            },
            None => match self.mode() {
                Mode::Draw(Tool::Text(style)) => {
                    Some((style, self.color(), self.settings.drawing.border()))
                }
                _ => None,
            },
        }
    }

    pub(crate) fn choose_text_style(&mut self, variant: usize, cx: &mut Context<Self>) {
        let Mode::Draw(Tool::Text(new)) = GROUPS[TEXT_GROUP][variant] else {
            return;
        };
        self.settings.drawing.variants[TEXT_GROUP] = variant;
        self.restyle(|annotation| {
            if let Shape::Text { style, .. } = &mut annotation.shape {
                *style = new;
            }
        });
        self.save_settings(cx);
    }

    pub(crate) fn choose_border_color(&mut self, color: Color, cx: &mut Context<Self>) {
        self.settings.drawing.border_color = Some(color.to_hex());
        self.restyle(|annotation| {
            if let Shape::Text { border, .. } = &mut annotation.shape {
                border.color = Some(color);
            }
        });
        self.save_settings(cx);
    }

    pub(crate) fn choose_border_width(&mut self, index: usize, cx: &mut Context<Self>) {
        self.settings.drawing.border_width = index;
        self.restyle(|annotation| {
            if let Shape::Text { border, .. } = &mut annotation.shape {
                border.width = BORDERS[index];
            }
        });
        self.save_settings(cx);
    }

    pub(crate) fn start_naming(&mut self, cx: &mut Context<Self>) {
        self.commit_text();
        let mut name = Buffer::new(&self.file_name, false);
        name.select_all();
        self.naming = Some(name);
        cx.notify();
    }

    /// Acepta el nombre escrito; si no sirve, se queda el que había.
    pub(crate) fn commit_name(&mut self) {
        if let Some(name) = self.naming.take()
            && let Some(name) = nibshot_win::clean_file_name(name.text())
        {
            self.file_name = name;
        }
    }

    fn full_name(&self) -> String {
        format!("{}.{}", self.file_name, self.settings.format().extension())
    }

    /// Pregunta dónde guardar. Escribir otra extensión (.png, .jpg) cambia el formato.
    pub(crate) fn save(&mut self, cx: &mut Context<Self>) {
        self.commit_text();
        self.commit_name();
        cx.notify();
        let Some(document) = self.document.clone() else {
            return self.say(
                t(
                    "Primero pega o abre una imagen",
                    "Paste or open an image first",
                ),
                cx,
            );
        };
        let last = self.settings.folder.clone().filter(|f| f.is_dir());
        let folder = last
            .or_else(nibshot_win::pictures_folder)
            .unwrap_or_default();
        let chosen = cx.prompt_for_new_path(&folder, Some(&self.full_name()));
        let settings = self.settings.clone();
        cx.spawn(async move |this, cx| {
            let path = match chosen.await {
                Ok(Ok(Some(path))) => path,
                Ok(Err(e)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.say(
                            tr!(
                                "No se pudo abrir «Guardar»: {e:#}",
                                "Couldn't open the Save window: {e:#}"
                            ),
                            cx,
                        );
                    });
                    return;
                }
                _ => return,
            };
            let (path, format) = destination(path, &settings);
            let target = path.clone();
            let saved = cx
                .background_spawn(async move {
                    let bytes = export::encode(export::flatten(&document), format)?;
                    anyhow::Ok(std::fs::write(&target, bytes)?)
                })
                .await;
            let _ = this.update(cx, |this, cx| match saved {
                Ok(()) => {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    this.say(tr!("Guardada como {name}", "Saved as {name}"), cx);
                    let folder = path.parent().map(PathBuf::from);
                    this.set(|s| s.folder = folder, cx);
                }
                Err(e) => this.say(tr!("No se pudo guardar: {e:#}", "Couldn't save: {e:#}"), cx),
            });
        })
        .detach();
    }

    fn selection(&self) -> Option<(usize, &Annotation)> {
        let index = self.selected?;
        Some((index, self.document.as_ref()?.annotations().get(index)?))
    }

    /// El color que se marca en la paleta: el de lo seleccionado o el de la herramienta.
    pub(crate) fn color(&self) -> Color {
        if let Some(typing) = &self.typing {
            typing.annotation.color
        } else if let Some((_, annotation)) = self.selection() {
            annotation.color
        } else if self.mode() == Mode::Draw(Tool::Marker) {
            Color::hex(self.settings.drawing.marker_color)
        } else {
            Color::hex(self.settings.drawing.color)
        }
    }

    /// Cambia la herramienta y también lo que esté seleccionado o escribiéndose.
    pub(crate) fn choose_color(&mut self, color: Color, cx: &mut Context<Self>) {
        if self.mode() == Mode::Draw(Tool::Marker) {
            self.settings.drawing.marker_color = color.to_hex();
        } else {
            self.settings.drawing.color = color.to_hex();
        }
        self.restyle(|annotation| annotation.color = color);
        self.save_settings(cx);
    }

    pub(crate) fn choose_width(&mut self, width: usize, cx: &mut Context<Self>) {
        self.settings.drawing.width = width;
        let new = self.drawing_width();
        self.restyle(|annotation| annotation.width = new);
        self.save_settings(cx);
    }

    fn drawing_width(&self) -> f32 {
        let base = self.document.as_ref().map_or(10.0, Document::default_width);
        base * WIDTHS[self.settings.drawing.width]
    }

    fn restyle(&mut self, change: impl FnOnce(&mut Annotation)) {
        if let Some(typing) = &mut self.typing {
            change(&mut typing.annotation);
        } else if let Some((index, annotation)) = self.selection() {
            let mut annotation = annotation.clone();
            change(&mut annotation);
            if let Some(document) = &mut self.document {
                document.replace(index, annotation);
            }
        }
    }

    /// Todo lo que se ve ahora, incluido lo que está a medio hacer, con su número.
    pub(crate) fn visible(&self) -> Vec<(Annotation, usize)> {
        let Some(document) = &self.document else {
            return Vec::new();
        };
        let mut list = document.annotations().to_vec();
        match &self.action {
            Some(Action::Draw(draft)) => list.push(draft.clone()),
            Some(Action::Edit { index, current, .. }) => list[*index] = current.clone(),
            _ => {}
        }
        if let Some(typing) = &self.typing {
            match typing.index {
                Some(index) => list[index] = typing.annotation.clone(),
                None => list.push(typing.annotation.clone()),
            }
        }
        let numbers = document::numbers(&list);
        list.into_iter().zip(numbers).collect()
    }

    /// Da por terminado el texto que se estaba escribiendo.
    pub(crate) fn commit_text(&mut self) {
        let (Some(typing), Some(document)) = (self.typing.take(), &mut self.document) else {
            return;
        };
        match (typing.index, typing.annotation.is_meaningful()) {
            (Some(index), true) => document.replace(index, typing.annotation),
            (Some(index), false) => document.remove(index),
            (None, true) => document.add(typing.annotation),
            (None, false) => {}
        }
    }

    fn delete_selected(&mut self, cx: &mut Context<Self>) {
        if let (Some(index), Some(document)) = (self.selected.take(), &mut self.document) {
            document.remove(index);
            cx.notify();
        }
    }

    /// Mueve lo seleccionado un píxel de la imagen, o diez con Mayús.
    fn nudge(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        if let Some((index, annotation)) = self.selection() {
            let mut annotation = annotation.clone();
            annotation.translate(dx, dy);
            if let Some(document) = &mut self.document {
                document.replace(index, annotation);
            }
            cx.notify();
        }
    }

    pub(crate) fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.open(move || Ok(std::fs::read(&path)?), cx);
    }

    fn open(
        &mut self,
        read: impl FnOnce() -> Result<Vec<u8>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let image = cx.background_spawn(async move { load::decode(&read()?) });
        cx.spawn(async move |this, cx| {
            let image = image.await;
            let _ = this.update(cx, |this, cx| match image {
                Ok(image) => this.set_image(image, cx),
                Err(_) => this.say(
                    t(
                        "No pude abrir eso como imagen",
                        "Couldn't open that as an image",
                    ),
                    cx,
                ),
            });
        })
        .detach();
    }

    pub(crate) fn paste(&mut self, cx: &mut Context<Self>) {
        let clipboard = cx.read_from_clipboard();
        if self.buffer().is_some() {
            if let Some(text) = clipboard.and_then(|c| c.text()) {
                self.edit_buffer(|buffer| buffer.insert(&text));
                cx.notify();
            }
            return;
        }
        let entries = clipboard.map(|c| c.into_entries());
        for entry in entries.into_iter().flatten() {
            match entry {
                ClipboardEntry::Image(image) => return self.open(move || Ok(image.bytes), cx),
                ClipboardEntry::ExternalPaths(paths) => {
                    if let Some(path) = paths.paths().first() {
                        return self.open_path(path.clone(), cx);
                    }
                }
                _ => {}
            }
        }
        self.say(
            t(
                "No hay ninguna imagen copiada",
                "There is no image in the clipboard",
            ),
            cx,
        );
    }

    pub(crate) fn copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_text();
        cx.notify();
        let Some(document) = self.document.clone() else {
            return;
        };
        let Some(hwnd) = hwnd(window) else { return };
        let copied = document.image().clone();
        let exported = cx.background_spawn(async move {
            let image = export::flatten(&document);
            anyhow::Ok((export::encode_png(image.clone())?, image))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = match exported.await {
                Ok((png, image)) => nibshot_win::clipboard::copy_image(hwnd, &png, &image),
                Err(e) => Err(e),
            };
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(()) if this.closes_after_copying(&copied) => {
                    this.hide(window, cx);
                    window.remove_window();
                }
                Ok(()) => this.say(t("Imagen copiada", "Image copied"), cx),
                Err(e) => this.say(tr!("No se pudo copiar: {e:#}", "Couldn't copy: {e:#}"), cx),
            });
        })
        .detach();
    }

    /// Sin bandeja no habría cómo volver a abrirla. Tampoco se cierra si mientras tanto
    /// llegó otra imagen o se empezó a hacer algo.
    fn closes_after_copying(&self, copied: &Arc<RgbaImage>) -> bool {
        let same = |document: &Document| Arc::ptr_eq(document.image(), copied);
        self.settings.close_on_copy
            && self.agent.is_some()
            && self.document.as_ref().is_some_and(same)
            && self.action.is_none()
            && self.typing.is_none()
            && !self.settings_open
    }

    /// Copia lo que se lee en la imagen tal como se exportaría: lo tapado no se lee.
    pub(crate) fn copy_text(&mut self, cx: &mut Context<Self>) {
        self.commit_text();
        let Some(document) = self.document.clone() else {
            return;
        };
        self.say(t("Leyendo el texto…", "Reading the text…"), cx);
        let text =
            cx.background_spawn(async move { nibshot_win::ocr::read(&export::flatten(&document)) });
        cx.spawn(async move |this, cx| {
            let text = text.await;
            let _ = this.update(cx, |this, cx| match text {
                Ok(text) if text.is_empty() => this.say(
                    t(
                        "No encontré texto en la imagen",
                        "No text found in the image",
                    ),
                    cx,
                ),
                Ok(text) => {
                    let message = match text.lines().count() {
                        1 => t("Texto copiado: 1 línea", "Text copied: 1 line").to_string(),
                        n => tr!("Texto copiado: {n} líneas", "Text copied: {n} lines"),
                    };
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    this.say(message, cx);
                }
                Err(e) => this.say(
                    tr!(
                        "No se pudo leer el texto: {e:#}",
                        "Couldn't read the text: {e:#}"
                    ),
                    cx,
                ),
            });
        })
        .detach();
    }

    pub(crate) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.recording {
            cx.stop_propagation();
            return;
        }
        let modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if self.typing_key(key, modifiers, cx) {
            // Que la tecla no se escriba además como letra.
            cx.stop_propagation();
            return;
        }
        if !modifiers.control && !modifiers.alt && !modifiers.platform {
            if self.buffer().is_none() {
                self.plain_key(key, modifiers.shift, cx);
            }
            return;
        }
        // AltGr llega como Ctrl+Alt: no es un atajo.
        if !modifiers.control || modifiers.alt {
            return;
        }
        match (key, modifiers.shift) {
            ("v", false) => self.paste(cx),
            ("c", false) => self.copy(window, cx),
            ("c", true) => self.copy_text(cx),
            ("o", false) => self.choose_file(cx),
            ("s", false) => self.save(cx),
            ("z", false) => self.undo(cx),
            ("y", false) | ("z", true) => self.redo(cx),
            _ => {}
        }
    }

    /// Deshace un solo paso: primero lo que esté abierto o a medias, luego la herramienta
    /// y al final la selección.
    fn escape(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.menu.is_some() || self.settings_open || self.action.is_some() {
            self.menu = None;
            self.action = None;
            self.close_settings(cx);
            return;
        }
        let mode = self.mode();
        if mode == Mode::Select {
            self.selected = None;
            return;
        }
        let group = self.settings.drawing.group;
        self.choose_group(SELECT_GROUP, cx);
        if let Mode::Draw(_) = mode {
            self.resume = Some(group);
            // Lo último dibujado queda listo para moverlo o borrarlo.
            let count = self.document.as_ref().map_or(0, |d| d.annotations().len());
            self.selected = count.checked_sub(1);
        }
    }

    fn plain_key(&mut self, key: &str, shift: bool, cx: &mut Context<Self>) {
        let step = if shift { 10.0 } else { 1.0 };
        match key {
            "delete" | "backspace" => self.delete_selected(cx),
            "escape" => self.escape(cx),
            "left" => self.nudge(-step, 0.0, cx),
            "right" => self.nudge(step, 0.0, cx),
            "up" => self.nudge(0.0, -step, cx),
            "down" => self.nudge(0.0, step, cx),
            _ => {
                // Las teclas 1 a 8 eligen herramienta.
                let number = key.parse::<usize>().unwrap_or(0);
                if (1..=GROUPS.len()).contains(&number) {
                    self.choose_group(number - 1, cx);
                    self.menu = None;
                }
            }
        }
    }

    pub(crate) fn press_canvas(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        cx.notify();
        self.menu = None;
        let Some(at) = self.canvas.to_image(event.position) else {
            return;
        };
        if let Some(typing) = &mut self.typing {
            if typing
                .annotation
                .hit(at, self.canvas.length(TOLERANCE), true)
            {
                typing.place_caret(at);
                return;
            }
            self.commit_text();
        }
        let Some(document) = &self.document else {
            return;
        };
        let hit = document.hit(at, self.canvas.length(TOLERANCE));
        let inside = self.canvas.contains(event.position);
        let is_text =
            |index: usize| matches!(document.annotations()[index].shape, Shape::Text { .. });

        match self.mode() {
            Mode::Select => {
                if let Some((index, annotation)) = self.selection() {
                    let near = self.canvas.length(GRAB);
                    let handles = annotation.handles();
                    if let Some(handle) = handles.iter().position(|h| h.distance(at) <= near) {
                        self.start_edit(index, Grab::Handle(handle));
                        return;
                    }
                }
                match hit {
                    Some(index) if event.click_count == 2 && is_text(index) => {
                        self.selected = None;
                        self.edit_text(index, at);
                    }
                    Some(index) => {
                        self.selected = Some(index);
                        self.start_edit(index, Grab::Move(at));
                    }
                    None => self.selected = None,
                }
            }
            Mode::Crop if inside => self.action = Some(Action::Crop { from: at, to: at }),
            Mode::Draw(Tool::Text(_)) if hit.is_some_and(is_text) => {
                if let Some(index) = hit {
                    self.edit_text(index, at);
                }
            }
            Mode::Draw(tool) if inside => {
                let mut annotation =
                    Annotation::start(tool, at, self.color(), self.drawing_width());
                if let Shape::Text { border, .. } = &mut annotation.shape {
                    *border = self.settings.drawing.border();
                }
                if let Tool::Text(_) = tool {
                    self.typing = Some(TextEdit::new(annotation));
                } else {
                    self.action = Some(Action::Draw(annotation));
                }
            }
            _ => {}
        }
    }

    fn start_edit(&mut self, index: usize, grab: Grab) {
        if let Some(document) = &self.document {
            let original = document.annotations()[index].clone();
            self.action = Some(Action::Edit {
                index,
                current: original.clone(),
                original,
                grab,
            });
        }
    }

    fn edit_text(&mut self, index: usize, at: Point) {
        if let Some(document) = &self.document {
            let mut typing = TextEdit::existing(index, document.annotations()[index].clone());
            typing.place_caret(at);
            self.typing = Some(typing);
        }
    }

    pub(crate) fn press_tab(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        self.commit_text();
        cx.notify();
        let Some(document) = self.document.clone() else {
            return self.say(
                t(
                    "Primero pega o abre una imagen",
                    "Paste or open an image first",
                ),
                cx,
            );
        };
        let name = self.full_name();
        let format = self.settings.format();
        let file = cx.background_spawn(async move {
            let image = export::flatten(&document);
            let thumbnail = thumbnail(&image);
            let path = nibshot_win::temp::write(&name, &export::encode(image, format)?)?;
            Ok(ExportedFile { path, thumbnail })
        });
        self.tab_press = Some(TabPress {
            start: event.position,
            file,
        });
    }

    pub(crate) fn mouse_moved(
        &mut self,
        event: &MouseMoveEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        if let Some(press) = &self.tab_press {
            let moved = event.position - press.start;
            if f32::from(moved.x).hypot(f32::from(moved.y)) >= DRAG_THRESHOLD
                && let Some(press) = self.tab_press.take()
            {
                self.drag_out(press.file, window, cx);
            }
            return;
        }
        let Some(at) = self.canvas.to_image(event.position) else {
            return;
        };
        match &mut self.action {
            Some(Action::Draw(draft)) => draft.extend(at),
            Some(Action::Crop { to, .. }) => *to = at,
            Some(Action::Edit {
                original,
                current,
                grab,
                ..
            }) => match grab {
                Grab::Move(start) => {
                    *current = original.clone();
                    current.translate(at.x - start.x, at.y - start.y);
                }
                Grab::Handle(handle) => *current = original.with_handle_at(*handle, at),
            },
            None => return,
        }
        cx.notify();
    }

    pub(crate) fn mouse_released(&mut self, cx: &mut Context<Self>) {
        self.tab_press = None;
        let (Some(action), Some(document)) = (self.action.take(), &mut self.document) else {
            return;
        };
        match action {
            Action::Draw(draft) if draft.is_meaningful() => document.add(draft),
            Action::Edit { index, current, .. } => document.replace(index, current),
            Action::Crop { from, to } => {
                document.crop(from, to);
            }
            Action::Draw(_) => {}
        }
        cx.notify();
    }

    fn drag_out(
        &mut self,
        file: Task<Result<ExportedFile>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(hwnd) = hwnd(window) else { return };
        cx.spawn(async move |this, cx| {
            let file = file.await;
            if file.is_ok() && !nibshot_win::drag::left_button_is_down() {
                return;
            }
            let _ = this.update(cx, |this, _| this.dragging_out = true);
            // Fuera de `update`: el arrastre procesa mensajes y la ventana debe poder atenderlos.
            let result = file
                .and_then(|file| nibshot_win::drag::drag_file(hwnd, &file.path, &file.thumbnail));
            let _ = this.update(cx, |this, cx| {
                this.dragging_out = false;
                match result {
                    Ok(true) => this.say(t("Archivo entregado", "File delivered"), cx),
                    Ok(false) => {}
                    Err(e) => this.say(
                        tr!("No se pudo arrastrar: {e:#}", "Couldn't drag: {e:#}"),
                        cx,
                    ),
                }
            });
        })
        .detach();
    }

    pub(crate) fn files_dropped(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        if self.dragging_out {
            return;
        }
        if let Some(path) = paths.paths().first() {
            self.open_path(path.clone(), cx);
        }
    }
}

/// Decide formato y nombre final según lo escrito en la ventana de guardar.
fn destination(path: PathBuf, settings: &Settings) -> (PathBuf, Format) {
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    match extension.to_ascii_lowercase().as_str() {
        "png" => return (path, Format::Png),
        "jpg" | "jpeg" => return (path, Format::Jpg(settings.jpg_quality)),
        _ => {}
    }
    // Windows no preguntó por este nombre completo: no pisar un archivo que ya exista.
    let format = settings.format();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let named =
        |suffix: &str| path.with_file_name(format!("{name}{suffix}.{}", format.extension()));
    let free = std::iter::once(String::new())
        .chain((2..).map(|i| format!(" ({i})")))
        .map(|suffix| named(&suffix))
        .find(|path| !path.exists());
    (free.unwrap_or_else(|| named("")), format)
}

pub(crate) fn hwnd(window: &Window) -> Option<isize> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

fn thumbnail(image: &RgbaImage) -> RgbaImage {
    let (w, h) = image.dimensions();
    let scale = (220.0 / w as f32).min(160.0 / h as f32).min(1.0);
    let side = |v: u32| ((v as f32 * scale).round() as u32).max(1);
    resize(image, (side(w), side(h)))
}

fn logo() -> Option<Arc<RenderImage>> {
    let image = image::load_from_memory(include_bytes!("../assets/icono.png")).ok()?;
    Some(to_gpui(resize(&image.into_rgba8(), (48, 48))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logo_can_be_read() {
        assert!(logo().is_some());
    }

    #[test]
    fn extension_decides_the_format_and_nothing_is_overwritten() {
        let folder = std::env::temp_dir().join(format!("nibshot-destino-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let settings = Settings::default();
        let to = |name: &str| destination(folder.join(name), &settings);

        assert_eq!(to("a.JPG"), (folder.join("a.JPG"), Format::Jpg(92)));
        assert_eq!(to("v1.2"), (folder.join("v1.2.png"), Format::Png));
        std::fs::write(folder.join("a.png"), "x").unwrap();
        assert_eq!(to("a").0, folder.join("a (2).png"));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
