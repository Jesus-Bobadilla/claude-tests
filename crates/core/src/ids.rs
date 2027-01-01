//! Typed identifiers. They are unique inside a process and inside a saved project.
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(1);

pub fn next_raw() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}
/// Highest id handed out so far plus one. Saved with the project.
pub fn peek_next() -> u64 {
    NEXT.load(Ordering::Relaxed)
}
/// Called when loading a project so that new ids never collide with loaded ones.
pub fn reserve_below(n: u64) {
    NEXT.fetch_max(n, Ordering::Relaxed);
}

macro_rules! ids {($($(#[$m:meta])* $n:ident),* $(,)?) => {$(
    $(#[$m])*
    #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize, Deserialize)]
    #[serde(transparent)]
    pub struct $n(pub u64);
    impl $n {
        #[allow(clippy::new_without_default)]
        pub fn new() -> Self { Self(next_raw()) }
    }
)*}}

ids!(
    MediaId,
    SequenceId,
    TrackId,
    ClipId,
    /// Clips sharing a link move, split and delete together.
    LinkId,
    EffectId,
    BusId,
    SceneId,
    NodeId,
    TextureId,
    MarkerId,
);
