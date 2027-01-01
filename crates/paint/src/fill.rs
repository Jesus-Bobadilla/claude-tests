//! Fills: bucket, gradient, whole layer and UV island. All of them go over what the active layer has.
use crate::{
    composite::MapKind,
    doc::PaintDoc,
    layer::{Layer, LayerKind},
    material::*,
    mesh::MeshIndex,
    stroke::{Mask, apply},
    tiles::*,
};
use anyhow::{Result, ensure};
use glam::{Vec2, Vec4};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum GradientKind {
    #[default]
    Linear,
    /// `from` is the centre and `to` the border.
    Radial,
}

/// Gradient between two points in UV.
#[derive(Clone, PartialEq, Debug)]
pub struct Gradient {
    pub kind: GradientKind,
    pub from: Vec2,
    pub to: Vec2,
    /// Position 0..1 and material, in order. A channel missing in one of them fades to transparent there.
    pub stops: Vec<(f32, PaintMaterial)>,
}
impl Gradient {
    /// From one material to another.
    pub fn new(kind: GradientKind, from: Vec2, to: Vec2, a: PaintMaterial, b: PaintMaterial) -> Self {
        Self { kind, from, to, stops: vec![(0.0, a), (1.0, b)] }
    }
    fn at(&self, ch: Channel, t: f32) -> Vec4 {
        let i = self.stops.iter().take_while(|s| s.0 <= t).count();
        let get = |i: usize| self.stops.get(i).and_then(|s| s.1.source(ch));
        if i == 0 {
            return get(0).unwrap_or(Vec4::ZERO);
        }
        if i >= self.stops.len() {
            return get(i - 1).unwrap_or(Vec4::ZERO);
        }
        let (a, b) = (self.stops[i - 1].0, self.stops[i].0);
        mix(get(i - 1), get(i), if b > a { (t - a) / (b - a) } else { 1.0 })
    }
}

impl PaintDoc {
    /// Paint bucket: fills the area of similar colour around a point, looking at the finished picture of all the layers.
    /// `tolerance` 0..1 is the largest difference in any component.
    pub fn fill(&mut self, uv: Vec2, tolerance: f32, material: &PaintMaterial) -> Result<()> {
        self.end_stroke();
        self.paintable()?;
        let n = self.size as usize;
        let p = uv * self.size as f32;
        if !p.is_finite() || p.min_element() < 0.0 || p.max_element() >= n as f32 {
            return Ok(());
        }
        self.cache.update(&self.state, std::iter::once(MapKind::Color));
        let Some(map) = &self.cache.maps[MapKind::Color as usize] else { return Ok(()) };
        let px = &map.levels[0];
        let start = p.y as usize * n + p.x as usize;
        let (want, tol) = (px[start], (tolerance.clamp(0.0, 1.0) * 255.0) as u8);
        let like = |i: usize| (0..4).all(|c| px[i][c].abs_diff(want[c]) <= tol);
        let mut full = vec![false; n * n];
        let mut stack = vec![start];
        let (mut lo, mut hi) = ((n, n), (0, 0));
        while let Some(i) = stack.pop() {
            if full[i] {
                continue;
            }
            let (y, mut a, mut b) = (i / n, i % n, i % n);
            while a > 0 && !full[y * n + a - 1] && like(y * n + a - 1) {
                a -= 1;
            }
            while b + 1 < n && !full[y * n + b + 1] && like(y * n + b + 1) {
                b += 1;
            }
            full[y * n + a..=y * n + b].fill(true);
            (lo, hi) = ((lo.0.min(a), lo.1.min(y)), (hi.0.max(b), hi.1.max(y)));
            for v in [y.checked_sub(1), (y + 1 < n).then_some(y + 1)].into_iter().flatten() {
                let mut inside = false;
                for x in a..=b {
                    let ok = !full[v * n + x] && like(v * n + x);
                    if ok && !inside {
                        stack.push(v * n + x);
                    }
                    inside = ok;
                }
            }
        }
        // One texel more with partial cover: lines are smooth, and their soft border would be left unpainted.
        let (x0, y0, x1, y1) =
            (lo.0.saturating_sub(1), lo.1.saturating_sub(1), (hi.0 + 2).min(n), (hi.1 + 2).min(n));
        let mut mask = Mask::new(self.size);
        for y in y0..y1 {
            for x in x0..x1 {
                let v = if full[y * n + x] {
                    1.0
                } else {
                    let near = (y.saturating_sub(1)..(y + 2).min(n))
                        .flat_map(|b| (x.saturating_sub(1)..(x + 2).min(n)).map(move |a| (a, b)))
                        .filter(|(a, b)| full[b * n + a])
                        .count();
                    if near == 0 {
                        continue;
                    }
                    (near as f32 / 4.0).min(0.75)
                };
                mask.tile(x as u32, y as u32)[index(x as u32, y as u32)] = v;
            }
        }
        let mut dirty = DirtyTiles::new(self.size);
        dirty.add(Rect::new(x0 as u32, y0 as u32, x1 as u32, y1 as u32));
        self.cover("Bote de pintura", material.channels(), &dirty, Some(&mask), |m, _, _| {
            material.source(m).unwrap_or(Vec4::ZERO)
        })
    }
    /// Cover the whole active layer. On a fill layer it changes its material.
    pub fn fill_layer(&mut self, material: &PaintMaterial) -> Result<()> {
        self.end_stroke();
        if let Some(Layer { id, kind: LayerKind::Fill(_), .. }) =
            self.active_layer().and_then(|a| self.layer(a))
        {
            return self.set_fill(*id, *material);
        }
        self.cover("Rellenar capa", material.channels(), &self.everything(), None, |c, _, _| {
            material.source(c).unwrap_or(Vec4::ZERO)
        })
    }
    /// Gradient over the whole active layer.
    pub fn gradient(&mut self, g: &Gradient) -> Result<()> {
        self.end_stroke();
        ensure!(
            !g.stops.is_empty()
                && g.from.is_finite()
                && g.to.is_finite()
                && g.stops.iter().all(|s| s.0.is_finite()),
            "degradado no válido"
        );
        let channels = g.stops.iter().fold(Channels::NONE, |c, s| c.union(s.1.channels()));
        let (d, size) = (g.to - g.from, self.size as f32);
        let len = d.length_squared().max(1e-12);
        self.cover("Degradado", channels, &self.everything(), None, |c, x, y| {
            let p = (Vec2::new(x as f32, y as f32) + 0.5) / size - g.from;
            g.at(
                c,
                match g.kind {
                    GradientKind::Linear => p.dot(d) / len,
                    GradientKind::Radial => (p.length_squared() / len).sqrt(),
                }
                .clamp(0.0, 1.0),
            )
        })
    }
    /// Cover the piece of the texture that contains a triangle of the model.
    pub fn fill_island(&mut self, mesh: &MeshIndex, triangle: u32, material: &PaintMaterial) -> Result<()> {
        self.end_stroke();
        self.check_mesh(Some(mesh))?;
        self.paintable()?;
        let (mut mask, mut dirty) = (Mask::new(self.size), DirtyTiles::new(self.size));
        mesh.island_texels(triangle, |x, y| {
            mask.tile(x, y)[index(x, y)] = 1.0;
            dirty.add(Rect::new(x, y, x + 1, y + 1));
        });
        self.cover("Rellenar pieza", material.channels(), &dirty, Some(&mask), |c, _, _| {
            material.source(c).unwrap_or(Vec4::ZERO)
        })
    }

    fn everything(&self) -> DirtyTiles {
        let mut d = DirtyTiles::new(self.size);
        d.add_all();
        d
    }
    fn cover(
        &mut self,
        label: &'static str,
        channels: Channels,
        dirty: &DirtyTiles,
        mask: Option<&Mask>,
        src: impl Fn(Channel, u32, u32) -> Vec4 + Sync,
    ) -> Result<()> {
        let i = self.paintable()?;
        if dirty.is_empty() || channels == Channels::NONE {
            return Ok(());
        }
        let size = self.size;
        self.edit(label, None, |s| {
            let before = s.layers[i].clone();
            let l = Arc::make_mut(&mut s.layers[i]);
            apply(l, &before, size, channels, dirty, mask, 1.0, false, src);
            l.trim();
            Ok(())
        })
    }
}
