//! Iconos propios, incluidos dentro del ejecutable.

use std::borrow::Cow;

use anyhow::Result;
use gpui::{AssetSource, SharedString};

pub struct Icons;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        const ICONS: &[(&str, &[u8])] = &[
            $(($name, include_bytes!(concat!("../assets/iconos/", $name, ".svg")))),*
        ];
    };
}

icons!(
    "abrir",
    "agarre",
    "ajustes",
    "capturar",
    "contador",
    "copiar",
    "desenfoque",
    "deshacer",
    "elipse",
    "flecha-curva",
    "flecha-doble",
    "flecha-fina",
    "flecha",
    "guardar",
    "imagen",
    "lapiz",
    "leer-texto",
    "linea",
    "marcador",
    "nube",
    "pixelado",
    "quitar-recorte",
    "recortar",
    "recuadro-relleno",
    "recuadro",
    "rehacer",
    "seleccionar",
    "tapado",
    "texto-contorno",
    "texto-fondo",
    "texto",
    "variantes",
);

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let icon = ICONS.iter().find(|(name, _)| *name == path);
        Ok(icon.map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS.iter().map(|(name, _)| (*name).into()).collect())
    }
}
