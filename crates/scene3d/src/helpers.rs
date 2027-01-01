//! Lines that show cameras, lights and shadow catchers while editing.
use crate::{library::is_shown, view::SceneView};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use std::f32::consts::TAU;
use ve_core::{LightKind, NodeKind};

/// Thickness in pixels goes in `a.w`. Colour is linear and premultiplied.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Line {
    a: Vec4,
    b: Vec4,
    color: Vec4,
}

struct Pen<'a> {
    out: &'a mut Vec<Line>,
    m: Mat4,
    color: Vec4,
    width: f32,
}
impl Pen<'_> {
    fn line(&mut self, a: Vec3, b: Vec3) {
        self.out.push(Line {
            a: self.m.transform_point3(a).extend(self.width),
            b: self.m.transform_point3(b).extend(0.0),
            color: self.color,
        });
    }
    fn circle(&mut self, c: Vec3, x: Vec3, y: Vec3) {
        const N: usize = 40;
        let p = |i: usize| {
            let (s, k) = (i as f32 / N as f32 * TAU).sin_cos();
            c + x * k + y * s
        };
        for i in 0..N {
            self.line(p(i), p(i + 1));
        }
    }
}

pub fn lines(view: &SceneView) -> Vec<Line> {
    let mut out = vec![];
    let cam = view.resolved_camera();
    let eye = cam.cam_to_world.w_axis.truncate();
    let selected = view.editor.and_then(|e| e.selected);
    for n in view.scene.nodes.iter().filter(|n| is_shown(view.scene, n)) {
        let hot = selected.is_some_and(|s| view.scene.is_ancestor(s, n.id));
        let world = view.scene.world_matrix(n.id, view.time);
        let pos = world.w_axis.truncate();
        // Same size on screen at any distance: about a thirtieth of the height.
        let k = (pos - eye).length() * (cam.fov.to_radians() * 0.5).tan() / 15.0;
        let (_, r, _) = world.to_scale_rotation_translation();
        let place = |r| Mat4::from_rotation_translation(r, pos);
        let pick = |c: [f32; 3]| {
            if hot { Vec4::new(1.0, 0.3, 0.02, 1.0) } else { (Vec3::from(c) * 0.9).extend(0.9) }
        };
        let mut pen =
            Pen { out: &mut out, m: place(r), color: Vec4::ONE, width: if hot { 2.0 } else { 1.4 } };
        match &n.kind {
            NodeKind::Light(l) => {
                pen.color = pick([1.0, 0.72, 0.2]);
                match l.kind {
                    LightKind::Directional => {
                        pen.circle(Vec3::ZERO, Vec3::X * k, Vec3::Y * k);
                        for i in 0..8 {
                            let (s, c) = (i as f32 / 8.0 * TAU).sin_cos();
                            let d = Vec3::new(c, s, 0.0);
                            pen.line(d * k * 1.3, d * k * 1.8);
                        }
                        let end = Vec3::NEG_Z * k * 7.0;
                        pen.line(Vec3::NEG_Z * k, end);
                        for d in [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y] {
                            pen.line(end, end + Vec3::Z * k + d * k * 0.5);
                        }
                    }
                    LightKind::Point => {
                        pen.m = Mat4::from_translation(pos);
                        for (x, y) in [(Vec3::X, Vec3::Y), (Vec3::Y, Vec3::Z), (Vec3::Z, Vec3::X)] {
                            pen.circle(Vec3::ZERO, x * k, y * k);
                        }
                        for d in [Vec3::X, Vec3::Y, Vec3::Z] {
                            pen.line(d * k * 1.3, d * k * 1.9);
                            pen.line(-d * k * 1.3, -d * k * 1.9);
                        }
                    }
                    LightKind::Spot => {
                        let (len, t) = (k * 12.0, (l.angle.clamp(1.0, 170.0) * 0.5).to_radians());
                        let (radius, depth) = (len * t.sin(), -len * t.cos());
                        pen.circle(Vec3::Z * depth, Vec3::X * radius, Vec3::Y * radius);
                        pen.circle(Vec3::ZERO, Vec3::X * k * 0.5, Vec3::Y * k * 0.5);
                        for d in [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y] {
                            pen.line(Vec3::ZERO, d * radius + Vec3::Z * depth);
                        }
                    }
                }
            }
            NodeKind::Camera(c) => {
                // Nobody wants to see the camera they are looking through.
                if view.camera.is_none() && view.scene.camera == Some(n.id) {
                    continue;
                }
                if view.scene.camera == Some(n.id)
                    && let Some((m, _)) = view.scene.active_camera(view.time)
                {
                    pen.m = m;
                }
                pen.color = pick([0.35, 0.65, 1.0]);
                let (d, t) = (k * 6.0, (c.fov.at(view.time).clamp(0.5, 175.0) * 0.5).to_radians().tan());
                let (h, w) = (d * t, d * t * view.size.0 as f32 / view.size.1.max(1) as f32);
                let q =
                    [Vec3::new(-w, h, -d), Vec3::new(w, h, -d), Vec3::new(w, -h, -d), Vec3::new(-w, -h, -d)];
                for i in 0..4 {
                    pen.line(Vec3::ZERO, q[i]);
                    pen.line(q[i], q[(i + 1) % 4]);
                }
                let top = [
                    Vec3::new(-w * 0.35, h * 1.12, -d),
                    Vec3::new(w * 0.35, h * 1.12, -d),
                    Vec3::new(0.0, h * 1.55, -d),
                ];
                for i in 0..3 {
                    pen.line(top[i], top[(i + 1) % 3]);
                }
            }
            NodeKind::ShadowCatcher { .. } => {
                pen.m = world;
                pen.color = pick([0.5, 0.5, 0.55]) * if hot { 1.0 } else { 0.6 };
                let q = [
                    Vec3::new(-0.5, 0.0, -0.5),
                    Vec3::new(0.5, 0.0, -0.5),
                    Vec3::new(0.5, 0.0, 0.5),
                    Vec3::new(-0.5, 0.0, 0.5),
                ];
                for i in 0..4 {
                    pen.line(q[i], q[(i + 1) % 4]);
                }
            }
            NodeKind::Empty if hot => {
                pen.color = pick([1.0; 3]);
                for d in [Vec3::X, Vec3::Y, Vec3::Z] {
                    pen.line(-d * k, d * k);
                }
            }
            _ => {}
        }
    }
    out
}
