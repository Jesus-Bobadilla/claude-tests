//! Reading and writing media files with FFmpeg.
//!
//! Times given by this crate count from the first frame of a file (or from its first sample if it only has sound),
//! whatever clock the container uses, and picture and sound share that origin.
mod audio;
mod av;
mod encode;
mod errors;
mod picture;
mod probe;
mod proxy;
mod server;
mod small;
mod still;
mod video;

pub use audio::{AudioReader, AudioServer};
pub use encode::{
    AudioCodec, AudioSettings, Encoder, EncoderSettings, FramePixels, VideoCodec, VideoSettings,
    available_encoders,
};
pub use probe::{import, probe};
pub use proxy::make_proxy;
pub use server::{BlockingFrames, FrameResult, FrameServer, FrameServerOptions, RealtimeFrames};
pub use small::{MediaCache, Thumb, thumbnail, waveform};
pub use still::{load_image, save_image};
pub use video::{ReaderOptions, VideoReader};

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
