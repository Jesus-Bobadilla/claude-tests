//! The one GPU device shared by video, 3D, painting and the interface, plus the few helpers all of them need.
//!
//! Conventions, used everywhere:
//! * Working pictures are [`WORK_FORMAT`]: linear light, Rec.709 primaries, **premultiplied** alpha.
//! * `y` goes down in textures. Shaders are WGSL.
use anyhow::{Context, Result};
use std::sync::{Arc, OnceLock};

pub const WORK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[derive(Clone)]
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    shared: Arc<Shared>,
}
#[derive(Default)]
struct Shared {
    encode: OnceLock<[wgpu::RenderPipeline; 2]>,
    mip: OnceLock<wgpu::RenderPipeline>,
    mip_work: OnceLock<wgpu::RenderPipeline>,
    linear: OnceLock<wgpu::Sampler>,
}

/// A texture with its default view. Cheap to clone.
#[derive(Clone, Debug)]
pub struct GpuImage {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
}
impl GpuImage {
    pub fn new(texture: wgpu::Texture) -> Self {
        let view = texture.create_view(&Default::default());
        Self { texture, view }
    }
    pub fn width(&self) -> u32 {
        self.texture.width()
    }
    pub fn height(&self) -> u32 {
        self.texture.height()
    }
    pub fn size(&self) -> (u32, u32) {
        (self.width(), self.height())
    }
}

/// Result of the texture editor, ready for a material. Missing channels keep the material's own values.
#[derive(Clone, Debug)]
pub struct PaintedMaps {
    /// `Rgba8UnormSrgb`, straight alpha.
    pub base_color: Option<GpuImage>,
    /// `Rgba8Unorm`, green = roughness, blue = metal.
    pub metal_rough: Option<GpuImage>,
    /// `Rgba8Unorm`, tangent space, +Y up (OpenGL / glTF convention).
    pub normal: Option<GpuImage>,
    /// `Rgba8UnormSrgb`.
    pub emissive: Option<GpuImage>,
}

/// Device settings for both the window and headless use.
pub fn device_descriptor(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
    let have = adapter.limits();
    let base = wgpu::Limits::default();
    wgpu::DeviceDescriptor {
        label: Some("montaje"),
        required_features: adapter.features()
            & (wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::TEXTURE_FORMAT_16BIT_NORM),
        required_limits: wgpu::Limits {
            max_texture_dimension_2d: have
                .max_texture_dimension_2d
                .min(16384)
                .max(base.max_texture_dimension_2d),
            max_buffer_size: have.max_buffer_size.min(1 << 30),
            ..base
        },
        ..Default::default()
    }
}

impl Gpu {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        Self { device, queue, shared: Arc::default() }
    }
    /// Without a window: exports from the command line and tests.
    pub fn headless() -> Result<Self> {
        let inst = wgpu::Instance::default();
        let opts = wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        };
        let ad =
            pollster::block_on(inst.request_adapter(&opts)).context("no se encontró una GPU compatible")?;
        log::info!("GPU: {:?}", ad.get_info().name);
        let (d, q) = pollster::block_on(ad.request_device(&device_descriptor(&ad)))?;
        Ok(Self::new(d, q))
    }
    /// Empty working texture that can be rendered to, sampled and copied.
    pub fn target(&self, w: u32, h: u32, label: &str) -> GpuImage {
        self.texture(w, h, WORK_FORMAT, 1, label)
    }
    pub fn texture(&self, w: u32, h: u32, format: wgpu::TextureFormat, mips: u32, label: &str) -> GpuImage {
        use wgpu::TextureUsages as U;
        GpuImage::new(self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: U::RENDER_ATTACHMENT | U::TEXTURE_BINDING | U::COPY_SRC | U::COPY_DST,
            view_formats: &[],
        }))
    }
    pub fn linear_sampler(&self) -> &wgpu::Sampler {
        self.shared.linear.get_or_init(|| {
            self.device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("linear"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            })
        })
    }
    /// Upload 8 bit RGBA. `srgb` decides whether sampling converts to linear. Alpha is left as it comes.
    pub fn upload_rgba8(
        &self,
        w: u32,
        h: u32,
        data: &[u8],
        srgb: bool,
        mipmaps: bool,
        label: &str,
    ) -> GpuImage {
        let format = if srgb { wgpu::TextureFormat::Rgba8UnormSrgb } else { wgpu::TextureFormat::Rgba8Unorm };
        let mips = if mipmaps { 32 - w.max(h).leading_zeros() } else { 1 };
        let t = self.texture(w, h, format, mips, label);
        self.write(&t, 0, 0, w, h, w * 4, data);
        if mips > 1 {
            self.generate_mips(&t);
        }
        t
    }
    /// Write a rectangle of mip 0. `stride` in bytes.
    pub fn write(&self, t: &GpuImage, x: u32, y: u32, w: u32, h: u32, stride: u32, data: &[u8]) {
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &t.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
    }
    /// Box filtered mip chain for `Rgba8Unorm(Srgb)` and working textures.
    pub fn generate_mips(&self, t: &GpuImage) {
        let fmt = t.texture.format();
        let own;
        let pipe = match fmt {
            wgpu::TextureFormat::Rgba8UnormSrgb => {
                self.shared.mip.get_or_init(|| self.fullscreen_pipeline("mips", COPY, "copy", fmt, None))
            }
            WORK_FORMAT => {
                self.shared.mip_work.get_or_init(|| self.fullscreen_pipeline("mips", COPY, "copy", fmt, None))
            }
            _ => {
                own = self.fullscreen_pipeline("mips", COPY, "copy", fmt, None);
                &own
            }
        };
        let mut e = self.device.create_command_encoder(&Default::default());
        for m in 1..t.texture.mip_level_count() {
            let v = |l| {
                t.texture.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: l,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            };
            self.fullscreen(&mut e, pipe, &v(m - 1), &v(m), wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT));
        }
        self.queue.submit([e.finish()]);
    }
    /// Pipeline that covers the target with one triangle. `frag` is WGSL that may use the `VsOut { uv }` input,
    /// `tex` (group 0, binding 0) and `smp` (group 0, binding 1), already declared for it.
    pub fn fullscreen_pipeline(
        &self,
        label: &str,
        frag: &str,
        entry: &str,
        format: wgpu::TextureFormat,
        blend: Option<wgpu::BlendState>,
    ) -> wgpu::RenderPipeline {
        let m = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(format!("{FULLSCREEN_WGSL}\n{frag}").into()),
        });
        self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: None,
            vertex: wgpu::VertexState {
                module: &m,
                entry_point: Some("vs_fullscreen"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &m,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        })
    }
    pub fn fullscreen(
        &self,
        e: &mut wgpu::CommandEncoder,
        pipe: &wgpu::RenderPipeline,
        src: &wgpu::TextureView,
        dst: &wgpu::TextureView,
        load: wgpu::LoadOp<wgpu::Color>,
    ) {
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipe.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(src) },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(self.linear_sampler()),
                },
            ],
        });
        let mut r = e.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        r.set_pipeline(pipe);
        r.set_bind_group(0, &bg, &[]);
        r.draw(0..3, 0..1);
    }
    fn encode_pipes(&self) -> &[wgpu::RenderPipeline; 2] {
        self.shared.encode.get_or_init(|| {
            [
                self.fullscreen_pipeline("encode8", ENCODE, "encode", wgpu::TextureFormat::Rgba8Unorm, None),
                self.fullscreen_pipeline("encode16", ENCODE, "encode", WORK_FORMAT, None),
            ]
        })
    }
    /// Working picture to sRGB encoded, straight alpha `Rgba8Unorm`: what screens and files want.
    pub fn encode_srgb(&self, src: &GpuImage) -> GpuImage {
        let dst = self.texture(src.width(), src.height(), wgpu::TextureFormat::Rgba8Unorm, 1, "srgb");
        self.encode_srgb_into(src, &dst.view);
        dst
    }
    pub fn encode_srgb_into(&self, src: &GpuImage, dst: &wgpu::TextureView) {
        let mut e = self.device.create_command_encoder(&Default::default());
        self.fullscreen(
            &mut e,
            &self.encode_pipes()[0],
            &src.view,
            dst,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        self.queue.submit([e.finish()]);
    }
    /// Working picture to tightly packed sRGB RGBA8 with straight alpha. Waits for the GPU.
    pub fn read_rgba8(&self, src: &GpuImage) -> Result<Vec<u8>> {
        self.read_raw(&self.encode_srgb(src), 4)
    }
    /// Like [`Gpu::encode_srgb`] with half floats, for formats deeper than 8 bits.
    pub fn encode_srgb16(&self, src: &GpuImage) -> GpuImage {
        let t = self.target(src.width(), src.height(), "srgb16");
        let mut e = self.device.create_command_encoder(&Default::default());
        self.fullscreen(
            &mut e,
            &self.encode_pipes()[1],
            &src.view,
            &t.view,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        self.queue.submit([e.finish()]);
        t
    }
    /// Same as `read_rgba8` with 16 bits per channel (ProRes 4444).
    pub fn read_rgba16(&self, src: &GpuImage) -> Result<Vec<u16>> {
        Ok(half_to_unorm16(&self.read_raw(&self.encode_srgb16(src), 8)?))
    }
    /// Working picture as linear premultiplied floats, for tests and scopes.
    pub fn read_f32(&self, src: &GpuImage) -> Result<Vec<[f32; 4]>> {
        Ok(self
            .read_raw(src, 8)?
            .as_chunks::<8>()
            .0
            .iter()
            .map(|p| std::array::from_fn(|i| half_to_f32(u16::from_le_bytes([p[i * 2], p[i * 2 + 1]]))))
            .collect())
    }
    /// Copy mip 0 to memory, rows tightly packed.
    pub fn read_raw(&self, t: &GpuImage, bytes_per_pixel: u32) -> Result<Vec<u8>> {
        self.start_read(t, bytes_per_pixel).finish()
    }
    /// Begin a copy to memory without waiting, so that exporting can keep several frames in flight.
    pub fn start_read(&self, t: &GpuImage, bytes_per_pixel: u32) -> PendingRead {
        let (w, h) = t.size();
        let row = w * bytes_per_pixel;
        let padded = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("read"),
            size: padded as u64 * h as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut e = self.device.create_command_encoder(&Default::default());
        e.copy_texture_to_buffer(
            t.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: None,
                },
            },
            t.texture.size(),
        );
        let idx = self.queue.submit([e.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        PendingRead { device: self.device.clone(), buf, idx, rx, row: row as usize, padded: padded as usize }
    }
}

pub struct PendingRead {
    device: wgpu::Device,
    buf: wgpu::Buffer,
    idx: wgpu::SubmissionIndex,
    rx: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    row: usize,
    padded: usize,
}
impl PendingRead {
    pub fn finish(self) -> Result<Vec<u8>> {
        // A wait that runs out is not a failure: a busy computer, or a software driver, only needs more time.
        let mut tries = 0;
        while let Err(e) =
            self.device.poll(wgpu::PollType::Wait { submission_index: Some(self.idx.clone()), timeout: None })
        {
            tries += 1;
            if !matches!(e, wgpu::PollError::Timeout) || tries == 6000 {
                return Err(e.into());
            }
            // Some drivers give up at once, without having waited.
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.rx.recv()??;
        let m = self.buf.slice(..).get_mapped_range()?;
        if self.row == self.padded {
            return Ok(m.to_vec());
        }
        Ok(m.chunks(self.padded).flat_map(|r| &r[..self.row]).copied().collect())
    }
}

/// Half floats in 0..=1, as read from a texture, to 16 bit integers.
pub fn half_to_unorm16(bytes: &[u8]) -> Vec<u16> {
    // Every possible half, so that a whole frame is a look-up.
    static TABLE: OnceLock<Vec<u16>> = OnceLock::new();
    let t = TABLE.get_or_init(|| {
        (0..=u16::MAX).map(|h| (half_to_f32(h).clamp(0.0, 1.0) * 65535.0 + 0.5) as u16).collect()
    });
    bytes.as_chunks::<2>().0.iter().map(|b| t[u16::from_le_bytes([b[0], b[1]]) as usize]).collect()
}
pub fn half_to_f32(h: u16) -> f32 {
    let (s, e, m) = ((h >> 15) as u32, (h >> 10 & 31) as i32, (h & 1023) as u32);
    let v = match e {
        0 => m as f32 * 2f32.powi(-24),
        31 => {
            if m == 0 {
                f32::INFINITY
            } else {
                f32::NAN
            }
        }
        _ => (1.0 + m as f32 / 1024.0) * 2f32.powi(e - 15),
    };
    if s == 1 { -v } else { v }
}
pub fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}
pub fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

pub const FULLSCREEN_WGSL: &str = "
struct VsOut { @builtin(position) pos: vec4f, @location(0) uv: vec2f }
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;
@vertex fn vs_fullscreen(@builtin(vertex_index) i: u32) -> VsOut {
  let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
  return VsOut(vec4f(p * vec2f(2., -2.) + vec2f(-1., 1.), 0., 1.), p);
}";
/// sRGB curve both ways, to paste in front of other shaders.
pub const SRGB_WGSL: &str = "
fn srgb_encode(c: vec3f) -> vec3f { let x = max(c, vec3f(0.)); return select(1.055 * pow(x, vec3f(1. / 2.4)) - .055, x * 12.92, x <= vec3f(.0031308)); }
fn srgb_decode(c: vec3f) -> vec3f { let x = max(c, vec3f(0.)); return select(pow((x + .055) / 1.055, vec3f(2.4)), x / 12.92, x <= vec3f(.04045)); }";
const COPY: &str =
    "@fragment fn copy(i: VsOut) -> @location(0) vec4f { return textureSampleLevel(tex, smp, i.uv, 0.); }";
const ENCODE: &str = "
fn enc(c: vec3f) -> vec3f { let x = clamp(c, vec3f(0.), vec3f(1.)); return select(1.055 * pow(x, vec3f(1. / 2.4)) - .055, x * 12.92, x <= vec3f(.0031308)); }
@fragment fn encode(i: VsOut) -> @location(0) vec4f {
  let c = textureLoad(tex, vec2i(i.pos.xy), 0); let s = textureSampleLevel(tex, smp, i.uv, 0.);
  let a = clamp(c.a, 0., 1.) + s.a * 0.;
  if (a <= 0.) { return vec4f(0.); }
  return vec4f(enc(c.rgb / a), a);
}";

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn upload_and_read_round_trip() {
        let g = Gpu::headless().unwrap();
        let (w, h) = (33, 7);
        let data: Vec<u8> = (0..w * h).flat_map(|i| [(i * 7) as u8, (i * 3) as u8, i as u8, 255]).collect();
        let src = g.upload_rgba8(w, h, &data, true, false, "t");
        let t = g.target(w, h, "t");
        let p = g.fullscreen_pipeline("c", COPY, "copy", WORK_FORMAT, None);
        let mut e = g.device.create_command_encoder(&Default::default());
        g.fullscreen(&mut e, &p, &src.view, &t.view, wgpu::LoadOp::Clear(wgpu::Color::BLACK));
        g.queue.submit([e.finish()]);
        for (a, b) in g.read_rgba8(&t).unwrap().iter().zip(&data) {
            assert!(a.abs_diff(*b) <= 1, "{a} {b}");
        }
        for (a, b) in g.read_rgba16(&t).unwrap().iter().zip(&data) {
            assert!((*a as f32 / 257.0 - *b as f32).abs() < 1.0);
        }
    }
}
