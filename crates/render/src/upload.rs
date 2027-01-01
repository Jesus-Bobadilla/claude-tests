//! Decoded frames to working textures.
use crate::ctx::{Ctx, Pass, Pipe, Tex, f32_to_half};
use std::sync::{
    Arc, OnceLock, Weak,
    atomic::{AtomicU32, Ordering::Relaxed},
};
use ve_core::{
    VideoFrame,
    frame::{ColorMatrix, Pixels, Plane, Transfer},
};
use ve_gpu::{Gpu, GpuImage, WORK_FORMAT};

/// Video memory the cache may use before it starts to reuse old pictures.
const BUDGET: u64 = 400 << 20;

/// A frame on the GPU. Mip levels above 0 are only built when somebody needs them.
#[derive(Clone)]
pub(crate) struct FrameTex {
    pub tex: Tex,
    levels: Arc<AtomicU32>,
}
impl FrameTex {
    /// Make levels up to `n` valid.
    pub fn need_levels(&self, ctx: &mut Ctx, n: u32) {
        let have = self.levels.load(Relaxed);
        if n > have {
            ctx.mips(&self.tex, have, n);
            self.levels.store(n, Relaxed);
        }
    }
}

struct Entry {
    frame: Weak<VideoFrame>,
    img: FrameTex,
    used: u64,
}

/// Turns decoded frames into linear, upright, premultiplied working textures, and remembers the recent ones.
///
/// Call [`FrameUploader::next_picture`] once per output picture: textures not asked for during a whole picture
/// may be reused for other frames afterwards. Without those calls nothing is ever reused, only forgotten.
pub struct FrameUploader {
    ctx: Ctx,
    entries: Vec<Entry>,
    now: u64,
    warnings: Vec<String>,
}

impl FrameUploader {
    /// Cheap: the shader is compiled with the first frame.
    pub fn new(gpu: &Gpu) -> Self {
        Self { ctx: Ctx::new(gpu), entries: vec![], now: 2, warnings: vec![] }
    }
    /// Compile what is needed in advance.
    pub fn warm_up(&mut self) {
        self.ctx.pipeline(Pipe::Frame);
        self.ctx.pipeline(Pipe::Mip);
    }

    /// Working picture of `frame`, with a full mip chain so it can go on a 3D surface. Cached by pointer.
    /// A frame that cannot be shown gives a transparent pixel and a warning.
    pub fn upload(&mut self, frame: &Arc<VideoFrame>) -> GpuImage {
        let t = self.get(frame);
        let all = t.tex.texture.mip_level_count() - 1;
        t.need_levels(&mut self.ctx, all);
        self.ctx.submit();
        t.tex.image()
    }
    /// See [`FrameUploader`].
    pub fn next_picture(&mut self) {
        self.now += 1;
    }
    /// Problems found since the last call.
    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }

    /// Like `upload` without mip levels.
    pub(crate) fn get(&mut self, frame: &Arc<VideoFrame>) -> FrameTex {
        let key = Arc::as_ptr(frame);
        if let Some(e) = self.entries.iter_mut().find(|e| e.frame.as_ptr() == key) {
            e.used = self.now;
            return e.img.clone();
        }
        self.evict();
        let tex = self.convert(frame).unwrap_or_else(|e| {
            self.warnings.push(format!("No se puede mostrar un cuadro: {e}"));
            let t = self.ctx.target(1, 1);
            self.ctx.clear(&t.view, wgpu::Color::TRANSPARENT);
            t
        });
        self.ctx.submit();
        let img = FrameTex { tex, levels: Arc::default() };
        self.entries.push(Entry { frame: Arc::downgrade(frame), img: img.clone(), used: self.now });
        img
    }
    /// The oldest first, never one used in this picture or the previous one: commands that read it may be waiting.
    fn evict(&mut self) {
        let bytes = |e: &Entry| e.img.tex.width() as u64 * e.img.tex.height() as u64 * 32 / 3;
        let mut total: u64 = self.entries.iter().map(bytes).sum();
        self.entries.sort_by_key(|e| (e.frame.strong_count() > 0, e.used));
        let now = self.now;
        self.entries.retain(|e| {
            let gone = e.frame.strong_count() == 0;
            if (gone || total > BUDGET) && e.used + 1 < now {
                total -= bytes(e);
                false
            } else {
                true
            }
        });
    }

    fn plane(&mut self, p: &Plane, texel: usize, format: wgpu::TextureFormat) -> Result<Tex, String> {
        let (w, h) = (p.width as usize, p.height as usize);
        let max = self.ctx.gpu.device.limits().max_texture_dimension_2d as usize;
        if w == 0 || h == 0 || p.stride < w * texel || p.data.len() < p.stride * (h - 1) + w * texel {
            return Err("datos incompletos".into());
        }
        if w > max || h > max {
            return Err(format!("{w}×{h} es más grande de lo que admite la tarjeta gráfica ({max})"));
        }
        let t = self.ctx.texture(p.width, p.height, format, 1);
        if p.stride.is_multiple_of(texel) {
            self.ctx.gpu.write(&t, 0, 0, p.width, p.height, p.stride as u32, &p.data);
        } else {
            let tight: Vec<u8> =
                p.data.chunks(p.stride).take(h).flat_map(|r| &r[..w * texel]).copied().collect();
            self.ctx.gpu.write(&t, 0, 0, p.width, p.height, (w * texel) as u32, &tight);
        }
        Ok(t)
    }
    fn plane16(&mut self, p: &Plane) -> Result<Tex, String> {
        if self.ctx.gpu.device.features().contains(wgpu::Features::TEXTURE_FORMAT_16BIT_NORM) {
            return self.plane(p, 8, wgpu::TextureFormat::Rgba16Unorm);
        }
        // Half floats keep 11 bits, more than any picture reaching this point on a GPU without 16 bit formats.
        static TABLE: OnceLock<Vec<[u8; 2]>> = OnceLock::new();
        let table = TABLE
            .get_or_init(|| (0..=65535u32).map(|v| f32_to_half(v as f32 / 65535.0).to_le_bytes()).collect());
        let data = p
            .data
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|b| table[u16::from_le_bytes([b[0], b[1]]) as usize])
            .collect();
        self.plane(&Plane { data, ..*p }, 8, WORK_FORMAT)
    }

    fn convert(&mut self, f: &VideoFrame) -> Result<Tex, String> {
        let (w, h) = f.display_size();
        let transfer = match f.transfer {
            Transfer::Srgb | Transfer::Bt709 => 0.0,
            Transfer::Linear => 1.0,
            Transfer::Pq => 2.0,
            Transfer::Hlg => 3.0,
        };
        let mut wide = transfer > 1.5;
        let (mut range, mut matrix, mut chroma, mut rgba) = ([0.0; 4], [0.0; 4], [0.0; 4], 0.0);
        let planes: Vec<Tex> = match &f.pixels {
            Pixels::Rgba8(p) => {
                rgba = 1.0;
                vec![self.plane(p, 4, wgpu::TextureFormat::Rgba8Unorm)?]
            }
            Pixels::Rgba16(p) => {
                rgba = 1.0;
                vec![self.plane16(p)?]
            }
            Pixels::Yuv { planes, bits, matrix: m, full_range } => {
                let bits = *bits;
                if !(8..=16).contains(&bits) {
                    return Err(format!("{bits} bits por muestra"));
                }
                let (top, unit) = (((1u32 << bits) - 1) as f32, (1u32 << (bits - 8)) as f32);
                let half = 128.0 * unit;
                range = if *full_range {
                    [0.0, 1.0 / top, half, 1.0 / top]
                } else {
                    [16.0 * unit, 1.0 / (219.0 * unit), half, 1.0 / (224.0 * unit)]
                };
                let (kr, kb) = match m {
                    ColorMatrix::Bt601 => (0.299, 0.114),
                    ColorMatrix::Bt709 => (0.2126, 0.0722),
                    ColorMatrix::Bt2020 => (0.2627, 0.0593),
                };
                wide |= *m == ColorMatrix::Bt2020;
                let kg = 1.0 - kr - kb;
                matrix = [
                    2.0 * (1.0 - kr),
                    2.0 * (1.0 - kb) * kb / kg,
                    2.0 * (1.0 - kr) * kr / kg,
                    2.0 * (1.0 - kb),
                ];
                let (sx, sy) = (
                    planes[1].width as f32 / planes[0].width.max(1) as f32,
                    planes[1].height as f32 / planes[0].height.max(1) as f32,
                );
                // Video puts chroma over the left luma column, JPEG between both.
                let left = if sx < 0.75 && !*full_range { 0.5 - 0.5 * sx } else { 0.0 };
                chroma = [sx, sy, left, 0.0];
                let (texel, format) = if bits == 8 {
                    (1, wgpu::TextureFormat::R8Unorm)
                } else {
                    (2, wgpu::TextureFormat::Rg8Unorm)
                };
                planes.iter().map(|p| self.plane(p, texel, format)).collect::<Result<_, _>>()?
            }
        };
        let max = self.ctx.gpu.device.limits().max_texture_dimension_2d;
        if w > max || h > max {
            return Err(format!("{w}×{h} es más grande de lo que admite la tarjeta gráfica ({max})"));
        }
        let upright = if f.quarter_turns % 2 == 1 { (f.height, f.width) } else { (f.width, f.height) };
        let src = match &f.pixels {
            Pixels::Rgba8(p) | Pixels::Rgba16(p) => (p.width, p.height),
            Pixels::Yuv { planes, .. } => (planes[0].width, planes[0].height),
        };
        let resample = (w, h) != upright || src != (f.width, f.height);
        let u = [
            [w as f32, h as f32, src.0 as f32, src.1 as f32],
            [(f.quarter_turns % 4) as f32, rgba, transfer, resample as u8 as f32],
            range,
            matrix,
            chroma,
            [wide as u8 as f32, 0.0, 0.0, 0.0],
        ];
        let out = self.ctx.texture(w, h, WORK_FORMAT, 32 - w.max(h).max(1).leading_zeros());
        let level0 = out
            .texture
            .create_view(&wgpu::TextureViewDescriptor { mip_level_count: Some(1), ..Default::default() });
        let v = |i: usize| planes.get(i).map(|t| &t.view);
        self.ctx.pass(Pass::full(Pipe::Frame, &level0, &u, [v(0), v(1), v(2), None]));
        Ok(out)
    }
}
