//! Graba en video una zona de la pantalla, con el ratón y sin sonido.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Result, ensure};
use image::RgbaImage;
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::{DeleteObject, GetDC, HALFTONE, ReleaseDC, SRCCOPY};
use windows::Win32::Graphics::Gdi::{SetStretchBltMode, StretchBlt};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::capture::{Bitmap, WHITE, height, width};
use crate::lang::t;
use crate::sign::{Look, Sign};
use crate::video::{self, Encoder, FRAMES, Frame, SECOND};

/// Lo que puede durar una grabación, por si se queda olvidada.
const LIMIT: Duration = Duration::from_secs(10 * 60);
/// Menos que esto no lo admite el codificador de Windows.
const MIN_SIDE: i32 = 64;
/// Aunque no cambie nada, un cuadro por segundo: algunos reproductores lo necesitan.
const LONGEST: i64 = SECOND;
const RED: COLORREF = COLORREF(0x003C35D9);

pub struct Recording {
    /// En la carpeta de temporales.
    pub path: PathBuf,
    /// El primer cuadro.
    pub poster: RgbaImage,
    pub length: Duration,
    /// Se paró sola al llegar al máximo.
    pub hit_limit: bool,
}

static ACTIVE: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);

/// Termina la grabación en curso. Devuelve si había alguna.
pub(crate) fn stop() -> bool {
    let active = ACTIVE.load(Ordering::Relaxed);
    if active {
        STOP.store(true, Ordering::Relaxed);
    }
    active
}

/// De dónde salen los cuadros: la pantalla o algo inventado para las pruebas.
trait Source {
    /// Copia la zona en `to`, del tamaño del video. `false` si ahora no se puede.
    fn copy(&mut self, to: &mut Bitmap) -> bool;
}

struct Screen(RECT);

impl Source for Screen {
    fn copy(&mut self, to: &mut Bitmap) -> bool {
        let area = self.0;
        unsafe {
            let screen = GetDC(None);
            let dc = to.dc();
            // Solo se encoge si la zona supera lo que admite el video.
            SetStretchBltMode(dc, HALFTONE);
            let (w, h) = to.size();
            // Con los lados pares se pierde como mucho una fila y una columna.
            let same = width(&area) - w <= 1 && height(&area) - h <= 1;
            let (from_w, from_h) = if same {
                (w, h)
            } else {
                (width(&area), height(&area))
            };
            let copied = StretchBlt(
                dc,
                0,
                0,
                w,
                h,
                Some(screen),
                area.left,
                area.top,
                from_w,
                from_h,
                SRCCOPY,
            );
            ReleaseDC(None, screen);
            if copied.as_bool() {
                draw_cursor(to, area, w as f32 / from_w as f32);
            }
            copied.as_bool()
        }
    }
}

/// La copia de la pantalla viene sin el ratón: hay que dibujarlo.
fn draw_cursor(to: &mut Bitmap, area: RECT, scale: f32) {
    unsafe {
        let mut cursor = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        if GetCursorInfo(&mut cursor).is_err() || cursor.flags != CURSOR_SHOWING {
            return;
        }
        let mut icon = ICONINFO::default();
        if GetIconInfo(cursor.hCursor.into(), &mut icon).is_err() {
            return;
        }
        for bitmap in [icon.hbmMask, icon.hbmColor] {
            if !bitmap.is_invalid() {
                let _ = DeleteObject(bitmap.into());
            }
        }
        let place =
            |at: i32, start: i32, hot: u32| ((at - start) as f32 * scale) as i32 - hot as i32;
        let x = place(cursor.ptScreenPos.x, area.left, icon.xHotspot);
        let y = place(cursor.ptScreenPos.y, area.top, icon.yHotspot);
        let _ = DrawIconEx(
            to.dc(),
            x,
            y,
            cursor.hCursor.into(),
            0,
            0,
            0,
            None,
            DI_NORMAL,
        );
    }
}

fn clock(time: Duration) -> String {
    let seconds = time.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Graba `area`, en píxeles de la pantalla, hasta que se llame a `stop` o se haga clic en
/// el aviso. Bloquea el hilo, pero sigue atendiendo sus mensajes.
pub(crate) fn record(area: RECT, shortcut: Option<String>) -> Result<Recording> {
    let how = match shortcut {
        Some(keys) => crate::tr!("{keys} o clic aquí: terminar", "{keys} or click here: stop"),
        None => t("Clic aquí: terminar", "Click here: stop").to_string(),
    };
    let text = |time: Duration| format!("●  {}   ·   {how}", clock(time));
    let look = Look {
        back: RED,
        text: WHITE,
        always: true,
    };
    let longest = Duration::from_secs(59 * 60 + 59);
    let sign = Sign::show(area, &text(Duration::ZERO), &text(longest), look)?;
    let size = (width(&area), height(&area));
    run(&mut Screen(area), size, |time| {
        sign.set_text(&text(time));
        pump() || sign.clicked()
    })
}

/// Atiende los mensajes pendientes. Devuelve si el programa se está cerrando.
fn pump() -> bool {
    let mut message = MSG::default();
    unsafe {
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            if message.message == WM_QUIT {
                // Que se entere también quien nos llamó.
                PostQuitMessage(0);
                return true;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    false
}

/// `tick` se llama a menudo con el tiempo grabado y dice si hay que terminar.
fn run(
    source: &mut impl Source,
    (width, height): (i32, i32),
    mut tick: impl FnMut(Duration) -> bool,
) -> Result<Recording> {
    ensure!(
        width >= MIN_SIDE && height >= MIN_SIDE,
        t(
            "la zona es demasiado pequeña para un video",
            "the area is too small for a video"
        )
    );
    let size = video::video_size(width as u32, height as u32);
    let mut shot = Bitmap::new(size.0 as i32, size.1 as i32)?;
    ensure!(
        source.copy(&mut shot),
        t(
            "Windows no deja ver la pantalla ahora mismo",
            "Windows doesn't allow seeing the screen right now"
        )
    );
    let poster = shot.image();
    let path = crate::temp::reserve(&format!("{}.mp4", crate::default_video_name()))?;
    let encoder = Encoder::start(&path, size)?;

    struct Active;
    impl Drop for Active {
        fn drop(&mut self) {
            ACTIVE.store(false, Ordering::Relaxed);
        }
    }
    STOP.store(false, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let _active = Active;

    let start = Instant::now();
    let now = || (start.elapsed().as_nanos() / 100) as i64;
    // El último cuadro espera: su duración se sabe cuando llega el siguiente.
    let mut waiting = Frame {
        pixels: shot.bytes().to_vec(),
        at: 0,
        length: 0,
    };
    let mut next = 1;
    let hit_limit = loop {
        // Al ritmo del reloj, aunque algún cuadro tarde más de la cuenta.
        let due = next * SECOND / FRAMES;
        let ends = loop {
            if tick(start.elapsed()) || STOP.load(Ordering::Relaxed) {
                break true;
            }
            let left = due - now();
            if left <= 0 {
                break false;
            }
            std::thread::sleep(Duration::from_nanos(left.min(SECOND / 100) as u64 * 100));
        };
        if ends {
            break false;
        }
        if start.elapsed() >= LIMIT {
            break true;
        }
        let at = now();
        next = at * FRAMES / SECOND + 1;
        // Con la sesión bloqueada no hay pantalla que copiar: se queda lo último.
        let changed = source.copy(&mut shot) && shot.bytes() != waiting.pixels;
        if !changed && at - waiting.at < LONGEST {
            continue;
        }
        waiting.length = at - waiting.at;
        let new = Frame {
            pixels: shot.bytes().to_vec(),
            at,
            length: 0,
        };
        // Si el codificador va retrasado se salta este cuadro y el anterior dura más.
        waiting = encoder.offer(waiting)?.unwrap_or(new);
    };
    let end = now();
    waiting.length = (end - waiting.at).max(SECOND / FRAMES);
    encoder.finish(Some(waiting))?;
    Ok(Recording {
        path,
        poster,
        length: Duration::from_nanos(end as u64 * 100),
        hit_limit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::tests::{close, read_back};

    /// Un cuadrado que se mueve sobre un fondo verde.
    struct Fake {
        shots: i32,
        moves: bool,
    }

    impl Source for Fake {
        fn copy(&mut self, to: &mut Bitmap) -> bool {
            self.shots += 1;
            let step = if self.moves { self.shots * 3 % 200 } else { 0 };
            let w = to.size().0;
            for (i, pixel) in to.pixels().iter_mut().enumerate() {
                let (x, y) = (i as i32 % w, i as i32 / w);
                let inside = (step..step + 40).contains(&x) && y < 40;
                *pixel = if inside { 0x00FF_FFFF } else { 0x0020_A040 };
            }
            // De vez en cuando no se puede copiar.
            self.shots % 7 != 6
        }
    }

    #[test]
    fn records_until_told_to_stop() {
        for moves in [true, false] {
            let mut fake = Fake { shots: 0, moves };
            let stop_at = Duration::from_millis(1300);
            let recording = run(&mut fake, (401, 301), |time| time >= stop_at).unwrap();
            assert!(!recording.hit_limit);
            assert_eq!(recording.poster.dimensions(), (400, 300));
            assert_eq!(
                recording.poster.get_pixel(300, 200).0,
                [0x20, 0xA0, 0x40, 255]
            );
            let (end, size, colors) = read_back(&recording.path, &[(300, 200)]);
            std::fs::remove_dir_all(recording.path.parent().unwrap()).unwrap();
            assert_eq!(size, (400, 300));
            assert!((end - 13 * SECOND / 10).abs() < SECOND / 5, "{end}");
            assert!(close(colors[0], [0x40, 0xA0, 0x20]), "{colors:?}");
        }
    }

    #[test]
    fn tiny_areas_are_refused() {
        let mut fake = Fake {
            shots: 0,
            moves: false,
        };
        assert!(run(&mut fake, (300, 20), |_| true).is_err());
        assert_eq!(clock(Duration::from_secs(75)), "1:15");
    }
}
