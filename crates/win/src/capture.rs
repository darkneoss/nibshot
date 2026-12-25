//! Elegir con el ratón un trozo de la pantalla congelada, en todos los monitores a la vez.

use std::cell::RefCell;
use std::sync::Once;

use anyhow::{Context, Result, ensure};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{BOOL, HSTRING, w};

const ACCENT: COLORREF = COLORREF(0x0038B9FF);
const INK: COLORREF = COLORREF(0x00372E2A);
const WHITE: COLORREF = COLORREF(0x00FFFFFF);
const HINT: [&str; 2] = [
    "Arrastra una zona o haz clic en una ventana   ·   Intro: toda la pantalla   ·   Rueda: lupa   ·   E: ejes   ·   Esc: cancelar",
    "Drag an area or click a window   ·   Enter: whole screen   ·   Wheel: magnifier   ·   E: crosshair   ·   Esc: cancel",
];

/// Menos que esto fue un clic, no un arrastre.
const MIN_SIDE: i32 = 4;

/// Píxeles que enseña la lupa a lo ancho en cada tamaño; impares, para que haya uno en el centro.
/// El primero es sin lupa.
const LENSES: [i32; 6] = [0, 9, 13, 19, 25, 31];

/// Letra de la ficha de color, respecto a la de las etiquetas.
const INFO_SCALE: f32 = 0.82;

/// Largo de cada trazo de los ejes y del marco.
const DASH: i32 = 4;

/// Cada cuánto avanzan los trazos un píxel, en milisegundos.
const DASH_TIME: u32 = 40;

/// Tecla que enciende y apaga los ejes.
const AXES_KEY: usize = b'E' as usize;

/// Ayudas al apuntar. Se cambian durante la captura y se recuerdan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Aids {
    /// Tamaño de la lupa; 0 es sin lupa.
    pub lens: u8,
    /// Líneas de lado a lado del monitor que se cruzan en el ratón.
    pub axes: bool,
}

impl Default for Aids {
    fn default() -> Self {
        Self {
            lens: 2,
            axes: true,
        }
    }
}

impl Aids {
    pub fn is_valid(&self) -> bool {
        usize::from(self.lens) < LENSES.len()
    }

    fn resize_lens(&mut self, steps: i32) {
        let largest = LENSES.len() as i32 - 1;
        self.lens = (i32::from(self.lens) + steps).clamp(0, largest) as u8;
    }
}

/// Una imagen en memoria sobre la que Windows puede dibujar.
struct Bitmap {
    dc: HDC,
    handle: HBITMAP,
    previous: HGDIOBJ,
    pixels: *mut u32,
    width: i32,
    height: i32,
}

impl Bitmap {
    fn new(width: i32, height: i32) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negativo: la primera fila es la de arriba.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = std::ptr::null_mut();
        unsafe {
            let handle = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut pixels, None, 0)?;
            let dc = CreateCompatibleDC(None);
            let previous = SelectObject(dc, handle.into());
            Ok(Self {
                dc,
                handle,
                previous,
                pixels: pixels.cast(),
                width,
                height,
            })
        }
    }

    fn pixels(&mut self) -> &mut [u32] {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.pixels, (self.width * self.height) as usize)
        }
    }

    fn crop(&mut self, area: RECT) -> RgbaImage {
        let stride = self.width as usize;
        let (left, top) = (area.left as usize, area.top as usize);
        let pixels = self.pixels();
        RgbaImage::from_fn(width(&area) as u32, height(&area) as u32, |x, y| {
            let [b, g, r, _] =
                pixels[(top + y as usize) * stride + left + x as usize].to_le_bytes();
            image::Rgba([r, g, b, 255])
        })
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.handle.into());
        }
    }
}

fn width(r: &RECT) -> i32 {
    r.right - r.left
}

fn height(r: &RECT) -> i32 {
    r.bottom - r.top
}

/// Rectángulo entre dos píxeles, ambos incluidos.
fn between(a: POINT, b: POINT) -> RECT {
    RECT {
        left: a.x.min(b.x),
        top: a.y.min(b.y),
        right: a.x.max(b.x) + 1,
        bottom: a.y.max(b.y) + 1,
    }
}

fn intersection(a: RECT, b: RECT) -> RECT {
    let left = a.left.max(b.left);
    let top = a.top.max(b.top);
    RECT {
        left,
        top,
        right: a.right.min(b.right).max(left),
        bottom: a.bottom.min(b.bottom).max(top),
    }
}

/// Mezcla dos colores `0x00RRGGBB`.
fn mix(a: u32, b: u32, amount: f32) -> u32 {
    let t = (amount * 256.0) as u32;
    let channel = |shift: u32| {
        let (a, b) = ((a >> shift) & 0xFF, (b >> shift) & 0xFF);
        ((a * (256 - t) + b * t) >> 8) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// Windows escribe estos colores al revés que los píxeles de una imagen.
trait Swapped {
    fn swapped(self) -> u32;
}

impl Swapped for COLORREF {
    fn swapped(self) -> u32 {
        self.0.swap_bytes() >> 8
    }
}

fn contains(r: &RECT, p: POINT) -> bool {
    (r.left..r.right).contains(&p.x) && (r.top..r.bottom).contains(&p.y)
}

fn grown(r: RECT, by: i32) -> RECT {
    RECT {
        left: r.left - by,
        top: r.top - by,
        right: r.right + by,
        bottom: r.bottom + by,
    }
}

/// Sitio de la lupa y de la ficha que lleva debajo.
struct Lens {
    circle: RECT,
    card: RECT,
    all: RECT,
}

struct Overlay {
    /// Esquina del conjunto de monitores; puede ser negativa.
    origin: POINT,
    bright: Bitmap,
    dim: Bitmap,
    /// Ventanas que se pueden elegir con un clic, la de más arriba primero.
    windows: Vec<RECT>,
    /// Donde se compone cada cuadro, para que no parpadee.
    back: Bitmap,
    aids: Aids,
    /// Giro de la rueda que aún no llega a un paso; los paneles táctiles van poco a poco.
    wheel: i32,
    /// Cuánto han avanzado los trazos.
    phase: i32,
    start: Option<POINT>,
    end: POINT,
    /// `Some(None)` es cancelado.
    result: Option<Option<RECT>>,
}

thread_local! {
    static OVERLAY: RefCell<Option<Overlay>> = const { RefCell::new(None) };
}

impl Overlay {
    fn new(mut bright: Bitmap, origin: POINT, windows: Vec<RECT>, aids: Aids) -> Result<Self> {
        let (w, h) = (bright.width, bright.height);
        let mut dim = Bitmap::new(w, h)?;
        for (to, from) in dim.pixels().iter_mut().zip(bright.pixels()) {
            // 5/8 del brillo, canal a canal.
            *to = ((*from >> 1) & 0x7F7F7F) + ((*from >> 3) & 0x1F1F1F);
        }
        Ok(Self {
            origin,
            bright,
            dim,
            windows,
            back: Bitmap::new(w, h)?,
            aids,
            wheel: 0,
            phase: 0,
            start: None,
            end: POINT::default(),
            result: None,
        })
    }

    /// La zona que se está arrastrando.
    fn selection(&self) -> Option<RECT> {
        let area = between(self.start?, self.end);
        (width(&area) >= MIN_SIDE && height(&area) >= MIN_SIDE).then_some(area)
    }

    /// Lo que se capturaría al soltar: la zona o la ventana bajo el ratón.
    fn target(&self) -> Option<RECT> {
        let under = || self.windows.iter().find(|r| contains(r, self.end)).copied();
        self.selection().or_else(under)
    }

    /// Lo que dice la lupa del píxel señalado y el hueco que necesita.
    fn pixel_info(&mut self) -> (u32, [String; 3]) {
        let (w, h) = (self.bright.width, self.bright.height);
        let (x, y) = (self.end.x.clamp(0, w - 1), self.end.y.clamp(0, h - 1));
        let color = self.bright.pixels()[(y * w + x) as usize] & 0xFF_FFFF;
        let [_, r, g, b] = color.to_be_bytes();
        let lines = [
            format!("RGB  {r}, {g}, {b}"),
            format!("#{color:06X}"),
            format!("X {}  Y {}", x + self.origin.x, y + self.origin.y),
        ];
        (color, lines)
    }

    /// Ancho del texto más largo que puede salir en la ficha: así no baila al mover el ratón.
    fn info_width(&self, scale: f32) -> i32 {
        let widest = |from: i32, size: i32| {
            let ends = [from, from + size - 1].map(|v| v.to_string());
            let [a, b] = ends;
            if a.len() > b.len() { a } else { b }
        };
        let (x, y) = (
            widest(self.origin.x, self.back.width),
            widest(self.origin.y, self.back.height),
        );
        let lines = [
            "RGB  255, 255, 255".to_string(),
            "#DDDDDD".to_string(),
            format!("X {x}  Y {y}"),
        ];
        self.with_font(scale * INFO_SCALE, || {
            let width = |line: &String| {
                let (text, mut size) = (HSTRING::from(line.as_str()), SIZE::default());
                let _ = unsafe { GetTextExtentPoint32W(self.back.dc, &text, &mut size) };
                size.cx
            };
            lines.iter().map(width).max().unwrap_or_default()
        })
    }

    /// Dónde van la lupa y su ficha: junto al ratón, sin salirse del monitor.
    fn lens(&self) -> Option<Lens> {
        let across = LENSES[usize::from(self.aids.lens)];
        if across == 0 {
            return None;
        }
        let (monitor, scale) = self.monitor(self.end);
        let px = |v: f32| (v * scale).round() as i32;
        let side = across * px(8.0);
        // A la izquierda del texto va la muestra de color.
        let (card_width, card_height) = (self.info_width(scale) + px(80.0), px(66.0));
        let (w, h) = (side.max(card_width), side + px(8.0) + card_height);
        let gap = px(18.0);
        let place = |at: i32, size: i32, end: i32| {
            if at + gap + size <= end {
                at + gap
            } else {
                at - gap - size
            }
        };
        let left = place(self.end.x, w, monitor.right);
        let top = place(self.end.y, h, monitor.bottom).max(monitor.top);
        let rect = |left, top, width, height| RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };
        Some(Lens {
            circle: rect(left + (w - side) / 2, top, side, side),
            card: rect(
                left + (w - card_width) / 2,
                top + h - card_height,
                card_width,
                card_height,
            ),
            all: rect(left, top, w, h),
        })
    }

    /// Color y posición del píxel señalado.
    fn paint_card(&mut self, scale: f32) {
        let Some(Lens { card, .. }) = self.lens() else {
            return;
        };
        let (color, lines) = self.pixel_info();
        let px = |v: f32| (v * scale).round() as i32;
        self.fill(card, INK);
        let inside = grown(card, -px(8.0));
        let sample = RECT {
            right: inside.left + height(&inside),
            ..inside
        };
        self.fill(sample, WHITE);
        self.fill(grown(sample, -1), COLORREF(color.swap_bytes() >> 8));
        self.with_font(scale * INFO_SCALE, || unsafe {
            SetBkMode(self.back.dc, TRANSPARENT);
            SetTextColor(self.back.dc, WHITE);
            for (i, line) in lines.iter().enumerate() {
                let (x, y) = (
                    sample.right + px(10.0),
                    card.top + px(8.0 + 16.5 * i as f32),
                );
                let _ = TextOutW(self.back.dc, x, y, &HSTRING::from(line.as_str()));
            }
        });
    }

    /// Lupa redonda. Se pinta píxel a píxel porque Windows no suaviza los círculos.
    fn paint_lens(&mut self) {
        let Some(Lens { circle: lens, .. }) = self.lens() else {
            return;
        };
        let across = LENSES[usize::from(self.aids.lens)];
        let zoom = width(&lens) / across;
        let ring = (zoom as f32 / 4.0).max(1.5);
        let radius = width(&lens) as f32 / 2.0;
        let (w, h) = (self.back.width, self.back.height);
        let first = POINT {
            x: self.end.x - across / 2,
            y: self.end.y - across / 2,
        };
        let middle = across / 2 * zoom;
        let line = (zoom / 5).max(1);
        let source = self.bright.pixels();
        let target = self.back.pixels();
        for y in lens.top.max(0)..lens.bottom.min(h) {
            for x in lens.left.max(0)..lens.right.min(w) {
                let (dx, dy) = (x - lens.left, y - lens.top);
                let from_center = (dx as f32 + 0.5 - radius).hypot(dy as f32 + 0.5 - radius);
                let coverage = (radius - from_center).clamp(0.0, 1.0);
                if coverage == 0.0 {
                    continue;
                }
                let (sx, sy) = (first.x + dx / zoom, first.y + dy / zoom);
                let mut color = if (0..w).contains(&sx) && (0..h).contains(&sy) {
                    source[(sy * w + sx) as usize]
                } else {
                    // Más allá del borde de la pantalla no hay imagen.
                    INK.swapped()
                };
                // Cuadrícula y franjas que señalan el centro.
                let column = dx / zoom == across / 2;
                let row = dy / zoom == across / 2;
                if column != row {
                    color = mix(color, 0xC8_DCE6, 0.45);
                }
                if dx % zoom == 0 || dy % zoom == 0 {
                    color = mix(color, 0, 0.35);
                }
                // El píxel central, enmarcado por fuera.
                let outside = |d: i32| (middle - d).max(d - (middle + zoom - 1)).max(0);
                if (1..=line).contains(&outside(dx).max(outside(dy))) {
                    color = ACCENT.swapped();
                }
                let border = (from_center - (radius - ring - 1.0)).clamp(0.0, 1.0);
                color = mix(color, WHITE.swapped(), border);
                let pixel = &mut target[(y * w + x) as usize];
                *pixel = mix(*pixel, color, coverage);
            }
        }
    }

    fn axes(&self) -> [RECT; 2] {
        let monitor = self.monitor(self.end).0;
        let POINT { x, y } = self.end;
        let vertical = RECT {
            left: x,
            right: x + 1,
            ..monitor
        };
        let horizontal = RECT {
            top: y,
            bottom: y + 1,
            ..monitor
        };
        [vertical, horizontal]
    }

    /// Traza una línea fina a rayas que avanzan, claras y oscuras para verse sobre cualquier fondo.
    /// `offset` es por dónde va el dibujo de rayas; `forward`, hacia dónde se mueven.
    fn dashes(&mut self, line: RECT, offset: i32, forward: bool) {
        let (w, h) = (self.back.width, self.back.height);
        let phase = if forward { -self.phase } else { self.phase };
        let target = self.back.pixels();
        for y in line.top.max(0)..line.bottom.min(h) {
            for x in line.left.max(0)..line.right.min(w) {
                let along = (x - line.left) + (y - line.top) + offset + phase;
                let light = along.rem_euclid(2 * DASH) < DASH;
                let pixel = &mut target[(y * w + x) as usize];
                *pixel = if light {
                    mix(*pixel, 0xFF_FFFF, 0.9)
                } else {
                    mix(*pixel, 0, 0.65)
                };
            }
        }
    }

    /// Los cuatro lados de la zona, de un píxel. Van justo en su borde: dos coinciden con los ejes.
    fn sides(r: RECT) -> [RECT; 4] {
        [
            RECT {
                bottom: r.top + 1,
                ..r
            },
            RECT {
                left: r.right - 1,
                ..r
            },
            RECT {
                top: r.bottom - 1,
                ..r
            },
            RECT {
                right: r.left + 1,
                ..r
            },
        ]
    }

    /// Lo que se mueve solo, para repintar nada más que eso.
    fn moving_parts(&self) -> Vec<RECT> {
        let mut list = Vec::new();
        if self.aids.axes {
            list.extend(self.axes());
        }
        if let Some(area) = self.selection() {
            list.extend(Self::sides(area));
        }
        list
    }

    /// El monitor de un punto, en píxeles de la captura, y su escala.
    fn monitor(&self, at: POINT) -> (RECT, f32) {
        unsafe {
            let screen = POINT {
                x: at.x + self.origin.x,
                y: at.y + self.origin.y,
            };
            let monitor = MonitorFromPoint(screen, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let _ = GetMonitorInfoW(monitor, &mut info);
            let (mut dpi, mut same) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
            let mut area = info.rcMonitor;
            let _ = OffsetRect(&mut area, -self.origin.x, -self.origin.y);
            (area, dpi as f32 / 96.0)
        }
    }

    /// Compone en `back` y copia a `target`. `region` limita el trabajo a lo que cambió.
    fn paint(&mut self, target: HDC, dirty: RECT, region: Option<HRGN>) {
        let copy = |to: HDC, from: HDC, r: RECT| unsafe {
            let (w, h) = (width(&r), height(&r));
            let _ = BitBlt(to, r.left, r.top, w, h, Some(from), r.left, r.top, SRCCOPY);
        };
        unsafe { SelectClipRgn(self.back.dc, region) };
        copy(self.back.dc, self.dim.dc, dirty);
        let (monitor, scale) = self.monitor(self.end);
        let px = |v: f32| (v * scale).round() as i32;
        let area = self.target();
        if let Some(area) = area {
            copy(self.back.dc, self.bright.dc, intersection(area, dirty));
        }
        if self.aids.axes {
            for line in self.axes() {
                self.dashes(line, 0, true);
            }
        }
        if let Some(area) = area {
            let line = px(2.0);
            if self.selection().is_some() {
                // Los trazos dan la vuelta a la zona en el sentido del reloj.
                let [top, right, bottom, left] = Self::sides(area);
                self.dashes(top, 0, true);
                self.dashes(right, width(&top), true);
                self.dashes(bottom, 0, false);
                self.dashes(left, 0, false);
            } else {
                // Por dentro: el borde de una ventana maximizada quedaría fuera de la pantalla.
                self.frame(grown(area, -line), line);
            }
        }
        self.paint_lens();
        self.paint_card(scale);
        if let Some(area) = area {
            let text = format!(
                "X {}  Y {}   ·   {} × {}",
                area.left + self.origin.x,
                area.top + self.origin.y,
                width(&area),
                height(&area)
            );
            let size = self.text_size(&text, scale);
            // Encima de la zona, lejos de la lupa; si no cabe, dentro.
            let mut top = area.top - size.cy - px(8.0);
            if top < monitor.top {
                top = area.top.max(monitor.top) + px(8.0);
            }
            self.label(&text, area.left, top, scale, monitor);
        }
        if self.start.is_none() {
            let hint = crate::lang::t(HINT[0], HINT[1]);
            let size = self.text_size(hint, scale);
            let left = (monitor.left + monitor.right - size.cx) / 2;
            self.label(hint, left, monitor.top + px(48.0), scale, monitor);
        }
        unsafe { SelectClipRgn(self.back.dc, None) };
        copy(target, self.back.dc, dirty);
    }

    /// Marco por fuera, para no tapar lo que se captura.
    fn frame(&self, r: RECT, t: i32) {
        let strip = |left, top, right, bottom| {
            self.fill(
                RECT {
                    left,
                    top,
                    right,
                    bottom,
                },
                ACCENT,
            )
        };
        strip(r.left - t, r.top - t, r.right + t, r.top);
        strip(r.left - t, r.bottom, r.right + t, r.bottom + t);
        strip(r.left - t, r.top, r.left, r.bottom);
        strip(r.right, r.top, r.right + t, r.bottom);
    }

    fn fill(&self, r: RECT, color: COLORREF) {
        unsafe {
            let brush = CreateSolidBrush(color);
            FillRect(self.back.dc, &r, brush);
            let _ = DeleteObject(brush.into());
        }
    }

    fn with_font<T>(&self, scale: f32, run: impl FnOnce() -> T) -> T {
        unsafe {
            let font = CreateFontW(
                -(15.0 * scale).round() as i32,
                0,
                0,
                0,
                FW_SEMIBOLD.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Segoe UI"),
            );
            let previous = SelectObject(self.back.dc, font.into());
            let result = run();
            SelectObject(self.back.dc, previous);
            let _ = DeleteObject(font.into());
            result
        }
    }

    /// Tamaño de una etiqueta, con su margen.
    fn text_size(&self, text: &str, scale: f32) -> SIZE {
        let mut size = SIZE::default();
        let text = HSTRING::from(text);
        self.with_font(scale, || unsafe {
            let _ = GetTextExtentPoint32W(self.back.dc, &text, &mut size);
        });
        size.cx += (24.0 * scale) as i32;
        size.cy += (12.0 * scale) as i32;
        size
    }

    fn label(&self, text: &str, left: i32, top: i32, scale: f32, monitor: RECT) {
        let size = self.text_size(text, scale);
        let left = left.min(monitor.right - size.cx).max(monitor.left);
        let r = RECT {
            left,
            top,
            right: left + size.cx,
            bottom: top + size.cy,
        };
        self.fill(r, INK);
        self.with_font(scale, || unsafe {
            SetBkMode(self.back.dc, TRANSPARENT);
            SetTextColor(self.back.dc, WHITE);
            let (x, y) = (left + (12.0 * scale) as i32, top + (6.0 * scale) as i32);
            let _ = TextOutW(self.back.dc, x, y, &HSTRING::from(text));
        });
    }

    /// Lo que ocupa ahora lo dibujado encima, con sitio para marco y etiqueta.
    /// La zona va siempre la primera.
    fn footprint(&self) -> Vec<RECT> {
        let margin = (260.0 * self.monitor(self.end).1) as i32;
        let mut list = vec![grown(self.target().unwrap_or_default(), margin)];
        list.extend(self.lens().map(|lens| lens.all));
        if self.aids.axes {
            list.extend(self.axes());
        }
        list
    }

    /// Mueve el ratón y devuelve lo que hay que repintar.
    fn move_to(&mut self, at: POINT) -> Vec<RECT> {
        let (target, monitor) = (self.target(), self.monitor(self.end).0);
        let before = self.footprint();
        self.end = at;
        let after = self.footprint();
        if self.monitor(at).0 != monitor {
            // La ayuda cambia de pantalla.
            return vec![grown(RECT::default(), i32::MAX / 4)];
        }
        // La zona solo se repinta si cambió: la lupa se mueve siempre.
        let skip = usize::from(self.target() == target);
        before
            .into_iter()
            .skip(skip)
            .chain(after.into_iter().skip(skip))
            .collect()
    }
}

fn with<T>(run: impl FnOnce(&mut Overlay) -> T) -> Option<T> {
    // Windows puede llamar a la ventana desde dentro de otra llamada: nunca entrar dos veces.
    OVERLAY.with(|overlay| overlay.try_borrow_mut().ok()?.as_mut().map(run))
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let at = POINT {
        x: lparam.0 as i16 as i32,
        y: (lparam.0 >> 16) as i16 as i32,
    };
    let finish = |area: Option<RECT>| {
        with(|o| o.result.get_or_insert(area).is_some());
    };
    unsafe {
        match message {
            WM_PAINT => {
                // Antes de `BeginPaint`, que la da por atendida.
                let region = CreateRectRgn(0, 0, 0, 0);
                GetUpdateRgn(hwnd, region, false);
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut paint);
                with(|o| o.paint(dc, paint.rcPaint, Some(region)));
                let _ = DeleteObject(region.into());
                let _ = EndPaint(hwnd, &paint);
            }
            #[cfg(test)]
            WM_APP => {
                let all = RECT {
                    right: 900,
                    bottom: 500,
                    ..Default::default()
                };
                with(|o| o.paint(HDC(wparam.0 as _), all, None));
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_LBUTTONDOWN => {
                with(|o| {
                    o.start = Some(at);
                    o.end = at;
                });
                SetCapture(hwnd);
                // Entera: hay que quitar la ayuda.
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            WM_MOUSEMOVE => {
                for dirty in with(|o| o.move_to(at)).unwrap_or_default() {
                    let _ = InvalidateRect(Some(hwnd), Some(&dirty), false);
                }
            }
            WM_LBUTTONUP => {
                let area = with(|o| {
                    let area = o.start.and_then(|_| o.target());
                    o.start = None;
                    area
                });
                let _ = ReleaseCapture();
                match area.flatten() {
                    Some(area) => finish(Some(area)),
                    None => {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
            }
            WM_TIMER => {
                let parts = with(|o| {
                    o.phase = (o.phase + 1) % (2 * DASH);
                    o.moving_parts()
                });
                for part in parts.unwrap_or_default() {
                    let _ = InvalidateRect(Some(hwnd), Some(&part), false);
                }
            }
            WM_MOUSEWHEEL => {
                with(|o| {
                    o.wheel += i32::from((wparam.0 >> 16) as i16);
                    o.aids.resize_lens(o.wheel / WHEEL_DELTA as i32);
                    o.wheel %= WHEEL_DELTA as i32;
                });
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            WM_KEYDOWN if wparam.0 == AXES_KEY => {
                with(|o| o.aids.axes = !o.aids.axes);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            WM_KEYDOWN if wparam.0 == VK_ESCAPE.0 as usize => finish(None),
            WM_KEYDOWN if wparam.0 == VK_RETURN.0 as usize => {
                let mut cursor = POINT::default();
                let _ = GetCursorPos(&mut cursor);
                let area = with(|o| {
                    cursor.x -= o.origin.x;
                    cursor.y -= o.origin.y;
                    o.monitor(cursor).0
                });
                finish(area);
            }
            WM_RBUTTONUP | WM_CLOSE | WM_DISPLAYCHANGE => finish(None),
            WM_ACTIVATE if wparam.0 & 0xFFFF == WA_INACTIVE as usize => finish(None),
            _ => return DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
    LRESULT(0)
}

/// Copia todos los monitores. Devuelve también la esquina del conjunto.
fn copy_screen() -> Result<(Bitmap, POINT)> {
    unsafe {
        let origin = POINT {
            x: GetSystemMetrics(SM_XVIRTUALSCREEN),
            y: GetSystemMetrics(SM_YVIRTUALSCREEN),
        };
        let (w, h) = (
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        );
        ensure!(w > 0 && h > 0, "no hay ninguna pantalla");
        let bitmap = Bitmap::new(w, h)?;
        let screen = GetDC(None);
        let mode = SRCCOPY | CAPTUREBLT;
        let copied = BitBlt(
            bitmap.dc,
            0,
            0,
            w,
            h,
            Some(screen),
            origin.x,
            origin.y,
            mode,
        );
        ReleaseDC(None, screen);
        copied.context("Windows no deja ver la pantalla ahora mismo")?;
        Ok((bitmap, origin))
    }
}

/// Las ventanas a la vista, de arriba abajo, en píxeles de la captura.
fn visible_windows(origin: POINT) -> Vec<RECT> {
    unsafe extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        unsafe {
            let list = &mut *(list.0 as *mut Vec<RECT>);
            if IsWindowVisible(window).as_bool()
                && !IsIconic(window).as_bool()
                && !is_ghost(window)
                && let Some(area) = frame_bounds(window)
                && width(&area) >= 24
                && height(&area) >= 24
            {
                list.push(area);
            }
        }
        true.into()
    }
    let mut list: Vec<RECT> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(add), LPARAM(&raw mut list as isize));
        for area in &mut list {
            let _ = OffsetRect(area, -origin.x, -origin.y);
        }
    }
    list
}

/// Ventanas que Windows da por visibles pero que no se ven o son el propio escritorio.
unsafe fn is_ghost(window: HWND) -> bool {
    unsafe {
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        );
        let mut class = [0u16; 32];
        let length = GetClassNameW(window, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..length]);
        let style = WINDOW_EX_STYLE(GetWindowLongW(window, GWL_EXSTYLE) as u32);
        cloaked != 0
            || style.contains(WS_EX_TRANSPARENT)
            || ["Progman", "WorkerW"].contains(&&*class)
    }
}

/// El borde que se ve, sin la sombra que Windows cuenta como parte de la ventana.
unsafe fn frame_bounds(window: HWND) -> Option<RECT> {
    let mut area = RECT::default();
    unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut area).cast(),
            size_of::<RECT>() as u32,
        )
        .or_else(|_| GetWindowRect(window, &mut area))
        .ok()?;
    }
    Some(area)
}

/// Congela la pantalla y espera a que se elija una zona. `None` si se cancela.
/// Bloquea el hilo, que debe trabajar en píxeles reales (`PER_MONITOR_AWARE_V2`).
/// Deja en `aids` las ayudas que se cambiaron por el camino.
pub(crate) fn select_region(aids: &mut Aids) -> Result<Option<RgbaImage>> {
    let (screen, origin) = copy_screen()?;
    choose(screen, origin, visible_windows(origin), aids)
}

fn choose(
    screen: Bitmap,
    origin: POINT,
    windows: Vec<RECT>,
    aids: &mut Aids,
) -> Result<Option<RgbaImage>> {
    let class = w!("Nibshot-captura");
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        static REGISTER: Once = Once::new();
        REGISTER.call_once(|| {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
                lpszClassName: class,
                ..Default::default()
            });
        });

        let (w, h) = (screen.width, screen.height);
        let mut overlay = Overlay::new(screen, origin, windows, *aids)?;
        // La ayuda sale en el monitor donde está el ratón.
        let _ = GetCursorPos(&mut overlay.end);
        overlay.end.x -= origin.x;
        overlay.end.y -= origin.y;
        OVERLAY.set(Some(overlay));

        let window = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class,
            None,
            WS_POPUP,
            origin.x,
            origin.y,
            w,
            h,
            None,
            None,
            Some(instance),
            None,
        );
        let window = match window {
            Ok(window) => window,
            Err(e) => {
                OVERLAY.set(None);
                return Err(e.into());
            }
        };
        let _ = ShowWindow(window, SW_SHOW);
        let _ = SetForegroundWindow(window);
        // Se para solo al destruir la ventana.
        SetTimer(Some(window), 1, DASH_TIME, None);
        let _ = SetFocus(Some(window));

        let mut message = MSG::default();
        while with(|o| o.result.is_none()).unwrap_or(false) {
            if !GetMessageW(&mut message, None, 0, 0).as_bool() {
                // El programa se está cerrando: que se entere también quien nos llamó.
                PostQuitMessage(0);
                break;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        let overlay = OVERLAY.take();
        let _ = DestroyWindow(window);
        if let Some(overlay) = &overlay {
            *aids = overlay.aids;
        }
        Ok(overlay.and_then(|mut o| {
            let whole = RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            };
            let area = intersection(o.result??, whole);
            (width(&area) > 0 && height(&area) > 0).then(|| o.bright.crop(area))
        }))
    }
}

/// Texto negro sobre blanco, para probar el OCR.
#[cfg(test)]
pub(crate) fn sample_text(lines: &[&str]) -> RgbaImage {
    let mut bitmap = Bitmap::new(420, 40 * (lines.len() as i32 + 1)).unwrap();
    bitmap.pixels().fill(0x00FF_FFFF);
    let overlay = Overlay::new(bitmap, POINT::default(), Vec::new(), Aids::default()).unwrap();
    let dc = overlay.back.dc;
    let all = RECT {
        left: 0,
        top: 0,
        right: overlay.back.width,
        bottom: overlay.back.height,
    };
    overlay.fill(all, WHITE);
    overlay.with_font(1.4, || unsafe {
        for (i, line) in lines.iter().enumerate() {
            let _ = TextOutW(dc, 24, 24 + 40 * i as i32, &HSTRING::from(*line));
        }
    });
    let mut back = overlay.back;
    back.crop(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_include_both_corners_in_any_direction() {
        let p = |x, y| POINT { x, y };
        let r = between(p(9, 2), p(0, 5));
        assert_eq!((r.left, r.top, width(&r), height(&r)), (0, 2, 10, 4));
        let outside = intersection(r, between(p(50, 50), p(60, 60)));
        assert_eq!((width(&outside), height(&outside)), (0, 0));
    }

    /// Para poder mirarlo: `NIBSHOT_VER=ruta.png cargo test dragging`.
    fn see(window: HWND, variable: &str) {
        if let Some(path) = std::env::var_os(variable) {
            let mut shot = Bitmap::new(900, 500).unwrap();
            let dc = WPARAM(shot.dc.0 as usize);
            unsafe { SendMessageW(window, WM_APP, Some(dc), None) };
            let all = between(POINT { x: 0, y: 0 }, POINT { x: 899, y: 499 });
            shot.crop(all).save(path).unwrap();
        }
    }

    /// Todo el recorrido con el ratón, sobre una pantalla inventada.
    #[test]
    fn dragging_selects_exactly_that_region() {
        let (press, moved, release) = (WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_LBUTTONUP);
        let pattern = || {
            let mut screen = Bitmap::new(900, 500).unwrap();
            for (i, pixel) in screen.pixels().iter_mut().enumerate() {
                let (x, y) = (i as u32 % 900, i as u32 / 900);
                *pixel = 0x00C0_0000 | (x / 4) << 8 | (y / 2);
            }
            screen
        };
        let user = std::thread::spawn(move || unsafe {
            let wait = || std::thread::sleep(std::time::Duration::from_millis(60));
            let find = || loop {
                wait();
                if let Ok(window) = FindWindowW(w!("Nibshot-captura"), None) {
                    break window;
                }
            };
            let post = |message, key: usize, x: isize, y: isize| {
                PostMessageW(Some(find()), message, WPARAM(key), LPARAM(y << 16 | x)).unwrap();
                wait();
            };
            let window = find();
            // Primero, un clic en la ventana que está encima.
            post(moved, 0, 700, 420);
            let wheel = |delta: i16| ((delta as u16 as usize) << 16, 0, 0);
            for (key, x, y) in [wheel(120), wheel(60), wheel(60)] {
                post(WM_MOUSEWHEEL, key, x, y);
            }
            post(WM_KEYDOWN, AXES_KEY, 0, 0);
            post(WM_KEYDOWN, AXES_KEY, 0, 0);
            see(window, "NIBSHOT_VER_VENTANA");
            post(press, 1, 700, 420);
            post(release, 0, 701, 420);
            wait();
            let window = find();
            // Un clic donde no hay ventana no captura nada.
            post(press, 1, 30, 30);
            post(release, 0, 30, 30);
            post(press, 1, 600, 300);
            post(moved, 1, 400, 200);
            post(moved, 1, 201, 101);
            see(window, "NIBSHOT_VER");
            for _ in 0..6 {
                post(WM_MOUSEWHEEL, (-120i16 as u16 as usize) << 16, 0, 0);
            }
            post(WM_KEYDOWN, AXES_KEY, 0, 0);
            post(release, 0, 201, 101);
        });
        let windows = vec![
            between(POINT { x: 500, y: 350 }, POINT { x: 799, y: 449 }),
            between(POINT { x: 450, y: 60 }, POINT { x: 849, y: 479 }),
        ];
        let mut aids = Aids::default();
        let clicked = choose(pattern(), POINT::default(), windows, &mut aids);
        let clicked = clicked.unwrap().unwrap();
        // Dos pasos de rueda hacia arriba y la tecla de los ejes dos veces.
        assert_eq!((aids.lens, aids.axes), (4, true));
        assert_eq!(clicked.dimensions(), (300, 100));
        assert_eq!(clicked.get_pixel(0, 0).0, [0xC0, 125, 175, 255]);
        let image = choose(pattern(), POINT::default(), Vec::new(), &mut aids);
        let image = image.unwrap().unwrap();
        // La rueda hacia abajo la quita del todo y no pasa de ahí.
        assert_eq!((aids.lens, aids.axes), (0, false));
        user.join().unwrap();
        assert_eq!(image.dimensions(), (400, 200));
        assert_eq!(image.get_pixel(0, 0).0, [0xC0, 201 / 4, 101 / 2, 255]);
        assert_eq!(image.get_pixel(399, 199).0, [0xC0, 150, 150, 255]);
    }

    #[test]
    fn crop_keeps_pixels_and_colors() {
        let mut bitmap = Bitmap::new(4, 3).unwrap();
        for (i, pixel) in bitmap.pixels().iter_mut().enumerate() {
            *pixel = 0x0011_2200 + i as u32;
        }
        let image = bitmap.crop(between(POINT { x: 1, y: 1 }, POINT { x: 3, y: 2 }));
        assert_eq!(image.dimensions(), (3, 2));
        assert_eq!(image.get_pixel(0, 0).0, [0x11, 0x22, 5, 255]);
        assert_eq!(image.get_pixel(2, 1).0, [0x11, 0x22, 11, 255]);
    }
}
