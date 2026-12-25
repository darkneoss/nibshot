//! Prepara para la pantalla la imagen y sus anotaciones, reutilizando lo que no cambió.

use std::sync::Arc;

use fast_image_resize as fir;
use gpui::{Bounds, Pixels, RenderImage, Window, point, px, size};
use image::RgbaImage;
use nibshot_core::{Annotation, Document, Frame, Point, render};

const PADDING: f32 = 36.0;

#[derive(Default)]
pub struct Canvas {
    base: Option<Base>,
    sprites: Vec<CachedSprite>,
    view: Option<View>,
}

struct Base {
    source: Arc<RgbaImage>,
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
    frame: Frame,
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
        let frame = document.frame();
        let (iw, ih) = (frame.width, frame.height);
        let area_w = (f32::from(area.size.width) - PADDING * 2.0).max(1.0) * dpi;
        let area_h = (f32::from(area.size.height) - PADDING * 2.0).max(1.0) * dpi;
        let scale = (area_w / iw as f32).min(area_h / ih as f32).min(1.0);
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
            let whole = (iw, ih) == source.dimensions();
            let image = if whole {
                resize(source, out)
            } else {
                let crop = image::imageops::crop_imm(&**source, frame.x, frame.y, iw, ih);
                resize(&crop.to_image(), out)
            };
            self.base = Some(Base {
                source: source.clone(),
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
