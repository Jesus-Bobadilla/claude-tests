//! The document. Plain data: cheap to clone, easy to save, and the only thing the engines receive.
use crate::{anim::Animated, effects::Effect, ids::*, scene::Scene3D, time::*};
use glam::Vec2;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const FORMAT_VERSION: u32 = 1;

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Project {
    pub version: u32,
    pub name: String,
    pub media: Vec<MediaItem>,
    pub sequences: Vec<Sequence>,
    pub scenes: Vec<Scene3D>,
    pub textures: Vec<TextureItem>,
    /// Sequence open in the timeline.
    pub active: SequenceId,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum MediaKind {
    Video,
    Audio,
    Image,
    Model,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct MediaItem {
    pub id: MediaId,
    pub name: String,
    pub path: PathBuf,
    pub kind: MediaKind,
    #[serde(default)]
    pub info: MediaInfo,
    /// Light copy used for preview only.
    #[serde(default)]
    pub proxy: Option<PathBuf>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaInfo {
    /// Zero for images and models.
    pub duration: Time,
    /// Display size: rotation and pixel aspect already applied.
    pub width: u32,
    pub height: u32,
    pub fps: FrameRate,
    pub has_video: bool,
    pub has_audio: bool,
    pub has_alpha: bool,
    pub sample_rate: u32,
    pub channels: u32,
    pub codec: String,
}

/// A hand painted texture. Its pixels live in their own file, managed by `ve-paint`.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct TextureItem {
    pub id: TextureId,
    pub name: String,
    pub size: u32,
    pub path: PathBuf,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct SequenceSettings {
    pub width: u32,
    pub height: u32,
    pub fps: FrameRate,
    pub sample_rate: u32,
    /// sRGB.
    pub background: [f32; 3],
}
impl Default for SequenceSettings {
    fn default() -> Self {
        Self { width: 1920, height: 1080, fps: FrameRate::FPS_30, sample_rate: 48_000, background: [0.0; 3] }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Sequence {
    pub id: SequenceId,
    pub name: String,
    pub settings: SequenceSettings,
    /// Bottom to top: the last one is drawn over the others.
    pub video: Vec<Track>,
    pub audio: Vec<Track>,
    #[serde(default)]
    pub buses: Vec<Bus>,
    #[serde(default)]
    pub master: Master,
    #[serde(default)]
    pub markers: Vec<Marker>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum TrackKind {
    Video,
    Audio,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Track {
    pub id: TrackId,
    pub kind: TrackKind,
    pub name: String,
    /// Sorted by start, never overlapping.
    pub clips: Vec<Clip>,
    #[serde(default)]
    pub locked: bool,
    /// Video tracks: not drawn. Audio tracks: silent.
    #[serde(default)]
    pub muted: bool,
    /// Audio tracks only.
    #[serde(default)]
    pub solo: bool,
    #[serde(default)]
    pub mix: ChannelMix,
}

/// Channel strip, used by audio tracks and buses. Key times are sequence times.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ChannelMix {
    pub volume_db: Animated<f32>,
    /// -1 left, 1 right.
    pub pan: Animated<f32>,
    pub effects: Vec<Effect>,
    /// `None` goes straight to the master.
    pub output: Option<BusId>,
    pub sends: Vec<Send>,
}
impl Default for ChannelMix {
    fn default() -> Self {
        Self { volume_db: 0.0.into(), pan: 0.0.into(), effects: vec![], output: None, sends: vec![] }
    }
}

/// Post-fader copy of a track into a bus.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Send {
    pub bus: BusId,
    pub level_db: Animated<f32>,
}

/// Buses feed the master only (their own `output` and `sends` are ignored), so there are no loops.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Bus {
    pub id: BusId,
    pub name: String,
    pub muted: bool,
    pub solo: bool,
    pub mix: ChannelMix,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Master {
    pub volume_db: Animated<f32>,
    pub effects: Vec<Effect>,
}
impl Default for Master {
    fn default() -> Self {
        Self { volume_db: 0.0.into(), effects: vec![] }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Marker {
    pub id: MarkerId,
    pub t: Time,
    pub name: String,
    pub color: [f32; 3],
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Source {
    /// Video or image file on a video track, sound of a file on an audio track.
    Media(MediaId),
    Text(TextSource),
    /// sRGB, straight alpha.
    Solid([f32; 4]),
    Gradient {
        from: [f32; 4],
        to: [f32; 4],
        angle: f32,
    },
    Scene(SceneId),
    /// Another timeline used as a clip.
    Sequence(SequenceId),
    /// Draws nothing; its effects and opacity apply to everything below it.
    Adjustment,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    SoftLight,
    Add,
    Subtract,
    Darken,
    Lighten,
    Difference,
    ColorDodge,
    ColorBurn,
}
impl BlendMode {
    pub const ALL: [BlendMode; 12] = [
        Self::Normal,
        Self::Multiply,
        Self::Screen,
        Self::Overlay,
        Self::SoftLight,
        Self::Add,
        Self::Subtract,
        Self::Darken,
        Self::Lighten,
        Self::Difference,
        Self::ColorDodge,
        Self::ColorBurn,
    ];
}

/// How the picture is sized on the canvas before `scale` applies.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum FitMode {
    #[default]
    Fit,
    Fill,
    Stretch,
    /// One media pixel is one sequence pixel.
    Original,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Transform2D {
    /// Offset from the centre of the canvas, in sequence pixels, y down.
    pub position: Animated<Vec2>,
    pub scale: Animated<Vec2>,
    /// Degrees, clockwise.
    pub rotation: Animated<f32>,
    /// Point of the picture (0..1) that `position` moves and rotation turns around.
    pub anchor: Vec2,
    /// Fractions removed from left, top, right, bottom.
    pub crop: Animated<[f32; 4]>,
    pub opacity: Animated<f32>,
    pub fit: FitMode,
}
impl Default for Transform2D {
    fn default() -> Self {
        Self {
            position: Vec2::ZERO.into(),
            scale: Vec2::ONE.into(),
            rotation: 0.0.into(),
            anchor: Vec2::splat(0.5),
            crop: [0.0; 4].into(),
            opacity: 1.0.into(),
            fit: FitMode::Fit,
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum MaskShape {
    Rect,
    Ellipse,
    /// Points in picture fractions, closed.
    Polygon(Vec<Vec2>),
}

/// Keeps what is inside. Coordinates are fractions of the clip's picture. Several masks add up.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Mask {
    pub shape: MaskShape,
    /// Ignored by polygons except as an offset from (0.5, 0.5).
    pub center: Animated<Vec2>,
    pub size: Animated<Vec2>,
    pub rotation: Animated<f32>,
    /// Soft edge as a fraction of the picture height.
    pub feather: Animated<f32>,
    pub invert: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum TransitionKind {
    Dissolve,
    FadeBlack,
    FadeWhite,
    WipeLeft,
    WipeRight,
    WipeUp,
    WipeDown,
    SlideLeft,
    SlideRight,
    PushLeft,
    PushUp,
    Zoom,
    Circle,
    Blur,
}
impl TransitionKind {
    pub const ALL: [TransitionKind; 14] = [
        Self::Dissolve,
        Self::FadeBlack,
        Self::FadeWhite,
        Self::WipeLeft,
        Self::WipeRight,
        Self::WipeUp,
        Self::WipeDown,
        Self::SlideLeft,
        Self::SlideRight,
        Self::PushLeft,
        Self::PushUp,
        Self::Zoom,
        Self::Circle,
        Self::Blur,
    ];
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Transition {
    pub kind: TransitionKind,
    pub duration: Time,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Clip {
    pub id: ClipId,
    pub name: String,
    pub source: Source,
    /// Position in the sequence.
    pub start: Time,
    /// Length in the sequence.
    pub duration: Time,
    /// Where reading of the source begins.
    pub source_in: Time,
    /// Length of the source, when it has one. Limits trimming.
    #[serde(default)]
    pub source_len: Option<Time>,
    /// 1 = normal, 0 = freeze, negative = backwards. Keys make speed ramps.
    pub speed: Animated<f64>,
    /// Keep the pitch of the sound when the speed changes.
    #[serde(default = "yes")]
    pub keep_pitch: bool,
    #[serde(default)]
    pub link: Option<LinkId>,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub transform: Transform2D,
    #[serde(default)]
    pub blend: BlendMode,
    /// Key times of everything in a clip are relative to the clip start.
    #[serde(default)]
    pub effects: Vec<Effect>,
    #[serde(default)]
    pub masks: Vec<Mask>,
    #[serde(default)]
    pub audio: ClipAudio,
    /// If another clip ends exactly where this one starts they mix; otherwise it comes from nothing.
    #[serde(default)]
    pub transition_in: Option<Transition>,
    /// Ignored when the next clip touches this one and has a `transition_in`.
    #[serde(default)]
    pub transition_out: Option<Transition>,
}
fn yes() -> bool {
    true
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipAudio {
    pub volume_db: Animated<f32>,
    pub pan: Animated<f32>,
    pub fade_in: Time,
    pub fade_out: Time,
}
impl Default for ClipAudio {
    fn default() -> Self {
        Self { volume_db: 0.0.into(), pan: 0.0.into(), fade_in: Time::ZERO, fade_out: Time::ZERO }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum TextAlign {
    Left,
    #[default]
    Center,
    Right,
}

/// Entrance animation. It plays backwards at the end of the clip when `animate_out` is set.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum TextAnimation {
    #[default]
    None,
    Fade,
    Typewriter,
    WordByWord,
    SlideUp,
    SlideLeft,
    Pop,
    LetterRise,
}
impl TextAnimation {
    pub const ALL: [TextAnimation; 8] = [
        Self::None,
        Self::Fade,
        Self::Typewriter,
        Self::WordByWord,
        Self::SlideUp,
        Self::SlideLeft,
        Self::Pop,
        Self::LetterRise,
    ];
}

/// Sizes in sequence pixels, colours in sRGB with straight alpha. Drawn centred on the canvas, `\n` breaks lines.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct TextSource {
    pub text: String,
    pub font: String,
    /// 100..=900.
    pub weight: u16,
    pub italic: bool,
    pub size: f32,
    pub color: [f32; 4],
    pub align: TextAlign,
    pub line_height: f32,
    pub letter_spacing: f32,
    pub outline_width: f32,
    pub outline_color: [f32; 4],
    pub shadow_color: [f32; 4],
    pub shadow_offset: Vec2,
    pub shadow_blur: f32,
    /// Alpha 0 means no box.
    pub box_color: [f32; 4],
    pub box_padding: f32,
    pub box_radius: f32,
    /// Lines wrap at this width. 0 means the canvas width.
    pub max_width: f32,
    pub animation: TextAnimation,
    pub animation_time: Time,
    pub animate_out: bool,
}
impl Default for TextSource {
    fn default() -> Self {
        Self {
            text: "Texto".into(),
            font: "Inter".into(),
            weight: 700,
            italic: false,
            size: 96.0,
            color: [1.0; 4],
            align: TextAlign::Center,
            line_height: 1.2,
            letter_spacing: 0.0,
            outline_width: 0.0,
            outline_color: [0.0, 0.0, 0.0, 1.0],
            shadow_color: [0.0; 4],
            shadow_offset: Vec2::new(0.0, 4.0),
            shadow_blur: 8.0,
            box_color: [0.0; 4],
            box_padding: 24.0,
            box_radius: 12.0,
            max_width: 0.0,
            animation: TextAnimation::None,
            animation_time: Time::from_millis(500),
            animate_out: false,
        }
    }
}

impl Clip {
    pub fn new(name: impl Into<String>, source: Source, start: Time, duration: Time) -> Self {
        Self {
            id: ClipId::new(),
            name: name.into(),
            source,
            start,
            duration,
            source_in: Time::ZERO,
            source_len: None,
            speed: 1.0.into(),
            keep_pitch: true,
            link: None,
            enabled: true,
            transform: Transform2D::default(),
            blend: BlendMode::Normal,
            effects: vec![],
            masks: vec![],
            audio: ClipAudio::default(),
            transition_in: None,
            transition_out: None,
        }
    }
    pub fn end(&self) -> Time {
        self.start + self.duration
    }
    pub fn contains(&self, t: Time) -> bool {
        t >= self.start && t < self.end()
    }
    /// Sequence time to clip time, the clock of every key inside the clip.
    pub fn local(&self, t: Time) -> Time {
        t - self.start
    }
    /// Sequence time to source time, following the speed.
    pub fn source_time(&self, t: Time) -> Time {
        self.source_in + self.source_advance(self.local(t))
    }
    /// Source time of the picture seen at `t`. Going backwards an instant belongs to the frame that ends there, not to the one
    /// that begins: a reversed clip shows exactly the frames of its range.
    pub fn picture_time(&self, t: Time) -> Time {
        let s = self.source_time(t);
        if self.speed.at(self.local(t)) < 0.0 { s - Time(1) } else { s }
    }
    /// The same inside a compound clip. While a transition stretches the clip beyond its ends the inner timeline stays on its
    /// first or last frame, as a video does, instead of showing nothing.
    pub fn inner_time(&self, inner: &Sequence, t: Time) -> Time {
        let s = self.picture_time(t);
        if self.contains(t) {
            return s;
        }
        s.min(inner.duration() - inner.settings.fps.frame_duration()).max(Time::ZERO)
    }
    /// Source time consumed during the first `local` of the clip. Negative `local` extrapolates.
    pub fn source_advance(&self, local: Time) -> Time {
        if self.speed.keys.is_empty() {
            if self.speed.base == 1.0 {
                return local;
            }
            return local.scale(self.speed.base);
        }
        let (sign, end) = if local.0 < 0 { (-1.0, -local) } else { (1.0, local) };
        // Integral of speed, split at the keys (curves are smooth between them), Simpson's rule in each part.
        let mut cuts = vec![Time::ZERO, end];
        cuts.extend(
            self.speed
                .keys
                .iter()
                .map(|k| if sign < 0.0 { -k.t } else { k.t })
                .filter(|k| k.0 > 0 && *k < end),
        );
        cuts.sort();
        let v = |t: Time| self.speed.at(if sign < 0.0 { -t } else { t });
        let mut sum = 0.0;
        for w in cuts.windows(2) {
            const N: i64 = 32;
            let h = (w[1] - w[0]).0 as f64 / N as f64;
            for i in 0..N {
                // Midpoint samples: they never touch a key, where `Hold` jumps.
                sum += v(Time(w[0].0 + ((i as f64 + 0.5) * h) as i64)) * h;
            }
        }
        Time((sign * sum).round() as i64)
    }
    pub fn is_still(&self) -> bool {
        self.source_len.is_none()
    }
    /// Move every key inside the clip by `d`.
    pub fn shift_keys(&mut self, d: Time) {
        let Self { speed, transform: x, effects, masks, audio, .. } = self;
        speed.shift(d);
        x.position.shift(d);
        x.scale.shift(d);
        x.rotation.shift(d);
        x.crop.shift(d);
        x.opacity.shift(d);
        for e in effects {
            e.shift_keys(d);
        }
        for m in masks {
            m.center.shift(d);
            m.size.shift(d);
            m.rotation.shift(d);
            m.feather.shift(d);
        }
        audio.volume_db.shift(d);
        audio.pan.shift(d);
    }
    pub fn stretch_keys(&mut self, k: f64) {
        let Self { speed, transform: x, effects, masks, audio, .. } = self;
        speed.stretch(k);
        x.position.stretch(k);
        x.scale.stretch(k);
        x.rotation.stretch(k);
        x.crop.stretch(k);
        x.opacity.stretch(k);
        for e in effects {
            e.stretch_keys(k);
        }
        for m in masks {
            m.center.stretch(k);
            m.size.stretch(k);
            m.rotation.stretch(k);
            m.feather.stretch(k);
        }
        audio.volume_db.stretch(k);
        audio.pan.stretch(k);
    }
}

/// What a track shows at an instant.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum TrackState<'a> {
    Empty,
    Clip(&'a Clip),
    /// `progress` goes 0 to 1. `from` may be past its end: read its source beyond, clamped to the last frame.
    Mix {
        from: Option<&'a Clip>,
        to: Option<&'a Clip>,
        kind: TransitionKind,
        progress: f32,
    },
}

impl Track {
    pub fn new(kind: TrackKind, name: impl Into<String>) -> Self {
        Self {
            id: TrackId::new(),
            kind,
            name: name.into(),
            clips: vec![],
            locked: false,
            muted: false,
            solo: false,
            mix: ChannelMix::default(),
        }
    }
    pub fn clip_at(&self, t: Time) -> Option<&Clip> {
        let i = self.clips.partition_point(|c| c.start <= t);
        self.clips[..i].last().filter(|c| c.contains(t))
    }
    pub fn state_at(&self, t: Time) -> TrackState<'_> {
        let i = self.clips.partition_point(|c| c.start <= t);
        let Some(c) = self.clips[..i].last().filter(|c| c.contains(t)) else { return TrackState::Empty };
        let i = i - 1;
        let some = |c: &'_ Clip| c.enabled;
        let prog = |from: Time, d: Time| ((t - from).0 as f64 / d.0.max(1) as f64).clamp(0.0, 1.0) as f32;
        if let Some(tr) = c.transition_in {
            let d = tr.duration.min(c.duration);
            if t < c.start + d {
                let prev = i.checked_sub(1).map(|j| &self.clips[j]).filter(|p| p.end() == c.start && some(p));
                return TrackState::Mix {
                    from: prev,
                    to: Some(c).filter(|c| some(c)),
                    kind: tr.kind,
                    progress: prog(c.start, d),
                };
            }
        }
        if let Some(tr) = c.transition_out {
            let d = tr.duration.min(c.duration);
            let joined =
                self.clips.get(i + 1).is_some_and(|n| n.start == c.end() && n.transition_in.is_some());
            if !joined && t >= c.end() - d {
                return TrackState::Mix {
                    from: Some(c).filter(|c| some(c)),
                    to: None,
                    kind: tr.kind,
                    progress: prog(c.end() - d, d),
                };
            }
        }
        if some(c) { TrackState::Clip(c) } else { TrackState::Empty }
    }
    pub fn end(&self) -> Time {
        self.clips.last().map_or(Time::ZERO, |c| c.end())
    }
}

impl Sequence {
    pub fn new(name: impl Into<String>, settings: SequenceSettings) -> Self {
        Self {
            id: SequenceId::new(),
            name: name.into(),
            settings,
            video: vec![Track::new(TrackKind::Video, "V1"), Track::new(TrackKind::Video, "V2")],
            audio: vec![Track::new(TrackKind::Audio, "A1"), Track::new(TrackKind::Audio, "A2")],
            buses: vec![],
            master: Master::default(),
            markers: vec![],
        }
    }
    pub fn tracks(&self) -> impl Iterator<Item = &Track> {
        self.video.iter().chain(&self.audio)
    }
    pub fn tracks_mut(&mut self) -> impl Iterator<Item = &mut Track> {
        self.video.iter_mut().chain(&mut self.audio)
    }
    pub fn track(&self, id: TrackId) -> Option<&Track> {
        self.tracks().find(|t| t.id == id)
    }
    pub fn track_mut(&mut self, id: TrackId) -> Option<&mut Track> {
        self.tracks_mut().find(|t| t.id == id)
    }
    pub fn clips(&self) -> impl Iterator<Item = &Clip> {
        self.tracks().flat_map(|t| &t.clips)
    }
    pub fn clip(&self, id: ClipId) -> Option<&Clip> {
        self.clips().find(|c| c.id == id)
    }
    pub fn clip_mut(&mut self, id: ClipId) -> Option<&mut Clip> {
        self.tracks_mut().flat_map(|t| &mut t.clips).find(|c| c.id == id)
    }
    pub fn track_of(&self, id: ClipId) -> Option<&Track> {
        self.tracks().find(|t| t.clips.iter().any(|c| c.id == id))
    }
    pub fn duration(&self) -> Time {
        self.tracks().map(|t| t.end()).max().unwrap_or(Time::ZERO)
    }
    pub fn bus(&self, id: BusId) -> Option<&Bus> {
        self.buses.iter().find(|b| b.id == id)
    }
    pub fn bus_mut(&mut self, id: BusId) -> Option<&mut Bus> {
        self.buses.iter_mut().find(|b| b.id == id)
    }
}

impl Default for Project {
    fn default() -> Self {
        Self::new("Sin título", SequenceSettings::default())
    }
}

impl Project {
    pub fn new(name: impl Into<String>, settings: SequenceSettings) -> Self {
        let s = Sequence::new("Secuencia 1", settings);
        Self {
            version: FORMAT_VERSION,
            name: name.into(),
            media: vec![],
            active: s.id,
            sequences: vec![s],
            scenes: vec![],
            textures: vec![],
        }
    }
    pub fn media(&self, id: MediaId) -> Option<&MediaItem> {
        self.media.iter().find(|m| m.id == id)
    }
    pub fn media_mut(&mut self, id: MediaId) -> Option<&mut MediaItem> {
        self.media.iter_mut().find(|m| m.id == id)
    }
    pub fn sequence(&self, id: SequenceId) -> Option<&Sequence> {
        self.sequences.iter().find(|m| m.id == id)
    }
    pub fn sequence_mut(&mut self, id: SequenceId) -> Option<&mut Sequence> {
        self.sequences.iter_mut().find(|m| m.id == id)
    }
    pub fn scene(&self, id: SceneId) -> Option<&Scene3D> {
        self.scenes.iter().find(|m| m.id == id)
    }
    pub fn scene_mut(&mut self, id: SceneId) -> Option<&mut Scene3D> {
        self.scenes.iter_mut().find(|m| m.id == id)
    }
    pub fn texture(&self, id: TextureId) -> Option<&TextureItem> {
        self.textures.iter().find(|m| m.id == id)
    }
    pub fn seq(&self) -> &Sequence {
        self.sequence(self.active).unwrap_or(&self.sequences[0])
    }
    pub fn seq_mut(&mut self) -> &mut Sequence {
        let i = self.sequences.iter().position(|s| s.id == self.active).unwrap_or(0);
        &mut self.sequences[i]
    }
    /// Would putting `inner` inside `outer` make a timeline contain itself?
    pub fn would_loop(&self, outer: SequenceId, inner: SequenceId) -> bool {
        inner == outer
            || self.sequence(inner).is_some_and(|s| {
                s.clips().any(|c| matches!(c.source, Source::Sequence(x) if self.would_loop(outer, x)))
            })
    }
    /// Clips ready to be placed for a media item: picture and/or sound, linked when both exist.
    pub fn clips_for(&self, id: MediaId, start: Time) -> (Option<Clip>, Option<Clip>) {
        let Some(m) = self.media(id) else { return (None, None) };
        let still = m.info.duration == Time::ZERO;
        let dur = if still {
            Time::from_secs(5.0)
        } else {
            m.info
                .duration
                .snap_to_frame(self.seq().settings.fps)
                .max(self.seq().settings.fps.frame_duration())
        };
        let mk = || {
            let mut c = Clip::new(m.name.clone(), Source::Media(id), start, dur);
            c.source_len = (!still).then_some(m.info.duration.max(dur));
            c
        };
        let mut v = (m.kind == MediaKind::Image || (m.kind == MediaKind::Video && m.info.has_video)).then(mk);
        let mut a = (m.info.has_audio && matches!(m.kind, MediaKind::Audio | MediaKind::Video)).then(mk);
        if let (Some(v), Some(a)) = (&mut v, &mut a) {
            let l = Some(LinkId::new());
            v.link = l;
            a.link = l;
        }
        (v, a)
    }
}
