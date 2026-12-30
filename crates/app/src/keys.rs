//! Los atajos: qué hace cada uno, sus teclas de serie y cómo se leen y se escriben.

use gpui::{Keystroke, Modifiers};
use nibshot_core::{HideStyle, TextStyle, Tool};
use nibshot_win::agent::Kind;
use nibshot_win::lang::t;

use crate::editor::{ARROW_GROUP, GROUPS, Mode, TEXT_GROUP};

/// Lo que se puede hacer con un atajo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Funciona desde cualquier programa; su tecla la vigila Windows.
    Capture(Kind),
    Tool(Mode),
    /// Flecha y texto con la última variante elegida.
    Arrow,
    Text,
    Open,
    Paste,
    Save,
    Copy,
    Undo,
    Redo,
    Delete,
    ReadText,
    FindPrivate,
    ZoomIn,
    ZoomOut,
    RealSize,
    Fit,
}

pub const CAPTURES: [Command; 3] = [
    Command::Capture(Kind::Image),
    Command::Capture(Kind::Scroll),
    Command::Capture(Kind::Video),
];

pub const ACTIONS: [Command; 13] = [
    Command::Copy,
    Command::Save,
    Command::Open,
    Command::Paste,
    Command::Undo,
    Command::Redo,
    Command::Delete,
    Command::ReadText,
    Command::FindPrivate,
    Command::ZoomIn,
    Command::ZoomOut,
    Command::RealSize,
    Command::Fit,
];

pub fn tools() -> impl Iterator<Item = Command> {
    GROUPS.into_iter().enumerate().flat_map(|(group, modes)| {
        let last = match group {
            ARROW_GROUP => Some(Command::Arrow),
            TEXT_GROUP => Some(Command::Text),
            _ => None,
        };
        let each = modes.iter().map(|mode| Command::Tool(*mode));
        last.into_iter().chain(each)
    })
}

/// Los que atiende la ventana.
pub fn in_window() -> impl Iterator<Item = Command> {
    tools().chain(ACTIONS)
}

impl Command {
    /// Con qué nombre se guarda en las preferencias.
    pub fn id(self) -> String {
        match self {
            Self::Tool(Mode::Draw(tool)) => format!("{tool:?}"),
            other => format!("{other:?}"),
        }
    }

    /// Las teclas de serie. Las letras son las que ya usan otros editores de capturas.
    fn default_keys(self) -> &'static str {
        match self {
            Self::Capture(_) => "",
            Self::Tool(Mode::Select) => "m",
            Self::Tool(Mode::Crop) => "c",
            Self::Tool(Mode::Draw(tool)) => match tool {
                Tool::Text(TextStyle::Outline) => "o",
                Tool::Rect => "r",
                Tool::Ellipse => "e",
                Tool::Line => "l",
                Tool::Cloud => "s",
                Tool::Pencil => "f",
                Tool::Marker => "h",
                Tool::Counter => "i",
                Tool::Hide(HideStyle::Pixelate) => "p",
                Tool::Hide(HideStyle::Blur) => "b",
                _ => "",
            },
            Self::Arrow => "a",
            Self::Text => "t",
            Self::Open => "ctrl-o",
            Self::Paste => "ctrl-v",
            Self::Save => "ctrl-s",
            Self::Copy => "ctrl-c",
            Self::Undo => "ctrl-z",
            Self::Redo => "ctrl-y",
            // Además de Supr y Retroceso, que son fijas.
            Self::Delete => "ctrl-d",
            Self::ReadText => "ctrl-shift-c",
            Self::FindPrivate => "",
            Self::ZoomIn => "ctrl-+",
            Self::ZoomOut => "ctrl--",
            Self::RealSize => "ctrl-0",
            Self::Fit => "ctrl-alt-0",
        }
    }

    pub fn default_shortcut(self) -> Option<Shortcut> {
        Shortcut::parse(self.default_keys())
    }
}

/// Teclas que atiende la ventana del editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    ctrl: bool,
    alt: bool,
    shift: bool,
    key: String,
}

/// Teclas con un uso fijo: moverse, borrar, aceptar y cancelar.
const FIXED: [&str; 13] = [
    "escape",
    "enter",
    "delete",
    "backspace",
    "tab",
    "up",
    "down",
    "left",
    "right",
    "pageup",
    "pagedown",
    "home",
    "end",
];

impl Shortcut {
    pub fn pressed(keystroke: &Keystroke) -> Self {
        let Modifiers {
            control: ctrl,
            alt,
            shift,
            ..
        } = keystroke.modifiers;
        // En unos teclados el más se escribe con Mayús y en otros no: es la misma tecla.
        let key = match keystroke.key.as_str() {
            "=" => "+".into(),
            key => key.to_lowercase(),
        };
        Self {
            ctrl,
            alt,
            shift,
            key,
        }
    }

    /// `None` si está vacío o no se entiende.
    pub fn parse(text: &str) -> Option<Self> {
        let mut rest = text;
        let mut take = |name: &str| {
            let after = rest.strip_prefix(name);
            rest = after.unwrap_or(rest);
            after.is_some()
        };
        let (ctrl, alt, shift) = (take("ctrl-"), take("alt-"), take("shift-"));
        let shortcut = Self {
            ctrl,
            alt,
            shift,
            key: rest.to_string(),
        };
        (!rest.is_empty() && shortcut.is_allowed()).then_some(shortcut)
    }

    pub fn write(&self) -> String {
        let mut text = String::new();
        for (on, name) in [
            (self.ctrl, "ctrl-"),
            (self.alt, "alt-"),
            (self.shift, "shift-"),
        ] {
            if on {
                text.push_str(name);
            }
        }
        text + &self.key
    }

    pub fn is_allowed(&self) -> bool {
        let closes_window = self.alt && self.key == "f4";
        !FIXED.contains(&self.key.as_str()) && !closes_window
    }

    pub fn label(&self) -> String {
        let mut parts = Vec::new();
        for (on, name) in [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, t("Mayús", "Shift")),
        ] {
            if on {
                parts.push(name.to_string());
            }
        }
        parts.push(match self.key.as_str() {
            "space" => t("Espacio", "Space").into(),
            "insert" => "Insert".into(),
            "-" => "−".into(),
            key => key.to_uppercase(),
        });
        parts.join(" + ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_are_written_and_read_back() {
        for text in ["a", "ctrl-shift-c", "ctrl--", "ctrl-+", "ctrl-alt-0", "f5"] {
            assert_eq!(Shortcut::parse(text).unwrap().write(), text);
        }
        for bad in ["", "ctrl-", "enter", "ctrl-escape", "alt-f4"] {
            assert_eq!(Shortcut::parse(bad), None, "{bad}");
        }
        let label = Shortcut::parse("ctrl-shift-c").unwrap().label();
        assert_eq!(label, t("Ctrl + Mayús + C", "Ctrl + Shift + C"));
    }

    #[test]
    fn defaults_and_names_are_not_repeated() {
        let mut ids: Vec<_> = in_window().map(Command::id).collect();
        let mut keys: Vec<_> = in_window()
            .filter_map(|c| Some(c.default_shortcut()?.write()))
            .collect();
        for list in [&mut ids, &mut keys] {
            let count = list.len();
            list.sort();
            list.dedup();
            assert_eq!(list.len(), count);
        }
        // Las de serie que no se entendieran se perderían en silencio.
        let written = in_window().filter(|c| !c.default_keys().is_empty());
        assert_eq!(written.count(), keys.len());
    }

    #[test]
    fn plus_is_the_same_key_on_every_keyboard() {
        let press = |key: &str| {
            Shortcut::pressed(&Keystroke {
                modifiers: Modifiers {
                    control: true,
                    ..Default::default()
                },
                key: key.into(),
                key_char: None,
            })
        };
        assert_eq!(press("="), press("+"));
        assert_eq!(Some(press("+")), Command::ZoomIn.default_shortcut());
    }
}
