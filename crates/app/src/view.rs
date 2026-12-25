//! Aspecto de la ventana. Lo que hace cada cosa está en `editor`.

use nibshot_win::lang::t;
use nibshot_win::tr;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyView, App, BorderStyle, Bounds, BoxShadow, Context, CursorStyle,
    DispatchPhase, Div, ElementInputHandler, ExternalPaths, FontWeight, IntoElement, MouseButton,
    MouseMoveEvent, MouseUpEvent, Pixels, Render, SharedString, Stateful, Window,
    WindowControlArea, canvas, div, ease_out_quint, fill, img, outline, point, prelude::*, px,
    rgba, size, svg,
};
use nibshot_core::{ArrowStyle, Color, HideStyle, Point, TextStyle, Tool};

use crate::APP_NAME;
use crate::canvas::Picture;
use crate::editor::{Action, CROP_GROUP, Editor, GROUPS, Mode, SELECT_GROUP, TEXT_GROUP, WIDTHS};
use crate::settings::{BORDERS, QUALITIES};
use crate::theme::*;

fn group_name(group: usize) -> &'static str {
    match group {
        0 => t("Seleccionar", "Select"),
        1 => t("Flecha", "Arrow"),
        2 => t("Texto", "Text"),
        3 => t("Formas", "Shapes"),
        4 => t("Dibujo", "Drawing"),
        5 => t("Contador", "Counter"),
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
            Tool::Hide(HideStyle::Pixelate) => ("pixelado", t("Pixelar", "Pixelate")),
            Tool::Hide(HideStyle::Blur) => ("desenfoque", t("Desenfocar", "Blur")),
            Tool::Hide(HideStyle::Solid) => ("tapado", t("Tapar del todo", "Solid cover")),
        },
    }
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

fn key_cap(label: &'static str) -> Div {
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
        .child(label)
}

impl Editor {
    fn title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let ready = self.document.is_some();
        let copy_tip = if self.settings.close_on_copy {
            t("Copiar y cerrar", "Copy and close")
        } else {
            t("Copiar el resultado", "Copy the result")
        };
        let (can_undo, can_redo) = (self.can_undo(), self.can_redo());
        let hotkey = self.hotkey_works.then(|| self.settings.hotkey.label());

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
                        hotkey.unwrap_or_default(),
                    ))
                    .on_click(cx.listener(|this, _, _, cx| this.capture_screen(cx))),
            )
            .child(
                icon_button("abrir", true)
                    .tooltip(tip(t("Abrir imagen", "Open image"), "Ctrl+O"))
                    .on_click(cx.listener(|this, _, _, cx| this.choose_file(cx))),
            )
            .child(
                icon_button("guardar", ready)
                    .tooltip(tip(t("Guardar", "Save"), "Ctrl+S"))
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            )
            .child(vertical_line())
            .child(
                icon_button("deshacer", can_undo)
                    .tooltip(tip(t("Deshacer", "Undo"), "Ctrl+Z"))
                    .on_click(cx.listener(|this, _, _, cx| this.undo(cx))),
            )
            .child(
                icon_button("rehacer", can_redo)
                    .tooltip(tip(t("Rehacer", "Redo"), "Ctrl+Y"))
                    .on_click(cx.listener(|this, _, _, cx| this.redo(cx))),
            )
            .child(drag_space())
            .children(self.text_bar(cx))
            .child(drag_space())
            .child(
                icon_button("leer-texto", ready)
                    .tooltip(tip(
                        t("Copiar el texto de la imagen", "Copy the text in the image"),
                        t("Ctrl+Mayús+C", "Ctrl+Shift+C"),
                    ))
                    .on_click(cx.listener(|this, _, _, cx| this.copy_text(cx))),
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
                    .tooltip(tip(copy_tip, "Ctrl+C"))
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

    fn settings_panel(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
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
        let hotkey = div()
            .id("atajo")
            .h(px(34.))
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .rounded_lg()
            .border_1()
            .border_color(rgba(if self.recording { ACCENT } else { LINE }))
            .bg(rgba(RAISED))
            .hover(|s| s.border_color(rgba(ACCENT)))
            .child(if self.recording {
                t("Pulsa las teclas…", "Press the keys…").to_string()
            } else {
                settings.hotkey.label()
            })
            .child(
                div()
                    .text_xs()
                    .text_color(rgba(if self.hotkey_works { TEXT_DIM } else { CLOSE }))
                    .child(match (self.recording, self.hotkey_works) {
                        (true, _) => t("Esc: cancelar", "Esc: cancel"),
                        (_, true) => t("Cambiar", "Change"),
                        (_, false) => t("No disponible", "Not available"),
                    }),
            )
            .on_click(cx.listener(|this, _, _, cx| this.record_hotkey(cx)));
        let (background, close_on_copy) = (settings.background, settings.close_on_copy);

        let panel = div()
            .absolute()
            .top(px(52.))
            .right(px(150.))
            .w(px(310.))
            .p_4()
            .rounded_xl()
            .bg(rgba(CHROME))
            .border_1()
            .border_color(rgba(LINE))
            .shadow(vec![shadow(1., 3., 0x20), shadow(12., 40., 0x4A)])
            .text_sm()
            .occlude()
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
            .child(section(t("Atajo para capturar", "Capture shortcut")))
            .child(hotkey)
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
                        "Con Ctrl+C o el botón Copiar",
                        "With Ctrl+C or the Copy button",
                    ),
                    close_on_copy,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set(|s| s.close_on_copy = !close_on_copy, cx);
                })),
            )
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
            );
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
        div().flex().items_center().gap_1().child(field).child(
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
                    let key = if i == SELECT_GROUP {
                        t("1 o Esc", "1 or Esc").into()
                    } else {
                        (i + 1).to_string()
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

    /// Variantes del grupo desplegado, junto a su botón.
    fn menu_panel(&self, group: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let row = |id: usize, name: &'static str, label: &'static str, selected: bool| {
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
                .child(label)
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
                )
                .on_click(cx.listener(|this, _, _, cx| this.remove_crop(cx))),
            );
        }
        panel.children(GROUPS[group].iter().enumerate().map(|(i, mode)| {
            let (name, label) = mode_info(*mode);
            row(i, name, label, self.settings.drawing.variants[group] == i)
                .on_click(cx.listener(move |this, _, _, cx| this.choose_variant(group, i, cx)))
        }))
    }

    /// Puntos de ajuste, cursor de texto y zona de recorte: se ven, pero no se exportan.
    fn overlay(&self) -> Overlay {
        let window = |p: Point| self.canvas.to_window(p);
        let between = |a: Point, b: Point| Some(Bounds::from_corners(window(a)?, window(b)?));
        let mut overlay = Overlay::default();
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
                    if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                        events.update(cx, |this, cx| this.mouse_released(cx));
                    }
                });
            },
        )
        .size_full()
    }

    fn welcome(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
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
                            .child(key_cap("Ctrl"))
                            .child(key_cap("V"))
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
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.capture_screen(cx)),
                                    ),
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

    fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let ready = self.document.is_some();
        let details = self.document.as_ref().map(|document| {
            // Mientras se recorta, el tamaño que va a quedar.
            let frame = match &self.action {
                Some(Action::Crop { from, to }) => document.crop_between(*from, *to),
                _ => None,
            };
            let frame = frame.unwrap_or(document.frame());
            let (w, h) = (frame.width, frame.height);
            let zoom = self.canvas.zoom().unwrap_or(1.0) * 100.0;
            div()
                .flex()
                .gap_3()
                .child(tr!("{zoom:.0} %", "{zoom:.0}%"))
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
            .child(div().children(details))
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
}

impl Overlay {
    fn paint(self, image: Bounds<Pixels>, window: &mut Window) {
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
        if let Some(crop) = self.crop {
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
        let empty = self.document.is_none();
        let cursor = match self.mode() {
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
                    .child(self.side_bar(cx))
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .h_full()
                            .overflow_hidden()
                            .when(!empty, |d| d.cursor(cursor))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, event, _, cx| this.press_canvas(event, cx)),
                            )
                            .child(self.canvas_element(cx))
                            .when(empty, |d| d.child(self.welcome(cx)))
                            .children(self.message.clone().map(toast)),
                    )
                    .children(menu),
            )
            .child(self.footer(cx))
            .when(self.settings_open, |d| d.child(self.settings_panel(cx)))
    }
}
