//! Decoded pictures and sound, and the traits that let engines ask for them without knowing FFmpeg.
use crate::{ids::MediaId, time::Time};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColorMatrix {
    Bt601,
    Bt709,
    Bt2020,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Transfer {
    Srgb,
    Bt709,
    Linear,
    Pq,
    Hlg,
}

/// One plane of samples. `stride` is in bytes.
#[derive(Clone, Debug)]
pub struct Plane {
    pub data: Vec<u8>,
    pub stride: usize,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug)]
pub enum Pixels {
    /// Planar Y, Cb, Cr with 8 bits (`bits == 8`, one byte) or 9..=16 bits (two little-endian bytes, LSB aligned).
    /// Chroma planes may have any subsampling; their size tells which.
    Yuv { planes: [Plane; 3], bits: u32, matrix: ColorMatrix, full_range: bool },
    /// Straight (not premultiplied) alpha.
    Rgba8(Plane),
    /// Straight alpha, 16 bits little-endian per channel.
    Rgba16(Plane),
}

#[derive(Clone, Debug)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: Pixels,
    pub transfer: Transfer,
    /// Clockwise quarter turns needed to show it upright.
    pub quarter_turns: u8,
    /// Display time inside the media file (first frame = 0).
    pub pts: Time,
    /// Width of a pixel divided by its height.
    pub pixel_aspect: f32,
}
impl VideoFrame {
    /// Size once rotated and with square pixels.
    pub fn display_size(&self) -> (u32, u32) {
        let w = (self.width as f32 * self.pixel_aspect).round().max(1.0) as u32;
        if self.quarter_turns % 2 == 1 { (self.height, w) } else { (w, self.height) }
    }
}

/// Where the mixer reads sound from. Implemented by `ve-media`; tests use synthetic sources.
pub trait AudioSource: Send {
    /// Fill `out` (interleaved stereo) with media samples starting at `start` frames, at `rate` Hz.
    /// Positions outside the media are silence. Returns false when data was not available.
    fn read(&mut self, media: MediaId, start: i64, rate: u32, out: &mut [f32]) -> bool;
}

/// Where the compositor reads pictures from.
pub trait FrameSource {
    /// The frame shown at `t` of the media file, clamped to its first and last frame.
    fn frame(&mut self, media: MediaId, t: Time) -> Option<Arc<VideoFrame>>;
}
