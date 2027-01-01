//! Where things are on the canvas. Shared by the compositor and the interface, so handles always match the picture.
use crate::text;
use ve_core::{
    Animated, BlendMode, Clip, FitMode, Project, Sequence, Source, Time,
    glam::{Affine2, Mat2, Vec2},
};

/// Place of a clip on its sequence at an instant.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ClipQuad {
    /// What is left after cropping: top left, top right, bottom right and bottom left of the picture, in sequence pixels.
    pub corners: [Vec2; 4],
    /// The same without cropping.
    pub full_corners: [Vec2; 4],
    /// Middle of `corners`.
    pub center: Vec2,
    /// Where the anchor is: rotation turns around it.
    pub pivot: Vec2,
    /// Picture size in sequence pixels before the clip's scale. For text, the box around it.
    pub size: Vec2,
    /// From picture units (0..size) to sequence pixels.
    pub matrix: Affine2,
    /// Visible part in picture units: left, top, right, bottom.
    pub visible: [f32; 4],
}
impl ClipQuad {
    /// Hit test, in sequence pixels.
    pub fn contains(&self, p: Vec2) -> bool {
        if self.matrix.matrix2.determinant().abs() < 1e-9 {
            return false;
        }
        let q = self.matrix.inverse().transform_point2(p);
        let [l, t, r, b] = self.visible;
        q.x >= l && q.x <= r && q.y >= t && q.y <= b
    }
    /// Sequence pixels to fractions of the picture, the coordinates of masks and anchors.
    pub fn to_fraction(&self, p: Vec2) -> Option<Vec2> {
        (self.matrix.matrix2.determinant().abs() >= 1e-9)
            .then(|| self.matrix.inverse().transform_point2(p) / self.size)
    }
    pub fn from_fraction(&self, f: Vec2) -> Vec2 {
        self.matrix.transform_point2(f * self.size)
    }
}

pub(crate) fn canvas_size(seq: &Sequence) -> Vec2 {
    Vec2::new(seq.settings.width.max(1) as f32, seq.settings.height.max(1) as f32)
}

pub(crate) fn fit(mode: FitMode, pic: Vec2, canvas: Vec2) -> Vec2 {
    let pic = pic.max(Vec2::ONE);
    let k = canvas / pic;
    let s = match mode {
        FitMode::Fit => pic * k.min_element(),
        FitMode::Fill => pic * k.max_element(),
        FitMode::Stretch => canvas,
        FitMode::Original => return pic,
    };
    // 854×480 is meant to be 16:9: do not leave a hairline because of less than a pixel.
    Vec2::select((s - canvas).abs().cmplt(Vec2::ONE), canvas, s)
}

/// Size of the picture of a clip, in sequence pixels, before its scale. `shown` is the real size of the
/// decoded frame, used when the project does not know it.
pub(crate) fn picture_size(
    project: &Project,
    seq: &Sequence,
    clip: &Clip,
    shown: Option<(u32, u32)>,
) -> Vec2 {
    let canvas = canvas_size(seq);
    let v = |(w, h): (u32, u32)| Vec2::new(w as f32, h as f32);
    match &clip.source {
        Source::Media(id) => {
            let known = project
                .media(*id)
                .map(|m| (m.info.width, m.info.height))
                .filter(|s| s.0 > 0 && s.1 > 0)
                .or(shown);
            known.map_or(canvas, |s| fit(clip.transform.fit, v(s), canvas))
        }
        Source::Sequence(id) => {
            project.sequence(*id).map_or(canvas, |s| fit(clip.transform.fit, canvas_size(s), canvas))
        }
        Source::Text(t) => text::text_size(t, canvas.x),
        Source::Solid(_) | Source::Gradient { .. } | Source::Scene(_) | Source::Adjustment => canvas,
    }
}

fn finite(v: Vec2, or: Vec2) -> Vec2 {
    if v.is_finite() { v } else { or }
}

pub(crate) fn place(canvas: Vec2, size: Vec2, clip: &Clip, t: Time) -> ClipQuad {
    let (x, k) = (&clip.transform, clip.local(t));
    let scale = finite(x.scale.at(k), Vec2::ONE);
    let angle = x.rotation.at(k).to_radians();
    let pivot = canvas * 0.5 + finite(x.position.at(k), Vec2::ZERO);
    let m = Mat2::from_angle(if angle.is_finite() { angle } else { 0.0 }) * Mat2::from_diagonal(scale);
    let matrix = Affine2::from_mat2_translation(m, pivot - m * (x.anchor * size));
    let c = x.crop.at(k).map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 });
    let visible = [
        c[0] * size.x,
        c[1] * size.y,
        ((1.0 - c[2]) * size.x).max(c[0] * size.x),
        ((1.0 - c[3]) * size.y).max(c[1] * size.y),
    ];
    let corners = corners_of(&matrix, visible);
    ClipQuad {
        corners,
        full_corners: corners_of(&matrix, [0.0, 0.0, size.x, size.y]),
        center: (corners[0] + corners[2]) * 0.5,
        pivot,
        size,
        matrix,
        visible,
    }
}

/// Where a clip is on the canvas of its sequence at `t`, without transitions or text animations.
pub fn clip_quad(project: &Project, seq: &Sequence, clip: &Clip, t: Time) -> ClipQuad {
    place(canvas_size(seq), picture_size(project, seq, clip, None), clip, t)
}

/// Topmost clip under a point of the canvas (sequence pixels), for clicking on the preview.
pub fn clip_at_point(project: &Project, seq: &Sequence, t: Time, p: Vec2) -> Option<ve_core::ClipId> {
    let shown = |c: &&Clip| {
        c.enabled && !matches!(c.source, Source::Adjustment) && c.transform.opacity.at(c.local(t)) > 0.0
    };
    seq.video
        .iter()
        .rev()
        .filter(|tr| !tr.muted && !tr.locked)
        .filter_map(|tr| tr.clip_at(t))
        .filter(shown)
        .find(|c| clip_quad(project, seq, c, t).contains(p))
        .map(|c| c.id)
}

pub(crate) fn corners_of(m: &Affine2, r: [f32; 4]) -> [Vec2; 4] {
    [[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]].map(|p| m.transform_point2(p.into()))
}
/// Box around points: min and max.
pub(crate) fn bounds(p: &[Vec2]) -> (Vec2, Vec2) {
    p.iter().fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(a, b), p| (a.min(*p), b.max(*p)))
}

/// Pixels of detail worth drawing per picture unit, for a canvas with `k` pixels per sequence pixel.
/// Animated scales move in steps, so that sizes (and everything cached with them) change rarely.
pub(crate) fn density(scale: &Animated<Vec2>, local: Time, k: f32) -> f32 {
    let s = finite(scale.at(local), Vec2::ONE).abs().max_element().max(1e-3);
    k * if scale.is_animated() { ((s.log2() * 2.0 - 1e-3).ceil() * 0.5).exp2() } else { s }
}

/// A plain picture that hides everything below it, whatever its source is.
pub(crate) fn covers_canvas(q: &ClipQuad, clip: &Clip, canvas: Vec2, t: Time) -> bool {
    let m = q.matrix.matrix2;
    let straight = m.x_axis.y.abs() < 1e-6 && m.y_axis.x.abs() < 1e-6;
    let (a, b) = bounds(&q.corners);
    straight
        && clip.blend == BlendMode::Normal
        && clip.masks.is_empty()
        && clip.transform.opacity.at(clip.local(t)) >= 1.0
        && a.cmple(Vec2::splat(1e-3)).all()
        && b.cmpge(canvas - 1e-3).all()
}
