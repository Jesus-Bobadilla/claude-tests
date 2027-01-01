//! Mixer, effects, meters and playback.
mod device;
mod dsp;
mod fx;
mod loudness;
mod mixer;
mod player;
mod voice;

use std::collections::HashMap;
use ve_core::{BusId, EffectId, TrackId};

pub use fx::{compressor_curve, eq_response, eq_response_at};
pub use loudness::{Loudness, analyze, gain_to_target};
pub use mixer::Mixer;
pub use player::Player;

/// Linear levels, left and right.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Meter {
    /// Largest sample.
    pub peak: [f32; 2],
    /// Root mean square.
    pub rms: [f32; 2],
}

/// Levels of a whole desk at one moment.
#[derive(Clone, Debug, Default)]
pub struct MeterSnapshot {
    /// After fader, pan, mute and solo.
    pub tracks: HashMap<TrackId, Meter>,
    /// After the fader of the bus.
    pub buses: HashMap<BusId, Meter>,
    /// What comes out.
    pub master: Meter,
    /// Positive dB being removed by each dynamics effect.
    pub reduction: HashMap<EffectId, f32>,
}
