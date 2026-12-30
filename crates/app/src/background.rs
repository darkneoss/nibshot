//! El programa con la ventana cerrada: bandeja, atajo global, captura e inicio con Windows.

use nibshot_win::lang::t;
use nibshot_win::tr;
use std::time::Duration;

use anyhow::Result;
use gpui::{
    App, AppContext, AsyncApp, Bounds, Context, Entity, GraphicalEnvironment, Keystroke,
    TitlebarOptions, WeakEntity, Window, WindowBounds, WindowHandle, WindowOptions,
    WindowingRequest, px, size,
};
use nibshot_win::agent::{Event, Kind};
use nibshot_win::hotkey::{Hotkey, Recorded, Recorder};
use nibshot_win::{agent, autostart, window};

use crate::APP_NAME;
use crate::editor::{Editor, hwnd};
use crate::keys::{Command, Shortcut};
use crate::settings::Settings;
use crate::view::command_name;

const KINDS: [Kind; 3] = [Kind::Image, Kind::Scroll, Kind::Video];

/// Atiende lo que llega de la bandeja, del atajo o de otra copia del programa.
/// La ventana solo existe mientras se ve: en la bandeja no se gasta ni ventana ni gráfica.
pub async fn listen(
    events: async_channel::Receiver<Event>,
    editor: Entity<Editor>,
    visible: bool,
    cx: &mut AsyncApp,
) {
    let mut handle = None;
    if visible {
        show(&mut handle, &editor, cx).await;
    }
    while let Ok(event) = events.recv().await {
        let visible = editor.update(cx, |editor, cx| {
            match event {
                Event::Open(None) => {}
                Event::Open(Some(path)) => editor.open_path(path, cx),
                Event::Captured(image) => editor.set_capture(image, cx),
                Event::Recorded(recording) => editor.set_video(recording, cx),
                Event::Preferences => editor.open_settings(cx),
                Event::Failed(message) => editor.say(message, cx),
                Event::Aids(aids) => {
                    editor.set(|s| s.aids = aids, cx);
                    // Nada que enseñar: la captura sigue su curso.
                    return false;
                }
                Event::Quit => {
                    editor.quit(cx);
                    return false;
                }
            }
            true
        });
        if visible {
            show(&mut handle, &editor, cx).await;
        }
    }
}

/// Muestra la ventana, creándola si no existe.
async fn show(
    handle: &mut Option<WindowHandle<Editor>>,
    editor: &Entity<Editor>,
    cx: &mut AsyncApp,
) {
    if !handle.is_some_and(|handle| handle.update(cx, |_, _, _| ()).is_ok()) {
        // Dos intentos: la gráfica puede estar soltándose todavía del cierre anterior.
        let mut result = open(editor, cx).await;
        if result.is_err() {
            result = open(editor, cx).await;
        }
        match result {
            Ok(window) => *handle = Some(window),
            Err(error) => {
                let text = format!("{error:#}");
                editor.update(cx, |editor, cx| editor.window_failed(text, cx));
                return;
            }
        }
    }
    let shown = handle.as_ref().map(|handle| {
        handle.update(cx, |_, window, _| {
            window.activate_window();
            hwnd(window)
        })
    });
    // Fuera de `update`: mostrarla hace que GPUI dibuje en ese mismo momento.
    if let Some(Ok(Some(hwnd))) = shown {
        window::show(hwnd);
    }
}

async fn open(editor: &Entity<Editor>, cx: &mut AsyncApp) -> Result<WindowHandle<Editor>> {
    let environment = GraphicalEnvironment::detect();
    let connected = cx
        .update(|cx| cx.request_windowing(WindowingRequest::Windowed(environment)))
        .await;
    let editor = editor.clone();
    let opened = cx.update(|cx| {
        let centered = Bounds::centered(None, size(px(1120.), px(780.)), cx);
        let placement = editor.read(cx).placement;
        let options = WindowOptions {
            window_bounds: Some(placement.unwrap_or(WindowBounds::Windowed(centered))),
            window_min_size: Some(size(px(1000.), px(700.))),
            titlebar: Some(TitlebarOptions {
                title: Some(APP_NAME.into()),
                // La barra de título la dibujamos nosotros.
                appears_transparent: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        cx.open_window(options, move |window, cx| {
            editor.update(cx, |editor, cx| editor.attach(window, cx));
            editor
        })
    });
    // Que ya estuviera conectada también cuenta como error: solo importa si no hay ventana.
    match (opened.await, connected) {
        (Ok(window), _) => Ok(window),
        (Err(_), Err(cause)) => Err(cause),
        (Err(error), Ok(())) => Err(error),
    }
}

/// Suelta la tarjeta gráfica cuando se cierra la ventana.
pub fn release_graphics_when_closed(cx: &mut App) {
    cx.on_window_closed(|cx, _| {
        cx.spawn(async |cx| {
            // Un turno después, con la ventana ya destruida. Falla si se abrió otra: es lo correcto.
            let _ = cx
                .update(|cx| cx.request_windowing(WindowingRequest::Headless))
                .await;
        })
        .detach();
    })
    .detach();
}

impl Editor {
    pub(crate) fn capture_screen(&mut self, kind: Kind, cx: &mut Context<Self>) {
        self.commit_text();
        cx.notify();
        if let Some(agent) = self.agent {
            agent.capture(kind);
        }
    }

    pub(crate) fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.autostart = autostart::is_on(APP_NAME);
        self.settings_open = true;
        cx.notify();
    }

    pub(crate) fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_open = false;
        self.keys_open = false;
        self.recording = None;
        cx.notify();
    }

    pub(crate) fn reset_settings(&mut self, cx: &mut Context<Self>) {
        self.recording = None;
        let told = self.settings.told_background;
        self.set(
            |s| {
                *s = Settings {
                    told_background: told,
                    ..Settings::default()
                }
            },
            cx,
        );
        agent::set_aids(self.settings.aids);
        self.apply_tray_icon(cx);
        self.apply_hotkeys(cx);
    }

    pub(crate) fn toggle_axes(&mut self, cx: &mut Context<Self>) {
        self.set(|s| s.aids.axes = !s.aids.axes, cx);
        agent::set_aids(self.settings.aids);
    }

    pub(crate) fn toggle_autostart(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = autostart::set(APP_NAME, !self.autostart) {
            self.say(
                tr!("No se pudo cambiar: {e:#}", "Couldn't change it: {e:#}"),
                cx,
            );
        }
        self.autostart = autostart::is_on(APP_NAME);
        cx.notify();
    }

    pub(crate) fn toggle_tray_icon(&mut self, cx: &mut Context<Self>) {
        self.set(|s| s.tray_icon = !s.tray_icon, cx);
        self.apply_tray_icon(cx);
    }

    /// Pone o quita el icono según las preferencias.
    pub(crate) fn apply_tray_icon(&self, cx: &mut Context<Self>) {
        let Some(agent) = self.agent else { return };
        let show = self.settings.tray_icon;
        cx.background_spawn(async move { agent.show_icon(show) })
            .detach();
    }

    /// Activa los atajos globales de las preferencias.
    pub(crate) fn apply_hotkeys(&mut self, cx: &mut Context<Self>) {
        let Some(agent) = self.agent else { return };
        let hotkeys = KINDS.map(|kind| self.hotkey_to_use(kind));
        cx.spawn(async move |this, cx| {
            let works = cx
                .background_spawn(async move {
                    // Primero se sueltan todos: pueden haberse intercambiado.
                    for kind in KINDS {
                        agent.set_hotkey(kind, None);
                    }
                    let works = KINDS.map(|kind| agent.set_hotkey(kind, hotkeys[kind as usize]));
                    if let (false, Some(hotkey)) = (works[0], hotkeys[0]) {
                        // La ventana puede estar escondida: avisar desde la bandeja.
                        let text = tr!(
                            "{}. Cámbialo en Preferencias.",
                            "{}. Change it in Preferences.",
                            hotkey.refusal()
                        );
                        agent.notify(
                            t("El atajo no está disponible", "Shortcut not available"),
                            &text,
                        );
                    }
                    works
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.hotkeys_work = works;
                cx.notify();
            });
        })
        .detach();
    }

    /// Sin grabación (Windows N) no hay que ocupar sus teclas.
    fn hotkey_to_use(&self, kind: Kind) -> Option<Hotkey> {
        let usable = kind != Kind::Video || nibshot_win::video::available();
        self.settings.hotkey(kind).filter(|_| usable)
    }

    /// Espera las teclas nuevas de una acción. Pulsar otra vez lo cancela.
    pub(crate) fn record_keys(&mut self, command: Command, cx: &mut Context<Self>) {
        cx.notify();
        if self.recording.take().is_some() {
            return;
        }
        match command {
            Command::Capture(kind) => self.record_hotkey(kind, cx),
            // Llegarán a `key_down`.
            _ => self.recording = Some(command),
        }
    }

    fn record_hotkey(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let Some(agent) = self.agent else { return };
        self.recording = Some(Command::Capture(kind));
        cx.spawn(async move |this, cx| {
            // Suelta los actuales, o al pulsarlos harían una captura.
            cx.background_spawn(async move {
                for kind in KINDS {
                    agent.set_hotkey(kind, None);
                }
            })
            .await;
            let new = wait_for_keys(&this, cx).await;
            let accepted = cx
                .background_spawn(async move {
                    new.is_some_and(|new| {
                        let accepted = agent.set_hotkey(kind, Some(new));
                        agent.set_hotkey(kind, None);
                        accepted
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.recording = None;
                match new {
                    Some(new) if accepted => {
                        let command = Command::Capture(kind);
                        this.free_keys(&new.label(), command, cx);
                        this.set(|s| s.set_hotkey(kind, Some(new)), cx);
                    }
                    Some(new) => this.say(new.refusal(), cx),
                    None => cx.notify(),
                }
                this.apply_hotkeys(cx);
            });
        })
        .detach();
    }

    /// Una tecla mientras se espera el atajo de `command`.
    pub(crate) fn record_key(
        &mut self,
        command: Command,
        keystroke: &Keystroke,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        let global = matches!(command, Command::Capture(_));
        match keystroke.key.as_str() {
            "escape" => self.recording = None,
            "backspace" => {
                self.recording = None;
                self.set(
                    |s| match command {
                        // Al dejar de esperar, `record_hotkey` aplica el cambio.
                        Command::Capture(kind) => s.set_hotkey(kind, None),
                        _ => s.set_shortcut(command, None),
                    },
                    cx,
                );
            }
            _ if global => {}
            _ => {
                let new = Shortcut::pressed(keystroke);
                if keystroke.modifiers.platform || !new.is_allowed() {
                    let text = t("Esa tecla ya tiene un uso fijo", "That key has a fixed use");
                    return self.say(text, cx);
                }
                self.recording = None;
                self.free_keys(&new.label(), command, cx);
                self.set(|s| s.set_shortcut(command, Some(new)), cx);
            }
        }
    }

    /// Quita unas teclas a quien las tuviera, y lo dice.
    fn free_keys(&mut self, label: &str, command: Command, cx: &mut Context<Self>) {
        while let Some(other) = self.settings.user_of(label, command) {
            match other {
                Command::Capture(kind) => self.settings.set_hotkey(kind, None),
                _ => self.settings.set_shortcut(other, None),
            }
            if matches!(other, Command::Capture(_)) && !matches!(command, Command::Capture(_)) {
                self.apply_hotkeys(cx);
            }
            let name = command_name(other);
            self.say(
                tr!(
                    "{label} era de «{name}», que se queda sin atajo",
                    "{label} belonged to “{name}”, which now has no shortcut"
                ),
                cx,
            );
        }
    }

    pub(crate) fn reset_keys(&mut self, cx: &mut Context<Self>) {
        self.recording = None;
        self.set(Settings::reset_keys, cx);
        self.apply_hotkeys(cx);
    }

    /// Qué hacer con la X: quedarse en la bandeja o salir. Devuelve si la ventana se cierra.
    pub(crate) fn close(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.settings.background && self.agent.is_some() {
            self.hide(window, cx);
        } else {
            self.close_settings(cx);
            agent::set_editor(0);
            self.quit(cx);
        }
        true
    }

    /// Se queda en la bandeja. Después hay que cerrar la ventana.
    pub(crate) fn hide(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(agent) = self.agent else { return };
        self.close_settings(cx);
        agent::set_editor(0);
        self.placement = Some(window.window_bounds());
        self.commit_name();
        self.keep_copy(cx);
        self.window_closed = true;
        self.rest();
        if !self.settings.told_background {
            self.set(|s| s.told_background = true, cx);
            let hotkey = self.settings.keys_label(Command::Capture(Kind::Image));
            let text = if hotkey.is_empty() {
                t(
                    "Ábrelo desde el menú Inicio o su icono.",
                    "Open it from the Start menu or its icon.",
                )
                .into()
            } else if self.settings.tray_icon {
                tr!(
                    "Pulsa {hotkey} para capturar, o haz clic en este icono para abrirlo.",
                    "Press {hotkey} to capture, or click this icon to open it."
                )
            } else {
                tr!(
                    "Pulsa {hotkey} para capturar, o ábrelo desde el menú Inicio.",
                    "Press {hotkey} to capture, or open it from the Start menu."
                )
            };
            cx.background_spawn(async move {
                agent.notify(
                    &tr!("{APP_NAME} sigue aquí", "{APP_NAME} is still here"),
                    &text,
                );
            })
            .detach();
        }
    }

    /// Sin ventana solo se puede avisar desde la bandeja; sin bandeja, no queda nada que hacer.
    fn window_failed(&mut self, error: String, cx: &mut Context<Self>) {
        eprintln!("No se pudo abrir la ventana: {error}");
        match self.agent {
            Some(agent) => cx
                .background_spawn(async move {
                    agent.notify(
                        t("No se pudo abrir la ventana", "Couldn't open the window"),
                        &error,
                    )
                })
                .detach(),
            None => self.quit(cx),
        }
    }

    pub(crate) fn quit(&mut self, cx: &mut Context<Self>) {
        self.commit_name();
        self.keep_copy(cx);
        let copying = self.copying.take();
        let agent = self.agent.take();
        cx.spawn(async move |_, cx| {
            if let Some(copying) = copying {
                copying.await;
            }
            if let Some(agent) = agent {
                cx.background_spawn(async move { agent.stop() }).await;
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    }
}

/// `None` si se canceló con Esc, cerrando el panel o cambiando de ventana.
async fn wait_for_keys(this: &WeakEntity<Editor>, cx: &mut AsyncApp) -> Option<Hotkey> {
    let tick = Duration::from_millis(15);
    let recorder = Recorder::start();
    loop {
        cx.background_executor().timer(tick).await;
        if !this.update(cx, |this, _| this.recording.is_some()).ok()? {
            return None;
        }
        match recorder.poll() {
            Recorded::Waiting => {}
            Recorded::Cancelled => return None,
            Recorded::Invalid => {
                let text = t(
                    "Combínala con Ctrl, Alt o la tecla Windows",
                    "Combine it with Ctrl, Alt or the Windows key",
                );
                this.update(cx, |this, cx| this.say(text, cx)).ok()?;
            }
            Recorded::Hotkey(hotkey) => {
                // Activarlo con la tecla aún pulsada lo dispararía.
                while hotkey.is_down() {
                    cx.background_executor().timer(tick).await;
                }
                return Some(hotkey);
            }
        }
    }
}
