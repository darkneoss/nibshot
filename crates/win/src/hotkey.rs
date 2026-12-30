//! El atajo de teclado global: cómo se guarda, cómo se lee y cómo se graba uno nuevo.

use crate::lang::t;
use crate::tr;
use serde::{Deserialize, Serialize};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_INSERT, VK_LWIN, VK_MENU, VK_PAUSE, VK_RWIN,
    VK_SHIFT, VK_SNAPSHOT,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hotkey {
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub win: bool,
    /// Código de tecla de Windows.
    pub key: u16,
}

impl Hotkey {
    /// Mayús + Impr Pant, para grabar.
    pub const VIDEO: Self = Self {
        ctrl: false,
        alt: false,
        shift: true,
        win: false,
        key: VK_SNAPSHOT.0,
    };
}

impl Default for Hotkey {
    /// Ctrl + Impr Pant.
    fn default() -> Self {
        Self {
            ctrl: true,
            alt: false,
            shift: false,
            win: false,
            key: VK_SNAPSHOT.0,
        }
    }
}

fn key_name(key: u16) -> Option<String> {
    Some(match key {
        0x30..=0x39 | 0x41..=0x5A => char::from(key as u8).to_string(),
        0x60..=0x69 => format!("Num {}", key - 0x60),
        0x70..=0x87 => format!("F{}", key - 0x6F),
        _ if key == VK_SNAPSHOT.0 => t("Impr Pant", "PrtScn").into(),
        _ if key == VK_INSERT.0 => "Insert".into(),
        _ if key == VK_PAUSE.0 => t("Pausa", "Pause").into(),
        _ => return None,
    })
}

impl Hotkey {
    /// Un atajo global no debe robar una letra suelta ni una mayúscula.
    pub fn is_valid(&self) -> bool {
        let alone =
            matches!(self.key, 0x70..=0x87) || self.key == VK_SNAPSHOT.0 || self.key == VK_PAUSE.0;
        key_name(self.key).is_some() && (alone || self.ctrl || self.alt || self.win)
    }

    /// Por qué no se pudo activar.
    pub fn refusal(&self) -> String {
        if self.win {
            tr!(
                "Windows se reserva {}: prueba con Ctrl o Alt",
                "Windows reserves {}: try Ctrl or Alt",
                self.label()
            )
        } else {
            tr!(
                "Otra app ya usa {}",
                "Another app already uses {}",
                self.label()
            )
        }
    }

    /// Si su tecla principal sigue pulsada.
    pub fn is_down(&self) -> bool {
        down(self.key)
    }

    pub fn label(&self) -> String {
        let mut parts = Vec::new();
        for (on, name) in [
            (self.ctrl, "Ctrl"),
            (self.win, "Win"),
            (self.alt, "Alt"),
            (self.shift, t("Mayús", "Shift")),
        ] {
            if on {
                parts.push(name.to_string());
            }
        }
        parts.extend(key_name(self.key));
        parts.join(" + ")
    }
}

pub enum Recorded {
    Waiting,
    Cancelled,
    /// Tecla sin Ctrl, Alt ni Win.
    Invalid,
    Hotkey(Hotkey),
}

/// Mira el teclado directamente: Impr Pant no llega a las ventanas como las demás teclas.
pub struct Recorder(());

impl Recorder {
    pub fn start() -> Self {
        // La primera consulta descarta lo pulsado antes de empezar.
        let _ = keys().filter(|key| pressed(*key)).count();
        Self(())
    }

    pub fn poll(&self) -> Recorded {
        if pressed(VK_ESCAPE.0) {
            return Recorded::Cancelled;
        }
        let Some(key) = keys().find(|key| *key != VK_ESCAPE.0 && pressed(*key)) else {
            return Recorded::Waiting;
        };
        let hotkey = Hotkey {
            ctrl: down(VK_CONTROL.0),
            alt: down(VK_MENU.0),
            shift: down(VK_SHIFT.0),
            win: down(VK_LWIN.0) || down(VK_RWIN.0),
            key,
        };
        if hotkey.is_valid() {
            Recorded::Hotkey(hotkey)
        } else {
            Recorded::Invalid
        }
    }
}

fn keys() -> impl Iterator<Item = u16> {
    (1..0xFF).filter(|key| *key == VK_ESCAPE.0 || key_name(*key).is_some())
}

fn down(key: u16) -> bool {
    unsafe { GetAsyncKeyState(key.into()) < 0 }
}

/// Pulsada ahora o desde la última consulta.
fn pressed(key: u16) -> bool {
    unsafe { GetAsyncKeyState(key.into()) != 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkeys_have_names_and_need_a_modifier() {
        let none = Hotkey {
            ctrl: false,
            ..Default::default()
        };
        assert_eq!(
            Hotkey::default().label(),
            format!("Ctrl + {}", t("Impr Pant", "PrtScn"))
        );
        assert!(Hotkey::default().is_valid() && none.is_valid());
        let a = Hotkey { key: 0x41, ..none };
        let shift = Hotkey { shift: true, ..a };
        let alt = Hotkey { alt: true, ..shift };
        assert!(!a.is_valid() && !shift.is_valid() && alt.is_valid());
        assert_eq!(alt.label(), format!("Alt + {} + A", t("Mayús", "Shift")));
        let unknown = Hotkey {
            key: 7,
            ..Default::default()
        };
        assert!(!unknown.is_valid());
        assert!(Hotkey { win: true, ..a }.refusal().starts_with("Windows"));
    }
}
