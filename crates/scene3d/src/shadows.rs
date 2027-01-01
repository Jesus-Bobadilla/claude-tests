//! Lights of a scene as the shader wants them, and the cameras of their shadow maps.
use crate::{library::is_shown, model::Aabb};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec2, Vec3, Vec4};
use ve_core::{LightKind, NodeKind, Scene3D, Time};
use ve_gpu::srgb_to_linear;

pub const MAX_LIGHTS: usize = 8;
pub const MAX_MAPS: usize = 16;
pub const MAP_SIZE: u32 = 2048;
/// Tangent of the radius of a directional light in the sky. Wider than the sun, closer to a studio.
const SUN_SIZE: f32 = 0.03;
/// Radius of point and spot lights, metres.
const BULB: f32 = 0.05;
/// Half of a side of a point light's cube, a bit over 45° so that blurring never leaves the map.
const POINT_TAN: f32 = 1.06;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
pub struct GpuLight {
    pub pos: Vec4,
    pub dir: Vec4,
    pub color: Vec4,
    pub shadow: Vec4,
    pub more: Vec4,
}

/// What matters about the geometry to place the maps.
pub struct Extent {
    /// Things that throw a shadow.
    pub casters: Aabb,
    /// Everything that may receive one.
    pub all: Aabb,
    /// Corners of what the camera sees, cut at the end of the scene.
    pub frustum: [Vec3; 8],
}

/// Depth 0 at `near`, 1 at `far`, looking along `dir`.
fn projector(pos: Vec3, dir: Vec3, tan: f32, near: f32, far: f32) -> Mat4 {
    let a = far / (far - near);
    let p = Mat4::from_cols(
        Vec4::new(1.0 / tan, 0.0, 0.0, 0.0),
        Vec4::new(0.0, 1.0 / tan, 0.0, 0.0),
        Vec4::new(0.0, 0.0, -a, -1.0),
        Vec4::new(0.0, 0.0, -a * near, 0.0),
    );
    let up = if dir.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
    p * glam::camera::rh::view::look_to_mat4(pos, dir, up)
}

/// Square map over the casters the camera can see. Returns matrix, width and depth range.
fn directional(to_light: Vec3, e: &Extent) -> (Mat4, f32, f32) {
    let view = glam::camera::rh::view::look_to_mat4(
        Vec3::ZERO,
        -to_light,
        if to_light.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y },
    );
    let c = e.casters.transformed(&view);
    let seen = Aabb::of(e.frustum.map(|p| view.transform_point3(p)));
    let (mut lo, mut hi) = (c.min.max(seen.min).truncate(), c.max.min(seen.max).truncate());
    if lo.cmpge(hi).any() {
        (lo, hi) = (c.min.truncate(), c.max.truncate());
    }
    // Sizes in steps and whole texels, so that edges do not crawl while the camera moves.
    let w = ((hi - lo).max_element().max(1e-3) * 1.08).log2();
    let w = ((w * 4.0).ceil() / 4.0).exp2();
    let texel = w / MAP_SIZE as f32;
    let mid: Vec2 = (((lo + hi) * 0.5) / texel).round() * texel;
    let all = e.all.union(e.casters).transformed(&view);
    let pad = (all.max.z - all.min.z).max(1e-3) * 0.01;
    let (near, far) = (-(all.max.z + pad), -(all.min.z - pad));
    let h = w * 0.5;
    let p = Mat4::from_cols(
        Vec4::new(1.0 / h, 0.0, 0.0, 0.0),
        Vec4::new(0.0, 1.0 / h, 0.0, 0.0),
        Vec4::new(0.0, 0.0, -1.0 / (far - near), 0.0),
        Vec4::new(-mid.x / h, -mid.y / h, -near / (far - near), 1.0),
    );
    (p * view, w, far - near)
}

/// Lights that are on, and the matrices of the maps to draw.
pub fn lights(scene: &Scene3D, t: Time, e: &Extent) -> (Vec<GpuLight>, Vec<Mat4>) {
    let (mut out, mut maps) = (vec![], vec![]);
    for n in scene.nodes.iter().filter(|n| is_shown(scene, n)) {
        let NodeKind::Light(l) = &n.kind else { continue };
        let k = l.intensity.at(t);
        if k <= 0.0 || out.len() == MAX_LIGHTS {
            continue;
        }
        let m = scene.world_matrix(n.id, t);
        let (pos, to_light) = (m.w_axis.truncate(), m.z_axis.truncate().normalize_or(Vec3::Y));
        let [r, g, b] = l.color.at(t).map(|c| srgb_to_linear(c) * k);
        let half = (l.angle.clamp(1.0, 170.0) * 0.5).to_radians();
        let inner = (half * (1.0 - l.softness.clamp(0.0, 1.0))).min(half - 0.004);
        let mut g = GpuLight {
            pos: pos.extend(match l.kind {
                LightKind::Directional => 0.0,
                LightKind::Point => 1.0,
                LightKind::Spot => 2.0,
            }),
            dir: to_light.extend(half.cos()),
            color: Vec4::new(r, g, b, inner.cos()),
            shadow: Vec4::new(-1.0, 0.0, 0.0, 0.0),
            more: Vec4::ZERO,
        };
        let need = if l.kind == LightKind::Point { 6 } else { 1 };
        if l.shadows && !e.casters.is_empty() && maps.len() + need <= MAX_MAPS {
            let first = maps.len() as f32;
            if l.kind == LightKind::Directional {
                let (vp, width, range) = directional(to_light, e);
                maps.push(vp);
                g.shadow = Vec4::new(first, SUN_SIZE, range / width, 0.0);
                g.more.x = width;
            } else {
                let far =
                    e.all.union(e.casters).corners().map(|c| c.distance(pos)).into_iter().fold(0.1, f32::max)
                        * 1.05;
                let near = (pos.distance(pos.clamp(e.casters.min, e.casters.max)) * 0.9)
                    .clamp(far * 0.002, far * 0.5);
                let tan = if l.kind == LightKind::Spot { (half * 1.06).min(1.5).tan() } else { POINT_TAN };
                if l.kind == LightKind::Spot {
                    maps.push(projector(pos, -to_light, tan, near, far));
                } else {
                    for d in [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z] {
                        maps.push(projector(pos, d, tan, near, far));
                    }
                }
                g.shadow = Vec4::new(first, BULB, near, 0.0);
                g.more = Vec4::new(far, tan, 0.0, 0.0);
            }
        }
        out.push(g);
    }
    (out, maps)
}
