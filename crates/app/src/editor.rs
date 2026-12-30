use nibshot_win::lang::t;
use nibshot_win::tr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use gpui::{
    ClipboardEntry, ClipboardItem, Context, ExternalPaths, FocusHandle, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, PathPromptOptions, Pixels, RenderImage, ScrollEvent,
    SharedString, Task, Window, WindowBounds, prelude::*, px,
};
use image::RgbaImage;
use nibshot_core::export::Format;
use nibshot_core::{
    Annotation, ArrowStyle, Border, Color, Document, HideStyle, Point, Shape, StampKind, TextStyle,
    Tool, Words, document, export, load, privacy,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use nibshot_win::agent::{Agent, Recording};

use crate::buffer::Buffer;
use crate::canvas::{Canvas, resize, to_gpui};
use crate::copies::Kept;
use crate::keys::{Command, Shortcut};
use crate::settings::{BORDERS, Settings};
use crate::typing::TextEdit;
use crate::video::Video;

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
    &[
        Mode::Draw(Tool::Counter),
        Mode::Draw(Tool::Stamp(StampKind::Check)),
        Mode::Draw(Tool::Stamp(StampKind::Cross)),
        Mode::Draw(Tool::Stamp(StampKind::Question)),
        Mode::Draw(Tool::Stamp(StampKind::Warning)),
        Mode::Draw(Tool::Stamp(StampKind::Star)),
        Mode::Draw(Tool::Stamp(StampKind::Heart)),
    ],
    &[
        Mode::Draw(Tool::Hide(HideStyle::Pixelate)),
        Mode::Draw(Tool::Hide(HideStyle::Blur)),
        Mode::Draw(Tool::Hide(HideStyle::Solid)),
        Mode::Draw(Tool::Erase),
    ],
    &[Mode::Crop],
];

pub const SELECT_GROUP: usize = 0;
pub const ARROW_GROUP: usize = 1;
pub const TEXT_GROUP: usize = 2;
pub const HIDE_GROUP: usize = 6;
pub const CROP_GROUP: usize = 7;

/// Radio, en pantalla, para agarrar un punto de ajuste.
const GRAB: f32 = 10.0;
/// Holgura, en pantalla, para acertar a una anotación.
const TOLERANCE: f32 = 5.0;
/// Lo que avanza la vista con cada línea de la rueda o cada flecha del teclado.
const LINE: f32 = 40.0;
pub(crate) const ZOOM_STEP: f32 = 1.25;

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
    /// Mover la barra de desplazamiento.
    Scroll,
    /// Mover la imagen ampliada: el punto agarrado sigue al ratón.
    Pan(Point),
    /// Elegir palabras del texto leído.
    Read {
        from: Point,
    },
}

/// El contorno del borrador que se marca clic a clic. Se cierra solo.
pub(crate) struct Polygon {
    pub(crate) points: Vec<Point>,
    /// Dónde está el ratón: ahí iría el punto siguiente.
    pub(crate) mouse: Point,
}

impl Polygon {
    fn can_close(&self) -> bool {
        self.points.len() > 2
    }
}

pub enum Grab {
    Move(Point),
    Handle(usize),
}

/// El texto encontrado en la imagen, mientras se elige qué copiar.
pub(crate) struct Reading {
    pub(crate) words: Words,
    /// Posiciones en `words`.
    pub(crate) chosen: Vec<usize>,
    /// El recuadro que se arrastra, si no se empezó sobre una palabra.
    pub(crate) area: Option<(Point, Point)>,
    /// Se elige qué tapar, no qué copiar.
    pub(crate) hiding: Option<Hiding>,
}

#[derive(Clone, Copy, PartialEq)]
enum Purpose {
    Copy,
    CopyAll,
    Hide,
}

pub(crate) struct Hiding {
    /// Los datos encontrados: cada uno se quita o se pone entero.
    pub(crate) found: Vec<Vec<usize>>,
    /// Lo elegido antes de empezar a arrastrar.
    before: Vec<usize>,
}

impl Hiding {
    fn new(found: Vec<Vec<usize>>) -> Self {
        let before = found.concat();
        Self { found, before }
    }

    fn all(&self) -> Vec<usize> {
        self.found.concat()
    }

    fn toggle(&self, word: usize, chosen: &mut Vec<usize>) {
        let group = self.found.iter().find(|group| group.contains(&word));
        let group = group.map_or(vec![word], Vec::clone);
        if chosen.contains(&word) {
            chosen.retain(|i| !group.contains(i));
        } else {
            *chosen = together(chosen, &group);
        }
    }
}

/// Las posiciones de las dos listas, en orden y sin repetir.
fn together(a: &[usize], b: &[usize]) -> Vec<usize> {
    let mut all = [a, b].concat();
    all.sort_unstable();
    all.dedup();
    all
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
    /// La copia que se guarda sola. `None` si no es una captura, sino algo abierto o pegado.
    pub(crate) kept: Option<Kept>,
    /// Se está escribiendo una copia: hay que esperarla antes de salir.
    pub(crate) copying: Option<Task<()>>,
    pub(crate) window_closed: bool,
    /// Lo último fue un video: entonces no hay `document`.
    pub(crate) video: Option<Video>,
    pub(crate) canvas: Canvas,
    pub(crate) action: Option<Action>,
    pub(crate) selected: Option<usize>,
    pub(crate) typing: Option<TextEdit>,
    pub(crate) reading: Option<Reading>,
    /// Se está buscando el texto, y para qué.
    finding_text: Option<Purpose>,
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
    pub(crate) polygon: Option<Polygon>,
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
    /// Si Windows aceptó el atajo global de cada `Kind`.
    pub(crate) hotkeys_work: [bool; 3],
    /// Se están viendo los atajos, dentro de las preferencias.
    pub(crate) keys_open: bool,
    /// La acción de la que se esperan las teclas nuevas.
    pub(crate) recording: Option<Command>,
    pub(crate) autostart: bool,
    /// Dónde estaba la ventana al cerrarla.
    pub(crate) placement: Option<WindowBounds>,
}

/// Lo que se tenía entre manos: una imagen o un video.
struct Image {
    document: Option<Document>,
    video: Option<Video>,
    kept: Option<Kept>,
    file_name: String,
}

impl Image {
    /// Si se perdería algo al soltarla: lo dibujado, o un video que no se llegó a usar.
    fn is_worth_keeping(&self) -> bool {
        self.video.as_ref().is_some_and(|video| !video.delivered)
            || self.document.as_ref().is_some_and(Document::is_edited)
    }
}

impl Editor {
    pub fn new(file: Option<PathBuf>, agent: Option<Agent>, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let mut editor = Self {
            focus,
            document: None,
            kept: None,
            copying: None,
            window_closed: true,
            video: None,
            canvas: Canvas::default(),
            action: None,
            selected: None,
            typing: None,
            reading: None,
            finding_text: None,
            resume: None,
            menu: None,
            settings: Settings::load(),
            settings_open: false,
            file_name: nibshot_win::default_file_name(),
            naming: None,
            polygon: None,
            tab_press: None,
            dragging_out: false,
            message: None,
            message_timer: None,
            logo: logo(),
            previous: None,
            next: None,
            agent,
            hotkeys_work: [true; 3],
            keys_open: false,
            recording: None,
            autostart: false,
            placement: None,
        };
        nibshot_win::agent::set_aids(editor.settings.aids);
        editor.apply_tray_icon(cx);
        editor.apply_hotkeys(cx);
        if let Some(path) = file {
            editor.open_path(path, cx);
        }
        editor
    }

    /// La ventana es de quita y pon: el editor sigue vivo sin ella.
    pub(crate) fn attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.window_closed = false;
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
        self.reading = None;
        self.selected = None;
        self.menu = None;
        self.message = None;
        self.tab_press = None;
        for image in [&mut self.previous, &mut self.next] {
            image.take_if(|image| !image.is_worth_keeping());
        }
        self.document.take_if(|document| !document.is_edited());
        self.forget_delivered();
    }

    /// El video a la vista y los que se recuperan con Deshacer y Rehacer.
    pub(crate) fn videos(&mut self) -> impl Iterator<Item = &mut Video> {
        let others = [&mut self.previous, &mut self.next].into_iter().flatten();
        let others = others.filter_map(|image| image.video.as_mut());
        self.video.iter_mut().chain(others)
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
        if self.polygon.is_some() {
            return self.remove_corner(cx);
        }
        self.commit_text();
        self.reading = None;
        self.selected = None;
        match &mut self.document {
            Some(document) if document.can_undo() => document.undo(),
            _ => {
                if let Some(image) = self.previous.take() {
                    self.next = self.swap_image(image, cx);
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn redo(&mut self, cx: &mut Context<Self>) {
        self.commit_text();
        self.reading = None;
        self.selected = None;
        match &mut self.document {
            Some(document) if document.can_redo() => document.redo(),
            _ => {
                if let Some(image) = self.next.take() {
                    self.previous = self.swap_image(image, cx);
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn can_undo(&self) -> bool {
        self.polygon.is_some()
            || self.previous.is_some()
            || self.document.as_ref().is_some_and(Document::can_undo)
    }

    pub(crate) fn can_redo(&self) -> bool {
        self.next.is_some() || self.document.as_ref().is_some_and(Document::can_redo)
    }

    /// Pone otra imagen y devuelve la que había.
    fn swap_image(&mut self, image: Image, cx: &mut Context<Self>) -> Option<Image> {
        self.keep_copy(cx);
        self.action = None;
        self.selected = None;
        self.typing = None;
        self.polygon = None;
        self.reading = None;
        self.naming = None;
        let file_name = std::mem::replace(&mut self.file_name, image.file_name);
        let document = std::mem::replace(&mut self.document, image.document);
        let video = std::mem::replace(&mut self.video, image.video);
        let kept = std::mem::replace(&mut self.kept, image.kept);
        (document.is_some() || video.is_some()).then_some(Image {
            document,
            video,
            kept,
            file_name,
        })
    }

    pub(crate) fn set_image(&mut self, image: RgbaImage, cx: &mut Context<Self>) {
        self.commit_text();
        self.commit_name();
        self.previous = self.swap_image(
            Image {
                document: Some(Document::new(image)),
                video: None,
                kept: None,
                file_name: nibshot_win::default_file_name(),
            },
            cx,
        );
        self.next = None;
        // En una imagen nueva no hay nada que seleccionar.
        if let Some(group) = self.resume.take() {
            self.settings.drawing.group = group;
        }
        cx.notify();
    }

    /// Una imagen de la pantalla: a diferencia de las demás, no existe en ningún otro sitio.
    pub(crate) fn set_capture(&mut self, image: RgbaImage, cx: &mut Context<Self>) {
        self.set_image(image, cx);
        self.kept = Some(Kept::default());
    }

    pub(crate) fn set_video(&mut self, recording: Recording, cx: &mut Context<Self>) {
        self.commit_text();
        self.commit_name();
        self.menu = None;
        self.previous = self.swap_image(
            Image {
                document: None,
                video: Some(Video::new(recording)),
                kept: Some(Kept::default()),
                file_name: nibshot_win::default_video_name(),
            },
            cx,
        );
        self.next = None;
        cx.notify();
    }

    pub(crate) fn remove_crop(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        self.reading = None;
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
        self.reading = None;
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
        if self.mode() == Mode::Draw(Tool::Erase) {
            self.say(
                t(
                    "Arrastra un recuadro, o marca un polígono con clics",
                    "Drag a box, or click to mark a polygon",
                ),
                cx,
            );
        }
        self.save_settings(cx);
    }

    /// La última variante usada de un grupo, sin desplegar nada.
    fn choose_last(&mut self, group: usize, cx: &mut Context<Self>) {
        self.choose_group(group, cx);
        self.menu = None;
    }

    /// Elige una herramienta por su atajo, sin desplegar nada.
    fn choose_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        let place = GROUPS.iter().enumerate().find_map(|(group, modes)| {
            let variant = modes.iter().position(|m| *m == mode)?;
            Some((group, variant))
        });
        if let Some((group, variant)) = place {
            self.choose_group(group, cx);
            self.choose_variant(group, variant, cx);
        }
    }

    pub(crate) fn save_settings(&mut self, cx: &mut Context<Self>) {
        // Esc pasa a Seleccionar solo por ahora: la próxima vez se empieza con la herramienta.
        let mut settings = self.settings.clone();
        settings.drawing.group = self.resume.unwrap_or(settings.drawing.group);
        if let Err(e) = settings.save() {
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

    pub(crate) fn full_name(&self) -> String {
        if self.video.is_some() {
            return format!("{}.mp4", self.file_name);
        }
        format!("{}.{}", self.file_name, self.settings.format().extension())
    }

    /// Pregunta dónde guardar. Escribir otra extensión (.png, .jpg) cambia el formato.
    pub(crate) fn save(&mut self, cx: &mut Context<Self>) {
        self.finish_pending(cx);
        self.commit_name();
        cx.notify();
        let video = self.video.as_ref().map(|video| video.path.clone());
        let document = self.document.clone();
        if document.is_none() && video.is_none() {
            return self.say(
                t(
                    "Primero pega o abre una imagen",
                    "Paste or open an image first",
                ),
                cx,
            );
        }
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
            let (path, format) = match &video {
                Some(_) => (with_video_extension(path), settings.format()),
                None => destination(path, &settings),
            };
            let target = path.clone();
            let source = video.clone();
            let saved = cx
                .background_spawn(async move {
                    if let Some(video) = video {
                        std::fs::copy(video, &target)?;
                    } else if let Some(document) = document {
                        let bytes = export::encode(export::flatten(&document), format)?;
                        std::fs::write(&target, bytes)?;
                    }
                    anyhow::Ok(())
                })
                .await;
            let _ = this.update(cx, |this, cx| match saved {
                Ok(()) => {
                    if let Some(source) = source {
                        this.video_delivered(&source);
                    }
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    this.say(tr!("Se guardó como {name}", "Saved as {name}"), cx);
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
        } else {
            Color::hex(self.settings.drawing.color_of(self.mode()))
        }
    }

    /// Cambia la herramienta y también lo que esté seleccionado o escribiéndose.
    pub(crate) fn choose_color(&mut self, color: Color, cx: &mut Context<Self>) {
        // El color de lo seleccionado se recuerda para su herramienta, no para las demás.
        let mode = match self.selection().map(|(_, annotation)| &annotation.shape) {
            Some(Shape::Marker { .. }) => Mode::Draw(Tool::Marker),
            Some(Shape::Stamp { kind, .. }) => Mode::Draw(Tool::Stamp(*kind)),
            _ => self.mode(),
        };
        *self.settings.drawing.color_for(mode) = color.to_hex();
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
        // Solo con los puntos ya puestos: lo que se ve borrado es lo que quedará borrado.
        if let Some(polygon) = self.polygon.as_ref().filter(|p| p.can_close()) {
            list.push(self.erasing(polygon.points.clone()));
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

    /// Antes de que la imagen salga de aquí. Lo marcado para ocultar se ve ya tapado:
    /// no puede salir al descubierto por no haber pulsado el botón.
    pub(crate) fn finish_pending(&mut self, cx: &mut Context<Self>) {
        self.commit_text();
        self.hide_chosen(cx);
    }

    fn erasing(&self, points: Vec<Point>) -> Annotation {
        let at = points.first().copied().unwrap_or_default();
        let mut annotation = Annotation::start(Tool::Erase, at, self.color(), self.drawing_width());
        annotation.shape = Shape::Erase { points };
        annotation
    }

    /// Cierra el contorno del borrador. Con menos de tres puntos no hay nada que borrar.
    fn close_polygon(&mut self) {
        if let Some(polygon) = self.polygon.take() {
            let annotation = self.erasing(polygon.points);
            if let Some(document) = &mut self.document
                && annotation.is_meaningful()
            {
                document.add(annotation);
            }
        }
    }

    /// Quita el último punto marcado.
    fn remove_corner(&mut self, cx: &mut Context<Self>) {
        self.polygon.take_if(|polygon| {
            polygon.points.pop();
            polygon.points.is_empty()
        });
        cx.notify();
    }

    fn press_polygon(&mut self, at: Point, clicks: usize) {
        let near = self.canvas.length(GRAB);
        let Some(polygon) = &mut self.polygon else {
            return;
        };
        polygon.mouse = at;
        let at_start = polygon.points[0].distance(at) <= near;
        if polygon.can_close() && (at_start || clicks > 1) {
            self.close_polygon();
        } else if clicks == 1 && !at_start {
            polygon.points.push(at);
        }
    }

    /// Da por terminado lo que se estaba escribiendo o marcando con el borrador.
    pub(crate) fn commit_text(&mut self) {
        self.close_polygon();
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
        // Escribiendo, lo seleccionado es el propio texto.
        if self.buffer().is_some() {
            return;
        }
        if self.polygon.is_some() {
            return self.remove_corner(cx);
        }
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
        self.finish_pending(cx);
        self.commit_name();
        self.keep_copy(cx);
        cx.notify();
        if self.video.is_some() {
            return self.copy_video(window, cx);
        }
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
        self.settings.close_on_copy && self.document.as_ref().is_some_and(same) && self.is_idle()
    }

    fn is_idle(&self) -> bool {
        self.agent.is_some()
            && self.action.is_none()
            && self.typing.is_none()
            && !self.settings_open
    }

    /// Busca el texto de la imagen y deja elegir qué copiar. La segunda vez lo copia todo.
    pub(crate) fn read_text(&mut self, cx: &mut Context<Self>) {
        match &mut self.reading {
            // Se estaba eligiendo qué ocultar: pasar a elegir qué copiar.
            Some(reading) if reading.hiding.is_some() => {
                reading.hiding = None;
                reading.chosen.clear();
                self.action = None;
                cx.notify();
            }
            Some(reading) => {
                let text = reading.words.all_text();
                self.reading = None;
                self.action = None;
                self.put_text(text, cx);
            }
            None if self.finding_text == Some(Purpose::Copy) => {
                self.finding_text = Some(Purpose::CopyAll);
            }
            None => self.find_text(Purpose::Copy, cx),
        }
    }

    /// Busca datos privados y propone taparlos.
    pub(crate) fn find_private(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        self.reading = None;
        self.find_text(Purpose::Hide, cx);
    }

    /// Lee la imagen tal como se exportaría: lo tapado no se lee.
    fn find_text(&mut self, purpose: Purpose, cx: &mut Context<Self>) {
        // Si ya se estaba leyendo, basta con cambiar para qué.
        if self.finding_text.replace(purpose).is_some() {
            return cx.notify();
        }
        self.commit_text();
        let Some(document) = self.document.clone() else {
            self.finding_text = None;
            return;
        };
        self.message = None;
        cx.notify();
        let image = document.clone();
        let words =
            cx.background_spawn(async move { nibshot_win::ocr::read(&export::flatten(&image)) });
        cx.spawn(async move |this, cx| {
            let words = words.await;
            let _ = this.update(cx, |this, cx| {
                let purpose = this.finding_text.take().unwrap_or(Purpose::Copy);
                match words {
                    // Mientras leía cambió lo que se ve: las palabras ya no estarían ahí.
                    Ok(_) if !this.shows(&document) => {
                        this.message = None;
                        cx.notify();
                    }
                    Ok(words) if words.is_empty() => this.say(
                        t(
                            "No encontré texto en la imagen",
                            "No text found in the image",
                        ),
                        cx,
                    ),
                    Ok(words) if purpose == Purpose::CopyAll => this.put_text(words.all_text(), cx),
                    Ok(words) => this.start_reading(words, purpose, cx),
                    Err(e) => this.say(
                        tr!(
                            "No se pudo leer el texto: {e:#}",
                            "Couldn't read the text: {e:#}"
                        ),
                        cx,
                    ),
                }
            });
        })
        .detach();
    }

    pub(crate) fn is_reading_image(&self) -> bool {
        self.finding_text.is_some()
    }

    fn shows(&self, document: &Document) -> bool {
        self.action.is_none()
            && self.typing.is_none()
            && self
                .document
                .as_ref()
                .is_some_and(|d| d.shows_the_same(document))
    }

    fn start_reading(&mut self, mut words: Words, purpose: Purpose, cx: &mut Context<Self>) {
        // Se leyó solo lo recortado; aquí todo va en píxeles de la imagen original.
        let frame = self.document.as_ref().map(Document::frame);
        let (x, y) = frame.map_or((0.0, 0.0), |f| (f.x as f32, f.y as f32));
        for word in &mut words.0 {
            for p in [&mut word.from, &mut word.to] {
                *p = Point::new(p.x + x, p.y + y);
            }
        }
        let hiding = (purpose == Purpose::Hide).then(|| Hiding::new(privacy::find(&words)));
        self.reading = Some(Reading {
            words,
            chosen: hiding.as_ref().map_or_else(Vec::new, Hiding::all),
            area: None,
            hiding,
        });
        self.menu = None;
        self.selected = None;
        self.message = None;
        cx.notify();
    }

    fn put_text(&mut self, text: String, cx: &mut Context<Self>) {
        let short = !text.contains('\n') && text.chars().count() <= 40;
        let message = if short {
            tr!("Copiado: {text}", "Copied: {text}")
        } else {
            let (lines, words) = (text.lines().count(), text.split_whitespace().count());
            match lines {
                1 => tr!(
                    "Texto copiado: {words} palabras",
                    "Text copied: {words} words"
                ),
                _ => tr!(
                    "Texto copiado: {lines} líneas",
                    "Text copied: {lines} lines"
                ),
            }
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.say(message, cx);
    }

    /// Tapa lo marcado y sale de la revisión.
    pub(crate) fn hide_chosen(&mut self, cx: &mut Context<Self>) {
        self.reading.take_if(|reading| reading.hiding.is_none());
        let (Some(reading), Some(document)) = (self.reading.take(), &mut self.document) else {
            return;
        };
        self.action = None;
        let width = document.default_width();
        let covers: Vec<_> = reading
            .words
            .covers(&reading.chosen)
            .into_iter()
            .map(|(from, to)| {
                // Un color liso: de lo pixelado siempre se puede adivinar algo.
                let tool = Tool::Hide(HideStyle::Solid);
                let mut cover = Annotation::start(tool, from, Color::INK, width);
                cover.extend(to);
                cover
            })
            .collect();
        let message = match covers.len() {
            0 => t("No se ocultó nada", "Nothing was hidden").to_string(),
            1 => t("1 zona oculta", "1 area hidden").to_string(),
            n => tr!("{n} zonas ocultas", "{n} areas hidden"),
        };
        document.add_all(covers);
        self.say(message, cx);
    }

    pub(crate) fn cancel_reading(&mut self, cx: &mut Context<Self>) {
        self.reading = None;
        self.action = None;
        cx.notify();
    }

    /// Copia las palabras elegidas. Devuelve falso si no hay ninguna.
    fn copy_chosen(&mut self, cx: &mut Context<Self>) -> bool {
        let text = match &self.reading {
            Some(reading) if reading.hiding.is_none() && !reading.chosen.is_empty() => {
                match reading.chosen[..] {
                    [one] => reading.words.single(one).to_string(),
                    _ => reading.words.text(&reading.chosen),
                }
            }
            _ => return false,
        };
        self.put_text(text, cx);
        true
    }

    /// Un clic en el texto leído: dos eligen la palabra y tres, su línea.
    fn press_text(&mut self, at: Point, clicks: usize, cx: &mut Context<Self>) {
        let margin = self.canvas.length(TOLERANCE);
        let Some(reading) = &mut self.reading else {
            return;
        };
        let word = reading.words.at(at, margin);
        if let Some(hiding) = &mut reading.hiding {
            if let Some(word) = word {
                hiding.toggle(word, &mut reading.chosen);
            }
            hiding.before = reading.chosen.clone();
            self.action = Some(Action::Read { from: at });
            return;
        }
        reading.chosen = match word {
            Some(word) if clicks == 2 => vec![word],
            Some(word) if clicks > 2 => reading.words.line_of(word),
            _ => Vec::new(),
        };
        if !self.copy_chosen(cx) {
            self.action = Some(Action::Read { from: at });
        }
    }

    pub(crate) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(command) = self.recording {
            cx.stop_propagation();
            return self.record_key(command, &event.keystroke, cx);
        }
        let modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if self.typing_key(key, modifiers, cx) {
            // Que la tecla no se escriba además como letra.
            cx.stop_propagation();
            return;
        }
        // Escribiendo, las letras son texto, y AltGr (que llega como Ctrl+Alt) también.
        let writing = self.buffer().is_some();
        if modifiers.platform || writing && (!modifiers.control || modifiers.alt) {
            return;
        }
        let pressed = Shortcut::pressed(&event.keystroke);
        if let Some(command) = self.settings.command_for(&pressed) {
            self.run(command, window, cx);
        } else if !modifiers.control && !modifiers.alt {
            self.plain_key(key, modifiers.shift, cx);
        } else if key == "z" && modifiers.control && modifiers.shift {
            self.redo(cx);
        }
    }

    fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            Command::Capture(kind) => self.capture_screen(kind, cx),
            Command::Tool(mode) => self.choose_mode(mode, cx),
            Command::Arrow => self.choose_last(ARROW_GROUP, cx),
            Command::Text => self.choose_last(TEXT_GROUP, cx),
            Command::Open => self.choose_file(cx),
            Command::Paste => self.paste(cx),
            Command::Save => self.save(cx),
            // Con palabras elegidas, copiar es copiar esas palabras.
            Command::Copy if self.copy_chosen(cx) => {}
            Command::Copy => self.copy(window, cx),
            Command::Undo => self.undo(cx),
            Command::Redo => self.redo(cx),
            Command::Delete => self.delete_selected(cx),
            Command::ReadText => self.read_text(cx),
            Command::FindPrivate => self.find_private(cx),
            Command::ZoomIn => self.zoom(|c| c.zoom_at(ZOOM_STEP, None), cx),
            Command::ZoomOut => self.zoom(|c| c.zoom_at(1.0 / ZOOM_STEP, None), cx),
            Command::RealSize => self.zoom(|c| c.zoom_to_fit(false), cx),
            Command::Fit => self.zoom(|c| c.zoom_to_fit(true), cx),
        }
    }

    /// Deshace un solo paso: primero lo que esté abierto o a medias, luego la herramienta
    /// y al final la selección.
    fn escape(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.polygon.take().is_some() {
            return;
        }
        if self.menu.is_some() || self.settings_open || self.action.is_some() {
            self.menu = None;
            self.action = None;
            if let Some(reading) = &mut self.reading {
                reading.area = None;
                match &reading.hiding {
                    Some(hiding) => reading.chosen = hiding.before.clone(),
                    None => reading.chosen.clear(),
                }
            }
            self.close_settings(cx);
            return;
        }
        if self.reading.take().is_some() {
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
            self.save_settings(cx);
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
            "enter" if self.polygon.is_some() => {
                self.close_polygon();
                cx.notify();
            }
            "enter" => self.hide_chosen(cx),
            "left" => self.nudge(-step, 0.0, cx),
            "right" => self.nudge(step, 0.0, cx),
            "up" if self.selected.is_none() => self.scroll_view(|c| c.scroll(0.0, -LINE), cx),
            "down" if self.selected.is_none() => self.scroll_view(|c| c.scroll(0.0, LINE), cx),
            "up" => self.nudge(0.0, -step, cx),
            "down" => self.nudge(0.0, step, cx),
            "pageup" => self.scroll_view(|c| c.page(-1.0), cx),
            "pagedown" => self.scroll_view(|c| c.page(1.0), cx),
            "home" => self.scroll_view(|c| c.page(-1e4), cx),
            "end" => self.scroll_view(|c| c.page(1e4), cx),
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

    fn scroll_view(&mut self, change: impl FnOnce(&mut Canvas) -> bool, cx: &mut Context<Self>) {
        if change(&mut self.canvas) {
            cx.notify();
        }
    }

    pub(crate) fn zoom(&mut self, change: impl FnOnce(&mut Canvas), cx: &mut Context<Self>) {
        change(&mut self.canvas);
        cx.notify();
    }

    /// Rueda: mueve la vista. Con Ctrl acerca o aleja y con Mayús va de lado.
    pub(crate) fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(LINE));
        let (dx, dy) = (-f32::from(delta.x), -f32::from(delta.y));
        if event.modifiers.control {
            // Tres líneas son un paso de una rueda normal.
            let factor = ZOOM_STEP.powf(-dy / (LINE * 3.0));
            self.zoom(|c| c.zoom_at(factor, Some(event.position)), cx);
        } else if event.modifiers.shift && dx == 0.0 {
            self.scroll_view(|c| c.scroll(dy, 0.0), cx);
        } else {
            self.scroll_view(|c| c.scroll(dx, dy), cx);
        }
    }

    pub(crate) fn press_canvas(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        cx.notify();
        self.menu = None;
        if self
            .canvas
            .bar()
            .is_some_and(|(track, _)| track.contains(&event.position))
        {
            self.canvas.drag_bar(event.position.y);
            self.action = Some(Action::Scroll);
            return;
        }
        let Some(at) = self.canvas.to_image(event.position) else {
            return;
        };
        if self.reading.is_some() {
            return self.press_text(at, event.click_count, cx);
        }
        if self.polygon.is_some() {
            return self.press_polygon(at, event.click_count);
        }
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
                    None => {
                        self.selected = None;
                        self.action = Some(Action::Pan(at));
                    }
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

    /// El botón central mueve la imagen con cualquier herramienta.
    pub(crate) fn press_middle(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if self.action.is_none()
            && let Some(at) = self.canvas.to_image(event.position)
        {
            self.action = Some(Action::Pan(at));
            cx.notify();
        }
    }

    pub(crate) fn release_middle(&mut self, cx: &mut Context<Self>) {
        if self.is_panning() {
            self.action = None;
            cx.notify();
        }
    }

    pub(crate) fn is_panning(&self) -> bool {
        matches!(self.action, Some(Action::Pan(_)))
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
        self.finish_pending(cx);
        cx.notify();
        let name = self.full_name();
        if let Some(video) = &self.video {
            let (path, thumbnail) = (video.path.clone(), video.thumbnail.clone());
            let file = cx.background_spawn(async move {
                let path = nibshot_win::temp::renamed(&path, &name)?;
                Ok(ExportedFile { path, thumbnail })
            });
            self.tab_press = Some(TabPress {
                start: event.position,
                file,
            });
            return;
        }
        let Some(document) = self.document.clone() else {
            return self.say(
                t(
                    "Primero pega o abre una imagen",
                    "Paste or open an image first",
                ),
                cx,
            );
        };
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
        if let Some(at) = self.canvas.to_image(event.position)
            && let Some(polygon) = &mut self.polygon
        {
            polygon.mouse = at;
            cx.notify();
        }
        match event.pressed_button {
            Some(MouseButton::Left) => {}
            Some(MouseButton::Middle) if self.is_panning() => {}
            _ => return,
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
            Some(Action::Scroll) => self.canvas.drag_bar(event.position.y),
            Some(Action::Pan(held)) => self.canvas.hold(*held, event.position),
            Some(Action::Draw(draft)) => draft.extend(at),
            Some(Action::Read { from }) => {
                let far = from.distance(at) >= self.canvas.length(DRAG_THRESHOLD);
                let margin = self.canvas.length(TOLERANCE);
                if let Some(reading) = &mut self.reading {
                    let new = if far {
                        reading.words.between(*from, at, margin)
                    } else {
                        Vec::new()
                    };
                    reading.chosen = match &reading.hiding {
                        Some(hiding) => together(&hiding.before, &new),
                        None => new,
                    };
                    let from_gap = reading.words.at(*from, margin).is_none();
                    reading.area = (far && from_gap).then_some((*from, at));
                }
            }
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
        let click = self.canvas.length(TOLERANCE);
        let (Some(action), Some(document)) = (self.action.take(), &mut self.document) else {
            return;
        };
        match action {
            // Un clic sin arrastrar empieza un polígono.
            Action::Draw(Annotation {
                shape: Shape::Erase { points },
                ..
            }) if points[0].distance(points[2]) < click => {
                // El aviso de la herramienta deja sitio a la ayuda para cerrarlo.
                self.message = None;
                self.polygon = Some(Polygon {
                    points: vec![points[0]],
                    mouse: points[2],
                });
            }
            Action::Draw(draft) if draft.is_meaningful() => document.add(draft),
            Action::Edit { index, current, .. } => document.replace(index, current),
            Action::Crop { from, to } => {
                document.crop(from, to);
            }
            Action::Read { .. } => {
                if let Some(reading) = &mut self.reading {
                    reading.area = None;
                }
                self.copy_chosen(cx);
            }
            Action::Draw(_) | Action::Scroll | Action::Pan(_) => {}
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
        let video = self.video.as_ref().map(|video| video.path.clone());
        let image = self.document.as_ref().map(|d| d.image().clone());
        let hides = self.settings.hide_on_drag;
        cx.spawn_in(window, async move |this, cx| {
            let file = file.await;
            if file.is_ok() && !nibshot_win::drag::left_button_is_down() {
                return;
            }
            let _ = this.update(cx, |this, _| this.dragging_out = true);
            // Apartada, deja ver dónde soltar. Sigue existiendo: el arrastre es suyo.
            if hides && file.is_ok() {
                nibshot_win::window::cloak(hwnd, true);
            }
            // Fuera de `update`: el arrastre procesa mensajes y la ventana debe poder atenderlos.
            let result = file
                .and_then(|file| nibshot_win::drag::drag_file(hwnd, &file.path, &file.thumbnail));
            let delivered = matches!(result, Ok(true));
            let closes = this.update(cx, |this, cx| {
                this.dragging_out = false;
                // Mientras tanto pudo llegar otra captura: esa no se cierra.
                let same = match (&this.video, &this.document) {
                    (Some(now), _) => video.as_ref() == Some(&now.path),
                    (None, Some(now)) => image.is_some_and(|i| Arc::ptr_eq(now.image(), &i)),
                    (None, None) => false,
                };
                match result {
                    Ok(true) => {
                        if let Some(video) = &video {
                            this.video_delivered(video);
                        }
                        if hides && same && this.is_idle() {
                            return true;
                        }
                        this.keep_copy(cx);
                        this.say(t("Archivo entregado", "File delivered"), cx)
                    }
                    Ok(false) => {}
                    Err(e) => this.say(
                        tr!("No se pudo arrastrar: {e:#}", "Couldn't drag: {e:#}"),
                        cx,
                    ),
                }
                false
            });
            if matches!(closes, Ok(true)) {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.hide(window, cx);
                    window.remove_window();
                });
            } else if hides && delivered {
                // Sin quitarle el sitio a la app que recibió el archivo.
                nibshot_win::window::cloak(hwnd, false);
            } else if hides {
                nibshot_win::window::show(hwnd);
            }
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

/// Un video siempre es MP4, se escriba lo que se escriba.
fn with_video_extension(path: PathBuf) -> PathBuf {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
    {
        return path;
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".mp4");
    path.with_file_name(name)
}

pub(crate) fn hwnd(window: &Window) -> Option<isize> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

pub(crate) fn thumbnail(image: &RgbaImage) -> RgbaImage {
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
    fn a_video_is_kept_only_until_it_is_used() {
        let mut image = Image {
            document: None,
            video: Some(Video::new(Recording {
                path: "no-existe.mp4".into(),
                poster: RgbaImage::new(40, 30),
                length: Duration::from_secs(2),
                hit_limit: false,
            })),
            kept: None,
            file_name: String::new(),
        };
        assert!(image.is_worth_keeping());
        image.video.as_mut().unwrap().delivered = true;
        assert!(!image.is_worth_keeping());
    }

    #[test]
    fn found_data_is_toggled_whole() {
        let hiding = Hiding::new(vec![vec![2, 3, 4], vec![8]]);
        let mut chosen = hiding.all();
        hiding.toggle(3, &mut chosen);
        assert_eq!(chosen, [8]);
        hiding.toggle(6, &mut chosen);
        hiding.toggle(2, &mut chosen);
        assert_eq!(chosen, [2, 3, 4, 6, 8]);
        hiding.toggle(6, &mut chosen);
        assert_eq!(chosen, [2, 3, 4, 8]);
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
