//! Un video recién grabado: se ve, se copia, se guarda y se arrastra, pero no se edita.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui::{Context, RenderImage, Window};
use image::RgbaImage;
use nibshot_win::agent::Recording;
use nibshot_win::lang::t;
use nibshot_win::{temp, tr};

use crate::canvas::{resize, to_gpui};
use crate::editor::{Editor, hwnd};

pub struct Video {
    /// En la carpeta de temporales; se conserva un día.
    pub path: PathBuf,
    /// Del primer cuadro.
    pub thumbnail: RgbaImage,
    pub picture: Arc<RenderImage>,
    /// Tamaño del video, en píxeles.
    pub size: (u32, u32),
    length: Duration,
    bytes: u64,
    /// Ya se copió, guardó o arrastró: no hace falta conservarlo al cerrar.
    pub delivered: bool,
}

/// La muestra del editor no necesita más.
const PICTURE_SIDE: f32 = 1400.0;

impl Video {
    pub fn new(recording: Recording) -> Self {
        let size = recording.poster.dimensions();
        let scale = (PICTURE_SIDE / size.0.max(size.1) as f32).min(1.0);
        let side = |v: u32| ((v as f32 * scale).round() as u32).max(1);
        Self {
            thumbnail: crate::editor::thumbnail(&recording.poster),
            picture: to_gpui(resize(&recording.poster, (side(size.0), side(size.1)))),
            size,
            length: recording.length,
            bytes: std::fs::metadata(&recording.path).map_or(0, |m| m.len()),
            path: recording.path,
            delivered: false,
        }
    }

    pub fn length(&self) -> String {
        let seconds = self.length.as_secs_f32().round() as u32;
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }

    pub fn weight(&self) -> String {
        tr!("{:.1} MB", "{:.1} MB", self.bytes as f64 / 1e6)
    }
}

impl Editor {
    pub(crate) fn play(&mut self, cx: &mut Context<Self>) {
        if let Some(video) = &self.video {
            cx.open_with_system(&video.path);
        }
    }

    /// Anota que ese video ya está en otro sitio. Puede no ser ya el que se ve.
    pub(crate) fn video_delivered(&mut self, path: &Path) {
        for video in self.videos().filter(|video| video.path == path) {
            video.delivered = true;
        }
    }

    /// Copia el archivo: se puede pegar en un chat o en una carpeta.
    pub(crate) fn copy_video(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(video), Some(hwnd)) = (&self.video, hwnd(window)) else {
            return;
        };
        let copied = video.path.clone();
        let name = self.full_name();
        let result = temp::renamed(&copied, &name)
            .and_then(|path| nibshot_win::clipboard::copy_file(hwnd, &path));
        if result.is_ok() {
            self.video_delivered(&copied);
        }
        match result {
            Ok(()) if self.settings.close_on_copy && self.agent.is_some() => {
                // Cerrar desde aquí mismo confundiría a GPUI: un turno después.
                cx.spawn_in(window, async move |this, cx| {
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.hide(window, cx);
                        window.remove_window();
                    });
                })
                .detach();
            }
            Ok(()) => self.say(t("Video copiado", "Video copied"), cx),
            Err(e) => self.say(tr!("No se pudo copiar: {e:#}", "Couldn't copy: {e:#}"), cx),
        }
    }
}
