//! What can be chosen with a picture: materials, tips of the brush and patterns.
use crate::theme;
use egui::{Color32, ColorImage};
use glam::{Vec2, Vec3, vec2, vec3};
use image::{DynamicImage, GrayImage, Luma};
use std::sync::Arc;
use ve_gpu::{linear_to_srgb, srgb_to_linear};
use ve_paint::{BrushShape, Channel, Channels, Noise, NoiseKind, PaintMaterial, Stamp};

/// What the brush leaves, as the person chooses it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Stuff {
    /// sRGB.
    pub color: [f32; 3],
    pub roughness: f32,
    pub metallic: f32,
    /// 0.5 is flat.
    pub height: f32,
    /// How much of the colour it gives off, 0..1.
    pub glow: f32,
    /// What it changes.
    pub on: Channels,
}
impl Default for Stuff {
    fn default() -> Self {
        Self {
            color: [0.91, 0.32, 0.24],
            roughness: 0.45,
            metallic: 0.0,
            height: 0.5,
            glow: 0.0,
            on: Channels::ALL.without(Channel::Height),
        }
    }
}
impl Stuff {
    /// For the painting engine. `used` are the channels the texture already has: paint without light of its own only has to
    /// put out the light where there is some.
    pub fn material(&self, used: Channels) -> PaintMaterial {
        let on = |c| self.on.has(c);
        PaintMaterial {
            color: on(Channel::Color).then(|| [self.color[0], self.color[1], self.color[2], 1.0]),
            roughness: on(Channel::Roughness).then_some(self.roughness),
            metallic: on(Channel::Metallic).then_some(self.metallic),
            height: on(Channel::Height).then_some(self.height),
            emission: (on(Channel::Emission) && (self.glow > 0.0 || used.has(Channel::Emission)))
                .then(|| self.color.map(|c| c * self.glow)),
        }
    }
    /// The same material as seen on a ball.
    pub fn ball(&self, side: usize) -> ColorImage {
        ball(self.color, self.roughness, self.metallic, self.glow, side)
    }
}

/// A material ready to use. `text` is the key of its name.
pub struct Preset {
    pub text: &'static str,
    /// `None` keeps the colour in use.
    pub color: Option<[f32; 3]>,
    pub roughness: f32,
    pub metallic: f32,
    pub glow: f32,
}
/// Materials offered, the most common first.
pub const PRESETS: [Preset; 8] = [
    Preset { text: "texture.stuff.paint", color: None, roughness: 0.45, metallic: 0.0, glow: 0.0 },
    Preset {
        text: "texture.stuff.metal",
        color: Some([0.78, 0.79, 0.82]),
        roughness: 0.28,
        metallic: 1.0,
        glow: 0.0,
    },
    Preset {
        text: "texture.stuff.gold",
        color: Some([1.0, 0.78, 0.34]),
        roughness: 0.22,
        metallic: 1.0,
        glow: 0.0,
    },
    Preset {
        text: "texture.stuff.rust",
        color: Some([0.46, 0.22, 0.10]),
        roughness: 0.95,
        metallic: 0.0,
        glow: 0.0,
    },
    Preset {
        text: "texture.stuff.rubber",
        color: Some([0.09, 0.09, 0.10]),
        roughness: 0.8,
        metallic: 0.0,
        glow: 0.0,
    },
    Preset {
        text: "texture.stuff.wood",
        color: Some([0.55, 0.34, 0.19]),
        roughness: 0.65,
        metallic: 0.0,
        glow: 0.0,
    },
    Preset {
        text: "texture.stuff.plastic",
        color: Some([0.16, 0.48, 0.86]),
        roughness: 0.12,
        metallic: 0.0,
        glow: 0.0,
    },
    Preset {
        text: "texture.stuff.light",
        color: Some([0.35, 0.93, 1.0]),
        roughness: 0.4,
        metallic: 0.0,
        glow: 1.0,
    },
];
impl Preset {
    /// Changes what is in use. Relief and the choice of channels are kept.
    pub fn apply(&self, s: &mut Stuff) {
        if let Some(c) = self.color {
            s.color = c;
        }
        (s.roughness, s.metallic, s.glow) = (self.roughness, self.metallic, self.glow);
    }
    /// Whether this is what is in use.
    pub fn is(&self, s: &Stuff) -> bool {
        self.color.is_none_or(|c| c == s.color)
            && (self.roughness, self.metallic, self.glow) == (s.roughness, s.metallic, s.glow)
    }
    /// As it would look from `s`.
    pub fn on(&self, s: &Stuff) -> Stuff {
        let mut x = *s;
        self.apply(&mut x);
        x
    }
}

/// Colours offered until the person has used others.
pub const COLORS: [[f32; 3]; 8] = [
    [0.96, 0.95, 0.92],
    [0.13, 0.14, 0.17],
    [0.91, 0.32, 0.24],
    [0.97, 0.66, 0.20],
    [0.98, 0.86, 0.36],
    [0.30, 0.66, 0.42],
    [0.20, 0.50, 0.82],
    [0.55, 0.36, 0.76],
];

/// Light of an imaginary studio seen in a direction; `rough` blurs it.
fn studio(d: Vec3, rough: f32) -> f32 {
    let soft = 0.05 + rough * 0.9;
    let s = |x: f32, a: f32| {
        let t = ((x - a + soft) / (2.0 * soft)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    // A large lamp above on the left, a strip on the right, a dark floor.
    0.10 + 0.30 * s(d.y, 0.0)
        + 2.2 * s(d.dot(vec3(-0.5, 0.65, 0.57)), 0.90) * (1.0 - 0.72 * rough)
        + 0.7 * s(d.dot(vec3(0.93, 0.15, 0.33)), 0.93) * (1.0 - 0.8 * rough)
}
fn ball(color: [f32; 3], rough: f32, metal: f32, glow: f32, side: usize) -> ColorImage {
    let base = Vec3::from(color.map(srgb_to_linear));
    let f0 = Vec3::splat(0.04).lerp(base, metal);
    let r = side as f32 * 0.5 - 1.0;
    ColorImage::new(
        [side, side],
        (0..side * side)
            .map(|i| {
                let p = (vec2((i % side) as f32, (i / side) as f32) + 0.5 - side as f32 * 0.5) / r;
                let l = p.length();
                let cover = ((1.0 - l) * r + 0.5).clamp(0.0, 1.0);
                if cover <= 0.0 {
                    return Color32::TRANSPARENT;
                }
                let q = if l > 0.999 { p * (0.999 / l) } else { p };
                let n = vec3(q.x, -q.y, (1.0 - q.length_squared()).max(0.0).sqrt());
                let light = n.dot(vec3(-0.45, 0.62, 0.64)).max(0.0) * 0.95 + 0.16 + 0.14 * n.y.max(0.0);
                let mirror = Vec3::new(2.0 * n.z * n.x, 2.0 * n.z * n.y, 2.0 * n.z * n.z - 1.0);
                let edge = f0 + (Vec3::splat((1.0 - rough).max(0.04)).max(f0) - f0) * (1.0 - n.z).powi(5);
                let mut c = base * (1.0 - metal) * light + edge * studio(mirror, rough) * 1.25;
                if glow > 0.0 {
                    c = c.lerp(base * (0.85 + 0.45 * n.z) + Vec3::splat(0.10 * n.z), glow);
                }
                let b = c.to_array().map(|v| (linear_to_srgb(v.min(1.0)) * 255.0 * cover) as u8);
                Color32::from_rgba_premultiplied(b[0], b[1], b[2], (cover * 255.0) as u8)
            })
            .collect(),
    )
}

// ---- Tips

/// Tip of the brush.
#[derive(Clone)]
pub struct Tip {
    /// Key of its name. Empty for a picture of the person.
    pub text: &'static str,
    pub shape: BrushShape,
    /// Distance between marks, as a fraction of the size.
    pub spacing: f32,
    pub jitter: f32,
    pub turn: f32,
}
impl Tip {
    /// Hardness does nothing to a picture.
    pub fn has_hardness(&self) -> bool {
        !matches!(self.shape, BrushShape::Stamp(_))
    }
    /// Tip made from a picture of the person.
    pub fn custom(img: &DynamicImage) -> Self {
        Self {
            text: "",
            shape: BrushShape::Stamp(Arc::new(Stamp::from_image(img))),
            spacing: 0.25,
            jitter: 0.0,
            turn: 0.0,
        }
    }
    /// White drawing of the mark, to put in a button.
    pub fn icon(&self, side: usize) -> ColorImage {
        let px = |a: f32| Color32::from_white_alpha((a.clamp(0.0, 1.0) * 255.0) as u8);
        let s = side as f32;
        match &self.shape {
            BrushShape::Stamp(st) => {
                let small = image::imageops::resize(
                    st.picture(),
                    side as u32,
                    side as u32,
                    image::imageops::FilterType::Triangle,
                );
                ColorImage::new([side, side], small.pixels().map(|p| px(p.0[0] as f32 / 255.0)).collect())
            }
            k => ColorImage::new(
                [side, side],
                (0..side * side)
                    .map(|i| {
                        let p = (vec2((i % side) as f32, (i / side) as f32) + 0.5) / s * 2.0 - 1.0;
                        let d = if matches!(k, BrushShape::Square) {
                            p.abs().max_element() * 1.15
                        } else {
                            p.length()
                        };
                        px((1.0 - d) * s * 0.25)
                    })
                    .collect(),
            ),
        }
    }
}

fn hash(x: i32, y: i32, s: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x85EB_CA77)
        ^ (y as u32).wrapping_mul(0xC2B2_AE3D).rotate_left(13)
        ^ s.wrapping_mul(0x9E37_79B1);
    h = (h ^ h >> 15).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ h >> 12).wrapping_mul(0x297A_2D39);
    (h ^ h >> 15) as f32 / u32::MAX as f32
}
/// Smooth random values, one per unit.
fn soft_noise(p: Vec2, s: u32) -> f32 {
    let (i, f) = (p.floor().as_ivec2(), p - p.floor());
    let w = f * f * (3.0 - 2.0 * f);
    let m = |a: f32, b: f32, t: f32| a + (b - a) * t;
    m(
        m(hash(i.x, i.y, s), hash(i.x + 1, i.y, s), w.x),
        m(hash(i.x, i.y + 1, s), hash(i.x + 1, i.y + 1, s), w.x),
        w.y,
    )
}
const TIP: u32 = 192;
/// Picture from a function of the position in -1..1, smoothed.
fn draw(f: impl Fn(Vec2) -> f32) -> BrushShape {
    let g = GrayImage::from_fn(TIP, TIP, |x, y| {
        let sum: f32 = [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)]
            .iter()
            .map(|(i, j)| f((vec2(x as f32 + i, y as f32 + j)) / TIP as f32 * 2.0 - 1.0).clamp(0.0, 1.0))
            .sum();
        Luma([(sum * 0.25 * 255.0).round() as u8])
    });
    BrushShape::Stamp(Arc::new(Stamp::from_image(&DynamicImage::ImageLuma8(g))))
}
/// 1 inside, 0 outside, with a border of `w`.
fn step(d: f32, w: f32) -> f32 {
    (d / w).clamp(0.0, 1.0)
}

/// Tips offered.
pub fn tips() -> Vec<Tip> {
    let t = |text, shape, spacing, jitter, turn| Tip { text, shape, spacing, jitter, turn };
    let round = |p: Vec2| step(1.0 - p.length(), 0.25);
    let sponge = draw(|p| {
        round(p)
            * step(soft_noise(p * 7.0 + 20.0, 1) * 0.65 + soft_noise(p * 17.0 + 50.0, 2) * 0.35 - 0.44, 0.10)
    });
    let bristle = draw(|p| {
        round(p)
            * (step(soft_noise(vec2(p.x * 22.0 + 40.0, p.y * 1.3 + 9.0), 3) - 0.30, 0.35))
            * (0.75 + 0.25 * soft_noise(vec2(p.x * 9.0 + 60.0, 1.0), 4))
    });
    let drops: Vec<(Vec2, f32)> = (0..46)
        .map(|i| {
            let (a, r) = (hash(i, 1, 7) * std::f32::consts::TAU, hash(i, 2, 7).sqrt());
            (Vec2::from_angle(a) * r * 0.9, 0.02 + 0.10 * hash(i, 3, 7).powi(3) + 0.05 * (1.0 - r))
        })
        .collect();
    let splash =
        draw(move |p| drops.iter().map(|(c, r)| step(r - p.distance(*c), 0.018)).fold(0.0, f32::max));
    let chalk = draw(|p| {
        step(1.0 - p.length(), 0.12)
            * step(soft_noise(p * 42.0 + 90.0, 5) * 0.55 + soft_noise(p * 11.0 + 70.0, 6) * 0.45 - 0.36, 0.22)
    });
    let star = draw(|p| {
        // Distance to the sides of a star with five points.
        let a = (p.x.atan2(-p.y) / std::f32::consts::TAU * 5.0).rem_euclid(1.0);
        let k = (a - 0.5).abs() * 2.0;
        let (out, inn) = (0.96, 0.42);
        let (x, y) = (Vec2::from_angle(0.0) * out, Vec2::from_angle(std::f32::consts::PI / 5.0) * inn);
        let q = Vec2::from_angle((1.0 - k) * std::f32::consts::PI / 5.0) * p.length();
        step((y - x).perp_dot(q - x) / (y - x).length(), 0.03)
    });
    let leaf = draw(|p| {
        let q = vec2(p.x + p.y, p.y - p.x) * std::f32::consts::FRAC_1_SQRT_2;
        let side = 0.46 * (1.0 - (q.x / 0.95).powi(2)).max(0.0).powf(0.8) * (1.0 - 0.25 * q.x);
        let vein = step(q.y.abs() - 0.02, 0.03).max(step(q.x.abs() - 0.8, 0.05));
        step(side - q.y.abs(), 0.03) * vein * if q.x.abs() < 0.95 { 1.0 } else { 0.0 }
    });
    vec![
        t("texture.tip.round", BrushShape::Round, 0.08, 0.0, 0.0),
        t("texture.tip.square", BrushShape::Square, 0.06, 0.0, 0.0),
        t("texture.tip.bristle", bristle, 0.05, 0.0, 0.0),
        t("texture.tip.chalk", chalk, 0.12, 0.02, 1.0),
        t("texture.tip.sponge", sponge, 0.35, 0.08, 1.0),
        t("texture.tip.splash", splash, 0.7, 0.25, 1.0),
        t("texture.tip.star", star, 1.15, 0.0, 0.08),
        t("texture.tip.leaf", leaf, 0.9, 0.3, 1.0),
    ]
}

// ---- Patterns

/// A pattern ready to use as a layer.
pub struct Pattern {
    /// Key of its name.
    pub text: &'static str,
    pub noise: Noise,
    /// What is under it in its picture.
    pub under: [f32; 3],
}
/// Patterns offered.
pub fn patterns() -> Vec<Pattern> {
    let m = |c: [f32; 4], r: f32, h: Option<f32>, metal: Option<f32>| PaintMaterial {
        color: Some(c),
        roughness: Some(r),
        metallic: metal,
        height: h,
        emission: None,
    };
    let d = Noise::default();
    vec![
        Pattern {
            text: "texture.noise.marble",
            under: [0.9; 3],
            noise: Noise {
                kind: NoiseKind::Ridges,
                scale: 4,
                octaves: 6,
                detail: 0.5,
                contrast: 3.6,
                balance: -0.42,
                seed: 4,
                low: m([0.93, 0.92, 0.90, 1.0], 0.18, None, Some(0.0)),
                high: m([0.28, 0.30, 0.34, 1.0], 0.22, None, Some(0.0)),
            },
        },
        Pattern {
            text: "texture.noise.rust",
            under: [0.55, 0.57, 0.60],
            noise: Noise {
                scale: 5,
                octaves: 7,
                detail: 0.62,
                contrast: 5.0,
                balance: -0.03,
                seed: 11,
                low: PaintMaterial::default(),
                high: m([0.45, 0.20, 0.08, 1.0], 0.95, Some(0.56), Some(0.0)),
                ..d
            },
        },
        Pattern {
            text: "texture.noise.dirt",
            under: [0.80, 0.78, 0.74],
            noise: Noise {
                scale: 4,
                octaves: 8,
                detail: 0.72,
                contrast: 2.6,
                balance: -0.16,
                seed: 23,
                low: PaintMaterial::default(),
                high: m([0.20, 0.15, 0.10, 0.85], 0.95, None, None),
                ..d
            },
        },
        Pattern {
            text: "texture.noise.earth",
            under: [0.5; 3],
            noise: Noise {
                kind: NoiseKind::Ridges,
                scale: 5,
                octaves: 5,
                detail: 0.55,
                contrast: 1.7,
                balance: -0.1,
                seed: 7,
                low: m([0.33, 0.17, 0.09, 1.0], 0.75, Some(0.44), Some(0.0)),
                high: m([0.66, 0.41, 0.23, 1.0], 0.6, Some(0.54), Some(0.0)),
            },
        },
        Pattern {
            text: "texture.noise.stone",
            under: [0.5; 3],
            noise: Noise {
                kind: NoiseKind::Cells,
                scale: 9,
                octaves: 3,
                detail: 0.35,
                contrast: 1.6,
                balance: 0.1,
                seed: 3,
                low: m([0.22, 0.22, 0.24, 1.0], 0.95, Some(0.36), Some(0.0)),
                high: m([0.62, 0.60, 0.57, 1.0], 0.8, Some(0.60), Some(0.0)),
            },
        },
        Pattern {
            text: "texture.noise.grain",
            under: [0.5; 3],
            noise: Noise {
                kind: NoiseKind::Grain,
                scale: 1,
                octaves: 1,
                contrast: 1.0,
                balance: 0.0,
                seed: 1,
                low: m([0.0, 0.0, 0.0, 0.16], 0.7, None, None),
                high: m([1.0, 1.0, 1.0, 0.16], 0.4, None, None),
                ..d
            },
        },
    ]
}
impl Pattern {
    /// Small square with the pattern. Takes a moment: call it outside of the thread of the interface.
    pub fn picture(&self, side: u32) -> Option<ColorImage> {
        let mut d = ve_paint::PaintDoc::new(256);
        let [r, g, b] = self.under;
        d.set_background(PaintMaterial::color([r, g, b, 1.0])).ok()?;
        d.add_noise_layer(self.noise, None).ok()?;
        let p = image::imageops::resize(
            &d.composite_rgba(Channel::Color),
            side,
            side,
            image::imageops::FilterType::Triangle,
        );
        Some(ColorImage::from_rgba_unmultiplied([side as usize; 2], p.as_raw()))
    }
}

/// Squares behind what is transparent.
pub fn checker(p: &egui::Painter, r: egui::Rect, cell: f32) {
    p.rect_filled(r, 0.0, theme::mix(theme::RAISED, theme::RAISED_2, 0.3));
    let (nx, ny) = ((r.width() / cell).ceil() as i32, (r.height() / cell).ceil() as i32);
    // Only to give the idea when it is huge.
    if nx * ny > 12_000 {
        return;
    }
    for y in 0..ny {
        for x in (y % 2..nx).step_by(2) {
            p.rect_filled(
                egui::Rect::from_min_size(
                    r.min + egui::vec2(x as f32, y as f32) * cell,
                    egui::Vec2::splat(cell),
                )
                .intersect(r),
                0.0,
                theme::mix(theme::RAISED, theme::SUNKEN, 0.35),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plain_paint_only_puts_out_light_where_there_is_some() {
        let s = Stuff::default();
        assert_eq!(s.material(Channels::NONE).emission, None);
        assert_eq!(s.material(Channels::ALL).emission, Some([0.0; 3]));
        let mut l = s;
        PRESETS[7].apply(&mut l);
        assert_eq!(l.material(Channels::NONE).emission, Some(l.color));
        assert!(PRESETS[7].is(&l) && !PRESETS[7].is(&s));
        assert_eq!(s.material(Channels::NONE).height, None);
    }
    #[test]
    fn every_tip_leaves_paint_in_a_reasonable_part_of_its_square() {
        for t in tips() {
            let i = t.icon(48);
            let sum: f32 = i.pixels().iter().map(|p| p.a() as f32 / 255.0).sum::<f32>() / (48.0 * 48.0);
            assert!((0.08..0.95).contains(&sum), "{} covers {sum}", t.text);
            // Nothing is cut by the square, except the square itself.
            if !matches!(t.shape, BrushShape::Square) {
                assert!(i.pixels()[0].a() < 30 && i.pixels()[47].a() < 30, "{}", t.text);
            }
        }
    }
    #[test]
    fn balls_look_like_their_material() {
        let b = |k: usize| PRESETS[k].on(&Stuff::default()).ball(64);
        let at = |i: &ColorImage| i.pixels()[32 * 64 + 32];
        assert_eq!(b(0).pixels()[0], Color32::TRANSPARENT);
        let (gold, rubber, light) = (b(2), b(4), b(7));
        assert!(
            at(&gold).r() > at(&gold).b() && at(&rubber).r() < 90 && at(&light).b() > 220,
            "{:?} {:?} {:?}",
            at(&gold),
            at(&rubber),
            at(&light)
        );
    }
}
