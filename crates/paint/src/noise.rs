//! Procedural patterns. Integer hashes and plain arithmetic only, so every machine gives the same picture.
use crate::{material::PaintMaterial, mesh::MeshIndex, tiles::*};
use glam::{Vec2, Vec3};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum NoiseKind {
    #[default]
    Clouds,
    /// Thin veins.
    Ridges,
    /// Rounded cells, dark borders.
    Cells,
    /// One random value per texel.
    Grain,
}
impl NoiseKind {
    pub const ALL: [Self; 4] = [Self::Clouds, Self::Ridges, Self::Cells, Self::Grain];
    /// Name for the interface.
    pub fn label(self) -> &'static str {
        match self {
            Self::Clouds => "Nubes",
            Self::Ridges => "Vetas",
            Self::Cells => "Celdas",
            Self::Grain => "Grano",
        }
    }
}

/// Pattern of a noise layer: goes from `low` to `high`. A channel that only one of them has fades to transparent at the other.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Noise {
    pub kind: NoiseKind,
    /// Details across the picture, or across the longest side of the model. 1..=512.
    pub scale: u32,
    /// Layers of finer detail, 1..=8.
    pub octaves: u32,
    /// How strong the finer detail is, 0..1.
    pub detail: f32,
    /// 1 leaves it as it comes, more makes two flat zones with a sharp limit.
    pub contrast: f32,
    /// -1 all `low` .. 1 all `high`.
    pub balance: f32,
    pub seed: u32,
    pub low: PaintMaterial,
    pub high: PaintMaterial,
}
impl Default for Noise {
    fn default() -> Self {
        Self {
            kind: NoiseKind::Clouds,
            scale: 6,
            octaves: 5,
            detail: 0.5,
            contrast: 1.5,
            balance: 0.0,
            seed: 1,
            low: PaintMaterial::color([0.0, 0.0, 0.0, 1.0]),
            high: PaintMaterial::color([1.0; 4]),
        }
    }
}
impl Noise {
    /// True if both give the same pattern and only the materials differ.
    pub(crate) fn same_pattern(&self, o: &Self) -> bool {
        Self { low: o.low, high: o.high, ..*self } == *o
    }

    /// Pattern with one value per texel. Without a mesh it tiles; with it, it follows the surface and has no seams.
    pub(crate) fn field(&self, size: u32, mesh: Option<&MeshIndex>) -> Plane {
        let mut plane = Plane::new(size, 1);
        let scale = self.scale.clamp(1, 512);
        plane.tiles.par_iter_mut().enumerate().for_each(|(i, slot)| {
            let r = Rect::of_tile(i, size / TILE);
            let t = Plane::writable(slot, 1);
            for y in r.y0..r.y1 {
                for x in r.x0..r.x1 {
                    let v = if self.kind == NoiseKind::Grain {
                        hash(x as i32, y as i32, 0, self.seed) as f32 / u32::MAX as f32
                    } else {
                        match mesh {
                            // Texels outside the model are never seen.
                            Some(m) => {
                                m.unit_position(x, y).map_or(0.5, |p| self.pattern(p * scale as f32, None))
                            }
                            None => {
                                let p = (Vec2::new(x as f32, y as f32) + 0.5) / size as f32 * scale as f32;
                                self.pattern(p.extend(0.0), Some(scale))
                            }
                        }
                    };
                    let v = (v - 0.5) * self.contrast.max(0.0)
                        + 0.5
                        + self.balance * (0.5 + 0.5 * self.contrast.max(0.0));
                    t[index(x, y)] = (v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16;
                }
            }
        });
        plane
    }

    fn pattern(&self, p: Vec3, period: Option<u32>) -> f32 {
        let (mut sum, mut total, mut amp, mut freq) = (0.0, 0.0, 1.0, 1u32);
        for o in 0..self.octaves.clamp(1, 8) {
            let (q, per, seed) = (
                p * freq as f32,
                period.map(|s| (s * freq) as i32),
                self.seed.wrapping_add(o.wrapping_mul(0x9E37)),
            );
            sum += amp
                * match self.kind {
                    NoiseKind::Ridges => 1.0 - (gradient(q, per, seed) * 2.2).abs().min(1.0),
                    NoiseKind::Cells => cells(q, per, seed),
                    _ => 0.5 + 0.8 * gradient(q, per, seed),
                };
            total += amp;
            amp *= self.detail.clamp(0.0, 1.0);
            freq *= 2;
        }
        sum / total
    }
}

fn hash(x: i32, y: i32, z: i32, seed: u32) -> u32 {
    let mut h = seed.wrapping_mul(0x9E37_79B1)
        ^ (x as u32).wrapping_mul(0x85EB_CA77)
        ^ (y as u32).wrapping_mul(0xC2B2_AE3D).rotate_left(11)
        ^ (z as u32).wrapping_mul(0x27D4_EB2F).rotate_left(21);
    h = (h ^ h >> 15).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ h >> 12).wrapping_mul(0x297A_2D39);
    h ^ h >> 15
}
fn wrap(v: i32, period: Option<i32>) -> i32 {
    period.map_or(v, |p| v.rem_euclid(p))
}

/// Perlin noise, about -0.7..0.7.
fn gradient(p: Vec3, per: Option<i32>, seed: u32) -> f32 {
    let (i, f) = (p.floor().as_ivec3(), p - p.floor());
    let w = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let corner = |dx: i32, dy: i32, dz: i32| {
        let d = f - Vec3::new(dx as f32, dy as f32, dz as f32);
        let (a, b, c) = (d.x, d.y, d.z);
        match hash(wrap(i.x + dx, per), wrap(i.y + dy, per), i.z + dz, seed) % 12 {
            0 => a + b,
            1 => a - b,
            2 => b - a,
            3 => -a - b,
            4 => a + c,
            5 => a - c,
            6 => c - a,
            7 => -a - c,
            8 => b + c,
            9 => b - c,
            10 => c - b,
            _ => -b - c,
        }
    };
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let plane =
        |z: i32| l(l(corner(0, 0, z), corner(1, 0, z), w.x), l(corner(0, 1, z), corner(1, 1, z), w.x), w.y);
    l(plane(0), if f.z > 0.0 { plane(1) } else { 0.0 }, w.z)
}

/// Distance to the nearest random point: 1 at the centre of a cell, 0 far from it.
fn cells(p: Vec3, per: Option<i32>, seed: u32) -> f32 {
    let (i, f) = (p.floor().as_ivec3(), p - p.floor());
    let mut best = 9f32;
    // A flat pattern only needs one slice.
    let depth = if per.is_some() { 0 } else { 1 };
    for dz in -depth..=depth {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let h = hash(wrap(i.x + dx, per), wrap(i.y + dy, per), i.z + dz, seed);
                let r = |s: u32| (h >> s & 1023) as f32 / 1023.0;
                let o = Vec3::new(
                    dx as f32 + r(0),
                    dy as f32 + r(10),
                    if depth == 0 { f.z } else { dz as f32 + r(20) },
                );
                best = best.min(o.distance_squared(f));
            }
        }
    }
    1.0 - best.sqrt().min(1.0)
}
