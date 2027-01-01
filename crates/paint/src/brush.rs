//! Brush settings, the shape of one dab and the smooth path between pointer positions.
use crate::material::{Channels, PaintMaterial};
use glam::{Vec2, Vec3};
use image::{DynamicImage, GrayImage};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Tool {
    #[default]
    Paint,
    Erase,
    /// Drags the paint. `opacity` is how far: about half the size of the brush at 0.5, twice at 0.8, for ever at 1.
    Smudge,
    /// Copies from another place of the same layer. The stroke starts reading at `source` (UV) and keeps that distance.
    Clone {
        source: Vec2,
    },
    Blur,
}

#[derive(Clone, Debug, Default)]
pub enum BrushShape {
    #[default]
    Round,
    Square,
    Stamp(Arc<Stamp>),
}

/// Brush tip made from a picture. White (or opaque, if it has transparency) leaves paint.
#[derive(Clone, Debug, PartialEq)]
pub struct Stamp {
    levels: Vec<GrayImage>,
}
impl Stamp {
    /// Centred in a square, so it keeps its proportions.
    pub fn from_image(img: &DynamicImage) -> Self {
        // Nobody needs a tip with more detail, and it bounds the memory.
        let img = if img.width().max(img.height()) > 2048 { img.thumbnail(2048, 2048) } else { img.clone() };
        let (rgba, luma) = (img.to_rgba8(), img.to_luma8());
        let transparent = rgba.pixels().any(|p| p.0[3] < 255);
        let side = rgba.width().max(rgba.height()).max(1);
        let (ox, oy) = ((side - rgba.width()) / 2, (side - rgba.height()) / 2);
        let mut base = GrayImage::new(side, side);
        for ((x, y, c), l) in rgba.enumerate_pixels().zip(luma.pixels()) {
            base.put_pixel(x + ox, y + oy, image::Luma([if transparent { c.0[3] } else { l.0[0] }]));
        }
        let mut levels = vec![base];
        while let Some(l) = levels.last().filter(|l| l.width() > 1) {
            let s = l.width().div_ceil(2);
            let next = image::imageops::resize(l, s, s, image::imageops::FilterType::Triangle);
            levels.push(next);
        }
        Self { levels }
    }
    /// The same tip with paint where there was none.
    pub fn inverted(&self) -> Self {
        let mut s = self.clone();
        for l in &mut s.levels {
            image::imageops::invert(l);
        }
        s
    }
    /// To draw it in a button.
    pub fn picture(&self) -> &GrayImage {
        &self.levels[0]
    }
    /// `p` in -1..1. `diameter` in texels chooses the size that does not alias.
    fn at(&self, p: Vec2, diameter: f32) -> f32 {
        let want = self.levels[0].width() as f32 / diameter.max(1.0);
        let l = &self.levels[(want.max(1.0).log2().round() as usize).min(self.levels.len() - 1)];
        let s = l.width() as f32;
        let q = (p * 0.5 + 0.5) * s - 0.5;
        let (i, f) = (q.floor(), q - q.floor());
        let g = |x: i64, y: i64| {
            if x < 0 || y < 0 || x >= s as i64 || y >= s as i64 {
                0.0
            } else {
                l.get_pixel(x as u32, y as u32).0[0] as f32 / 255.0
            }
        };
        let (x, y) = (i.x as i64, i.y as i64);
        let m = |a: f32, b: f32, t: f32| a + (b - a) * t;
        m(m(g(x, y), g(x + 1, y), f.x), m(g(x, y + 1), g(x + 1, y + 1), f.x), f.y)
    }
}

/// Repeats the stroke as in a mirror: around the centre of the canvas, or of the model's axes when painting in 3D.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Symmetry {
    #[default]
    None,
    /// Left and right.
    X,
    /// Top and bottom.
    Y,
    Both,
}
impl Symmetry {
    pub(crate) fn mirrors(self) -> &'static [(bool, bool)] {
        match self {
            Self::None => &[(false, false)],
            Self::X => &[(false, false), (true, false)],
            Self::Y => &[(false, false), (false, true)],
            Self::Both => &[(false, false), (true, false), (false, true), (true, true)],
        }
    }
}

#[derive(Clone, Debug)]
pub struct Brush {
    pub tool: Tool,
    /// Diameter in texels. 3D strokes use the radius given with each point instead.
    pub size: f32,
    /// 0 fades from the centre, 1 is a sharp (but smooth) border.
    pub hardness: f32,
    /// Paint left by each dab. Dabs add up along the stroke.
    pub flow: f32,
    /// Most that one stroke can cover, however many times it passes.
    pub opacity: f32,
    /// Distance between dabs as a fraction of the diameter. `Smudge` has its own.
    pub spacing: f32,
    pub shape: BrushShape,
    /// Degrees, clockwise.
    pub angle: f32,
    /// Random offset of each dab, as a fraction of the diameter.
    pub jitter: f32,
    /// Random turn of each dab, 0..1 of a full turn.
    pub angle_jitter: f32,
    pub symmetry: Symmetry,
    /// Strokes that leave through one side of the canvas come back through the other. Only on the flat canvas.
    pub wrap: bool,
    /// Pen pressure changes the size.
    pub pressure_size: bool,
    /// Pen pressure changes the flow.
    pub pressure_flow: bool,
    /// What `Paint` leaves.
    pub material: PaintMaterial,
    /// What the other tools change.
    pub channels: Channels,
}
impl Default for Brush {
    fn default() -> Self {
        Self {
            tool: Tool::Paint,
            size: 60.0,
            hardness: 0.5,
            flow: 1.0,
            opacity: 1.0,
            spacing: 0.08,
            shape: BrushShape::Round,
            angle: 0.0,
            jitter: 0.0,
            angle_jitter: 0.0,
            symmetry: Symmetry::None,
            wrap: false,
            pressure_size: false,
            pressure_flow: false,
            material: PaintMaterial::color([0.0, 0.0, 0.0, 1.0]),
            channels: Channels::ALL,
        }
    }
}

/// Pointer on the flat canvas.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct StrokePoint {
    pub uv: Vec2,
    /// 0..1; 1 for a mouse.
    pub pressure: f32,
}
impl StrokePoint {
    /// With full pressure.
    pub fn new(uv: Vec2) -> Self {
        Self { uv, pressure: 1.0 }
    }
}

/// One dab, ready to be asked how much it covers.
pub(crate) struct Tip<'a> {
    shape: &'a BrushShape,
    hardness: f32,
    pub r: f32,
    turn: Vec2,
    flip: Vec2,
}
impl<'a> Tip<'a> {
    pub fn new(b: &'a Brush, r: f32, angle: f32, (fx, fy): (bool, bool)) -> Self {
        let s = |f: bool| if f { -1.0 } else { 1.0 };
        Self {
            shape: &b.shape,
            hardness: b.hardness.clamp(0.0, 1.0),
            r,
            turn: Vec2::from_angle(-angle.to_radians()),
            flip: Vec2::new(s(fx), s(fy)),
        }
    }
    /// Distance from the centre that the dab can reach.
    pub fn reach(&self, texel: f32) -> f32 {
        (if matches!(self.shape, BrushShape::Round) { self.r } else { self.r * std::f32::consts::SQRT_2 })
            + texel * 0.5
    }
    /// Coverage 0..1 at `p` (x right, y down) from the centre. `texel` is the size of a texel in the same units: the
    /// width of the softest border that still looks smooth.
    #[inline]
    pub fn at(&self, p: Vec2, texel: f32) -> f32 {
        let d = match self.shape {
            BrushShape::Round => p.length(),
            BrushShape::Square => self.turn.rotate(p * self.flip).abs().max_element(),
            BrushShape::Stamp(s) => {
                return s.at(self.turn.rotate(p * self.flip) / self.r, 2.0 * self.r / texel);
            }
        };
        let (outer, inner) =
            (self.r + 0.5 * texel, (self.hardness * self.r).min(self.r - 0.5 * texel).max(0.0));
        let t = ((d - inner) / (outer - inner)).clamp(0.0, 1.0);
        1.0 - t * t * (3.0 - 2.0 * t)
    }
}

/// Point of the path. In 2D `pos` is in texels with z = 0; in 3D it is in model units.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Knot {
    pub pos: Vec3,
    pub normal: Vec3,
    pub r: f32,
    pub pressure: f32,
}
impl Knot {
    fn lerp(self, o: Self, t: f32) -> Self {
        Self {
            pos: self.pos.lerp(o.pos, t),
            normal: self.normal.lerp(o.normal, t),
            r: self.r + (o.r - self.r) * t,
            pressure: self.pressure + (o.pressure - self.pressure) * t,
        }
    }
}

/// Smooth curve through the pointer positions. It reaches each point as it comes, with no delay: a segment leaves in the
/// direction the last one arrived and arrives in the direction of its own chord.
pub(crate) struct Path {
    last: Knot,
    dir: Vec3,
    /// Distance to the next dab.
    left: f32,
    spacing: f32,
    min_step: f32,
}
impl Path {
    /// More than this in one go is a wild jump, not a stroke.
    const MAX_DABS: usize = 20_000;
    /// `min_step` is the least distance between dabs, in the units of the positions.
    pub fn start(k: Knot, spacing: f32, min_step: f32, out: &mut Vec<Knot>) -> Self {
        let mut p = Self {
            last: k,
            dir: Vec3::ZERO,
            left: 0.0,
            spacing: if spacing.is_finite() { spacing.clamp(0.01, 10.0) } else { 0.1 },
            min_step,
        };
        p.left = p.step(k.r);
        out.push(k);
        p
    }
    fn step(&self, r: f32) -> f32 {
        (self.spacing * 2.0 * r).max(self.min_step)
    }
    pub fn to(&mut self, k: Knot, out: &mut Vec<Knot>) {
        let (a, chord) = (self.last, k.pos - self.last.pos);
        let len = chord.length();
        if len == 0.0 {
            self.last = k;
            return;
        }
        let unit = chord / len;
        // Sharp turns are corners: without this they would swing outwards.
        let m0 = if self.dir == Vec3::ZERO { chord } else { self.dir * (len * self.dir.dot(unit).max(0.0)) };
        let fine = self.step(a.r.min(k.r)).max(len / Self::MAX_DABS as f32) * 0.5;
        let n = ((len / fine).ceil() as usize).clamp(1, 2 * Self::MAX_DABS);
        let mut prev = a;
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let (t2, t3) = (t * t, t * t * t);
            let mut q = a.lerp(k, t);
            // Hermite curve written as an offset from the straight line, which is then exact.
            q.pos += (m0 - chord) * (t3 - 2.0 * t2 + t);
            let mut d = prev.pos.distance(q.pos);
            while d >= self.left && d > 0.0 && out.len() < Self::MAX_DABS {
                prev = prev.lerp(q, self.left / d);
                out.push(prev);
                d -= self.left;
                self.left = self.step(prev.r);
            }
            self.left = (self.left - d).max(0.0);
            prev = q;
        }
        (self.last, self.dir) = (k, unit);
    }
}
