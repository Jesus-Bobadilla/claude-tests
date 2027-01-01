//! Plumbing shared by every pass: textures that are reused, one uniform ring, lazy pipelines, one encoder per frame.
use std::{
    collections::HashMap,
    ops::Deref,
    sync::{Arc, Mutex, PoisonError},
};
use ve_gpu::{Gpu, GpuImage, WORK_FORMAT};

/// Rows of a uniform block. Everything is `vec4f` so that layout rules never matter.
pub type Rows = Vec<[f32; 4]>;

/// Rows per effect list in `layer.wgsl`.
pub const OP_ROWS: usize = 64;
/// Rows of the layer block before the effect list.
pub const LAYER_HEAD: usize = 15;
const LAYER_ROWS: usize = LAYER_HEAD + OP_ROWS;
const CHUNK: usize = 256 << 10;
/// Frames that a free texture waits before it is destroyed.
const KEEP_FREE: u64 = 45;

type Key = (u32, u32, wgpu::TextureFormat, u32);
#[derive(Default)]
struct Free {
    list: Vec<(Key, GpuImage, u64)>,
    now: u64,
}

/// A texture that goes back to the pool when its last handle is dropped.
#[derive(Clone)]
pub struct Tex(Arc<TexInner>);
struct TexInner {
    img: GpuImage,
    home: Option<Arc<Mutex<Free>>>,
}
impl Drop for TexInner {
    fn drop(&mut self) {
        if let Some(h) = &self.home {
            let t = &self.img.texture;
            let mut f = h.lock().unwrap_or_else(PoisonError::into_inner);
            let now = f.now;
            f.list.push(((t.width(), t.height(), t.format(), t.mip_level_count()), self.img.clone(), now));
        }
    }
}
impl Deref for Tex {
    type Target = GpuImage;
    fn deref(&self) -> &GpuImage {
        &self.0.img
    }
}
impl Tex {
    /// A texture owned by somebody else.
    pub fn foreign(img: GpuImage) -> Self {
        Self(Arc::new(TexInner { img, home: None }))
    }
    pub fn image(&self) -> GpuImage {
        self.0.img.clone()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Pipe {
    /// `ops`: runs per-pixel effects. `blend`: reads what is underneath instead of using the blender of the GPU.
    Layer {
        ops: bool,
        blend: bool,
    },
    Copy,
    Down,
    Mip,
    Gauss,
    Up,
    Sharpen,
    Pixelate,
    Chromatic,
    Mirror,
    Bright,
    Glow,
    Shadow,
    ShadowOnly,
    Mask,
    Frame,
    Glyphs,
    Box,
    Transition,
}
impl Pipe {
    pub const COMPOSITOR: [Pipe; 21] = [
        Pipe::Layer { ops: false, blend: false },
        Pipe::Layer { ops: true, blend: false },
        Pipe::Layer { ops: false, blend: true },
        Pipe::Layer { ops: true, blend: true },
        Pipe::Copy,
        Pipe::Down,
        Pipe::Mip,
        Pipe::Gauss,
        Pipe::Up,
        Pipe::Sharpen,
        Pipe::Pixelate,
        Pipe::Chromatic,
        Pipe::Mirror,
        Pipe::Bright,
        Pipe::Glow,
        Pipe::Shadow,
        Pipe::ShadowOnly,
        Pipe::Mask,
        Pipe::Glyphs,
        Pipe::Box,
        Pipe::Transition,
    ];
}

macro_rules! shader {
    ($n:literal) => {
        ($n, include_str!(concat!("shaders/", $n, ".wgsl")))
    };
}

/// What a pass reads and writes. Missing inputs are bound to an empty texture.
pub struct Pass<'a> {
    pub pipe: Pipe,
    pub dst: &'a wgpu::TextureView,
    /// `None` keeps what the target has.
    pub clear: Option<wgpu::Color>,
    pub uniforms: &'a [[f32; 4]],
    pub tex: [Option<&'a wgpu::TextureView>; 4],
    pub volume: Option<&'a wgpu::TextureView>,
    pub storage: &'a [[f32; 4]],
    pub vertices: u32,
    pub instances: u32,
}
impl<'a> Pass<'a> {
    /// Covers the whole target.
    pub fn full(
        pipe: Pipe,
        dst: &'a wgpu::TextureView,
        uniforms: &'a [[f32; 4]],
        tex: [Option<&'a wgpu::TextureView>; 4],
    ) -> Self {
        Self {
            pipe,
            dst,
            clear: Some(wgpu::Color::TRANSPARENT),
            uniforms,
            tex,
            volume: None,
            storage: &[],
            vertices: 3,
            instances: 1,
        }
    }
}

struct Chunk {
    buf: wgpu::Buffer,
    data: Vec<u8>,
}

pub struct Ctx {
    pub gpu: Gpu,
    free: Arc<Mutex<Free>>,
    layout: wgpu::BindGroupLayout,
    pipe_layout: wgpu::PipelineLayout,
    empty: wgpu::TextureView,
    empty_volume: wgpu::TextureView,
    pipes: HashMap<Pipe, wgpu::RenderPipeline>,
    modules: HashMap<&'static str, wgpu::ShaderModule>,
    chunks: Vec<Chunk>,
    chunk: usize,
    align: usize,
    enc: Option<wgpu::CommandEncoder>,
}

impl Ctx {
    pub fn new(gpu: &Gpu) -> Self {
        let d = &gpu.device;
        let tex = |binding, view_dimension| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension,
                multisampled: false,
            },
            count: None,
        };
        let buf = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: true, min_binding_size: None },
            count: None,
        };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render"),
            entries: &[
                buf(0, wgpu::BufferBindingType::Uniform),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                tex(2, wgpu::TextureViewDimension::D2),
                tex(3, wgpu::TextureViewDimension::D2),
                tex(4, wgpu::TextureViewDimension::D2),
                tex(5, wgpu::TextureViewDimension::D2),
                tex(6, wgpu::TextureViewDimension::D3),
                buf(7, wgpu::BufferBindingType::Storage { read_only: true }),
            ],
        });
        let pipe_layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let limits = d.limits();
        Self {
            empty: gpu.target(1, 1, "empty").view,
            empty_volume: volume(gpu, [1, 1, 1], &[[0.0; 4]]).1,
            gpu: gpu.clone(),
            free: Arc::default(),
            layout,
            pipe_layout,
            pipes: HashMap::new(),
            modules: HashMap::new(),
            chunks: vec![],
            chunk: 0,
            align: limits.min_uniform_buffer_offset_alignment.max(limits.min_storage_buffer_offset_alignment)
                as usize,
            enc: None,
        }
    }

    /// Working texture from the pool, with whatever it had before.
    pub fn target(&self, w: u32, h: u32) -> Tex {
        self.texture(w, h, WORK_FORMAT, 1)
    }
    pub fn texture(&self, w: u32, h: u32, format: wgpu::TextureFormat, mips: u32) -> Tex {
        let max = self.gpu.device.limits().max_texture_dimension_2d;
        let key = (w.clamp(1, max), h.clamp(1, max), format, mips);
        let hit = {
            let mut f = self.free.lock().unwrap_or_else(PoisonError::into_inner);
            f.list.iter().rposition(|x| x.0 == key).map(|i| f.list.swap_remove(i).1)
        };
        let img = hit.unwrap_or_else(|| {
            use wgpu::TextureUsages as U;
            // Not every GPU can draw on 16 bit integers, and nobody needs it here.
            if format != wgpu::TextureFormat::Rgba16Unorm {
                return self.gpu.texture(key.0, key.1, format, mips, "render");
            }
            GpuImage::new(self.gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("samples"),
                size: wgpu::Extent3d { width: key.0, height: key.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: U::TEXTURE_BINDING | U::COPY_DST,
                view_formats: &[],
            }))
        });
        Tex(Arc::new(TexInner { img, home: Some(self.free.clone()) }))
    }

    fn encoder(&mut self) -> &mut wgpu::CommandEncoder {
        let gpu = &self.gpu;
        self.enc.get_or_insert_with(|| {
            gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("render") })
        })
    }

    /// Put `rows` in the ring. Returns the chunk and the offset.
    fn push(&mut self, rows: &[&[[f32; 4]]]) -> (usize, Vec<u32>) {
        let bytes: usize = rows.iter().map(|r| (r.len().max(1) * 16).next_multiple_of(self.align)).sum();
        while self.chunks.get(self.chunk).is_some_and(|c| c.data.len() + bytes > c.buf.size() as usize) {
            self.chunk += 1;
        }
        if self.chunk == self.chunks.len() {
            let buf = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("uniform ring"),
                size: bytes.max(CHUNK) as u64,
                usage: wgpu::BufferUsages::UNIFORM
                    | wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.chunks.push(Chunk { buf, data: vec![] });
        }
        let c = &mut self.chunks[self.chunk];
        let offsets = rows
            .iter()
            .map(|r| {
                let o = c.data.len();
                c.data.extend_from_slice(bytemuck::cast_slice(r));
                c.data.resize((o + r.len().max(1) * 16).next_multiple_of(self.align), 0);
                o as u32
            })
            .collect();
        (self.chunk, offsets)
    }

    pub fn pass(&mut self, p: Pass) {
        self.pipeline(p.pipe);
        // Shaders declare the largest block they may get.
        let rows = if matches!(p.pipe, Pipe::Layer { .. }) { LAYER_ROWS } else { 8 };
        let mut uniforms = p.uniforms.to_vec();
        uniforms.resize(rows, [0.0; 4]);
        let (chunk, offsets) = self.push(&[&uniforms, p.storage]);
        let size = |r: &[[f32; 4]]| wgpu::BufferSize::new((r.len().max(1) * 16) as u64);
        let t = |i: usize| wgpu::BindGroupEntry {
            binding: 2 + i as u32,
            resource: wgpu::BindingResource::TextureView(p.tex[i].unwrap_or(&self.empty)),
        };
        let buf = |binding, r| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &self.chunks[chunk].buf,
                offset: 0,
                size: size(r),
            }),
        };
        let bg = self.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                buf(0, &uniforms),
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(self.gpu.linear_sampler()),
                },
                t(0),
                t(1),
                t(2),
                t(3),
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(p.volume.unwrap_or(&self.empty_volume)),
                },
                buf(7, p.storage),
            ],
        });
        self.encoder();
        let (Some(e), Some(pipe)) = (self.enc.as_mut(), self.pipes.get(&p.pipe)) else { return };
        let load = p.clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear);
        let mut r = e.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: p.dst,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        r.set_pipeline(pipe);
        r.set_bind_group(0, &bg, &offsets);
        r.draw(0..p.vertices, 0..p.instances);
    }
    pub fn clear(&mut self, dst: &wgpu::TextureView, c: wgpu::Color) {
        self.encoder().begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(c), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
    }
    /// Copy a rectangle (x, y, w, h) to the same place of another texture.
    pub fn copy(&mut self, src: &GpuImage, dst: &GpuImage, r: [u32; 4]) {
        if r[2] == 0 || r[3] == 0 {
            return;
        }
        let at = |t| wgpu::TexelCopyTextureInfo {
            texture: t,
            mip_level: 0,
            origin: wgpu::Origin3d { x: r[0], y: r[1], z: 0 },
            aspect: wgpu::TextureAspect::All,
        };
        self.encoder().copy_texture_to_texture(
            at(&src.texture),
            at(&dst.texture),
            wgpu::Extent3d { width: r[2], height: r[3], depth_or_array_layers: 1 },
        );
    }
    /// Build mip levels `from + 1 ..= to` with a box filter.
    pub fn mips(&mut self, t: &GpuImage, from: u32, to: u32) {
        let view = |l| {
            t.texture.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: l,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        for m in from + 1..=to.min(t.texture.mip_level_count() - 1) {
            let (w, h) = ((t.width() >> m).max(1), (t.height() >> m).max(1));
            self.pass(Pass::full(
                Pipe::Mip,
                &view(m),
                &[[1.0 / w as f32, 1.0 / h as f32, 0.0, 0.0]],
                [Some(&view(m - 1)), None, None, None],
            ));
        }
    }
    /// Send everything recorded so far.
    pub fn submit(&mut self) {
        for c in &mut self.chunks {
            if !c.data.is_empty() {
                self.gpu.queue.write_buffer(&c.buf, 0, &c.data);
            }
            c.data.clear();
        }
        self.chunk = 0;
        if let Some(e) = self.enc.take() {
            self.gpu.queue.submit([e.finish()]);
        }
        let mut f = self.free.lock().unwrap_or_else(PoisonError::into_inner);
        f.now += 1;
        let now = f.now;
        f.list.retain(|x| x.2 + KEEP_FREE > now);
    }

    fn module(&mut self, name: &'static str, body: &str) -> wgpu::ShaderModule {
        let gpu = &self.gpu;
        self.modules
            .entry(name)
            .or_insert_with(|| {
                let src = format!("{}\n{body}", include_str!("shaders/common.wgsl"));
                gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some(name),
                    source: wgpu::ShaderSource::Wgsl(src.into()),
                })
            })
            .clone()
    }
    #[cfg(test)]
    pub fn pipe_count(&self) -> usize {
        self.pipes.len()
    }
    /// Compile a pipeline now, unless it was already.
    pub fn pipeline(&mut self, p: Pipe) {
        if self.pipes.contains_key(&p) {
            return;
        }
        let over = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let ((name, body), vs, fs, blend) = match p {
            Pipe::Layer { blend, .. } => {
                (shader!("layer"), "vs_quad", "fs_layer", if blend { None } else { over })
            }
            Pipe::Copy => (shader!("filters"), "vs_full", "fs_copy", over),
            Pipe::Down => (shader!("filters"), "vs_full", "fs_down", None),
            Pipe::Mip => (shader!("filters"), "vs_full", "fs_mip", None),
            Pipe::Gauss => (shader!("filters"), "vs_full", "fs_gauss", None),
            Pipe::Up => (shader!("filters"), "vs_full", "fs_up", None),
            Pipe::Sharpen => (shader!("filters"), "vs_full", "fs_sharpen", None),
            Pipe::Pixelate => (shader!("filters"), "vs_full", "fs_pixelate", None),
            Pipe::Chromatic => (shader!("filters"), "vs_full", "fs_chromatic", None),
            Pipe::Mirror => (shader!("filters"), "vs_full", "fs_mirror", None),
            Pipe::Bright => (shader!("filters"), "vs_full", "fs_bright", None),
            Pipe::Glow => (shader!("filters"), "vs_full", "fs_glow", None),
            Pipe::Shadow => (shader!("filters"), "vs_full", "fs_shadow", None),
            Pipe::ShadowOnly => (shader!("filters"), "vs_full", "fs_shadow", over),
            Pipe::Mask => (shader!("mask"), "vs_full", "fs_mask", None),
            Pipe::Frame => (shader!("yuv"), "vs_full", "fs_frame", None),
            Pipe::Glyphs => (shader!("text"), "vs_glyph", "fs_glyph", over),
            Pipe::Box => (shader!("text"), "vs_full", "fs_box", over),
            Pipe::Transition => (shader!("transition"), "vs_full", "fs_transition", None),
        };
        let m = self.module(name, body);
        let flags;
        let constants: &[(&str, f64)] = if let Pipe::Layer { ops, blend } = p {
            flags = [("HAS_OPS", ops as u8 as f64), ("BLEND", blend as u8 as f64)];
            &flags
        } else {
            &[]
        };
        let options = wgpu::PipelineCompilationOptions { constants, ..Default::default() };
        let format = if p == Pipe::Mask { wgpu::TextureFormat::R16Float } else { WORK_FORMAT };
        let primitive = wgpu::PrimitiveState {
            topology: if p == Pipe::Glyphs {
                wgpu::PrimitiveTopology::TriangleStrip
            } else {
                wgpu::PrimitiveTopology::TriangleList
            },
            ..Default::default()
        };
        let pipe = self.gpu.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(fs),
            layout: Some(&self.pipe_layout),
            vertex: wgpu::VertexState {
                module: &m,
                entry_point: Some(vs),
                compilation_options: options.clone(),
                buffers: &[],
            },
            primitive,
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &m,
                entry_point: Some(fs),
                compilation_options: options,
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        self.pipes.insert(p, pipe);
    }
}

/// Small table stored as a 3D half float texture.
pub fn volume(gpu: &Gpu, size: [u32; 3], data: &[[f32; 4]]) -> (wgpu::Texture, wgpu::TextureView) {
    let t = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("lut"),
        size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: size[2] },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: WORK_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let bytes: Vec<u8> = data.iter().flatten().flat_map(|v| f32_to_half(*v).to_le_bytes()).collect();
    gpu.queue.write_texture(
        t.as_image_copy(),
        &bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size[0] * 8),
            rows_per_image: Some(size[1]),
        },
        t.size(),
    );
    let v = t.create_view(&Default::default());
    (t, v)
}

/// Nearest half float. Tiny values become zero and huge ones infinity.
pub fn f32_to_half(v: f32) -> u16 {
    let b = v.to_bits();
    let sign = (b >> 16 & 0x8000) as u16;
    let a = f32::from_bits(b & 0x7fff_ffff);
    if a.is_nan() {
        return 0x7e00;
    }
    if a < 6.103_515_6e-5 {
        return sign | (a * 16_777_216.0).round() as u16;
    }
    if a >= 65520.0 {
        return sign | 0x7c00;
    }
    let r = (a.to_bits() + 0x1000) >> 13;
    sign | (r - (112 << 10)) as u16
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn halves_round_trip() {
        for i in 0..=65535u32 {
            let h = i as u16;
            let f = ve_gpu::half_to_f32(h);
            if f.is_nan() {
                continue;
            }
            assert_eq!(f32_to_half(f), h, "{f}");
        }
        for v in [0.1f32, 1.0, 0.333, 12.7, -0.5] {
            assert!((ve_gpu::half_to_f32(f32_to_half(v)) - v).abs() <= v.abs() / 2047.0);
        }
    }
}
