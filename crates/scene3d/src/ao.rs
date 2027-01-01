//! Ambient occlusion passes. See `ao.wgsl`.
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use ve_gpu::{Gpu, GpuImage};
use wgpu::util::DeviceExt;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;
/// Reach, as a fraction of the height of the picture.
const RADIUS: f32 = 0.075;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    inv_vp: Mat4,
    eye: Vec4,
    k: Vec4,
}

pub struct Occlusion {
    layout: wgpu::BindGroupLayout,
    pipes: [wgpu::RenderPipeline; 2],
    none: wgpu::TextureView,
    targets: Option<[GpuImage; 2]>,
}

impl Occlusion {
    pub fn new(gpu: &Gpu) -> Self {
        let d = &gpu.device;
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("occlusion"),
            source: wgpu::ShaderSource::Wgsl(include_str!("ao.wgsl").into()),
        });
        let tex = |binding, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("occlusion"),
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
                tex(1, wgpu::TextureSampleType::Depth),
                tex(2, wgpu::TextureSampleType::Float { filterable: false }),
            ],
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipes = ["ao", "blur"].map(|e| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(e),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &m,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &m,
                    entry_point: Some(e),
                    compilation_options: Default::default(),
                    targets: &[Some(FORMAT.into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        });
        let none = gpu.texture(1, 1, FORMAT, 1, "none").view;
        Self { layout, pipes, none, targets: None }
    }
    /// `depth` is 0 at the near plane and 1 where there is nothing; `inv_vp` undoes the projection that made it.
    pub fn draw(
        &mut self,
        gpu: &Gpu,
        e: &mut wgpu::CommandEncoder,
        depth: &GpuImage,
        inv_vp: Mat4,
        eye: Vec3,
        tan_half_fov: f32,
    ) -> wgpu::TextureView {
        let (w, h) = depth.size();
        if self.targets.as_ref().is_none_or(|t| t[0].size() != (w, h)) {
            self.targets = Some(["occlusion", "soft occlusion"].map(|l| gpu.texture(w, h, FORMAT, 1, l)));
        }
        let Some([raw, soft]) = &self.targets else { return self.none.clone() };
        let p = Params {
            inv_vp,
            eye: eye.extend(RADIUS * h as f32),
            k: Vec4::new(RADIUS * 2.0 * tan_half_fov, w as f32, h as f32, 0.0),
        };
        let u = gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::bytes_of(&p),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        for (pipe, src, dst) in
            [(&self.pipes[0], &self.none, &raw.view), (&self.pipes[1], &raw.view, &soft.view)]
        {
            let g = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: u.as_entire_binding() },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&depth.view),
                    },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(src) },
                ],
            });
            let mut r = e.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("occlusion"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: dst,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            r.set_pipeline(pipe);
            r.set_bind_group(0, &g, &[]);
            r.draw(0..3, 0..1);
        }
        soft.view.clone()
    }
}
