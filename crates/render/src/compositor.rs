//! Draws a sequence at an instant.
use crate::{
    ctx::{Ctx, LAYER_HEAD, Pass, Pipe, Rows, Tex},
    geometry::{ClipQuad, bounds, canvas_size, corners_of, covers_canvas, density, picture_size, place},
    lut::Tables,
    ops::{self, Filter, OpList, Step},
    text::{self, Motion, TextCache},
    upload::{FrameTex, FrameUploader},
};
use std::{collections::HashSet, sync::Arc};
use ve_core::{
    BlendMode, Clip, ClipId, FrameSource, Mask, MaskShape, MediaKind, Project, SceneId, Sequence, SequenceId,
    Source, Time, TrackId, TrackState, TransitionKind, VideoFrame,
    frame::Pixels,
    glam::{Affine2, Vec2},
};
use ve_gpu::{Gpu, GpuImage, srgb_to_linear};

/// Sequences inside sequences.
const MAX_DEPTH: usize = 8;
/// Side of the biggest surface for filters, before looking at what the picture really has.
const MAX_SURFACE: f32 = 8192.0;

/// Where the compositor gets 3D scenes from.
pub trait SceneSource {
    /// Scene at `t` in working format, premultiplied, of exactly `size`. `None` while it cannot be drawn.
    fn scene(&mut self, project: &Project, scene: SceneId, t: Time, size: (u32, u32)) -> Option<GpuImage>;
}
/// A project without 3D.
impl SceneSource for () {
    fn scene(&mut self, _: &Project, _: SceneId, _: Time, _: (u32, u32)) -> Option<GpuImage> {
        None
    }
}

/// What to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderOptions {
    pub size: (u32, u32),
    /// No background: for exporting with alpha.
    pub transparent: bool,
    /// Stop below this track. Gives the backdrop for the 3D editor.
    pub up_to_track: Option<TrackId>,
    /// Draw only this clip, even if it is on a hidden track, without transitions or what is around it.
    pub solo_clip: Option<ClipId>,
}
impl RenderOptions {
    pub fn new(size: (u32, u32)) -> Self {
        Self { size, transparent: false, up_to_track: None, solo_clip: None }
    }
}

/// Draws sequences. Keep one per thread that renders: it owns the caches.
pub struct Compositor {
    ctx: Ctx,
    frames: FrameUploader,
    tables: Tables,
    text: TextCache,
    masks: Vec<(Vec<u32>, Tex, u64)>,
    now: u64,
    incomplete: bool,
}

/// Everything that stays the same while a sequence is drawn.
struct Job<'a> {
    project: &'a Project,
    seq: &'a Sequence,
    t: Time,
    frames: &'a mut dyn FrameSource,
    scenes: &'a mut dyn SceneSource,
    /// Sequences being drawn, outermost first.
    stack: &'a [SequenceId],
    /// Sequence pixels to pixels of the picture being drawn.
    scale: Vec2,
}
impl Job<'_> {
    fn k(&self) -> f32 {
        (self.scale.x * self.scale.y).sqrt()
    }
}

/// Picture to sample.
#[derive(Clone)]
struct Image {
    view: wgpu::TextureView,
    texel_from_pic: Affine2,
    /// Has mip levels that can be built.
    frame: Option<FrameTex>,
    /// Keeps the pool from giving the texture to somebody else before it is read.
    _keep: Option<Tex>,
}
impl Image {
    fn new(t: &Tex, texel_from_pic: Affine2) -> Self {
        Self { view: t.view.clone(), texel_from_pic, frame: None, _keep: Some(t.clone()) }
    }
}
#[derive(Clone)]
enum Content {
    /// Encoded, premultiplied. Direction and offset give 0..1 along the gradient.
    Flat {
        from: [f32; 4],
        to: [f32; 4],
        dir: Vec2,
        offset: f32,
    },
    Image(Image),
}
/// A picture on a texture of its own, being filtered.
struct Surface {
    tex: Tex,
    pic_from_px: Affine2,
    /// Pixels per picture unit.
    density: f32,
    /// Visible part, in picture units.
    rect: [f32; 4],
}

struct Draw<'a> {
    dst: &'a GpuImage,
    /// Area to touch, in target pixels.
    quad: [Vec2; 4],
    pic_from_px: Affine2,
    content: &'a Content,
    /// Overrides the texture mapping: target pixels to texels.
    texel_from_px: Option<Affine2>,
    ops: Option<&'a OpList>,
    /// Visible part in picture units; sides at infinity are not cut. `None` leaves the border alone.
    cut: Option<[f32; 4]>,
    mask: Option<(&'a Tex, Vec2)>,
    density: f32,
    opacity: f32,
    blend: BlendMode,
    /// Replace instead of adding: what an adjustment layer does. Holds what was there.
    adjust: Option<&'a Tex>,
    clear: bool,
}

fn rows_of(m: &Affine2) -> [[f32; 4]; 2] {
    let (c, t) = (m.matrix2, m.translation);
    [[c.x_axis.x, c.y_axis.x, t.x, 0.0], [c.x_axis.y, c.y_axis.y, t.y, 0.0]]
}
fn full_rect(w: u32, h: u32) -> [Vec2; 4] {
    corners_of(&Affine2::IDENTITY, [0.0, 0.0, w as f32, h as f32])
}
/// One pixel more on each side, for the antialiased border.
fn grown(c: [Vec2; 4]) -> [Vec2; 4] {
    let (x, y) =
        ((c[1] - c[0]).try_normalize().unwrap_or(Vec2::X), (c[3] - c[0]).try_normalize().unwrap_or(Vec2::Y));
    [c[0] - x - y, c[1] + x - y, c[2] + x + y, c[3] - x + y]
}
/// Whole pixels touched by a quad: x, y, width, height, inside a target.
fn pixel_box(q: &[Vec2; 4], w: u32, h: u32) -> [u32; 4] {
    let (a, b) = bounds(q);
    let size = Vec2::new(w as f32, h as f32);
    let (a, b) = (a.floor().clamp(Vec2::ZERO, size), b.ceil().clamp(Vec2::ZERO, size));
    [a.x as u32, a.y as u32, (b.x - a.x) as u32, (b.y - a.y) as u32]
}
fn blend_code(b: BlendMode) -> f32 {
    BlendMode::ALL.iter().position(|x| *x == b).unwrap_or(0) as f32
}

/// Half sizes of a texture. Returns the small one and how many pixels each texel covers. `tap`: see `fs_down`.
fn reduce(ctx: &mut Ctx, src: &Tex, steps: u32, tap: f32) -> (Tex, f32) {
    let mut t = src.clone();
    for _ in 0..steps {
        let small = ctx.target(t.width().div_ceil(2), t.height().div_ceil(2));
        ctx.pass(Pass::full(
            Pipe::Down,
            &small.view,
            &[[tap, 0.0, 0.0, 0.0]],
            [Some(&t.view), None, None, None],
        ));
        t = small;
    }
    (t, (1u32 << steps) as f32)
}
/// Gaussian blur. The result is small when the blur is big, see [`text::BlurFn`]. The border of the texture is repeated.
fn blur(ctx: &mut Ctx, src: &Tex, sigma: f32) -> (Tex, f32) {
    if sigma < 0.05 {
        return (src.clone(), 1.0);
    }
    let steps = (sigma / 3.0).log2().floor().clamp(0.0, 8.0) as u32;
    let (mut t, k) = reduce(ctx, src, steps, 0.75);
    // Reducing and enlarging (a cubic B-spline) already blur a little.
    let extra = if steps > 0 { (k * k - 1.0) / 4.0 + k * k / 3.0 } else { 0.0 };
    let s = (sigma * sigma - extra).max(0.0025).sqrt() / k;
    for d in [[1.0, 0.0], [0.0, 1.0]] {
        let out = ctx.target(t.width(), t.height());
        ctx.pass(Pass::full(
            Pipe::Gauss,
            &out.view,
            &[[d[0], d[1], s, 0.0]],
            [Some(&t.view), None, None, None],
        ));
        t = out;
    }
    (t, k)
}

impl Compositor {
    /// Cheap: shaders are compiled when first used, or all at once with [`Compositor::warm_up`].
    pub fn new(gpu: &Gpu) -> Self {
        Self {
            ctx: Ctx::new(gpu),
            frames: FrameUploader::new(gpu),
            tables: Tables::default(),
            text: TextCache::default(),
            masks: vec![],
            now: 0,
            incomplete: false,
        }
    }
    /// Compile every shader and read the fonts now, so that nothing stutters later. Takes up to a second or two.
    pub fn warm_up(&mut self) {
        for p in Pipe::COMPOSITOR {
            self.ctx.pipeline(p);
        }
        self.frames.warm_up();
        text::layout(&ve_core::TextSource::default(), 1920.0);
    }
    /// Problems found while drawing (a missing LUT...), ready to be shown. Each one is given once.
    pub fn take_warnings(&mut self) -> Vec<String> {
        for w in self.frames.take_warnings() {
            self.tables.warn(w);
        }
        std::mem::take(&mut self.tables.warnings)
    }
    /// True when the last picture lacks something that was not ready: a frame still being decoded or a 3D scene.
    pub fn is_incomplete(&self) -> bool {
        self.incomplete
    }

    /// Draw a sequence. The result is a new texture in working format that nobody else writes to.
    pub fn render(
        &mut self,
        project: &Project,
        seq: SequenceId,
        t: Time,
        opts: &RenderOptions,
        frames: &mut dyn FrameSource,
        scenes: &mut dyn SceneSource,
    ) -> GpuImage {
        self.now += 1;
        self.incomplete = false;
        self.frames.next_picture();
        let max = self.ctx.gpu.device.limits().max_texture_dimension_2d;
        let (w, h) = (opts.size.0.clamp(1, max), opts.size.1.clamp(1, max));
        let out = self.ctx.gpu.target(w, h, "picture");
        match project.sequence(seq) {
            Some(s) => self.sequence(project, s, t, opts, &out, frames, scenes, &[seq]),
            None => self.ctx.clear(&out.view, wgpu::Color::TRANSPARENT),
        }
        self.ctx.submit();
        self.text.trim();
        let now = self.now;
        if self.masks.len() > 24 {
            self.masks.retain(|m| m.2 + 8 > now);
        }
        out
    }

    fn sequence(
        &mut self,
        project: &Project,
        seq: &Sequence,
        t: Time,
        opts: &RenderOptions,
        out: &GpuImage,
        frames: &mut dyn FrameSource,
        scenes: &mut dyn SceneSource,
        stack: &[SequenceId],
    ) {
        let c = seq.settings.background.map(|v| srgb_to_linear(v) as f64);
        let back = if opts.transparent {
            wgpu::Color::TRANSPARENT
        } else {
            wgpu::Color { r: c[0], g: c[1], b: c[2], a: 1.0 }
        };
        self.ctx.clear(&out.view, back);
        let canvas = canvas_size(seq);
        let scale = Vec2::new(out.width() as f32, out.height() as f32) / canvas;
        let mut job = Job { project, seq, t, frames, scenes, stack, scale };
        if let Some(id) = opts.solo_clip {
            if let Some(c) = seq.clip(id) {
                self.clip(&mut job, c, out, 1.0, c.blend);
            }
            return;
        }
        let end = opts
            .up_to_track
            .and_then(|id| seq.video.iter().position(|t| t.id == id))
            .unwrap_or(seq.video.len());
        let states: Vec<TrackState> =
            seq.video[..end].iter().filter(|t| !t.muted).map(|tr| tr.state_at(t)).collect();
        // What is under a clip that hides everything does not have to be drawn, or even decoded.
        let first = states
            .iter()
            .rposition(|s| matches!(s, TrackState::Clip(c) if self.hides_all(&mut job, c)))
            .unwrap_or(0);
        for s in &states[first..] {
            match *s {
                TrackState::Empty => {}
                TrackState::Clip(c) => self.clip(&mut job, c, out, 1.0, c.blend),
                TrackState::Mix { from, to, kind, progress } => {
                    self.transition(&mut job, from, to, kind, progress, out)
                }
            }
        }
    }
    fn hides_all(&self, job: &mut Job, c: &Clip) -> bool {
        let alpha = ["chroma_key", "round_corners"];
        if c.effects.iter().any(|e| e.enabled && alpha.contains(&e.kind.as_str())) {
            return false;
        }
        let canvas = canvas_size(job.seq);
        match &c.source {
            Source::Solid(v) if v[3] >= 1.0 => {
                covers_canvas(&place(canvas, canvas, c, job.t), c, canvas, job.t)
            }
            Source::Media(id) => {
                let Some(f) = job.frames.frame(*id, c.picture_time(job.t)) else { return false };
                let size = picture_size(job.project, job.seq, c, Some(f.display_size()));
                matches!(f.pixels, Pixels::Yuv { .. })
                    && covers_canvas(&place(canvas, size, c, job.t), c, canvas, job.t)
            }
            _ => false,
        }
    }

    // ---- Transitions

    fn transition(
        &mut self,
        job: &mut Job,
        from: Option<&Clip>,
        to: Option<&Clip>,
        kind: TransitionKind,
        p: f32,
        out: &GpuImage,
    ) {
        // An adjustment has no picture to move: it comes and goes.
        let adjusts = |c: Option<&Clip>| c.is_some_and(|c| matches!(c.source, Source::Adjustment));
        if adjusts(from) || adjusts(to) {
            if let Some(c) = from {
                self.clip(job, c, out, 1.0 - p, c.blend);
            }
            if let Some(c) = to {
                self.clip(job, c, out, p, c.blend);
            }
            return;
        }
        match (from, to) {
            (None, None) => return,
            // Dissolving with nothing is just opacity.
            (Some(c), None) if kind == TransitionKind::Dissolve => {
                return self.clip(job, c, out, 1.0 - p, c.blend);
            }
            (None, Some(c)) if kind == TransitionKind::Dissolve => return self.clip(job, c, out, p, c.blend),
            _ => {}
        }
        let (w, h) = out.size();
        let mut side = |me: &mut Self, c: Option<&Clip>| {
            let t = me.ctx.target(w, h);
            me.ctx.clear(&t.view, wgpu::Color::TRANSPARENT);
            if let Some(c) = c {
                me.clip(job, c, &t, 1.0, BlendMode::Normal);
            }
            t
        };
        let (mut a, mut b) = (side(self, from), side(self, to));
        let ease = p * p * (3.0 - 2.0 * p);
        use TransitionKind as K;
        let (code, k) = match kind {
            K::Dissolve => (0.0, p),
            K::FadeBlack | K::FadeWhite => (1.0, p),
            K::WipeLeft => (2.0, p),
            K::WipeRight => (3.0, p),
            K::WipeUp => (4.0, p),
            K::WipeDown => (5.0, p),
            // With nothing to enter, the picture leaves.
            K::SlideLeft => (if to.is_some() { 6.0 } else { 13.0 }, ease),
            K::SlideRight => (if to.is_some() { 7.0 } else { 14.0 }, ease),
            K::PushLeft => (8.0, ease),
            K::PushUp => (9.0, ease),
            K::Zoom => (10.0, ease),
            K::Circle => (11.0, p),
            K::Blur => {
                // Strongest in the middle, where one becomes the other.
                let most = w as f32 * 0.03;
                let soft = |me: &mut Self, t: &Tex, x: f32| {
                    let s = x.clamp(0.0, 1.0);
                    me.blurred(t, most * s * s)
                };
                if p < 0.7 {
                    a = soft(self, &a, p / 0.6);
                }
                if p > 0.3 {
                    b = soft(self, &b, (1.0 - p) / 0.6);
                }
                (12.0, p)
            }
        };
        let v = if kind == K::FadeWhite { 1.0 } else { 0.0 };
        let u = [[code, k, w as f32, h as f32], [v, v, v, to.is_some() as u8 as f32]];
        let blends = [from.map(|c| c.blend), to.map(|c| c.blend)];
        let join = |me: &mut Self, a: Option<&Tex>, b: Option<&Tex>, blend: BlendMode| {
            let t = me.ctx.target(w, h);
            me.ctx.pass(Pass::full(
                Pipe::Transition,
                &t.view,
                &u,
                [a.map(|t| &t.view), b.map(|t| &t.view), None, None],
            ));
            me.canvas_layer(out, &t, Vec2::ZERO, full_rect(w, h), 1.0, blend);
        };
        match blends {
            // Each with its own blend mode: one after the other.
            [Some(x), Some(y)] if x != y => {
                let none = self.ctx.target(w, h);
                self.ctx.clear(&none.view, wgpu::Color::TRANSPARENT);
                join(self, Some(&a), Some(&none), x);
                join(self, Some(&none), Some(&b), y);
            }
            [x, y] => join(self, Some(&a), Some(&b), y.or(x).unwrap_or_default()),
        }
    }
    fn blurred(&mut self, t: &Tex, sigma: f32) -> Tex {
        if sigma < 0.05 {
            return t.clone();
        }
        let (b, k) = blur(&mut self.ctx, t, sigma);
        if k == 1.0 {
            return b;
        }
        let out = self.ctx.target(t.width(), t.height());
        self.ctx.pass(Pass::full(
            Pipe::Up,
            &out.view,
            &[[k, 0.0, 0.0, 0.0]],
            [Some(&b.view), None, None, None],
        ));
        out
    }

    // ---- Clips

    fn clip(&mut self, job: &mut Job, clip: &Clip, out: &GpuImage, opacity: f32, blend: BlendMode) {
        let local = clip.local(job.t);
        let mut opacity = opacity * clip.transform.opacity.at(local).clamp(0.0, 1.0);
        if opacity.is_nan() || opacity <= 0.0 {
            return;
        }
        // Ask for the frame first: when the project does not know the size, the frame does.
        let frame = match &clip.source {
            Source::Media(id) => {
                if job
                    .project
                    .media(*id)
                    .is_some_and(|m| matches!(m.kind, MediaKind::Audio | MediaKind::Model))
                {
                    return;
                }
                let Some(f) = job.frames.frame(*id, clip.picture_time(job.t)) else {
                    self.incomplete = true;
                    return;
                };
                Some(f)
            }
            _ => None,
        };
        let size = picture_size(job.project, job.seq, clip, frame.as_ref().map(|f| f.display_size()));
        let quad = place(canvas_size(job.seq), size, clip, job.t);
        let mut px_from_pic = Affine2::from_scale(job.scale) * quad.matrix;
        let mut moving = clip.transform.position.is_animated()
            || clip.transform.scale.is_animated()
            || clip.transform.rotation.is_animated();
        let mut entering = 1.0;
        if let Source::Text(t) = &clip.source {
            entering = text::progress(t, local, clip.duration);
            let m = text::motion(t, entering);
            if m != Motion::NONE {
                moving = true;
                opacity *= m.opacity;
                px_from_pic = px_from_pic
                    * Affine2::from_translation(m.offset + size * 0.5 * (1.0 - m.scale))
                    * Affine2::from_scale(Vec2::splat(m.scale));
            }
        }
        let det = px_from_pic.matrix2.determinant();
        let empty = quad.visible[2] - quad.visible[0] <= 0.0 || quad.visible[3] - quad.visible[1] <= 0.0;
        if empty || !det.is_finite() || det.abs() < 1e-7 || opacity <= 0.0 {
            return;
        }
        let pic_from_px = px_from_pic.inverse();
        let dens = density(&clip.transform.scale, local, job.k());

        let mut scene = ops::Scene {
            ctx: &self.ctx,
            tables: &mut self.tables,
            local,
            t: job.t,
            rect: quad.visible,
            density: dens,
        };
        if matches!(clip.source, Source::Adjustment) {
            scene.density = job.k();
            let (steps, after) = ops::compile(&clip.effects, &mut scene);
            return self.adjustment(job, clip, &quad, px_from_pic, steps, after, out, opacity, blend);
        }
        let (mut steps, after) = ops::compile(&clip.effects, &mut scene);
        // The last per-pixel effects run while the picture is placed.
        let last = match steps.last() {
            Some(Step::Ops(_)) => steps.pop(),
            _ => None,
        };
        let last = last.and_then(|s| if let Step::Ops(o) = s { Some(o) } else { None });

        // Pictures that do not fill the quad exactly, like text with its outline, are only cut where they are cropped.
        let is_text = matches!(clip.source, Source::Text(_));
        let mut cut = quad.visible;
        let mut region = quad.visible;
        if is_text {
            let c = clip.transform.crop.at(local);
            for i in 0..4 {
                if c[i] <= 0.0 {
                    cut[i] = if i < 2 { -1e9 } else { 1e9 };
                }
            }
        }
        let content = match &clip.source {
            Source::Text(t) => {
                let reach =
                    steps.iter().map(|s| if let Step::Filter(f) = s { f.reach() } else { 0.0 }).sum::<f32>();
                // Line texels up with the canvas, so that letters are as sharp as they can be.
                let straight = px_from_pic.matrix2.x_axis.y == 0.0 && px_from_pic.matrix2.y_axis.x == 0.0;
                let phase = if moving
                    || !straight
                    || px_from_pic.matrix2.x_axis.x < 0.0
                    || px_from_pic.matrix2.y_axis.y < 0.0
                {
                    Vec2::ZERO
                } else {
                    let o = px_from_pic.translation;
                    o - o.floor()
                };
                let Some(l) = self.text.draw(
                    &mut self.ctx,
                    blur,
                    t,
                    canvas_size(job.seq).x,
                    dens,
                    phase,
                    reach,
                    entering,
                ) else {
                    return;
                };
                region = l.region;
                Content::Image(Image::new(&l.tex, l.texel_from_pic))
            }
            Source::Media(_) => {
                let Some(f) = &frame else { return };
                self.media(f, size)
            }
            Source::Solid(c) => {
                let c = premultiplied(*c);
                Content::Flat { from: c, to: c, dir: Vec2::ZERO, offset: 0.0 }
            }
            Source::Gradient { from, to, angle } => {
                // 0° goes to the right and 90° down. The corners get the pure colours.
                let d = Vec2::from_angle(angle.to_radians());
                let len = (d.abs().dot(size)).max(1e-3);
                Content::Flat {
                    from: premultiplied(*from),
                    to: premultiplied(*to),
                    dir: d / len,
                    offset: 0.5 - d.dot(size * 0.5) / len,
                }
            }
            Source::Scene(id) => {
                let (w, h) = self.picture_pixels(size, dens, out);
                let Some(img) = job.scenes.scene(job.project, *id, clip.source_time(job.t), (w, h)) else {
                    self.incomplete = true;
                    return;
                };
                let k = Vec2::new(img.width() as f32, img.height() as f32) / size;
                Content::Image(Image {
                    view: img.view,
                    texel_from_pic: Affine2::from_scale(k),
                    frame: None,
                    _keep: None,
                })
            }
            Source::Sequence(id) => {
                let Some(inner) = job
                    .project
                    .sequence(*id)
                    .filter(|_| job.stack.len() < MAX_DEPTH && !job.stack.contains(id))
                else {
                    return;
                };
                let (w, h) = self.picture_pixels(size, dens, out);
                let t = self.ctx.target(w, h);
                let stack: Vec<SequenceId> = job.stack.iter().copied().chain([*id]).collect();
                // Without its background: a timeline with titles can go over a video.
                let opts = RenderOptions { transparent: true, ..RenderOptions::new((w, h)) };
                self.sequence(
                    job.project,
                    inner,
                    clip.inner_time(inner, job.t),
                    &opts,
                    &t,
                    &mut *job.frames,
                    &mut *job.scenes,
                    &stack,
                );
                let k = Vec2::new(w as f32, h as f32) / size;
                Content::Image(Image::new(&t, Affine2::from_scale(k)))
            }
            Source::Adjustment => return,
        };
        self.finish_clip(
            job,
            clip,
            &quad,
            px_from_pic,
            pic_from_px,
            content,
            region,
            cut,
            dens,
            steps,
            last,
            after,
            out,
            opacity,
            blend,
        );
    }

    /// Second half of `clip`: filters, masks, placing it and what goes around it.
    fn finish_clip(
        &mut self,
        job: &Job,
        clip: &Clip,
        quad: &ClipQuad,
        px_from_pic: Affine2,
        pic_from_px: Affine2,
        mut content: Content,
        mut region: [f32; 4],
        cut: [f32; 4],
        mut dens: f32,
        steps: Vec<Step>,
        last: Option<OpList>,
        after: Vec<Filter>,
        out: &GpuImage,
        opacity: f32,
        blend: BlendMode,
    ) {
        let local = clip.local(job.t);
        if !steps.is_empty() {
            let s = self.filter_picture(&content, quad, region, dens, steps, out);
            dens = s.density;
            region = {
                let (a, b) = (
                    s.pic_from_px.transform_point2(Vec2::ZERO),
                    s.pic_from_px.transform_point2(Vec2::new(s.tex.width() as f32, s.tex.height() as f32)),
                );
                [a.x, a.y, b.x, b.y]
            };
            content = Content::Image(Image::new(&s.tex, s.pic_from_px.inverse()));
        }
        let mask = self.mask(&clip.masks, quad.size, dens, local);
        let pic_density = px_from_pic.matrix2.determinant().abs().sqrt();
        let corners = corners_of(
            &px_from_pic,
            [region[0].max(cut[0]), region[1].max(cut[1]), region[2].min(cut[2]), region[3].min(cut[3])],
        );
        let draw = Draw {
            dst: out,
            quad: grown(corners),
            pic_from_px,
            content: &content,
            texel_from_px: None,
            ops: last.as_ref(),
            cut: Some(cut),
            mask: mask.as_ref().map(|m| (m, quad.size)),
            density: pic_density,
            opacity,
            blend,
            adjust: None,
            clear: false,
        };
        if after.is_empty() {
            self.draw(draw);
            return;
        }

        // Glow and shadow need the picture alone, with room around it.
        let k = job.k();
        let spread = (after.iter().map(|f| f.reach()).sum::<f32>() * k).ceil() + 2.0;
        let (a, b) = bounds(&corners);
        let (w, h) = (out.width() as f32, out.height() as f32);
        let lo = (a - spread).floor().max(Vec2::splat(-spread));
        let hi = (b + spread).ceil().min(Vec2::new(w, h) + spread);
        if lo.x >= hi.x || lo.y >= hi.y {
            return;
        }
        // Sizes in steps, so that textures are reused while things move.
        let (lw, lh) =
            (((hi.x - lo.x) as u32).next_multiple_of(64), ((hi.y - lo.y) as u32).next_multiple_of(64));
        let layer = self.ctx.target(lw, lh);
        let shift = Affine2::from_translation(lo);
        self.draw(Draw {
            dst: &layer,
            quad: draw.quad.map(|p| p - lo),
            pic_from_px: pic_from_px * shift,
            opacity: 1.0,
            blend: BlendMode::Normal,
            clear: true,
            ..draw
        });
        let mut s = Surface { tex: layer, pic_from_px: shift, density: k, rect: [0.0; 4] };
        for f in after {
            s.tex = self.filter(&s, f);
        }
        self.canvas_layer(
            out,
            &s.tex,
            lo,
            corners_of(&shift, [0.0, 0.0, lw as f32, lh as f32]),
            opacity,
            blend,
        );
    }

    /// Put a texture on the canvas pixel by pixel, its corner at `origin`.
    fn canvas_layer(
        &mut self,
        out: &GpuImage,
        t: &Tex,
        origin: Vec2,
        quad: [Vec2; 4],
        opacity: f32,
        blend: BlendMode,
    ) {
        let content = Content::Image(Image::new(t, Affine2::from_translation(-origin)));
        self.draw(Draw {
            dst: out,
            quad,
            pic_from_px: Affine2::IDENTITY,
            content: &content,
            texel_from_px: None,
            ops: None,
            cut: None,
            mask: None,
            density: 1.0,
            opacity,
            blend,
            adjust: None,
            clear: false,
        });
    }

    fn adjustment(
        &mut self,
        job: &Job,
        clip: &Clip,
        quad: &ClipQuad,
        px_from_pic: Affine2,
        mut steps: Vec<Step>,
        after: Vec<Filter>,
        out: &GpuImage,
        opacity: f32,
        blend: BlendMode,
    ) {
        if steps.is_empty() && after.is_empty() && blend == BlendMode::Normal {
            return;
        }
        let corners = corners_of(&px_from_pic, quad.visible);
        let area = pixel_box(&grown(corners), out.width(), out.height());
        if area[2] == 0 || area[3] == 0 {
            return;
        }
        // Filters look beyond the area they change.
        let whole = after.len() + steps.iter().filter(|s| matches!(s, Step::Filter(_))).count() > 0;
        let back = self.ctx.target(out.width(), out.height());
        self.ctx.copy(out, &back, if whole { [0, 0, out.width(), out.height()] } else { area });
        let pic_from_px = px_from_pic.inverse();
        let last = match steps.last() {
            Some(Step::Ops(_)) if after.is_empty() => steps.pop(),
            _ => None,
        };
        let mut s = Surface { tex: back.clone(), pic_from_px, density: job.k(), rect: quad.visible };
        self.run(&mut s, steps);
        for f in after {
            s.tex = self.filter(&s, f);
        }
        let mask = self.mask(&clip.masks, quad.size, job.k(), clip.local(job.t));
        let content = Content::Image(Image::new(&s.tex, Affine2::IDENTITY));
        self.draw(Draw {
            dst: out,
            quad: grown(corners),
            pic_from_px,
            content: &content,
            texel_from_px: Some(Affine2::IDENTITY),
            ops: if let Some(Step::Ops(o)) = &last { Some(o) } else { None },
            cut: Some(quad.visible),
            mask: mask.as_ref().map(|m| (m, quad.size)),
            density: job.k(),
            opacity,
            blend,
            adjust: Some(&back),
            clear: false,
        });
    }

    /// Pixels to ask for a picture made on demand.
    fn picture_pixels(&self, size: Vec2, dens: f32, out: &GpuImage) -> (u32, u32) {
        let s = size * dens;
        // Enlarging a clip a lot is not a reason to draw a gigantic picture.
        let k = ((out.width().max(out.height()) as f32 * 2.0).min(MAX_SURFACE) / s.max_element()).min(1.0);
        ((s.x * k).round().max(1.0) as u32, (s.y * k).round().max(1.0) as u32)
    }
    fn media(&mut self, f: &Arc<VideoFrame>, size: Vec2) -> Content {
        let img = self.frames.get(f);
        let k = Vec2::new(img.tex.width() as f32, img.tex.height() as f32) / size;
        Content::Image(Image {
            view: img.tex.view.clone(),
            texel_from_pic: Affine2::from_scale(k),
            frame: Some(img),
            _keep: None,
        })
    }

    // ---- Filters

    /// Bring the picture to a texture and run `steps` on it.
    fn filter_picture(
        &mut self,
        content: &Content,
        quad: &ClipQuad,
        region: [f32; 4],
        dens: f32,
        mut steps: Vec<Step>,
        out: &GpuImage,
    ) -> Surface {
        let size = Vec2::new(region[2] - region[0], region[3] - region[1]);
        // More detail than twice the canvas or than the picture itself would be wasted.
        let own = match content {
            Content::Image(i) if i.frame.is_some() => i.texel_from_pic.matrix2.x_axis.x,
            _ => 0.0,
        };
        let most = ((out.width().max(out.height()) as f32 * 2.0) / size.max_element())
            .max(own.min(dens))
            .min(MAX_SURFACE / size.max_element());
        let dens = dens.min(most);
        let (w, h) = ((size.x * dens).round().max(1.0) as u32, (size.y * dens).round().max(1.0) as u32);
        let px = Vec2::new(w as f32, h as f32);
        let pic_from_px =
            Affine2::from_translation(Vec2::new(region[0], region[1])) * Affine2::from_scale(size / px);
        let first = match steps.first() {
            Some(Step::Ops(_)) => Some(steps.remove(0)),
            _ => None,
        };
        let tex = self.ctx.target(w, h);
        self.draw(Draw {
            dst: &tex,
            quad: full_rect(w, h),
            pic_from_px,
            content,
            texel_from_px: None,
            ops: if let Some(Step::Ops(o)) = &first { Some(o) } else { None },
            cut: None,
            mask: None,
            density: dens,
            opacity: 1.0,
            blend: BlendMode::Normal,
            adjust: None,
            clear: true,
        });
        let mut s = Surface { tex, pic_from_px, density: dens, rect: quad.visible };
        self.run(&mut s, steps);
        s
    }
    fn run(&mut self, s: &mut Surface, steps: Vec<Step>) {
        for step in steps {
            s.tex = match step {
                Step::Filter(f) => self.filter(s, f),
                Step::Ops(o) => {
                    let (w, h) = s.tex.size();
                    let t = self.ctx.target(w, h);
                    let content = Content::Image(Image::new(&s.tex, Affine2::IDENTITY));
                    self.draw(Draw {
                        dst: &t,
                        quad: full_rect(w, h),
                        pic_from_px: s.pic_from_px,
                        content: &content,
                        texel_from_px: Some(Affine2::IDENTITY),
                        ops: Some(&o),
                        cut: None,
                        mask: None,
                        density: s.density,
                        opacity: 1.0,
                        blend: BlendMode::Normal,
                        adjust: None,
                        clear: true,
                    });
                    t
                }
            };
        }
    }
    fn filter(&mut self, s: &Surface, f: Filter) -> Tex {
        let k = s.density;
        let (w, h) = s.tex.size();
        let [px, py] = rows_of(&s.pic_from_px);
        let [qx, qy] = rows_of(&s.pic_from_px.inverse());
        let mut u = [[0.0; 4], px, py, qx, qy, s.rect];
        let (pipe, head, second) = match f {
            Filter::Blur { sigma } => return self.blurred(&s.tex, sigma * k),
            Filter::Sharpen { amount, sigma } => {
                let (b, z) = blur(&mut self.ctx, &s.tex, sigma * k);
                (Pipe::Sharpen, [z, amount, 0.0, 0.0], Some(b))
            }
            Filter::Pixelate { size } => {
                let steps = (size * k / 4.0).log2().floor().clamp(0.0, 8.0) as u32;
                let (t, z) = reduce(&mut self.ctx, &s.tex, steps, 0.0);
                u[0] = [size, 1.0 / z, 0.0, 0.0];
                let out = self.ctx.target(w, h);
                self.ctx.pass(Pass::full(Pipe::Pixelate, &out.view, &u, [Some(&t.view), None, None, None]));
                return out;
            }
            Filter::Chromatic { amount } => (Pipe::Chromatic, [amount, 0.0, 0.0, 0.0], None),
            Filter::Mirror { x, y } => (Pipe::Mirror, [x as u8 as f32, y as u8 as f32, 0.0, 0.0], None),
            Filter::Glow { threshold, intensity, sigma } => {
                let bright = self.ctx.target(w, h);
                self.ctx.pass(Pass::full(
                    Pipe::Bright,
                    &bright.view,
                    &[[threshold, 0.0, 0.0, 0.0]],
                    [Some(&s.tex.view), None, None, None],
                ));
                let (b, z) = blur(&mut self.ctx, &bright, sigma * k);
                (Pipe::Glow, [z, intensity, 0.0, 0.0], Some(b))
            }
            Filter::Shadow { color, offset, sigma } => {
                let (b, z) = blur(&mut self.ctx, &s.tex, sigma * k);
                u[1] = color;
                (Pipe::Shadow, [z, offset.x * k, offset.y * k, 0.0], Some(b))
            }
        };
        u[0] = head;
        let out = self.ctx.target(w, h);
        self.ctx.pass(Pass::full(
            pipe,
            &out.view,
            &u,
            [Some(&s.tex.view), second.as_ref().map(|t| &t.view), None, None],
        ));
        out
    }

    // ---- Masks

    /// Coverage of the masks over the whole picture, or nothing when there are none.
    fn mask(&mut self, masks: &[Mask], size: Vec2, dens: f32, local: Time) -> Option<Tex> {
        if masks.is_empty() {
            return None;
        }
        let dens = dens.min(4096.0 / size.max_element());
        let (w, h) = ((size.x * dens).ceil().max(1.0) as u32, (size.y * dens).ceil().max(1.0) as u32);
        let (mut head, mut points): (Rows, Rows) = (vec![], vec![]);
        for m in masks {
            let (center, half, angle) =
                (m.center.at(local), m.size.at(local) * 0.5, m.rotation.at(local).to_radians());
            let first = (masks.len() * 3 + points.len()) as f32;
            let (shape, n) = match &m.shape {
                MaskShape::Rect => (0.0, 0),
                MaskShape::Ellipse => (1.0, 0),
                MaskShape::Polygon(p) if p.len() >= 3 => {
                    let at = |i: usize| p.get(i).map_or(Vec2::ZERO, |v| (*v - 0.5) * size);
                    points.extend((0..p.len().div_ceil(2)).map(|i| {
                        let (a, b) = (at(i * 2), at(i * 2 + 1));
                        [a.x, a.y, b.x, b.y]
                    }));
                    (2.0, p.len())
                }
                // A polygon being started covers nothing.
                MaskShape::Polygon(_) => (0.0, 0),
            };
            let half = if matches!(m.shape, MaskShape::Polygon(_)) { Vec2::splat(-1e6) } else { half * size };
            let c = center * size;
            head.extend([
                [shape, m.feather.at(local).max(0.0) * size.y, m.invert as u8 as f32, n as f32],
                [c.x, c.y, half.x, half.y],
                [angle.cos(), angle.sin(), first, 0.0],
            ]);
        }
        head.extend(points);
        let u = [[size.x, size.y, dens, masks.len() as f32]];
        let key: Vec<u32> = u.iter().chain(&head).flatten().map(|v| v.to_bits()).collect();
        let now = self.now;
        if let Some(m) = self.masks.iter_mut().find(|m| m.0 == key) {
            m.2 = now;
            return Some(m.1.clone());
        }
        let t = self.ctx.texture(w, h, wgpu::TextureFormat::R16Float, 1);
        self.ctx.pass(Pass { storage: &head, ..Pass::full(Pipe::Mask, &t.view, &u, [None; 4]) });
        self.masks.push((key, t.clone(), now));
        Some(t)
    }

    // ---- The one way to put a picture on a target

    fn draw(&mut self, d: Draw) {
        let (w, h) = d.dst.size();
        let area = pixel_box(&d.quad, w, h);
        if area[2] == 0 || area[3] == 0 {
            if d.clear {
                self.ctx.clear(&d.dst.view, wgpu::Color::TRANSPARENT);
            }
            return;
        }
        // Reading the target while writing it is not possible: take a copy of the area.
        let copy = (d.blend != BlendMode::Normal && d.adjust.is_none()).then(|| {
            let t = self.ctx.target(w, h);
            self.ctx.copy(d.dst, &t, area);
            t
        });
        let back = d.adjust.or(copy.as_ref());

        let mut u: Rows = vec![[0.0; 4]; LAYER_HEAD];
        u[0] = [w as f32, h as f32, d.density, 0.0];
        let q = d.quad;
        (u[1], u[2]) = ([q[0].x, q[0].y, q[1].x, q[1].y], [q[3].x, q[3].y, q[2].x, q[2].y]);
        [u[3], u[4]] = rows_of(&d.pic_from_px);
        u[7] = d.cut.unwrap_or_default();
        let (mut lod, mut kind, mut view) = (0.0f32, 0.0, None);
        match d.content {
            Content::Flat { from, to, dir, offset } => {
                kind = 1.0;
                (u[12], u[13], u[14]) = (*from, *to, [dir.x, dir.y, *offset, 0.0]);
            }
            Content::Image(img) => {
                let m = d.texel_from_px.unwrap_or(img.texel_from_pic * d.pic_from_px);
                [u[5], u[6]] = rows_of(&m);
                // How many texels go in a pixel, in each direction. Up to 2 four reads cover them all; beyond, mip levels help.
                let (x, y) = (m.matrix2.x_axis, m.matrix2.y_axis);
                let tap = |v: Vec2| {
                    let f = v.length();
                    if f <= 1.001 {
                        Vec2::ZERO
                    } else if f < 2.0 {
                        v * (0.5 * (f - 1.0) / f)
                    } else {
                        v * 0.25
                    }
                };
                let (a, b) = (tap(x), tap(y));
                u[8] = [a.x, a.y, b.x, b.y];
                let most = x.length().max(y.length());
                if let Some(f) = &img.frame
                    && most > 2.001
                {
                    lod = (most * 0.5).log2().min((f.tex.texture.mip_level_count() - 1) as f32);
                    f.need_levels(&mut self.ctx, lod.ceil() as u32);
                }
                view = Some(&img.view);
            }
        }
        u[9] = [d.opacity, lod, d.cut.is_some() as u8 as f32, d.mask.is_some() as u8 as f32];
        u[10] = [
            kind,
            blend_code(d.blend),
            d.adjust.is_some() as u8 as f32,
            d.ops.map_or(0, |o| o.rows.len()) as f32,
        ];
        if let Some((_, s)) = d.mask {
            u[11] = [s.x, s.y, 0.0, 0.0];
        }
        if let Some(o) = d.ops {
            u.extend(&o.rows);
        }
        self.ctx.pass(Pass {
            pipe: Pipe::Layer { ops: d.ops.is_some(), blend: back.is_some() },
            dst: &d.dst.view,
            clear: d.clear.then_some(wgpu::Color::TRANSPARENT),
            uniforms: &u,
            tex: [
                view,
                back.map(|t| &t.view),
                d.mask.map(|m| &m.0.view),
                d.ops.and_then(|o| o.curve.as_ref()).map(|t| &t.view),
            ],
            volume: d.ops.and_then(|o| o.lut.as_ref()),
            storage: &[],
            vertices: 6,
            instances: 1,
        });
    }
}

fn premultiplied(c: [f32; 4]) -> [f32; 4] {
    let a = c[3].clamp(0.0, 1.0);
    [c[0] * a, c[1] * a, c[2] * a, a]
}

/// Media used by a sequence at an instant, nested ones included: what has to be decoded to draw it.
impl Compositor {
    /// Media files and source times needed to draw `seq` at `t`. Useful to decode ahead.
    pub fn needed_frames(project: &Project, seq: SequenceId, t: Time) -> Vec<(ve_core::MediaId, Time)> {
        fn walk(
            p: &Project,
            id: SequenceId,
            t: Time,
            stack: &mut Vec<SequenceId>,
            out: &mut HashSet<(ve_core::MediaId, Time)>,
        ) {
            if stack.len() >= MAX_DEPTH || stack.contains(&id) {
                return;
            }
            let Some(s) = p.sequence(id) else { return };
            stack.push(id);
            for tr in s.video.iter().filter(|t| !t.muted) {
                let clips = match tr.state_at(t) {
                    TrackState::Empty => [None, None],
                    TrackState::Clip(c) => [Some(c), None],
                    TrackState::Mix { from, to, .. } => [from, to],
                };
                for c in clips.into_iter().flatten() {
                    match c.source {
                        Source::Media(m) => {
                            out.insert((m, c.picture_time(t)));
                        }
                        Source::Sequence(q) => {
                            if let Some(s) = p.sequence(q) {
                                walk(p, q, c.inner_time(s, t), stack, out)
                            }
                        }
                        _ => {}
                    }
                }
            }
            stack.pop();
        }
        let mut out = HashSet::new();
        walk(project, seq, t, &mut vec![], &mut out);
        out.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ve_core::{Clip, Mask, MaskShape, TextSource, Transition, TransitionKind};

    struct NoFrames;
    impl FrameSource for NoFrames {
        fn frame(&mut self, _: ve_core::MediaId, _: Time) -> Option<std::sync::Arc<ve_core::VideoFrame>> {
            None
        }
    }

    /// Nothing may be compiled, or drawn twice without need, once the program is running.
    #[test]
    fn warm_up_is_complete_and_static_text_is_kept() {
        let s = Time::from_secs;
        let gpu = Gpu::headless().expect("a GPU, even a software one");
        let mut c = Compositor::new(&gpu);
        c.warm_up();
        let ready = c.ctx.pipe_count();
        let mut p = Project::default();
        let clip = |source, at: f64| Clip::new("c", source, s(at), s(2.0));
        let seq = p.seq_mut();
        seq.video.push(ve_core::Track::new(ve_core::TrackKind::Video, "V3"));
        for (i, kind) in TransitionKind::ALL.into_iter().enumerate() {
            let mut a = clip(Source::Solid([0.2, 0.5, 0.9, 1.0]), i as f64 * 2.0);
            a.transform.scale = Vec2::splat(0.5).into();
            a.transition_in = Some(Transition { kind, duration: s(1.0) });
            a.blend = BlendMode::ALL[i % BlendMode::ALL.len()];
            a.effects =
                ve_core::effects::video_effects().filter_map(|d| ve_core::Effect::new(d.id)).collect();
            a.masks = vec![Mask {
                shape: MaskShape::Ellipse,
                center: Vec2::splat(0.5).into(),
                size: Vec2::splat(0.5).into(),
                rotation: 0.0.into(),
                feather: 0.1.into(),
                invert: false,
            }];
            seq.video[0].clips.push(a.clone());
            a.source = Source::Adjustment;
            seq.video[1].clips.push(a);
        }
        let mut t = clip(
            Source::Text(TextSource {
                box_color: [1.0; 4],
                shadow_color: [1.0; 4],
                outline_width: 2.0,
                ..Default::default()
            }),
            0.0,
        );
        t.duration = s(60.0);
        seq.video[2].clips.push(t);
        let opts = RenderOptions::new((64, 36));
        for i in 0..TransitionKind::ALL.len() * 4 {
            c.render(&p, p.active, s(i as f64 * 0.5 + 0.25), &opts, &mut NoFrames, &mut ());
        }
        assert_eq!(c.ctx.pipe_count(), ready);
        assert_eq!(c.text.drawn_count(), 1);
        assert!(c.take_warnings().is_empty());
    }
}
