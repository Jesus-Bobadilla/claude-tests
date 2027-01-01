//! Effects turned into work for the GPU: runs of per-pixel operations, and filters that need neighbouring pixels.
use crate::{
    ctx::{Ctx, OP_ROWS, Rows, Tex},
    lut::Tables,
};
use ve_core::{
    Effect, Time,
    glam::{Mat3, Vec2, Vec3},
};
use ve_gpu::srgb_to_linear;

/// Per-pixel effects that run together in one pass.
#[derive(Clone, Default)]
pub(crate) struct OpList {
    pub rows: Rows,
    pub curve: Option<Tex>,
    pub lut: Option<wgpu::TextureView>,
}
impl OpList {
    fn fits(&self, o: &OpList) -> bool {
        self.rows.len() + o.rows.len() <= OP_ROWS
            && !(self.curve.is_some() && o.curve.is_some())
            && !(self.lut.is_some() && o.lut.is_some())
    }
    fn join(&mut self, o: OpList) {
        self.rows.extend(o.rows);
        self.curve = self.curve.take().or(o.curve);
        self.lut = self.lut.take().or(o.lut);
    }
}

/// Distances in picture units (sequence pixels before the scale of the clip).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Filter {
    Blur {
        sigma: f32,
    },
    Sharpen {
        amount: f32,
        sigma: f32,
    },
    Pixelate {
        size: f32,
    },
    Chromatic {
        amount: f32,
    },
    Mirror {
        x: bool,
        y: bool,
    },
    Glow {
        threshold: f32,
        intensity: f32,
        sigma: f32,
    },
    /// Premultiplied linear colour.
    Shadow {
        color: [f32; 4],
        offset: Vec2,
        sigma: f32,
    },
}
impl Filter {
    /// How far pixels can travel.
    pub fn reach(self) -> f32 {
        match self {
            Filter::Blur { sigma } | Filter::Glow { sigma, .. } => 3.0 * sigma,
            Filter::Shadow { offset, sigma, .. } => 3.0 * sigma + offset.length(),
            Filter::Chromatic { amount } => amount.abs(),
            _ => 0.0,
        }
    }
}

#[derive(Clone)]
pub(crate) enum Step {
    Ops(OpList),
    Filter(Filter),
}

/// What effects need to know about the picture.
pub(crate) struct Scene<'a> {
    pub ctx: &'a Ctx,
    pub tables: &'a mut Tables,
    /// Clip time, the clock of the keys.
    pub local: Time,
    /// Sequence time, for things that change with every frame.
    pub t: Time,
    /// Visible part of the picture, in picture units.
    pub rect: [f32; 4],
    /// Pixels per picture unit.
    pub density: f32,
}

/// Steps for the clip picture, and steps for the canvas once the picture is in place.
/// Each group keeps the order of the stack. Effects with neutral parameters leave no trace.
pub(crate) fn compile(effects: &[Effect], s: &mut Scene) -> (Vec<Step>, Vec<Filter>) {
    let (mut before, mut after) = (Vec::<Step>::new(), vec![]);
    for (i, e) in effects.iter().enumerate().filter(|(_, e)| e.enabled) {
        match step(e, i, s) {
            Some(Step::Filter(f @ (Filter::Glow { .. } | Filter::Shadow { .. }))) => after.push(f),
            Some(Step::Ops(o)) => match before.last_mut() {
                Some(Step::Ops(last)) if last.fits(&o) => last.join(o),
                _ => before.push(Step::Ops(o)),
            },
            Some(f) => before.push(f),
            None => {}
        }
    }
    (before, after)
}

fn linear(c: [f32; 4]) -> [f32; 4] {
    [srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2]), c[3]]
}

fn step(e: &Effect, index: usize, s: &mut Scene) -> Option<Step> {
    let t = s.local;
    let f = |p: &str| {
        let v = e.float(p, t);
        if v.is_finite() { v } else { 0.0 }
    };
    let ops = |code: f32, amount: f32, rows: &[[f32; 4]]| {
        let mut r = vec![[code, rows.len() as f32 + 1.0, amount, 0.0]];
        r.extend_from_slice(rows);
        OpList { rows: r, ..Default::default() }
    };
    let some = |o: OpList| Some(Step::Ops(o));
    let amount = f("amount");
    match e.kind.as_str() {
        "basic" => {
            let v: [f32; 10] = [
                "exposure",
                "contrast",
                "saturation",
                "vibrance",
                "temperature",
                "tint",
                "highlights",
                "shadows",
                "whites",
                "blacks",
            ]
            .map(f);
            if v == [0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0] {
                return None;
            }
            let white = v[4] != 0.0 || v[5] != 0.0;
            let m = if white { white_balance(v[4], v[5]) } else { Mat3::IDENTITY };
            let r = |i| {
                let r: Vec3 = m.row(i);
                [r.x, r.y, r.z, 0.0]
            };
            // Limits that keep the tone curves of the shader monotone.
            let hi = v[6].clamp(-1.0, 1.0) * if v[6] > 0.0 { 0.95 } else { 1.5 };
            let sh = v[7].clamp(-1.0, 1.0) * if v[7] < 0.0 { 0.95 } else { 1.5 };
            some(ops(
                1.0,
                0.0,
                &[
                    [v[0].exp2(), v[1].clamp(-1.0, 1.0), v[2].max(0.0), v[3].clamp(-1.0, 1.0)],
                    [hi, sh, v[8] * 0.2, v[9] * 0.15],
                    [white as u8 as f32, 0.0, 0.0, 0.0],
                    r(0),
                    r(1),
                    r(2),
                ],
            ))
        }
        "curves" => {
            let set = ["master", "red", "green", "blue"].map(|p| e.curve(p));
            if set.iter().all(|c| matches!(c[..], [[0.0, 0.0], [1.0, 1.0]])) {
                return None;
            }
            let mut o = ops(2.0, 0.0, &[]);
            o.curve = Some(s.tables.curves(s.ctx, &set));
            some(o)
        }
        "wheels" => {
            let w = ["shadows", "midtones", "highlights"].map(|p| e.color(p, t));
            if w == [[0.0; 4]; 3] {
                return None;
            }
            let k = |i: usize, f: &dyn Fn(f32) -> f32| {
                let c: [f32; 4] = w[i];
                [f(c[0] + c[3]), f(c[1] + c[3]), f(c[2] + c[3]), 0.0]
            };
            // Lift, gamma, gain.
            some(ops(
                3.0,
                0.0,
                &[k(0, &|v| v * 0.25), k(1, &|v| (-v * 0.8).exp2()), k(2, &|v| (1.0 + v * 0.5).max(0.0))],
            ))
        }
        "hsl" => {
            let rows = ["red", "orange", "yellow", "green", "cyan", "blue", "purple", "magenta"]
                .map(|c| [f(&format!("{c}_h")), f(&format!("{c}_s")), f(&format!("{c}_l")), 0.0]);
            if rows == [[0.0; 4]; 8] {
                return None;
            }
            some(ops(4.0, 0.0, &rows))
        }
        "lut" => {
            let k = f("intensity");
            if k == 0.0 {
                return None;
            }
            let l = s.tables.lut(s.ctx, &e.file("file")?)?;
            let mut o = ops(
                5.0,
                0.0,
                &[
                    [l.size, l.is_1d as u8 as f32, k, 0.0],
                    [l.min[0], l.min[1], l.min[2], 0.0],
                    [l.inv[0], l.inv[1], l.inv[2], 0.0],
                ],
            );
            o.lut = Some(l.view);
            some(o)
        }
        "black_white" if amount != 0.0 => some(ops(6.0, amount, &[])),
        "duotone" if amount != 0.0 => {
            let (d, l) = (e.color("dark", t), e.color("light", t));
            some(ops(7.0, 0.0, &[[d[0], d[1], d[2], amount], [l[0], l[1], l[2], 0.0]]))
        }
        "invert" if amount != 0.0 => some(ops(8.0, amount, &[])),
        "chroma_key" => {
            let c = e.color("color", t);
            let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            let v = Vec2::new((c[2] - y) / 1.8556, (c[0] - y) / 1.5748);
            some(ops(
                9.0,
                0.0,
                &[[v.x, v.y, y, v.length()], [f("tolerance"), f("softness"), f("spill"), 0.0]],
            ))
        }
        "vignette" if amount != 0.0 => {
            some(ops(10.0, 0.0, &[[amount, f("size"), f("softness").clamp(0.01, 1.0), 0.0], s.rect]))
        }
        "grain" if amount != 0.0 => {
            let size = f("size").max(0.1);
            // Grains under a pixel average out, as they would when reducing the full picture.
            let k = amount * 0.3 * (size * s.density).min(1.0);
            let seed = (s.t.0 as u64 ^ index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 44;
            some(ops(11.0, 0.0, &[[k, 1.0 / size, seed as f32, 0.0]]))
        }
        "round_corners" => {
            let (r, b) = (f("radius").clamp(0.0, 0.5), f("border").max(0.0));
            if r == 0.0 && b == 0.0 {
                return None;
            }
            let side = (s.rect[2] - s.rect[0]).min(s.rect[3] - s.rect[1]);
            some(ops(12.0, 0.0, &[[r * side, b, 0.0, 0.0], linear(e.color("color", t)), s.rect]))
        }
        "blur" => {
            Some(f("radius") * 0.5).filter(|s| *s > 0.0).map(|sigma| Step::Filter(Filter::Blur { sigma }))
        }
        "sharpen" if amount != 0.0 => {
            Some(Step::Filter(Filter::Sharpen { amount, sigma: f("radius").max(0.1) }))
        }
        "pixelate" => {
            let size = f("size");
            (size > 1.0 && size * s.density > 1.0).then_some(Step::Filter(Filter::Pixelate { size }))
        }
        "chromatic" if amount != 0.0 => Some(Step::Filter(Filter::Chromatic { amount })),
        "mirror" => {
            let (x, y) = (e.bool("horizontal"), e.bool("vertical"));
            (x || y).then_some(Step::Filter(Filter::Mirror { x, y }))
        }
        "glow" => {
            let intensity = f("intensity");
            (intensity != 0.0).then(|| {
                Step::Filter(Filter::Glow { threshold: f("threshold"), intensity, sigma: f("radius") * 0.5 })
            })
        }
        "drop_shadow" => {
            let [r, g, b, a] = linear(e.color("color", t));
            let d = Vec2::from_angle(f("angle").to_radians()) * f("distance");
            (a > 0.0).then(|| {
                Step::Filter(Filter::Shadow {
                    color: [r * a, g * a, b * a, a],
                    offset: d,
                    sigma: f("blur") * 0.5,
                })
            })
        }
        _ => None,
    }
}

/// White of the CIE daylight series as XYZ with Y = 1, moved `tint` across the series (1 = magenta).
fn daylight(mired: f32, tint: f32) -> Vec3 {
    let t = 1e6 / mired;
    let (a, b, c) = (1e3 / t, 1e6 / (t * t), 1e9 / (t * t * t));
    let x = if t <= 7000.0 {
        0.244063 + 0.09911 * a + 2.9678 * b - 4.6070 * c
    } else {
        0.237040 + 0.24748 * a + 1.9018 * b - 2.0064 * c
    };
    let y = -3.0 * x * x + 2.87 * x - 0.275;
    // Across the series in CIE 1960 uv, which is uniform enough here.
    let d = -2.0 * x + 12.0 * y + 3.0;
    let (u, v) = (4.0 * x / d + 0.0166 * tint, 6.0 * y / d - 0.0144 * tint);
    let d = 2.0 * u - 8.0 * v + 4.0;
    let (x, y) = (3.0 * u / d, 2.0 * v / d);
    Vec3::new(x / y, 1.0, (1.0 - x - y) / y)
}
/// Linear RGB matrix that turns neutral light into warmer (`temperature` > 0) or more magenta (`tint` > 0) light.
fn white_balance(temperature: f32, tint: f32) -> Mat3 {
    const D65: f32 = 1e6 / 6504.0;
    let bradford =
        Mat3::from_cols_array(&[0.8951, -0.7502, 0.0389, 0.2664, 1.7135, -0.0685, -0.1614, 0.0367, 1.0296]);
    let to_xyz = Mat3::from_cols_array(&[
        0.4123908, 0.212639, 0.0193308, 0.3575843, 0.7151687, 0.1191948, 0.1804808, 0.0721923, 0.9505322,
    ]);
    let (a, b) = (
        bradford * daylight(D65, 0.0),
        bradford * daylight(D65 + 95.0 * temperature.clamp(-1.0, 1.0), tint.clamp(-1.0, 1.0)),
    );
    let m = bradford * to_xyz;
    m.inverse() * Mat3::from_diagonal(b / a) * m
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn white_balance_keeps_brightness() {
        let luma = |v: Vec3| v.dot(Vec3::new(0.2126, 0.7152, 0.0722));
        assert!((white_balance(0.0, 0.0) * Vec3::ONE - Vec3::ONE).length() < 1e-4);
        let warm = white_balance(1.0, 0.0) * Vec3::ONE;
        assert!(warm.x > 1.15 && warm.z < 0.7 && (luma(warm) - 1.0).abs() < 0.01, "{warm}");
        let cold = white_balance(-1.0, 0.0) * Vec3::ONE;
        assert!(cold.x < 1.02 && cold.z > 1.3, "{cold}");
        let magenta = white_balance(0.0, 1.0) * Vec3::ONE;
        assert!(magenta.y < 0.97 && magenta.x > 1.03 && magenta.z > 1.03, "{magenta}");
    }
}
