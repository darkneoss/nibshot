//! Captura con desplazamiento: gira la rueda sobre una zona y une lo que va saliendo.

use std::time::{Duration, Instant};

use anyhow::Result;
use image::RgbaImage;
use nibshot_core::stitch::{Step, Stitcher};
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOD_NOREPEAT, MOUSEEVENTF_WHEEL, MOUSEINPUT, RegisterHotKey,
    SendInput, UnregisterHotKey, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::capture::{self, ACCENT, INK, height};
use crate::lang::t;
use crate::sign::{Look, Sign};

/// Alto máximo de la imagen: más pesaría demasiado para anotarla y compartirla.
const MAX_HEIGHT: u32 = 20_000;
/// Pasos de rueda que se dan de una vez como mucho.
const MAX_NOTCHES: i32 = 12;
/// Lo que se espera a que la zona termine de moverse.
const SETTLE_LIMIT: Duration = Duration::from_millis(1500);
const ESCAPE_ID: i32 = 2;

#[derive(Debug, PartialEq)]
pub(crate) enum End {
    /// Llegó al final, al alto máximo o a donde el usuario quiso.
    Done,
    /// La zona no se mueve con la rueda.
    Unmoved,
    /// Dejó de reconocer cuánto se movía.
    Lost,
}

/// Captura `area`, en píxeles de la pantalla, desde donde está hasta el final.
/// Bloquea el hilo, pero sigue atendiendo sus mensajes. Con Esc termina antes.
pub(crate) fn capture(area: RECT) -> Result<(RgbaImage, End)> {
    let middle = POINT {
        x: (area.left + area.right) / 2,
        y: (area.top + area.bottom) / 2,
    };
    join(&mut Session::start(area, middle), height(&area))
}

/// Lo que se desplaza: la pantalla de verdad o una inventada para las pruebas.
trait Scroller {
    /// Gira la rueda; positivo es hacia arriba.
    fn wheel(&mut self, notches: i32);
    fn pause(&mut self, milliseconds: u64);
    /// Una captura con la zona ya quieta.
    fn settled(&mut self) -> Result<RgbaImage>;
    /// El usuario pidió terminar.
    fn stopped(&self) -> bool;
}

fn join(session: &mut impl Scroller, height: i32) -> Result<(RgbaImage, End)> {
    let mut stitcher = Stitcher::new(session.settled()?);
    let mut end = End::Unmoved;
    let mut notches = 1;
    let mut still = 0;
    while !session.stopped() && stitcher.height() < MAX_HEIGHT {
        session.wheel(-notches);
        let mut step = stitcher.add(session.settled()?);
        if step == Step::Still {
            // Algunas apps tardan en responder.
            session.pause(300);
            step = stitcher.add(session.settled()?);
        }
        match step {
            Step::Moved(pixels) => {
                end = End::Done;
                still = 0;
                // La mitad de la zona cada vez: rápido, y con bastante en común para unir.
                let each = (pixels as i32 / notches).max(1);
                notches = (height / 2 / each).clamp(1, MAX_NOTCHES);
                stitcher.expect((each * notches) as u32);
            }
            Step::Still => {
                still += 1;
                if still == 2 {
                    break;
                }
            }
            Step::Lost if notches > 1 => {
                // Demasiado de golpe: volver y avanzar menos.
                session.wheel(notches);
                session.settled()?;
                notches = 1;
            }
            Step::Lost => {
                end = End::Lost;
                break;
            }
        }
    }
    if session.stopped() {
        end = End::Done;
    }
    Ok((stitcher.finish(), end))
}

/// Mientras dura: aviso a la vista, Esc reservado y ratón sobre la zona.
struct Session {
    area: RECT,
    middle: POINT,
    cursor: POINT,
    /// Se quita solo.
    _sign: Option<Sign>,
    stop: bool,
}

impl Session {
    fn start(area: RECT, middle: POINT) -> Self {
        let mut cursor = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut cursor);
            let target = GetAncestor(WindowFromPoint(middle), GA_ROOT);
            let _ = SetForegroundWindow(target);
            // Reservado: si llegara a la otra app, podría cerrar algo.
            let _ = RegisterHotKey(None, ESCAPE_ID, MOD_NOREPEAT, VK_ESCAPE.0.into());
        }
        let text = t(
            "Capturando hacia abajo…   ·   Esc: terminar aquí",
            "Capturing downwards…   ·   Esc: finish here",
        );
        let look = Look {
            back: ACCENT,
            text: INK,
            always: false,
        };
        Self {
            area,
            middle,
            cursor,
            _sign: Sign::show(area, text, text, look).ok(),
            stop: false,
        }
    }
}

impl Scroller for Session {
    fn wheel(&mut self, notches: i32) {
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    mouseData: (notches * WHEEL_DELTA as i32) as u32,
                    dwFlags: MOUSEEVENTF_WHEEL,
                    ..Default::default()
                },
            },
        };
        unsafe {
            // La rueda va a lo que esté bajo el ratón, y el usuario puede haberlo movido.
            let _ = SetCursorPos(self.middle.x, self.middle.y);
            SendInput(&[input], size_of::<INPUT>() as i32);
        }
    }

    /// Espera atendiendo mensajes, entre ellos el Esc.
    fn pause(&mut self, milliseconds: u64) {
        let until = Instant::now() + Duration::from_millis(milliseconds);
        loop {
            let mut message = MSG::default();
            while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                match message.message {
                    WM_HOTKEY if message.hwnd.is_invalid() => self.stop = true,
                    WM_QUIT => {
                        self.stop = true;
                        // Que se entere también quien nos llamó.
                        unsafe { PostQuitMessage(0) };
                        return;
                    }
                    _ => unsafe {
                        let _ = TranslateMessage(&message);
                        DispatchMessageW(&message);
                    },
                }
            }
            if self.stop || Instant::now() >= until {
                return;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    /// Muchas apps se desplazan poco a poco: espera a dos capturas iguales.
    fn settled(&mut self) -> Result<RgbaImage> {
        let start = Instant::now();
        self.pause(100);
        let mut last = capture::copy_area(self.area)?;
        loop {
            self.pause(50);
            let mut now = capture::copy_area(self.area)?;
            if self.stop || start.elapsed() > SETTLE_LIMIT || now.pixels() == last.pixels() {
                return Ok(now.image());
            }
            last = now;
        }
    }

    fn stopped(&self) -> bool {
        self.stop
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            let _ = UnregisterHotKey(None, ESCAPE_ID);
            let _ = SetCursorPos(self.cursor.x, self.cursor.y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GenericImageView, Rgba};

    /// Una app inventada que muestra 300 filas de una página.
    struct Fake {
        page: RgbaImage,
        at: i32,
        /// Píxeles por paso de rueda.
        each: i32,
        /// Capturas que tarda en moverse.
        delay: u32,
        pending: i32,
        shots: u32,
        stop_after: u32,
    }

    impl Fake {
        fn new(height: u32, each: i32) -> Self {
            let page = RgbaImage::from_fn(200, height, |x, y| {
                let z = (y / 7 * 131 + x / 6).wrapping_mul(0x9E37_79B9);
                let ink = (z ^ z >> 13).wrapping_mul(0x2C1B_3C6D) >> 29 < 3 && y % 7 < 5;
                Rgba(if ink { [20, 20, 20, 255] } else { [255; 4] })
            });
            Self {
                page,
                at: 0,
                each,
                delay: 0,
                pending: 0,
                shots: 0,
                stop_after: u32::MAX,
            }
        }
    }

    impl Scroller for Fake {
        fn wheel(&mut self, notches: i32) {
            self.pending -= notches * self.each;
        }
        fn pause(&mut self, _: u64) {}
        fn settled(&mut self) -> Result<RgbaImage> {
            self.shots += 1;
            if self.delay == 0 || self.shots.is_multiple_of(self.delay) {
                let end = self.page.height() as i32 - 300;
                self.at = (self.at + self.pending).clamp(0, end);
                self.pending = 0;
            }
            Ok(self.page.view(0, self.at as u32, 200, 300).to_image())
        }
        fn stopped(&self) -> bool {
            self.shots >= self.stop_after
        }
    }

    #[test]
    fn it_goes_down_to_the_end() {
        for (height, each, delay) in [(1234, 40, 0), (2000, 100, 2), (900, 7, 0), (310, 100, 0)] {
            let mut app = Fake::new(height, each);
            app.delay = delay;
            let (image, end) = join(&mut app, 300).unwrap();
            assert_eq!(end, End::Done);
            assert!(image == app.page, "{height} {each} {delay}");
        }
    }

    #[test]
    fn it_can_be_stopped_and_says_when_it_does_not_work() {
        let mut app = Fake::new(3000, 100);
        app.stop_after = 4;
        let (image, end) = join(&mut app, 300).unwrap();
        assert_eq!(end, End::Done);
        assert!((400..1000).contains(&image.height()));

        let (image, end) = join(&mut Fake::new(300, 100), 300).unwrap();
        assert_eq!((image.height(), end), (300, End::Unmoved));

        // Salta más de lo que se ve: no hay nada en común para unir.
        let (image, end) = join(&mut Fake::new(3000, 900), 300).unwrap();
        assert_eq!((image.height(), end), (300, End::Lost));

        // Nunca pasa mucho del alto máximo.
        let (image, _) = join(&mut Fake::new(MAX_HEIGHT + 5000, 100), 300).unwrap();
        assert!((MAX_HEIGHT..MAX_HEIGHT + 300).contains(&image.height()));
    }
}
