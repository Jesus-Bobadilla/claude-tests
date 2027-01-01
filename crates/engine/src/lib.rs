//! Ties the engines together behind one object. STUB: same signatures as the real one.
use anyhow::Result;
use std::{path::PathBuf, sync::Arc};
pub use ve_audio::{Meter, MeterSnapshot};
use ve_core::*;
use ve_gpu::{Gpu, GpuImage};
pub use ve_media::Waveform;

#[derive(Debug)]
pub enum EngineEvent {
    /// Analysed and ready for the media list.
    Imported(MediaItem),
    ImportFailed { path: PathBuf, error: String },
    ProxyProgress { media: MediaId, progress: f32 },
    ProxyReady { media: MediaId, path: PathBuf },
    Warning(String),
}

/// Small picture for the interface: sRGB, straight alpha.
#[derive(Clone, Debug)]
pub struct Thumb { pub width: u32, pub height: u32, pub rgba: Vec<u8> }

pub struct Engine { gpu: Gpu, project: Arc<Project>, pos: Time, playing: bool, rate: f64, t0: std::time::Instant, from: Time }

impl Engine {
    pub fn new(gpu: Gpu) -> Result<Self> {
        Ok(Self { gpu, project: Arc::new(Project::default()), pos: Time::ZERO, playing: false, rate: 1.0, t0: std::time::Instant::now(), from: Time::ZERO })
    }
    pub fn gpu(&self) -> &Gpu { &self.gpu }
    /// Call whenever the project changes. Cheap.
    pub fn set_project(&mut self, p: Arc<Project>) { self.project = p; }

    // Transport. Position belongs to the active sequence.
    pub fn play(&mut self) { self.playing = true; self.from = self.pos; self.t0 = std::time::Instant::now(); }
    pub fn pause(&mut self) { self.pos = self.position(); self.playing = false; }
    pub fn is_playing(&self) -> bool { self.playing }
    /// 1 normal, 2 double, -1 backwards.
    pub fn set_rate(&mut self, r: f64) { let p = self.position(); self.seek(p); self.rate = r; }
    pub fn rate(&self) -> f64 { self.rate }
    pub fn seek(&mut self, t: Time) { self.pos = t.max(Time::ZERO); self.from = self.pos; self.t0 = std::time::Instant::now(); }
    pub fn position(&self) -> Time { if self.playing { (self.from + Time::from_secs(self.t0.elapsed().as_secs_f64() * self.rate)).max(Time::ZERO) } else { self.pos } }
    pub fn set_loop(&mut self, _range: Option<(Time, Time)>) {}

    /// Picture of the active sequence at the current position, `Rgba8Unorm` with sRGB values, ready for egui.
    /// Never waits for decoding: while a frame is on its way the previous one is returned. Cached when nothing changed.
    pub fn preview(&mut self, _size: (u32, u32)) -> Option<GpuImage> { None }
    /// True while the picture shown is not the final one yet: ask for another repaint soon.
    pub fn preview_pending(&self) -> bool { false }
    pub fn meters(&self) -> MeterSnapshot { MeterSnapshot::default() }

    /// Analyse files in the background; results come from `poll`.
    pub fn import(&mut self, _paths: Vec<PathBuf>) {}
    /// Light copy of a video for smooth preview, made in the background. Progress and result come from `poll`.
    pub fn make_proxy(&mut self, _media: MediaId) {}
    pub fn cancel_proxy(&mut self, _media: MediaId) {}
    /// Called from any thread when something is ready to be shown, so the interface can sleep meanwhile.
    pub fn set_waker(&mut self, _f: Arc<dyn Fn() + Send + Sync>) {}
    pub fn poll(&mut self) -> Vec<EngineEvent> { vec![] }
    /// Returns what is ready and orders what is not. `height` in pixels.
    pub fn thumbnail(&mut self, _media: MediaId, _t: Time, _height: u32) -> Option<Arc<Thumb>> { None }
    pub fn waveform(&mut self, _media: MediaId) -> Option<Arc<Waveform>> { None }
}
