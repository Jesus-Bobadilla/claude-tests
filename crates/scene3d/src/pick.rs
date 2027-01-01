//! What is under the mouse, and the meshes the texture editor paints on.
use crate::{
    library::is_shown,
    model::*,
    renderer::SceneRenderer,
    view::{SceneView, pixel_ray, world_to_pixel},
};
use anyhow::Result;
use glam::{Mat4, Vec2, Vec3};
use rayon::prelude::*;
use std::{path::Path, sync::Arc};
use ve_core::*;

/// Nearest surface at a pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PickHit {
    pub node: NodeId,
    /// Index in the model's material list; 0 for shapes, lights and cameras.
    pub material: usize,
    /// Index in the [`PaintMesh`] of this node and material.
    pub triangle: usize,
    /// As a painted texture is read: (0, 0) is the top left corner.
    pub uv: Vec2,
    /// In the world.
    pub position: Vec3,
    /// In the world, unit length, smoothed, towards the viewer.
    pub normal: Vec3,
    /// Metres from the camera.
    pub distance: f32,
}

/// All the triangles of a node with one material, in the rest pose.
#[derive(Clone, Debug)]
pub struct PaintMesh {
    /// Model space.
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<Vec2>,
    pub indices: Vec<u32>,
    /// From model space to the world at time zero. For another time use `scene.world_matrix(node, t)`.
    pub to_world: Mat4,
}

/// Distance along the ray and weights of the second and third corner.
fn ray_triangle(o: Vec3, d: Vec3, [a, b, c]: [Vec3; 3], both_sides: bool) -> Option<(f32, Vec2)> {
    let (e1, e2) = (b - a, c - a);
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det == 0.0 || (det < 0.0 && !both_sides) {
        return None;
    }
    let s = o - a;
    let u = s.dot(p) / det;
    let q = s.cross(e1);
    let v = d.dot(q) / det;
    let t = e2.dot(q) / det;
    (u >= -1e-6 && v >= -1e-6 && u + v <= 1.0 + 1e-6 && t > 0.0).then_some((t, Vec2::new(u, v)))
}

impl SceneRenderer {
    /// What is seen at a pixel. Textures are not looked at: the holes of a cut-out leaf are still a leaf.
    /// With an editor overlay, lights and cameras can be picked by their icons, and shadow catchers where there is nothing else.
    pub fn pick(&mut self, view: &SceneView, pixel: Vec2) -> Option<PickHit> {
        let (o, d) = pixel_ray(view, pixel);
        let cam = view.resolved_camera();
        // Depth limits are planes, distances are along the ray.
        let slant = d.dot(-cam.cam_to_world.z_axis.truncate());
        let (near, far) = (cam.near / slant, cam.far / slant);
        if view.editor.is_some_and(|e| e.show_helpers)
            && let Some(h) = self.pick_icon(view, pixel)
        {
            return Some(h);
        }
        let (mut best, mut catcher): (Option<PickHit>, Option<PickHit>) = (None, None);
        for item in self.lib.items(view.project, view.scene, view.time) {
            if item.catcher.is_some() && view.editor.is_none() {
                continue;
            }
            let inv = item.world.inverse();
            if !inv.is_finite() {
                continue;
            }
            let (lo, ld) = (inv.transform_point3(o), inv.transform_vector3(d));
            for (i, part) in item.model.parts.iter().enumerate() {
                let prim = &item.model.prims[part.prim];
                let Some((m, _)) = item.material(prim.material) else { continue };
                let joints = item.model.joint_matrices(part, &item.pose);
                let limit = if item.catcher.is_some() { far } else { best.map_or(far, |b| b.distance) };
                if item
                    .model
                    .part_bounds(part, &item.pose, joints.as_deref())
                    .ray(lo, ld.recip())
                    .is_none_or(|t| t > limit)
                {
                    continue;
                }
                let both = m.double_sided || item.catcher.is_some();
                let bent = joints.is_some() || !item.model.active_morphs(part, &item.pose).is_empty();
                // Rays are not normalised in local space, so distances stay those of the world.
                let (hit, place) = if bent {
                    let v = item.model.deform(part, &item.pose);
                    let hit = (0..prim.indices.len() / 3)
                        .into_par_iter()
                        .with_min_len(2048)
                        .filter_map(|k| {
                            let (d, w) = ray_triangle(lo, ld, prim.tri(k).map(|i| v[i].0), both)
                                .filter(|h| h.0 >= near && h.0 <= limit)?;
                            Some((d, k, w))
                        })
                        .min_by(|a, b| a.0.total_cmp(&b.0));
                    (hit.map(|(t, k, w)| (t, k, w, prim.tri(k).map(|i| v[i].1))), item.world)
                } else {
                    let place = item.world * item.pose.globals[part.node];
                    let inv = place.inverse();
                    if !inv.is_finite() {
                        continue;
                    }
                    let (lo, ld) = (inv.transform_point3(o), inv.transform_vector3(d));
                    // The outside stays the outside in local space, even when the world mirrors it.
                    let hit = prim.bvh().nearest(lo, ld, |k| {
                        ray_triangle(lo, ld, prim.tri(k).map(|i| prim.verts[i].p()), both)
                            .filter(|h| h.0 >= near && h.0 <= limit)
                    });
                    (
                        hit.map(|(t, k, w)| (t, k, w, prim.tri(k).map(|i| Vec3::from(prim.verts[i].normal)))),
                        place,
                    )
                };
                let Some((distance, k, w, normals)) = hit else { continue };
                let mix = |v: [Vec3; 3]| v[0] * (1.0 - w.x - w.y) + v[1] * w.x + v[2] * w.y;
                let uv = prim.tri(k).map(|i| Vec2::from(prim.verts[i].uv));
                let n = (normal_matrix(&place) * mix(normals)).normalize_or(-d);
                let before: usize = item.model.parts[..i]
                    .iter()
                    .map(|p| &item.model.prims[p.prim])
                    .filter(|p| p.material == prim.material)
                    .map(|p| p.indices.len() / 3)
                    .sum();
                let hit = PickHit {
                    node: item.node.id,
                    material: prim.material,
                    triangle: before + k,
                    uv: uv[0] * (1.0 - w.x - w.y) + uv[1] * w.x + uv[2] * w.y,
                    position: o + d * distance,
                    normal: if n.dot(d) > 0.0 && both { -n } else { n },
                    distance,
                };
                let slot = if item.catcher.is_some() { &mut catcher } else { &mut best };
                if slot.is_none_or(|b| distance < b.distance) {
                    *slot = Some(hit);
                }
            }
        }
        best.or(catcher)
    }
    fn pick_icon(&self, view: &SceneView, pixel: Vec2) -> Option<PickHit> {
        let (eye, _) = pixel_ray(view, pixel);
        let reach = (view.size.1 as f32 / 30.0).clamp(8.0, 24.0);
        view.scene
            .nodes
            .iter()
            .filter(|n| is_shown(view.scene, n))
            .filter_map(|n| {
                match n.kind {
                    NodeKind::Light(_) => {}
                    NodeKind::Camera(_) if view.camera.is_some() || view.scene.camera != Some(n.id) => {}
                    _ => return None,
                }
                let position = view.scene.world_matrix(n.id, view.time).w_axis.truncate();
                let off = world_to_pixel(view, position)?.distance(pixel);
                (off < reach).then(|| {
                    (
                        off,
                        PickHit {
                            node: n.id,
                            material: 0,
                            triangle: 0,
                            uv: Vec2::ZERO,
                            position,
                            normal: (eye - position).normalize_or(Vec3::Y),
                            distance: eye.distance(position),
                        },
                    )
                })
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| x.1)
    }

    /// Reads a model file, or takes it from memory, and describes it. Errors are in Spanish.
    pub fn model_info(&mut self, path: &Path) -> Result<Arc<ModelInfo>> {
        self.lib.models.load(path)
    }

    /// The surface of one material of a node, to paint on it. `None` if there is no such mesh.
    pub fn paint_mesh(
        &mut self,
        project: &Project,
        scene: &Scene3D,
        node: NodeId,
        material: usize,
    ) -> Option<Arc<PaintMesh>> {
        let node = scene.node(node)?;
        let mut item = self.lib.item(project, scene, node, Time::ZERO).filter(|i| i.catcher.is_none())?;
        item.pose = item.model.pose(None);
        let mut m = PaintMesh {
            positions: vec![],
            normals: vec![],
            uvs: vec![],
            indices: vec![],
            to_world: item.world,
        };
        for part in &item.model.parts {
            let prim = &item.model.prims[part.prim];
            if prim.material != material {
                continue;
            }
            let first = m.positions.len() as u32;
            let (p, n): (Vec<_>, Vec<_>) = item.model.deform(part, &item.pose).into_iter().unzip();
            m.positions.extend(p);
            m.normals.extend(n);
            m.uvs.extend(prim.verts.iter().map(|v| Vec2::from(v.uv)));
            m.indices.extend(prim.indices.iter().map(|i| i + first));
        }
        (!m.indices.is_empty()).then(|| Arc::new(m))
    }

    /// World box of a node with everything under it, or of the whole scene, to frame it. Empty if nothing has a shape.
    pub fn bounds(&mut self, project: &Project, scene: &Scene3D, node: Option<NodeId>, t: Time) -> Aabb {
        self.lib
            .items(project, scene, t)
            .iter()
            .filter(|i| i.catcher.is_none() && node.is_none_or(|n| scene.is_ancestor(n, i.node.id)))
            .fold(Aabb::EMPTY, |b, i| b.union(i.bounds()))
    }
}
