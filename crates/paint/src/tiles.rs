//! Sparse 16 bit pictures made of shared tiles, and rectangles that follow the same grid.
use glam::Vec4;
use std::sync::Arc;

/// Side of a tile in texels. Undo, compositing and files work tile by tile.
pub const TILE: u32 = 256;
pub(crate) const TILE_LEN: usize = (TILE * TILE) as usize;

/// Half open rectangle in texels.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Rect {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}
impl Rect {
    pub fn new(x0: u32, y0: u32, x1: u32, y1: u32) -> Self {
        Self { x0, y0, x1, y1 }
    }
    /// From signed bounds, cut to a `size`×`size` picture.
    pub fn clipped(x0: i64, y0: i64, x1: i64, y1: i64, size: u32) -> Self {
        let c = |v: i64| v.clamp(0, size as i64) as u32;
        Self::new(c(x0), c(y0), c(x1), c(y1))
    }
    pub fn of_tile(i: usize, n: u32) -> Self {
        let (x, y) = (i as u32 % n * TILE, i as u32 / n * TILE);
        Self::new(x, y, x + TILE, y + TILE)
    }
    pub fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }
    pub fn w(&self) -> u32 {
        self.x1.saturating_sub(self.x0)
    }
    pub fn h(&self) -> u32 {
        self.y1.saturating_sub(self.y0)
    }
    pub fn area(&self) -> usize {
        self.w() as usize * self.h() as usize
    }
    pub fn union(self, o: Self) -> Self {
        if self.is_empty() {
            return o;
        }
        if o.is_empty() {
            return self;
        }
        Self::new(self.x0.min(o.x0), self.y0.min(o.y0), self.x1.max(o.x1), self.y1.max(o.y1))
    }
    pub fn intersect(self, o: Self) -> Self {
        Self::new(self.x0.max(o.x0), self.y0.max(o.y0), self.x1.min(o.x1), self.y1.min(o.y1))
    }
}

/// One rectangle per tile: what has to be redone.
#[derive(Clone, Debug)]
pub(crate) struct DirtyTiles {
    n: u32,
    rects: Vec<Rect>,
}
impl DirtyTiles {
    pub fn new(size: u32) -> Self {
        let n = size / TILE;
        Self { n, rects: vec![Rect::default(); (n * n) as usize] }
    }
    pub fn add(&mut self, r: Rect) {
        if r.is_empty() {
            return;
        }
        for ty in r.y0 / TILE..=(r.y1 - 1) / TILE {
            for tx in r.x0 / TILE..=(r.x1 - 1) / TILE {
                let i = (ty * self.n + tx) as usize;
                self.rects[i] = self.rects[i].union(r.intersect(Rect::of_tile(i, self.n)));
            }
        }
    }
    pub fn add_tile(&mut self, i: usize) {
        self.rects[i] = Rect::of_tile(i, self.n);
    }
    pub fn add_all(&mut self) {
        for i in 0..self.rects.len() {
            self.add_tile(i);
        }
    }
    pub fn merge(&mut self, o: &Self) {
        for (a, b) in self.rects.iter_mut().zip(&o.rects) {
            *a = a.union(*b);
        }
    }
    pub fn get(&self, i: usize) -> Rect {
        self.rects[i]
    }
    pub fn count(&self) -> usize {
        self.rects.len()
    }
    pub fn is_empty(&self) -> bool {
        self.rects.iter().all(Rect::is_empty)
    }
    pub fn clear(&mut self) {
        self.rects.fill(Rect::default());
    }
    pub fn iter(&self) -> impl Iterator<Item = (usize, Rect)> + '_ {
        self.rects.iter().copied().enumerate().filter(|(_, r)| !r.is_empty())
    }
}

/// Sparse picture with `comps` values per texel. The last one is alpha, except when there is only one.
/// A missing tile is all zeros.
#[derive(Clone, Debug)]
pub(crate) struct Plane {
    pub comps: usize,
    pub n: u32,
    pub tiles: Vec<Option<Arc<[u16]>>>,
}
impl Plane {
    pub fn new(size: u32, comps: usize) -> Self {
        let n = size / TILE;
        Self { comps, n, tiles: vec![None; (n * n) as usize] }
    }
    pub fn is_blank(&self) -> bool {
        self.tiles.iter().all(Option::is_none)
    }
    /// Tile ready to be written. Copies it first if history also holds it.
    pub fn writable(slot: &mut Option<Arc<[u16]>>, comps: usize) -> &mut [u16] {
        Arc::make_mut(slot.get_or_insert_with(|| vec![0u16; TILE_LEN * comps].into()))
    }
    /// Premultiplied texel; scalars come repeated in x, y, z.
    pub fn get(&self, x: u32, y: u32) -> Vec4 {
        match &self.tiles[(y / TILE * self.n + x / TILE) as usize] {
            Some(t) => unpack(&t[index(x, y) * self.comps..][..self.comps]),
            None => Vec4::ZERO,
        }
    }
    /// Copy of a region that may stick out: the border texels repeat.
    pub fn region(&self, x0: i64, y0: i64, w: usize, h: usize) -> Vec<Vec4> {
        let max = (self.n * TILE) as i64 - 1;
        let mut out = Vec::with_capacity(w * h);
        for y in 0..h as i64 {
            let y = (y0 + y).clamp(0, max) as u32;
            out.extend((0..w as i64).map(|x| self.get((x0 + x).clamp(0, max) as u32, y)));
        }
        out
    }
    /// Forget tiles that hold nothing.
    pub fn trim(&mut self) {
        for t in &mut self.tiles {
            if t.as_ref().is_some_and(|t| t.iter().all(|v| *v == 0)) {
                *t = None;
            }
        }
    }
}

/// Position of a texel inside its tile.
pub(crate) fn index(x: u32, y: u32) -> usize {
    ((y % TILE) * TILE + x % TILE) as usize
}

const TO_F: f32 = 1.0 / 65535.0;
#[inline(always)]
pub(crate) fn unpack(p: &[u16]) -> Vec4 {
    match *p {
        [r, g, b, a] => Vec4::new(r as f32, g as f32, b as f32, a as f32) * TO_F,
        [v, a] => {
            let (v, a) = (v as f32 * TO_F, a as f32 * TO_F);
            Vec4::new(v, v, v, a)
        }
        [v] => Vec4::splat(v as f32 * TO_F),
        _ => Vec4::ZERO,
    }
}
#[inline(always)]
pub(crate) fn pack(v: Vec4, out: &mut [u16]) {
    let v = v * 65535.0 + Vec4::splat(0.5);
    match out {
        // The conversion saturates, no clamp needed.
        [r, g, b, a] => {
            *r = v.x as u16;
            *g = v.y as u16;
            *b = v.z as u16;
            *a = v.w as u16;
        }
        [x, a] => {
            *x = v.x as u16;
            *a = v.w as u16;
        }
        [x] => *x = v.x as u16,
        _ => {}
    }
}
