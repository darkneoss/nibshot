//! Prepara para la pantalla la imagen y sus anotaciones, reutilizando lo que no cambió.

use std::sync::Arc;

use fast_image_resize as fir;
use gpui::{Bounds, Pixels, RenderImage, Window, point, px, size};
use image::RgbaImage;
use nibshot_core::{Annotation, Document, Frame, Point, render};

const PADDING: f32 = 36.0;

/// Encajada a menos de este tamaño, una captura larga no se lee: mejor a lo ancho.
const TOO_SMALL: f32 = 0.3;
const MAX_ZOOM: f32 = 8.0;
/// Ancho de la franja donde se agarra la barra de desplazamiento.
const BAR: f32 = 16.0;

#[derive(Default)]
pub struct Canvas {
    base: Option<Base>,
    sprites: Vec<CachedSprite>,
    view: Option<View>,
    /// Zoom elegido por el usuario; `None` es el automático.
    chosen: Option<f32>,
    /// Punto de la imagen en el centro de la vista.
    center: Point,
}

struct Base {
    source: Arc<RgbaImage>,
    /// La imagen con su recorte; la vista puede ser solo una parte.
    whole: Frame,
    view: render::View,
    image: Arc<RenderImage>,
}

struct CachedSprite {
    annotation: Annotation,
    number: usize,
    picture: Option<(Arc<RenderImage>, Placement)>,
}

/// Posición (x, y, ancho, alto) relativa a la imagen base.
type Placement = (i32, i32, u32, u32);

pub type Picture = (Arc<RenderImage>, Bounds<Pixels>);

/// Dónde quedó la imagen en la ventana.
#[derive(Clone, Copy)]
struct View {
    bounds: Bounds<Pixels>,
    /// Píxeles de la imagen por cada píxel lógico de la ventana.
    ratio: f32,
    /// Tamaño en pantalla respecto al real; 1.0 es 100 %.
    zoom: f32,
    /// La parte de la imagen que se ve.
    frame: Frame,
    whole: Frame,
    /// Zoom con el que cabe entera.
    fit: f32,
    area: Bounds<Pixels>,
}

/// Parte de un lado de la imagen que se ve: dónde empieza y cuánto mide.
/// `start` y `size` son los del lado completo; `room`, lo que cabe.
fn visible(start: u32, size: u32, room: f32, center: f32) -> (u32, u32) {
    let shown = (room.floor().max(1.0) as u32).min(size);
    let first = (center - shown as f32 / 2.0).round();
    let first = first.clamp(start as f32, (start + size - shown) as f32);
    (first as u32, shown)
}

/// El zoom con el que se abre una imagen.
fn automatic(fit: f32, fit_width: f32) -> f32 {
    if fit < TOO_SMALL && fit_width > fit {
        fit_width
    } else {
        fit
    }
}

impl Canvas {
    pub fn contains(&self, p: gpui::Point<Pixels>) -> bool {
        self.view.is_some_and(|v| v.bounds.contains(&p))
    }

    pub fn to_image(&self, p: gpui::Point<Pixels>) -> Option<Point> {
        let view = self.view?;
        let local = p - view.bounds.origin;
        Some(Point::new(
            view.frame.x as f32 + f32::from(local.x) * view.ratio,
            view.frame.y as f32 + f32::from(local.y) * view.ratio,
        ))
    }

    pub fn to_window(&self, p: Point) -> Option<gpui::Point<Pixels>> {
        let view = self.view?;
        Some(
            view.bounds.origin
                + point(
                    px((p.x - view.frame.x as f32) / view.ratio),
                    px((p.y - view.frame.y as f32) / view.ratio),
                ),
        )
    }

    /// Píxeles de la imagen que ocupa una distancia en pantalla.
    pub fn length(&self, pixels: f32) -> f32 {
        pixels * self.view.map_or(1.0, |v| v.ratio)
    }

    pub fn zoom(&self) -> Option<f32> {
        self.view.map(|v| v.zoom)
    }

    /// Si se puede alejar y acercar más.
    pub fn zoom_room(&self) -> (bool, bool) {
        self.view
            .map_or((false, false), |v| (v.zoom > v.fit, v.zoom < MAX_ZOOM))
    }

    /// Si hay partes de la imagen que no se ven.
    pub fn is_partial(&self) -> bool {
        self.view.is_some_and(|v| v.frame != v.whole)
    }

    /// Mueve la vista para que el punto `held` de la imagen quede bajo el ratón.
    pub fn hold(&mut self, held: Point, mouse: gpui::Point<Pixels>) {
        if let (Some(now), Some(View { frame, .. })) = (self.to_image(mouse), self.view)
            && self.is_partial()
        {
            // Desde lo que está dibujado: pueden llegar varios movimientos por fotograma.
            self.center.x = frame.x as f32 + frame.width as f32 / 2.0 + held.x - now.x;
            self.center.y = frame.y as f32 + frame.height as f32 / 2.0 + held.y - now.y;
        }
    }

    /// Mueve la vista, en píxeles lógicos. Devuelve si había hacia dónde.
    pub fn scroll(&mut self, dx: f32, dy: f32) -> bool {
        let Some(view) = self.view else { return false };
        if view.frame == view.whole {
            return false;
        }
        self.center.x += dx * view.ratio;
        self.center.y += dy * view.ratio;
        true
    }

    /// Una pantalla arriba o abajo, menos un poco para no perder el hilo.
    pub fn page(&mut self, pages: f32) -> bool {
        let height = self.view.map_or(0.0, |v| f32::from(v.bounds.size.height));
        self.scroll(0.0, pages * height * 0.9)
    }

    /// Cambia el zoom dejando quieto el punto de debajo de `at`.
    pub fn zoom_at(&mut self, factor: f32, at: Option<gpui::Point<Pixels>>) {
        let Some(view) = self.view else { return };
        let smallest = view.fit;
        // Puede haber un cambio anterior que todavía no se ha dibujado.
        let before = self.chosen.unwrap_or(view.zoom);
        let zoom = (before * factor).clamp(smallest, MAX_ZOOM.max(smallest));
        // Que al pasar cerca del tamaño real se quede en él.
        let crosses = (before - 1.0) * (zoom - 1.0) < 0.0;
        let zoom = if crosses { 1.0 } else { zoom };
        let still = at.map_or(self.center, |p| {
            let away = p - view.bounds.center();
            let ratio = view.ratio * view.zoom / before;
            Point::new(
                self.center.x + f32::from(away.x) * ratio,
                self.center.y + f32::from(away.y) * ratio,
            )
        });
        let ratio = before / zoom;
        self.center.x = still.x + (self.center.x - still.x) * ratio;
        self.center.y = still.y + (self.center.y - still.y) * ratio;
        self.chosen = Some(zoom);
    }

    /// `true`: que se vea entera. `false`: tamaño real.
    pub fn zoom_to_fit(&mut self, fit: bool) {
        let Some(view) = self.view else { return };
        self.chosen = Some(if fit { view.fit } else { 1.0 });
    }

    /// Pasa de verla entera a tamaño real y al revés.
    pub fn toggle_fit(&mut self) {
        let whole = self.view.is_some_and(|v| v.zoom == v.fit);
        self.zoom_to_fit(!whole);
    }

    /// La barra de desplazamiento vertical, si hace falta: carril y tirador.
    pub fn bar(&self) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
        let view = self.view?;
        if view.frame.height == view.whole.height {
            return None;
        }
        let track = Bounds {
            origin: point(view.area.right() - px(BAR), view.area.top() + px(4.)),
            size: size(px(BAR), view.area.size.height - px(8.)),
        };
        let total = view.whole.height as f32;
        let length = (track.size.height * (view.frame.height as f32 / total)).max(px(32.));
        let hidden = (view.whole.height - view.frame.height) as f32;
        let along = (view.frame.y - view.whole.y) as f32 / hidden;
        let thumb = Bounds {
            origin: point(
                track.left() + px(5.),
                track.top() + (track.size.height - length) * along,
            ),
            size: size(px(6.), length),
        };
        Some((track, thumb))
    }

    /// Lleva el tirador a la altura del ratón.
    pub fn drag_bar(&mut self, y: Pixels) {
        let (Some(view), Some((track, thumb))) = (self.view, self.bar()) else {
            return;
        };
        let free = track.size.height - thumb.size.height;
        let along = (y - track.top() - thumb.size.height / 2.) / free;
        let hidden = (view.whole.height - view.frame.height) as f32;
        self.center.y =
            view.whole.y as f32 + along.clamp(0.0, 1.0) * hidden + view.frame.height as f32 / 2.0;
    }

    /// Lo que hay que pintar, de abajo arriba.
    pub fn prepare(
        &mut self,
        document: &Document,
        items: &[(Annotation, usize)],
        area: Bounds<Pixels>,
        window: &mut Window,
    ) -> Vec<Picture> {
        // Se trabaja en píxeles reales de la pantalla para que nada salga borroso.
        let dpi = window.scale_factor();
        let source = document.image();
        let whole = document.frame();
        let same = |b: &Base| b.whole == whole && Arc::ptr_eq(&b.source, source);
        if !self.base.as_ref().is_some_and(same) {
            // Otra imagen u otro recorte: empezar por arriba.
            self.chosen = None;
            self.center = Point::new(whole.x as f32 + whole.width as f32 / 2.0, whole.y as f32);
        }
        let area_w = (f32::from(area.size.width) - PADDING * 2.0).max(1.0) * dpi;
        let area_h = (f32::from(area.size.height) - PADDING * 2.0).max(1.0) * dpi;
        let fit_width = (area_w / whole.width as f32).min(1.0);
        let fit = fit_width.min(area_h / whole.height as f32);
        // Si se veía entera, que siga entera al cambiar el tamaño de la ventana.
        let was_whole = self.view.is_some_and(|v| self.chosen == Some(v.fit));
        if let Some(chosen) = &mut self.chosen {
            *chosen = if was_whole { fit } else { chosen.max(fit) };
        }
        let scale = self.chosen.unwrap_or_else(|| automatic(fit, fit_width));
        // Solo se prepara lo que se ve: una captura larga entera no cabe en la gráfica.
        // El medio píxel evita que falte una fila por el redondeo cuando cabe justa.
        let (x, width) = visible(whole.x, whole.width, area_w / scale + 0.5, self.center.x);
        let (y, height) = visible(whole.y, whole.height, area_h / scale + 0.5, self.center.y);
        let frame = Frame {
            x,
            y,
            width,
            height,
        };
        let (iw, ih) = (width, height);
        self.center = Point::new(
            x as f32 + width as f32 / 2.0,
            y as f32 + height as f32 / 2.0,
        );
        let out = (
            ((iw as f32 * scale).round() as u32).max(1),
            ((ih as f32 * scale).round() as u32).max(1),
        );
        let center = area.center();
        let x = (f32::from(center.x) * dpi - out.0 as f32 / 2.0).round();
        let y = (f32::from(center.y) * dpi - out.1 as f32 / 2.0).round();
        let place = |dx: i32, dy: i32, w: u32, h: u32| Bounds {
            origin: point(px((x + dx as f32) / dpi), px((y + dy as f32) / dpi)),
            size: size(px(w as f32 / dpi), px(h as f32 / dpi)),
        };
        let bounds = place(0, 0, out.0, out.1);
        self.view = Some(View {
            bounds,
            ratio: dpi / scale,
            zoom: scale,
            frame,
            whole,
            fit,
            area,
        });

        let view = render::View {
            frame,
            scale,
            output: out,
        };
        let fresh = self
            .base
            .as_ref()
            .is_some_and(|b| b.view == view && Arc::ptr_eq(&b.source, source));
        if !fresh {
            if let Some(old) = self.base.take() {
                let _ = window.drop_image(old.image);
            }
            // Todo depende de la imagen y del encuadre: hay que volver a dibujarlo.
            for old in self.sprites.drain(..) {
                release(old, window);
            }
            let image = if (iw, ih) == source.dimensions() {
                resize(source, out)
            } else {
                let crop = image::imageops::crop_imm(&**source, frame.x, frame.y, iw, ih);
                resize(&crop.to_image(), out)
            };
            self.base = Some(Base {
                source: source.clone(),
                whole,
                view,
                image: to_gpui(image),
            });
        }

        for old in self.sprites.drain(items.len().min(self.sprites.len())..) {
            release(old, window);
        }
        for (i, (annotation, number)) in items.iter().enumerate() {
            if let Some(cached) = self.sprites.get(i)
                && cached.annotation == *annotation
                && cached.number == *number
            {
                continue;
            }
            let picture = render::sprite(annotation, *number, source, &view).map(|s| {
                let (w, h) = s.image.dimensions();
                (to_gpui(s.image), (s.x, s.y, w, h))
            });
            let new = CachedSprite {
                annotation: annotation.clone(),
                number: *number,
                picture,
            };
            if i < self.sprites.len() {
                release(std::mem::replace(&mut self.sprites[i], new), window);
            } else {
                self.sprites.push(new);
            }
        }

        let base = self.base.iter().map(|b| (b.image.clone(), bounds));
        let sprites = self.sprites.iter().filter_map(|s| s.picture.as_ref());
        base.chain(sprites.map(|(image, (x, y, w, h))| (image.clone(), place(*x, *y, *w, *h))))
            .collect()
    }
}

fn release(sprite: CachedSprite, window: &mut Window) {
    if let Some((image, _)) = sprite.picture {
        let _ = window.drop_image(image);
    }
}

/// GPUI espera los colores en orden BGRA.
pub fn to_gpui(mut image: RgbaImage) -> Arc<RenderImage> {
    for p in image.pixels_mut() {
        p.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(image)]))
}

pub fn resize(source: &RgbaImage, (w, h): (u32, u32)) -> RgbaImage {
    if source.dimensions() == (w, h) {
        return source.clone();
    }
    let options = fir::ResizeOptions::new()
        .resize_alg(fir::ResizeAlg::Convolution(fir::FilterType::CatmullRom));
    let mut out = fir::images::Image::new(w, h, fir::PixelType::U8x4);
    let (sw, sh) = source.dimensions();
    fir::images::ImageRef::new(sw, sh, source.as_raw(), fir::PixelType::U8x4)
        .ok()
        .and_then(|src| {
            fir::Resizer::new()
                .resize(&src, &mut out, Some(&options))
                .ok()
        })
        .and_then(|()| RgbaImage::from_raw(w, h, out.into_vec()))
        .unwrap_or_else(|| {
            image::imageops::resize(source, w, h, image::imageops::FilterType::Triangle)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_visible_part_is_shown() {
        // Cabe entera: el centro da igual.
        assert_eq!(visible(10, 200, 200.5, 9999.0), (10, 200));
        // No cabe: arriba, en medio y abajo, sin salirse.
        assert_eq!(visible(0, 5000, 700.0, 0.0), (0, 700));
        assert_eq!(visible(0, 5000, 700.0, 2500.0), (2150, 700));
        assert_eq!(visible(0, 5000, 700.0, 9999.0), (4300, 700));
        assert_eq!(visible(100, 1000, 0.2, 0.0), (100, 1));
    }

    #[test]
    fn zooming_keeps_the_point_under_the_mouse() {
        let whole = Frame {
            x: 0,
            y: 0,
            width: 1000,
            height: 5000,
        };
        let area = Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(500.), px(500.)),
        };
        let mut canvas = Canvas {
            center: Point::new(500.0, 2000.0),
            view: Some(View {
                bounds: area,
                ratio: 2.0,
                zoom: 0.5,
                frame: Frame {
                    y: 1500,
                    height: 1000,
                    ..whole
                },
                whole,
                fit: 0.1,
                area,
            }),
            ..Default::default()
        };
        // La esquina de arriba es el punto (0, 1500) de la imagen.
        canvas.zoom_at(1.6, Some(area.origin));
        let zoom = canvas.chosen.unwrap();
        assert_eq!(zoom, 0.8);
        let left_top = |half: f32| (canvas.center.x - half, canvas.center.y - half);
        let (x, y) = left_top(250.0 / zoom);
        assert!(x.abs() < 0.01 && (y - 1500.0).abs() < 0.01);
        // Ni más pequeña que entera, ni pasar de largo el tamaño real.
        canvas.zoom_at(0.001, None);
        assert_eq!(canvas.chosen, Some(0.1));
        canvas.zoom_at(2.0, None);
        assert_eq!(canvas.chosen, Some(0.2));
        canvas.zoom_at(7.0, None);
        assert_eq!(canvas.chosen, Some(1.0));
    }

    #[test]
    fn the_held_point_follows_the_mouse() {
        let whole = Frame {
            x: 0,
            y: 0,
            width: 1000,
            height: 1000,
        };
        let area = Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(400.), px(400.)),
        };
        let view = |frame| View {
            bounds: area,
            ratio: 0.5,
            zoom: 2.0,
            frame,
            whole,
            fit: 0.4,
            area,
        };
        let part = Frame {
            x: 300,
            y: 300,
            width: 200,
            height: 200,
        };
        let mut canvas = Canvas {
            center: Point::new(400.0, 400.0),
            view: Some(view(part)),
            ..Default::default()
        };
        let held = canvas.to_image(point(px(200.), px(200.))).unwrap();
        // Dos movimientos antes de volver a dibujar: cuenta solo el último.
        canvas.hold(held, point(px(230.), px(190.)));
        canvas.hold(held, point(px(260.), px(180.)));
        assert_eq!((canvas.center.x, canvas.center.y), (370.0, 410.0));
        // Si ya se ve entera no hay nada que mover.
        canvas.view = Some(view(whole));
        canvas.hold(held, point(px(0.), px(0.)));
        assert_eq!((canvas.center.x, canvas.center.y), (370.0, 410.0));
    }

    #[test]
    fn long_captures_open_readable() {
        assert_eq!(automatic(0.05, 0.9), 0.9);
        assert_eq!(automatic(0.6, 1.0), 0.6);
        // Una imagen enorme pero apaisada se sigue viendo entera.
        assert_eq!(automatic(0.1, 0.1), 0.1);
    }
}
