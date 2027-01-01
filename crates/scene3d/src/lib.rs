//! Real time 3D for the editor: imports models, draws [`ve_core::Scene3D`] with physically based materials on a
//! transparent background so that it can go over video, and answers what is under the mouse.
//!
//! # Light
//! * A directional light of intensity 1 facing a white matte surface gives exactly white (1.0 linear), before tone
//!   mapping and without ambient light. Point and spot lights do the same at 1 m and fall with the square of the distance.
//! * `Environment::tonemap` applies the Khronos PBR Neutral curve to everything but `background` and the backdrop. Without
//!   it, an unlit surface comes out with exactly the colour it was given.
//! * `Environment::exposure` multiplies every surface by 2^EV, unlit ones too.
//! * Panoramas show their centre towards -Z, which is where a camera without rotation looks.
mod ao;
mod bvh;
mod env;
pub mod gizmo;
mod helpers;
mod import;
mod library;
mod model;
mod pick;
mod renderer;
mod shadows;
mod shapes;
mod textures;
mod view;

pub use library::ModelCache;
pub use model::{Aabb, ModelInfo};
pub use pick::{PaintMesh, PickHit};
pub use renderer::{SceneAssets, SceneRenderer};
pub use view::{EditorOverlay, OrbitCamera, SceneView, ViewCamera, pixel_ray, world_to_pixel};
