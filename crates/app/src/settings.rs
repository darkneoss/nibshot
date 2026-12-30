//! Preferencias, guardadas en `%APPDATA%\\Nibshot\\preferencias.json`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use nibshot_core::export::Format;
use nibshot_core::{Border, Color, StampKind, Tool};
use nibshot_win::agent::{Aids, Kind};
use nibshot_win::hotkey::Hotkey;
use serde::{Deserialize, Serialize};

use crate::editor::{GROUPS, Mode, WIDTHS};
use crate::keys::{self, Command, Shortcut};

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
    /// Atajos globales: capturar, con desplazamiento y grabar.
    pub hotkey: Option<Hotkey>,
    pub scroll_hotkey: Option<Hotkey>,
    pub video_hotkey: Option<Hotkey>,
    /// Los de la ventana que no son los de serie; vacío es sin atajo.
    pub keys: BTreeMap<String, String>,
    /// Lupa y ejes al capturar.
    pub aids: Aids,
    /// Copiar la imagen cierra también la ventana.
    pub close_on_copy: bool,
    /// Arrastrar la pestaña aparta la ventana, y entregar el archivo la cierra.
    pub hide_on_drag: bool,
    /// Guardar sola una copia de cada captura, y dónde; `None` es Imágenes\Nibshot.
    pub keep_copies: bool,
    pub copies_folder: Option<PathBuf>,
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
    /// Y cada sello, el suyo, en el orden de `StampKind::ALL`.
    pub stamp_colors: [u32; StampKind::ALL.len()],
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
            hotkey: Some(Hotkey::default()),
            scroll_hotkey: None,
            video_hotkey: Some(Hotkey::VIDEO),
            keys: BTreeMap::new(),
            aids: Aids::default(),
            close_on_copy: true,
            hide_on_drag: true,
            keep_copies: false,
            copies_folder: None,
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
            stamp_colors: StampKind::ALL.map(|kind| kind.color().to_hex()),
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

    pub fn color_of(&self, mode: Mode) -> u32 {
        match mode {
            Mode::Draw(Tool::Marker) => self.marker_color,
            Mode::Draw(Tool::Stamp(kind)) => self.stamp_colors[kind as usize],
            _ => self.color,
        }
    }

    pub fn color_for(&mut self, mode: Mode) -> &mut u32 {
        match mode {
            Mode::Draw(Tool::Marker) => &mut self.marker_color,
            Mode::Draw(Tool::Stamp(kind)) => &mut self.stamp_colors[kind as usize],
            _ => &mut self.color,
        }
    }

    /// Un archivo tocado a mano o de otra versión no debe romper la app.
    fn is_valid(&self) -> bool {
        let known = |hex: u32| Color::PALETTE.iter().any(|c| c.to_hex() == hex);
        self.group < GROUPS.len()
            && self.variants.iter().zip(GROUPS).all(|(v, g)| *v < g.len())
            && known(self.color)
            && known(self.marker_color)
            && self.stamp_colors.iter().all(|c| known(*c))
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

    pub fn copies_folder(&self) -> Option<PathBuf> {
        let usual = || Some(nibshot_win::pictures_folder()?.join(crate::APP_NAME));
        self.copies_folder.clone().or_else(usual)
    }

    pub fn hotkey(&self, kind: Kind) -> Option<Hotkey> {
        match kind {
            Kind::Image => self.hotkey,
            Kind::Scroll => self.scroll_hotkey,
            Kind::Video => self.video_hotkey,
        }
    }

    pub fn set_hotkey(&mut self, kind: Kind, new: Option<Hotkey>) {
        *match kind {
            Kind::Image => &mut self.hotkey,
            Kind::Scroll => &mut self.scroll_hotkey,
            Kind::Video => &mut self.video_hotkey,
        } = new;
    }

    pub fn shortcut(&self, command: Command) -> Option<Shortcut> {
        match self.keys.get(&command.id()) {
            Some(text) => Shortcut::parse(text),
            None => command.default_shortcut(),
        }
    }

    pub fn set_shortcut(&mut self, command: Command, new: Option<Shortcut>) {
        if new == command.default_shortcut() {
            self.keys.remove(&command.id());
        } else {
            let text = new.map_or_else(String::new, |new| new.write());
            self.keys.insert(command.id(), text);
        }
    }

    /// Qué hace una tecla en la ventana.
    pub fn command_for(&self, pressed: &Shortcut) -> Option<Command> {
        keys::in_window().find(|command| self.shortcut(*command).as_ref() == Some(pressed))
    }

    /// Las teclas de cualquier acción, para enseñarlas. Vacío si no tiene.
    pub fn keys_label(&self, command: Command) -> String {
        match command {
            Command::Capture(kind) => self.hotkey(kind).map(|h| h.label()),
            _ => self.shortcut(command).map(|s| s.label()),
        }
        .unwrap_or_default()
    }

    pub fn reset_keys(&mut self) {
        let Self {
            hotkey,
            scroll_hotkey,
            video_hotkey,
            keys,
            ..
        } = Self::default();
        self.hotkey = hotkey;
        self.scroll_hotkey = scroll_hotkey;
        self.video_hotkey = video_hotkey;
        self.keys = keys;
    }

    /// Quién más usa ya esas teclas.
    pub fn user_of(&self, label: &str, except: Command) -> Option<Command> {
        keys::CAPTURES
            .into_iter()
            .chain(keys::in_window())
            .find(|c| *c != except && self.keys_label(*c) == label)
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
        for kind in [Kind::Image, Kind::Scroll, Kind::Video] {
            if settings.hotkey(kind).is_some_and(|h| !h.is_valid()) {
                settings.set_hotkey(kind, Self::default().hotkey(kind));
            }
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
                hide_on_drag: false,
                keep_copies: true,
                copies_folder: Some("D:\\Copias".into()),
                background: false,
                tray_icon: false,
                aids: Aids {
                    lens: 0,
                    axes: false,
                },
                hotkey: Some(Hotkey {
                    shift: true,
                    key: 0x41,
                    ..Default::default()
                }),
                video_hotkey: None,
                folder: Some("D:\\Capturas ñ".into()),
                ..Default::default()
            };
            settings.drawing.group = 3;
            settings.drawing.variants[3] = 2;
            let star = Mode::Draw(Tool::Stamp(StampKind::Star));
            *settings.drawing.color_for(star) = Color::BLUE.to_hex();
            assert_eq!(settings.drawing.color_of(star), Color::BLUE.to_hex());
            assert_eq!(settings.drawing.color, Color::CORAL.to_hex());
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
    fn shortcuts_can_be_changed_removed_and_restored() {
        let rect = Command::Tool(Mode::Draw(Tool::Rect));
        let key = |text| Shortcut::parse(text).unwrap();
        let mut settings = Settings::default();
        assert_eq!(settings.command_for(&key("r")), Some(rect));
        settings.set_shortcut(rect, Some(key("ctrl-shift-r")));
        assert_eq!(settings.command_for(&key("r")), None);
        assert_eq!(settings.command_for(&key("ctrl-shift-r")), Some(rect));
        let label = settings.keys_label(rect);
        assert_eq!(settings.user_of(&label, Command::Copy), Some(rect));
        assert_eq!(settings.user_of(&label, rect), None);
        // La T no impone un estilo: usa el último.
        assert_eq!(settings.command_for(&key("t")), Some(Command::Text));

        settings.set_shortcut(rect, None);
        settings.set_shortcut(Command::Fit, Some(key("f2")));
        with_file("teclas", |path| {
            settings.save_to(path).unwrap();
            assert_eq!(Settings::load_from(path), settings);
        });
        assert_eq!(settings.keys_label(rect), "");
        // Volver a la de serie no deja rastro.
        settings.set_shortcut(rect, rect.default_shortcut());
        settings.set_shortcut(Command::Fit, Command::Fit.default_shortcut());
        assert_eq!(settings, Settings::default());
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
