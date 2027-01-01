//! One layer: its settings, its pixels and how it turns into values to blend.
use crate::{doc::LayerId, material::*, noise::Noise, tiles::*};
use glam::{Vec2, Vec4};
use image::{Rgba, RgbaImage, imageops::FilterType};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use ve_core::BlendMode;

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum LayerKind {
    /// Pixels painted by hand.
    Paint,
    /// The same material everywhere.
    Fill(PaintMaterial),
    /// Procedural pattern.
    Noise(Noise),
    /// Picture that can be moved and resized without losing quality.
    Image(ImageSource),
}
impl LayerKind {
    /// Name for the interface.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Paint => "Pintura",
            Self::Fill(_) => "Relleno",
            Self::Noise(_) => "Ruido",
            Self::Image(_) => "Imagen",
        }
    }
}

/// Where a picture sits on the canvas, in UV.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Placement {
    pub center: Vec2,
    /// Width and height; 1 is the whole canvas.
    pub size: Vec2,
    /// Degrees, clockwise.
    pub rotation: f32,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct ImageSource {
    /// sRGB, straight alpha.
    #[serde(skip)]
    pub pixels: Arc<RgbaImage>,
    pub placement: Placement,
    /// Where it goes. Channels with one value use the luminance.
    pub channel: Channel,
}
impl ImageSource {
    /// Centred, as large as fits.
    pub fn new(pixels: RgbaImage, channel: Channel) -> Self {
        let s = Vec2::new(pixels.width() as f32, pixels.height() as f32);
        Self {
            placement: Placement {
                center: Vec2::splat(0.5),
                size: s / s.max_element().max(1.0),
                rotation: 0.0,
            },
            pixels: Arc::new(pixels),
            channel,
        }
    }
    fn raster(&self, size: u32) -> Option<Plane> {
        let Placement { center, size: s, rotation } = self.placement;
        let px = s * size as f32;
        if self.pixels.width() == 0
            || self.pixels.height() == 0
            || !(center.is_finite() && px.is_finite() && rotation.is_finite())
        {
            return None;
        }
        // Much larger than the canvas: sample the original instead of building a huge copy.
        let limit = (size * 2).max(self.pixels.width()).max(self.pixels.height()) as f32;
        let (w, h) =
            (px.x.abs().round().clamp(1.0, limit) as u32, px.y.abs().round().clamp(1.0, limit) as u32);
        let scalar = self.channel.comps() == 2;
        let mut img =
            image::ImageBuffer::<Rgba<f32>, Vec<f32>>::new(self.pixels.width(), self.pixels.height());
        for (d, s) in img.pixels_mut().zip(self.pixels.pixels()) {
            let [r, g, b, a] = s.0.map(|v| v as f32 / 255.0);
            let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let c = if scalar { [l; 3] } else { [r, g, b] };
            d.0 = [c[0] * a, c[1] * a, c[2] * a, a];
        }
        if (w, h) != img.dimensions() {
            img = image::imageops::resize(&img, w, h, FilterType::CatmullRom);
        }
        let half = Vec2::new(w as f32, h as f32) / 2.0;
        let mut c = center * size as f32;
        // Whole texels when it is not turned, so a picture of the right size is copied as it is.
        if rotation == 0.0 {
            c = (c - half).round() + half;
        }
        let back = Vec2::from_angle(-rotation.to_radians());
        let flip = Vec2::new(s.x.signum(), s.y.signum());
        // Only different from 1 when the limit made the copy smaller than the area it covers.
        let ratio = Vec2::select(
            px.abs().cmpgt(Vec2::splat(limit)),
            Vec2::new(w as f32, h as f32) / px.abs(),
            Vec2::ONE,
        );
        let sample = |x: i64, y: i64| {
            if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
                Vec4::ZERO
            } else {
                Vec4::from(img.get_pixel(x as u32, y as u32).0)
            }
        };
        let mut plane = Plane::new(size, self.channel.comps());
        let comps = plane.comps;
        plane.tiles.par_iter_mut().enumerate().for_each(|(i, slot)| {
            let r = Rect::of_tile(i, size / TILE);
            let mut out = vec![0u16; TILE_LEN * comps];
            let mut any = false;
            for y in r.y0..r.y1 {
                for x in r.x0..r.x1 {
                    let p = back.rotate(Vec2::new(x as f32, y as f32) + 0.5 - c) * flip * ratio + half - 0.5;
                    if p.x <= -1.0 || p.y <= -1.0 || p.x >= w as f32 || p.y >= h as f32 {
                        continue;
                    }
                    let (f, q) = (p - p.floor(), p.floor());
                    let (qx, qy) = (q.x as i64, q.y as i64);
                    let v = sample(qx, qy)
                        .lerp(sample(qx + 1, qy), f.x)
                        .lerp(sample(qx, qy + 1).lerp(sample(qx + 1, qy + 1), f.x), f.y);
                    // The sharp filter overshoots a little.
                    let a = v.w.clamp(0.0, 1.0);
                    if a <= 0.0 {
                        continue;
                    }
                    any = true;
                    let mut v = v.clamp(Vec4::ZERO, Vec4::splat(a));
                    v.w = a;
                    pack(v, &mut out[index(x, y) * comps..][..comps]);
                }
            }
            if any {
                *slot = Some(out.into());
            }
        });
        Some(plane)
    }
}

/// A layer. Change it through [`crate::PaintDoc`], which keeps the history.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Layer {
    pub id: LayerId,
    pub name: String,
    pub visible: bool,
    /// 0..1.
    pub opacity: f32,
    pub blend: BlendMode,
    /// Shows only where the first layer below without this mark has something.
    pub clip: bool,
    /// Painting changes the colour but not what is transparent.
    pub lock_alpha: bool,
    pub kind: LayerKind,
    /// Painted pixels, or the picture of an image layer already placed. Premultiplied.
    #[serde(skip)]
    pub(crate) planes: [Option<Plane>; 5],
    /// Pattern of a noise layer.
    #[serde(skip)]
    pub(crate) field: Option<Plane>,
    /// The pattern was made over a model, so it cannot be made again without it.
    pub(crate) on_surface: bool,
}
impl Layer {
    pub(crate) fn new(id: LayerId, name: impl Into<String>, kind: LayerKind) -> Self {
        Self {
            id,
            name: name.into(),
            visible: true,
            opacity: 1.0,
            blend: BlendMode::Normal,
            clip: false,
            lock_alpha: false,
            kind,
            planes: Default::default(),
            field: None,
            on_surface: false,
        }
    }
    /// Channels this layer contributes to.
    pub fn channels(&self) -> Channels {
        match &self.kind {
            LayerKind::Fill(m) => m.channels(),
            LayerKind::Noise(n) => n.low.channels().union(n.high.channels()),
            _ => Channel::ALL
                .into_iter()
                .filter(|c| self.planes[*c as usize].is_some())
                .fold(Channels::NONE, Channels::with),
        }
    }
    /// Make the pixels of layers that compute them from their settings.
    pub(crate) fn rebuild(&mut self, size: u32, mesh: Option<&crate::MeshIndex>) {
        match &self.kind {
            LayerKind::Noise(n) => {
                self.field = Some(n.field(size, mesh));
                self.on_surface = mesh.is_some();
            }
            LayerKind::Image(s) => {
                self.planes = Default::default();
                self.planes[s.channel as usize] = s.raster(size).filter(|p| !p.is_blank());
            }
            _ => {}
        }
    }
    /// Does it have something in this tile?
    pub(crate) fn in_tile(&self, ch: Channel, tile: usize) -> bool {
        match &self.kind {
            LayerKind::Fill(_) | LayerKind::Noise(_) => self.channels().has(ch),
            _ => self.planes[ch as usize].as_ref().is_some_and(|p| p.tiles[tile].is_some()),
        }
    }
    /// Premultiplied values inside `r`, which lies in `tile`, without the opacity of the layer. False if there is nothing.
    pub(crate) fn source(&self, ch: Channel, tile: usize, r: Rect, out: &mut Vec<Vec4>) -> bool {
        out.clear();
        if !self.in_tile(ch, tile) {
            return false;
        }
        fn rows<const N: usize>(t: &[u16], r: Rect, out: &mut Vec<Vec4>, f: impl Fn(Vec4) -> Vec4) {
            for y in r.y0..r.y1 {
                let i = index(r.x0, y) * N;
                out.extend(t[i..i + r.w() as usize * N].as_chunks::<N>().0.iter().map(|p| f(unpack(p))));
            }
        }
        match &self.kind {
            LayerKind::Fill(m) => {
                let Some(v) = m.source(ch) else { return false };
                out.resize(r.area(), v);
            }
            LayerKind::Noise(n) => {
                let Some(t) = self.field.as_ref().and_then(|f| f.tiles[tile].as_ref()) else { return false };
                let (a, b) = (n.low.source(ch), n.high.source(ch));
                rows::<1>(t, r, out, |t| mix(a, b, t.x));
            }
            _ => {
                let Some(t) = self.planes[ch as usize].as_ref().and_then(|p| p.tiles[tile].as_ref()) else {
                    return false;
                };
                if ch.comps() == 4 { rows::<4>(t, r, out, |v| v) } else { rows::<2>(t, r, out, |v| v) }
            }
        }
        true
    }
    /// Turn it into plain pixels.
    pub(crate) fn rasterize(&mut self, size: u32) {
        if self.kind == LayerKind::Paint {
            return;
        }
        let mut planes: [Option<Plane>; 5] = Default::default();
        for ch in self.channels().iter() {
            let mut p = Plane::new(size, ch.comps());
            let n = p.n;
            p.tiles.par_iter_mut().enumerate().for_each(|(i, slot)| {
                let mut v = vec![];
                if self.source(ch, i, Rect::of_tile(i, n), &mut v) {
                    for (d, v) in Plane::writable(slot, ch.comps()).chunks_exact_mut(ch.comps()).zip(&v) {
                        pack(*v, d);
                    }
                }
            });
            planes[ch as usize] = Some(p);
        }
        (self.kind, self.planes, self.field, self.on_surface) = (LayerKind::Paint, planes, None, false);
        self.trim();
    }
    /// Drop tiles and channels left without content.
    pub(crate) fn trim(&mut self) {
        self.planes.par_iter_mut().for_each(|p| {
            if let Some(x) = p {
                x.trim();
                if x.is_blank() {
                    *p = None;
                }
            }
        });
    }
    /// Everything but the pixels is equal.
    pub(crate) fn same_settings(&self, o: &Self) -> bool {
        self.visible == o.visible
            && self.opacity == o.opacity
            && self.blend == o.blend
            && self.clip == o.clip
            && self.kind == o.kind
    }
    /// All the tiles it holds, to know what they weigh and which ones changed.
    pub(crate) fn tiles(&self) -> impl Iterator<Item = &Arc<[u16]>> {
        self.planes.iter().chain([&self.field]).flatten().flat_map(|p| p.tiles.iter().flatten())
    }
}
