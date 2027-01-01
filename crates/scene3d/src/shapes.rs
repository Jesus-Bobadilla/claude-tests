//! Basic shapes and extruded text. All have texture coordinates that never overlap, so they can be painted.
use crate::model::{Prim, RawMesh, Vertex};
use glam::{Vec2, Vec3};
use harfrust::{FontRef, ShaperData, UnicodeBuffer};
use skrifa::{
    MetadataProvider,
    instance::{LocationRef, Size},
    outline::{DrawSettings, OutlinePen},
};
use std::f32::consts::{PI, TAU};
use ve_core::Shape;

const FONT: &[u8] = include_bytes!("../assets/Inter-Bold.otf");
/// Steps around a circle. Enough for a clean outline at 4K.
const ROUND: usize = 128;

pub fn build(shape: &Shape) -> Prim {
    let mut b = Builder::default();
    match shape {
        Shape::Cube => cube(&mut b),
        Shape::Sphere => b.grid(ROUND, ROUND / 2, |u, v| {
            let (n, y) = (around(u), (v * PI).cos());
            let d = n * (v * PI).sin() + Vec3::Y * y;
            (d * 0.5, d, [u, v])
        }),
        Shape::Plane => b.quad(Vec3::ZERO, Vec3::X, -Vec3::Z, [0.0, 0.0, 1.0, 1.0]),
        Shape::Screen => b.quad(Vec3::ZERO, Vec3::X * 16.0 / 9.0, Vec3::Y, [0.0, 0.0, 1.0, 1.0]),
        Shape::Cylinder => {
            b.grid(ROUND, 1, |u, v| (around(u) * 0.5 + Vec3::Y * (0.5 - v), around(u), [u, v * 0.49]));
            b.disc(0.5, Vec3::Y, [0.25, 0.75]);
            b.disc(-0.5, Vec3::NEG_Y, [0.75, 0.75]);
        }
        Shape::Cone => {
            // The side is laid out flat, as if the cone had been cut and opened.
            let half = PI * 0.5 / (1.25f32).sqrt();
            b.grid(ROUND, 1, |u, v| {
                let (s, c) = ((u * 2.0 - 1.0) * half).sin_cos();
                (
                    around(u) * 0.5 * v + Vec3::Y * (0.5 - v),
                    (around(u) + Vec3::Y * 0.5).normalize(),
                    [0.5 + 0.48 * v * s, 0.01 + 0.48 * v * c],
                )
            });
            b.disc(-0.5, Vec3::NEG_Y, [0.5, 0.75]);
        }
        Shape::Torus => b.grid(ROUND, ROUND / 2, |u, v| {
            let (s, c) = (PI - v * TAU).sin_cos();
            let n = around(u) * c + Vec3::Y * s;
            (around(u) * 0.35 + n * 0.15, n, [u, v])
        }),
        Shape::Text { text, depth } => b.0 = extrude(text, depth.max(0.0)),
    }
    b.0.has_normals = true;
    b.0.finish()
}

/// Horizontal direction at a fraction of a turn. 0.5 looks at +Z, so the seam stays behind.
fn around(u: f32) -> Vec3 {
    let (s, c) = ((u - 0.5) * TAU).sin_cos();
    Vec3::new(s, 0.0, c)
}

#[derive(Default)]
struct Builder(RawMesh);
impl Builder {
    /// `f(u, v)` with v going down, seen from outside.
    fn grid(&mut self, nu: usize, nv: usize, f: impl Fn(f32, f32) -> (Vec3, Vec3, [f32; 2])) {
        let o = self.0.verts.len() as u32;
        for j in 0..=nv {
            for i in 0..=nu {
                let (p, n, uv) = f(i as f32 / nu as f32, j as f32 / nv as f32);
                self.0.verts.push(Vertex::new(p, n, uv));
            }
        }
        let w = nu as u32 + 1;
        for j in 0..nv as u32 {
            for i in 0..nu as u32 {
                let a = o + j * w + i;
                for t in [[a, a + w, a + w + 1], [a, a + w + 1, a + 1]] {
                    let p = t.map(|i| self.0.verts[i as usize].p());
                    if (p[1] - p[0]).cross(p[2] - p[0]).length_squared() > 1e-16 {
                        self.0.indices.extend(t);
                    }
                }
            }
        }
    }
    /// `right` and `up` are whole sides. `uv` is left, top, right, bottom.
    fn quad(&mut self, center: Vec3, right: Vec3, up: Vec3, uv: [f32; 4]) {
        let n = right.cross(up).normalize();
        self.grid(1, 1, |u, v| {
            (
                center + right * (u - 0.5) + up * (0.5 - v),
                n,
                [uv[0] + (uv[2] - uv[0]) * u, uv[1] + (uv[3] - uv[1]) * v],
            )
        });
    }
    fn disc(&mut self, y: f32, n: Vec3, c: [f32; 2]) {
        let o = self.0.verts.len() as u32;
        let up = -Vec3::Z * n.y;
        for i in 0..ROUND {
            let (s, k) = (i as f32 / ROUND as f32 * TAU).sin_cos();
            self.0.verts.push(Vertex::new(
                (Vec3::X * k + up * s) * 0.5 + Vec3::Y * y,
                n,
                [c[0] + 0.23 * k, c[1] - 0.23 * s],
            ));
        }
        for i in 1..ROUND as u32 - 1 {
            self.0.indices.extend([o, o + i, o + i + 1]);
        }
    }
}

fn cube(b: &mut Builder) {
    const GAP: f32 = 0.008;
    let sides = [
        (Vec3::X, Vec3::Y),
        (-Vec3::Z, Vec3::Y),
        (-Vec3::X, Vec3::Y),
        (Vec3::Z, Vec3::Y),
        (Vec3::X, -Vec3::Z),
        (Vec3::X, Vec3::Z),
    ];
    for (i, (right, up)) in sides.into_iter().enumerate() {
        let (x, y) = ((i % 3) as f32 / 3.0, (i / 3) as f32 / 3.0);
        b.quad(
            right.cross(up) * 0.5,
            right,
            up,
            [x + GAP, y + GAP, x + 1.0 / 3.0 - GAP, y + 1.0 / 3.0 - GAP],
        );
    }
}

// ---------------------------------------------------------------- Text

#[derive(Default)]
struct Outline {
    done: Vec<Vec<Vec2>>,
    cur: Vec<Vec2>,
    scale: f32,
    at: Vec2,
}
impl Outline {
    fn p(&self, x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y) * self.scale + self.at
    }
    fn last(&self) -> Vec2 {
        self.cur.last().copied().unwrap_or_default()
    }
    /// Cubic with as many pieces as its bend needs for an error of 0.5 mm on a 1 m letter.
    fn cubic(&mut self, a: Vec2, b: Vec2, c: Vec2) {
        let s = self.last();
        let bend = (s - 2.0 * a + b).length().max((a - 2.0 * b + c).length());
        let n = (0.75 * bend / 0.0005).sqrt().ceil().clamp(1.0, 40.0) as usize;
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let r = 1.0 - t;
            self.cur.push(s * r * r * r + a * 3.0 * r * r * t + b * 3.0 * r * t * t + c * t * t * t);
        }
    }
}
impl OutlinePen for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        self.cur.push(self.p(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.cur.push(self.p(x, y));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (s, c, e) = (self.last(), self.p(cx, cy), self.p(x, y));
        self.cubic(s + (c - s) * 2.0 / 3.0, e + (c - e) * 2.0 / 3.0, e);
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let (a, b, c) = (self.p(ax, ay), self.p(bx, by), self.p(x, y));
        self.cubic(a, b, c);
    }
    fn close(&mut self) {
        let mut c = std::mem::take(&mut self.cur);
        c.dedup_by(|a, b| a.distance_squared(*b) < 1e-8);
        while c.len() > 1 && c[0].distance_squared(c[c.len() - 1]) < 1e-8 {
            c.pop();
        }
        if c.len() > 2 {
            self.done.push(c);
        }
    }
}

fn area(c: &[Vec2]) -> f32 {
    (0..c.len()).map(|i| c[i].perp_dot(c[(i + 1) % c.len()])).sum::<f32>() * 0.5
}
fn inside(p: Vec2, c: &[Vec2]) -> bool {
    (0..c.len())
        .filter(|i| {
            let (a, b) = (c[*i], c[(i + 1) % c.len()]);
            (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x
        })
        .count()
        % 2
        == 1
}

/// Outlines of a text with capitals 1 m tall, centred. Solid is always on the left of each contour.
/// Every group is an outer contour followed by its holes.
fn glyph_contours(text: &str) -> Vec<Vec<Vec<Vec2>>> {
    let Ok(font) = FontRef::new(FONT) else { return vec![] };
    let data = ShaperData::new(&font);
    let shaper = data.shaper(&font).build();
    let m = font.metrics(Size::unscaled(), LocationRef::default());
    let scale = 1.0 / m.cap_height.unwrap_or(m.units_per_em as f32 * 0.727);
    let outlines = font.outline_glyphs();
    let lines: Vec<&str> = text.lines().collect();
    let mut groups = vec![];
    for (i, line) in lines.iter().enumerate() {
        let mut buf = UnicodeBuffer::new();
        buf.push_str(line);
        buf.guess_segment_properties();
        let g = shaper.shape(buf, &[]);
        let width: f32 = g.glyph_positions().iter().map(|p| p.x_advance as f32).sum::<f32>() * scale;
        let mut pen = Vec2::new(-width / 2.0, ((lines.len() - 1) as f32 / 2.0 - i as f32) * 1.5 - 0.5);
        for (info, pos) in g.glyph_infos().iter().zip(g.glyph_positions()) {
            let mut o = Outline {
                scale,
                at: pen + Vec2::new(pos.x_offset as f32, pos.y_offset as f32) * scale,
                ..Default::default()
            };
            if let Some(gl) = outlines.get(skrifa::GlyphId::new(info.glyph_id)) {
                let _ = gl.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::default()), &mut o);
            }
            o.close();
            let depth: Vec<usize> = o
                .done
                .iter()
                .enumerate()
                .map(|(i, c)| o.done.iter().enumerate().filter(|(j, d)| *j != i && inside(c[0], d)).count())
                .collect();
            for (i, c) in o.done.iter().enumerate().filter(|(i, _)| depth[*i].is_multiple_of(2)) {
                let turn = |c: &Vec<Vec2>, ccw: bool| {
                    let mut c = c.clone();
                    if (area(&c) > 0.0) != ccw {
                        c.reverse();
                    }
                    c
                };
                let holes = o
                    .done
                    .iter()
                    .enumerate()
                    .filter(|(j, h)| depth[*j] == depth[i] + 1 && inside(h[0], c))
                    .map(|(_, h)| turn(h, false));
                groups.push(std::iter::once(turn(c, true)).chain(holes).collect());
            }
            pen += Vec2::new(pos.x_advance as f32, pos.y_advance as f32) * scale;
        }
    }
    groups
}

/// Front, back and a rounded bevel that catches the light along every edge.
fn extrude(text: &str, depth: f32) -> RawMesh {
    let groups = glyph_contours(text);
    let mut m = RawMesh::default();
    let (lo, hi) = groups
        .iter()
        .flatten()
        .flatten()
        .fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(a, b), p| (a.min(*p), b.max(*p)));
    if !lo.is_finite() {
        return m;
    }
    let bevel = if depth < 0.01 { 0.0 } else { (depth * 0.25).min(0.018) };
    let h = depth / 2.0;
    // Profile from front to back: inset, z, and the normal as (outwards, z).
    const STEPS: usize = 4;
    let mut profile: Vec<(f32, f32, Vec2)> = vec![];
    if depth > 0.0 {
        if bevel > 0.0 {
            let arc = |i: usize| {
                let (s, c) = (i as f32 / STEPS as f32 * PI / 2.0).sin_cos();
                (bevel * (1.0 - s), h - bevel * (1.0 - c), Vec2::new(s, c))
            };
            profile.extend((0..=STEPS).map(arc));
            profile.extend((0..=STEPS).rev().map(|i| {
                let (o, z, n) = arc(i);
                (o, -z, Vec2::new(n.x, -n.y))
            }));
        } else {
            profile = vec![(0.0, h, Vec2::X), (0.0, -h, Vec2::X)];
        }
    }
    let along: Vec<f32> = profile
        .iter()
        .scan((0.0, None::<(f32, f32)>), |s, p| {
            if let Some(q) = s.1 {
                s.0 += (p.0 - q.0).hypot(p.1 - q.1);
            }
            s.1 = Some((p.0, p.1));
            Some(s.0)
        })
        .collect();
    let band = along.last().copied().unwrap_or(0.0);

    // One atlas with the same scale everywhere: front, back, then the sides cut in strips.
    const GAP: f32 = 0.02;
    let size = hi - lo;
    let longest = groups
        .iter()
        .flatten()
        .flat_map(|c| (0..c.len()).map(|i| c[i].distance(c[(i + 1) % c.len()])))
        .fold(0.0, f32::max);
    let wide = (size.x + 2.0 * GAP).max(longest + 2.0 * GAP);
    let (mut x, mut y) = (GAP, 2.0 * (size.y + 2.0 * GAP) + GAP);
    let mut tri: Vec<u32> = vec![];
    let mut cutter = earcut::Earcut::new();
    for g in &groups {
        let normals: Vec<Vec<Vec2>> = g
            .iter()
            .map(|c| {
                (0..c.len())
                    .map(|i| {
                        let d = (c[(i + 1) % c.len()] - c[i]).normalize_or_zero();
                        Vec2::new(d.y, -d.x)
                    })
                    .collect()
            })
            .collect();
        // Where a corner goes when its two edges move by 1.
        let miter = |k: usize, i: usize| {
            let n = &normals[k];
            let (a, b) = (n[(i + n.len() - 1) % n.len()], n[i]);
            (a + b) / (1.0 + a.dot(b)).max(0.35)
        };
        let inset: Vec<Vec<Vec2>> = g
            .iter()
            .enumerate()
            .map(|(k, c)| {
                let mut q: Vec<Vec2> = (0..c.len()).map(|i| c[i] - miter(k, i) * bevel).collect();
                // Edges shorter than the bevel would turn around next to a sharp corner: close them instead.
                for i in (0..c.len()).chain(0..c.len()) {
                    let j = (i + 1) % c.len();
                    if (q[j] - q[i]).dot(c[j] - c[i]) < 0.0 {
                        let mid = (q[i] + q[j]) * 0.5;
                        (q[i], q[j]) = (mid, mid);
                    }
                }
                q
            })
            .collect();
        let flat: Vec<[f32; 2]> = inset.iter().flatten().map(|p| (*p).into()).collect();
        let holes: Vec<u32> = g
            .iter()
            .scan(0, |s, c| {
                *s += c.len() as u32;
                Some(*s)
            })
            .take(g.len() - 1)
            .collect();
        cutter.earcut(flat.iter().copied(), &holes, &mut tri);
        for front in [true, false] {
            let o = m.verts.len() as u32;
            for p in &flat {
                let (u, v) = if front {
                    (p[0] - lo.x + GAP, hi.y - p[1] + GAP)
                } else {
                    (hi.x - p[0] + GAP, hi.y - p[1] + size.y + 3.0 * GAP)
                };
                m.verts.push(Vertex::new(
                    Vec3::new(p[0], p[1], if front { h } else { -h }),
                    if front { Vec3::Z } else { Vec3::NEG_Z },
                    [u, v],
                ));
            }
            for t in tri.as_chunks::<3>().0 {
                let q = [0, 1, 2].map(|k| Vec2::from(flat[t[k] as usize]));
                let ccw = (q[1] - q[0]).perp_dot(q[2] - q[0]) > 0.0;
                m.indices.extend(if ccw == front {
                    [o + t[0], o + t[1], o + t[2]]
                } else {
                    [o + t[0], o + t[2], o + t[1]]
                });
            }
        }
        if profile.is_empty() {
            continue;
        }
        for (k, c) in g.iter().enumerate() {
            let n = c.len();
            // Curves are smooth, corners are not.
            let normal_at = |i: usize, seg: usize| {
                let (a, b) = (normals[k][(i + n - 1) % n], normals[k][i]);
                if a.dot(b) > 0.85 { (a + b).normalize() } else { normals[k][seg] }
            };
            for i in 0..n {
                let j = (i + 1) % n;
                let len = c[i].distance(c[j]);
                if x + len + GAP > wide {
                    x = GAP;
                    y += band + GAP;
                }
                let o = m.verts.len() as u32;
                for (e, at) in [(i, 0.0), (j, len)] {
                    let out = normal_at(e, i);
                    for (p, a) in profile.iter().zip(&along) {
                        let q = if bevel > 0.0 { c[e].lerp(inset[k][e], p.0 / bevel) } else { c[e] };
                        m.verts.push(Vertex::new(
                            q.extend(p.1),
                            (out * p.2.x).extend(p.2.y).normalize(),
                            [x + at, y + a],
                        ));
                    }
                }
                let w = profile.len() as u32;
                for s in 0..w - 1 {
                    let (a, b) = (o + s, o + w + s);
                    m.indices.extend([a, a + 1, b + 1, a, b + 1, b]);
                }
                x += len;
            }
            x += GAP;
        }
    }
    let scale = 1.0 / wide.max(y + band + GAP);
    for v in &mut m.verts {
        v.uv = v.uv.map(|x| x * scale);
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    fn all() -> Vec<Shape> {
        vec![
            Shape::Cube,
            Shape::Sphere,
            Shape::Plane,
            Shape::Screen,
            Shape::Cylinder,
            Shape::Cone,
            Shape::Torus,
            Shape::Text { text: "Año &8\nÁgora".into(), depth: 0.3 },
        ]
    }
    #[test]
    fn faces_look_the_way_their_normals_do() {
        for s in all() {
            let p = build(&s);
            assert!(!p.indices.is_empty());
            for i in 0..p.indices.len() / 3 {
                let [a, b, c] = p.tri(i).map(|i| &p.verts[i]);
                let face = (b.p() - a.p()).cross(c.p() - a.p());
                if face.length() < 1e-9 {
                    continue;
                }
                let n: Vec3 = [a, b, c].map(|v| Vec3::from(v.normal)).iter().sum();
                assert!(face.normalize().dot(n.normalize()) > 0.5, "{s:?} tri {i}");
            }
            for v in &p.verts {
                assert!(
                    (Vec3::from(v.normal).length() - 1.0).abs() < 1e-3
                        && v.uv.iter().all(|x| (-1e-4..=1.0001).contains(x))
                );
            }
            if !matches!(s, Shape::Screen | Shape::Text { .. }) {
                assert!(p.bounds.size().max_element() <= 1.0001);
            }
        }
    }
    /// Paints every triangle on a grid: a texel whose centre is well inside two triangles means an overlap.
    #[test]
    fn texture_islands_do_not_overlap() {
        for s in all() {
            let p = build(&s);
            const N: usize = 1024;
            let mut hits = vec![0u8; N * N];
            for i in 0..p.indices.len() / 3 {
                let q = p.tri(i).map(|i| Vec2::from(p.verts[i].uv) * N as f32);
                let (lo, hi) = (q[0].min(q[1]).min(q[2]), q[0].max(q[1]).max(q[2]));
                let area = (q[1] - q[0]).perp_dot(q[2] - q[0]);
                if area.abs() < 1e-3 {
                    continue;
                }
                for y in lo.y as usize..=(hi.y as usize).min(N - 1) {
                    for x in lo.x as usize..=(hi.x as usize).min(N - 1) {
                        let c = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                        let w = (0..3)
                            .map(|k| (q[(k + 1) % 3] - q[k]).perp_dot(c - q[k]) / area)
                            .fold(f32::MAX, f32::min);
                        if w > 0.02 {
                            hits[y * N + x] += 1;
                        }
                    }
                }
            }
            let bad = hits.iter().filter(|h| **h > 1).count();
            assert_eq!(bad, 0, "{s:?}");
            assert!(hits.contains(&1));
        }
    }
    /// A closed surface has zero total vector area, and its volume matches the outline's area.
    #[test]
    fn text_is_closed_and_has_the_right_volume() {
        for t in ["HOLA", "Búho 8%@ßgQ&", "a\nbc", "WAVE ñandú"] {
            let p = build(&Shape::Text { text: t.into(), depth: 0.4 });
            let (mut sum, mut vol, mut total) = (glam::DVec3::ZERO, 0.0f64, 0.0);
            for i in 0..p.indices.len() / 3 {
                let [a, b, c] = p.tri(i).map(|i| p.verts[i].p().as_dvec3());
                let n = (b - a).cross(c - a) * 0.5;
                sum += n;
                total += n.length();
                vol += a.dot(n) * 2.0 / 6.0;
            }
            assert!(sum.length() < 1e-3 * total, "{t}: open surface {sum}");
            let flat: f64 = glyph_contours(t).iter().flatten().map(|c| area(c) as f64).sum();
            assert!((vol / (flat * 0.4) - 1.0).abs() < 0.03, "{t}: {vol} {}", flat * 0.4);
        }
        let p = build(&Shape::Text { text: "H".into(), depth: 0.2 });
        assert!(
            (p.bounds.size().y - 1.0).abs() < 2e-3 && p.bounds.center().length() < 0.03,
            "{:?}",
            p.bounds
        );
        assert!(build(&Shape::Text { text: " ".into(), depth: 0.2 }).indices.is_empty());
    }
}
