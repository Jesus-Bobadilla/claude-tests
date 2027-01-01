//! Reading and writing media files with FFmpeg.
use ve_core::Time;

/// Peaks of a sound file, for drawing.
#[derive(Clone, Debug, Default)]
pub struct Waveform {
    /// Peaks per second.
    pub rate: u32,
    /// (min, max) of the loudest channel in -1..=1.
    pub peaks: Vec<(f32, f32)>,
}
impl Waveform {
    /// Min and max between two instants.
    pub fn range(&self, from: Time, to: Time) -> (f32, f32) {
        let a = from.to_samples(self.rate.max(1)).max(0) as usize;
        let b = (to.to_samples(self.rate.max(1)).max(0) as usize).max(a + 1).min(self.peaks.len());
        self.peaks.get(a..b).unwrap_or_default().iter().fold((0.0, 0.0), |m, p| (m.0.min(p.0), m.1.max(p.1)))
    }
}
