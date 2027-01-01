//! What every file format and every basic shape is turned into, and how it is posed.
use crate::bvh::Bvh;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3, Vec4};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, OnceLock},
};
use ve_core::{Material, Time};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub tangent: [f32; 4],
    pub uv: [f32; 2],
    pub uv1: [f32; 2],
    /// Linear, normalised to 16 bits.
    pub color: [u16; 4],
    pub joints: [u16; 4],
    pub weights: [f32; 4],
}
impl Default for Vertex {
    fn default() -> Self {
        Self { color: [u16::MAX; 4], ..Self::zeroed() }
    }
}
impl Vertex {
    pub fn new(pos: Vec3, normal: Vec3, uv: [f32; 2]) -> Self {
        Self { pos: pos.into(), normal: normal.into(), uv, ..Default::default() }
    }
    pub fn p(&self) -> Vec3 {
        self.pos.into()
    }
}

/// Axis aligned box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}
impl Aabb {
    /// Holds nothing; joining it with something gives that something.
    pub const EMPTY: Self = Self { min: Vec3::INFINITY, max: Vec3::NEG_INFINITY };
    /// The smallest box with all the points.
    pub fn of(points: impl IntoIterator<Item = Vec3>) -> Self {
        points.into_iter().fold(Self::EMPTY, |b, p| b.with(p))
    }
    /// Grown to hold a point.
    pub fn with(self, p: Vec3) -> Self {
        Self { min: self.min.min(p), max: self.max.max(p) }
    }
    /// Grown to hold another box.
    pub fn union(self, o: Self) -> Self {
        Self { min: self.min.min(o.min), max: self.max.max(o.max) }
    }
    /// True for [`Aabb::EMPTY`]; a flat box or a point is not empty.
    pub fn is_empty(&self) -> bool {
        self.min.cmpgt(self.max).any()
    }
    /// Middle point. Means nothing if empty.
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
    /// Zero if empty.
    pub fn size(&self) -> Vec3 {
        if self.is_empty() { Vec3::ZERO } else { self.max - self.min }
    }
    /// The eight corners.
    pub fn corners(&self) -> [Vec3; 8] {
        std::array::from_fn(|i| {
            Vec3::new(
                if i & 1 == 0 { self.min.x } else { self.max.x },
                if i & 2 == 0 { self.min.y } else { self.max.y },
                if i & 4 == 0 { self.min.z } else { self.max.z },
            )
        })
    }
    /// Box around this one after moving it.
    pub fn transformed(&self, m: &Mat4) -> Self {
        if self.is_empty() { *self } else { Self::of(self.corners().map(|c| m.transform_point3(c))) }
    }
    /// Distance along the ray to the box, 0 from inside.
    pub fn ray(&self, o: Vec3, inv: Vec3) -> Option<f32> {
        let (a, b) = ((self.min - o) * inv, (self.max - o) * inv);
        let (near, far) = (a.min(b).max_element().max(0.0), a.max(b).min_element());
        (near <= far).then_some(near)
    }
}

/// Triangles that share a material.
pub struct Prim {
    pub verts: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// Per target, per vertex: position and normal offsets.
    pub morphs: Vec<Vec<[[f32; 4]; 2]>>,
    pub material: usize,
    /// Rest pose, before morphs.
    pub bounds: Aabb,
    /// Box of the vertices each joint moves, to bound a skinned mesh without touching its vertices.
    pub joint_bounds: Vec<(u16, Aabb)>,
    pub bvh: OnceLock<Bvh>,
}
impl Prim {
    pub fn tri(&self, i: usize) -> [usize; 3] {
        std::array::from_fn(|k| self.indices[i * 3 + k] as usize)
    }
    pub fn bvh(&self) -> &Bvh {
        self.bvh.get_or_init(|| {
            Bvh::build(self.indices.len() / 3, |i| Aabb::of(self.tri(i).map(|v| self.verts[v].p())))
        })
    }
}

pub struct ModelTreeNode {
    pub parent: Option<usize>,
    pub t: Vec3,
    pub r: Quat,
    pub s: Vec3,
    pub weights: Vec<f32>,
}
impl Default for ModelTreeNode {
    fn default() -> Self {
        Self { parent: None, t: Vec3::ZERO, r: Quat::IDENTITY, s: Vec3::ONE, weights: vec![] }
    }
}

/// A primitive placed in the file's tree.
pub struct Part {
    pub node: usize,
    pub prim: usize,
    pub skin: Option<usize>,
}

pub struct Skin {
    pub joints: Vec<usize>,
    pub inverse_bind: Vec<Mat4>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Path {
    Translation,
    Rotation,
    Scale,
    Weights,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Curve {
    Step,
    Linear,
    Cubic,
}

pub struct Channel {
    pub node: usize,
    pub path: Path,
    pub curve: Curve,
    pub times: Vec<f32>,
    /// Flat; cubic stores in-tangent, value, out-tangent per key.
    pub values: Vec<f32>,
}
impl Channel {
    /// Numbers per key.
    pub fn width(&self) -> usize {
        let n = self.times.len() * if self.curve == Curve::Cubic { 3 } else { 1 };
        self.values.len().checked_div(n).unwrap_or(0)
    }
    pub fn sample(&self, t: f32) -> Vec<f32> {
        let w = self.width();
        if w == 0 {
            return vec![];
        }
        let cubic = self.curve == Curve::Cubic;
        let at = |k: usize, part: usize| {
            let i = if cubic { k * 3 + part } else { k } * w;
            &self.values[i..i + w]
        };
        let n = self.times.len();
        let i = self.times.partition_point(|x| *x <= t);
        if i == 0 {
            return at(0, 1).to_vec();
        }
        if i == n || self.curve == Curve::Step {
            return at(i - 1, 1).to_vec();
        }
        let (t0, t1) = (self.times[i - 1], self.times[i]);
        let (d, k) = (t1 - t0, ((t - t0) / (t1 - t0)).clamp(0.0, 1.0));
        let (a, b) = (at(i - 1, 1), at(i, 1));
        let mut out: Vec<f32> = if cubic {
            let (k2, k3) = (k * k, k * k * k);
            let (out_a, in_b) = (at(i - 1, 2), at(i, 0));
            (0..w)
                .map(|j| {
                    (2.0 * k3 - 3.0 * k2 + 1.0) * a[j]
                        + d * (k3 - 2.0 * k2 + k) * out_a[j]
                        + (3.0 * k2 - 2.0 * k3) * b[j]
                        + d * (k3 - k2) * in_b[j]
                })
                .collect()
        } else if self.path == Path::Rotation && w == 4 {
            Quat::from_slice(a).slerp(Quat::from_slice(b), k).to_array().to_vec()
        } else {
            (0..w).map(|j| a[j] + (b[j] - a[j]) * k).collect()
        };
        if self.path == Path::Rotation && w == 4 {
            out = Quat::from_slice(&out).normalize().to_array().to_vec();
        }
        out
    }
}
pub struct FileAnimation {
    pub name: String,
    pub duration: f32,
    pub channels: Vec<Channel>,
}

#[derive(Clone, Debug)]
pub enum ImageSource {
    Bytes(Arc<[u8]>),
    File(PathBuf),
    /// Separate grey pictures joined the glTF way: green = roughness, blue = metal. Indices into the image list.
    Pack {
        rough: Option<usize>,
        metal: Option<usize>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Alpha {
    #[default]
    Opaque,
    Mask,
    Blend,
}

/// How one texture is read. `xf` is the 2×3 matrix applied to the coordinates, by rows.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Slot {
    pub uv_set: u32,
    pub xf: [f32; 6],
    pub wrap: [wgpu::AddressMode; 2],
}
impl Default for Slot {
    fn default() -> Self {
        Self { uv_set: 0, xf: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0], wrap: [wgpu::AddressMode::Repeat; 2] }
    }
}

pub const BASE: usize = 0;
pub const METAL_ROUGH: usize = 1;
pub const NORMAL: usize = 2;
pub const EMISSIVE: usize = 3;
pub const OCCLUSION: usize = 4;

/// The editable material plus what the document model has no field for.
#[derive(Clone, Debug, Default)]
pub struct FileMaterial {
    pub mat: Material,
    pub slots: [Slot; 5],
    pub occlusion: Option<usize>,
    pub occlusion_strength: f32,
    pub normal_scale: f32,
    pub alpha: Alpha,
    pub cutoff: f32,
}
impl FileMaterial {
    pub fn new(mat: Material) -> Self {
        Self { mat, occlusion_strength: 1.0, normal_scale: 1.0, cutoff: 0.5, ..Default::default() }
    }
}

/// What the interface shows about a model file.
#[derive(Clone, Debug, Default)]
pub struct ModelInfo {
    /// As read from the file. Textures are `TextureRef::Embedded`, also when they are separate files.
    pub materials: Vec<Material>,
    /// Name and length.
    pub animations: Vec<(String, Time)>,
    /// Metres, in the rest pose.
    pub size: Vec3,
    pub triangles: usize,
    /// Every part has texture coordinates, so it can be painted.
    pub has_uv: bool,
    /// Things in the file that are not shown as its author intended. In Spanish.
    pub warnings: Vec<String>,
}

#[derive(Default)]
pub struct Model {
    /// Parents come before their children.
    pub nodes: Vec<ModelTreeNode>,
    pub prims: Vec<Prim>,
    pub parts: Vec<Part>,
    pub skins: Vec<Skin>,
    pub materials: Vec<FileMaterial>,
    pub images: Vec<ImageSource>,
    pub animations: Vec<FileAnimation>,
    pub info: Arc<ModelInfo>,
}

/// State of the file's tree at one instant.
pub struct Pose {
    pub globals: Vec<Mat4>,
    pub weights: Vec<Vec<f32>>,
}

impl Model {
    /// One mesh, one material.
    pub fn single(prim: Prim, mat: Material) -> Self {
        Self {
            nodes: vec![Default::default()],
            parts: vec![Part { node: 0, prim: 0, skin: None }],
            prims: vec![prim],
            materials: vec![FileMaterial::new(mat)],
            ..Default::default()
        }
    }
    pub fn pose(&self, anim: Option<(usize, f32)>) -> Pose {
        let mut trs: Vec<(Vec3, Quat, Vec3)> = self.nodes.iter().map(|n| (n.t, n.r, n.s)).collect();
        let mut weights: Vec<Vec<f32>> = self.nodes.iter().map(|n| n.weights.clone()).collect();
        if let Some((a, t)) = anim.and_then(|(i, t)| Some((self.animations.get(i)?, t))) {
            for c in &a.channels {
                let v = c.sample(t);
                match (c.path, v.len()) {
                    (Path::Translation, 3) => trs[c.node].0 = Vec3::from_slice(&v),
                    (Path::Scale, 3) => trs[c.node].2 = Vec3::from_slice(&v),
                    (Path::Rotation, 4) => trs[c.node].1 = Quat::from_slice(&v),
                    (Path::Weights, _) => {
                        let w = &mut weights[c.node];
                        for (w, v) in w.iter_mut().zip(v) {
                            *w = v;
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut globals: Vec<Mat4> = Vec::with_capacity(trs.len());
        for (n, (t, r, s)) in self.nodes.iter().zip(trs) {
            let m = Mat4::from_scale_rotation_translation(s, r, t);
            globals.push(n.parent.map_or(m, |p| globals[p] * m));
        }
        Pose { globals, weights }
    }
    /// From bind space to model space, one per joint.
    pub fn joint_matrices(&self, part: &Part, pose: &Pose) -> Option<Vec<Mat4>> {
        let s = &self.skins[part.skin?];
        Some(s.joints.iter().zip(&s.inverse_bind).map(|(j, b)| pose.globals[*j] * *b).collect())
    }
    /// Morph weights of a part that really do something: index and amount.
    pub fn active_morphs(&self, part: &Part, pose: &Pose) -> Vec<(usize, f32)> {
        let n = self.prims[part.prim].morphs.len();
        pose.weights[part.node].iter().copied().enumerate().take(n).filter(|(_, w)| w.abs() > 1e-5).collect()
    }
    /// Box in model space, never smaller than the posed part.
    pub fn part_bounds(&self, part: &Part, pose: &Pose, joints: Option<&[Mat4]>) -> Aabb {
        let p = &self.prims[part.prim];
        let mut grow = Vec3::ZERO;
        for (i, w) in self.active_morphs(part, pose) {
            grow += w.abs()
                * p.morphs[i].iter().fold(Vec3::ZERO, |m, d| m.max(Vec4::from(d[0]).truncate().abs()));
        }
        let fat = |b: Aabb| Aabb { min: b.min - grow, max: b.max + grow };
        match joints {
            Some(j) => p
                .joint_bounds
                .iter()
                .filter_map(|(i, b)| Some(fat(*b).transformed(j.get(*i as usize)?)))
                .fold(Aabb::EMPTY, Aabb::union),
            None => fat(p.bounds).transformed(&pose.globals[part.node]),
        }
    }
    /// The same the vertex shader does, for picking and painting. Positions and normals in model space.
    pub fn deform(&self, part: &Part, pose: &Pose) -> Vec<(Vec3, Vec3)> {
        let p = &self.prims[part.prim];
        let joints = self.joint_matrices(part, pose);
        let morphs = self.active_morphs(part, pose);
        let rigid = pose.globals[part.node];
        p.verts
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let (mut pos, mut nor) = (v.p(), Vec3::from(v.normal));
                for (m, w) in &morphs {
                    let d = p.morphs[*m][i];
                    pos += Vec4::from(d[0]).truncate() * *w;
                    nor += Vec4::from(d[1]).truncate() * *w;
                }
                let m = match &joints {
                    Some(j) => (0..4).fold(Mat4::ZERO, |a, k| {
                        a + j.get(v.joints[k] as usize).copied().unwrap_or(Mat4::IDENTITY) * v.weights[k]
                    }),
                    None => rigid,
                };
                (m.transform_point3(pos), normal_matrix(&m) * nor)
            })
            .map(|(p, n)| (p, n.normalize_or_zero()))
            .collect()
    }
}

/// Cofactor matrix: right for normals under any scale, also mirrored, up to length.
pub fn normal_matrix(m: &Mat4) -> glam::Mat3 {
    let (a, b, c) = (m.x_axis.truncate(), m.y_axis.truncate(), m.z_axis.truncate());
    glam::Mat3::from_cols(b.cross(c), c.cross(a), a.cross(b)) * m.determinant().signum()
}

/// Loose mesh data as it comes from a file.
#[derive(Default)]
pub struct RawMesh {
    pub verts: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub morphs: Vec<Vec<[[f32; 4]; 2]>>,
    pub material: usize,
    pub has_normals: bool,
    pub has_tangents: bool,
    /// UV set the normal map uses.
    pub tangent_uv: u32,
    /// Largest angle between faces that still look like one smooth surface, when normals are missing. Degrees.
    pub crease: f32,
    pub skinned: bool,
}
impl RawMesh {
    fn pick(&mut self, from: &[u32]) {
        self.verts = from.iter().map(|i| self.verts[*i as usize]).collect();
        for m in &mut self.morphs {
            *m = from.iter().map(|i| m[*i as usize]).collect();
        }
    }
    /// Join vertices that are equal in everything.
    pub fn weld(&mut self) {
        let mut seen: HashMap<Vec<u8>, u32> = HashMap::with_capacity(self.verts.len());
        let (mut keep, mut map) = (Vec::new(), Vec::with_capacity(self.verts.len()));
        for (i, v) in self.verts.iter().enumerate() {
            let mut key = bytemuck::bytes_of(v).to_vec();
            for m in &self.morphs {
                key.extend_from_slice(bytemuck::bytes_of(&m[i]));
            }
            map.push(*seen.entry(key).or_insert_with(|| {
                keep.push(i as u32);
                keep.len() as u32 - 1
            }));
        }
        self.pick(&keep);
        for i in &mut self.indices {
            *i = map[*i as usize];
        }
    }
    fn face_normal(&self, t: &[u32]) -> Vec3 {
        let [a, b, c] = [0, 1, 2].map(|k| self.verts[t[k] as usize].p());
        (b - a).cross(c - a)
    }
    fn make_normals(&mut self) {
        // Every corner gets its own vertex first; equal ones are joined again at the end.
        let idx = std::mem::take(&mut self.indices);
        self.pick(&idx);
        self.indices = (0..idx.len() as u32).collect();
        let faces: Vec<Vec3> = self.indices.as_chunks::<3>().0.iter().map(|t| self.face_normal(t)).collect();
        if self.crease <= 0.0 {
            for (i, v) in self.verts.iter_mut().enumerate() {
                v.normal = faces[i / 3].normalize_or(Vec3::Y).into();
            }
        } else {
            let key = |v: &Vertex| v.pos.map(|x| (x + 0.0).to_bits());
            let mut around: HashMap<[u32; 3], Vec<u32>> = HashMap::new();
            for (i, v) in self.verts.iter().enumerate() {
                around.entry(key(v)).or_default().push(i as u32 / 3);
            }
            let limit = self.crease.to_radians().cos();
            for (i, v) in self.verts.iter_mut().enumerate() {
                let own = faces[i / 3].normalize_or_zero();
                let n: Vec3 = around[&key(v)]
                    .iter()
                    .map(|f| faces[*f as usize])
                    .filter(|f| f.normalize_or_zero().dot(own) >= limit)
                    .sum();
                v.normal = n.normalize_or(own.normalize_or(Vec3::Y)).into();
            }
        }
        self.weld();
    }
    /// Close to MikkTSpace: angle weighted, and mirrored UVs do not share vertices with the others.
    fn make_tangents(&mut self) {
        let n = self.verts.len();
        let uv = |v: &Vertex| glam::Vec2::from(if self.tangent_uv == 1 { v.uv1 } else { v.uv });
        // Two sums per vertex, one for each handedness.
        let mut sums = vec![[Vec3::ZERO; 2]; n];
        let mut side = vec![0u8; self.indices.len() / 3];
        for (f, t) in self.indices.as_chunks::<3>().0.iter().enumerate() {
            let v = [0, 1, 2].map(|k| &self.verts[t[k] as usize]);
            let (e1, e2) = (v[1].p() - v[0].p(), v[2].p() - v[0].p());
            let (d1, d2) = (uv(v[1]) - uv(v[0]), uv(v[2]) - uv(v[0]));
            let det = d1.x * d2.y - d2.x * d1.y;
            if det.abs() < 1e-20 {
                continue;
            }
            let tan = ((e1 * d2.y - e2 * d1.y) * det.signum()).normalize_or_zero();
            // v points down, so a mapping that is not mirrored has a negative area.
            side[f] = (det > 0.0) as u8;
            for k in 0..3 {
                let (a, b) = (
                    (v[(k + 1) % 3].p() - v[k].p()).normalize_or_zero(),
                    (v[(k + 2) % 3].p() - v[k].p()).normalize_or_zero(),
                );
                sums[t[k] as usize][side[f] as usize] += tan * a.dot(b).clamp(-1.0, 1.0).acos();
            }
        }
        let frame = |v: &Vertex, sum: Vec3, s: usize| {
            let nor = Vec3::from(v.normal);
            let t = (sum - nor * nor.dot(sum))
                .try_normalize()
                .unwrap_or_else(|| nor.try_normalize().unwrap_or(Vec3::Y).any_orthonormal_vector());
            [t.x, t.y, t.z, if s == 0 { 1.0 } else { -1.0 }]
        };
        let mut twin: HashMap<u32, u32> = HashMap::new();
        let mut extra = Vec::new();
        for (f, t) in self.indices.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            if side[f] == 0 {
                continue;
            }
            for i in t {
                if sums[*i as usize][0] == Vec3::ZERO {
                    continue;
                }
                *i = *twin.entry(*i).or_insert_with(|| {
                    extra.push(*i);
                    (n + extra.len() - 1) as u32
                });
            }
        }
        for i in 0..n {
            let s = (sums[i][0] == Vec3::ZERO && sums[i][1] != Vec3::ZERO) as usize;
            self.verts[i].tangent = frame(&self.verts[i], sums[i][s], s);
        }
        for i in extra {
            let mut v = self.verts[i as usize];
            v.tangent = frame(&v, sums[i as usize][1], 1);
            self.verts.push(v);
            for m in &mut self.morphs {
                let d = m[i as usize];
                m.push(d);
            }
        }
    }
    pub fn finish(mut self) -> Prim {
        let n = self.verts.len() as u32;
        self.indices.truncate(self.indices.len() / 3 * 3);
        // A broken index would read outside the buffers.
        if self.indices.iter().any(|i| *i >= n) {
            self.indices = self
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .filter(|t| t.iter().all(|i| *i < n))
                .flatten()
                .copied()
                .collect();
        }
        for v in &mut self.verts {
            if !v.p().is_finite() {
                v.pos = [0.0; 3];
            }
        }
        for m in &mut self.morphs {
            m.resize(n as usize, [[0.0; 4]; 2]);
        }
        if !self.has_normals {
            self.make_normals();
            self.has_tangents = false;
        }
        if !self.has_tangents {
            self.make_tangents();
        }
        let bounds = Aabb::of(self.verts.iter().map(Vertex::p));
        let mut joint_bounds: HashMap<u16, Aabb> = HashMap::new();
        if self.skinned {
            for v in &self.verts {
                for k in 0..4 {
                    if v.weights[k] > 0.0 {
                        let b = joint_bounds.entry(v.joints[k]).or_insert(Aabb::EMPTY);
                        *b = b.with(v.p());
                    }
                }
            }
        }
        Prim {
            verts: self.verts,
            indices: self.indices,
            morphs: self.morphs,
            material: self.material,
            bounds,
            joint_bounds: joint_bounds.into_iter().collect(),
            bvh: OnceLock::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn quad(mirror: bool) -> RawMesh {
        // XY plane facing +Z, v down.
        let u = |x: f32| if mirror { 1.0 - x } else { x };
        let v = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
            .map(|(x, y)| Vertex::new(Vec3::new(x, y, 0.0), Vec3::Z, [u(x), 1.0 - y]));
        RawMesh { verts: v.to_vec(), indices: vec![0, 1, 2, 0, 2, 3], ..Default::default() }
    }
    #[test]
    fn tangents_follow_u_and_bitangent_goes_up() {
        for m in [false, true] {
            let p = quad(m).finish();
            for v in &p.verts {
                let t = Vec4::from(v.tangent);
                assert!((t.truncate() - if m { -Vec3::X } else { Vec3::X }).length() < 1e-4, "{t}");
                // glTF: the green channel points to where v decreases.
                let b = Vec3::from(v.normal).cross(t.truncate()) * t.w;
                assert!((b - Vec3::Y).length() < 1e-4, "{b}");
            }
        }
    }
    #[test]
    fn creases_are_kept_and_curves_are_smooth() {
        // Two faces at 20 degrees and then one at 90.
        let (s, c) = 20f32.to_radians().sin_cos();
        let z = |p: Vec3| p + Vec3::Z;
        let (a, b, d) = (Vec3::ZERO, Vec3::X, Vec3::X + Vec3::new(c, s, 0.0));
        let e = d + Vec3::new(s, -c, 0.0);
        let pts = [a, z(a), z(b), b, b, z(b), z(d), d, d, z(d), z(e), e];
        let raw = RawMesh {
            verts: pts.map(|p| Vertex::new(p, Vec3::ZERO, [0.0; 2])).to_vec(),
            indices: (0..3).flat_map(|q| [0, 1, 2, 0, 2, 3].map(|i| i + q * 4)).collect(),
            crease: 40.0,
            ..Default::default()
        };
        let p = raw.finish();
        let normals_at = |q: Vec3| p.verts.iter().filter(|v| v.p() == q).count();
        assert_eq!(normals_at(b), 1);
        assert_eq!(normals_at(d), 2);
    }
    #[test]
    fn curves() {
        let c = |curve, values: Vec<f32>| Channel {
            node: 0,
            path: Path::Translation,
            curve,
            times: vec![1.0, 3.0],
            values,
        };
        assert_eq!(c(Curve::Linear, vec![0.0, 0.0, 0.0, 2.0, 4.0, 6.0]).sample(2.0), [1.0, 2.0, 3.0]);
        assert_eq!(c(Curve::Step, vec![0.0, 0.0, 0.0, 2.0, 4.0, 6.0]).sample(2.9), [0.0; 3]);
        // Hermite with unit slopes and equal ends: x(k) = d*(k^3-2k^2+k) + d*(k^3-k^2), at 1/2 both cancel; at 1/4: 2*(0.140625 - 0.046875).
        let cubic = c(Curve::Cubic, [[0.0; 3], [5.0; 3], [1.0; 3], [1.0; 3], [5.0; 3], [0.0; 3]].concat());
        assert!((cubic.sample(2.0)[0] - 5.0).abs() < 1e-6);
        assert!((cubic.sample(1.5)[0] - 5.1875).abs() < 1e-5);
    }
}
