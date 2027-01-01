//! Joins the engines behind one object: give it the project and it plays it, draws it and measures it.
//!
//! [`Engine`] serves the interface and never waits. [`Offline`] serves export and the command line: it waits for
//! everything and never skips a frame. Both draw with the same [`Stage`].
mod jobs;
mod offline;
mod stage;

use anyhow::Result;
use jobs::Jobs;
use std::{collections::HashMap, path::PathBuf, sync::Arc, time::{Duration, Instant}};
use ve_core::*;
use ve_gpu::{Gpu, GpuImage};
use ve_media::{AudioServer, FrameServer, FrameServerOptions, RealtimeFrames};
use ve_scene3d::{EditorOverlay, SceneRenderer, SceneView, ViewCamera};

pub use jobs::Waker;
pub use offline::Offline;
pub use stage::Stage;
pub use ve_audio::{Meter, MeterSnapshot};
pub use ve_media::{Thumb, Waveform};
pub use ve_paint::PaintDoc;
pub use ve_render::{RenderOptions, Scopes};

#[derive(Debug)]
pub enum EngineEvent {
    /// Analysed and ready for the media list.
    Imported(MediaItem),
    ImportFailed { path: PathBuf, error: String },
    ProxyProgress { media: MediaId, progress: f32 },
    ProxyReady { media: MediaId, path: PathBuf },
    /// Cancelled or failed: there will be no more news of it.
    ProxyEnded { media: MediaId },
    /// Something the person should know, already written for them.
    Warning(String),
}

#[derive(PartialEq, Clone)]
struct ShownKey { project: u64, paint: u64, frame: i64, size: (u32, u32), seq: SequenceId }

/// A picture kept for one use of the interface. Holding the project keeps its address from being used again.
struct Side { project: Arc<Project>, paint: u64, frame: i64, opts: RenderOptions, img: GpuImage, pending: bool }

pub struct Engine {
    stage: Stage,
    project: Arc<Project>,
    /// Counts calls to `set_project` that changed something.
    version: u64,
    frames: Arc<FrameServer>,
    audio: AudioServer,
    player: ve_audio::Player,
    rate: f64,
    jobs: Jobs,
    proxies: bool,
    shown: Option<(ShownKey, GpuImage)>,
    pending: bool,
    waiting_since: Option<Instant>,
    scene_shown: Option<(String, GpuImage)>,
    sides: HashMap<&'static str, Side>,
    scopes: Option<(ShownKey, Instant, Arc<Scopes>)>,
    small: wgpu::RenderPipeline,
    /// The next project was just opened.
    fresh: bool,
}

/// While playing, a frame that is late this long is shown with what there is.
const PATIENCE: Duration = Duration::from_millis(700);

impl Engine {
    pub fn new(gpu: Gpu) -> Result<Self> {
        let audio = AudioServer::new();
        let small = gpu.fullscreen_pipeline("scopes", "@fragment fn copy(i: VsOut) -> @location(0) vec4f { let c = textureSampleLevel(tex, smp, i.uv, 0.); return vec4f(c.rgb * c.a, 1.); }", "copy", wgpu::TextureFormat::Rgba8Unorm, None);
        Ok(Self {
            stage: Stage::new(&gpu), project: Arc::new(Project::default()), version: 0, frames: Arc::new(FrameServer::new(FrameServerOptions::default())),
            player: ve_audio::Player::new(Box::new(audio.clone())), audio, rate: 1.0, jobs: Jobs::new(), proxies: true, shown: None, pending: false, waiting_since: None,
            scene_shown: None, sides: HashMap::new(), scopes: None, small, fresh: false,
        })
    }
    pub fn gpu(&self) -> &Gpu { self.stage.gpu() }
    /// Call whenever the project changes. Cheap.
    pub fn set_project(&mut self, p: Arc<Project>) {
        if Arc::ptr_eq(&p, &self.project) { return; }
        self.frames.set_media(&p.media, self.proxies);
        self.audio.set_media(&p.media);
        self.player.set_project(p.clone());
        if std::mem::take(&mut self.fresh) { self.stage.expect_textures(&p); }
        self.project = p;
        self.version += 1;
    }
    /// Another project was opened: nothing of the old one may survive.
    pub fn reset(&mut self) {
        self.pause();
        self.seek(Time::ZERO);
        self.stage.clear();
        self.jobs.reset();
        self.fresh = true;
        self.shown = None;
        self.scene_shown = None;
        self.sides.clear();
        self.version += 1;
    }
    /// Preview from light copies when they exist. Exports always read the originals.
    pub fn use_proxies(&mut self, on: bool) { self.proxies = on; self.frames.set_media(&self.project.media, on); self.version += 1; }
    /// The file behind a media item is back or is another one.
    pub fn reload_media(&mut self, id: MediaId) { self.frames.reload(id); self.jobs.forget(id); self.version += 1; }

    // Transport. Positions belong to the active sequence.
    pub fn play(&mut self) { let p = self.position(); let p = if self.rate > 0.0 && p >= self.project.seq().duration() { Time::ZERO } else { p }; self.player.play(p); }
    pub fn pause(&mut self) { self.player.pause(); }
    pub fn is_playing(&self) -> bool { self.player.is_playing() }
    /// 1 normal, 2 double, -1 backwards.
    pub fn set_rate(&mut self, r: f64) { self.rate = r; self.player.set_rate(r); }
    pub fn rate(&self) -> f64 { self.rate }
    pub fn seek(&mut self, t: Time) { self.player.seek(t.max(Time::ZERO)); }
    pub fn position(&self) -> Time { self.player.position() }
    pub fn set_loop(&mut self, range: Option<(Time, Time)>) { self.player.set_loop(range); }
    pub fn meters(&self) -> MeterSnapshot { self.player.meters() }
    /// Name of the sound device in use, or why there is none.
    pub fn sound_output(&self) -> String { self.player.output_info() }

    /// Picture of the active sequence at the current position, `Rgba8Unorm` with sRGB values, ready for egui.
    /// Never waits for decoding: while a frame is on its way the previous one is returned. Cached when nothing changed.
    pub fn preview(&mut self, size: (u32, u32)) -> Option<GpuImage> {
        let project = self.project.clone();
        let seq = project.seq();
        let fps = seq.settings.fps;
        let frame = self.position().to_frame(fps);
        let key = ShownKey { project: self.version, paint: self.stage.paint_revision(), frame, size, seq: seq.id };
        if !self.pending && let Some((k, img)) = &self.shown && *k == key { return Some(img.clone()); }
        let t = Time::from_frame(frame, fps);
        let rate = if self.is_playing() { self.rate } else { 0.0 };
        let (mut a, mut b) = (RealtimeFrames::new(self.frames.clone(), rate), RealtimeFrames::new(self.frames.clone(), rate));
        self.stage.set_background(true);
        let img = self.stage.render(&project, seq.id, t, &RenderOptions::new(size), &mut a, &mut b);
        self.stage.set_background(false);
        // What cannot be read at all stays out without asking again and again.
        self.pending = a.pending || b.pending || self.stage.take_pending();
        if rate != 0.0 { self.look_ahead(&project, t, rate); }
        // Better the previous picture for a moment than one with holes.
        if self.pending && self.stage.is_incomplete() && self.shown.as_ref().is_some_and(|(k, _)| k.seq == key.seq && k.size == key.size) {
            let since = *self.waiting_since.get_or_insert_with(Instant::now);
            if since.elapsed() < PATIENCE { return self.shown.as_ref().map(|s| s.1.clone()); }
        } else { self.waiting_since = None; }
        let out = self.stage.gpu().encode_srgb(&img);
        self.shown = Some((key, out.clone()));
        Some(out)
    }
    /// Open the clips that are about to begin, so cuts do not stutter.
    fn look_ahead(&self, p: &Project, t: Time, rate: f64) {
        let now = ve_render::Compositor::needed_frames(p, p.active, t);
        for (m, at) in ve_render::Compositor::needed_frames(p, p.active, t + Time::from_secs(0.6 * rate)) {
            if !now.iter().any(|(n, x)| *n == m && (at - *x).abs() < Time::from_secs(3.0)) { self.frames.request(m, at, 0.0); }
        }
    }
    /// True while the picture shown is not the final one yet: ask for another repaint soon.
    pub fn preview_pending(&self) -> bool { self.pending }

    /// Picture of another version of the project (without a correction, with only one clip...) at the current position.
    /// Same rules as `preview`. `slot` names the use; each one keeps its last picture.
    pub fn picture(&mut self, slot: &'static str, project: &Arc<Project>, opts: &RenderOptions) -> Option<GpuImage> {
        let seq = project.seq();
        let frame = self.position().to_frame(seq.settings.fps);
        let paint = self.stage.paint_revision();
        let same = |s: &Side| s.frame == frame && s.paint == paint && s.opts == *opts && Arc::ptr_eq(&s.project, project);
        if let Some(s) = self.sides.get(slot) && !s.pending && same(s) { return Some(s.img.clone()); }
        let rate = if self.is_playing() { self.rate } else { 0.0 };
        let (mut a, mut b) = (RealtimeFrames::new(self.frames.clone(), rate), RealtimeFrames::new(self.frames.clone(), rate));
        self.stage.set_background(true);
        let img = self.stage.render(project, seq.id, Time::from_frame(frame, seq.settings.fps), opts, &mut a, &mut b);
        self.stage.set_background(false);
        let pending = a.pending || b.pending || self.stage.take_pending();
        let holes = pending && self.stage.is_incomplete();
        if holes && let Some(s) = self.sides.get_mut(slot) && s.opts.size == opts.size { s.pending = true; return Some(s.img.clone()); }
        let img = self.stage.gpu().encode_srgb(&img);
        self.sides.insert(slot, Side { project: project.clone(), paint, frame, opts: opts.clone(), img: img.clone(), pending });
        Some(img)
    }
    /// The last picture of this slot is not the final one yet.
    pub fn picture_pending(&self, slot: &'static str) -> bool { self.sides.get(slot).is_some_and(|s| s.pending) }

    /// Scopes of the picture on screen, renewed up to ten times per second.
    pub fn scopes(&mut self) -> Option<Arc<Scopes>> {
        let (key, img) = self.shown.as_ref()?;
        if let Some((k, at, s)) = &self.scopes && (k == key || at.elapsed() < Duration::from_millis(100)) { return Some(s.clone()); }
        let gpu = self.stage.gpu();
        let (w, h) = (384, (384 * img.height() / img.width().max(1)).clamp(16, 384));
        let t = gpu.texture(w, h, wgpu::TextureFormat::Rgba8Unorm, 1, "scopes");
        let mut e = gpu.device.create_command_encoder(&Default::default());
        gpu.fullscreen(&mut e, &self.small, &img.view, &t.view, wgpu::LoadOp::Clear(wgpu::Color::BLACK));
        gpu.queue.submit([e.finish()]);
        let s = Arc::new(Scopes::compute(&gpu.read_raw(&t, 4).ok()?, w, h));
        self.scopes = Some((key.clone(), Instant::now(), s.clone()));
        Some(s)
    }

    // 3D editor.
    /// A scene at scene time `t`. `camera` replaces the scene's own one. With `over_video`, what the timeline shows below
    /// the clip of this scene is drawn behind. Same picture format as `preview`.
    pub fn scene_preview(&mut self, scene: SceneId, t: Time, size: (u32, u32), camera: Option<ViewCamera>, overlay: Option<EditorOverlay>, over_video: bool) -> Option<GpuImage> {
        let p = self.project.clone();
        let s = p.scene(scene)?;
        let key = format!("{} {} {scene:?} {t:?} {size:?} {camera:?} {overlay:?} {over_video}", self.version, self.stage.paint_revision());
        if let Some((k, i)) = &self.scene_shown && *k == key { return Some(i.clone()); }
        let mut frames = RealtimeFrames::new(self.frames.clone(), 0.0);
        let mut more = RealtimeFrames::new(self.frames.clone(), 0.0);
        let back = if over_video { self.scene_clip(scene).map(|(track, c)| {
            let at = c.start + (t - c.source_in).scale(if c.speed.is_animated() || c.speed.base == 0.0 { 1.0 } else { 1.0 / c.speed.base });
            let opts = RenderOptions { up_to_track: Some(track), ..RenderOptions::new(size) };
            self.stage.render(&p, p.active, at.clamp(c.start, c.end() - Time(1)), &opts, &mut frames, &mut more)
        }) } else { None };
        let view = SceneView { project: &p, scene: s, time: t, size, camera, backdrop: back.as_ref(), editor: overlay };
        let img = self.stage.render_scene(&view, &mut frames);
        let out = self.stage.gpu().encode_srgb(&img);
        // An unfinished picture is shown but not kept.
        let key = if frames.pending || more.pending { String::new() } else { key };
        self.scene_shown = Some((key, out.clone()));
        Some(out)
    }
    /// The scene picture needs another repaint to be complete.
    pub fn scene_pending(&self) -> bool { self.scene_shown.as_ref().is_some_and(|s| s.0.is_empty()) }
    /// First clip of the active sequence that shows a scene, with its track.
    pub fn scene_clip(&self, scene: SceneId) -> Option<(TrackId, Clip)> {
        self.project.seq().video.iter().find_map(|t| t.clips.iter().find(|c| c.source == Source::Scene(scene)).map(|c| (t.id, c.clone())))
    }
    /// Picking, projection and the rest of questions about a view of a scene.
    pub fn with_scene<R>(&mut self, scene: SceneId, t: Time, size: (u32, u32), camera: Option<ViewCamera>, f: impl FnOnce(&mut SceneRenderer, &SceneView) -> R) -> Option<R> {
        let p = self.project.clone();
        let view = SceneView { project: &p, scene: p.scene(scene)?, time: t, size, camera, backdrop: None, editor: None };
        Some(f(self.stage.scenes(), &view))
    }
    /// Models, for their materials and animations.
    pub fn models(&mut self) -> &mut SceneRenderer { self.stage.scenes() }

    // Texture editor.
    /// Document of a painted texture, loaded on first use. Changes are seen at once by every scene that uses it.
    pub fn paint(&mut self, id: TextureId) -> Option<&mut PaintDoc> { let p = self.project.clone(); self.stage.paint(&p, id) }
    /// Write to disk the painted textures that changed. Call before saving the project and before exporting.
    pub fn save_textures(&mut self) -> Result<()> { let p = self.project.clone(); self.stage.save_paint(&p) }

    /// Analyse files in the background; results come from `poll`.
    pub fn import(&mut self, paths: Vec<PathBuf>) { self.jobs.import(paths); }
    /// Light copy of a video for smooth preview, made in the background. Progress and result come from `poll`.
    pub fn make_proxy(&mut self, media: MediaId) {
        let Some(m) = self.project.media(media) else { return };
        let dir = cache_dir().join("proxies");
        let stamp = std::fs::metadata(&m.path).ok().and_then(|x| x.modified().ok()).and_then(|x| x.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        let mut h = std::hash::DefaultHasher::new();
        std::hash::Hash::hash(&(&m.path, stamp), &mut h);
        let name = format!("{}-{:016x}.mp4", m.path.file_stem().unwrap_or_default().to_string_lossy(), std::hash::Hasher::finish(&h));
        if let Err(e) = std::fs::create_dir_all(&dir) { self.jobs.send(EngineEvent::Warning(format!("No se pudo crear la carpeta {}: {e}", dir.display()))); return; }
        let out = dir.join(name);
        if out.exists() { self.jobs.send(EngineEvent::ProxyReady { media, path: out }); } else { self.jobs.proxy(media, m.path.clone(), out); }
    }
    pub fn cancel_proxy(&mut self, media: MediaId) { self.jobs.cancel_proxy(media); }
    /// Called from any thread when something is ready to be shown, so the interface can sleep meanwhile.
    pub fn set_waker(&mut self, f: Waker) { self.jobs.set_waker(f); }
    pub fn poll(&mut self) -> Vec<EngineEvent> {
        let mut v = self.jobs.poll();
        let name = |id: MediaId| self.project.media(id).map_or_else(String::new, |m| m.name.clone());
        v.extend(self.frames.take_errors().into_iter().chain(self.audio.take_errors()).map(|(id, e)| EngineEvent::Warning(format!("{}: {e}", name(id)))));
        v.extend(self.stage.warnings().into_iter().map(EngineEvent::Warning));
        v
    }
    /// Returns what is ready and orders what is not. `height` in pixels.
    pub fn thumbnail(&mut self, media: MediaId, t: Time, height: u32) -> Option<Arc<Thumb>> { self.jobs.thumbnail(self.project.media(media)?, t, height) }
    pub fn waveform(&mut self, media: MediaId) -> Option<Arc<Waveform>> { self.jobs.waveform(self.project.media(media).filter(|m| m.info.has_audio)?) }
}

/// Folder for things that can be made again.
pub fn cache_dir() -> PathBuf {
    let home = || PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| ".".into()));
    let base = if cfg!(target_os = "macos") { home().join("Library/Caches") } else { std::env::var_os("XDG_CACHE_HOME").map_or_else(|| home().join(".cache"), PathBuf::from) };
    base.join("montaje")
}
