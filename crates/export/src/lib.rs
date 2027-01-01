//! Writing the finished work: every frame of a sequence, exact, with its sound.
mod queue;

use anyhow::{Context, Result, bail};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use ve_core::*;
use ve_engine::{Offline, RenderOptions};
use ve_gpu::{Gpu, PendingRead};
use ve_media::{AudioCodec, AudioSettings, Encoder, EncoderSettings, FramePixels, VideoCodec, VideoSettings};

pub use queue::{ExportQueue, JobId, JobState, JobView};

/// What the person chooses, in their words.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    /// Plays everywhere. The usual choice.
    H264,
    /// Half the size, for recent devices.
    H265,
    /// Very large, keeps transparency, to go on editing elsewhere.
    ProRes4444,
    Gif,
    PngSequence,
    Wav,
    Mp3,
}
impl Format {
    pub const ALL: [Format; 7] =
        [Self::H264, Self::H265, Self::ProRes4444, Self::Gif, Self::PngSequence, Self::Wav, Self::Mp3];
    pub fn extension(self) -> &'static str {
        match self {
            Self::H264 | Self::H265 => "mp4",
            Self::ProRes4444 => "mov",
            Self::Gif => "gif",
            Self::PngSequence => "png",
            Self::Wav => "wav",
            Self::Mp3 => "mp3",
        }
    }
    pub fn has_video(self) -> bool {
        !matches!(self, Self::Wav | Self::Mp3)
    }
    pub fn has_audio(self) -> bool {
        !matches!(self, Self::Gif | Self::PngSequence)
    }
    pub fn has_alpha(self) -> bool {
        matches!(self, Self::ProRes4444 | Self::Gif | Self::PngSequence)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Quality {
    /// Small file, for messages.
    Light,
    /// Good for the web.
    Normal,
    /// Cannot be told from the original.
    High,
    /// To archive.
    Master,
}

#[derive(Clone, PartialEq, Debug)]
pub struct ExportSettings {
    pub path: PathBuf,
    pub sequence: SequenceId,
    /// `None` is the whole sequence.
    pub range: Option<(Time, Time)>,
    pub size: (u32, u32),
    pub fps: FrameRate,
    pub format: Format,
    pub quality: Quality,
    /// Use the graphics chip when it can write this format. Faster, slightly larger files.
    pub hardware: bool,
    /// Without the background colour, for formats that keep transparency.
    pub transparent: bool,
    /// Bring the sound to this loudness in LUFS (-14 is what YouTube uses).
    pub loudness: Option<f64>,
}
impl ExportSettings {
    /// Same size and rate as the sequence, H.264, high quality.
    pub fn new(p: &Project, sequence: SequenceId, path: impl Into<PathBuf>) -> Self {
        let s = p.sequence(sequence).map(|s| s.settings.clone()).unwrap_or_default();
        Self {
            path: path.into(),
            sequence,
            range: None,
            size: (s.width, s.height),
            fps: s.fps,
            format: Format::H264,
            quality: Quality::High,
            hardware: false,
            transparent: false,
            loudness: None,
        }
    }
    fn video(&self) -> Option<VideoSettings> {
        if !self.format.has_video() {
            return None;
        }
        let have = &ve_media::available_encoders().0;
        let hw = |a: VideoCodec, b: VideoCodec, soft: VideoCodec| {
            [a, b].into_iter().find(|c| self.hardware && have.contains(c)).unwrap_or(soft)
        };
        let codec = match self.format {
            Format::H264 => hw(VideoCodec::H264VideoToolbox, VideoCodec::H264Vaapi, VideoCodec::H264),
            Format::H265 => hw(VideoCodec::H265VideoToolbox, VideoCodec::H265VideoToolbox, VideoCodec::H265),
            Format::ProRes4444 => VideoCodec::ProRes4444,
            Format::Gif => VideoCodec::Gif,
            _ => VideoCodec::PngSequence,
        };
        let mut v = VideoSettings::new(self.size.0, self.size.1, self.fps, codec);
        // H.265 looks the same with a higher number.
        let more = if self.format == Format::H265 { 4 } else { 0 };
        (v.quality, v.preset) = match self.quality {
            Quality::Light => (28 + more, "fast".into()),
            Quality::Normal => (22 + more, "medium".into()),
            Quality::High => (18 + more, "medium".into()),
            Quality::Master => (12 + more, "slow".into()),
        };
        v.ten_bit = self.format == Format::H265;
        Some(v)
    }
    fn audio(&self, rate: u32) -> Option<AudioSettings> {
        let codec = match self.format {
            Format::H264 | Format::H265 => AudioCodec::Aac,
            Format::ProRes4444 | Format::Wav => AudioCodec::Pcm24,
            Format::Mp3 => AudioCodec::Mp3,
            _ => return None,
        };
        let mut a = AudioSettings::new(codec, rate);
        a.bitrate = match self.quality {
            Quality::Light => 128_000,
            Quality::Normal => 192_000,
            _ => 320_000,
        };
        Some(a)
    }
}

/// Ready-made choices for the export screen.
#[derive(Clone, Debug)]
pub struct Preset {
    /// Translation key: `export.preset.<id>`.
    pub id: &'static str,
    pub format: Format,
    pub quality: Quality,
    /// Height of the result, or the sequence's own.
    pub short_side: Option<u32>,
    pub loudness: Option<f64>,
}
pub fn presets() -> Vec<Preset> {
    let p = |id, format, quality, short_side, loudness| Preset { id, format, quality, short_side, loudness };
    vec![
        p("youtube", Format::H264, Quality::High, None, Some(-14.0)),
        p("messages", Format::H264, Quality::Light, Some(720), Some(-14.0)),
        p("master", Format::H264, Quality::Master, None, None),
        p("small", Format::H265, Quality::Normal, None, None),
        p("alpha", Format::ProRes4444, Quality::Master, None, None),
        p("gif", Format::Gif, Quality::Normal, Some(360), None),
        p("sound", Format::Mp3, Quality::High, None, Some(-14.0)),
    ]
}
/// Size with the same shape and the given short side, always even.
pub fn size_for(seq: &SequenceSettings, short_side: Option<u32>) -> (u32, u32) {
    let (w, h) = (seq.width.max(2), seq.height.max(2));
    let Some(s) = short_side.filter(|s| *s < w.min(h)) else { return (w & !1, h & !1) };
    let k = s as f64 / w.min(h) as f64;
    let even = |v: u32| ((v as f64 * k / 2.0).round() as u32 * 2).max(2);
    (even(w), even(h))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Measuring,
    Writing,
    Finishing,
}
#[derive(Clone, Copy, Debug)]
pub struct Progress {
    pub phase: Phase,
    pub fraction: f32,
    pub frame: i64,
    pub frames: i64,
    pub elapsed: Duration,
    /// Unknown at the beginning.
    pub remaining: Option<Duration>,
}
#[derive(Clone, Debug)]
pub struct Report {
    /// The file, or the first one of a sequence of pictures.
    pub path: PathBuf,
    pub frames: i64,
    pub duration: Time,
    pub elapsed: Duration,
    pub bytes: u64,
    /// Gain applied to reach the loudness asked for.
    pub gain_db: Option<f32>,
}

/// Error given when the person cancels.
#[derive(Debug)]
pub struct Cancelled;
impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Exportación cancelada")
    }
}
impl std::error::Error for Cancelled {}

/// Frames on their way from the GPU while the next ones are drawn.
const IN_FLIGHT: usize = 3;

/// The result must not replace a file that the project is made of.
fn refuse_own_files(p: &Project, out: &Path) -> Result<()> {
    let real = |x: &Path| std::fs::canonicalize(x).ok();
    if let Some(o) = real(out)
        && p.media
            .iter()
            .map(|m| &m.path)
            .chain(p.textures.iter().map(|t| &t.path))
            .chain(p.scenes.iter().filter_map(|s| s.environment.hdri.as_ref()))
            .any(|x| real(x).as_ref() == Some(&o))
    {
        bail!("«{}» es un archivo que usa el proyecto: elige otro nombre", out.display());
    }
    Ok(())
}

/// Exports in this thread. `progress` returns false to cancel; then nothing is left on disk.
pub fn export(
    gpu: &Gpu,
    project: &Arc<Project>,
    s: &ExportSettings,
    progress: &mut dyn FnMut(Progress) -> bool,
) -> Result<Report> {
    let begun = Instant::now();
    let seq = project.sequence(s.sequence).context("esa secuencia ya no existe")?;
    let rate = seq.settings.sample_rate;
    let (from, to) = s.range.unwrap_or((Time::ZERO, seq.duration()));
    let frames = if s.format.has_video() {
        ((to - from) + Time(s.fps.frame_duration().0 / 2)).to_frame(s.fps)
    } else {
        0
    };
    let samples = (to - from).to_samples(rate);
    if samples <= 0 || (s.format.has_video() && frames <= 0) {
        bail!("no hay nada que exportar: la línea de tiempo está vacía");
    }
    refuse_own_files(project, &s.path)?;
    if let Some(d) = s.path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d).with_context(|| format!("no se pudo crear la carpeta {}", d.display()))?;
    }
    let mut project = project.clone();
    let mut off = Offline::new(gpu, project.clone(), rate);

    let mut gain = None;
    if let Some(target) = s.loudness.filter(|_| s.format.has_audio()) {
        let mut go = |f: f32| {
            progress(Progress {
                phase: Phase::Measuring,
                fraction: f * 0.05,
                frame: 0,
                frames,
                elapsed: begun.elapsed(),
                remaining: None,
            })
        };
        match ve_audio::analyze(&project, s.sequence, (from, to), off.audio_source(), &mut go) {
            Ok(l) if l.integrated_lufs.is_finite() && l.integrated_lufs > -70.0 => {
                let db = (target - l.integrated_lufs) as f32;
                let p = Arc::make_mut(&mut project);
                if let Some(s) = p.sequence_mut(s.sequence) {
                    bring_to(&mut s.master, db);
                }
                off = Offline::new(gpu, project.clone(), rate);
                gain = Some(db);
            }
            Ok(_) => {} // Silence: nothing to measure.
            Err(e) => {
                if !progress(Progress {
                    phase: Phase::Measuring,
                    fraction: 0.0,
                    frame: 0,
                    frames,
                    elapsed: begun.elapsed(),
                    remaining: None,
                }) {
                    bail!(Cancelled);
                }
                return Err(e);
            }
        }
    }

    let mut enc = Encoder::create(&s.path, EncoderSettings { video: s.video(), audio: s.audio(rate) })?;
    let mut waiting: VecDeque<(i64, PendingRead)> = VecDeque::new();
    let deep = s.format == Format::ProRes4444;
    let first = from.to_samples(rate);
    let mut sent = 0;
    let mut sound = vec![];
    let opts =
        RenderOptions { transparent: s.transparent && s.format.has_alpha(), ..RenderOptions::new(s.size) };
    let steps = if s.format.has_video() { frames } else { (samples + 4095) / 4096 };
    let started = Instant::now();
    for n in 0..steps {
        if s.format.has_video() {
            let img = off.frame(s.sequence, from + Time::from_frame(n, s.fps), &opts)?;
            let read = if deep {
                gpu.start_read(&gpu.encode_srgb16(&img), 8)
            } else {
                gpu.start_read(&gpu.encode_srgb(&img), 4)
            };
            waiting.push_back((n, read));
            if waiting.len() >= IN_FLIGHT {
                write(&mut enc, waiting.pop_front(), deep)?;
            }
        }
        if s.format.has_audio() {
            let until = if !s.format.has_video() {
                ((n + 1) * 4096).min(samples)
            } else if n + 1 == steps {
                samples
            } else {
                Time::from_frame(n + 1, s.fps).to_samples(rate).min(samples)
            };
            if until > sent {
                sound.resize((until - sent) as usize * 2, 0.0);
                off.sound(s.sequence, first + sent, &mut sound)?;
                enc.push_audio(&sound)?;
                sent = until;
            }
        }
        let done = (n + 1) as f32 / steps as f32;
        let spent = started.elapsed();
        let remaining = (n > 10).then(|| spent.mul_f32((1.0 - done) / done));
        let base = if s.loudness.is_some() { 0.05 } else { 0.0 };
        if !progress(Progress {
            phase: Phase::Writing,
            fraction: base + done * (0.99 - base),
            frame: n + 1,
            frames: steps,
            elapsed: begun.elapsed(),
            remaining,
        }) {
            bail!(Cancelled);
        }
    }
    while !waiting.is_empty() {
        write(&mut enc, waiting.pop_front(), deep)?;
    }
    progress(Progress {
        phase: Phase::Finishing,
        fraction: 0.99,
        frame: steps,
        frames: steps,
        elapsed: begun.elapsed(),
        remaining: None,
    });
    enc.finish()?;
    // A sequence of pictures is as many files as frames.
    let picture = |n: i64| {
        s.path.with_file_name(format!(
            "{}_{n:05}.png",
            s.path.file_stem().unwrap_or_default().to_string_lossy()
        ))
    };
    let files: Vec<PathBuf> = if s.format == Format::PngSequence {
        (0..frames).map(picture).collect()
    } else {
        vec![s.path.clone()]
    };
    let bytes = files.iter().filter_map(|f| std::fs::metadata(f).ok()).map(|m| m.len()).sum();
    Ok(Report {
        path: files.into_iter().next().unwrap_or_default(),
        frames,
        duration: to - from,
        elapsed: begun.elapsed(),
        bytes,
        gain_db: gain,
    })
}

fn write(enc: &mut Encoder, next: Option<(i64, PendingRead)>, deep: bool) -> Result<()> {
    let Some((n, read)) = next else { return Ok(()) };
    let bytes = read.finish()?;
    if deep {
        enc.push_video(FramePixels::Rgba16(&ve_gpu::half_to_unorm16(&bytes)), n)
    } else {
        enc.push_video(FramePixels::Rgba8(&bytes), n)
    }
}

/// Louder through a limiter, so peaks never clip; quieter with the fader.
fn bring_to(m: &mut Master, db: f32) {
    if db <= 0.0 {
        m.volume_db.base += db;
        for k in &mut m.volume_db.keys {
            k.value += db;
        }
    } else if let Some(l) = Effect::new("limiter") {
        m.effects.push(l.with("gain", db.min(24.0)).with("ceiling", -1.0));
    }
}

/// One frame as a picture. Keeps transparency with `.png`.
pub fn export_frame(
    gpu: &Gpu,
    project: &Arc<Project>,
    sequence: SequenceId,
    t: Time,
    size: (u32, u32),
    transparent: bool,
    path: &Path,
) -> Result<()> {
    let rate = project.sequence(sequence).context("esa secuencia ya no existe")?.settings.sample_rate;
    refuse_own_files(project, path)?;
    if let Some(d) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d)?;
    }
    let mut off = Offline::new(gpu, project.clone(), rate);
    let img = off.frame(sequence, t, &RenderOptions { transparent, ..RenderOptions::new(size) })?;
    let px = gpu.read_rgba8(&img)?;
    ve_media::save_image(path, size.0, size.1, &px)
}
