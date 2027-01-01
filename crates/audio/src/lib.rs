//! Mixer, effects, meters and playback.
use std::collections::HashMap;
use ve_core::{BusId, EffectId, TrackId};

/// Linear levels, left and right.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Meter { pub peak: [f32; 2], pub rms: [f32; 2] }

#[derive(Clone, Debug, Default)]
pub struct MeterSnapshot {
    pub tracks: HashMap<TrackId, Meter>,
    pub buses: HashMap<BusId, Meter>,
    pub master: Meter,
    /// Positive dB being removed by each dynamics effect.
    pub reduction: HashMap<EffectId, f32>,
}
