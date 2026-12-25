//! Preferencias, guardadas en `%APPDATA%\\Nibshot\\preferencias.json`.

use std::path::{Path, PathBuf};

use nibshot_core::export::Format;
use nibshot_core::{Border, Color};
use nibshot_win::agent::Aids;
use nibshot_win::hotkey::Hotkey;
use serde::{Deserialize, Serialize};

use crate::editor::{GROUPS, WIDTHS};

/// Calidades de JPG que se ofrecen, en español e inglés.
pub const QUALITIES: [(u8, &str, &str); 3] = [
    (80, "Ligera", "Light"),
    (92, "Alta", "High"),
    (100, "Máxima", "Maximum"),
];

/// Grosores del borde del texto, respecto al normal.
pub const BORDERS: [f32; 3] = [0.55, 1.0, 1.8];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub jpg: bool,
    pub jpg_quality: u8,
    /// Última carpeta donde se guardó.
    pub folder: Option<PathBuf>,
    /// Si al abrir se recupera lo de `drawing`.
    pub remember: bool,
    pub drawing: Drawing,
    /// Atajo global para capturar.
    pub hotkey: Hotkey,
    /// Lupa y ejes al capturar.
    pub aids: Aids,
    /// Copiar la imagen cierra también la ventana.
    pub close_on_copy: bool,
    /// Al cerrar la ventana, seguir en la bandeja.
    pub background: bool,
    /// Icono de la bandeja a la vista. Sin él, todo lo demás sigue igual.
    pub tray_icon: bool,
    /// Ya se explicó que sigue en la bandeja.
    pub told_background: bool,
}

/// Con qué se estaba dibujando.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Drawing {
    /// Posición en `GROUPS`.
    pub group: usize,
    /// Variante elegida en cada grupo.
    pub variants: [usize; GROUPS.len()],
    pub color: u32,
    /// El resaltador recuerda su propio color: casi nunca se quiere el de las flechas.
    pub marker_color: u32,
    /// Posición en `WIDTHS`.
    pub width: usize,
    /// `None` es automático: blanco, o negro si el texto es blanco.
    pub border_color: Option<u32>,
    /// Posición en `BORDERS`.
    pub border_width: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            jpg: false,
            jpg_quality: 92,
            folder: None,
            remember: true,
            drawing: Drawing::default(),
            hotkey: Hotkey::default(),
            aids: Aids::default(),
            close_on_copy: true,
            background: true,
            tray_icon: true,
            told_background: false,
        }
    }
}

impl Default for Drawing {
    fn default() -> Self {
        Self {
            group: 1,
            variants: [0; GROUPS.len()],
            color: Color::CORAL.to_hex(),
            marker_color: Color::AMBER.to_hex(),
            width: 1,
            border_color: None,
            border_width: 1,
        }
    }
}

impl Drawing {
    pub fn border(&self) -> Border {
        Border {
            color: self.border_color.map(Color::hex),
            width: BORDERS[self.border_width],
        }
    }

    /// Un archivo tocado a mano o de otra versión no debe romper la app.
    fn is_valid(&self) -> bool {
        let known = |hex: u32| Color::PALETTE.iter().any(|c| c.to_hex() == hex);
        self.group < GROUPS.len()
            && self.variants.iter().zip(GROUPS).all(|(v, g)| *v < g.len())
            && known(self.color)
            && known(self.marker_color)
            && self.width < WIDTHS.len()
            && self.border_color.is_none_or(known)
            && self.border_width < BORDERS.len()
    }
}

impl Settings {
    pub fn format(&self) -> Format {
        if self.jpg {
            Format::Jpg(self.jpg_quality)
        } else {
            Format::Png
        }
    }

    pub fn load() -> Self {
        path().map_or_else(Self::default, |path| Self::load_from(&path))
    }

    pub fn save(&self) -> std::io::Result<()> {
        path().map_or(Ok(()), |path| self.save_to(&path))
    }

    fn load_from(path: &Path) -> Self {
        let mut settings: Self = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        if !settings.remember || !settings.drawing.is_valid() {
            settings.drawing = Drawing::default();
        }
        if !settings.hotkey.is_valid() {
            settings.hotkey = Hotkey::default();
        }
        if !settings.aids.is_valid() {
            settings.aids = Aids::default();
        }
        if !QUALITIES.iter().any(|(q, ..)| *q == settings.jpg_quality) {
            settings.jpg_quality = Self::default().jpg_quality;
        }
        settings
    }

    fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        // Se escribe aparte y se cambia de golpe: nunca queda un archivo a medias.
        let draft = path.with_extension("tmp");
        std::fs::write(&draft, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&draft, path)
    }
}

fn path() -> Option<PathBuf> {
    let folder = std::env::var_os("APPDATA")?;
    Some(Path::new(&folder).join("Nibshot").join("preferencias.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_file(name: &str, test: impl FnOnce(&Path)) {
        let folder = std::env::temp_dir().join(format!("nibshot-{name}-{}", std::process::id()));
        test(&folder.join("preferencias.json"));
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn settings_survive_a_restart() {
        with_file("ida-vuelta", |path| {
            let mut settings = Settings {
                jpg: true,
                jpg_quality: 100,
                close_on_copy: false,
                background: false,
                tray_icon: false,
                aids: Aids {
                    lens: 0,
                    axes: false,
                },
                hotkey: Hotkey {
                    shift: true,
                    key: 0x41,
                    ..Default::default()
                },
                folder: Some("D:\\Capturas ñ".into()),
                ..Default::default()
            };
            settings.drawing.group = 3;
            settings.drawing.variants[3] = 2;
            settings.drawing.border_color = Some(Color::BLUE.to_hex());
            settings.save_to(path).unwrap();
            settings.save_to(path).unwrap();
            assert_eq!(Settings::load_from(path), settings);

            settings.remember = false;
            settings.save_to(path).unwrap();
            let loaded = Settings::load_from(path);
            assert_eq!(loaded.drawing, Drawing::default());
            assert!(loaded.jpg);
        });
    }

    #[test]
    fn bad_files_fall_back_to_defaults() {
        with_file("roto", |path| {
            assert_eq!(Settings::load_from(path), Settings::default());
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            for bad in [
                "{",
                "[]",
                r#"{"drawing":{"group":99}}"#,
                r#"{"drawing":{"variants":[9,9,9,9,9,9,9,9]}}"#,
                r#"{"hotkey":{"key":65}}"#,
                r#"{"aids":{"lens":200}}"#,
                r#"{"jpg_quality":0,"cosa_nueva":1}"#,
            ] {
                std::fs::write(path, bad).unwrap();
                assert_eq!(Settings::load_from(path), Settings::default(), "{bad}");
            }
        });
    }
}
