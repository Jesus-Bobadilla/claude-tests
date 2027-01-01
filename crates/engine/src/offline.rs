//! Drawing and mixing without a clock: every frame is exact, however long it takes.
use crate::Stage;
use anyhow::{Result, bail};
use std::sync::Arc;
use ve_audio::Mixer;
use ve_core::*;
use ve_gpu::{Gpu, GpuImage};
use ve_media::{AudioServer, BlockingFrames, FrameServer, FrameServerOptions};
use ve_render::RenderOptions;

pub struct Offline {
    pub project: Arc<Project>,
    stage: Stage,
    frames: Arc<FrameServer>,
    audio: AudioServer,
    mixer: Mixer,
}

impl Offline {
    /// Always reads the original files, never the light copies.
    pub fn new(gpu: &Gpu, project: Arc<Project>, sample_rate: u32) -> Self {
        let frames = Arc::new(FrameServer::new(FrameServerOptions::default()));
        frames.set_media(&project.media, false);
        let audio = AudioServer::new();
        audio.set_media(&project.media);
        let mut stage = Stage::new(gpu);
        stage.expect_textures(&project);
        Self { stage, frames, audio, mixer: Mixer::new(sample_rate), project }
    }
    /// Picture at `t`. Fails if a file cannot be read, instead of leaving a hole in the result.
    pub fn frame(&mut self, seq: SequenceId, t: Time, opts: &RenderOptions) -> Result<GpuImage> {
        let p = self.project.clone();
        let (mut a, mut b) = (BlockingFrames(self.frames.clone()), BlockingFrames(self.frames.clone()));
        let img = self.stage.render(&p, seq, t, opts, &mut a, &mut b);
        self.check(self.frames.take_errors())?;
        if let Some(w) = self.stage.warnings().into_iter().next() {
            bail!("{w}");
        }
        Ok(img)
    }
    /// Sound from sample `start` of the sequence, interleaved stereo.
    pub fn sound(&mut self, seq: SequenceId, start: i64, out: &mut [f32]) -> Result<()> {
        let p = self.project.clone();
        self.mixer.mix(&p, seq, start, out, &mut self.audio);
        self.check(self.audio.take_errors())
    }
    pub fn audio_source(&mut self) -> &mut AudioServer {
        &mut self.audio
    }
    pub fn stage(&mut self) -> &mut Stage {
        &mut self.stage
    }
    fn check(&self, e: Vec<(MediaId, String)>) -> Result<()> {
        if let Some((id, e)) = e.first() {
            bail!("{}: {e}", self.project.media(*id).map_or("archivo", |m| &m.name));
        }
        Ok(())
    }
}
