//! Guardar sola una copia de cada captura, si se pide en Preferencias.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use anyhow::{Context as _, Result};
use gpui::{AppContext, Context, PathPromptOptions};
use nibshot_core::Document;
use nibshot_core::export::{self, Format};
use nibshot_win::lang::t;
use nibshot_win::tr;

use crate::editor::Editor;

/// La copia de una captura. Si se sigue editando se actualiza el mismo archivo.
#[derive(Default)]
pub(crate) struct Kept {
    /// Se sabe al escribirla por primera vez.
    place: Arc<OnceLock<(PathBuf, Format)>>,
    /// Lo último que se mandó escribir.
    saved: Option<Document>,
}

enum Content {
    Image(Box<Document>, Format),
    Video(PathBuf),
}

/// Un nombre que no pise nada: `nombre.png`, `nombre (2).png`…
fn free_path(folder: &Path, name: &str, extension: &str) -> PathBuf {
    let plain = folder.join(format!("{name}.{extension}"));
    std::iter::once(plain)
        .chain((2..).map(|n| folder.join(format!("{name} ({n}).{extension}"))))
        .find(|path| !path.exists())
        .unwrap_or_default()
}

fn write(
    content: &Content,
    folder: &Path,
    name: &str,
    place: &OnceLock<(PathBuf, Format)>,
) -> Result<()> {
    let (extension, format) = match content {
        Content::Image(_, format) => (format.extension(), *format),
        Content::Video(_) => ("mp4", Format::Png),
    };
    let new_place = || (free_path(folder, name, extension), format);
    let (path, format) = place.get().cloned().unwrap_or_else(new_place);
    std::fs::create_dir_all(path.parent().context("carpeta")?)?;
    // Aparte y de golpe: si algo falla no queda una imagen a medias.
    let draft = path.with_extension("tmp");
    let done = match content {
        Content::Image(document, _) => export::encode(export::flatten(document), format)
            .and_then(|bytes| Ok(std::fs::write(&draft, bytes)?)),
        Content::Video(video) => std::fs::copy(video, &draft).map(drop).map_err(Into::into),
    };
    if let Err(e) = done.and_then(|()| Ok(std::fs::rename(&draft, &path)?)) {
        let _ = std::fs::remove_file(&draft);
        return Err(e);
    }
    let _ = place.set((path, format));
    Ok(())
}

impl Editor {
    /// Guarda la captura actual como está ahora, si hace falta.
    pub(crate) fn keep_copy(&mut self, cx: &mut Context<Self>) {
        if !self.settings.keep_copies || self.kept.is_none() {
            return;
        }
        // Lo que se iba a tapar se guarda tapado.
        self.finish_pending(cx);
        let Some(folder) = self.settings.copies_folder() else {
            return;
        };
        let folder = folder.join(nibshot_win::month());
        let name = self.file_name.clone();
        let format = self.settings.format();
        let Some(kept) = &mut self.kept else { return };
        let content = if let Some(video) = &self.video {
            if kept.place.get().is_some() {
                return;
            }
            Content::Video(video.path.clone())
        } else if let Some(document) = &self.document {
            let saved = kept.saved.as_ref();
            if saved.is_some_and(|saved| saved.shows_the_same(document)) {
                return;
            }
            kept.saved = Some(document.clone());
            Content::Image(Box::new(document.clone()), format)
        } else {
            return;
        };
        let place = kept.place.clone();
        // De una en una: la segunda copia de una captura necesita el sitio de la primera.
        let previous = self.copying.take();
        self.copying = Some(cx.spawn(async move |this, cx| {
            if let Some(previous) = previous {
                previous.await;
            }
            let (content, place, result) = cx
                .background_spawn(async move {
                    let result = write(&content, &folder, &name, &place);
                    (content, place, result)
                })
                .await;
            let _ = this.update(cx, |this, cx| match (result, content) {
                (Ok(()), Content::Video(video)) => {
                    this.video_delivered(&video);
                    if this.window_closed {
                        this.forget_delivered();
                    }
                }
                (Ok(()), _) => {}
                (Err(e), _) => {
                    if let Some(kept) = &mut this.kept
                        && Arc::ptr_eq(&kept.place, &place)
                    {
                        // Que se intente otra vez a la próxima.
                        kept.saved = None;
                    }
                    this.copy_failed(format!("{e:#}"), cx);
                }
            });
        }));
    }

    fn copy_failed(&mut self, error: String, cx: &mut Context<Self>) {
        let title = t(
            "No se pudo guardar la copia de la captura",
            "Couldn't save the copy of the capture",
        );
        match self.agent {
            // Sin ventana solo se puede avisar desde la bandeja.
            Some(agent) if self.window_closed => cx
                .background_spawn(async move { agent.notify(title, &error) })
                .detach(),
            _ => self.say(format!("{title}: {error}"), cx),
        }
    }

    /// Suelta el video que ya está en otro sitio.
    pub(crate) fn forget_delivered(&mut self) {
        self.video.take_if(|video| video.delivered);
        if self.video.is_none() && self.document.is_none() {
            self.kept = None;
        }
    }

    pub(crate) fn toggle_copies(&mut self, cx: &mut Context<Self>) {
        self.set(|s| s.keep_copies = !s.keep_copies, cx);
    }

    pub(crate) fn choose_copies_folder(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| {
                    this.set(|s| s.copies_folder = Some(path), cx);
                });
            }
        })
        .detach();
    }

    pub(crate) fn open_copies_folder(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.settings.copies_folder() else {
            return;
        };
        match std::fs::create_dir_all(&folder) {
            Ok(()) => cx.open_with_system(&folder),
            Err(e) => self.say(tr!("No se pudo abrir: {e}", "Couldn't open it: {e}"), cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    #[test]
    fn a_capture_has_one_file_and_never_replaces_others() {
        let folder = std::env::temp_dir().join(format!("nibshot-copias-{}", std::process::id()));
        let month = folder.join("2026-12");
        let picture = |shade| {
            let image = RgbaImage::from_pixel(8, 8, Rgba([shade, 0, 0, 255]));
            Content::Image(Box::new(Document::new(image)), Format::Png)
        };
        let shade = |name: &str| {
            let image = image::open(month.join(name)).unwrap().to_rgba8();
            image.get_pixel(0, 0).0[0]
        };
        let (first, second) = (OnceLock::new(), OnceLock::new());
        write(&picture(10), &month, "Captura ñ", &first).unwrap();
        write(&picture(20), &month, "Captura ñ", &second).unwrap();
        // La primera se siguió editando: se actualiza la suya, aunque cambie el nombre.
        write(&picture(30), &month, "Otro", &first).unwrap();
        assert_eq!(shade("Captura ñ.png"), 30);
        assert_eq!(shade("Captura ñ (2).png"), 20);

        let missing = Content::Video(folder.join("no-existe.mp4"));
        let place = OnceLock::new();
        assert!(write(&missing, &month, "Video", &place).is_err());
        assert!(place.get().is_none());
        assert_eq!(std::fs::read_dir(&month).unwrap().count(), 2);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
