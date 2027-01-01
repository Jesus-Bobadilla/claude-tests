//! Small pictures of materials, shapes, models and templates, drawn with the same engine as the scenes.
use super::looks::{self, Ambient, Look};
use crate::app::App;
use egui::{ColorImage, TextureHandle, TextureId, TextureOptions};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};
use ve_core::*;
use ve_gpu::{GpuImage, PaintedMaps};
use ve_scene3d::{SceneAssets, SceneView};

/// Folder of the pictures made by the program.
pub fn cache(config: &Path) -> PathBuf {
    config.join("recursos")
}

struct Nothing;
impl SceneAssets for Nothing {
    fn painted(&mut self, _: TextureId_) -> Option<PaintedMaps> {
        None
    }
    fn video(&mut self, _: MediaId, _: Time) -> Option<GpuImage> {
        None
    }
}
type TextureId_ = ve_core::TextureId;

/// The engines give colours that are not multiplied by their transparency, as files want. The window wants them multiplied.
#[derive(Default)]
pub struct Blend {
    pipe: Option<wgpu::RenderPipeline>,
}
impl Blend {
    /// Copy of a picture that the window can draw over anything.
    pub fn apply(&mut self, gpu: &ve_gpu::Gpu, img: &GpuImage) -> GpuImage {
        const CODE: &str = "@fragment fn multiply(i: VsOut) -> @location(0) vec4f { let c = textureSampleLevel(tex, smp, i.uv, 0.); return vec4f(c.rgb * c.a, c.a); }";
        let pipe = self.pipe.get_or_insert_with(|| {
            gpu.fullscreen_pipeline("premultiply", CODE, "multiply", wgpu::TextureFormat::Rgba8Unorm, None)
        });
        let dst = gpu.texture(img.width(), img.height(), wgpu::TextureFormat::Rgba8Unorm, 1, "premultiplied");
        let mut e = gpu.device.create_command_encoder(&Default::default());
        gpu.fullscreen(&mut e, pipe, &img.view, &dst.view, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT));
        gpu.queue.submit([e.finish()]);
        dst
    }
}

/// Pictures already drawn. They are made one in each frame of the window, so that it never stops.
#[derive(Default)]
pub struct Shots {
    list: HashMap<String, TextureId>,
    busy: bool,
    missing: bool,
    blend: Blend,
}
impl Shots {
    /// Call at the beginning of a frame.
    pub fn begin(&mut self) {
        self.busy = false;
        self.missing = false;
    }
    /// Whether a picture is already drawn.
    pub fn has(&self, key: &str) -> bool {
        self.list.contains_key(key)
    }
    /// Picture of a scene through its camera, in pixels. `None` while it is not ready.
    pub fn get(
        &mut self,
        app: &mut App,
        ctx: &egui::Context,
        key: &str,
        size: (u32, u32),
        make: impl FnOnce() -> Option<(Project, Scene3D, Time)>,
    ) -> Option<TextureId> {
        if let Some(t) = self.list.get(key) {
            return Some(*t);
        }
        let rs = app.render_state.clone()?;
        if self.busy {
            if !self.missing {
                self.missing = true;
                ctx.request_repaint();
            }
            return None;
        }
        let (p, sc, t) = make()?;
        self.busy = true;
        let img = app.engine.models().render(&SceneView::new(&p, &sc, t, size), &mut Nothing);
        let gpu = app.engine.gpu();
        let img = self.blend.apply(gpu, &gpu.encode_srgb(&img));
        let id = rs.renderer.write().register_native_texture(&rs.device, &img.view, wgpu::FilterMode::Linear);
        self.list.insert(key.to_owned(), id);
        ctx.request_repaint();
        Some(id)
    }
}

/// A scene with one thing in the middle and a camera that sees it all.
fn studio(mut n: Node, size: glam::Vec3) -> Scene3D {
    let mut sc = Scene3D::new("");
    n.parent = None;
    sc.add(n);
    let r = (size.length() * 0.5).max(1e-3);
    let dir = glam::Vec3::new(0.35, 0.32, 1.0).normalize();
    if let Some(c) = sc.camera.and_then(|c| sc.node_mut(c)) {
        c.position = (dir * r / 15f32.to_radians().sin()).into();
        c.rotation = looks::look_along(-dir).into();
        c.kind = NodeKind::Camera(Camera { fov: 30.0.into(), near: r * 0.1, far: r * 40.0, look_at: None });
    }
    sc
}
/// Scene with a ball of a material.
pub fn ball(m: Material, pictures: &Path, look: Look) -> Option<(Project, Scene3D, Time)> {
    let mut p = Project::default();
    let mut m = m;
    if let Some(name) = look.picture() {
        let path = pictures.join(name);
        if !path.exists() {
            return None;
        }
        let id = MediaId::new();
        p.media.push(MediaItem {
            id,
            name: name.into(),
            path,
            kind: MediaKind::Image,
            info: MediaInfo::default(),
            proxy: None,
        });
        m = look.material(Some(id));
    }
    Some((
        p,
        studio(Node::new("", NodeKind::Shape { shape: Shape::Sphere, material: m }), glam::Vec3::splat(0.6)),
        Time::ZERO,
    ))
}
/// Scene with a shape as it is added.
pub fn thing(n: Node) -> (Project, Scene3D, Time) {
    let mut n = n;
    n.position = glam::Vec3::ZERO.into();
    n.scale = glam::Vec3::ONE.into();
    let size = match &n.kind {
        NodeKind::Shape { shape: Shape::Text { .. }, .. } => glam::Vec3::new(2.3, 0.9, 0.2),
        NodeKind::Shape { shape: Shape::Screen, .. } => glam::Vec3::new(1.5, 0.8, 0.0),
        _ => glam::Vec3::splat(0.76),
    };
    (Project::default(), studio(n, size), Time::ZERO)
}
/// Scene with a model, whose box must be known.
pub fn model(m: &MediaItem, b: ve_scene3d::Aabb) -> (Project, Scene3D, Time) {
    let mut p = Project::default();
    p.media.push(m.clone());
    let mut n = Node::new(
        "",
        NodeKind::Model(ModelNode { media: m.id, animation: None, materials: Default::default() }),
    );
    if !b.is_empty() {
        n.position = (-b.center()).into();
    }
    (
        p,
        studio(n.rotated(glam::Vec3::ZERO), if b.is_empty() { glam::Vec3::ONE } else { b.size() * 0.86 }),
        Time::ZERO,
    )
}

/// Makes, in the background and only once in each computer, the pictures the looks and the skies need.
#[derive(Default)]
pub struct Workshop {
    started: bool,
    skies: Arc<Mutex<HashMap<&'static str, ColorImage>>>,
    textures: HashMap<&'static str, TextureHandle>,
}
impl Workshop {
    /// Starts working the first time.
    pub fn start(&mut self, config: &Path, ctx: &egui::Context) {
        if std::mem::replace(&mut self.started, true) {
            return;
        }
        let (dir, ctx, skies) = (cache(config), ctx.clone(), self.skies.clone());
        let work = move || {
            for n in Look::ALL.iter().filter_map(|l| l.picture()) {
                if let Err(e) = looks::write_picture(&dir, n) {
                    log::warn!("{n}: {e:#}");
                }
                ctx.request_repaint();
            }
            for a in Ambient::ALL {
                let Some(n) = a.file() else { continue };
                skies.lock().insert(n, small(a));
                ctx.request_repaint();
                if let Err(e) = looks::write_picture(&dir, n) {
                    log::warn!("{n}: {e:#}");
                }
            }
        };
        if let Err(e) = std::thread::Builder::new().name("cielos".into()).spawn(work) {
            log::error!("{e}");
        }
    }
    /// Small picture of a sky.
    pub fn sky(&mut self, ctx: &egui::Context, a: Ambient) -> Option<TextureId> {
        let n = a.file()?;
        if let Some(t) = self.textures.get(n) {
            return Some(t.id());
        }
        let img = self.skies.lock().remove(n)?;
        let t = ctx.load_texture(n, img, TextureOptions::LINEAR);
        let id = t.id();
        self.textures.insert(n, t);
        Some(id)
    }
}
/// The part of the sky around its sun and the horizon, as a photo would show it.
fn small(a: Ambient) -> ColorImage {
    let img = looks::sky(a, 512, 256);
    let (w, h) = (176, 96);
    // Brightest column: where the sun is.
    let sun = img.enumerate_pixels().max_by(|a, b| a.2.0[0].total_cmp(&b.2.0[0])).map_or(256, |p| p.0);
    let gain = match a {
        Ambient::Night => 5.0,
        _ => 1.0,
    };
    let px = (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let p = img
                .get_pixel(
                    (sun + 512 + x - w * 2 / 3) % 512,
                    (y + if a == Ambient::Sunset { 42 } else { 18 }).min(255),
                )
                .0
                .map(|v| {
                    let v = v * gain;
                    (ve_gpu::linear_to_srgb(v / (1.0 + v * 0.35)) * 255.0).clamp(0.0, 255.0) as u8
                });
            egui::Color32::from_rgb(p[0], p[1], p[2])
        })
        .collect();
    ColorImage::new([w as usize, h as usize], px)
}
