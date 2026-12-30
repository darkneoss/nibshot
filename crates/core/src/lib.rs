//! Lógica de anotaciones: no conoce ni la interfaz ni Windows (salvo dónde guarda sus fuentes).

pub mod annotation;
pub mod document;
mod erase;
pub mod export;
pub mod load;
pub mod privacy;
pub mod render;
pub mod stitch;
pub mod text;
pub mod words;

pub use annotation::{
    Annotation, ArrowStyle, Border, Color, HideStyle, Point, Shape, StampKind, TextStyle, Tool,
};
pub use document::{Document, Frame};
pub use words::{Word, Words};
