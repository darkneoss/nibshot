#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assets;
mod background;
mod buffer;
mod canvas;
mod copies;
mod editor;
mod keys;
mod settings;
mod theme;
mod typing;
mod video;
mod view;

use std::path::PathBuf;

use gpui::{App, AppContext, GraphicalEnvironment, QuitMode, WindowingRequest};
use nibshot_win::{agent, autostart};

/// El nombre visible. También da nombre a la carpeta de preferencias (`settings.rs`).
const APP_NAME: &str = "Nibshot";

fn main() {
    let mut args: Vec<_> = std::env::args_os().skip(1).collect();
    let mut hidden = args.iter().any(|a| a == autostart::HIDDEN) || autostart::opened_by_windows();
    args.retain(|a| a != autostart::HIDDEN);
    // Permite «Abrir con…» y soltar una imagen sobre el ejecutable.
    let file = args.into_iter().next().map(PathBuf::from);

    let (send, events) = async_channel::unbounded();
    let agent = agent::start(
        APP_NAME,
        (!hidden).then_some(file.as_deref()),
        move |event| {
            let _ = send.try_send(event);
        },
    );
    let agent = match agent {
        Ok(Some(agent)) => Some(agent),
        // Ya estaba abierto y se le ha avisado.
        Ok(None) => return,
        Err(error) => {
            eprintln!("Sin bandeja ni atajo: {error:#}");
            // Escondido no habría forma de abrirlo.
            hidden = false;
            None
        }
    };

    let windowing = if hidden {
        WindowingRequest::Headless
    } else {
        WindowingRequest::Windowed(GraphicalEnvironment::detect())
    };
    gpui_platform::application()
        .with_assets(assets::Icons)
        .with_quit_mode(QuitMode::Explicit)
        .with_windowing(windowing)
        .run(move |cx: &mut App| {
            cx.background_spawn(async { nibshot_win::temp::clean_old() })
                .detach();
            background::release_graphics_when_closed(cx);
            let editor = cx.new(|cx| editor::Editor::new(file, agent, cx));
            cx.spawn(async move |cx| background::listen(events, editor, !hidden, cx).await)
                .detach();
        });
}
