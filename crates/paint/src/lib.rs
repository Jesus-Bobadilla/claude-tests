//! Texture editor engine: layered painting on a square picture, on the flat canvas or straight on a 3D model.
//!
//! * [`PaintDoc`] holds the layers, the undo history and the composited result. Everything is done on the CPU in
//!   256×256 tiles; the GPU only receives the rectangles that changed ([`PaintDoc::maps`]).
//! * Values are stored with 16 bits per channel, sRGB encoded, **premultiplied**, so soft strokes do not band and
//!   transparent borders never turn dark. Layers are blended in sRGB encoded space, as other painting programs do.
//! * Coordinates are UV (0..1, `v` down, like the textures of glTF). Texel `(x, y)` covers `x/size .. (x+1)/size`.
//! * Undo keeps the previous layers, which share every tile that did not change: a step costs only what it touched.
//!
//! ```no_run
//! # use ve_paint::*; use glam::vec2;
//! # fn f(gpu: &ve_gpu::Gpu) -> anyhow::Result<()> {
//! let mut doc = PaintDoc::new(2048);
//! doc.begin_stroke(&Brush { size: 80.0, material: PaintMaterial::color([0.8, 0.1, 0.1, 1.0]), ..Brush::default() })?;
//! doc.stroke_to(StrokePoint::new(vec2(0.2, 0.5)));
//! doc.stroke_to(StrokePoint::new(vec2(0.8, 0.5)));
//! doc.end_stroke();
//! let maps = doc.maps(gpu);
//! # let _ = maps; Ok(()) }
//! ```
mod blend;
mod brush;
mod composite;
mod doc;
mod file;
mod fill;
mod layer;
mod material;
mod mesh;
mod noise;
mod stroke;
mod tiles;

#[cfg(test)]
mod tests;

pub use blend::blend_channel;
pub use brush::{Brush, BrushShape, Stamp, StrokePoint, Symmetry, Tool};
pub use composite::ExportMap;
pub use doc::{LayerId, PaintDoc};
pub use file::EXTENSION;
pub use fill::{Gradient, GradientKind};
pub use layer::{ImageSource, Layer, LayerKind, Placement};
pub use material::{Channel, Channels, PaintMaterial};
pub use mesh::{HitPoint, MeshIndex, PADDING, uv_lines};
pub use noise::{Noise, NoiseKind};
pub use tiles::TILE;
pub use ve_core::BlendMode;
pub use ve_gpu::PaintedMaps;
