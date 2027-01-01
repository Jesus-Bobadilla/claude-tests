//! 2D compositor: puts clips, text, 3D scenes and nested timelines together and applies effects, masks, blend
//! modes and transitions. The same code draws the preview and the export.
//!
//! How a clip is drawn:
//! 1. Its picture is decoded, rasterised or asked to somebody else.
//! 2. Effects that only look at one pixel run while it is placed on the canvas, in the same pass. When there are
//!    filters that need neighbours (blur, sharpen...) the picture first goes to a surface of its own.
//! 3. Masks cut it, and it is blended.
//! 4. Glow and shadows are added around it on the canvas. They always come after the other effects of the clip,
//!    wherever they are in the stack.
//!
//! Distances are sequence pixels before the clip's own scale: a clip reduced to a half has half the blur.
mod compositor;
mod ctx;
mod geometry;
mod lut;
mod ops;
mod scopes;
mod text;
mod upload;

pub use compositor::{Compositor, RenderOptions, SceneSource};
pub use geometry::{ClipQuad, clip_at_point, clip_quad};
pub use lut::{Cube, Curve, parse_cube};
pub use scopes::{Histogram, ScopeImage, Scopes};
pub use text::{DEFAULT_FONT, font_families};
pub use upload::FrameUploader;
