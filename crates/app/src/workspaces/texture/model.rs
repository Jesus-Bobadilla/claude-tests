//! The object being painted: its mesh ready for the brush, the small studio where it is shown and its camera.
//!
//! The object is shown alone, not in its scene, so that nothing is in front of it: without turning, centred, and always two
//! units long in its largest side, which makes brushes and cameras work the same with a ring and with a house.
use super::Target;
use crate::{app::App, i18n::t, theme};
use egui::{Pos2, Rect};
use glam::{Mat4, Vec2, Vec3};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{Receiver, channel},
    },
};
use ve_core::*;
use ve_engine::PaintDoc;
use ve_gpu::{GpuImage, PaintedMaps};
use ve_paint::{HitPoint, MeshIndex};
use ve_scene3d::{OrbitCamera, SceneAssets, SceneView, ViewCamera};

/// What the mesh depends on.
#[derive(Clone, PartialEq, Debug)]
pub struct Key {
    target: Target,
    shape: Option<Shape>,
    path: Option<PathBuf>,
    uv_scale: f32,
    size: u32,
    scale: Vec3,
}

/// Another part of the same object, which can be in front of the one being painted.
struct Other {
    material: usize,
    min: Vec3,
    max: Vec3,
    tris: Vec<[Vec3; 3]>,
}

/// The object ready to be painted.
pub struct Ready {
    pub mesh: Arc<MeshIndex>,
    /// Edges in UV, the longest first when there are too many to draw.
    pub lines: Vec<[Vec2; 2]>,
    others: Vec<Other>,
    /// From the centre to the farthest corner.
    pub reach: f32,
    /// The object alone.
    stage: Scene3D,
}
enum Step {
    File(Receiver<Result<(), String>>),
    Mesh(Receiver<Result<(MeshIndex, Vec<[Vec2; 2]>, Vec<Other>), String>>, Box<Scene3D>, f32),
    Ready(Box<Ready>),
    Failed(String),
}
/// The object of a target in some moment of its preparation.
pub struct Model {
    key: Key,
    step: Step,
}

/// What a ray finds.
#[derive(Clone, Copy, Debug)]
pub enum Found {
    /// The surface that can be painted.
    Here(HitPoint),
    /// Another material of the object.
    Other(usize),
    Nothing,
}

/// Material of a part, as it is in the project or in its file.
pub fn material(app: &mut App, tg: &Target) -> Option<Material> {
    let p = app.editor.snapshot();
    match &p.scene(tg.scene)?.node(tg.node)?.kind {
        NodeKind::Shape { material, .. } => (tg.material == 0).then(|| material.clone()),
        NodeKind::Model(m) => m.materials.get(&tg.material).cloned().or_else(|| {
            app.engine.models().model_info(&p.media(m.media)?.path).ok()?.materials.get(tg.material).cloned()
        }),
        _ => None,
    }
}

fn key(p: &Project, tg: &Target, size: u32, uv_scale: f32) -> Option<Key> {
    let s = p.scene(tg.scene)?;
    let n = s.node(tg.node)?;
    let (shape, path) = match &n.kind {
        NodeKind::Shape { shape, .. } => (Some(shape.clone()), None),
        NodeKind::Model(m) => (None, Some(p.media(m.media)?.path.clone())),
        _ => return None,
    };
    // The size does not matter, only the proportions.
    let v = s.world_matrix(n.id, Time::ZERO).to_scale_rotation_translation().0.abs();
    let v = if v.is_finite() && v.max_element() > 1e-6 {
        (v / v.max_element()).max(Vec3::splat(1e-3))
    } else {
        Vec3::ONE
    };
    Some(Key { target: *tg, shape, path, uv_scale, size, scale: v })
}

/// The object alone, before knowing its size.
fn stage(p: &Project, k: &Key) -> Option<Scene3D> {
    let mut n = p.scene(k.target.scene)?.node(k.target.node)?.clone();
    (n.parent, n.visible, n.position, n.rotation, n.scale) =
        (None, true, Vec3::ZERO.into(), Vec3::ZERO.into(), k.scale.into());
    if let NodeKind::Model(m) = &mut n.kind {
        m.animation = None;
    }
    // Nothing of itself in front of the light: what is painted must be seen.
    let sun = Node::new(
        "",
        NodeKind::Light(Light { intensity: 0.85.into(), shadows: false, ..Default::default() }),
    );
    Some(Scene3D {
        id: SceneId(0),
        name: String::new(),
        duration: Time::ZERO,
        nodes: vec![n, sun],
        camera: None,
        environment: Environment {
            background: Some([0.095, 0.105, 0.13]),
            intensity: 1.5.into(),
            ..Default::default()
        },
    })
}

impl Model {
    /// Starts getting the object ready.
    pub fn new(app: &mut App, ctx: &egui::Context, k: Key) -> Self {
        let step = match &k.path {
            // A large file takes its time to be read.
            Some(path) => {
                let (tx, rx) = channel();
                let (models, path, ctx) = (app.engine.models().models(), path.clone(), ctx.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(models.load(&path).map(|_| ()).map_err(|e| format!("{e:#}")));
                    ctx.request_repaint();
                });
                Step::File(rx)
            }
            None => build(app, ctx, &k),
        };
        Self { key: k, step }
    }
    /// Goes on with what arrived.
    pub fn poll(&mut self, app: &mut App, ctx: &egui::Context) {
        match &mut self.step {
            Step::File(rx) => match rx.try_recv() {
                Ok(Ok(())) => self.step = build(app, ctx, &self.key),
                Ok(Err(e)) => self.step = Step::Failed(e),
                Err(_) => {}
            },
            Step::Mesh(rx, stage, reach) => match rx.try_recv() {
                Ok(Ok((mesh, lines, others))) => {
                    self.step = Step::Ready(Box::new(Ready {
                        mesh: Arc::new(mesh),
                        lines,
                        others,
                        reach: *reach,
                        stage: (**stage).clone(),
                    }))
                }
                Ok(Err(e)) => self.step = Step::Failed(e),
                Err(_) => {}
            },
            _ => {}
        }
    }
    pub fn ready(&self) -> Option<&Ready> {
        if let Step::Ready(r) = &self.step { Some(r) } else { None }
    }
    pub fn error(&self) -> Option<&str> {
        if let Step::Failed(e) = &self.step { Some(e) } else { None }
    }
}

/// Number of materials of the object.
pub fn parts(app: &mut App, p: &Project, n: &Node) -> usize {
    match &n.kind {
        NodeKind::Model(m) => p
            .media(m.media)
            .and_then(|m| app.engine.models().model_info(&m.path).ok())
            .map_or(0, |i| i.materials.len()),
        NodeKind::Shape { .. } => 1,
        _ => 0,
    }
}

fn build(app: &mut App, ctx: &egui::Context, k: &Key) -> Step {
    let fail = || Step::Failed(t("texture.no_mesh").into());
    let p = app.editor.snapshot();
    let Some(mut stage) = stage(&p, k) else { return fail() };
    let node = stage.nodes[0].id;
    let n = parts(app, &p, &stage.nodes[0]);
    let mut all: Vec<(usize, Arc<ve_scene3d::PaintMesh>)> =
        (0..n).filter_map(|m| Some((m, app.engine.models().paint_mesh(&p, &stage, node, m)?))).collect();
    let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for q in all.iter().flat_map(|a| &a.1.positions) {
        (lo, hi) = (lo.min(*q), hi.max(*q));
    }
    let Some(at) = all.iter().position(|a| a.0 == k.target.material) else { return fail() };
    let mine = all.remove(at).1;
    let size = ((hi - lo) * k.scale).max_element();
    if !(size.is_finite() && size > 1e-9) {
        return fail();
    }
    let s = k.scale * (2.0 / size);
    let mut c = (lo + hi) * 0.5;
    // The mirror of the brush is the plane x = 0. Most models are made around it; the others get it in their middle.
    if c.x.abs() < (hi.x - lo.x) * 0.04 {
        c.x = 0.0;
    }
    (stage.nodes[0].scale, stage.nodes[0].position) = (s.into(), (-c * s).into());
    let reach = ((hi - lo) * 0.5 * s).length();
    let place = move |q: &Vec3| (*q - c) * s;
    let (size, uv) = (k.size, k.uv_scale);
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let pos: Vec<Vec3> = mine.positions.iter().map(place).collect();
        let nor: Vec<Vec3> = mine.normals.iter().map(|n| (*n / s).normalize_or_zero()).collect();
        let uvs: Vec<Vec2> = mine.uvs.iter().map(|u| *u * uv).collect();
        let r =
            MeshIndex::new(size, &pos, &nor, &uvs, &mine.indices).map_err(|e| e.to_string()).map(|mesh| {
                let mut lines = mesh.uv_lines();
                const MOST: usize = 30_000;
                if lines.len() > MOST {
                    lines.sort_by(|a, b| b[0].distance_squared(b[1]).total_cmp(&a[0].distance_squared(a[1])));
                    lines.truncate(MOST);
                }
                let others = all
                    .iter()
                    .map(|(material, m)| {
                        let v: Vec<Vec3> = m.positions.iter().map(place).collect();
                        let (min, max) = v
                            .iter()
                            .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(a, b), p| (a.min(*p), b.max(*p)));
                        Other {
                            material: *material,
                            min,
                            max,
                            tris: m
                                .indices
                                .as_chunks::<3>()
                                .0
                                .iter()
                                .map(|i| [v[i[0] as usize], v[i[1] as usize], v[i[2] as usize]])
                                .collect(),
                        }
                    })
                    .collect();
                (mesh, lines, others)
            });
        let _ = tx.send(r);
        ctx.request_repaint();
    });
    Step::Mesh(rx, Box::new(stage), reach)
}

fn hit_box(o: Vec3, inv: Vec3, lo: Vec3, hi: Vec3) -> Option<f32> {
    let (a, b) = ((lo - o) * inv, (hi - o) * inv);
    let (near, far) = (a.min(b).max_element().max(0.0), a.max(b).min_element());
    (near <= far).then_some(near)
}
fn hit_triangle(o: Vec3, d: Vec3, [a, b, c]: &[Vec3; 3]) -> Option<f32> {
    let (e1, e2) = (*b - *a, *c - *a);
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det == 0.0 {
        return None;
    }
    let s = o - *a;
    let (u, q) = (s.dot(p) / det, s.cross(e1));
    let v = d.dot(q) / det;
    let t = e2.dot(q) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 0.0).then_some(t)
}

impl Ready {
    /// First thing that a ray meets.
    pub fn look(&self, (o, d): (Vec3, Vec3)) -> Found {
        let mine = self.mesh.raycast(o, d);
        let (mut best, mut out) = (
            mine.map_or(f32::INFINITY, |h| h.position.distance(o)),
            mine.map_or(Found::Nothing, Found::Here),
        );
        // Parts that touch the one being painted must not win because of the rounding.
        let margin = 1e-3;
        for x in &self.others {
            if hit_box(o, d.recip(), x.min, x.max).is_none_or(|t| t > best) {
                continue;
            }
            for t in x.tris.iter().filter_map(|t| hit_triangle(o, d, t)) {
                if t + margin < best {
                    best = t;
                    out = Found::Other(x.material);
                }
            }
        }
        out
    }
}

/// Camera and the place of the screen where it shows.
#[derive(Clone, Copy)]
pub struct Lens {
    cam: Mat4,
    back: Mat4,
    tan: f32,
    rect: Rect,
}
impl Lens {
    pub fn new(c: &ViewCamera, rect: Rect) -> Self {
        Self {
            cam: c.cam_to_world,
            back: c.cam_to_world.inverse(),
            tan: (c.fov.to_radians() * 0.5).tan(),
            rect,
        }
    }
    /// What is seen at a point of the screen.
    pub fn ray(&self, p: Pos2) -> (Vec3, Vec3) {
        let (c, h) = (p - self.rect.center(), self.rect.height().max(1.0) * 0.5);
        (
            self.cam.w_axis.truncate(),
            self.cam.transform_vector3(Vec3::new(c.x / h * self.tan, -c.y / h * self.tan, -1.0)).normalize(),
        )
    }
    /// Where a point is seen.
    pub fn place(&self, p: Vec3) -> Option<Pos2> {
        let v = self.back.transform_point3(p);
        let h = self.rect.height().max(1.0) * 0.5;
        (v.z < -1e-5).then(|| self.rect.center() + egui::vec2(v.x, -v.y) / (-v.z * self.tan) * h)
    }
    /// Points of the screen that one unit takes at a place.
    pub fn zoom(&self, p: Vec3) -> f32 {
        self.rect.height() * 0.5 / (self.tan * p.distance(self.cam.w_axis.truncate()).max(1e-5))
    }
}

/// Painted maps taken before drawing, because both things live in the engine.
struct Maps(HashMap<TextureId, PaintedMaps>);
impl SceneAssets for Maps {
    fn painted(&mut self, id: TextureId) -> Option<PaintedMaps> {
        self.0.get(&id).cloned()
    }
    fn video(&mut self, _: MediaId, _: Time) -> Option<GpuImage> {
        None
    }
}

/// What a picture of the object depends on.
#[derive(Clone, PartialEq)]
pub struct Shot {
    kind: NodeKind,
    paint: Vec<u64>,
    size: (u32, u32),
    orbit: OrbitCamera,
}
/// Last picture of the object.
#[derive(Default)]
pub struct Picture {
    shot: Option<Shot>,
    image: Option<GpuImage>,
}

fn painted(k: &NodeKind) -> Vec<TextureId> {
    match k {
        NodeKind::Shape { material, .. } => material.painted.into_iter().collect(),
        NodeKind::Model(m) => m.materials.values().filter_map(|m| m.painted).collect(),
        _ => vec![],
    }
}

/// Draws the object if something changed. `hold` keeps the last picture, whatever happened. Returns whether it was drawn.
pub fn draw(
    app: &mut App,
    r: &Ready,
    pic: &mut Picture,
    orbit: &OrbitCamera,
    size: (u32, u32),
    hold: bool,
) -> bool {
    if hold && pic.image.is_some() {
        return false;
    }
    let p = app.editor.snapshot();
    let mut stage = r.stage.clone();
    // The material in the project may have changed since the mesh was made.
    let now = p.scenes.iter().flat_map(|s| &s.nodes).find(|n| n.id == stage.nodes[0].id);
    if let Some(n) = now {
        stage.nodes[0].kind = n.kind.clone();
    }
    if let NodeKind::Model(m) = &mut stage.nodes[0].kind {
        m.animation = None;
    }
    let ids = painted(&stage.nodes[0].kind);
    let paint = ids.iter().map(|i| app.engine.paint(*i).map_or(0, |d| d.revision())).collect();
    let shot = Shot { kind: stage.nodes[0].kind.clone(), paint, size, orbit: *orbit };
    if pic.shot.as_ref() == Some(&shot) {
        return false;
    }
    let gpu = app.engine.gpu().clone();
    let mut maps = Maps(ids.iter().filter_map(|i| Some((*i, app.engine.paint(*i)?.maps(&gpu)))).collect());
    // The light comes with the camera, a little from the left and above: the side that is seen is always lit.
    stage.nodes[1].rotation =
        Vec3::new((-orbit.pitch - 32.0).clamp(-88.0, 88.0), orbit.yaw - 30.0, 0.0).into();
    let view = SceneView { camera: Some(orbit.to_view()), ..SceneView::new(&p, &stage, Time::ZERO, size) };
    let img = app.engine.models().render(&view, &mut maps);
    pic.image = Some(gpu.encode_srgb(&img));
    pic.shot = Some(shot);
    true
}
impl Picture {
    pub fn image(&self) -> Option<&GpuImage> {
        self.image.as_ref()
    }
}

/// Camera for a new object: everything fits, from the front and a little to the side.
pub fn start_camera() -> OrbitCamera {
    OrbitCamera { target: Vec3::ZERO, distance: 5.5, yaw: 28.0, pitch: 16.0, fov: 35.0 }
}
/// Distance from which a ball of this radius fits in a view.
pub fn fit(c: &mut OrbitCamera, reach: f32) {
    c.distance = reach / (c.fov.to_radians() * 0.5).sin();
}

/// Makes sure that the object of the target is ready or on its way.
pub fn keep(app: &mut App, ctx: &egui::Context, now: Option<Model>, tg: &Target) -> Option<Model> {
    let p = app.editor.snapshot();
    let m = match &p.scene(tg.scene)?.node(tg.node)?.kind {
        NodeKind::Shape { material, .. } => Some(material),
        NodeKind::Model(m) => m.materials.get(&tg.material),
        _ => None,
    };
    // Without a texture any size serves to look at it.
    let size = m
        .and_then(|m| p.texture(m.painted?))
        .map_or(now.as_ref().filter(|n| n.key.target == *tg).map_or(1024, |n| n.key.size), |x| x.size);
    let k = key(&p, tg, size, m.map_or(1.0, |m| m.uv_scale))?;
    let mut x = match now {
        Some(x) if x.key == k => x,
        _ => Model::new(app, ctx, k),
    };
    x.poll(app, ctx);
    Some(x)
}

/// New texture that starts as the material is now. Runs in a thread.
pub struct Recipe {
    pub size: u32,
    pub look: Material,
    /// File of the model, for the pictures inside.
    pub model: Option<PathBuf>,
    /// Files of the pictures of the project that the material uses, in the order of `refs`.
    pub files: [Option<PathBuf>; 3],
    pub cache: ve_scene3d::ModelCache,
    /// Name of the layer with what there was.
    pub original: String,
    /// Name of the layer to paint on.
    pub layer: String,
}
impl Recipe {
    /// Colour, roughness with metal, and light.
    pub fn refs(m: &Material) -> [&Option<TextureRef>; 3] {
        [&m.base_texture, &m.metal_rough_texture, &m.emissive_texture]
    }
    /// Makes the document.
    pub fn cook(self) -> anyhow::Result<PaintDoc> {
        use image::RgbaImage;
        use ve_paint::{Channel, LayerKind, PaintMaterial};
        let m = &self.look;
        let at = Time::ZERO;
        let mut d = PaintDoc::new(self.size);
        let empty = d.active_layer();
        let (c, e, k) = (m.base_color.at(at), m.emissive.at(at), m.emissive_strength.at(at));
        let (rough, metal) = (m.roughness.at(at).clamp(0.0, 1.0), m.metallic.at(at).clamp(0.0, 1.0));
        // The light of the material stays in the material: here only what is painted shines.
        let glow = if k > 0.0 { e } else { [0.0; 3] };
        d.set_background(PaintMaterial {
            color: Some(c),
            roughness: Some(rough),
            metallic: Some(metal),
            height: Some(0.5),
            emission: Some(glow),
        })?;
        let pixels = |i: usize| -> anyhow::Result<Option<RgbaImage>> {
            Ok(match (Self::refs(m)[i], &self.model, &self.files[i]) {
                (Some(TextureRef::Embedded(n)), Some(f), _) => Some(self.cache.texture(f, *n)?),
                (Some(TextureRef::Image(_)), _, Some(f)) => Some(image::open(f)?.to_rgba8()),
                _ => None,
            })
        };
        let mut made = vec![];
        let times = |p: u8, k: f32| {
            (ve_gpu::linear_to_srgb(ve_gpu::srgb_to_linear(p as f32 / 255.0) * ve_gpu::srgb_to_linear(k))
                * 255.0)
                .round() as u8
        };
        // A picture that cannot be read is no reason to refuse to paint.
        let get = |i: usize| {
            pixels(i)
                .unwrap_or_else(|e| {
                    log::warn!("{e:#}");
                    None
                })
                .filter(|p| p.width() > 0 && p.height() > 0)
        };
        let mut add = |d: &mut PaintDoc, img: RgbaImage, ch: Channel| -> anyhow::Result<()> {
            let id = d.add_image_layer(&self.original, img, ch);
            d.set_placement(
                id,
                ve_paint::Placement { center: Vec2::splat(0.5), size: Vec2::ONE, rotation: 0.0 },
            )?;
            made.push(id);
            Ok(())
        };
        if let Some(mut p) = get(0) {
            if c[..3] != [1.0; 3] {
                for q in p.pixels_mut() {
                    for i in 0..3 {
                        q.0[i] = times(q.0[i], c[i]);
                    }
                }
            }
            add(&mut d, p, Channel::Color)?;
        }
        if let Some(p) = get(1) {
            let grey = |i: usize, k: f32| {
                RgbaImage::from_fn(p.width(), p.height(), |x, y| {
                    let v = (p.get_pixel(x, y).0[i] as f32 * k).round() as u8;
                    image::Rgba([v, v, v, 255])
                })
            };
            add(&mut d, grey(1, rough), Channel::Roughness)?;
            add(&mut d, grey(2, metal), Channel::Metallic)?;
        }
        if let Some(mut p) = get(2) {
            for q in p.pixels_mut() {
                for i in 0..3 {
                    q.0[i] = times(q.0[i], glow[i]);
                }
                q.0[3] = 255;
            }
            add(&mut d, p, Channel::Emission)?;
        }
        if let Some((first, rest)) = made.split_first() {
            // Only one layer: nobody wants to see how it is made inside.
            for id in rest.iter().rev() {
                d.merge_down(*id)?;
            }
            d.rasterize_layer(*first)?;
        }
        if let Some(l) = empty {
            d.remove_layer(l)?;
        }
        d.add_layer(&self.layer, LayerKind::Paint);
        Ok(d)
    }
}

/// Words under the progress ring.
pub fn waiting(p: &egui::Painter, r: Rect, ctx: &egui::Context, text: &str) {
    let c = r.center();
    let a = ctx.input(|i| i.time) as f32 * 4.5;
    let pts = (0..=24).map(|i| c + egui::Vec2::angled(a + i as f32 * 0.19) * 17.0).collect();
    p.circle_stroke(c, 17.0, egui::Stroke::new(3.0, theme::RAISED_2));
    p.add(egui::Shape::line(pts, egui::Stroke::new(3.0, theme::ACCENT)));
    p.text(
        c + egui::vec2(0.0, 40.0),
        egui::Align2::CENTER_CENTER,
        text,
        theme::medium(13.5),
        theme::TEXT_DIM,
    );
    ctx.request_repaint_after_secs(0.05);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rays_and_places_of_the_screen_agree() {
        let r = Rect::from_min_size(egui::pos2(40.0, 60.0), egui::vec2(800.0, 500.0));
        let l = Lens::new(&start_camera().to_view(), r);
        for p in [r.center(), r.min, egui::pos2(300.0, 410.0)] {
            let (o, d) = l.ray(p);
            assert!(l.place(o + d * 3.0).unwrap().distance(p) < 0.05);
            assert!(l.place(o - d).is_none());
        }
        // One unit at the centre takes what `zoom` says.
        let (a, b) = (l.place(Vec3::ZERO).unwrap(), l.place(l.cam.x_axis.truncate()).unwrap());
        assert!((a.distance(b) - l.zoom(Vec3::ZERO)).abs() < 0.5);
    }
    #[test]
    fn what_is_in_front_hides_what_is_painted() {
        let v = [
            Vec3::new(-1.0, -1.0, 0.0),
            Vec3::new(1.0, -1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(-1.0, 1.0, 0.0),
        ];
        let uv = [Vec2::new(0.0, 1.0), Vec2::ONE, Vec2::new(1.0, 0.0), Vec2::ZERO];
        let mesh = MeshIndex::new(256, &v, &[], &uv, &[0, 1, 2, 0, 2, 3]).unwrap();
        let near = Other {
            material: 3,
            min: Vec3::new(0.0, -1.0, 0.5),
            max: Vec3::new(1.0, 1.0, 0.5),
            tris: vec![[Vec3::new(0.0, -1.0, 0.5), Vec3::new(1.0, -1.0, 0.5), Vec3::new(1.0, 1.0, 0.5)]],
        };
        let r = Ready {
            mesh: Arc::new(mesh),
            lines: vec![],
            others: vec![near],
            reach: 1.0,
            stage: Scene3D::new("x"),
        };
        let ray = |x: f32, y: f32| r.look((Vec3::new(x, y, 3.0), Vec3::NEG_Z));
        assert!(matches!(ray(-0.5, 0.0), Found::Here(h) if (h.uv - Vec2::new(0.25, 0.5)).length() < 1e-4));
        assert!(matches!(ray(0.8, -0.5), Found::Other(3)));
        assert!(matches!(ray(1.5, 0.0), Found::Nothing));
        assert!(matches!(r.look((Vec3::new(0.8, -0.5, -3.0), Vec3::Z)), Found::Here(_)));
    }
    #[test]
    fn a_new_texture_starts_as_the_material_was() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.png");
        image::RgbaImage::from_fn(8, 8, |x, _| {
            if x < 4 { image::Rgba([200, 30, 40, 255]) } else { image::Rgba([20, 60, 220, 255]) }
        })
        .save(&f)
        .unwrap();
        let look = Material {
            roughness: 0.8.into(),
            metallic: 0.3.into(),
            base_color: [1.0; 4].into(),
            base_texture: Some(TextureRef::Image(MediaId(1))),
            ..Default::default()
        };
        let make = |look: Material, file: Option<PathBuf>| {
            Recipe {
                size: 256,
                look,
                model: None,
                files: [file, None, None],
                cache: Default::default(),
                original: "o".into(),
                layer: "p".into(),
            }
            .cook()
            .unwrap()
        };
        let mut d = make(look.clone(), Some(f));
        assert_eq!(d.layers().map(|l| l.name.clone()).collect::<Vec<_>>(), ["o", "p"]);
        let (l, r) = (d.pick(Vec2::new(0.2, 0.5)).color.unwrap(), d.pick(Vec2::new(0.8, 0.5)).color.unwrap());
        assert!((l[0] - 200.0 / 255.0).abs() < 0.01 && (r[2] - 220.0 / 255.0).abs() < 0.01, "{l:?} {r:?}");
        assert_eq!(d.background().roughness, Some(0.8));
        // Without a picture only the numbers are kept; a missing file is not an error.
        let d =
            make(Material { base_color: [0.2, 0.4, 0.6, 1.0].into(), ..look }, Some("/no/such.png".into()));
        assert_eq!((d.layers().len(), d.background().color), (1, Some([0.2, 0.4, 0.6, 1.0])));
    }
}
