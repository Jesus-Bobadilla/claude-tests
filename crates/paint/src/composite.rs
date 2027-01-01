//! From layers to finished maps: only what changed is computed and sent to the GPU.
//!
//! The finished maps live in memory as 8 bit pictures with all their mip levels. Mips are made here and not on the GPU so
//! that they can be refreshed by rectangles, averaged in linear light, weighted by alpha, and with normals of length 1.
use crate::{
    blend::*,
    doc::{PaintDoc, State},
    layer::*,
    material::*,
    tiles::*,
};
use anyhow::{Context, Result};
use glam::{Vec3, Vec4};
use image::RgbaImage;
use rayon::prelude::*;
use std::{
    path::Path,
    sync::{Arc, OnceLock},
};
use ve_gpu::{Gpu, GpuImage, PaintedMaps};

/// What [`PaintDoc::export_png`] writes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExportMap {
    Channel(Channel),
    /// Tangent space, +Y up.
    Normal,
    /// Green = roughness, blue = metal, as in glTF.
    MetalRough,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MapKind {
    Color,
    MetalRough,
    Normal,
    Emission,
}
impl MapKind {
    const ALL: [Self; 4] = [Self::Color, Self::MetalRough, Self::Normal, Self::Emission];
    fn channels(self) -> Channels {
        match self {
            Self::Color => Channels::only(Channel::Color),
            Self::MetalRough => Channels::only(Channel::Roughness).with(Channel::Metallic),
            Self::Normal => Channels::only(Channel::Height),
            Self::Emission => Channels::only(Channel::Emission),
        }
    }
    fn srgb(self) -> bool {
        matches!(self, Self::Color | Self::Emission)
    }
}

/// A finished map, with its copy on the GPU.
pub(crate) struct Map {
    pub levels: Vec<Vec<[u8; 4]>>,
    texture: Option<(wgpu::Device, GpuImage)>,
    /// Changed in memory and not yet sent.
    pending: Vec<Rect>,
}

/// The composited result and what part of it is out of date.
pub(crate) struct Cache {
    size: u32,
    dirty: [DirtyTiles; 5],
    pub maps: [Option<Map>; 4],
    /// 16 bits, because 8 would show as steps in the relief.
    height: Vec<u16>,
}

impl Cache {
    pub fn new(size: u32) -> Self {
        Self {
            size,
            dirty: std::array::from_fn(|_| DirtyTiles::new(size)),
            maps: Default::default(),
            height: vec![],
        }
    }

    /// Part of a layer changed during a stroke. With clipping, one channel of a layer can show others.
    pub fn mark(&mut self, state: &State, layer: usize, ch: Channel, d: &DirtyTiles) {
        if grouped(&state.layers, layer) {
            for x in &mut self.dirty {
                x.merge(d);
            }
        } else {
            self.dirty[ch as usize].merge(d);
        }
    }
    /// Mark what looks different between two states. Cheap: tiles that did not change are the same object.
    pub fn mark_difference(&mut self, a: &State, b: &State) {
        if a.background != b.background {
            for d in &mut self.dirty {
                d.add_all();
            }
        }
        if a.height_scale != b.height_scale || a.wrap != b.wrap {
            self.dirty[Channel::Height as usize].add_all();
        }
        let clips = a.layers.iter().chain(&b.layers).any(|l| l.clip);
        let group =
            |l: &Layer| [a, b].into_iter().any(|s| s.index(l.id).is_some_and(|i| grouped(&s.layers, i)));
        let whole = |cache: &mut Self, l: &Layer| {
            let all = group(l);
            for ch in Channel::ALL {
                for t in 0..cache.dirty[0].count() {
                    if l.in_tile(ch, t) {
                        cache.mark_tile(ch, t, all);
                    }
                }
            }
        };
        let same = a.layers.iter().zip(&b.layers).take_while(|(x, y)| x.id == y.id).count();
        let tail = a.layers[same..]
            .iter()
            .rev()
            .zip(b.layers[same..].iter().rev())
            .take_while(|(x, y)| x.id == y.id)
            .count();
        // Added, removed or moved.
        for l in a.layers[same..a.layers.len() - tail].iter().chain(&b.layers[same..b.layers.len() - tail]) {
            whole(self, l);
        }
        // What a clipped layer shows depends on the one below, which may be another now.
        if clips && (same < a.layers.len() || same < b.layers.len()) {
            for l in b.layers.iter().filter(|l| l.clip) {
                whole(self, l);
            }
        }
        let pairs = a.layers[..same]
            .iter()
            .zip(&b.layers[..same])
            .chain(a.layers[a.layers.len() - tail..].iter().zip(&b.layers[b.layers.len() - tail..]));
        for (x, y) in pairs.filter(|(x, y)| !Arc::ptr_eq(x, y)) {
            if !x.same_settings(y) || x.on_surface != y.on_surface {
                whole(self, x);
                whole(self, y);
                if x.clip != y.clip || x.visible != y.visible {
                    for l in b.layers.iter().filter(|l| l.clip) {
                        whole(self, l);
                    }
                }
                continue;
            }
            for ch in Channel::ALL {
                for t in 0..self.dirty[0].count() {
                    let p = |l: &Layer| {
                        l.planes[ch as usize].as_ref().and_then(|p| p.tiles[t].as_ref()).map(|t| t.as_ptr())
                    };
                    if p(x) != p(y) {
                        self.mark_tile(ch, t, group(x));
                    }
                }
            }
        }
    }
    fn mark_tile(&mut self, ch: Channel, t: usize, all: bool) {
        if all {
            for d in &mut self.dirty {
                d.add_tile(t);
            }
        } else {
            self.dirty[ch as usize].add_tile(t);
        }
    }

    /// Bring these maps up to date in memory.
    pub fn update(&mut self, state: &State, kinds: impl Iterator<Item = MapKind>) {
        let size = self.size;
        for kind in kinds {
            if self.maps[kind as usize].is_none() {
                let levels =
                    (0..=size.ilog2()).map(|l| vec![[255u8; 4]; ((size >> l) as usize).pow(2)]).collect();
                self.maps[kind as usize] = Some(Map { levels, texture: None, pending: vec![] });
                if kind == MapKind::Normal {
                    self.height = vec![0; (size * size) as usize];
                }
                for ch in kind.channels().iter() {
                    self.dirty[ch as usize].add_all();
                }
            }
            let mut changed = DirtyTiles::new(size);
            for ch in kind.channels().iter() {
                let dirty = &mut self.dirty[ch as usize];
                if dirty.is_empty() {
                    continue;
                }
                let parts: Vec<(Rect, Vec<Vec4>)> = dirty
                    .iter()
                    .collect::<Vec<_>>()
                    .into_par_iter()
                    .map(|(t, r)| (r, region(state, ch, t, r)))
                    .collect();
                changed.merge(dirty);
                dirty.clear();
                let Some(map) = &mut self.maps[kind as usize] else { continue };
                let base = &mut map.levels[0];
                for (r, v) in &parts {
                    for (row, y) in v.chunks_exact(r.w() as usize).zip(r.y0..) {
                        let i = (y * size + r.x0) as usize;
                        let out = &mut base[i..i + row.len()];
                        match kind {
                            MapKind::Color => {
                                for (o, v) in out.iter_mut().zip(row) {
                                    *o = straight(*v);
                                }
                            }
                            MapKind::Emission => {
                                for (o, v) in out.iter_mut().zip(row) {
                                    *o = byte4(v.truncate().extend(1.0));
                                }
                            }
                            MapKind::MetalRough => {
                                let c = if ch == Channel::Roughness { 1 } else { 2 };
                                for (o, v) in out.iter_mut().zip(row) {
                                    o[c] = byte(v.x);
                                }
                            }
                            MapKind::Normal => {
                                for (o, v) in self.height[i..i + row.len()].iter_mut().zip(row) {
                                    *o = (v.x * 65535.0 + 0.5) as u16;
                                }
                            }
                        }
                    }
                }
            }
            if changed.is_empty() {
                continue;
            }
            let Some(map) = &mut self.maps[kind as usize] else { continue };
            let mut rects: Vec<Rect> = changed.iter().map(|x| x.1).collect();
            let clear = state.background.source(Channel::Color).is_none_or(|c| c.w < 1.0);
            if kind == MapKind::Normal || (kind == MapKind::Color && clear) {
                // These look at the texels around.
                let mut grown = DirtyTiles::new(size);
                for r in &rects {
                    grow(*r, size, |r| grown.add(r));
                }
                rects = grown.iter().map(|x| x.1).collect();
                if kind == MapKind::Normal {
                    normals(&self.height, size, state, &rects, &mut map.levels[0]);
                } else {
                    bleed(size, state, &rects, &mut map.levels[0]);
                }
            }
            if rects.iter().map(Rect::area).sum::<usize>() * 2 > (size * size) as usize {
                rects = vec![Rect::new(0, 0, size, size)];
            }
            for r in &rects {
                mips(kind, &mut map.levels, size, *r);
            }
            map.pending.extend(rects);
            if map.texture.is_none() {
                map.pending.clear();
            }
        }
    }

    fn upload(&mut self, gpu: &Gpu, kind: MapKind) -> Option<GpuImage> {
        let size = self.size;
        let map = self.maps[kind as usize].as_mut()?;
        let image = match &map.texture {
            Some((d, t)) if *d == gpu.device => t.clone(),
            _ => {
                let f = if kind.srgb() {
                    wgpu::TextureFormat::Rgba8UnormSrgb
                } else {
                    wgpu::TextureFormat::Rgba8Unorm
                };
                let t = gpu.texture(size, size, f, map.levels.len() as u32, "painted");
                map.texture = Some((gpu.device.clone(), t.clone()));
                map.pending = vec![Rect::new(0, 0, size, size)];
                t
            }
        };
        if map.pending.iter().map(Rect::area).sum::<usize>() > (size * size) as usize {
            map.pending = vec![Rect::new(0, 0, size, size)];
        }
        for mut r in map.pending.drain(..) {
            for (l, data) in map.levels.iter().enumerate() {
                if l > 0 {
                    r = half(r);
                }
                let w = size >> l;
                gpu.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &image.texture,
                        mip_level: l as u32,
                        origin: wgpu::Origin3d { x: r.x0, y: r.y0, z: 0 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    data[(r.y0 * w + r.x0) as usize..((r.y1 - 1) * w + r.x1) as usize].as_flattened(),
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(w * 4),
                        rows_per_image: None,
                    },
                    wgpu::Extent3d { width: r.w(), height: r.h(), depth_or_array_layers: 1 },
                );
            }
        }
        Some(image)
    }
}

fn byte(v: f32) -> u8 {
    (v * 255.0 + 0.5) as u8
}
fn byte4(v: Vec4) -> [u8; 4] {
    (v * 255.0 + Vec4::splat(0.5)).to_array().map(|v| v as u8)
}
fn straight(v: Vec4) -> [u8; 4] {
    if v.w > 0.0 { byte4((v / v.w).truncate().extend(v.w)) } else { [0; 4] }
}

/// Is this layer clipped, or does it clip another?
fn grouped(l: &[Arc<Layer>], i: usize) -> bool {
    l[i].clip || l.get(i + 1).is_some_and(|l| l.clip)
}

/// Blend all the layers in a rectangle of one tile.
fn region(state: &State, ch: Channel, tile: usize, r: Rect) -> Vec<Vec4> {
    let bg = state.background.source(ch).unwrap_or(Vec4::ZERO);
    let mut acc = vec![bg; r.area()];
    let (mut src, mut top) = (vec![], vec![]);
    let mut i = 0;
    while i < state.layers.len() {
        let base = &state.layers[i];
        let n = state.layers[i + 1..].iter().take_while(|l| l.clip).count();
        let clipped = &state.layers[i + 1..i + 1 + n];
        i += 1 + n;
        // The layers clipped to a hidden one are hidden too.
        if !base.visible || base.opacity <= 0.0 {
            continue;
        }
        let mut some = base.source(ch, tile, r, &mut src);
        let active = |l: &&Arc<Layer>| l.visible && l.opacity > 0.0 && l.in_tile(ch, tile);
        if clipped.iter().any(|l| active(&l)) {
            if !some {
                src.clear();
                src.resize(r.area(), Vec4::ZERO);
            }
            let cover = coverage(base, tile, r);
            // Where the base has this channel the clipped layers change it; where it only has others, they stand alone.
            let mut alone = vec![Vec4::ZERO; r.area()];
            for l in clipped.iter().filter(active) {
                if !l.source(ch, tile, r, &mut top) {
                    continue;
                }
                for ((g, a), s) in src.iter_mut().zip(&mut alone).zip(&top) {
                    let s = *s * l.opacity;
                    *g = atop(l.blend, *g, s);
                    *a = over(l.blend, *a, s);
                }
            }
            for ((g, a), c) in src.iter_mut().zip(&alone).zip(&cover) {
                *g += *a * (c - g.w).max(0.0);
            }
            some = true;
        }
        if !some {
            continue;
        }
        if base.blend == ve_core::BlendMode::Normal {
            for (a, s) in acc.iter_mut().zip(&src) {
                *a = over(ve_core::BlendMode::Normal, *a, *s * base.opacity);
            }
        } else {
            for (a, s) in acc.iter_mut().zip(&src) {
                *a = over(base.blend, *a, *s * base.opacity);
            }
        }
    }
    acc
}
/// How much a layer covers, whatever the channel.
fn coverage(l: &Layer, tile: usize, r: Rect) -> Vec<f32> {
    let mut out = vec![0f32; r.area()];
    let mut v = vec![];
    for ch in l.channels().iter() {
        if l.source(ch, tile, r, &mut v) {
            for (o, v) in out.iter_mut().zip(&v) {
                *o = o.max(v.w);
            }
        }
    }
    out
}
/// Pixels of `low` with `top` over them into `out`, both with their opacity applied. `clip`: `top` is clipped to `low`.
pub(crate) fn merge(out: &mut Layer, low: &Layer, top: &Layer, clip: bool, size: u32) {
    for ch in low.channels().union(top.channels()).iter() {
        let p = out.planes[ch as usize].get_or_insert_with(|| Plane::new(size, ch.comps()));
        let n = p.n;
        p.tiles.par_iter_mut().enumerate().for_each(|(t, slot)| {
            let r = Rect::of_tile(t, n);
            let (mut a, mut b) = (vec![], vec![]);
            let (la, lb) = (low.source(ch, t, r, &mut a), top.source(ch, t, r, &mut b));
            if !la && !lb {
                return;
            }
            if !la {
                a.resize(r.area(), Vec4::ZERO);
            }
            if !lb {
                b.resize(r.area(), Vec4::ZERO);
            }
            let cover = if clip { coverage(low, t, r) } else { vec![] };
            for (i, d) in Plane::writable(slot, ch.comps()).chunks_exact_mut(ch.comps()).enumerate() {
                let s = b[i] * top.opacity;
                let v = if clip {
                    atop(top.blend, a[i], s) + s * (cover[i] - a[i].w).max(0.0)
                } else {
                    over(top.blend, a[i] * low.opacity, s)
                };
                pack(if clip { v * low.opacity } else { v }, d);
            }
        });
    }
    out.trim();
}

/// A rectangle and the texels around it, which may be on the other side.
fn grow(r: Rect, size: u32, mut f: impl FnMut(Rect)) {
    let (x0, x1, y0, y1) = (r.x0 as i64 - 1, r.x1 as i64 + 1, r.y0 as i64 - 1, r.y1 as i64 + 1);
    let s = size as i64;
    f(Rect::clipped(x0, y0, x1, y1, size));
    for (dx, dy) in [(s, 0), (-s, 0), (0, s), (0, -s), (s, s), (s, -s), (-s, s), (-s, -s)] {
        f(Rect::clipped(x0 + dx, y0 + dy, x1 + dx, y1 + dy, size));
    }
}
/// Compute rectangles of a picture in parallel, from its current content, and then write them. `None` leaves a texel alone.
fn fill_rects(
    out: &mut [[u8; 4]],
    size: u32,
    rects: &[Rect],
    f: impl Fn(&[[u8; 4]], u32, u32) -> Option<[u8; 4]> + Sync,
) {
    let src = &*out;
    let parts: Vec<Vec<Option<[u8; 4]>>> = rects
        .par_iter()
        .map(|r| {
            (r.y0..r.y1).flat_map(|y| (r.x0..r.x1).map(move |x| (x, y))).map(|(x, y)| f(src, x, y)).collect()
        })
        .collect();
    for (r, p) in rects.iter().zip(parts) {
        for (row, y) in p.chunks_exact(r.w() as usize).zip(r.y0..) {
            for (v, x) in row.iter().zip(r.x0..) {
                if let Some(v) = v {
                    out[(y * size + x) as usize] = *v;
                }
            }
        }
    }
}
fn normals(h: &[u16], size: u32, state: &State, rects: &[Rect], out: &mut [[u8; 4]]) {
    let m = size - 1;
    let near = |v: u32, d: i32| {
        let w = v.wrapping_add_signed(d);
        if state.wrap {
            w & m
        } else if d < 0 {
            v.saturating_sub(1)
        } else {
            w.min(m)
        }
    };
    let scale = state.height_scale * size as f32 / (8.0 * 65535.0);
    fill_rects(out, size, rects, |_, x, y| {
        let (x0, x1, y0, y1) = (near(x, -1), near(x, 1), near(y, -1), near(y, 1));
        let g = |x: u32, y: u32| h[(y * size + x) as usize] as f32;
        let dx = g(x1, y0) + 2.0 * g(x1, y) + g(x1, y1) - g(x0, y0) - 2.0 * g(x0, y) - g(x0, y1);
        let dy = g(x0, y1) + 2.0 * g(x, y1) + g(x1, y1) - g(x0, y0) - 2.0 * g(x, y0) - g(x1, y0);
        // Downhill to the left points to -X. Rows go down and +Y goes up, so that sign flips twice.
        Some(normal_bytes(Vec3::new(-dx * scale, dy * scale, 1.0)))
    });
}
fn normal_bytes(n: Vec3) -> [u8; 4] {
    byte4((n.normalize_or(Vec3::Z) * 0.5 + 0.5).extend(1.0))
}

/// Fully transparent texels take the colour of their neighbours: filtering mixes colours without looking at the alpha,
/// and black would show as a dark line around the paint.
fn bleed(size: u32, state: &State, rects: &[Rect], out: &mut [[u8; 4]]) {
    let bg = state
        .background
        .color
        .map_or([0; 4], |[r, g, b, _]| byte4(Vec4::new(r, g, b, 0.0).clamp(Vec4::ZERO, Vec4::ONE)));
    // The colour given to transparent texels must not spread, and with alpha 0 it weighs nothing.
    fill_rects(out, size, rects, |src, x, y| {
        if src[(y * size + x) as usize][3] != 0 {
            return None;
        }
        let (mut sum, mut w) = ([0u32; 3], 0u32);
        for (i, j) in [
            (0, 1),
            (1, 0),
            (0, size - 1),
            (size - 1, 0),
            (1, 1),
            (1, size - 1),
            (size - 1, 1),
            (size - 1, size - 1),
        ] {
            let p = src[((y + j) % size * size + (x + i) % size) as usize];
            for c in 0..3 {
                sum[c] += p[c] as u32 * p[3] as u32;
            }
            w += p[3] as u32;
        }
        let mean = |c: usize| (sum[c] + w / 2).checked_div(w).map(|v| v as u8);
        Some(match (mean(0), mean(1), mean(2)) {
            (Some(r), Some(g), Some(b)) => [r, g, b, 0],
            _ => bg,
        })
    });
}

fn half(r: Rect) -> Rect {
    Rect::new(r.x0 / 2, r.y0 / 2, r.x1.div_ceil(2), r.y1.div_ceil(2))
}
fn to_linear() -> &'static [f32; 256] {
    static T: OnceLock<[f32; 256]> = OnceLock::new();
    T.get_or_init(|| std::array::from_fn(|i| ve_gpu::srgb_to_linear(i as f32 / 255.0)))
}
fn to_srgb() -> &'static [u8] {
    static T: OnceLock<Vec<u8>> = OnceLock::new();
    T.get_or_init(|| (0..=65535).map(|i| byte(ve_gpu::linear_to_srgb(i as f32 / 65535.0))).collect())
}

/// Refresh all the smaller levels under a rectangle of the first one.
fn mips(kind: MapKind, levels: &mut [Vec<[u8; 4]>], size: u32, mut r: Rect) {
    let (lin, enc) = (to_linear(), to_srgb());
    let linear = |p: [u8; 4]| {
        Vec4::new(lin[p[0] as usize], lin[p[1] as usize], lin[p[2] as usize], p[3] as f32 / 255.0)
    };
    let plain = |p: [u8; 4]| Vec4::from(p.map(|v| v as f32)) / 255.0;
    for l in 1..levels.len() {
        r = half(r);
        let (a, b) = levels.split_at_mut(l);
        let (src, dst, w) = (&a[l - 1], &mut b[0], (size >> l) as usize);
        let row = |y: u32, out: &mut [[u8; 4]]| {
            let (s0, s1) =
                (&src[y as usize * 4 * w..][..2 * w], &src[(y as usize * 2 + 1) * 2 * w..][..2 * w]);
            for x in r.x0 as usize..r.x1 as usize {
                let q = [s0[2 * x], s0[2 * x + 1], s1[2 * x], s1[2 * x + 1]];
                out[x] = if q[0] == q[1] && q[0] == q[2] && q[0] == q[3] {
                    q[0]
                } else {
                    match kind {
                        MapKind::Color | MapKind::Emission => {
                            let q = q.map(linear);
                            let a = q[0].w + q[1].w + q[2].w + q[3].w;
                            let c = if a > 0.0 {
                                (q[0] * q[0].w + q[1] * q[1].w + q[2] * q[2].w + q[3] * q[3].w) / a
                            } else {
                                (q[0] + q[1] + q[2] + q[3]) / 4.0
                            };
                            let e = |v: f32| enc[(v * 65535.0 + 0.5) as u16 as usize];
                            [e(c.x), e(c.y), e(c.z), byte(a / 4.0)]
                        }
                        MapKind::MetalRough => {
                            byte4((plain(q[0]) + plain(q[1]) + plain(q[2]) + plain(q[3])) / 4.0)
                        }
                        MapKind::Normal => {
                            normal_bytes(q.map(|p| plain(p).truncate() * 2.0 - 1.0).iter().sum())
                        }
                    }
                };
            }
        };
        let rows = dst[r.y0 as usize * w..r.y1 as usize * w].par_chunks_exact_mut(w).zip(r.y0..r.y1);
        if r.area() > 32768 {
            rows.with_min_len(16).for_each(|(o, y)| row(y, o));
        } else {
            for (o, y) in dst[r.y0 as usize * w..r.y1 as usize * w].chunks_exact_mut(w).zip(r.y0..) {
                row(y, o);
            }
        }
    }
}

impl PaintDoc {
    /// Maps for the material, up to date. Call it as often as wanted: only what changed since the last time is computed
    /// and sent, and the textures stay the same objects. A map exists only if a visible layer touches one of its
    /// channels; painted values replace those of the material, they do not multiply them.
    pub fn maps(&mut self, gpu: &Gpu) -> PaintedMaps {
        let have = self.state.channels();
        let used = |k: &MapKind| k.channels().iter().any(|c| have.has(c));
        for k in MapKind::ALL.iter().filter(|k| !used(k)) {
            self.cache.maps[*k as usize] = None;
            if *k == MapKind::Normal {
                self.cache.height = vec![];
            }
        }
        self.cache.update(&self.state, MapKind::ALL.into_iter().filter(used));
        let mut up = |k| self.cache.upload(gpu, k);
        PaintedMaps {
            base_color: up(MapKind::Color),
            metal_rough: up(MapKind::MetalRough),
            normal: up(MapKind::Normal),
            emissive: up(MapKind::Emission),
        }
    }
    fn map(&mut self, k: MapKind) -> RgbaImage {
        self.cache.update(&self.state, std::iter::once(k));
        let px = self.cache.maps[k as usize].as_ref().map_or(vec![], |m| m.levels[0].as_flattened().to_vec());
        RgbaImage::from_raw(self.size, self.size, px).unwrap_or_default()
    }
    /// Finished channel as a picture, straight alpha. Channels with one value are grey.
    pub fn composite_rgba(&mut self, ch: Channel) -> RgbaImage {
        let grey = |v: u8| image::Rgba([v, v, v, 255]);
        match ch {
            Channel::Color => self.map(MapKind::Color),
            Channel::Emission => self.map(MapKind::Emission),
            Channel::Roughness | Channel::Metallic => {
                let c = if ch == Channel::Roughness { 1 } else { 2 };
                let mut m = self.map(MapKind::MetalRough);
                for p in m.pixels_mut() {
                    *p = grey(p.0[c]);
                }
                m
            }
            Channel::Height => {
                let mut m = self.map(MapKind::Normal);
                for (p, h) in m.pixels_mut().zip(&self.cache.height) {
                    *p = grey(((*h as u32 + 128) / 257) as u8);
                }
                m
            }
        }
    }
    /// Normal map made from the height.
    pub fn composite_normal(&mut self) -> RgbaImage {
        self.map(MapKind::Normal)
    }
    /// Finished values under a point, for the eyedropper. Channels that no layer touches are `None`.
    pub fn pick(&mut self, uv: glam::Vec2) -> PaintMaterial {
        if !uv.is_finite() {
            return PaintMaterial::default();
        }
        let p = (uv * self.size as f32)
            .as_ivec2()
            .clamp(glam::IVec2::ZERO, glam::IVec2::splat(self.size as i32 - 1))
            .as_uvec2();
        let (have, tile) = (self.state.channels(), (p.y / TILE * (self.size / TILE) + p.x / TILE) as usize);
        let at = |ch| {
            have.has(ch).then(|| region(&self.state, ch, tile, Rect::new(p.x, p.y, p.x + 1, p.y + 1))[0])
        };
        let s = |v: Vec4| if v.w > 0.0 { (v / v.w).truncate().extend(v.w) } else { Vec4::ZERO };
        PaintMaterial {
            color: at(Channel::Color).map(|v| s(v).into()),
            roughness: at(Channel::Roughness).map(|v| v.x),
            metallic: at(Channel::Metallic).map(|v| v.x),
            height: at(Channel::Height).map(|v| v.x),
            emission: at(Channel::Emission).map(|v| v.truncate().into()),
        }
    }
    /// Write a map for other programs. Height goes with 16 bits.
    pub fn export_png(&mut self, map: ExportMap, path: &Path) -> Result<()> {
        let img: image::DynamicImage = match map {
            ExportMap::Channel(Channel::Height) => {
                self.cache.update(&self.state, std::iter::once(MapKind::Normal));
                image::ImageBuffer::<image::Luma<u16>, _>::from_raw(
                    self.size,
                    self.size,
                    self.cache.height.clone(),
                )
                .unwrap_or_default()
                .into()
            }
            ExportMap::Channel(c) => self.composite_rgba(c).into(),
            ExportMap::Normal => self.composite_normal().into(),
            ExportMap::MetalRough => self.map(MapKind::MetalRough).into(),
        };
        let img = match map {
            ExportMap::Channel(Channel::Color | Channel::Height) => img,
            ExportMap::Channel(Channel::Roughness | Channel::Metallic) => img.to_luma8().into(),
            _ => img.to_rgb8().into(),
        };
        img.save_with_format(path, image::ImageFormat::Png)
            .with_context(|| format!("no se pudo guardar {}", path.display()))
    }
    /// Small picture of what one layer has, for the list of layers. Transparent where it has nothing.
    pub fn layer_thumbnail(&self, id: crate::LayerId, side: u32) -> Option<RgbaImage> {
        let l = self.layer(id)?;
        let have = l.channels();
        let ch = Channel::ALL.into_iter().find(|c| have.has(*c));
        let (n, side) = (self.size / TILE, side.clamp(1, 512));
        let mut v = vec![];
        Some(RgbaImage::from_fn(side, side, |x, y| {
            let Some(ch) = ch else { return image::Rgba([0; 4]) };
            // Average of a few texels: enough for a button.
            let mut sum = Vec4::ZERO;
            for (i, j) in [(1, 1), (3, 1), (1, 3), (3, 3)] {
                let (px, py) = ((x * 4 + i) * self.size / (side * 4), (y * 4 + j) * self.size / (side * 4));
                if l.source(
                    ch,
                    (py / TILE * n + px / TILE) as usize,
                    Rect::new(px, py, px + 1, py + 1),
                    &mut v,
                ) {
                    sum += v[0];
                }
            }
            image::Rgba(straight(sum / 4.0))
        }))
    }
}
