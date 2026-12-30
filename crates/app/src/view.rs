//! Aspecto de la ventana. Lo que hace cada cosa está en `editor`.

use nibshot_win::agent::Kind;
use nibshot_win::lang::t;
use nibshot_win::tr;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyView, App, BorderStyle, Bounds, BoxShadow, Context, CursorStyle,
    DispatchPhase, Div, ElementInputHandler, ExternalPaths, FontWeight, IntoElement, MouseButton,
    MouseMoveEvent, MouseUpEvent, ObjectFit, PathBuilder, Pixels, Render, SharedString, Stateful,
    Window, WindowControlArea, canvas, div, ease_out_quint, fill, img, outline, point, prelude::*,
    px, rgba, size, svg,
};
use nibshot_core::{ArrowStyle, Color, HideStyle, Point, Shape, StampKind, TextStyle, Tool};

use crate::APP_NAME;
use crate::canvas::{Canvas, Picture};
use crate::editor::{
    ARROW_GROUP, Action, CROP_GROUP, Editor, GROUPS, HIDE_GROUP, Mode, TEXT_GROUP, WIDTHS,
    ZOOM_STEP,
};
use crate::keys::{self, Command};
use crate::settings::{BORDERS, QUALITIES};
use crate::theme::*;

fn group_name(group: usize) -> &'static str {
    match group {
        0 => t("Seleccionar", "Select"),
        1 => t("Flecha", "Arrow"),
        2 => t("Texto", "Text"),
        3 => t("Formas", "Shapes"),
        4 => t("Dibujo", "Drawing"),
        5 => t("Contador y sellos", "Counter and stamps"),
        6 => t("Ocultar", "Hide"),
        _ => t("Recortar", "Crop"),
    }
}

fn mode_info(mode: Mode) -> (&'static str, &'static str) {
    match mode {
        Mode::Select => ("seleccionar", t("Seleccionar", "Select")),
        Mode::Crop => ("recortar", t("Recortar", "Crop")),
        Mode::Draw(tool) => match tool {
            Tool::Arrow(ArrowStyle::Classic) => ("flecha", t("Clásica", "Classic")),
            Tool::Arrow(ArrowStyle::Thin) => ("flecha-fina", t("Fina", "Thin")),
            Tool::Arrow(ArrowStyle::Double) => ("flecha-doble", t("Doble punta", "Double-headed")),
            Tool::Arrow(ArrowStyle::Curved) => ("flecha-curva", t("Curva", "Curved")),
            Tool::Text(TextStyle::Outline) => ("texto-contorno", t("Con contorno", "Outlined")),
            Tool::Text(TextStyle::Boxed) => ("texto-fondo", t("Con fondo", "With background")),
            Tool::Text(TextStyle::Plain) => ("texto", t("Simple", "Plain")),
            Tool::Rect => ("recuadro", t("Recuadro", "Rectangle")),
            Tool::Ellipse => ("elipse", t("Elipse", "Ellipse")),
            Tool::Cloud => ("nube", t("Nube", "Cloud")),
            Tool::Line => ("linea", t("Línea", "Line")),
            Tool::FilledRect => ("recuadro-relleno", t("Relleno", "Filled")),
            Tool::Pencil => ("lapiz", t("Mano alzada", "Freehand")),
            Tool::Marker => ("marcador", t("Resaltador", "Highlighter")),
            Tool::Counter => ("contador", t("Contador", "Counter")),
            Tool::Stamp(StampKind::Check) => ("sello-visto", t("Correcto", "Check")),
            Tool::Stamp(StampKind::Cross) => ("sello-cruz", t("Incorrecto", "Cross")),
            Tool::Stamp(StampKind::Question) => ("sello-duda", t("Duda", "Question")),
            Tool::Stamp(StampKind::Warning) => ("sello-aviso", t("Atención", "Attention")),
            Tool::Stamp(StampKind::Star) => ("sello-estrella", t("Estrella", "Star")),
            Tool::Stamp(StampKind::Heart) => ("sello-corazon", t("Corazón", "Heart")),
            Tool::Hide(HideStyle::Pixelate) => ("pixelado", t("Pixelar", "Pixelate")),
            Tool::Hide(HideStyle::Blur) => ("desenfoque", t("Desenfocar", "Blur")),
            Tool::Hide(HideStyle::Solid) => ("tapado", t("Tapar del todo", "Solid cover")),
            Tool::Erase => ("borrador", t("Borrador inteligente", "Smart eraser")),
        },
    }
}

/// El nombre de una acción en la lista de atajos.
pub(crate) fn command_name(command: Command) -> String {
    match command {
        Command::Capture(Kind::Image) => t("Capturar pantalla", "Capture screen"),
        Command::Capture(Kind::Scroll) => t("Capturar con desplazamiento", "Scrolling capture"),
        Command::Capture(Kind::Video) => t("Grabar video", "Record video"),
        Command::Tool(mode) => {
            let (_, name) = mode_info(mode);
            return match mode {
                Mode::Draw(Tool::Arrow(_)) => {
                    format!("{}: {}", t("Flecha", "Arrow"), name.to_lowercase())
                }
                Mode::Draw(Tool::Text(_)) => {
                    format!("{}: {}", t("Texto", "Text"), name.to_lowercase())
                }
                Mode::Draw(Tool::Stamp(_)) => {
                    format!("{}: {}", t("Sello", "Stamp"), name.to_lowercase())
                }
                Mode::Draw(Tool::FilledRect) => t("Recuadro relleno", "Filled rectangle").into(),
                _ => name.into(),
            };
        }
        Command::Arrow => t("Flecha: última usada", "Arrow: last used"),
        Command::Text => t("Texto: último estilo usado", "Text: last style used"),
        Command::Open => t("Abrir imagen", "Open image"),
        Command::Paste => t("Pegar", "Paste"),
        Command::Save => t("Guardar", "Save"),
        Command::Copy => t("Copiar el resultado", "Copy the result"),
        Command::Undo => t("Deshacer", "Undo"),
        Command::Redo => t("Rehacer", "Redo"),
        Command::Delete => t("Borrar lo seleccionado", "Delete the selection"),
        Command::ReadText => t("Copiar texto de la imagen", "Copy text from the image"),
        Command::FindPrivate => t("Buscar datos privados", "Find private data"),
        Command::ZoomIn => t("Acercar", "Zoom in"),
        Command::ZoomOut => t("Alejar", "Zoom out"),
        Command::RealSize => t("Tamaño real", "Actual size"),
        Command::Fit => t("Ver entera", "Fit in the window"),
    }
    .into()
}

fn color_name(color: Color) -> &'static str {
    match color {
        Color::CORAL => t("Rojo", "Red"),
        Color::AMBER => t("Amarillo", "Yellow"),
        Color::GREEN => t("Verde", "Green"),
        Color::BLUE => t("Azul", "Blue"),
        Color::INK => t("Negro", "Black"),
        _ => t("Blanco", "White"),
    }
}

fn icon(name: &'static str, side: f32, color: u32) -> impl IntoElement {
    svg()
        .path(name)
        .size(px(side))
        .flex_none()
        .text_color(rgba(color))
}

fn shadow(y: f32, blur: f32, alpha: u32) -> BoxShadow {
    BoxShadow::new(px(0.), px(y), rgba(0x1F232B00 | alpha).into()).blur_radius(px(blur))
}

struct Tip {
    label: SharedString,
    shortcut: SharedString,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().pl_2().pt_2().child(
            div()
                .flex()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(rgba(INK))
                .shadow(vec![shadow(3., 10., 0x40)])
                .text_xs()
                .text_color(rgba(ON_INK))
                .child(self.label.clone())
                .when(!self.shortcut.is_empty(), |d| {
                    d.child(div().opacity(0.6).child(self.shortcut.clone()))
                }),
        )
    }
}

fn tip(
    label: impl Into<SharedString>,
    shortcut: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let (label, shortcut) = (label.into(), shortcut.into());
    move |_, cx| {
        let (label, shortcut) = (label.clone(), shortcut.clone());
        cx.new(|_| Tip { label, shortcut }).into()
    }
}

/// Botón cuadrado con icono; apagado no responde.
fn icon_button(name: &'static str, enabled: bool) -> Stateful<Div> {
    div()
        .id(name)
        .size(px(32.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .when(enabled, |d| {
            d.hover(|s| s.bg(rgba(HOVER)))
                .active(|s| s.bg(rgba(PRESSED)))
        })
        .child(icon(name, 18., if enabled { TEXT } else { TEXT_OFF }))
}

fn separator() -> Div {
    div().w(px(32.)).h(px(1.)).my_2().bg(rgba(LINE))
}

fn vertical_line() -> Div {
    div().w(px(1.)).h(px(18.)).mx_2().bg(rgba(LINE))
}

/// Hueco de la barra de título del que se arrastra la ventana.
fn drag_space() -> Div {
    div()
        .window_control_area(WindowControlArea::Drag)
        .flex_1()
        .h_full()
}

/// Muestra de color redonda, con un aro si es la elegida.
fn swatch(id: &'static str, color: Color, selected: bool, side: f32) -> Stateful<Div> {
    div()
        .id((id, color.to_hex() as usize))
        .size(px(side))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_2()
        .border_color(rgba(if selected { INK } else { 0 }))
        .when(!selected, |d| d.hover(|s| s.border_color(rgba(PRESSED))))
        .child(
            div()
                .size(px(side - 8.))
                .rounded_full()
                .bg(rgba(color.to_hex() << 8 | 0xFF))
                .border_1()
                .border_color(rgba(0x1F232B2E)),
        )
        .tooltip(tip(color_name(color), ""))
}

fn switch(on: bool) -> Div {
    div()
        .w(px(36.))
        .h(px(20.))
        .flex_none()
        .p(px(3.))
        .flex()
        .rounded_full()
        .bg(rgba(if on { ACCENT } else { 0x1F232B40 }))
        .when(on, |d| d.justify_end())
        .child(div().size(px(14.)).rounded_full().bg(rgba(RAISED)))
}

fn key_cap(label: impl Into<SharedString>) -> Div {
    div()
        .px_2()
        .py(px(3.))
        .rounded_md()
        .bg(rgba(RAISED))
        .border_1()
        .border_color(rgba(LINE))
        .shadow(vec![shadow(1., 2., 0x1A)])
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .child(label.into())
}

impl Editor {
    fn can_record(&self) -> bool {
        self.agent.is_some() && nibshot_win::video::available()
    }

    fn title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_image = self.document.is_some();
        let ready = is_image || self.video.is_some();
        let copy_tip = if self.settings.close_on_copy {
            t("Copiar y cerrar", "Copy and close")
        } else {
            t("Copiar el resultado", "Copy the result")
        };
        let (can_undo, can_redo) = (self.can_undo(), self.can_redo());
        let copying = self.reading.is_some() && !self.is_hiding();
        let keys = |command| self.settings.keys_label(command);
        // Con una captura ya empezada, estas letras también sirven.
        let capture_keys = |kind: Kind, letter: &'static str| {
            let works = self.hotkeys_work[kind as usize];
            let label = keys(Command::Capture(kind));
            if works && !label.is_empty() {
                return label;
            }
            letter.into()
        };

        div()
            .h(px(46.))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .bg(rgba(CHROME))
            .border_b_1()
            .border_color(rgba(LINE))
            .child(
                div()
                    .window_control_area(WindowControlArea::Drag)
                    .h_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .pl(px(18.))
                    .pr_4()
                    .children(self.logo.clone().map(|logo| img(logo).size(px(24.))))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(APP_NAME),
                    ),
            )
            .child(
                icon_button("capturar", self.agent.is_some())
                    .tooltip(tip(
                        t("Capturar pantalla", "Capture screen"),
                        capture_keys(Kind::Image, ""),
                    ))
                    .on_click(cx.listener(|this, _, _, cx| this.capture_screen(Kind::Image, cx))),
            )
            .child(
                icon_button("capturar-largo", self.agent.is_some())
                    .tooltip(tip(
                        t("Capturar con desplazamiento", "Scrolling capture"),
                        capture_keys(Kind::Scroll, t("D al capturar", "D while capturing")),
                    ))
                    .on_click(cx.listener(|this, _, _, cx| this.capture_screen(Kind::Scroll, cx))),
            )
            .child(
                icon_button("grabar", self.can_record())
                    .tooltip(tip(
                        t("Grabar video sin sonido", "Record video without sound"),
                        capture_keys(Kind::Video, t("V al capturar", "V while capturing")),
                    ))
                    .when(self.can_record(), |d| {
                        d.on_click(cx.listener(|this, _, _, cx| {
                            this.capture_screen(Kind::Video, cx);
                        }))
                    }),
            )
            .child(
                icon_button("abrir", true)
                    .tooltip(tip(t("Abrir imagen", "Open image"), keys(Command::Open)))
                    .on_click(cx.listener(|this, _, _, cx| this.choose_file(cx))),
            )
            .child(
                icon_button("guardar", ready)
                    .tooltip(tip(t("Guardar", "Save"), keys(Command::Save)))
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            )
            .child(vertical_line())
            .child(
                icon_button("deshacer", can_undo)
                    .tooltip(tip(t("Deshacer", "Undo"), keys(Command::Undo)))
                    .on_click(cx.listener(|this, _, _, cx| this.undo(cx))),
            )
            .child(
                icon_button("rehacer", can_redo)
                    .tooltip(tip(t("Rehacer", "Redo"), keys(Command::Redo)))
                    .on_click(cx.listener(|this, _, _, cx| this.redo(cx))),
            )
            .child(drag_space())
            .children(self.text_bar(cx))
            .child(drag_space())
            .child(
                icon_button("leer-texto", is_image)
                    .when(copying, |d| d.bg(rgba(PRESSED)))
                    .tooltip(tip(
                        if copying {
                            t("Copiar todo el texto", "Copy all the text")
                        } else {
                            t("Copiar texto de la imagen", "Copy text from the image")
                        },
                        keys(Command::ReadText),
                    ))
                    .on_click(cx.listener(|this, _, _, cx| this.read_text(cx))),
            )
            .child(
                icon_button("ajustes", true)
                    .mr_2()
                    .tooltip(tip(t("Preferencias", "Preferences"), ""))
                    .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx))),
            )
            .child(
                div()
                    .id("copiar")
                    .h(px(32.))
                    .px_3()
                    .mr_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded_md()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .bg(rgba(if ready { INK } else { HOVER }))
                    .text_color(rgba(if ready { ON_INK } else { TEXT_OFF }))
                    .when(ready, |d| d.hover(|s| s.bg(rgba(INK_HOVER))))
                    .child(icon("copiar", 16., if ready { ON_INK } else { TEXT_OFF }))
                    .child(t("Copiar", "Copy"))
                    .tooltip(tip(copy_tip, keys(Command::Copy)))
                    .on_click(cx.listener(|this, _, window, cx| this.copy(window, cx))),
            )
            .child(window_button(
                "minimizar",
                "\u{E921}",
                WindowControlArea::Min,
            ))
            .child(window_button(
                "maximizar",
                if window.is_maximized() {
                    "\u{E923}"
                } else {
                    "\u{E922}"
                },
                WindowControlArea::Max,
            ))
            .child(window_button(
                "cerrar",
                "\u{E8BB}",
                WindowControlArea::Close,
            ))
    }

    /// Estilo y borde del texto. Solo aparece cuando se está usando un texto.
    fn text_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        self.document.as_ref()?;
        let (style, color, border) = self.text_look()?;
        let styles = GROUPS[TEXT_GROUP].iter().enumerate().map(|(i, mode)| {
            let (name, label) = mode_info(*mode);
            let selected = *mode == Mode::Draw(Tool::Text(style));
            icon_button(name, true)
                .when(selected, |d| d.bg(rgba(PRESSED)))
                .tooltip(tip(label, ""))
                .on_click(cx.listener(move |this, _, _, cx| this.choose_text_style(i, cx)))
        });
        let bar = div()
            .flex()
            .items_center()
            .gap(px(1.))
            .children(styles.collect::<Vec<_>>());
        if style == TextStyle::Plain {
            return Some(bar);
        }

        let current = border.color_for(color);
        let colors = Color::PALETTE.map(|color| {
            swatch("borde", color, color == current, 24.)
                .on_click(cx.listener(move |this, _, _, cx| this.choose_border_color(color, cx)))
        });
        let widths = BORDERS.iter().enumerate().map(|(i, width)| {
            // Una «o» cuyo contorno muestra el grosor del borde.
            div()
                .id(("grosor-borde", i))
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .hover(|s| s.bg(rgba(HOVER)))
                .when(border.width == *width, |d| d.bg(rgba(PRESSED)))
                .child(
                    div()
                        .size(px(15.))
                        .rounded_full()
                        .bg(rgba(TEXT))
                        .p(px([1.5, 3., 5.][i]))
                        .child(div().size_full().rounded_full().bg(rgba(CHROME))),
                )
                .tooltip(tip(
                    [
                        t("Borde fino", "Thin outline"),
                        t("Borde medio", "Medium outline"),
                        t("Borde grueso", "Thick outline"),
                    ][i],
                    "",
                ))
                .on_click(cx.listener(move |this, _, _, cx| this.choose_border_width(i, cx)))
        });
        Some(
            bar.child(vertical_line())
                .child(
                    div()
                        .mr_1()
                        .text_xs()
                        .text_color(rgba(TEXT_DIM))
                        .child(t("Borde", "Outline")),
                )
                .children(colors)
                .child(div().w(px(6.)))
                .children(widths.collect::<Vec<_>>()),
        )
    }

    fn preferences(&self, cx: &mut Context<Self>) -> Div {
        let settings = &self.settings;
        let section = |label: &'static str| {
            div()
                .mt_3()
                .mb(px(6.))
                .text_xs()
                .text_color(rgba(TEXT_DIM))
                .child(label)
        };
        let segments = || {
            div()
                .p(px(3.))
                .flex()
                .gap(px(2.))
                .rounded_lg()
                .bg(rgba(HOVER))
        };
        let segment = |id: &'static str, i: usize, label: &'static str, selected: bool| {
            div()
                .id((id, i))
                .flex_1()
                .h(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .map(|d| {
                    if selected {
                        d.bg(rgba(RAISED))
                            .font_weight(FontWeight::SEMIBOLD)
                            .shadow(vec![shadow(1., 3., 0x26)])
                    } else {
                        d.hover(|s| s.bg(rgba(HOVER)))
                    }
                })
                .child(label)
        };
        let formats = [(false, "PNG"), (true, "JPG")].map(|(jpg, label)| {
            segment("formato", jpg as usize, label, settings.jpg == jpg)
                .on_click(cx.listener(move |this, _, _, cx| this.set(|s| s.jpg = jpg, cx)))
        });
        let qualities = QUALITIES.map(|(quality, es, en)| {
            let label = t(es, en);
            let selected = settings.jpg_quality == quality;
            segment("calidad", quality as usize, label, selected).on_click(
                cx.listener(move |this, _, _, cx| this.set(|s| s.jpg_quality = quality, cx)),
            )
        });
        let remember = settings.remember;
        let row = |id: &'static str, title: &'static str, help: &'static str, on: bool| {
            div()
                .id(id)
                .py_1()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .child(title)
                        .child(div().text_xs().text_color(rgba(TEXT_DIM)).child(help)),
                )
                .child(switch(on))
        };
        let shortcuts = div()
            .id("atajos")
            .mt_3()
            .h(px(38.))
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .rounded_lg()
            .border_1()
            .border_color(rgba(LINE))
            .bg(rgba(RAISED))
            .hover(|s| s.border_color(rgba(ACCENT)))
            .child(t("Atajos de teclado", "Keyboard shortcuts"))
            .child(
                div()
                    .text_xs()
                    .text_color(rgba(TEXT_DIM))
                    .child(t("Ver y cambiar ›", "View and change ›")),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.keys_open = true;
                cx.notify();
            }));
        let folder = settings.copies_folder().unwrap_or_default();
        let small = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .flex_none()
                .px_2()
                .py(px(3.))
                .rounded_md()
                .bg(rgba(HOVER))
                .hover(|s| s.bg(rgba(PRESSED)))
                .child(label)
        };
        let copies = div()
            .mb_1()
            .flex()
            .items_center()
            .gap_1()
            .text_xs()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(folder.display().to_string()),
            )
            .child(
                small("abrir-copias", t("Abrir", "Open"))
                    .on_click(cx.listener(|this, _, _, cx| this.open_copies_folder(cx))),
            )
            .child(
                small("cambiar-copias", t("Cambiar", "Change"))
                    .on_click(cx.listener(|this, _, _, cx| this.choose_copies_folder(cx))),
            );
        let (background, close_on_copy) = (settings.background, settings.close_on_copy);
        let hide_on_drag = settings.hide_on_drag;

        div()
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t("Preferencias", "Preferences")),
            )
            .child(section(t(
                "Formato al arrastrar y guardar",
                "Format when dragging and saving",
            )))
            .child(segments().children(formats))
            .child(section(t("Calidad del JPG", "JPG quality")))
            .child(
                segments()
                    .when(!settings.jpg, |d| d.opacity(0.5))
                    .children(qualities),
            )
            .child(shortcuts)
            .child(div().h(px(10.)))
            .child(
                row(
                    "ejes",
                    t("Ejes al capturar", "Crosshair when capturing"),
                    t(
                        "Tecla E al capturar. Rueda: lupa",
                        "E key while capturing. Wheel: magnifier",
                    ),
                    settings.aids.axes,
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_axes(cx))),
            )
            .child(
                row(
                    "copiar-cerrar",
                    t("Cerrar al copiar", "Close after copying"),
                    t(
                        "Con el atajo o el botón Copiar",
                        "With the shortcut or the Copy button",
                    ),
                    close_on_copy,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set(|s| s.close_on_copy = !close_on_copy, cx);
                })),
            )
            .child(
                row(
                    "arrastrar-ocultar",
                    t("Ocultar al arrastrar", "Hide while dragging"),
                    t(
                        "Vuelve si cancelas el arrastre",
                        "Comes back if you cancel the drag",
                    ),
                    hide_on_drag,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set(|s| s.hide_on_drag = !hide_on_drag, cx);
                })),
            )
            .child(
                row(
                    "copias",
                    t("Guardar una copia de todo", "Keep a copy of everything"),
                    t(
                        "Cada captura y video, ya terminados",
                        "Every capture and video, once finished",
                    ),
                    settings.keep_copies,
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_copies(cx))),
            )
            .when(settings.keep_copies, |d| d.child(copies))
            .child(
                row(
                    "recordar",
                    t("Recordar cómo dibujo", "Remember how I draw"),
                    t(
                        "Herramienta, colores, grosor y borde",
                        "Tool, colors, thickness and outline",
                    ),
                    remember,
                )
                .on_click(
                    cx.listener(move |this, _, _, cx| this.set(|s| s.remember = !remember, cx)),
                ),
            )
            .child(
                row(
                    "bandeja",
                    t(
                        "Seguir en la bandeja al cerrar",
                        "Keep in the tray when closed",
                    ),
                    t(
                        "Para que el atajo siga funcionando",
                        "So the shortcut keeps working",
                    ),
                    background,
                )
                .on_click(
                    cx.listener(move |this, _, _, cx| this.set(|s| s.background = !background, cx)),
                ),
            )
            .child(
                row(
                    "icono",
                    t("Icono en la bandeja", "Tray icon"),
                    t(
                        "Sin él, abre Nibshot desde Inicio",
                        "Without it, open Nibshot from Start",
                    ),
                    settings.tray_icon,
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_tray_icon(cx))),
            )
            .child(
                row(
                    "inicio",
                    t("Iniciar con Windows", "Start with Windows"),
                    t("Sin abrir la ventana", "Without opening the window"),
                    self.autostart,
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_autostart(cx))),
            )
            .child(div().h(px(1.)).my_2().bg(rgba(LINE)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgba(TEXT_DIM))
                            .child(t("Se guardan solas", "Saved automatically")),
                    )
                    .child(
                        div()
                            .id("restablecer")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .hover(|s| s.bg(rgba(HOVER)))
                            .child(t("Restablecer", "Reset"))
                            .on_click(cx.listener(|this, _, _, cx| this.reset_settings(cx))),
                    ),
            )
    }

    /// Todos los atajos; un clic en uno espera las teclas nuevas.
    fn keys_list(&self, cx: &mut Context<Self>) -> Div {
        let title = |label: &'static str| {
            div()
                .mt_3()
                .mb_1()
                .text_xs()
                .text_color(rgba(TEXT_DIM))
                .child(label)
        };
        let row = |command: Command| {
            let waiting = self.recording == Some(command);
            let keys = self.settings.keys_label(command);
            let works = match command {
                Command::Capture(kind) => self.hotkeys_work[kind as usize],
                _ => true,
            };
            let cap = if waiting {
                key_cap(t("Pulsa las teclas…", "Press the keys…")).border_color(rgba(ACCENT))
            } else if keys.is_empty() {
                div().px_2().text_color(rgba(TEXT_OFF)).child("—")
            } else {
                key_cap(keys)
            };
            div()
                .id(SharedString::from(command.id()))
                .h(px(32.))
                .px_2()
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .rounded_md()
                .hover(|s| s.bg(rgba(HOVER)))
                .child(command_name(command))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .when(!works && !waiting, |d| {
                            d.child(
                                div()
                                    .text_xs()
                                    .text_color(rgba(CLOSE))
                                    .child(t("Ocupado", "In use")),
                            )
                        })
                        .child(cap),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.record_keys(command, cx)))
        };
        let captures = keys::CAPTURES
            .into_iter()
            .filter(|c| *c != Command::Capture(Kind::Video) || self.can_record());
        // Los avisos de la ventana quedarían detrás del panel.
        let warned = self.message.is_some();
        let help = self.message.clone().unwrap_or_else(|| {
            if self.recording.is_some() {
                t(
                    "Retroceso: sin atajo · Esc: cancelar",
                    "Backspace: none · Esc: cancel",
                )
            } else {
                t("Haz clic en uno para cambiarlo", "Click one to change it")
            }
            .into()
        });
        let button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .px_2()
                .py_1()
                .rounded_md()
                .hover(|s| s.bg(rgba(HOVER)))
                .child(label)
        };
        div()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(button("volver", "‹").text_base().on_click(cx.listener(
                        |this, _, _, cx| {
                            this.keys_open = false;
                            this.recording = None;
                            cx.notify();
                        },
                    )))
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("Atajos de teclado", "Keyboard shortcuts")),
                    ),
            )
            .child(
                div()
                    .id("lista-atajos")
                    .h(px(500.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .child(title(t("Desde cualquier programa", "From any app")))
                    .children(captures.map(row).collect::<Vec<_>>())
                    .child(title(t("En el editor", "In the editor")))
                    .children(keys::ACTIONS.map(row))
                    .child(title(t(
                        "Herramientas (del 1 al 8, siempre)",
                        "Tools (1 to 8 always work)",
                    )))
                    .children(keys::tools().map(row).collect::<Vec<_>>()),
            )
            .child(div().h(px(1.)).my_2().bg(rgba(LINE)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .text_color(rgba(if warned { TEXT } else { TEXT_DIM }))
                            .child(help),
                    )
                    .child(
                        button("restablecer-atajos", t("Restablecer", "Reset"))
                            .on_click(cx.listener(|this, _, _, cx| this.reset_keys(cx))),
                    ),
            )
    }

    fn settings_panel(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let content = if self.keys_open {
            self.keys_list(cx)
        } else {
            self.preferences(cx)
        };
        // En una ventana baja, el panel se desplaza.
        let room = window.viewport_size().height - px(64.);
        let panel = content
            .id("preferencias")
            .max_h(room)
            .overflow_y_scroll()
            .absolute()
            .top(px(52.))
            .right(px(150.))
            .w(px(if self.keys_open { 380. } else { 310. }))
            .p_4()
            .rounded_xl()
            .bg(rgba(CHROME))
            .border_1()
            .border_color(rgba(LINE))
            .shadow(vec![shadow(1., 3., 0x20), shadow(12., 40., 0x4A)])
            .text_sm()
            .occlude();
        // Un clic en cualquier otro sitio solo cierra el panel.
        div()
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.close_settings(cx)),
            )
            .child(panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
    }

    /// Nombre editable y formato, en el pie.
    fn file_name_field(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let field = div()
            .id("nombre")
            .h(px(26.))
            .max_w(px(200.))
            .px_2()
            .flex()
            .items_center()
            .rounded_md()
            .border_1()
            .whitespace_nowrap()
            .overflow_hidden()
            .cursor(CursorStyle::IBeam);
        let field = if let Some(naming) = &self.naming {
            let (before, after) = naming.text().split_at(naming.caret());
            let (before, after) = (before.to_string(), after.to_string());
            field
                .min_w(px(120.))
                .bg(rgba(RAISED))
                .border_color(rgba(ACCENT))
                .text_color(rgba(TEXT))
                .map(|d| {
                    if naming.is_all_selected() {
                        d.child(div().bg(rgba(0xFFB93870)).child(before))
                    } else {
                        d.child(before)
                            .child(div().flex_none().w(px(1.)).h(px(15.)).bg(rgba(TEXT)))
                            .child(after)
                    }
                })
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.commit_name();
                    cx.notify();
                }))
        } else {
            field
                .border_color(rgba(0))
                .hover(|s| s.bg(rgba(HOVER)))
                .child(div().truncate().child(self.file_name.clone()))
                .tooltip(tip(t("Cambiar el nombre", "Rename"), ""))
                .on_click(cx.listener(|this, _, _, cx| this.start_naming(cx)))
        };
        let jpg = self.settings.jpg;
        let row = div().flex().items_center().gap_1().child(field);
        if self.video.is_some() {
            return row.child(
                div()
                    .px_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgba(TEXT))
                    .child("MP4"),
            );
        }
        row.child(
            div()
                .id("extension")
                .h(px(24.))
                .px_2()
                .flex()
                .items_center()
                .rounded_md()
                .bg(rgba(HOVER))
                .hover(|s| s.bg(rgba(PRESSED)))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgba(TEXT))
                .child(if jpg { "JPG" } else { "PNG" })
                .tooltip(tip(
                    if jpg {
                        t("Cambiar a PNG", "Switch to PNG")
                    } else {
                        t("Cambiar a JPG", "Switch to JPG")
                    },
                    "",
                ))
                .on_click(cx.listener(move |this, _, _, cx| this.set(|s| s.jpg = !jpg, cx))),
        )
    }

    fn side_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tools = GROUPS.into_iter().enumerate().map(|(i, modes)| {
            let (name, _) = mode_info(modes[self.settings.drawing.variants[i]]);
            let selected = self.settings.drawing.group == i;
            let color = if selected { ON_ACCENT } else { TEXT };
            div()
                .id(("grupo", i))
                .relative()
                .size(px(40.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_lg()
                .map(|d| {
                    if selected {
                        d.bg(rgba(ACCENT)).shadow(vec![shadow(1., 3., 0x30)])
                    } else {
                        d.hover(|s| s.bg(rgba(HOVER)))
                    }
                })
                .child(icon(name, 21., color))
                .when(modes.len() > 1, |d| {
                    d.child(
                        div()
                            .absolute()
                            .right(px(3.))
                            .bottom(px(3.))
                            .opacity(0.55)
                            .child(icon("variantes", 8., color)),
                    )
                })
                .when(self.menu.is_none(), |d| {
                    let mode = modes[self.settings.drawing.variants[i]];
                    let command = match i {
                        ARROW_GROUP => Command::Arrow,
                        TEXT_GROUP => Command::Text,
                        _ => Command::Tool(mode),
                    };
                    let own = self.settings.keys_label(command);
                    let number = i + 1;
                    let key = match own.as_str() {
                        "" => number.to_string(),
                        own => tr!("{own} o {number}", "{own} or {number}"),
                    };
                    d.tooltip(tip(group_name(i), key))
                })
                .on_click(cx.listener(move |this, _, _, cx| this.choose_group(i, cx)))
        });

        let current = self.color();
        let colors = Color::PALETTE.map(|color| {
            swatch("color", color, color == current, 26.)
                .on_click(cx.listener(move |this, _, _, cx| this.choose_color(color, cx)))
        });

        let widths = (0..WIDTHS.len()).map(|i| {
            let selected = self.settings.drawing.width == i;
            div()
                .id(("grosor", i))
                .w(px(40.))
                .h(px(22.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .when(selected, |d| d.bg(rgba(PRESSED)))
                .when(!selected, |d| d.hover(|s| s.bg(rgba(HOVER))))
                .child(
                    div()
                        .w(px(24.))
                        .h(px([2., 5., 9.][i]))
                        .rounded_full()
                        .bg(rgba(if selected { INK } else { TEXT_DIM })),
                )
                .tooltip(tip(
                    [
                        t("Fino", "Thin"),
                        t("Medio", "Medium"),
                        t("Grueso", "Thick"),
                    ][i],
                    "",
                ))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.choose_width(i, cx);
                }))
        });

        div()
            .w(px(68.))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .py_3()
            .bg(rgba(CHROME))
            .border_r_1()
            .border_color(rgba(LINE))
            .child(div().flex().flex_col().gap_1().children(tools))
            .child(separator())
            .child(
                div()
                    .w(px(54.))
                    .flex()
                    .flex_wrap()
                    .gap(px(2.))
                    .children(colors),
            )
            .child(separator())
            .child(div().flex().flex_col().gap(px(2.)).children(widths))
    }

    fn is_hiding(&self) -> bool {
        self.reading.as_ref().is_some_and(|r| r.hiding.is_some())
    }

    /// Lo encontrado al buscar datos privados, para revisarlo antes de taparlo.
    fn hiding_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let reading = self.reading.as_ref()?;
        let title = match reading.hiding.as_ref()?.found.len() {
            0 => t("No reconocí datos privados", "No private data recognized").to_string(),
            1 => t("Encontré 1 posible dato", "Found 1 possible item").to_string(),
            n => tr!("Encontré {n} posibles datos", "Found {n} possible items"),
        };
        let ready = !reading.chosen.is_empty();
        let button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .h(px(30.))
                .px_3()
                .flex()
                .flex_none()
                .items_center()
                .rounded_md()
                .child(label)
        };
        let bar = div()
            .occlude()
            .pl_4()
            .pr_2()
            .py_2()
            .flex()
            .items_center()
            .gap_2()
            .rounded_lg()
            .bg(rgba(INK))
            .shadow(vec![shadow(6., 20., 0x50)])
            .text_sm()
            .text_color(rgba(ON_INK))
            .child(
                div()
                    .mr_2()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().text_xs().opacity(0.75).child(t(
                        "Clic en una palabra para ponerla o quitarla. Lo que no está en amarillo no lo pude leer",
                        "Click a word to add or remove it. Anything not in yellow could not be read",
                    ))),
            )
            .child(
                button("no-ocultar", t("Cancelar", "Cancel"))
                    .hover(|s| s.bg(rgba(INK_HOVER)))
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_reading(cx))),
            )
            .child(
                button("ocultar", t("Ocultar", "Hide"))
                    .font_weight(FontWeight::SEMIBOLD)
                    .bg(rgba(ACCENT))
                    .text_color(rgba(ON_ACCENT))
                    .map(|d| {
                        if ready {
                            d.hover(|s| s.bg(rgba(ACCENT_HOVER)))
                                .on_click(cx.listener(|this, _, _, cx| this.hide_chosen(cx)))
                        } else {
                            d.opacity(0.4)
                        }
                    }),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        Some(
            div()
                .absolute()
                .top_4()
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(bar),
        )
    }

    /// Variantes del grupo desplegado, junto a su botón.
    fn menu_panel(&self, group: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let row =
            |id: usize, name: &'static str, label: &'static str, selected: bool, keys: String| {
                div()
                    .id(("variante", id))
                    .h(px(38.))
                    .pl_2()
                    .pr_5()
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded_md()
                    .text_sm()
                    .map(|d| {
                        if selected {
                            d.bg(rgba(HOVER)).font_weight(FontWeight::SEMIBOLD)
                        } else {
                            d.hover(|s| s.bg(rgba(HOVER)))
                        }
                    })
                    .child(icon(name, 20., TEXT))
                    .child(div().flex_1().child(label))
                    .when(!keys.is_empty(), |d| {
                        d.pr_3().child(
                            div()
                                .pl_3()
                                .text_xs()
                                .font_weight(FontWeight::NORMAL)
                                .text_color(rgba(TEXT_DIM))
                                .child(keys),
                        )
                    })
            };
        let panel = div()
            .absolute()
            .left(px(74.))
            .top(px(8. + 44. * group as f32))
            .min_w(px(170.))
            .p(px(5.))
            .flex()
            .flex_col()
            .gap(px(1.))
            .rounded_lg()
            .bg(rgba(RAISED))
            .border_1()
            .border_color(rgba(LINE))
            .shadow(vec![shadow(1., 3., 0x20), shadow(8., 28., 0x38)])
            .occlude();
        if group == CROP_GROUP {
            return panel.child(
                row(
                    0,
                    "quitar-recorte",
                    t("Quitar recorte", "Remove crop"),
                    false,
                    String::new(),
                )
                .on_click(cx.listener(|this, _, _, cx| this.remove_crop(cx))),
            );
        }
        panel
            .children(GROUPS[group].iter().enumerate().map(|(i, mode)| {
                let (name, label) = mode_info(*mode);
                let selected = self.settings.drawing.variants[group] == i;
                let keys = self.settings.keys_label(Command::Tool(*mode));
                row(i, name, label, selected, keys)
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_variant(group, i, cx)))
            }))
            .when(group == HIDE_GROUP, |d| {
                d.child(div().h(px(1.)).my_1().bg(rgba(LINE))).child(
                    row(
                        GROUPS[group].len(),
                        "buscar-datos",
                        t("Buscar datos privados", "Find private data"),
                        false,
                        self.settings.keys_label(Command::FindPrivate),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.find_private(cx))),
                )
            })
    }

    /// Puntos de ajuste, cursor de texto y zona de recorte: se ven, pero no se exportan.
    fn overlay(&self) -> Overlay {
        let window = |p: Point| self.canvas.to_window(p);
        let between = |a: Point, b: Point| Some(Bounds::from_corners(window(a)?, window(b)?));
        let mut overlay = Overlay::default();
        let held = matches!(self.action, Some(Action::Scroll));
        if let Some(reading) = &self.reading {
            let bands = |list: &[usize]| {
                let bands = reading.words.bands(list).into_iter();
                bands.filter_map(|(a, b)| between(a, b)).collect()
            };
            let chosen = &reading.chosen;
            let others: Vec<_> = (0..reading.words.0.len())
                .filter(|i| !chosen.contains(i))
                .collect();
            overlay.words = bands(&others);
            if reading.hiding.is_some() {
                let covers = reading.words.covers(chosen).into_iter();
                overlay.covers = covers.filter_map(|(a, b)| between(a, b)).collect();
            } else {
                overlay.chosen = bands(chosen);
            }
            overlay.area = reading.area.and_then(|(a, b)| between(a, b));
        }
        overlay.bar = self.canvas.bar().map(|(_, thumb)| (thumb, held));
        if let Some(typing) = &self.typing {
            let (p, height) = typing.caret();
            overlay.all = typing.is_all_selected();
            if !overlay.all {
                overlay.caret = between(p, Point::new(p.x, p.y + height));
            }
            let (a, b) = typing.annotation.bounds();
            overlay.box_ = between(a, b).map(|b| b.dilate(px(8.)));
        } else if let Some(selected) = self.selected
            && let Some((annotation, _)) = self.visible().get(selected)
        {
            let handles = annotation.handles();
            if handles.len() != 2 {
                let (a, b) = annotation.bounds();
                overlay.box_ = between(a, b);
            }
            overlay.handles = handles.into_iter().filter_map(window).collect();
        }
        // Sobre un fondo liso, lo borrado no se distingue: hay que enseñar hasta dónde llega.
        if let Some(polygon) = &self.polygon {
            overlay.path = polygon.points.iter().copied().filter_map(window).collect();
            overlay.path.extend(window(polygon.mouse));
            overlay.corners = polygon.points.len();
        } else if let Some(Action::Draw(draft)) = &self.action
            && let Shape::Erase { .. } = draft.shape
        {
            let (a, b) = draft.bounds();
            overlay.box_ = between(a, b);
        }
        if let (Some(Action::Crop { from, to }), Some(document)) = (&self.action, &self.document) {
            overlay.crop = document.crop_between(*from, *to).and_then(|f| {
                let (x, y) = (f.x as f32, f.y as f32);
                between(
                    Point::new(x, y),
                    Point::new(x + f.width as f32, y + f.height as f32),
                )
            });
        }
        overlay
    }

    fn canvas_element(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let prepare = cx.entity();
        let events = cx.entity();
        canvas(
            move |bounds, window, cx: &mut App| {
                let editor = prepare.clone();
                prepare.update(cx, |this, _| {
                    let items = this.visible();
                    let Some(document) = &this.document else {
                        return Default::default();
                    };
                    let zoom = this.canvas.zoom();
                    let pictures = this.canvas.prepare(document, &items, bounds, window);
                    if zoom != this.canvas.zoom() {
                        // El pie, que muestra el zoom, ya se había dibujado.
                        window.on_next_frame(move |_, cx| editor.update(cx, |_, cx| cx.notify()));
                    }
                    (pictures, this.overlay())
                })
            },
            move |area, (pictures, overlay): (Vec<Picture>, Overlay), window, cx| {
                let image_bounds = pictures.first().map(|(_, bounds)| *bounds);
                if let Some((_, bounds)) = pictures.first() {
                    window.paint_drop_shadows(
                        *bounds,
                        Default::default(),
                        &[shadow(0., 2., 0x40), shadow(10., 32., 0x38)],
                    );
                }
                for (image, bounds) in pictures {
                    let _ = window.paint_image(bounds, bounds, Default::default(), image, 0, false);
                }
                if let Some(bounds) = image_bounds {
                    overlay.paint(bounds, window);
                }
                let editor = events.read(cx);
                if editor.buffer().is_some() {
                    let focus = editor.focus.clone();
                    let handler = ElementInputHandler::new(area, events.clone());
                    window.handle_input(&focus, handler, cx);
                }
                // A nivel de ventana: el trazo sigue aunque el ratón salga de la imagen.
                let on_move = events.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble {
                        on_move.update(cx, |this, cx| this.mouse_moved(event, window, cx));
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    events.update(cx, |this, cx| match event.button {
                        MouseButton::Left => this.mouse_released(cx),
                        MouseButton::Middle => this.release_middle(cx),
                        _ => {}
                    });
                });
            },
        )
        .size_full()
    }

    fn welcome(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let paste = self.settings.keys_label(Command::Paste);
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(440.))
                    .py(px(44.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .rounded_xl()
                    .bg(rgba(0xFFFFFF80))
                    .border_2()
                    .border_dashed()
                    .border_color(rgba(0x1F232B33))
                    .drag_over::<ExternalPaths>(|s, _, _, _| {
                        s.bg(rgba(0xFFB93830)).border_color(rgba(ACCENT))
                    })
                    .child(icon("imagen", 52., TEXT_DIM))
                    .child(
                        div()
                            .mt_4()
                            .text_xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("Trae una imagen para empezar", "Bring an image to start")),
                    )
                    .child(
                        div()
                            .mt_3()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_sm()
                            .text_color(rgba(TEXT_DIM))
                            .child(t("Pégala con", "Paste it with"))
                            .children(
                                paste
                                    .split(" + ")
                                    .map(|key| key_cap(key.to_string()))
                                    .collect::<Vec<_>>(),
                            )
                            .child(t("o suéltala aquí", "or drop it here")),
                    )
                    .child(
                        div()
                            .mt_6()
                            .flex()
                            .gap_2()
                            .when(self.agent.is_some(), |d| {
                                d.child(
                                    welcome_button(
                                        "nueva-captura",
                                        t("Capturar pantalla", "Capture screen"),
                                        true,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| this.capture_screen(Kind::Image, cx),
                                    )),
                                )
                            })
                            .child(
                                welcome_button(
                                    "elegir",
                                    t("Elegir archivo…", "Choose file…"),
                                    self.agent.is_none(),
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.choose_file(cx))),
                            ),
                    ),
            )
    }

    /// El video: su primer cuadro y un botón para verlo.
    fn video_panel(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let video = self.video.as_ref()?;
        let ratio = video.size.0 as f32 / video.size.1 as f32;
        Some(
            div()
                .absolute()
                .inset_0()
                .p(px(36.))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    img(video.picture.clone())
                        .max_w_full()
                        .max_h_full()
                        .aspect_ratio(ratio)
                        .object_fit(ObjectFit::ScaleDown),
                )
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .id("reproducir")
                                .size(px(76.))
                                .pl(px(4.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .bg(rgba(ACCENT))
                                .shadow(vec![shadow(4., 18., 0x60)])
                                .cursor(CursorStyle::PointingHand)
                                .hover(|s| s.bg(rgba(ACCENT_HOVER)))
                                .child(icon("reproducir", 34., ON_ACCENT))
                                .tooltip(tip(t("Ver el video", "Play the video"), ""))
                                .on_click(cx.listener(|this, _, _, cx| this.play(cx))),
                        ),
                ),
        )
    }

    /// Alejar, el zoom actual y acercar.
    fn zoom_buttons(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let zoom = self.canvas.zoom().unwrap_or(1.0) * 100.0;
        let (can_shrink, can_grow) = self.canvas.zoom_room();
        let keys = |command| self.settings.keys_label(command);
        let wheel = |command| match keys(command).as_str() {
            "" => t("Ctrl + rueda", "Ctrl + wheel").to_string(),
            keys => tr!("{keys} o rueda", "{keys} or wheel"),
        };
        let both = [keys(Command::Fit), keys(Command::RealSize)];
        let both = both.iter().filter(|k| !k.is_empty()).cloned();
        div()
            .flex()
            .items_center()
            .ml(px(-8.))
            .child(
                icon_button("alejar", can_shrink)
                    .tooltip(tip(t("Alejar", "Zoom out"), wheel(Command::ZoomOut)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.zoom(|c| c.zoom_at(1.0 / ZOOM_STEP, None), cx);
                    })),
            )
            .child(
                div()
                    .id("zoom")
                    .w(px(48.))
                    .h(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .hover(|s| s.bg(rgba(HOVER)))
                    .active(|s| s.bg(rgba(PRESSED)))
                    .tooltip(tip(
                        t("Ver entera o a tamaño real", "Fit or actual size"),
                        both.collect::<Vec<_>>().join(" · "),
                    ))
                    .on_click(cx.listener(|this, _, _, cx| this.zoom(Canvas::toggle_fit, cx)))
                    .child(tr!("{zoom:.0} %", "{zoom:.0}%")),
            )
            .child(
                icon_button("acercar", can_grow)
                    .tooltip(tip(t("Acercar", "Zoom in"), wheel(Command::ZoomIn)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.zoom(|c| c.zoom_at(ZOOM_STEP, None), cx);
                    })),
            )
    }

    fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let ready = self.document.is_some() || self.video.is_some();
        let video_details = self.video.as_ref().map(|video| {
            let (w, h) = video.size;
            div()
                .flex()
                .gap_3()
                .child(video.length())
                .child(format!("{w} × {h} px"))
                .child(video.weight())
        });
        let details = self.document.as_ref().map(|document| {
            // Mientras se recorta, el tamaño que va a quedar.
            let frame = match &self.action {
                Some(Action::Crop { from, to }) => document.crop_between(*from, *to),
                _ => None,
            };
            let frame = frame.unwrap_or(document.frame());
            let (w, h) = (frame.width, frame.height);
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(self.zoom_buttons(cx))
                .child(format!("{w} × {h} px"))
        });

        div()
            .relative()
            .h(px(40.))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .px(px(18.))
            .bg(rgba(CHROME))
            .text_xs()
            .text_color(rgba(TEXT_DIM))
            // Una línea aparte: el borde del pie se pintaría encima de la pestaña.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(1.))
                    .bg(rgba(LINE)),
            )
            .child(div().children(details).children(video_details))
            .child(
                // La pestaña sobresale por encima del pie para que se note que se agarra.
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(62.))
                    .flex()
                    .items_end()
                    .justify_center()
                    .child(
                        div()
                            .id("pestana")
                            .h(px(54.))
                            .pl_4()
                            .pr_6()
                            .flex()
                            .items_center()
                            .gap_2()
                            .rounded_t_xl()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor(CursorStyle::OpenHand)
                            .map(|d| {
                                if ready {
                                    d.bg(rgba(ACCENT))
                                        .text_color(rgba(ON_ACCENT))
                                        .shadow(vec![shadow(-2., 12., 0x2E)])
                                        .hover(|s| s.h(px(60.)).bg(rgba(ACCENT_HOVER)))
                                } else {
                                    d.bg(rgba(0xD6D3CCFF)).text_color(rgba(TEXT_DIM))
                                }
                            })
                            .child(icon(
                                "agarre",
                                18.,
                                if ready { 0x33240A99 } else { TEXT_OFF },
                            ))
                            .child(t("Arrástrame a donde quieras", "Drag me anywhere"))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, event, _, cx| this.press_tab(event, cx)),
                            ),
                    ),
            )
            .child(self.file_name_field(cx))
    }
}

#[derive(Default)]
struct Overlay {
    handles: Vec<gpui::Point<Pixels>>,
    box_: Option<Bounds<Pixels>>,
    /// Todo el texto está seleccionado.
    all: bool,
    caret: Option<Bounds<Pixels>>,
    crop: Option<Bounds<Pixels>>,
    /// El contorno del borrador hasta el ratón, y cuántos de sus puntos ya están puestos.
    path: Vec<gpui::Point<Pixels>>,
    corners: usize,
    /// Las palabras leídas, las elegidas y el recuadro con el que se eligen.
    words: Vec<Bounds<Pixels>>,
    chosen: Vec<Bounds<Pixels>>,
    area: Option<Bounds<Pixels>>,
    /// Lo que se va a tapar.
    covers: Vec<Bounds<Pixels>>,
    /// Tirador de la barra de desplazamiento y si se está moviendo.
    bar: Option<(Bounds<Pixels>, bool)>,
}

impl Overlay {
    fn paint(self, image: Bounds<Pixels>, window: &mut Window) {
        for (list, color) in [(self.words, 0xFFB93852), (self.chosen, 0x2F7DF680)] {
            for word in list {
                // En una captura larga, muchas quedan fuera de la vista.
                let word = word.dilate(px(1.5)).intersect(&image);
                if word.size.width > px(0.) && word.size.height > px(0.) {
                    window.paint_quad(fill(word, rgba(color)).corner_radii(px(2.)));
                }
            }
        }
        for cover in self.covers {
            let cover = cover.intersect(&image);
            if cover.size.width > px(0.) && cover.size.height > px(0.) {
                // Deja leer lo de debajo, para poder decidir.
                window.paint_quad(fill(cover, rgba(0x20242CA6)));
                window.paint_quad(outline(cover, rgba(ACCENT), BorderStyle::Solid));
            }
        }
        if let Some(area) = self.area {
            window.paint_quad(fill(area, rgba(0x2F7DF61F)));
            window.paint_quad(outline(area, rgba(0x2F7DF6FF), BorderStyle::Solid));
        }
        if let Some(bounds) = self.box_ {
            if self.all {
                window.paint_quad(fill(bounds, rgba(0xFFB93850)));
            }
            // Doble línea para que se distinga sobre cualquier fondo.
            window.paint_quad(outline(
                bounds.dilate(px(1.)),
                rgba(0xFFFFFFB0),
                BorderStyle::Solid,
            ));
            window.paint_quad(outline(bounds, rgba(INK), BorderStyle::Dashed));
        }
        if self.path.len() > 1 {
            for (width, color) in [(3.5, 0xFFFFFFD0), (1.5, INK)] {
                let mut line = PathBuilder::stroke(px(width));
                line.add_polygon(&self.path, false);
                if let Ok(line) = line.build() {
                    window.paint_path(line, rgba(color));
                }
            }
        }
        for (i, p) in self.path.iter().take(self.corners).enumerate() {
            let dot = |radius: f32| Bounds::centered_at(*p, size(px(radius * 2.), px(radius * 2.)));
            // El primero es donde se cierra: más grande cuando ya se puede.
            let grow = if i == 0 && self.corners > 2 { 2.5 } else { 0. };
            let color = if grow > 0. { ACCENT } else { RAISED };
            window.paint_quad(fill(dot(5. + grow), rgba(INK)).corner_radii(px(5. + grow)));
            window.paint_quad(fill(dot(3.5 + grow), rgba(color)).corner_radii(px(3.5 + grow)));
        }
        for p in self.handles {
            let dot = |radius: f32| Bounds::centered_at(p, size(px(radius * 2.), px(radius * 2.)));
            window.paint_quad(fill(dot(7.), rgba(INK)).corner_radii(px(7.)));
            window.paint_quad(fill(dot(5.), rgba(RAISED)).corner_radii(px(5.)));
        }
        if let Some(caret) = self.caret {
            let bar = |half: f32| {
                Bounds::from_corners(
                    caret.origin - point(px(half), px(0.)),
                    caret.bottom_right() + point(px(half), px(0.)),
                )
            };
            window.paint_quad(fill(bar(2.), rgba(RAISED)));
            window.paint_quad(fill(bar(1.), rgba(INK)));
        }
        if let Some((thumb, held)) = self.bar {
            let color = if held { 0x1F232B99 } else { 0x1F232B55 };
            window.paint_quad(fill(thumb, rgba(color)).corner_radii(px(3.)));
        }
        // En una captura larga, el recorte puede seguir más allá de lo que se ve.
        if let Some(crop) = self.crop.map(|crop| crop.intersect(&image)) {
            let shade = |a: gpui::Point<Pixels>, b: gpui::Point<Pixels>| {
                fill(Bounds::from_corners(a, b), rgba(0x1F232B99))
            };
            let (left, right) = (image.left(), image.right());
            window.paint_quad(shade(image.origin, point(right, crop.top())));
            window.paint_quad(shade(point(left, crop.bottom()), image.bottom_right()));
            window.paint_quad(shade(point(left, crop.top()), crop.bottom_left()));
            window.paint_quad(shade(crop.top_right(), point(right, crop.bottom())));
            window.paint_quad(outline(crop, rgba(ACCENT), BorderStyle::Solid));
        }
    }
}

fn welcome_button(id: &'static str, label: &'static str, main: bool) -> Stateful<Div> {
    div()
        .id(id)
        .px_4()
        .py_2()
        .rounded_md()
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .map(|d| {
            if main {
                d.bg(rgba(INK))
                    .text_color(rgba(ON_INK))
                    .hover(|s| s.bg(rgba(INK_HOVER)))
            } else {
                d.bg(rgba(HOVER)).hover(|s| s.bg(rgba(PRESSED)))
            }
        })
        .child(label)
}

fn window_button(
    name: &'static str,
    glyph: &'static str,
    area: WindowControlArea,
) -> impl IntoElement {
    let close = matches!(area, WindowControlArea::Close);
    div()
        .id(name)
        .window_control_area(area)
        .w(px(46.))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .font_family("Segoe MDL2 Assets")
        .text_size(px(10.))
        .hover(move |s| {
            if close {
                s.bg(rgba(CLOSE)).text_color(rgba(ON_INK))
            } else {
                s.bg(rgba(HOVER))
            }
        })
        .child(glyph)
}

/// `keys` es el atajo de copiar texto; puede no tener.
fn reading_help(keys: &str) -> String {
    let all = match keys {
        "" => String::new(),
        keys => tr!(" · {keys}: todo", " · {keys}: all"),
    };
    tr!(
        "Arrastra sobre el texto para copiarlo · Doble clic: una palabra{all} · Esc: salir",
        "Drag over the text to copy it · Double-click: one word{all} · Esc: exit"
    )
}

fn polygon_help() -> &'static str {
    t(
        "Clic: otro punto · Doble clic o Intro: cerrar · Esc: cancelar",
        "Click: next point · Double-click or Enter: close · Esc: cancel",
    )
}

fn toast(message: SharedString) -> impl IntoElement {
    div()
        .absolute()
        .top_4()
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(
            div()
                .px_4()
                .py_2()
                .rounded_lg()
                .bg(rgba(INK))
                .shadow(vec![shadow(6., 20., 0x50)])
                .text_sm()
                .text_color(rgba(ON_INK))
                .child(message.clone())
                .with_animation(
                    message,
                    Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                    |d, t| d.opacity(t).mt(px((1.0 - t) * -10.0)),
                ),
        )
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_image = self.document.is_some();
        let empty = !is_image && self.video.is_none();
        let cursor = match self.mode() {
            _ if self.is_panning() && self.canvas.is_partial() => CursorStyle::ClosedHand,
            _ if self.is_hiding() => CursorStyle::PointingHand,
            _ if self.reading.is_some() => CursorStyle::IBeam,
            Mode::Select if self.canvas.is_partial() => CursorStyle::OpenHand,
            Mode::Select => CursorStyle::Arrow,
            Mode::Draw(Tool::Text(_)) => CursorStyle::IBeam,
            _ => CursorStyle::Crosshair,
        };
        let menu = self.menu.map(|group| self.menu_panel(group, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgba(CANVAS))
            .font_family("Segoe UI")
            .text_color(rgba(TEXT))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .on_drop(cx.listener(|this, paths, _, cx| this.files_dropped(paths, cx)))
            .child(self.title_bar(window, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .child(
                        div()
                            .h_full()
                            // Sobre un video no se dibuja.
                            .when(self.video.is_some(), |d| d.opacity(0.35))
                            .child(self.side_bar(cx)),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .h_full()
                            .overflow_hidden()
                            .when(is_image, |d| d.cursor(cursor))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, event, _, cx| this.press_canvas(event, cx)),
                            )
                            .on_mouse_down(
                                MouseButton::Middle,
                                cx.listener(|this, event, _, cx| this.press_middle(event, cx)),
                            )
                            .on_scroll(cx.listener(|this, event, _, cx| this.wheel(event, cx)))
                            .child(self.canvas_element(cx))
                            .when(empty, |d| d.child(self.welcome(cx)))
                            .children(self.video_panel(cx))
                            .map(|d| {
                                if self.is_hiding() {
                                    return d.children(self.hiding_bar(cx));
                                }
                                let help = || {
                                    // Leer puede tardar: el aviso sigue hasta que acabe.
                                    let busy = self.is_reading_image();
                                    let text = t("Leyendo el texto…", "Reading the text…");
                                    if busy {
                                        return Some(SharedString::from(text));
                                    }
                                    if self.polygon.is_some() {
                                        return Some(SharedString::from(polygon_help()));
                                    }
                                    let keys = self.settings.keys_label(Command::ReadText);
                                    self.reading.as_ref().map(|_| reading_help(&keys).into())
                                };
                                d.children(self.message.clone().or_else(help).map(toast))
                            }),
                    )
                    .children(menu),
            )
            .child(self.footer(cx))
            .when(self.settings_open, |d| {
                d.child(self.settings_panel(window, cx))
            })
    }
}
