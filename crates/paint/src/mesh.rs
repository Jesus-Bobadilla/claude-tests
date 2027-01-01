//! A model seen from its texture: which piece of surface each texel covers.
//!
//! Every texel knows the triangle it belongs to, and from it its position and normal in 3D. Texels are grouped in 16×16
//! cells with a bounding box, so a brush finds quickly all the texels within its radius **in space**, wherever they are
//! in the texture: strokes are continuous across UV seams. Triangles that share texels (mirrored models) get one more
//! record in the cell, as many as needed.
use crate::{brush::Tip, tiles::*};
use anyhow::{Result, bail, ensure};
use glam::{IVec2, Vec2, Vec3};
use rayon::prelude::*;
use std::sync::OnceLock;

/// Texels painted around each UV island, so that filtering and mipmaps never show the background at the seams.
pub const PADDING: u32 = 8;
const CELL: u32 = 16;
const CELL_LEN: usize = (CELL * CELL) as usize;
const NONE: u32 = u32::MAX;
const PAD: u32 = 1 << 31;
/// Triangles that may share one texel. Beyond it, they stop receiving paint.
const MAX_SHEETS: usize = 64;

/// Point of the surface under the pointer, in the space of the positions given to [`MeshIndex::new`].
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct HitPoint {
    pub position: Vec3,
    pub normal: Vec3,
    pub triangle: u32,
    pub uv: Vec2,
}

/// Triangle with what is needed to go from texels to space. Triangles outside 0..1 are repeated where they fall.
struct Inst {
    tri: u32,
    /// First corner, in texels.
    o: Vec2,
    du1: Vec2,
    du2: Vec2,
    /// Gradients of the barycentric coordinates.
    g1: Vec2,
    g2: Vec2,
    p: [Vec3; 3],
    n: [Vec3; 3],
    /// Side of a texel in model units.
    texel: f32,
}
impl Inst {
    fn bary(&self, q: Vec2) -> Vec2 {
        let d = q - self.o;
        Vec2::new(d.dot(self.g1), d.dot(self.g2))
    }
    /// `p` and `n` keep the first corner and the two edges.
    fn position(&self, b: Vec2) -> Vec3 {
        self.p[0] + self.p[1] * b.x + self.p[2] * b.y
    }
    fn normal(&self, b: Vec2) -> Vec3 {
        self.n[0] + self.n[1] * b.x + self.n[2] * b.y
    }
    /// Barycentric coordinates for a texel. Texels of the padding take the nearest point of the triangle.
    fn texel(&self, x: u32, y: u32, pad: bool, size: f32) -> Vec2 {
        let mut q = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
        if !pad {
            return self.bary(q);
        }
        // The padding continues on the other side of the texture, as repeating samplers do.
        let d = q - (self.o + (self.du1 + self.du2) / 3.0);
        q -= size * (d / size).round();
        let b = self.bary(q);
        if b.x >= 0.0 && b.y >= 0.0 && b.x + b.y <= 1.0 && self.g1 != Vec2::ZERO {
            return b;
        }
        let p = q - self.o;
        let along = |a: Vec2, d: Vec2| {
            let l = d.length_squared();
            if l > 0.0 { ((p - a).dot(d) / l).clamp(0.0, 1.0) } else { 0.0 }
        };
        let (t0, t1, t2) =
            (along(Vec2::ZERO, self.du1), along(Vec2::ZERO, self.du2), along(self.du1, self.du2 - self.du1));
        [
            (Vec2::new(t0, 0.0), self.du1 * t0),
            (Vec2::new(0.0, t1), self.du2 * t1),
            (Vec2::new(1.0 - t2, t2), self.du1.lerp(self.du2, t2)),
        ]
        .into_iter()
        .min_by(|a, b| a.1.distance_squared(p).total_cmp(&b.1.distance_squared(p)))
        .map_or(Vec2::ZERO, |x| x.0)
    }
}

#[derive(Clone, Copy)]
struct Aabb {
    min: Vec3,
    max: Vec3,
}
impl Aabb {
    const EMPTY: Self = Self { min: Vec3::INFINITY, max: Vec3::NEG_INFINITY };
    fn add(&mut self, p: Vec3) {
        self.min = self.min.min(p);
        self.max = self.max.max(p);
    }
    fn union(self, o: Self) -> Self {
        Self { min: self.min.min(o.min), max: self.max.max(o.max) }
    }
    fn distance_squared(&self, p: Vec3) -> f32 {
        (p.clamp(self.min, self.max.max(self.min)) - p).length_squared()
    }
    fn ray(&self, o: Vec3, inv: Vec3) -> Option<f32> {
        let (a, b) = ((self.min - o) * inv, (self.max - o) * inv);
        let (near, far) = (a.min(b).max_element().max(0.0), a.max(b).min_element());
        (near <= far).then_some(near)
    }
}

/// Cell of 16×16 texels as seen by one layer of overlapping triangles.
struct Sheet {
    bounds: Aabb,
    /// Largest texel, in model units.
    texel: f32,
    owner: Box<[u32; CELL_LEN]>,
}

/// Node of the tree of triangles. `count` = 0 for inner nodes, whose children are `first` and `first + 1`.
struct Bvh {
    bounds: Aabb,
    first: u32,
    count: u32,
}

/// Per texel of a texture, where it lies on a model. Build it once per model and document size.
pub struct MeshIndex {
    size: u32,
    insts: Vec<Inst>,
    cells: Vec<Vec<Sheet>>,
    /// Bounds of each 256×256 tile.
    tiles: Vec<Aabb>,
    bounds: Aabb,
    /// Corner positions, normals and UV of each triangle.
    tris: Vec<([Vec3; 3], [Vec3; 3], [Vec2; 3])>,
    order: Vec<u32>,
    nodes: Vec<Bvh>,
    islands: OnceLock<Vec<u32>>,
}

impl MeshIndex {
    /// `uvs` as the material samples them, so multiply by its `uv_scale` first. `normals` may be empty: then the
    /// triangles are flat. `size` is the side of the document.
    pub fn new(
        size: u32,
        positions: &[Vec3],
        normals: &[Vec3],
        uvs: &[Vec2],
        indices: &[u32],
    ) -> Result<Self> {
        let size = crate::doc::valid_size(size);
        ensure!(uvs.len() == positions.len(), "el modelo no tiene coordenadas UV: no se puede pintar");
        let mut tris = Vec::with_capacity(indices.len() / 3);
        for t in indices.as_chunks::<3>().0 {
            let i = [t[0] as usize, t[1] as usize, t[2] as usize];
            ensure!(
                i.iter().all(|i| *i < positions.len()),
                "el modelo está dañado: un triángulo apunta a un vértice que no existe"
            );
            let p = i.map(|i| positions[i]);
            let flat = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
            let n = i.map(|i| normals.get(i).map_or(flat, |n| n.try_normalize().unwrap_or(flat)));
            tris.push((p, n, i.map(|i| uvs[i])));
        }
        let insts = instances(&tris, size);
        let cells = raster(&insts, size);
        if cells.iter().all(Vec::is_empty) {
            bail!("el modelo no tiene coordenadas UV: no se puede pintar");
        }
        let (nt, nc) = (size / TILE, size / CELL);
        let mut tiles = vec![Aabb::EMPTY; (nt * nt) as usize];
        for (i, c) in cells.iter().enumerate() {
            let t = (i as u32 / nc * CELL / TILE * nt + i as u32 % nc * CELL / TILE) as usize;
            for s in c {
                tiles[t] = tiles[t].union(s.bounds);
            }
        }
        let mut order: Vec<u32> =
            (0..tris.len() as u32).filter(|t| tris[*t as usize].0.iter().all(|p| p.is_finite())).collect();
        let nodes = build_bvh(&tris, &mut order);
        let bounds = nodes.first().map_or(Aabb::EMPTY, |n| n.bounds);
        Ok(Self { size, insts, cells, tiles, bounds, tris, order, nodes, islands: OnceLock::new() })
    }
    /// Side of the documents it is for.
    pub fn size(&self) -> u32 {
        self.size
    }
    /// Corners of the box that contains the model.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        (self.bounds.min, self.bounds.max)
    }
    pub fn triangle_count(&self) -> usize {
        self.tris.len()
    }

    /// Hit from a triangle and the barycentric weights of its second and third corners, as picking gives them.
    pub fn hit(&self, triangle: u32, b: Vec2) -> Option<HitPoint> {
        let (p, n, uv) = self.tris.get(triangle as usize)?;
        let a = 1.0 - b.x - b.y;
        Some(HitPoint {
            position: p[0] * a + p[1] * b.x + p[2] * b.y,
            normal: (n[0] * a + n[1] * b.x + n[2] * b.y).normalize_or(n[0]),
            triangle,
            uv: uv[0] * a + uv[1] * b.x + uv[2] * b.y,
        })
    }
    /// Surface shown by a texel, `None` if it is empty. With overlapping UV, one of the surfaces.
    pub fn surface_at(&self, uv: Vec2) -> Option<HitPoint> {
        if !uv.is_finite() {
            return None;
        }
        let p = ((uv - uv.floor()) * self.size as f32).as_uvec2().min(glam::UVec2::splat(self.size - 1));
        let (inst, b) = self.first_owner(p.x, p.y)?;
        self.hit(inst.tri, b)
    }
    /// First triangle that a ray touches, from any side.
    pub fn raycast(&self, origin: Vec3, dir: Vec3) -> Option<HitPoint> {
        let dir = dir.try_normalize()?;
        let (inv, mut best, mut found, mut stack) = (dir.recip(), f32::INFINITY, None, vec![0u32]);
        while let Some(n) = stack.pop().and_then(|i| self.nodes.get(i as usize)) {
            if n.bounds.ray(origin, inv).is_none_or(|t| t > best) {
                continue;
            }
            if n.count == 0 {
                stack.extend([n.first, n.first + 1]);
                continue;
            }
            for &t in &self.order[n.first as usize..][..n.count as usize] {
                let p = &self.tris[t as usize].0;
                let (e1, e2) = (p[1] - p[0], p[2] - p[0]);
                let h = dir.cross(e2);
                let det = e1.dot(h);
                if det == 0.0 {
                    continue;
                }
                let s = origin - p[0];
                let (u, q) = (s.dot(h) / det, s.cross(e1));
                let (v, d) = (dir.dot(q) / det, e2.dot(q) / det);
                if u >= 0.0 && v >= 0.0 && u + v <= 1.0 && d > 0.0 && d < best {
                    best = d;
                    found = Some((t, Vec2::new(u, v)));
                }
            }
        }
        found.and_then(|(t, b)| self.hit(t, b))
    }
    /// Nearest point of the surface that looks roughly towards `normal` (zero accepts any), not farther than `max`.
    pub fn nearest(&self, p: Vec3, normal: Vec3, max: f32) -> Option<HitPoint> {
        let (mut best, mut found) = (max * max, None);
        let mut stack = vec![(0u32, 0f32)];
        while let Some((i, d)) = stack.pop() {
            let Some(n) = self.nodes.get(i as usize).filter(|_| d <= best) else { continue };
            if n.count == 0 {
                let mut c =
                    [n.first, n.first + 1].map(|c| (c, self.nodes[c as usize].bounds.distance_squared(p)));
                // The nearest one goes last, so it comes out first.
                if c[0].1 < c[1].1 {
                    c.swap(0, 1);
                }
                stack.extend(c);
                continue;
            }
            for &t in &self.order[n.first as usize..][..n.count as usize] {
                let (c, ns, _) = &self.tris[t as usize];
                let b = closest_on_triangle(p, c);
                let d = (c[0] + (c[1] - c[0]) * b.x + (c[2] - c[0]) * b.y).distance_squared(p);
                if d <= best
                    && (found.is_none() || d < best)
                    && (ns[0] * (1.0 - b.x - b.y) + ns[1] * b.x + ns[2] * b.y).dot(normal)
                        >= -0.2 * normal.length()
                {
                    best = d;
                    found = Some((t, b));
                }
            }
        }
        found.and_then(|(t, b)| self.hit(t, b))
    }

    fn first_owner(&self, x: u32, y: u32) -> Option<(&Inst, Vec2)> {
        let o = self.cells[(y / CELL * (self.size / CELL) + x / CELL) as usize].first()?.owner[slot(x, y)];
        if o == NONE {
            return None;
        }
        let i = &self.insts[(o & !PAD) as usize];
        Some((i, i.texel(x, y, o & PAD != 0, self.size as f32)))
    }
    /// Position in a box of side 1, for patterns that follow the surface.
    pub(crate) fn unit_position(&self, x: u32, y: u32) -> Option<Vec3> {
        let (i, b) = self.first_owner(x, y)?;
        Some((i.position(b) - self.bounds.min) / (self.bounds.max - self.bounds.min).max_element().max(1e-20))
    }
    /// How much a dab covers each texel, one patch per tile. Surfaces that look away do not receive paint, so it does
    /// not go through thin walls; there is a soft limit so that no line shows on round shapes.
    pub(crate) fn splat(&self, hit: &HitPoint, tip: &Tip) -> Vec<Patch> {
        let n = hit.normal;
        // Any direction that changes smoothly works; this one keeps stamps upright on walls.
        let up = (Vec3::Y - n * n.y)
            .try_normalize()
            .filter(|_| n.y.abs() < 0.99)
            .unwrap_or_else(|| (Vec3::NEG_Z + n * n.z).normalize_or(Vec3::X));
        let right = up.cross(n);
        let nc = self.size / CELL;
        // The softest border is as wide as a texel, whose size in space is only known inside. Twice the radius is plenty.
        let far = tip.reach(tip.r * 2.0);
        let close = |s: &Sheet| {
            s.bounds.distance_squared(hit.position) <= tip.reach(s.texel.min(tip.r * 2.0)).powi(2)
        };
        self.tiles
            .par_iter()
            .enumerate()
            .filter(|(_, b)| b.distance_squared(hit.position) <= far * far)
            .filter_map(|(ti, _)| {
                let area = Rect::of_tile(ti, self.size / TILE);
                let mut touched = Rect::default();
                let mut hits = vec![];
                for cy in area.y0 / CELL..area.y1 / CELL {
                    for cx in area.x0 / CELL..area.x1 / CELL {
                        let c = &self.cells[(cy * nc + cx) as usize];
                        if c.iter().any(close) {
                            hits.push((cx, cy, c));
                        }
                    }
                }
                let mut out = vec![];
                for (cx, cy, sheets) in hits {
                    let mut cov = [0f32; CELL_LEN];
                    let mut any = false;
                    for s in sheets.iter().filter(|s| close(s)) {
                        for (k, &o) in s.owner.iter().enumerate().filter(|(_, o)| **o != NONE) {
                            let (x, y) = (cx * CELL + k as u32 % CELL, cy * CELL + k as u32 / CELL);
                            let i = &self.insts[(o & !PAD) as usize];
                            let b = i.texel(x, y, o & PAD != 0, self.size as f32);
                            let d = i.position(b) - hit.position;
                            let l = d.length();
                            let texel = i.texel.min(tip.r * 2.0);
                            if l > tip.reach(texel) {
                                continue;
                            }
                            let t = ((i.normal(b).normalize_or_zero().dot(n) + 0.6) / 0.5).clamp(0.0, 1.0);
                            if t <= 0.0 {
                                continue;
                            }
                            // Unfolded on the plane of the dab: direction from the projection, length from space. Around a
                            // corner it goes on as if the surface were flat instead of smearing along the side.
                            let flat = d - n * d.dot(n);
                            let p = Vec2::new(flat.dot(right), -flat.dot(up)).normalize_or(Vec2::X) * l;
                            let c = tip.at(p, texel) * t * t * (3.0 - 2.0 * t);
                            if c > cov[k] {
                                cov[k] = c;
                                any = true;
                            }
                        }
                    }
                    if any {
                        let r = Rect::new(cx * CELL, cy * CELL, (cx + 1) * CELL, (cy + 1) * CELL);
                        touched = touched.union(r);
                        out.push((r, cov));
                    }
                }
                if touched.is_empty() {
                    return None;
                }
                let mut p = Patch { rect: touched, cov: vec![0.0; touched.area()] };
                let w = touched.w() as usize;
                for (r, cov) in out {
                    for (row, c) in cov.as_chunks::<{ CELL as usize }>().0.iter().enumerate() {
                        let at = (r.y0 - touched.y0) as usize * w + row * w + (r.x0 - touched.x0) as usize;
                        p.cov[at..at + CELL as usize].copy_from_slice(c);
                    }
                }
                Some(p)
            })
            .collect()
    }

    /// Number of the UV island of each triangle.
    fn islands(&self) -> &[u32] {
        self.islands.get_or_init(|| {
            let mut edges = welded_edges(&self.tris);
            edges.par_sort_unstable();
            let mut parent: Vec<u32> = (0..self.tris.len() as u32).collect();
            fn root(p: &mut [u32], mut i: u32) -> u32 {
                while p[i as usize] != i {
                    p[i as usize] = p[p[i as usize] as usize];
                    i = p[i as usize];
                }
                i
            }
            for w in edges.windows(2) {
                if w[0].0 == w[1].0 {
                    let (a, b) = (root(&mut parent, w[0].1), root(&mut parent, w[1].1));
                    parent[a.max(b) as usize] = a.min(b);
                }
            }
            (0..self.tris.len() as u32).map(|i| root(&mut parent, i)).collect()
        })
    }
    /// Calls `f` for each texel of the island that contains `triangle`, padding included. May repeat texels.
    pub(crate) fn island_texels(&self, triangle: u32, mut f: impl FnMut(u32, u32)) {
        let isl = self.islands();
        let Some(&want) = isl.get(triangle as usize) else { return };
        let nc = self.size / CELL;
        for (ci, c) in self.cells.iter().enumerate() {
            for s in c {
                for (k, &o) in s.owner.iter().enumerate() {
                    if o != NONE && isl[self.insts[(o & !PAD) as usize].tri as usize] == want {
                        f(ci as u32 % nc * CELL + k as u32 % CELL, ci as u32 / nc * CELL + k as u32 / CELL);
                    }
                }
            }
        }
    }
    /// Edges of the triangles in UV, each one once, to draw the wireframe over the flat canvas.
    pub fn uv_lines(&self) -> Vec<[Vec2; 2]> {
        unique_lines(self.tris.iter().map(|t| t.2))
    }
}

/// Same as [`MeshIndex::uv_lines`] without building the index.
pub fn uv_lines(uvs: &[Vec2], indices: &[u32]) -> Vec<[Vec2; 2]> {
    let at = |i: u32| uvs.get(i as usize).copied().unwrap_or(Vec2::NAN);
    unique_lines(indices.as_chunks::<3>().0.iter().map(|t| [at(t[0]), at(t[1]), at(t[2])]))
}
fn unique_lines(tris: impl Iterator<Item = [Vec2; 3]>) -> Vec<[Vec2; 2]> {
    // `+ 0.0` turns -0 into 0, so that equal numbers have equal bits.
    let bits = |v: Vec2| ((v.x + 0.0).to_bits(), (v.y + 0.0).to_bits());
    let mut v: Vec<_> = tris
        .flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])])
        .filter(|(a, b)| a.is_finite() && b.is_finite() && a != b)
        .map(|(a, b)| {
            let (a, b) = (bits(a), bits(b));
            (a.min(b), a.max(b))
        })
        .collect();
    v.par_sort_unstable();
    v.dedup();
    let f = |(x, y): (u32, u32)| Vec2::new(f32::from_bits(x), f32::from_bits(y));
    v.into_iter().map(|(a, b)| [f(a), f(b)]).collect()
}

/// (edge, triangle), where corners at the same place both in space and in UV count as one.
fn welded_edges(tris: &[([Vec3; 3], [Vec3; 3], [Vec2; 3])]) -> Vec<(u64, u32)> {
    let mut v: Vec<([u32; 5], u32)> = tris
        .iter()
        .enumerate()
        .flat_map(|(t, (p, _, uv))| {
            (0..3).map(move |k| {
                ([p[k].x, p[k].y, p[k].z, uv[k].x, uv[k].y].map(|f| (f + 0.0).to_bits()), (t * 3 + k) as u32)
            })
        })
        .collect();
    v.par_sort_unstable();
    let mut id = vec![0u32; tris.len() * 3];
    let mut cur = 0;
    for (i, (key, corner)) in v.iter().enumerate() {
        if i > 0 && *key != v[i - 1].0 {
            cur = i as u32;
        }
        id[*corner as usize] = cur;
    }
    (0..tris.len())
        .flat_map(|t| {
            let c = [id[t * 3], id[t * 3 + 1], id[t * 3 + 2]];
            [(c[0], c[1]), (c[1], c[2]), (c[2], c[0])]
                .map(|(a, b)| ((a.min(b) as u64) << 32 | a.max(b) as u64, t as u32))
        })
        .collect()
}

/// How much a dab covers a rectangle of texels.
pub(crate) struct Patch {
    pub rect: Rect,
    pub cov: Vec<f32>,
}

fn slot(x: u32, y: u32) -> usize {
    (y % CELL * CELL + x % CELL) as usize
}

fn instances(tris: &[([Vec3; 3], [Vec3; 3], [Vec2; 3])], size: u32) -> Vec<Inst> {
    let mut out = Vec::with_capacity(tris.len());
    let mut skipped = 0;
    for (t, (p, n, uv)) in tris.iter().enumerate() {
        if !(uv.iter().all(|u| u.is_finite() && u.abs().max_element() < 1e4)
            && p.iter().all(|p| p.is_finite()))
        {
            continue;
        }
        let (lo, hi) = (uv[0].min(uv[1]).min(uv[2]), uv[0].max(uv[1]).max(uv[2]));
        let (i0, i1) = (lo.floor().as_ivec2(), hi.ceil().as_ivec2());
        // A triangle that repeats the texture hundreds of times is a floor: painting it would be meaningless.
        if (i1 - i0).max(IVec2::ONE).element_product() > 64 {
            skipped += 1;
            continue;
        }
        for j in i0.y..i1.y.max(i0.y + 1) {
            for i in i0.x..i1.x.max(i0.x + 1) {
                let q = uv.map(|u| (u - Vec2::new(i as f32, j as f32)) * size as f32);
                let (du1, du2) = (q[1] - q[0], q[2] - q[0]);
                let area = du1.perp_dot(du2);
                let ok = area.abs() > 1e-6;
                let (g1, g2) = if ok {
                    (Vec2::new(du2.y, -du2.x) / area, Vec2::new(-du1.y, du1.x) / area)
                } else {
                    (Vec2::ZERO, Vec2::ZERO)
                };
                let space = (p[1] - p[0]).cross(p[2] - p[0]).length();
                out.push(Inst {
                    tri: t as u32,
                    o: q[0],
                    du1,
                    du2,
                    g1,
                    g2,
                    p: [p[0], p[1] - p[0], p[2] - p[0]],
                    n: [n[0], n[1] - n[0], n[2] - n[0]],
                    texel: if ok { (space / area.abs()).sqrt() } else { 0.0 },
                });
            }
        }
    }
    if skipped > 0 {
        log::warn!("{skipped} triangles repeat the texture too many times to be painted");
    }
    out
}

fn raster(insts: &[Inst], size: u32) -> Vec<Vec<Sheet>> {
    let (nc, n) = (size / CELL, size as i64);
    let mut cells: Vec<Vec<Sheet>> = (0..nc * nc).map(|_| vec![]).collect();
    let empty = || Sheet { bounds: Aabb::EMPTY, texel: 0.0, owner: Box::new([NONE; CELL_LEN]) };
    let mut lost = 0usize;
    let mut claim = |cells: &mut Vec<Vec<Sheet>>, x: u32, y: u32, v: u32| {
        let (c, k) = (&mut cells[(y / CELL * nc + x / CELL) as usize], slot(x, y));
        match c.iter().position(|s| s.owner[k] == NONE) {
            Some(i) => c[i].owner[k] = v,
            None if c.len() < MAX_SHEETS => {
                let mut s = empty();
                s.owner[k] = v;
                c.push(s);
            }
            None => lost += 1,
        }
    };
    let mut tiny = vec![];
    for (i, t) in insts.iter().enumerate() {
        // Corners on a grid of 1/256 of a texel and whole numbers: neighbours never overlap nor leave holes.
        let fix = |v: Vec2| ((v.x as f64 * 256.0).round() as i64, (v.y as f64 * 256.0).round() as i64);
        let (a, mut b, mut c) = (fix(t.o), fix(t.o + t.du1), fix(t.o + t.du2));
        let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
        if area < 0 {
            std::mem::swap(&mut b, &mut c);
        }
        let mut any = false;
        if area != 0 {
            let edge = |p: (i64, i64), q: (i64, i64)| {
                let (dx, dy) = (q.0 - p.0, q.1 - p.1);
                // Top-left rule.
                let bias = if dy < 0 || (dy == 0 && dx > 0) { 0 } else { -1 };
                move |x: i64, y: i64| dx * (y - p.1) - dy * (x - p.0) + bias >= 0
            };
            let (e0, e1, e2) = (edge(a, b), edge(b, c), edge(c, a));
            let bound = |v: [i64; 3]| {
                (
                    (v.into_iter().min().unwrap_or(0) / 256).clamp(0, n) as u32,
                    ((v.into_iter().max().unwrap_or(0) + 255) / 256).clamp(0, n) as u32,
                )
            };
            let ((x0, x1), (y0, y1)) = (bound([a.0, b.0, c.0]), bound([a.1, b.1, c.1]));
            for y in y0..y1 {
                let py = y as i64 * 256 + 128;
                for x in x0..x1 {
                    let px = x as i64 * 256 + 128;
                    if e0(px, py) && e1(px, py) && e2(px, py) {
                        any = true;
                        claim(&mut cells, x, y, i as u32);
                    }
                }
            }
        }
        if !any {
            tiny.push(i);
        }
    }
    // Triangles smaller than a texel: if nobody has the texel they are in, it is theirs.
    for i in tiny {
        let q = insts[i].o + (insts[i].du1 + insts[i].du2) / 3.0;
        if q.min_element() < 0.0 || q.max_element() >= size as f32 {
            continue;
        }
        let (x, y) = (q.x as u32, q.y as u32);
        if cells[(y / CELL * nc + x / CELL) as usize].first().is_none_or(|s| s.owner[slot(x, y)] == NONE) {
            claim(&mut cells, x, y, i as u32 | PAD);
        }
    }
    if lost > 0 {
        log::warn!("{lost} texels shared by more than {MAX_SHEETS} triangles");
    }
    pad(&mut cells, size, empty);
    cells.par_iter_mut().enumerate().for_each(|(ci, c)| {
        for s in c {
            for (k, &o) in s.owner.iter().enumerate().filter(|(_, o)| **o != NONE) {
                let (x, y) =
                    (ci as u32 % nc * CELL + k as u32 % CELL, ci as u32 / nc * CELL + k as u32 / CELL);
                let i = &insts[(o & !PAD) as usize];
                s.texel = s.texel.max(i.texel);
                s.bounds.add(i.position(i.texel(x, y, o & PAD != 0, size as f32)));
            }
        }
    });
    cells
}

/// Grow every island over empty texels, one ring at a time so that neighbours meet halfway.
fn pad(cells: &mut [Vec<Sheet>], size: u32, empty: impl Fn() -> Sheet) {
    let nc = size / CELL;
    let cell = |x: u32, y: u32| (y / CELL * nc + x / CELL) as usize;
    let free = |cells: &[Vec<Sheet>], x: u32, y: u32| {
        cells[cell(x, y)].first().is_none_or(|s| s.owner[slot(x, y)] == NONE)
    };
    let around = |x: u32, y: u32| {
        [
            (0, 1),
            (1, 0),
            (0, size - 1),
            (size - 1, 0),
            (1, 1),
            (1, size - 1),
            (size - 1, 1),
            (size - 1, size - 1),
        ]
        .map(|(dx, dy)| ((x + dx) % size, (y + dy) % size))
    };
    // Texels that no triangle covers, fixed before growing: the padding of one sheet does not stop another.
    let mut open = vec![false; (size * size) as usize];
    for y in 0..size {
        for x in 0..size {
            open[(y * size + x) as usize] = free(cells, x, y);
        }
    }
    for k in 0..cells.iter().map(Vec::len).max().unwrap_or(0) {
        let mut front = vec![];
        for (ci, c) in cells.iter().enumerate() {
            let Some(s) = c.get(k) else { continue };
            for (i, _) in s.owner.iter().enumerate().filter(|(_, o)| **o != NONE) {
                let (x, y) =
                    (ci as u32 % nc * CELL + i as u32 % CELL, ci as u32 / nc * CELL + i as u32 / CELL);
                if around(x, y).iter().any(|(a, b)| open[(b * size + a) as usize]) {
                    front.push((x, y));
                }
            }
        }
        for _ in 0..PADDING {
            let mut next = vec![];
            for (x, y) in front {
                let Some(o) = cells[cell(x, y)].get(k).map(|s| s.owner[slot(x, y)]) else { continue };
                for (a, b) in around(x, y) {
                    if !open[(b * size + a) as usize] {
                        continue;
                    }
                    let c = &mut cells[cell(a, b)];
                    while c.len() <= k {
                        c.push(empty());
                    }
                    let v = &mut c[k].owner[slot(a, b)];
                    if *v == NONE {
                        *v = o | PAD;
                        next.push((a, b));
                    }
                }
            }
            front = next;
        }
    }
}

fn build_bvh(tris: &[([Vec3; 3], [Vec3; 3], [Vec2; 3])], order: &mut [u32]) -> Vec<Bvh> {
    let bounds = |o: &[u32]| {
        o.iter().fold(Aabb::EMPTY, |mut b, t| {
            for p in tris[*t as usize].0 {
                b.add(p);
            }
            b
        })
    };
    if order.is_empty() {
        return vec![];
    }
    let mut nodes = vec![Bvh { bounds: bounds(order), first: 0, count: order.len() as u32 }];
    let mut todo = vec![0];
    while let Some(i) = todo.pop() {
        let Bvh { bounds: b, first, count } = nodes[i];
        if count <= 4 {
            continue;
        }
        let part = &mut order[first as usize..][..count as usize];
        let axis = (b.max - b.min).max_position();
        let mid = part.len() / 2;
        part.select_nth_unstable_by(mid, |a, b| {
            let c = |t: &u32| tris[*t as usize].0.iter().map(|p| p[axis]).sum::<f32>();
            c(a).total_cmp(&c(b))
        });
        let l = nodes.len() as u32;
        nodes.push(Bvh { bounds: bounds(&part[..mid]), first, count: mid as u32 });
        nodes.push(Bvh {
            bounds: bounds(&part[mid..]),
            first: first + mid as u32,
            count: count - mid as u32,
        });
        (nodes[i].first, nodes[i].count) = (l, 0);
        todo.extend([l as usize, l as usize + 1]);
    }
    nodes
}

/// Barycentric weights of the second and third corners (Ericson, Real-Time Collision Detection).
fn closest_on_triangle(p: Vec3, [a, b, c]: &[Vec3; 3]) -> Vec2 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return Vec2::ZERO;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return Vec2::X;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return Vec2::new(d1 / (d1 - d3), 0.0);
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return Vec2::Y;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return Vec2::new(0.0, d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return Vec2::new(1.0 - w, w);
    }
    let s = va + vb + vc;
    if s > 0.0 { Vec2::new(vb / s, vc / s) } else { Vec2::ZERO }
}
