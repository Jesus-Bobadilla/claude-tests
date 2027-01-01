//! Image based light: from a panorama file or from a studio made by code. Computed once and kept.
use anyhow::{Context, Result};
use bytemuck::{Pod, Zeroable};
use half::f16;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::SystemTime,
};
use ve_gpu::{Gpu, GpuImage, WORK_FORMAT};

const CUBE: u32 = 512;
/// From mirror (512) to fully rough (4).
pub const LEVELS: u32 = 8;
const IRRADIANCE: u32 = 16;

pub struct EnvMaps {
    pub pano: GpuImage,
    pub specular: wgpu::TextureView,
    pub irradiance: wgpu::TextureView,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct Params {
    face: u32,
    rough: f32,
    samples: u32,
    kind: u32,
}

pub struct EnvCache {
    pipes: [wgpu::RenderPipeline; 4],
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    dummy_cube: wgpu::TextureView,
    pub brdf: GpuImage,
    studio: Option<EnvMaps>,
    /// Panoramas that could not be read, for whoever asks.
    pub problems: Vec<String>,
    files: HashMap<PathBuf, (Option<SystemTime>, Option<EnvMaps>)>,
}

fn cube(gpu: &Gpu, size: u32, mips: u32, label: &str) -> wgpu::Texture {
    use wgpu::TextureUsages as U;
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 6 },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: WORK_FORMAT,
        usage: U::RENDER_ATTACHMENT | U::TEXTURE_BINDING,
        view_formats: &[],
    })
}
fn cube_view(t: &wgpu::Texture) -> wgpu::TextureView {
    t.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::Cube),
        ..Default::default()
    })
}
fn face_view(t: &wgpu::Texture, face: u32, mip: u32) -> wgpu::TextureView {
    t.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2),
        base_array_layer: face,
        array_layer_count: Some(1),
        base_mip_level: mip,
        mip_level_count: Some(1),
        ..Default::default()
    })
}

impl EnvCache {
    pub fn new(gpu: &Gpu) -> Self {
        let d = &gpu.device;
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("environment"),
            source: wgpu::ShaderSource::Wgsl(include_str!("env.wgsl").into()),
        });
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
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("environment"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                tex(2, wgpu::TextureViewDimension::D2),
                tex(3, wgpu::TextureViewDimension::Cube),
            ],
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("environment"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipes = ["studio", "to_cube", "prefilter", "brdf"].map(|e| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(e),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(e),
                    compilation_options: Default::default(),
                    targets: &[Some(WORK_FORMAT.into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        });
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("environment"),
            address_mode_u: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let brdf = gpu.target(128, 128, "brdf");
        let mut me = Self {
            pipes,
            layout,
            sampler,
            dummy_cube: cube_view(&cube(gpu, 1, 1, "none")),
            brdf,
            problems: vec![],
            studio: None,
            files: HashMap::new(),
        };
        let mut e = d.create_command_encoder(&Default::default());
        let none = gpu.target(1, 1, "none");
        me.pass(gpu, &mut e, 3, Params::default(), &none.view, &me.dummy_cube, &me.brdf.view);
        gpu.queue.submit([e.finish()]);
        me.studio = Some(me.studio(gpu));
        me
    }
    fn pass(
        &self,
        gpu: &Gpu,
        e: &mut wgpu::CommandEncoder,
        pipe: usize,
        p: Params,
        pano: &wgpu::TextureView,
        cube: &wgpu::TextureView,
        dst: &wgpu::TextureView,
    ) {
        use wgpu::util::DeviceExt;
        let u = gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::bytes_of(&p),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bg = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: u.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(pano) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(cube) },
            ],
        });
        let mut r = e.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        r.set_pipeline(&self.pipes[pipe]);
        r.set_bind_group(0, &bg, &[]);
        r.draw(0..3, 0..1);
    }
    fn studio(&self, gpu: &Gpu) -> EnvMaps {
        let pano = gpu.target(2048, 1024, "studio");
        let mut e = gpu.device.create_command_encoder(&Default::default());
        let none = gpu.target(1, 1, "none");
        self.pass(gpu, &mut e, 0, Params::default(), &none.view, &self.dummy_cube, &pano.view);
        gpu.queue.submit([e.finish()]);
        self.filter(gpu, pano)
    }
    fn filter(&self, gpu: &Gpu, pano: GpuImage) -> EnvMaps {
        let src_mips = 32 - CUBE.leading_zeros();
        let src = cube(gpu, CUBE, src_mips, "panorama cube");
        let spec = cube(gpu, CUBE, LEVELS, "reflections");
        let irr = cube(gpu, IRRADIANCE, 1, "irradiance");
        let mut e = gpu.device.create_command_encoder(&Default::default());
        for f in 0..6 {
            self.pass(
                gpu,
                &mut e,
                1,
                Params { face: f, ..Default::default() },
                &pano.view,
                &self.dummy_cube,
                &face_view(&src, f, 0),
            );
        }
        let down = gpu.fullscreen_pipeline("cube mips", "@fragment fn copy(i: VsOut) -> @location(0) vec4f { return textureSampleLevel(tex, smp, i.uv, 0.); }", "copy", WORK_FORMAT, None);
        for f in 0..6 {
            for m in 1..src_mips {
                gpu.fullscreen(
                    &mut e,
                    &down,
                    &face_view(&src, f, m - 1),
                    &face_view(&src, f, m),
                    wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                );
            }
        }
        let all = cube_view(&src);
        for f in 0..6 {
            for m in 0..LEVELS {
                let samples = match m {
                    1 => 64,
                    2 => 128,
                    _ => 256,
                };
                self.pass(
                    gpu,
                    &mut e,
                    2,
                    Params { face: f, rough: m as f32 / (LEVELS - 1) as f32, samples, kind: 0 },
                    &pano.view,
                    &all,
                    &face_view(&spec, f, m),
                );
            }
            self.pass(
                gpu,
                &mut e,
                2,
                Params { face: f, rough: 1.0, samples: 1024, kind: 1 },
                &pano.view,
                &all,
                &face_view(&irr, f, 0),
            );
        }
        gpu.queue.submit([e.finish()]);
        EnvMaps { specular: cube_view(&spec), irradiance: cube_view(&irr), pano }
    }
    fn load(&self, gpu: &Gpu, path: &Path) -> Result<EnvMaps> {
        let img = image::ImageReader::open(path)?.with_guessed_format()?;
        let mut img = {
            let mut img = img;
            img.no_limits();
            img.decode()?
        };
        let limit = gpu.device.limits().max_texture_dimension_2d.min(4096);
        if img.width() > limit {
            img = img.resize(limit, limit, image::imageops::FilterType::Triangle);
        }
        // Ordinary pictures are sRGB; .hdr and .exr are linear already.
        let linear =
            matches!(img, image::DynamicImage::ImageRgb32F(_) | image::DynamicImage::ImageRgba32F(_));
        let img = img.into_rgb32f();
        let data: Vec<[f16; 4]> = img
            .pixels()
            .map(|p| {
                let c = p.0.map(|v| {
                    if v.is_finite() {
                        let v = v.clamp(0.0, 60000.0);
                        f16::from_f32(if linear { v } else { ve_gpu::srgb_to_linear(v) })
                    } else {
                        f16::ZERO
                    }
                });
                [c[0], c[1], c[2], f16::ONE]
            })
            .collect();
        let pano = gpu.target(img.width(), img.height(), "panorama");
        gpu.write(&pano, 0, 0, img.width(), img.height(), img.width() * 8, bytemuck::cast_slice(&data));
        Ok(self.filter(gpu, pano))
    }
    /// The maps to use and whether they come from a file. Falls back to the studio; the error is logged once.
    pub fn get(&mut self, gpu: &Gpu, hdri: Option<&Path>) -> Option<(&EnvMaps, bool)> {
        if let Some(p) = hdri {
            let time = std::fs::metadata(p).and_then(|m| m.modified()).ok();
            if self.files.get(p).is_none_or(|(t, _)| *t != time) {
                let m = self
                    .load(gpu, p)
                    .with_context(|| format!("no se pudo leer el panorama {}", p.display()))
                    .map_err(|e| {
                        log::warn!("{e:#}");
                        self.problems.push(format!("{e:#}"));
                    })
                    .ok();
                // Panoramas are big: only the last few stay.
                if self.files.len() > 3 {
                    self.files.clear();
                }
                self.files.insert(p.into(), (time, m));
            }
            if let Some((_, Some(m))) = self.files.get(p) {
                return Some((m, true));
            }
        }
        self.studio.as_ref().map(|s| (s, false))
    }
}
