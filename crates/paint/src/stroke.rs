//! Strokes: dabs along a path, on the flat canvas or on a model.
//!
//! Paint, Erase and Clone do not touch the layer dab by dab. They build a mask of how much the stroke covers each texel
//! (floats, flow adds up in it) and the layer is always remade from how it was before the stroke, with that mask limited
//! by the opacity. That gives the opacity its usual meaning and never rounds twice. Smudge and Blur need the current
//! pixels, so they work on them dab by dab.
use crate::{
    brush::*,
    doc::{PaintDoc, State},
    layer::Layer,
    material::*,
    mesh::*,
    tiles::*,
};
use anyhow::{Result, ensure};
use glam::{IVec2, Vec2, Vec3, Vec4};
use rayon::prelude::*;
use std::sync::Arc;

/// How much is covered, 0..1, in tiles that appear when needed.
pub(crate) struct Mask {
    n: u32,
    pub tiles: Vec<Option<Box<[f32]>>>,
}
impl Mask {
    pub fn new(size: u32) -> Self {
        let n = size / TILE;
        Self { n, tiles: vec![None; (n * n) as usize] }
    }
    pub fn tile(&mut self, x: u32, y: u32) -> &mut [f32] {
        self.tiles[(y / TILE * self.n + x / TILE) as usize].get_or_insert_with(|| vec![0.0; TILE_LEN].into())
    }
    fn add(&mut self, p: &Patch, flow: f32) {
        for (row, y) in p.cov.chunks_exact(p.rect.w() as usize).zip(p.rect.y0..) {
            let mut x = p.rect.x0;
            while x < p.rect.x1 {
                let end = (x / TILE + 1) * TILE;
                let n = (end.min(p.rect.x1) - x) as usize;
                let t = &mut self.tile(x, y)[index(x, y)..][..n];
                for (m, c) in t.iter_mut().zip(&row[(x - p.rect.x0) as usize..]) {
                    *m += (1.0 - *m) * (c * flow);
                }
                x += n as u32;
            }
        }
    }
}

/// Write `src` (premultiplied) over, or erase from, what `before` had, as much as `mask` says (everything without one).
pub(crate) fn apply(
    layer: &mut Layer,
    before: &Layer,
    size: u32,
    channels: Channels,
    dirty: &DirtyTiles,
    mask: Option<&Mask>,
    opacity: f32,
    erase: bool,
    src: impl Fn(Channel, u32, u32) -> Vec4 + Sync,
) {
    fn tile<const N: usize>(
        out: &mut [u16],
        old: Option<&[u16]>,
        r: Rect,
        lock: bool,
        erase: bool,
        amount: impl Fn(usize) -> f32,
        src: impl Fn(u32, u32) -> Vec4,
    ) {
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                let i = index(x, y);
                let a = amount(i);
                if a <= 0.0 {
                    continue;
                }
                let b = old.map_or(Vec4::ZERO, |t| unpack(&t[i * N..][..N]));
                let v = if erase {
                    b * (1.0 - a)
                } else {
                    let s = src(x, y) * a;
                    if lock {
                        (b * (1.0 - s.w) + s * b.w).truncate().extend(b.w)
                    } else {
                        s + b * (1.0 - s.w)
                    }
                };
                pack(v, &mut out[i * N..][..N]);
            }
        }
    }
    let lock = before.lock_alpha;
    if erase && lock {
        return;
    }
    for ch in channels.iter() {
        let old = before.planes[ch as usize].as_ref();
        if old.is_none() && (erase || lock) {
            continue;
        }
        let plane = layer.planes[ch as usize].get_or_insert_with(|| Plane::new(size, ch.comps()));
        plane.tiles.par_iter_mut().enumerate().filter(|(t, _)| !dirty.get(*t).is_empty()).for_each(
            |(t, slot)| {
                let old = old.and_then(|p| p.tiles[t].as_deref());
                if old.is_none() && (erase || lock) {
                    return;
                }
                let m = match mask {
                    Some(m) => match &m.tiles[t] {
                        Some(m) => Some(m),
                        None => return,
                    },
                    None => None,
                };
                let amount = |i: usize| m.map_or(1.0, |m| m[i]) * opacity;
                let out = Plane::writable(slot, ch.comps());
                let src = |x, y| src(ch, x, y);
                if ch.comps() == 4 {
                    tile::<4>(out, old, dirty.get(t), lock, erase, amount, src)
                } else {
                    tile::<2>(out, old, dirty.get(t), lock, erase, amount, src)
                }
            },
        );
    }
}

/// What the finger drags: the texels under the brush on the canvas, their average on a model, where there is no grid to follow.
type Carried = [Option<Vec<Vec4>>; 5];

pub(crate) struct Stroke {
    brush: Brush,
    layer: usize,
    before: Arc<Layer>,
    old: State,
    mask: Mask,
    path: Option<(bool, Path)>,
    random: u32,
    carried: Vec<Carried>,
    /// Texels from each one painted to the one it copies.
    offset: Option<IVec2>,
    /// Last place on a model and distance to the next dab.
    last: Option<(HitPoint, f32)>,
    changed: bool,
}

/// Dab on a model.
struct Placed {
    hit: HitPoint,
    r: f32,
    flow: f32,
    angle: f32,
}

impl Stroke {
    fn random(&mut self) -> f32 {
        let mut x = self.random;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.random = x;
        x as f32 / u32::MAX as f32
    }
    fn pressed(&self, k: &Knot) -> (f32, f32) {
        let b = &self.brush;
        (
            if b.pressure_size { k.r * k.pressure } else { k.r },
            b.flow.clamp(0.0, 1.0) * if b.pressure_flow { k.pressure } else { 1.0 },
        )
    }
    fn angle(&mut self) -> f32 {
        self.brush.angle
            + if self.brush.angle_jitter > 0.0 {
                (self.random() - 0.5) * 360.0 * self.brush.angle_jitter
            } else {
                0.0
            }
    }
    fn scatter(&mut self, r: f32) -> Vec2 {
        if self.brush.jitter <= 0.0 {
            return Vec2::ZERO;
        }
        let (a, d) = (self.random() * std::f32::consts::TAU, self.random().sqrt());
        Vec2::from_angle(a) * (d * self.brush.jitter * 2.0 * r)
    }
    fn channels(&self, l: &Layer) -> Channels {
        match self.brush.tool {
            Tool::Paint => self.brush.material.channels(),
            _ => self
                .brush
                .channels
                .iter()
                .filter(|c| l.channels().has(*c))
                .fold(Channels::NONE, Channels::with),
        }
    }

    fn flat(&mut self, layer: &mut Layer, size: u32, knots: &[Knot], dirty: &mut DirtyTiles) {
        let brush = self.brush.clone();
        for k in knots {
            let (r, flow) = self.pressed(k);
            if r <= 0.0 || flow <= 0.0 {
                continue;
            }
            let (c, angle) = (k.pos.truncate() + self.scatter(r), self.angle());
            for (m, flip) in brush.symmetry.mirrors().iter().enumerate() {
                let c = Vec2::new(
                    if flip.0 { size as f32 - c.x } else { c.x },
                    if flip.1 { size as f32 - c.y } else { c.y },
                );
                let tip = Tip::new(&brush, r, angle, *flip);
                if brush.tool == Tool::Smudge {
                    self.smudge_flat(layer, size, m, c, &tip, k.r, flow, dirty);
                    continue;
                }
                let patches = dab(&tip, c, size, brush.wrap);
                if brush.tool == Tool::Blur {
                    self.blur(layer, &patches, (r * 0.12).clamp(1.0, 16.0) as usize, flow, dirty);
                    continue;
                }
                for p in &patches {
                    self.mask.add(p, flow);
                    dirty.add(p.rect);
                }
            }
        }
    }

    fn solid(&mut self, layer: &mut Layer, mesh: &MeshIndex, dabs: &[Placed], dirty: &mut DirtyTiles) {
        let brush = self.brush.clone();
        for d in dabs {
            for (m, flip) in brush.symmetry.mirrors().iter().enumerate() {
                let mut hit = d.hit;
                if *flip != (false, false) {
                    let s = Vec3::new(if flip.0 { -1.0 } else { 1.0 }, if flip.1 { -1.0 } else { 1.0 }, 1.0);
                    // Nothing on the other side: the model is not symmetric there.
                    let Some(h) = mesh.nearest(hit.position * s, hit.normal * s, d.r) else { continue };
                    hit = h;
                }
                let tip = Tip::new(&brush, d.r, d.angle, *flip);
                let patches = mesh.splat(&hit, &tip);
                match brush.tool {
                    // No wider than the padding, or it would bring in the background around the islands.
                    Tool::Blur => {
                        let side =
                            patches.iter().map(|p| p.rect.w().max(p.rect.h())).max().unwrap_or(0) as f32;
                        self.blur(
                            layer,
                            &patches,
                            (side * 0.06).clamp(1.0, PADDING as f32 * 0.5) as usize,
                            d.flow,
                            dirty,
                        );
                    }
                    Tool::Smudge => self.smudge_solid(layer, m, &patches, d.flow, dirty),
                    _ => {
                        for p in &patches {
                            self.mask.add(p, d.flow);
                            dirty.add(p.rect);
                        }
                    }
                }
            }
        }
    }

    /// Part of the dragged paint that stays on the finger from one dab to the next, so that it is carried in
    /// proportion to the brush. The rest is taken from the surface: half as it is, so that rubbing mixes, and half as it was
    /// before the stroke, or the finger would only find what it has just left and never let go of it.
    fn keep(&self) -> f32 {
        let o = self.brush.opacity.clamp(0.0, 1.0);
        if o <= 0.0 { 0.0 } else { (-2.0 * self.brush.spacing * (1.0 - o) / o).exp() }
    }

    fn smudge_flat(
        &mut self,
        layer: &mut Layer,
        size: u32,
        mirror: usize,
        c: Vec2,
        tip: &Tip,
        full: f32,
        flow: f32,
        dirty: &mut DirtyTiles,
    ) {
        let (keep, wrap) = (self.keep(), self.brush.wrap);
        // Always the same grid, with room for the whole brush, even if the pressure makes it smaller now.
        let half = (full * std::f32::consts::SQRT_2 + 2.0).ceil() as i64;
        let side = (2 * half) as usize;
        let (ox, oy) = (c.x.round() as i64 - half, c.y.round() as i64 - half);
        let inside = |v: i64| {
            if wrap {
                Some(v.rem_euclid(size as i64) as u32)
            } else {
                (v >= 0 && v < size as i64).then_some(v as u32)
            }
        };
        let channels = self.channels(layer);
        let lock = layer.lock_alpha;
        for ch in channels.iter() {
            let Some(plane) = &mut layer.planes[ch as usize] else { continue };
            let read = |plane: &Plane, i: usize| {
                let (x, y) = (ox + (i % side) as i64, oy + (i / side) as i64);
                // The border goes on outside, so nothing empty is dragged in.
                let at = |v: i64| inside(v).unwrap_or(v.clamp(0, size as i64 - 1) as u32);
                plane.get(at(x), at(y))
            };
            let Some(carried) = &mut self.carried[mirror][ch as usize] else {
                self.carried[mirror][ch as usize] =
                    Some((0..side * side).into_par_iter().map(|i| read(plane, i)).collect());
                continue;
            };
            let (p, before) = (&*plane, self.before.planes[ch as usize].as_ref());
            let new: Vec<(f32, Vec4)> = carried
                .par_iter_mut()
                .enumerate()
                .with_min_len(4096)
                .map(|(i, k)| {
                    let cur = read(p, i);
                    *k = before.map_or(Vec4::ZERO, |b| read(b, i)).lerp(cur, 0.5).lerp(*k, keep);
                    let at =
                        Vec2::new((ox + (i % side) as i64) as f32, (oy + (i / side) as i64) as f32) + 0.5 - c;
                    let a = tip.at(at, 1.0) * flow;
                    (a, toward(cur, *k, a, lock))
                })
                .collect();
            for (i, (a, v)) in new.into_iter().enumerate() {
                if a <= 0.0 {
                    continue;
                }
                if let (Some(x), Some(y)) = (inside(ox + (i % side) as i64), inside(oy + (i / side) as i64)) {
                    put(plane, x, y, v);
                    dirty.add(Rect::new(x, y, x + 1, y + 1));
                }
            }
        }
    }

    fn smudge_solid(
        &mut self,
        layer: &mut Layer,
        mirror: usize,
        patches: &[Patch],
        flow: f32,
        dirty: &mut DirtyTiles,
    ) {
        let keep = self.keep();
        let lock = layer.lock_alpha;
        for ch in self.channels(layer).iter() {
            let Some(plane) = &mut layer.planes[ch as usize] else { continue };
            let (mut sum, mut w) = (Vec4::ZERO, 0.0);
            let before = self.before.planes[ch as usize].as_ref();
            for p in patches {
                each(p, |x, y, c| {
                    sum += before.map_or(Vec4::ZERO, |b| b.get(x, y)).lerp(plane.get(x, y), 0.5) * c;
                    w += c;
                });
            }
            if w <= 0.0 {
                continue;
            }
            let mean = sum / w;
            let Some(k) = self.carried[mirror][ch as usize].as_mut().and_then(|v| v.first_mut()) else {
                self.carried[mirror][ch as usize] = Some(vec![mean]);
                continue;
            };
            *k = mean.lerp(*k, keep);
            for p in patches {
                each(p, |x, y, c| {
                    let v = toward(plane.get(x, y), *k, c * flow, lock);
                    put(plane, x, y, v);
                });
                dirty.add(p.rect);
            }
        }
    }

    fn blur(
        &mut self,
        layer: &mut Layer,
        patches: &[Patch],
        radius: usize,
        flow: f32,
        dirty: &mut DirtyTiles,
    ) {
        let (lock, amount) = (layer.lock_alpha, flow * self.brush.opacity.clamp(0.0, 1.0));
        let m = radius * 2;
        for ch in self.channels(layer).iter() {
            let Some(plane) = &mut layer.planes[ch as usize] else { continue };
            // All of them from the same picture, before writing any.
            let soft: Vec<Vec<Vec4>> = patches
                .par_iter()
                .map(|p| {
                    let (w, h) = (p.rect.w() as usize + 2 * m, p.rect.h() as usize + 2 * m);
                    let mut v = plane.region(p.rect.x0 as i64 - m as i64, p.rect.y0 as i64 - m as i64, w, h);
                    // Two boxes look like a round lens.
                    for _ in 0..2 {
                        v = box_blur_turned(&box_blur_turned(&v, w, radius), h, radius);
                    }
                    v
                })
                .collect();
            for (p, s) in patches.iter().zip(&soft) {
                let w = p.rect.w() as usize + 2 * m;
                each(p, |x, y, c| {
                    let b = s[((y - p.rect.y0) as usize + m) * w + (x - p.rect.x0) as usize + m];
                    let v = toward(plane.get(x, y), b, c * amount, lock);
                    put(plane, x, y, v);
                });
                dirty.add(p.rect);
            }
        }
    }
}

fn each(p: &Patch, mut f: impl FnMut(u32, u32, f32)) {
    for (row, y) in p.cov.chunks_exact(p.rect.w() as usize).zip(p.rect.y0..) {
        for (c, x) in row.iter().zip(p.rect.x0..) {
            if *c > 0.0 {
                f(x, y, *c);
            }
        }
    }
}
fn put(p: &mut Plane, x: u32, y: u32, v: Vec4) {
    let c = p.comps;
    pack(
        v,
        &mut Plane::writable(&mut p.tiles[(y / TILE * p.n + x / TILE) as usize], c)[index(x, y) * c..][..c],
    );
}
fn toward(cur: Vec4, to: Vec4, a: f32, lock: bool) -> Vec4 {
    let v = cur.lerp(to, a);
    if !lock {
        v
    } else if v.w > 0.0 {
        v * (cur.w / v.w)
    } else {
        cur
    }
}
/// Average of `2r+1` texels along the rows, with the result turned: twice gives both directions.
fn box_blur_turned(v: &[Vec4], w: usize, r: usize) -> Vec<Vec4> {
    let h = v.len() / w;
    let mut out = vec![Vec4::ZERO; v.len()];
    let k = 1.0 / (2 * r + 1) as f32;
    for y in 0..h {
        let row = &v[y * w..][..w];
        let at = |i: isize| row[i.clamp(0, w as isize - 1) as usize];
        let mut sum: Vec4 = (-(r as isize)..=r as isize).map(at).sum();
        for x in 0..w {
            out[x * h + y] = (sum * k).clamp(Vec4::ZERO, Vec4::ONE);
            sum += at((x + r + 1) as isize) - at(x as isize - r as isize);
        }
    }
    out
}

/// Coverage of a dab on the canvas, in one piece, or several if it goes around the borders.
fn dab(tip: &Tip, c: Vec2, size: u32, wrap: bool) -> Vec<Patch> {
    let (reach, s) = (tip.reach(1.0), size as f32);
    let turns: &[f32] = if wrap { &[-1.0, 0.0, 1.0] } else { &[0.0] };
    let c = if wrap { c - (c / s).floor() * s } else { c };
    let mut out = vec![];
    for j in turns {
        for i in turns {
            let c = c + Vec2::new(*i, *j) * s;
            let (lo, hi) = ((c - reach).floor(), (c + reach).ceil());
            let r = Rect::clipped(lo.x as i64, lo.y as i64, hi.x as i64, hi.y as i64, size);
            if r.is_empty() {
                continue;
            }
            let mut cov = vec![0f32; r.area()];
            cov.par_chunks_exact_mut(r.w() as usize).with_min_len(64).zip(r.y0..r.y1).for_each(|(row, y)| {
                for (v, x) in row.iter_mut().zip(r.x0..) {
                    *v = tip.at(Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - c, 1.0);
                }
            });
            out.push(Patch { rect: r, cov });
        }
    }
    out
}

impl PaintDoc {
    /// Start painting on the active layer. Everything until [`Self::end_stroke`] is one undo step.
    /// Fails, with a message for the user, if that layer cannot be painted.
    pub fn begin_stroke(&mut self, brush: &Brush) -> Result<()> {
        self.end_stroke();
        let layer = self.paintable()?;
        ensure!(
            [
                brush.size,
                brush.hardness,
                brush.flow,
                brush.opacity,
                brush.angle,
                brush.jitter,
                brush.angle_jitter
            ]
            .iter()
            .all(|v| v.is_finite()),
            "pincel no válido"
        );
        let mut brush = brush.clone();
        // What is dragged is left again at every dab: with more distance between them it shows as stripes.
        if brush.tool == Tool::Smudge {
            brush.spacing = 0.03;
        }
        self.stroke = Some(Stroke {
            brush,
            layer,
            before: self.state.layers[layer].clone(),
            old: self.state.clone(),
            mask: Mask::new(self.size),
            path: None,
            random: (self.revision as u32).wrapping_mul(0x9E37_79B1) | 1,
            carried: vec![Default::default(); 4],
            offset: None,
            last: None,
            changed: false,
        });
        Ok(())
    }
    pub fn is_painting(&self) -> bool {
        self.stroke.is_some()
    }
    /// Continue the stroke on the flat canvas. Points outside the canvas are fine.
    pub fn stroke_to(&mut self, p: StrokePoint) {
        let Some(mut s) = self.stroke.take() else { return };
        if p.uv.is_finite() {
            let pos = p.uv.clamp(Vec2::splat(-2.0), Vec2::splat(3.0)) * self.size as f32;
            let k = Knot {
                pos: pos.extend(0.0),
                normal: Vec3::ZERO,
                r: s.brush.size.clamp(0.0, 2.0 * self.size as f32) / 2.0,
                pressure: pressure(p.pressure),
            };
            self.source_offset(&mut s, pos);
            let knots = s.advance(false, k, 0.5);
            let mut dirty = DirtyTiles::new(self.size);
            s.flat(Arc::make_mut(&mut self.state.layers[s.layer]), self.size, &knots, &mut dirty);
            self.finish_dabs(&mut s, dirty);
        }
        self.stroke = Some(s);
    }
    /// Continue the stroke on a model. `radius` in the units of its positions, so that the brush has the same size
    /// everywhere, whatever the UVs; `pen` is the pressure, 1 for a mouse. Between points the stroke follows the surface. Call [`Self::lift`] when the
    /// pointer leaves the model.
    pub fn stroke_to_3d(&mut self, mesh: &MeshIndex, hit: HitPoint, radius: f32, pen: f32) -> Result<()> {
        self.check_mesh(Some(mesh))?;
        let Some(mut s) = self.stroke.take() else { return Ok(()) };
        if hit.position.is_finite() && hit.normal.is_finite() && radius.is_finite() && radius > 0.0 {
            if hit.uv.is_finite() {
                self.source_offset(&mut s, hit.uv * self.size as f32);
            }
            let first = s.path.as_ref().is_none_or(|p| !p.0);
            let k = Knot {
                pos: hit.position,
                normal: hit.normal.normalize_or_zero(),
                r: radius,
                pressure: pressure(pen),
            };
            let from = s.last.map(|l| l.0.position);
            // The path only gives points to bring to the surface; the dabs go at even distances measured on it.
            let knots = s.advance(true, k, radius * 0.01);
            let gap = from.filter(|_| !first).map_or(0.0, |p| p.distance(hit.position));
            let mut dabs = vec![];
            for k in knots {
                let (r, flow) = s.pressed(&k);
                if r <= 0.0 || flow <= 0.0 {
                    continue;
                }
                // The path cuts straight through the model: bring it back to the surface. When that is far, as between
                // two fingers, there is nothing to paint there.
                let Some(h) = mesh.nearest(k.pos, k.normal, k.r + gap * 0.25) else { continue };
                let step = (s.brush.spacing.max(0.01) * 2.0 * r).max(radius * 0.02);
                let mut hits = vec![];
                if let Some((l, left)) = s.last.filter(|_| !first) {
                    let (mut way, mut left, mut prev) = (vec![], left, l);
                    bridge(mesh, &l, &h, step, 10, &mut way);
                    way.push(h);
                    for h in way {
                        let mut d = prev.position.distance(h.position);
                        // Still far: there is a hole in between. The line starts again on the other side.
                        if d > step * 1.7 {
                            hits.push(h);
                            left = step;
                            d = 0.0;
                            prev = h;
                        }
                        while d >= left && d > 0.0 {
                            let p = prev.position.lerp(h.position, left / d);
                            prev = mesh.nearest(p, prev.normal + h.normal, step).unwrap_or(h);
                            hits.push(prev);
                            d = (d - left).max(0.0);
                            left = step;
                        }
                        left -= d;
                        prev = h;
                    }
                    s.last = Some((h, left));
                } else {
                    hits.push(h);
                    s.last = Some((h, step));
                }
                for mut h in hits {
                    let (o, angle) = (s.scatter(r), s.angle());
                    if o != Vec2::ZERO {
                        let (a, b) = h.normal.any_orthonormal_pair();
                        let Some(x) = mesh.nearest(h.position + a * o.x + b * o.y, h.normal, r) else {
                            continue;
                        };
                        h = x;
                    }
                    dabs.push(Placed { hit: h, r, flow, angle });
                }
            }
            let mut dirty = DirtyTiles::new(self.size);
            s.solid(Arc::make_mut(&mut self.state.layers[s.layer]), mesh, &dabs, &mut dirty);
            self.finish_dabs(&mut s, dirty);
        }
        self.stroke = Some(s);
        Ok(())
    }
    /// The pointer left the surface: the next point starts a separate line of the same stroke.
    pub fn lift(&mut self) {
        if let Some(s) = &mut self.stroke {
            s.path = None;
            s.last = None;
            s.carried = vec![Default::default(); 4];
        }
    }
    /// Finish the stroke as one undo step. False if it changed nothing.
    pub fn end_stroke(&mut self) -> bool {
        let Some(s) = self.stroke.take() else { return false };
        if !s.changed {
            self.state = s.old;
            return false;
        }
        Arc::make_mut(&mut self.state.layers[s.layer]).trim();
        let label = match s.brush.tool {
            Tool::Paint => "Pincel",
            Tool::Erase => "Borrador",
            Tool::Smudge => "Difuminar",
            Tool::Clone { .. } => "Clonar",
            Tool::Blur => "Desenfocar",
        };
        // Erasing everything in a channel makes its map disappear.
        self.revision += 1;
        self.push_history(s.old, label, None);
        true
    }
    /// Forget the stroke in progress.
    pub fn cancel_stroke(&mut self) {
        let Some(s) = self.stroke.take() else { return };
        let now = std::mem::replace(&mut self.state, s.old);
        self.cache.mark_difference(&now, &self.state);
        self.revision += 1;
    }

    fn source_offset(&self, s: &mut Stroke, start: Vec2) {
        if let (Tool::Clone { source }, None) = (s.brush.tool, s.offset) {
            s.offset = Some(if source.is_finite() {
                (source * self.size as f32 - start).round().as_ivec2()
            } else {
                IVec2::ZERO
            });
        }
    }
    fn finish_dabs(&mut self, s: &mut Stroke, dirty: DirtyTiles) {
        if dirty.is_empty() {
            return;
        }
        let size = self.size;
        let layer = Arc::make_mut(&mut self.state.layers[s.layer]);
        let channels = s.channels(if s.brush.tool == Tool::Paint { layer } else { &s.before });
        let (mask, opacity) = (Some(&s.mask), s.brush.opacity.clamp(0.0, 1.0));
        match s.brush.tool {
            Tool::Paint => {
                let m: [Vec4; 5] = Channel::ALL.map(|c| s.brush.material.source(c).unwrap_or(Vec4::ZERO));
                apply(layer, &s.before, size, channels, &dirty, mask, opacity, false, |c, _, _| {
                    m[c as usize]
                });
            }
            Tool::Erase => {
                apply(layer, &s.before, size, channels, &dirty, mask, opacity, true, |_, _, _| Vec4::ZERO)
            }
            Tool::Clone { .. } => {
                let (o, n) = (s.offset.unwrap_or(IVec2::ZERO), size as i32);
                let from = &s.before.planes;
                apply(layer, &s.before, size, channels, &dirty, mask, opacity, false, |c, x, y| {
                    let (mut x, mut y) = (x as i32 + o.x, y as i32 + o.y);
                    if s.brush.wrap {
                        (x, y) = (x.rem_euclid(n), y.rem_euclid(n));
                    }
                    if x < 0 || y < 0 || x >= n || y >= n {
                        return Vec4::ZERO;
                    }
                    from[c as usize].as_ref().map_or(Vec4::ZERO, |p| p.get(x as u32, y as u32))
                });
            }
            Tool::Smudge | Tool::Blur => {}
        }
        for c in channels.iter() {
            self.cache.mark(&self.state, s.layer, c, &dirty);
        }
        s.changed = true;
        self.revision += 1;
    }
}
impl Stroke {
    /// Dabs from the last point to this one. Changing between the canvas and the model starts another line.
    fn advance(&mut self, solid: bool, k: Knot, min_step: f32) -> Vec<Knot> {
        let mut out = vec![];
        match &mut self.path {
            Some((s, p)) if *s == solid => p.to(k, &mut out),
            _ => {
                self.path = Some((
                    solid,
                    Path::start(
                        k,
                        if solid { self.brush.spacing * 0.5 } else { self.brush.spacing },
                        min_step,
                        &mut out,
                    ),
                ))
            }
        }
        out
    }
}
/// Dabs between two that ended too far from each other, as happens around a corner. If the middle falls on one of them
/// there is a hole between both, not a surface.
fn bridge(mesh: &MeshIndex, a: &HitPoint, b: &HitPoint, step: f32, depth: u32, out: &mut Vec<HitPoint>) {
    let d = a.position.distance(b.position);
    if depth == 0 || d <= step * 1.6 {
        return;
    }
    let Some(m) = mesh.nearest(a.position.midpoint(b.position), a.normal + b.normal, d * 0.5) else { return };
    if m.position.distance(a.position) < step * 0.25 || m.position.distance(b.position) < step * 0.25 {
        return;
    }
    bridge(mesh, a, &m, step, depth - 1, out);
    out.push(m);
    bridge(mesh, &m, b, step, depth - 1, out);
}
fn pressure(p: f32) -> f32 {
    if p.is_finite() { p.clamp(0.0, 1.0) } else { 1.0 }
}
