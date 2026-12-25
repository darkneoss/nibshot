//! Lógica de anotaciones: no conoce ni la interfaz ni Windows (salvo dónde guarda sus fuentes).

pub mod annotation;
pub mod document;
pub mod export;
pub mod load;
pub mod render;
pub mod text;

pub use annotation::{
    Annotation, ArrowStyle, Border, Color, HideStyle, Point, Shape, TextStyle, Tool,
};
pub use document::{Document, Frame};
