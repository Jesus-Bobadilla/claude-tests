//! Draws a scene.
use crate::{
    ao::Occlusion,
    env::EnvCache,
    helpers,
    library::{Item, Library, ModelCache},
    model::*,
    shadows::{self, Extent, GpuLight, MAP_SIZE, MAX_LIGHTS, MAX_MAPS},
    textures::{Key, Textures, Usage},
    view::SceneView,
};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec2, Vec3, Vec4};
use std::{collections::HashMap, sync::Arc};
use ve_core::*;
use ve_gpu::{Gpu, GpuImage, PaintedMaps, WORK_FORMAT, srgb_to_linear};
use wgpu::util::DeviceExt;

/// Where pictures that change come from.
pub trait SceneAssets {
    /// Current state of a texture of the editor.
    fn painted(&mut self, id: TextureId) -> Option<PaintedMaps>;
    /// Frame of a video in [`WORK_FORMAT`], linear and premultiplied.
    fn video(&mut self, media: MediaId, t: Time) -> Option<GpuImage>;
}

const SAMPLES: u32 = 4;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Pictures drawn without using something before its memory is freed.
const KEEP: u64 = 240;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Frame {
    view_proj: Mat4,
    inv_view_proj: Mat4,
    cam: Vec4,
    env: Vec4,
    opts: Vec4,
    grid: Vec4,
    lights: [GpuLight; MAX_LIGHTS],
    shadows: [[Mat4; 2]; MAX_MAPS],
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Object {
    model: Mat4,
    material: u32,
    joints: i32,
    morph_at: u32,
    morph_count: u32,
    verts: u32,
    flip: f32,
    pad: Vec2,
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Mat {
    base: Vec4,
    emissive: Vec4,
    mr: Vec4,
    uv: [[Vec4; 2]; 5],
    flags: [u32; 4],
}

struct GpuPrim {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    morphs: Option<wgpu::BindGroup>,
}
struct GpuModel {
    prims: Vec<GpuPrim>,
    _model: Arc<Model>,
    used: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Pipe {
    Opaque,
    Cut,
    Blend,
    Catcher,
    Depth,
    DepthCut,
    Mask,
    Backdrop,
    Sky,
    Line,
    Grid,
    Outline,
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Cull {
    None,
    Back,
    Front,
}

struct Draw {
    model: usize,
    prim: usize,
    object: u32,
    material: usize,
    cull: Cull,
    center: Vec3,
    bounds: Aabb,
    node: NodeId,
    catcher: bool,
}
struct Ready {
    group: wgpu::BindGroup,
    alpha: Alpha,
    double_sided: bool,
}

/// One texture of a material before it is loaded.
enum Source {
    None,
    Key(Key),
    /// Already on the GPU, and whether its colour is premultiplied.
    Image(GpuImage, bool),
}

/// Draws [`Scene3D`]s. Keep one per GPU: it holds models, textures and environments.
pub struct SceneRenderer {
    gpu: Gpu,
    pub(crate) lib: Library,
    env: EnvCache,
    textures: Textures,
    meshes: HashMap<usize, GpuModel>,
    module: wgpu::ShaderModule,
    frame_layout: wgpu::BindGroupLayout,
    world_layout: wgpu::BindGroupLayout,
    pass_layout: wgpu::BindGroupLayout,
    material_layout: wgpu::BindGroupLayout,
    morph_layout: wgpu::BindGroupLayout,
    pipes: HashMap<(Pipe, Cull), wgpu::RenderPipeline>,
    samplers: HashMap<[wgpu::AddressMode; 2], wgpu::Sampler>,
    shadow_sampler: wgpu::Sampler,
    white: GpuImage,
    flat: GpuImage,
    no_morphs: wgpu::BindGroup,
    shadow_maps: wgpu::Texture,
    occlusion: Occlusion,
    /// Colour and depth with several samples, and depth with one.
    targets: Option<[GpuImage; 3]>,
    frame: u64,
}

fn rgb(c: [f32; 3]) -> Vec3 {
    Vec3::from(c.map(srgb_to_linear))
}
fn buffer<T: Pod>(gpu: &Gpu, data: &[T], usage: wgpu::BufferUsages) -> wgpu::Buffer {
    // Bindings cannot be empty.
    let none = [T::zeroed()];
    gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(if data.is_empty() { &none } else { data }),
        usage,
    })
}
fn bind(gpu: &Gpu, layout: &wgpu::BindGroupLayout, list: &[(u32, wgpu::BindingResource)]) -> wgpu::BindGroup {
    let entries: Vec<_> =
        list.iter().map(|(b, r)| wgpu::BindGroupEntry { binding: *b, resource: r.clone() }).collect();
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries: &entries })
}
fn image_2d(
    gpu: &Gpu,
    size: (u32, u32),
    layers: u32,
    samples: u32,
    format: wgpu::TextureFormat,
    sampled: bool,
    label: &str,
) -> wgpu::Texture {
    use wgpu::TextureUsages as U;
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: layers },
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: if sampled { U::RENDER_ATTACHMENT | U::TEXTURE_BINDING } else { U::RENDER_ATTACHMENT },
        view_formats: &[],
    })
}

impl SceneRenderer {
    /// Compiles the shader and makes the studio light; takes a moment, so keep the renderer.
    pub fn new(gpu: &Gpu) -> Self {
        use wgpu::{BindingType as B, ShaderStages as S};
        let d = &gpu.device;
        let layout = |label, list: &[(u32, S, B)]| {
            let entries: Vec<_> = list
                .iter()
                .map(|(binding, visibility, ty)| wgpu::BindGroupLayoutEntry {
                    binding: *binding,
                    visibility: *visibility,
                    ty: *ty,
                    count: None,
                })
                .collect();
            d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &entries,
            })
        };
        let storage = B::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let uniform = |has_dynamic_offset| B::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset,
            min_binding_size: None,
        };
        let tex = |view_dimension| B::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension,
            multisampled: false,
        };
        let (flat2, cube) = (tex(wgpu::TextureViewDimension::D2), tex(wgpu::TextureViewDimension::Cube));
        let smp = B::Sampler(wgpu::SamplerBindingType::Filtering);
        let frame_layout = layout(
            "frame",
            &[
                (0, S::VERTEX_FRAGMENT, uniform(false)),
                (1, S::VERTEX_FRAGMENT, storage),
                (2, S::FRAGMENT, storage),
                (3, S::VERTEX, storage),
                (4, S::VERTEX, storage),
            ],
        );
        let world_layout = layout(
            "world",
            &[
                (0, S::FRAGMENT, cube),
                (1, S::FRAGMENT, cube),
                (2, S::FRAGMENT, flat2),
                (3, S::FRAGMENT, smp),
                (4, S::FRAGMENT, flat2),
                (5, S::FRAGMENT, smp),
                (
                    6,
                    S::FRAGMENT,
                    B::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                ),
                (7, S::FRAGMENT, B::Sampler(wgpu::SamplerBindingType::Comparison)),
                (9, S::FRAGMENT, flat2),
            ],
        );
        let pass_layout = layout("depth pass", &[(8, S::VERTEX, uniform(true))]);
        let material_layout = layout(
            "material",
            &std::array::from_fn::<_, 10, _>(|i| (i as u32, S::FRAGMENT, if i < 5 { flat2 } else { smp })),
        );
        let morph_layout = layout("morphs", &[(0, S::VERTEX, storage)]);
        let no_morphs = bind(
            gpu,
            &morph_layout,
            &[(0, buffer::<Vec4>(gpu, &[], wgpu::BufferUsages::STORAGE).as_entire_binding())],
        );
        Self {
            lib: Library::default(),
            env: EnvCache::new(gpu),
            textures: Textures::default(),
            meshes: HashMap::new(),
            module: d.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("scene"),
                source: wgpu::ShaderSource::Wgsl(include_str!("scene.wgsl").into()),
            }),
            frame_layout,
            world_layout,
            pass_layout,
            material_layout,
            morph_layout,
            pipes: HashMap::new(),
            samplers: HashMap::new(),
            shadow_sampler: d.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("shadows"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                compare: Some(wgpu::CompareFunction::LessEqual),
                ..Default::default()
            }),
            white: gpu.upload_rgba8(1, 1, &[255; 4], false, false, "white"),
            flat: gpu.upload_rgba8(1, 1, &[128, 128, 255, 255], false, false, "flat normal"),
            no_morphs,
            shadow_maps: image_2d(gpu, (1, 1), 1, 1, DEPTH, true, "shadows"),
            occlusion: Occlusion::new(gpu),
            targets: None,
            frame: 0,
            gpu: gpu.clone(),
        }
    }
    /// The models in memory, to load them from another thread.
    pub fn models(&self) -> ModelCache {
        self.lib.models.clone()
    }
    /// With `true`, models that are not in memory are read by another thread and the picture comes without them;
    /// `take_pending` tells it. With `false`, the default, the picture waits.
    pub fn set_background(&mut self, on: bool) {
        self.lib.background = on;
    }
    /// Whether something was left out since the last call because it was still being read.
    pub fn take_pending(&mut self) -> bool {
        std::mem::take(&mut self.lib.pending)
    }
    /// Models, pictures and panoramas that could not be read since the last call.
    pub fn take_problems(&mut self) -> Vec<String> {
        let mut v = self.lib.take_problems();
        v.append(&mut self.textures.problems);
        v.append(&mut self.env.problems);
        v
    }

    fn pipe(&mut self, p: Pipe, c: Cull) -> wgpu::RenderPipeline {
        if let Some(x) = self.pipes.get(&(p, c)) {
            return x.clone();
        }
        let d = &self.gpu.device;
        let mesh = !matches!(p, Pipe::Backdrop | Pipe::Sky | Pipe::Line | Pipe::Grid | Pipe::Outline);
        let depth_only = matches!(p, Pipe::Depth | Pipe::DepthCut | Pipe::Mask);
        let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            immediate_size: 0,
            bind_group_layouts: &[
                Some(&self.frame_layout),
                Some(if depth_only { &self.pass_layout } else { &self.world_layout }),
                Some(&self.material_layout),
                Some(&self.morph_layout),
            ],
        });
        let (vs, fs) = match p {
            Pipe::Opaque => ("vs_main", "fs_opaque"),
            Pipe::Cut => ("vs_main", "fs_cut"),
            Pipe::Blend => ("vs_main", "fs_blend"),
            Pipe::Catcher => ("vs_main", "fs_catcher"),
            Pipe::Depth => ("vs_pass", ""),
            Pipe::DepthCut => ("vs_pass", "fs_depth_cut"),
            Pipe::Mask => ("vs_pass", "fs_mask"),
            Pipe::Backdrop => ("vs_full", "fs_backdrop"),
            Pipe::Sky => ("vs_full", "fs_sky"),
            Pipe::Line => ("vs_line", "fs_line"),
            Pipe::Grid => ("vs_grid", "fs_grid"),
            Pipe::Outline => ("vs_full", "fs_outline"),
        };
        const MESH: [wgpu::VertexAttribute; 8] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32x2, 4 => Float32x2, 5 => Unorm16x4, 6 => Uint16x4, 7 => Float32x4];
        const LINE: [wgpu::VertexAttribute; 3] =
            wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];
        let buffers = match p {
            _ if mesh => vec![Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &MESH,
            })],
            Pipe::Line => vec![Some(wgpu::VertexBufferLayout {
                array_stride: 48,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &LINE,
            })],
            _ => vec![],
        };
        let single = depth_only || p == Pipe::Outline;
        let write = matches!(p, Pipe::Opaque | Pipe::Cut | Pipe::Depth | Pipe::DepthCut);
        let compare = match p {
            Pipe::Depth | Pipe::DepthCut => wgpu::CompareFunction::Less,
            Pipe::Backdrop | Pipe::Sky => wgpu::CompareFunction::Always,
            _ => wgpu::CompareFunction::GreaterEqual,
        };
        let format = if p == Pipe::Mask { wgpu::TextureFormat::R8Unorm } else { WORK_FORMAT };
        let blend = matches!(p, Pipe::Blend | Pipe::Catcher | Pipe::Line | Pipe::Grid | Pipe::Outline)
            .then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let targets = [Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })];
        let x = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(vs),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &self.module,
                entry_point: Some(vs),
                compilation_options: Default::default(),
                buffers: &buffers,
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: match c {
                    Cull::None => None,
                    Cull::Back => Some(wgpu::Face::Back),
                    Cull::Front => Some(wgpu::Face::Front),
                },
                ..Default::default()
            },
            depth_stencil: (!matches!(p, Pipe::Mask | Pipe::Outline)).then(|| wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(write),
                depth_compare: Some(compare),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: if single { 1 } else { SAMPLES },
                ..Default::default()
            },
            fragment: (p != Pipe::Depth).then(|| wgpu::FragmentState {
                module: &self.module,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets: if p == Pipe::DepthCut { &[] } else { &targets },
            }),
            multiview_mask: None,
            cache: None,
        });
        self.pipes.insert((p, c), x.clone());
        x
    }
    fn sampler(&mut self, wrap: [wgpu::AddressMode; 2]) -> wgpu::Sampler {
        let d = &self.gpu.device;
        self.samplers
            .entry(wrap)
            .or_insert_with(|| {
                d.create_sampler(&wgpu::SamplerDescriptor {
                    label: Some("material"),
                    address_mode_u: wrap[0],
                    address_mode_v: wrap[1],
                    mag_filter: wgpu::FilterMode::Linear,
                    min_filter: wgpu::FilterMode::Linear,
                    mipmap_filter: wgpu::MipmapFilterMode::Linear,
                    anisotropy_clamp: 16,
                    ..Default::default()
                })
            })
            .clone()
    }
    fn material_group(
        &mut self,
        images: [&GpuImage; 5],
        wraps: [[wgpu::AddressMode; 2]; 5],
    ) -> wgpu::BindGroup {
        let s = wraps.map(|w| self.sampler(w));
        let list: Vec<_> = images
            .iter()
            .enumerate()
            .map(|(i, t)| (i as u32, wgpu::BindingResource::TextureView(&t.view)))
            .chain(s.iter().enumerate().map(|(i, s)| (i as u32 + 5, wgpu::BindingResource::Sampler(s))))
            .collect();
        bind(&self.gpu, &self.material_layout, &list)
    }
    fn upload_model(&mut self, m: &Arc<Model>) -> usize {
        let id = Arc::as_ptr(m) as usize;
        let (gpu, layout, frame) = (&self.gpu, &self.morph_layout, self.frame);
        self.meshes
            .entry(id)
            .or_insert_with(|| {
                let limit = gpu.device.limits().max_storage_buffer_binding_size;
                let prims = m
                    .prims
                    .iter()
                    .map(|p| {
                        let size = (p.morphs.len() * p.verts.len() * 32) as u64;
                        if size > limit {
                            log::warn!("demasiadas formas (morphs) para esta GPU: no se usan");
                        }
                        GpuPrim {
                            vertices: buffer(gpu, &p.verts, wgpu::BufferUsages::VERTEX),
                            indices: buffer(gpu, &p.indices, wgpu::BufferUsages::INDEX),
                            count: p.indices.len() as u32,
                            morphs: (size > 0 && size <= limit).then(|| {
                                bind(
                                    gpu,
                                    layout,
                                    &[(
                                        0,
                                        buffer(gpu, &p.morphs.concat(), wgpu::BufferUsages::STORAGE)
                                            .as_entire_binding(),
                                    )],
                                )
                            }),
                        }
                    })
                    .collect();
                GpuModel { prims, _model: m.clone(), used: frame }
            })
            .used = frame;
        id
    }

    /// Where the five textures of a material come from, and its numbers.
    fn resolve(
        &mut self,
        view: &SceneView,
        item: &Item,
        index: usize,
        assets: &mut dyn SceneAssets,
    ) -> Option<([Source; 5], [Slot; 5], Mat, Alpha, bool)> {
        let t = view.time;
        let (m, file) = item.material(index)?;
        let model = Arc::as_ptr(&item.model) as usize;
        let mut slots = [Slot::default(); 5];
        let mut alpha = Alpha::Opaque;
        let refs = [&m.base_texture, &m.metal_rough_texture, &m.normal_texture, &m.emissive_texture];
        let of_file = [
            &file.mat.base_texture,
            &file.mat.metal_rough_texture,
            &file.mat.normal_texture,
            &file.mat.emissive_texture,
        ];
        let mut src: [Source; 5] = std::array::from_fn(|_| Source::None);
        for (i, r) in refs.into_iter().enumerate() {
            let same = r == of_file[i];
            if same {
                slots[i] = file.slots[i];
            }
            let usage = match i {
                BASE if same && file.alpha == Alpha::Opaque => Usage::Color,
                BASE => Usage::Cutout,
                EMISSIVE => Usage::Color,
                _ => Usage::Data,
            };
            let mut video = |media, t| match assets.video(media, t) {
                Some(v) => Source::Image(self.textures.video(&self.gpu, media, t, v, self.frame), true),
                None => Source::None,
            };
            src[i] = match r {
                None => Source::None,
                Some(TextureRef::Embedded(k)) => Source::Key(Key::Embedded(model, *k, usage)),
                Some(TextureRef::Image(id)) => match view.project.media(*id) {
                    Some(x) if x.kind == MediaKind::Video => video(*id, t),
                    Some(x) => Source::Key(Key::File(x.path.clone(), usage)),
                    None => Source::None,
                },
                Some(TextureRef::Video { media, offset }) => video(*media, t + *offset),
            };
            if i == BASE && same {
                alpha = file.alpha;
            }
            if i == BASE && matches!(src[i], Source::Image(..)) {
                alpha = Alpha::Blend;
            }
            for row in [0, 3] {
                slots[i].xf[row] *= m.uv_scale;
                slots[i].xf[row + 1] *= m.uv_scale;
            }
        }
        if let Some(k) = file.occlusion {
            src[OCCLUSION] = Source::Key(Key::Embedded(model, k, Usage::Data));
            slots[OCCLUSION] = file.slots[OCCLUSION];
        }
        let [r, g, b, a] = m.base_color.at(t);
        let mut base = rgb([r, g, b]).extend(a.clamp(0.0, 1.0));
        let (mut metal, mut rough) = (m.metallic.at(t), m.roughness.at(t));
        let mut emissive = rgb(m.emissive.at(t));
        let mut normal_scale = if *refs[NORMAL] == *of_file[NORMAL] { file.normal_scale } else { 1.0 };
        // Painted channels are final: they replace the material's numbers instead of multiplying them.
        if let Some(p) = m.painted.and_then(|id| assets.painted(id)) {
            for (i, img) in [p.base_color, p.metal_rough, p.normal, p.emissive].into_iter().enumerate() {
                let Some(img) = img else { continue };
                (src[i], slots[i]) = (Source::Image(img, false), Slot::default());
                match i {
                    BASE => {
                        base = Vec3::ONE.extend(base.w);
                        alpha = Alpha::Blend;
                    }
                    METAL_ROUGH => (metal, rough) = (1.0, 1.0),
                    NORMAL => normal_scale = 1.0,
                    _ => emissive = Vec3::ONE,
                }
            }
        }
        if base.w < 0.999 {
            alpha = Alpha::Blend;
        }
        let mat = Mat {
            base,
            emissive: (emissive * m.emissive_strength.at(t).max(0.0)).extend(file.cutoff),
            mr: Vec4::new(metal, rough, normal_scale, file.occlusion_strength),
            uv: std::array::from_fn(|i| {
                let s = &slots[i];
                [
                    Vec4::new(s.xf[0], s.xf[1], s.xf[2], s.uv_set as f32),
                    Vec4::new(s.xf[3], s.xf[4], s.xf[5], 0.0),
                ]
            }),
            flags: [m.unlit as u32, 0, 0, 0],
        };
        Some((src, slots, mat, alpha, m.double_sided))
    }

    /// Draws the scene. The picture is premultiplied and linear, also where nothing is drawn.
    pub fn render(&mut self, view: &SceneView, assets: &mut dyn SceneAssets) -> GpuImage {
        self.frame += 1;
        let (gpu, size) = (self.gpu.clone(), (view.size.0.max(1), view.size.1.max(1)));
        let (env, t) = (&view.scene.environment, view.time);
        let cam = view.resolved_camera();
        let eye = cam.cam_to_world.w_axis.truncate();
        let items = self.lib.items(view.project, view.scene, t);

        // Materials first as descriptions, so that all missing files are decoded together.
        let mut wanted: Vec<(Key, Arc<Model>)> = vec![];
        let mut described = vec![];
        let mut material_at: HashMap<(usize, usize), usize> = HashMap::new();
        for (i, item) in items.iter().enumerate() {
            for p in &item.model.parts {
                let index = item.model.prims[p.prim].material;
                if material_at.contains_key(&(i, index)) {
                    continue;
                }
                let Some(r) = self.resolve(view, item, index, assets) else { continue };
                for s in &r.0 {
                    if let Source::Key(k) = s {
                        wanted.push((k.clone(), item.model.clone()));
                    }
                }
                material_at.insert((i, index), described.len());
                described.push((r, item.catcher));
            }
        }
        self.textures.load(&gpu, &wanted, self.frame);
        let (mut mats, mut ready) = (vec![], vec![]);
        for ((src, slots, mut mat, mut alpha, double_sided), catcher) in described {
            let mut images = [
                self.white.clone(),
                self.white.clone(),
                self.flat.clone(),
                self.white.clone(),
                self.white.clone(),
            ];
            for (i, s) in src.into_iter().enumerate() {
                match s {
                    Source::None => continue,
                    Source::Key(k) => {
                        let Some(x) = self.textures.get(&k) else { continue };
                        if i == BASE
                            && matches!(k, Key::File(_, Usage::Cutout) | Key::Embedded(_, _, Usage::Cutout))
                            && x.has_alpha
                        {
                            mat.flags[2] |= 1;
                            if alpha == Alpha::Opaque {
                                alpha = Alpha::Blend;
                            }
                        }
                        images[i] = x.image.clone();
                    }
                    Source::Image(x, premultiplied) => {
                        if i == BASE && premultiplied {
                            mat.flags[2] |= 1;
                        }
                        images[i] = x;
                    }
                }
                mat.uv[i][1].w = 1.0;
            }
            mat.flags[1] = alpha as u32;
            if let Some(o) = catcher {
                mat.base.w = o;
            }
            mats.push(mat);
            let group = self.material_group(
                [&images[0], &images[1], &images[2], &images[3], &images[4]],
                slots.map(|s| s.wrap),
            );
            ready.push(Ready { group, alpha, double_sided });
        }

        // Geometry.
        let (mut objects, mut joints, mut morphs, mut draws) = (vec![], vec![], vec![], vec![]);
        for (i, item) in items.iter().enumerate() {
            let model = self.upload_model(&item.model);
            for p in &item.model.parts {
                let prim = &item.model.prims[p.prim];
                let Some(&material) = material_at.get(&(i, prim.material)) else { continue };
                let skin = item.model.joint_matrices(p, &item.pose);
                let bounds = item.model.part_bounds(p, &item.pose, skin.as_deref()).transformed(&item.world);
                let active = if self.meshes[&model].prims[p.prim].morphs.is_some() {
                    item.model.active_morphs(p, &item.pose)
                } else {
                    vec![]
                };
                let m = if skin.is_some() { item.world } else { item.world * item.pose.globals[p.node] };
                let flip = if m.determinant() < 0.0 { -1.0 } else { 1.0 };
                let cull = if ready[material].double_sided || item.catcher.is_some() {
                    Cull::None
                } else if flip < 0.0 {
                    Cull::Front
                } else {
                    Cull::Back
                };
                draws.push(Draw {
                    model,
                    prim: p.prim,
                    object: objects.len() as u32,
                    material,
                    cull,
                    center: bounds.center(),
                    bounds,
                    node: item.node.id,
                    catcher: item.catcher.is_some(),
                });
                objects.push(Object {
                    model: m,
                    material: material as u32,
                    joints: if skin.is_some() { joints.len() as i32 } else { -1 },
                    morph_at: morphs.len() as u32,
                    morph_count: active.len() as u32,
                    verts: prim.verts.len() as u32,
                    flip,
                    pad: Vec2::ZERO,
                });
                joints.extend(skin.into_iter().flatten());
                morphs.extend(active.iter().map(|(i, w)| Vec2::new(*i as f32, *w)));
            }
        }

        // A floor under everything else throws no shadow anybody can see, and would waste most of the map.
        let solid: Vec<&Draw> = draws.iter().filter(|d| !d.catcher && !d.bounds.is_empty()).collect();
        let is_floor = |d: &Draw| {
            let s = d.bounds.size();
            s.y < 0.02 * s.max_element()
                && solid.len() > 1
                && solid.iter().all(|o| {
                    o.object == d.object
                        || o.bounds.max.y >= d.bounds.max.y
                            && o.bounds.size().y > s.y
                            && o.bounds.min.y >= d.bounds.min.y - 0.02 * s.max_element()
                })
        };
        let casters: Vec<bool> =
            draws.iter().map(|d| !d.catcher && !d.bounds.is_empty() && !is_floor(d)).collect();
        let sum = |f: &dyn Fn(usize) -> bool| {
            draws.iter().enumerate().filter(|(i, _)| f(*i)).fold(Aabb::EMPTY, |b, (_, d)| b.union(d.bounds))
        };
        let all = sum(&|_| true);
        let reach = all
            .corners()
            .iter()
            .map(|c| c.distance(eye))
            .fold(cam.near * 2.0, |a, b| if b.is_finite() { a.max(b) } else { a })
            .min(cam.far);
        let tan = (cam.fov.to_radians() * 0.5).tan();
        let frustum = std::array::from_fn(|i| {
            let d = if i < 4 { cam.near } else { reach };
            let (x, y) = (if i % 2 == 0 { -1.0 } else { 1.0 }, if i / 2 % 2 == 0 { -1.0 } else { 1.0 });
            cam.cam_to_world
                .transform_point3(Vec3::new(x * tan * size.0 as f32 / size.1 as f32, y * tan, -1.0) * d)
        });
        let (lights, maps) =
            shadows::lights(view.scene, t, &Extent { casters: sum(&|i| casters[i]), all, frustum });

        // Frame data.
        let vp = view.view_proj();
        let angle = env.rotation.to_radians();
        let (Some((em, from_file)), editor) =
            (self.env.get(&gpu, env.hdri.as_deref()), view.editor.unwrap_or_default())
        else {
            return gpu.target(size.0, size.1, "scene");
        };
        let world_views = [em.specular.clone(), em.irradiance.clone(), em.pano.view.clone()];
        let height = (eye.y.abs() * 0.5).max(0.2).log10();
        let mut f = Frame {
            view_proj: vp,
            inv_view_proj: vp.inverse(),
            cam: eye.extend(env.exposure.at(t).exp2()),
            env: Vec4::new(env.intensity.at(t).max(0.0), angle.cos(), angle.sin(), from_file as u32 as f32),
            opts: Vec4::new(lights.len() as f32, env.tonemap as u32 as f32, size.0 as f32, size.1 as f32),
            grid: Vec4::new(
                10f32.powf(height.floor()),
                1.0 - height.fract().rem_euclid(1.0),
                eye.y.abs() * 25.0 + 25.0,
                0.0,
            ),
            lights: [GpuLight::zeroed(); MAX_LIGHTS],
            shadows: [[Mat4::ZERO; 2]; MAX_MAPS],
        };
        f.lights[..lights.len()].copy_from_slice(&lights);
        for (s, m) in f.shadows.iter_mut().zip(&maps) {
            *s = [*m, m.inverse().transpose()];
        }
        let st = wgpu::BufferUsages::STORAGE;
        let frame_group = bind(
            &gpu,
            &self.frame_layout,
            &[
                (0, buffer(&gpu, &[f], wgpu::BufferUsages::UNIFORM).as_entire_binding()),
                (1, buffer(&gpu, &objects, st).as_entire_binding()),
                (2, buffer(&gpu, &mats, st).as_entire_binding()),
                (3, buffer(&gpu, &joints, st).as_entire_binding()),
                (4, buffer(&gpu, &morphs, st).as_entire_binding()),
            ],
        );
        let layers = maps.len().max(1) as u32;
        if !maps.is_empty()
            && (self.shadow_maps.width() != MAP_SIZE || self.shadow_maps.depth_or_array_layers() < layers)
        {
            self.shadow_maps = image_2d(&gpu, (MAP_SIZE, MAP_SIZE), layers, 1, DEPTH, true, "shadows");
        }
        let shadow_view = self.shadow_maps.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        // Cameras of the depth passes: one per map and then the view itself, for the occlusion and the selection. They all
        // count depth from near to far.
        let pass_vp = Mat4::from_cols(Vec4::X, Vec4::Y, Vec4::NEG_Z, Vec4::new(0.0, 0.0, 1.0, 1.0)) * vp;
        let step = gpu.device.limits().min_uniform_buffer_offset_alignment.max(64) as usize;
        let mut cams = vec![0u8; step * (maps.len() + 1)];
        for (i, m) in maps.iter().chain([&pass_vp]).enumerate() {
            cams[i * step..i * step + 64].copy_from_slice(bytemuck::bytes_of(m));
        }
        let cams = buffer(&gpu, &cams, wgpu::BufferUsages::UNIFORM);
        let pass_group = bind(
            &gpu,
            &self.pass_layout,
            &[(
                8,
                wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &cams,
                    offset: 0,
                    size: wgpu::BufferSize::new(64),
                }),
            )],
        );

        let world_sampler = self.sampler([wgpu::AddressMode::Repeat, wgpu::AddressMode::ClampToEdge]);
        // Pipelines before any pass, since making them needs the whole renderer.
        let plain = self.material_group(
            [
                &self.white.clone(),
                &self.white.clone(),
                &self.flat.clone(),
                &self.white.clone(),
                &self.white.clone(),
            ],
            [[wgpu::AddressMode::ClampToEdge; 2]; 5],
        );
        let mut steps: Vec<(wgpu::RenderPipeline, &Draw)> = vec![];
        for (first, second) in
            [(Pipe::Opaque, Alpha::Opaque), (Pipe::Cut, Alpha::Mask), (Pipe::Cut, Alpha::Blend)]
        {
            for d in draws.iter().filter(|d| !d.catcher && ready[d.material].alpha == second) {
                // Evenly transparent: there is no solid part.
                if second == Alpha::Blend && mats[d.material].base.w < 0.99 {
                    continue;
                }
                steps.push((self.pipe(first, d.cull), d));
            }
        }
        let solids = steps.len();
        for d in draws.iter().filter(|d| d.catcher) {
            steps.push((self.pipe(Pipe::Catcher, Cull::None), d));
        }
        let forward = -cam.cam_to_world.z_axis.truncate();
        let mut glass: Vec<&Draw> =
            draws.iter().filter(|d| !d.catcher && ready[d.material].alpha == Alpha::Blend).collect();
        glass.sort_by(|a, b| (b.center - eye).dot(forward).total_cmp(&(a.center - eye).dot(forward)));
        for d in glass {
            // Far side of see-through things before the near one.
            if d.cull == Cull::None {
                steps.push((self.pipe(Pipe::Blend, Cull::Front), d));
                steps.push((self.pipe(Pipe::Blend, Cull::Back), d));
            } else {
                steps.push((self.pipe(Pipe::Blend, d.cull), d));
            }
        }
        let shadow_steps: Vec<(wgpu::RenderPipeline, &Draw)> = draws
            .iter()
            .zip(&casters)
            .filter(|(_, c)| **c)
            .map(|(d, _)| {
                (
                    self.pipe(
                        if ready[d.material].alpha == Alpha::Opaque { Pipe::Depth } else { Pipe::DepthCut },
                        Cull::None,
                    ),
                    d,
                )
            })
            .collect();
        // Everything that fills its pixels, and the catchers, which also get the contact shadow.
        let depth_steps: Vec<(wgpu::RenderPipeline, &Draw)> = draws
            .iter()
            .filter(|d| {
                ready[d.material].alpha != Alpha::Blend || mats[d.material].base.w > 0.99 || d.catcher
            })
            .map(|d| {
                (
                    self.pipe(
                        if ready[d.material].alpha == Alpha::Opaque || d.catcher {
                            Pipe::Depth
                        } else {
                            Pipe::DepthCut
                        },
                        d.cull,
                    ),
                    d,
                )
            })
            .collect();
        let backdrop = view.backdrop.filter(|_| !env.visible && env.background.is_none()).map(|b| {
            let g = self.material_group(
                [b, &self.white.clone(), &self.flat.clone(), &self.white.clone(), &self.white.clone()],
                [[wgpu::AddressMode::ClampToEdge; 2]; 5],
            );
            (self.pipe(Pipe::Backdrop, Cull::None), g)
        });
        let sky = env.visible.then(|| self.pipe(Pipe::Sky, Cull::None));
        let grid = editor.grid.then(|| self.pipe(Pipe::Grid, Cull::None));
        let help = if editor.show_helpers { helpers::lines(view) } else { vec![] };
        let help = (!help.is_empty()).then(|| {
            (
                self.pipe(Pipe::Line, Cull::None),
                buffer(&gpu, &help, wgpu::BufferUsages::VERTEX),
                help.len() as u32,
            )
        });
        let selected: Vec<(wgpu::RenderPipeline, &Draw)> = editor
            .selected
            .map(|s| {
                draws
                    .iter()
                    .filter(|d| view.scene.is_ancestor(s, d.node))
                    .map(|d| (self.pipe(Pipe::Mask, Cull::None), d))
                    .collect()
            })
            .unwrap_or_default();

        if self.targets.as_ref().is_none_or(|t| t[0].size() != size) {
            self.targets = Some(
                [
                    image_2d(&gpu, size, 1, SAMPLES, WORK_FORMAT, false, "scene samples"),
                    image_2d(&gpu, size, 1, SAMPLES, DEPTH, false, "scene depth"),
                    image_2d(&gpu, size, 1, 1, DEPTH, true, "plain depth"),
                ]
                .map(GpuImage::new),
            );
        }
        let out = gpu.target(size.0, size.1, "scene");
        let mut e =
            gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("scene") });
        let draw = |r: &mut wgpu::RenderPass, (pipe, d): &(wgpu::RenderPipeline, &Draw)| {
            let p = &self.meshes[&d.model].prims[d.prim];
            r.set_pipeline(pipe);
            r.set_bind_group(2, &ready[d.material].group, &[]);
            r.set_bind_group(3, p.morphs.as_ref().unwrap_or(&self.no_morphs), &[]);
            r.set_vertex_buffer(0, p.vertices.slice(..));
            r.set_index_buffer(p.indices.slice(..), wgpu::IndexFormat::Uint32);
            r.draw_indexed(0..p.count, 0, d.object..d.object + 1);
        };
        for i in 0..maps.len() {
            let v = self.shadow_maps.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: i as u32,
                array_layer_count: Some(1),
                ..Default::default()
            });
            let mut r = e.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &v,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            r.set_bind_group(0, &frame_group, &[]);
            r.set_bind_group(1, &pass_group, &[(i * step) as u32]);
            for s in &shadow_steps {
                draw(&mut r, s);
            }
        }
        let Some([color, depth, plain_depth]) = &self.targets else { return out };
        {
            let mut r = e.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("plain depth"),
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &plain_depth.view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            r.set_bind_group(0, &frame_group, &[]);
            r.set_bind_group(1, &pass_group, &[(maps.len() * step) as u32]);
            for s in &depth_steps {
                draw(&mut r, s);
            }
        }
        let soft = self.occlusion.draw(&gpu, &mut e, plain_depth, pass_vp.inverse(), eye, tan);
        let world_group = {
            let smp = &world_sampler;
            use wgpu::BindingResource as R;
            bind(
                &gpu,
                &self.world_layout,
                &[
                    (0, R::TextureView(&world_views[0])),
                    (1, R::TextureView(&world_views[1])),
                    (2, R::TextureView(&world_views[2])),
                    (3, R::Sampler(smp)),
                    (4, R::TextureView(&self.env.brdf.view)),
                    (5, R::Sampler(gpu.linear_sampler())),
                    (6, R::TextureView(&shadow_view)),
                    (7, R::Sampler(&self.shadow_sampler)),
                    (9, R::TextureView(&soft)),
                ],
            )
        };
        {
            let clear = env.background.filter(|_| !env.visible).map_or(wgpu::Color::TRANSPARENT, |b| {
                let c = rgb(b).as_dvec3();
                wgpu::Color { r: c.x, g: c.y, b: c.z, a: 1.0 }
            });
            let mut r = e.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color.view,
                    resolve_target: Some(&out.view),
                    depth_slice: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Discard },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth.view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            r.set_bind_group(0, &frame_group, &[]);
            r.set_bind_group(1, &world_group, &[]);
            r.set_bind_group(3, &self.no_morphs, &[]);
            if let Some((p, g)) = &backdrop {
                r.set_pipeline(p);
                r.set_bind_group(2, g, &[]);
                r.draw(0..3, 0..1);
            }
            if let Some(p) = &sky {
                r.set_pipeline(p);
                r.set_bind_group(2, &plain, &[]);
                r.draw(0..3, 0..1);
            }
            for s in &steps[..solids] {
                draw(&mut r, s);
            }
            if let Some(p) = &grid {
                r.set_pipeline(p);
                r.set_bind_group(2, &plain, &[]);
                r.draw(0..6, 0..1);
            }
            for s in &steps[solids..] {
                draw(&mut r, s);
            }
            if let Some((p, b, n)) = &help {
                r.set_pipeline(p);
                r.set_bind_group(2, &plain, &[]);
                r.set_vertex_buffer(0, b.slice(..));
                r.draw(0..6, 0..*n);
            }
        }
        if !selected.is_empty() {
            let mask = gpu.texture(size.0, size.1, wgpu::TextureFormat::R8Unorm, 1, "selection");
            let color = |view, load| wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
            };
            {
                let mut r = e.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("selection"),
                    color_attachments: &[Some(color(
                        &mask.view,
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    ))],
                    ..Default::default()
                });
                r.set_bind_group(0, &frame_group, &[]);
                r.set_bind_group(1, &pass_group, &[(maps.len() * step) as u32]);
                for s in &selected {
                    draw(&mut r, s);
                }
            }
            let g = self.material_group(
                [&mask, &self.white.clone(), &self.flat.clone(), &self.white.clone(), &self.white.clone()],
                [[wgpu::AddressMode::ClampToEdge; 2]; 5],
            );
            let p = self.pipe(Pipe::Outline, Cull::None);
            let mut r = e.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("outline"),
                color_attachments: &[Some(color(&out.view, wgpu::LoadOp::Load))],
                ..Default::default()
            });
            r.set_pipeline(&p);
            r.set_bind_group(0, &frame_group, &[]);
            r.set_bind_group(1, &world_group, &[]);
            r.set_bind_group(2, &g, &[]);
            r.set_bind_group(3, &self.no_morphs, &[]);
            r.draw(0..3, 0..1);
        }
        gpu.queue.submit([e.finish()]);
        self.textures.trim(self.frame, KEEP);
        self.meshes.retain(|_, m| m.used + KEEP >= self.frame);
        out
    }
}
