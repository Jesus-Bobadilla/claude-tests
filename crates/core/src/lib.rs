//! Document model and editing rules of the editor. No GPU, no FFmpeg, no interface.
pub mod anim;
pub mod effects;
pub mod frame;
pub mod history;
pub mod ids;
pub mod io;
pub mod ops;
pub mod project;
pub mod scene;
pub mod time;

pub use anim::{Animated, Interp, Keyframe};
pub use effects::{Effect, ParamValue};
pub use frame::{AudioSource, FrameSource, VideoFrame};
pub use glam;
pub use history::Editor;
pub use ids::*;
pub use project::*;
pub use scene::*;
pub use time::{FrameRate, Time};

/// Name of the program, in one place so it can be changed.
pub const APP_NAME: &str = "Montaje";
