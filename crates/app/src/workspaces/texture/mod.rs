//! Texture painting: an object of a 3D scene, its flat canvas, brushes and layers.
//!
//! The pixels live in a [`ve_engine::PaintDoc`] inside the engine, with their own history. Undo inside this tab goes first to the
//! painting and then to the steps that this tab left in the project, never to those of other tabs, which are not seen here.
//! What takes long (patterns, pictures, exporting) is done by taking the document out of the engine for a moment, see [`Job`].
mod canvas;
mod hand;
mod layers;
mod model;
mod presets;
mod tools;
mod view;

use super::Workspace;
use crate::{
    app::App,
    i18n::{t, tf},
    picker::{Purpose, Request},
    theme::{self, GAP, icon},
    widgets,
};
use egui::{Align2, Frame, Margin, Panel, Rect, Ui, pos2, vec2};
use presets::{Stuff, Tip};
// `ve_core` has another `Send`, the one of the audio mixer.
use std::{
    collections::{HashSet, VecDeque},
    marker::Send,
    path::PathBuf,
    sync::mpsc::{Receiver, RecvTimeoutError, channel},
    time::Duration,
};
use ve_core::*;
use ve_engine::PaintDoc;
use ve_paint::{Channel, Channels, ExportMap, LayerId, LayerKind, Noise, Placement};
use ve_scene3d::OrbitCamera;

/// One material of an object.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Target {
    /// Scene where it is.
    pub scene: SceneId,
    /// Model or shape.
    pub node: NodeId,
    /// Index in the materials of the model; 0 for shapes.
    pub material: usize,
}

/// What is shown in the middle.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum View {
    #[default]
    Model,
    Canvas,
    Both,
}

/// What the pointer does.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Tool {
    #[default]
    Brush,
    Erase,
    Blur,
    Smudge,
    Clone,
    Fill,
    Gradient,
    Pick,
}
/// How far the paint bucket goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Reach {
    #[default]
    All,
    Piece,
    Similar,
}

/// Brush settings that are kept when changing tools.
#[derive(Clone, Copy, Debug)]
struct Pencil {
    /// Diameter as a fraction of the longest side of the object, or of the canvas.
    size: f32,
    hardness: f32,
    opacity: f32,
    symmetry: ve_paint::Symmetry,
    /// Index in the tips.
    tip: usize,
}
impl Default for Pencil {
    fn default() -> Self {
        Self { size: 0.07, hardness: 0.6, opacity: 1.0, symmetry: ve_paint::Symmetry::None, tip: 0 }
    }
}

/// State of the tab.
pub struct State {
    target: Option<Target>,
    view: View,
    tool: Tool,
    /// Tool to go back to after taking a colour.
    last_tool: Tool,
    pencil: Pencil,
    stuff: Stuff,
    recent: Vec<[f32; 3]>,
    reach: Reach,
    /// End of a gradient. Without it, it fades out.
    fade_to: Option<[f32; 3]>,
    radial: bool,
    /// Taking a colour also takes how the surface is.
    pick_all: bool,
    /// Where the clone tool copies from, in UV.
    source: Option<glam::Vec2>,
    tips: Vec<Tip>,
    model: Option<model::Model>,
    picture: model::Picture,
    orbit: OrbitCamera,
    /// Narrowness of the view where the distance of the camera was chosen: 1 when it is wider than high.
    narrow: f32,
    /// The camera still has to go where everything is seen.
    fit: bool,
    /// Part of the full size used while something moves.
    quality: f32,
    drew: Option<std::time::Instant>,
    /// Until when the view counts as moving, in seconds of the interface.
    moving: f64,
    flat: canvas::Flat,
    hand: Option<hand::Hand>,
    /// Radius of the stroke being painted over the object.
    radius: f32,
    /// Points of the strokes that were drawn and not painted yet.
    queue: VecDeque<hand::Todo>,
    pics: view::Pics,
    list: layers::List,
    job: Option<Job>,
    making: Option<Making>,
    /// Side of new textures.
    new_size: u32,
    /// Documents that were changed here.
    touched: HashSet<TextureId>,
    dirty: bool,
    labels: [Option<String>; 2],
    /// Name being written.
    renaming: Option<(LayerId, String)>,
    /// Layer being dragged in the list.
    dragging: Option<LayerId>,
    /// Picture being moved, applied when it is released.
    placing: Option<(LayerId, Placement)>,
    /// Pattern being changed, applied when it is released.
    shaping: Option<(LayerId, Noise)>,
    ctx: Option<egui::Context>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            target: None,
            view: View::Model,
            tool: Tool::Brush,
            last_tool: Tool::Brush,
            pencil: Pencil::default(),
            stuff: Stuff::default(),
            recent: vec![],
            reach: Reach::All,
            fade_to: None,
            radial: false,
            pick_all: false,
            source: None,
            tips: vec![],
            model: None,
            picture: Default::default(),
            orbit: model::start_camera(),
            narrow: 1.0,
            fit: true,
            quality: 1.0,
            drew: None,
            moving: 0.0,
            flat: Default::default(),
            hand: None,
            radius: 0.0,
            queue: VecDeque::new(),
            pics: Default::default(),
            list: Default::default(),
            job: None,
            making: None,
            new_size: 2048,
            touched: HashSet::new(),
            dirty: false,
            labels: [None, None],
            renaming: None,
            dragging: None,
            placing: None,
            shaping: None,
            ctx: None,
        }
    }
}

/// A document being changed in a thread. Meanwhile an empty one is in its place and the tab only waits.
struct Job {
    id: TextureId,
    text: &'static str,
    done: Option<String>,
    rx: Receiver<(PaintDoc, anyhow::Result<()>)>,
}
/// A new texture on its way.
struct Making {
    target: Target,
    look: Material,
    item: TextureItem,
    rx: Receiver<anyhow::Result<()>>,
}

/// What a file dialog opened here is for.
#[derive(Clone, PartialEq, Debug)]
pub enum Pick {
    /// Picture for a new layer.
    Layer,
    /// Picture for the tip of the brush.
    Tip,
    /// Folder for the maps.
    Export,
}
impl Pick {
    /// Whether the dialog chooses a folder instead of a file.
    pub fn is_folder(&self) -> bool {
        *self == Pick::Export
    }
}

/// Opens the tab on an object. If its material has no texture yet, it gets one that starts with the same look.
pub fn open(app: &mut App, scene: SceneId, node: NodeId, material: usize) {
    app.workspace = Workspace::Texture;
    let tg = Target { scene, node, material };
    choose(app, tg);
    if texture(app).is_none() {
        let size = app.texture.new_size;
        start(app, tg, size);
    }
}

/// Names of this tab's steps in the history of the project.
const STEPS: [&str; 3] = ["texture.undo.create", "texture.undo.scene", "texture.undo.use"];

/// Undoes or redoes the painting. `true` when the project must not be touched.
pub fn history(app: &mut App, redo: bool) -> bool {
    if app.texture.job.is_some() || app.texture.making.is_some() {
        return true;
    }
    hand::finish(app);
    if let Some(id) = texture(app)
        && let Some(d) = app.engine.paint(id)
    {
        let what = if redo { d.redo_label() } else { d.undo_label() };
        if if redo { d.redo() } else { d.undo() } {
            app.texture.touched.insert(id);
            (app.texture.placing, app.texture.shaping) = (None, None);
            app.toasts.info(tf(
                if redo { "toast.redone" } else { "toast.undone" },
                &[("what", &what.unwrap_or_default().to_lowercase())],
            ));
            return true;
        }
    }
    let step = if redo { app.editor.redo_label() } else { app.editor.undo_label() };
    !step.is_some_and(|l| STEPS.iter().any(|s| t(s) == l))
}
/// Names of what undo and redo would do.
pub fn history_labels(app: &App) -> [Option<String>; 2] {
    app.texture.labels.clone()
}
/// Whether something painted is not in its file yet.
pub fn unsaved(app: &App) -> bool {
    app.texture.dirty
}
/// Changes with everything that is painted. `None` while a document is away, being changed in a thread.
pub fn version(app: &mut App) -> Option<u64> {
    if app.texture.job.is_some() {
        return None;
    }
    let mut ids: Vec<_> = app.texture.touched.iter().copied().collect();
    ids.sort();
    Some(
        ids.into_iter()
            .filter_map(|i| app.engine.paint(i).map(|d| d.revision()))
            .fold(0, |a, r| a.wrapping_mul(31).wrapping_add(r + 1)),
    )
}
/// For tests that paint without the tab.
#[cfg(test)]
pub(crate) fn touch(app: &mut App, id: TextureId) {
    app.texture.touched.insert(id);
}
/// Copies of what is painted and not in its file yet.
pub fn unsaved_copies(app: &mut App) -> Vec<(TextureId, PaintDoc)> {
    if app.texture.job.is_some() {
        return vec![];
    }
    let ids: Vec<_> = app.texture.touched.iter().copied().collect();
    ids.into_iter()
        .filter_map(|i| app.engine.paint(i).filter(|d| d.is_dirty()).map(|d| (i, d.copy())))
        .collect()
}
/// Finishes what is being done in the background. Call it before writing the textures.
pub fn before_save(app: &mut App) -> anyhow::Result<()> {
    hand::finish(app);
    if let Some(j) = app.texture.job.take() {
        let r = j.rx.recv();
        arrived(app, j, r.ok());
    }
    Ok(())
}
/// Work of every frame, whatever tab is open.
pub fn tick(app: &mut App, ctx: &egui::Context) {
    if app.texture.ctx.is_none() {
        app.texture.ctx = Some(ctx.clone());
    }
    if let Some(j) = app.texture.job.take() {
        match j.rx.try_recv() {
            Ok(r) => arrived(app, j, Some(r)),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => arrived(app, j, None),
            Err(_) => app.texture.job = Some(j),
        }
    }
    if let Some(m) = app.texture.making.take() {
        match m.rx.try_recv() {
            Ok(Ok(())) => made(app, m),
            Ok(Err(e)) => app.toasts.error(tf("texture.failed", &[("error", &format!("{e:#}"))])),
            Err(std::sync::mpsc::TryRecvError::Empty) => app.texture.making = Some(m),
            Err(_) => app.toasts.error(tf("texture.failed", &[("error", "")])),
        }
    }
    if app.texture.touched.is_empty() && !app.texture.dirty {
        return;
    }
    let ids: Vec<_> =
        app.texture.touched.iter().copied().filter(|i| app.editor.project().texture(*i).is_some()).collect();
    let busy = app.texture.job.is_some();
    app.texture.dirty = busy || ids.iter().any(|i| app.engine.paint(*i).is_some_and(|d| d.is_dirty()));
}
/// Answer of a file dialog.
pub fn on_picked(app: &mut App, _: &egui::Context, what: Pick, paths: Vec<PathBuf>) {
    let Some(f) = paths.into_iter().next() else { return };
    match what {
        Pick::Layer => run(app, "texture.doing.image", None, move |d| {
            d.import_image(&f, Channel::Color)?;
            Ok(())
        }),
        Pick::Tip => match image::ImageReader::open(&f)
            .map_err(anyhow::Error::from)
            .and_then(|r| Ok(r.with_guessed_format()?.decode()?))
        {
            Ok(i) => {
                let s = &mut app.texture;
                s.tips.truncate(8);
                s.tips.push(Tip::custom(&i));
                s.pencil.tip = 8;
                s.pics.forget_tips();
            }
            Err(e) => app.toasts.error(tf("texture.failed", &[("error", &format!("{e:#}"))])),
        },
        Pick::Export => {
            let Some(name) =
                texture(app).and_then(|i| app.editor.project().texture(i)).map(|i| i.name.clone())
            else {
                return;
            };
            let name: String =
                name.chars().map(|c| if "/\\:*?\"<>|".contains(c) { '-' } else { c }).collect();
            let done = tf("texture.exported", &[("folder", &f.display().to_string())]);
            run(app, "texture.doing.export", Some(done), move |d| export(d, &f, &name));
        }
    }
}
/// Writes the maps that the texture really uses.
fn export(d: &mut PaintDoc, dir: &std::path::Path, name: &str) -> anyhow::Result<()> {
    let used =
        d.layers().filter(|l| l.visible).fold(Channels::only(Channel::Color), |c, l| c.union(l.channels()));
    for (c, map, end) in [
        (Channel::Color, ExportMap::Channel(Channel::Color), "color"),
        (Channel::Roughness, ExportMap::Channel(Channel::Roughness), "rugosidad"),
        (Channel::Metallic, ExportMap::Channel(Channel::Metallic), "metal"),
        (Channel::Height, ExportMap::Channel(Channel::Height), "relieve"),
        (Channel::Height, ExportMap::Normal, "normales"),
        (Channel::Emission, ExportMap::Channel(Channel::Emission), "brillo"),
    ] {
        if used.has(c) {
            d.export_png(map, &dir.join(format!("{name}_{end}.png")))?;
        }
    }
    Ok(())
}

/// Painted texture of the object in use.
fn texture(app: &App) -> Option<TextureId> {
    texture_of(app.editor.project(), &app.texture.target?)
}
fn texture_of(p: &Project, tg: &Target) -> Option<TextureId> {
    let id = match &p.scene(tg.scene)?.node(tg.node)?.kind {
        NodeKind::Shape { material, .. } => material.painted,
        NodeKind::Model(m) => m.materials.get(&tg.material)?.painted,
        _ => None,
    }?;
    p.texture(id).map(|x| x.id)
}
/// Whether something can be painted there.
fn can_paint(n: &Node) -> bool {
    matches!(n.kind, NodeKind::Shape { .. } | NodeKind::Model(_))
}

/// Changes the object in use.
fn choose(app: &mut App, tg: Target) {
    if app.texture.target == Some(tg) {
        return;
    }
    hand::finish(app);
    let s = &mut app.texture;
    // Another part of the same object is seen from the same place.
    if s.target.is_none_or(|o| o.node != tg.node) {
        (s.orbit, s.fit) = (model::start_camera(), true);
    }
    s.target = Some(tg);
    // The mesh of the other object must not be used even once: the camera would be placed for it.
    s.model = None;
    (s.source, s.placing, s.shaping, s.renaming, s.hand) = (None, None, None, None, None);
    s.flat.reset();
}

/// Makes the texture of a material in a thread.
fn start(app: &mut App, tg: Target, size: u32) {
    if app.texture.making.is_some() {
        return;
    }
    app.sync();
    let p = app.editor.snapshot();
    let Some(n) = p.scene(tg.scene).and_then(|s| s.node(tg.node)) else { return };
    let Some(look) = model::material(app, &tg) else {
        app.toasts.error(t("texture.no_mesh"));
        return;
    };
    let model = match &n.kind {
        NodeKind::Model(m) => p.media(m.media).map(|m| m.path.clone()),
        _ => None,
    };
    let id = TextureId::new();
    let name = if look.name.is_empty() || look.name == n.name {
        n.name.clone()
    } else {
        format!("{} · {}", n.name, look.name)
    };
    let item = TextureItem { id, name, size, path: app.new_texture_path(id) };
    let files = model::Recipe::refs(&look).map(|r| match r {
        Some(TextureRef::Image(m)) => p.media(*m).map(|m| m.path.clone()),
        _ => None,
    });
    let r = model::Recipe {
        size,
        look: look.clone(),
        model,
        files,
        cache: app.engine.models().models(),
        original: t("texture.layer.original").into(),
        layer: tf("texture.layer.paint", &[("n", "1")]),
    };
    let (tx, rx) = channel();
    let (path, ctx) = (item.path.clone(), app.texture.ctx.clone());
    // Opened from its file, the document starts without history: the first undo is of the person.
    std::thread::spawn(move || {
        let _ = tx.send(r.cook().and_then(|mut d| d.save(&path)));
        if let Some(c) = ctx {
            c.request_repaint();
        }
    });
    app.texture.making = Some(Making { target: tg, look, item, rx });
}
fn made(app: &mut App, m: Making) {
    let Making { target: tg, look, item, .. } = m;
    app.edit(STEPS[0], |p| {
        let Some(n) = p.scene_mut(tg.scene).and_then(|s| s.node_mut(tg.node)) else { return };
        let k = match &mut n.kind {
            NodeKind::Shape { material, .. } => material,
            NodeKind::Model(x) => x.materials.entry(tg.material).or_insert(look),
            _ => return,
        };
        k.painted = Some(item.id);
        // Otherwise light would be painted and nothing would be seen.
        if k.emissive_strength.at(Time::ZERO) <= 0.0 {
            k.emissive_strength = 1.0.into();
        }
        p.textures.push(item);
    });
    app.sync();
}

/// Changes the document in a thread. What is quick is ready when this returns, so nothing blinks. `done` is said at the end.
fn run(
    app: &mut App,
    text: &'static str,
    done: Option<String>,
    f: impl FnOnce(&mut PaintDoc) -> anyhow::Result<()> + Send + 'static,
) {
    hand::finish(app);
    if app.texture.job.is_some() {
        return;
    }
    let Some(id) = texture(app) else { return };
    let Some(d) = app.engine.paint(id) else { return };
    let mut doc = std::mem::replace(d, PaintDoc::new(256));
    let (tx, rx) = channel();
    let ctx = app.texture.ctx.clone();
    std::thread::spawn(move || {
        let r = f(&mut doc);
        let _ = tx.send((doc, r));
        if let Some(c) = ctx {
            c.request_repaint();
        }
    });
    let j = Job { id, text, done, rx };
    match j.rx.recv_timeout(Duration::from_millis(70)) {
        Ok(r) => arrived(app, j, Some(r)),
        Err(RecvTimeoutError::Timeout) => app.texture.job = Some(j),
        Err(_) => arrived(app, j, None),
    }
}
fn arrived(app: &mut App, j: Job, r: Option<(PaintDoc, anyhow::Result<()>)>) {
    (app.texture.placing, app.texture.shaping) = (None, None);
    let Some((doc, r)) = r else {
        app.toasts.error(tf("texture.failed", &[("error", "")]));
        return;
    };
    if let Some(d) = app.engine.paint(j.id) {
        *d = doc;
        app.texture.touched.insert(j.id);
    }
    match (r, j.done) {
        (Err(e), _) => app.toasts.error(tf("texture.failed", &[("error", &format!("{e:#}"))])),
        (_, Some(s)) => app.toasts.success(s),
        _ => {}
    }
}
/// A quick change of the document. Errors are for the person.
fn change(app: &mut App, f: impl FnOnce(&mut PaintDoc) -> anyhow::Result<()>) {
    if app.texture.job.is_some() {
        return;
    }
    hand::finish(app);
    let Some(id) = texture(app) else { return };
    let Some(r) = app.engine.paint(id).map(f) else { return };
    app.texture.touched.insert(id);
    if let Err(e) = r {
        let e = format!("{e:#}");
        app.toasts.error(capital(&e));
    }
}
/// The document in use, for what leaves no mark in the history.
fn in_engine(app: &mut App) -> Option<&mut PaintDoc> {
    if app.texture.job.is_some() {
        return None;
    }
    hand::finish(app);
    texture(app).and_then(|i| app.engine.paint(i))
}
/// The messages of the engine start in lower case, to go after something else.
fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// Something to begin with: what the timeline has selected, what is already painted, or any object.
fn first_target(app: &mut App) -> Option<Target> {
    let p = app.editor.snapshot();
    let chosen = app
        .sel
        .clips
        .iter()
        .filter_map(|c| p.seq().clip(*c))
        .find_map(|c| if let Source::Scene(s) = c.source { p.scene(s) } else { None });
    let all: Vec<&Scene3D> = chosen.into_iter().chain(&p.scenes).collect();
    let list = |s: &Scene3D| {
        s.nodes
            .iter()
            .filter(|n| can_paint(n))
            .map(|n| Target {
                scene: s.id,
                node: n.id,
                material: if let NodeKind::Model(m) = &n.kind {
                    m.materials.iter().find(|m| m.1.painted.is_some()).map_or(0, |m| *m.0)
                } else {
                    0
                },
            })
            .collect::<Vec<_>>()
    };
    if let Some(s) = chosen
        && let Some(t) = list(s).into_iter().max_by_key(|t| texture_of(&p, t).is_some())
    {
        return Some(t);
    }
    let every: Vec<Target> = all.iter().flat_map(|s| list(s)).collect();
    every.iter().find(|t| texture_of(&p, t).is_some()).or(every.first()).copied()
}

/// Adds a scene with one shape and starts to paint it.
fn paint_shape(app: &mut App, shape: Shape, name: &str) {
    let mut sc = Scene3D::new(name);
    let n = Node::new(
        name,
        NodeKind::Shape {
            shape,
            material: Material { base_color: [0.86, 0.85, 0.82, 1.0].into(), ..Default::default() },
        },
    )
    .rotated(glam::Vec3::new(0.0, 25.0, 0.0));
    let (scene, node) = (sc.id, sc.add(n));
    app.edit(STEPS[1], |p| p.scenes.push(sc));
    app.sync();
    open(app, scene, node, 0);
}
/// Puts the scene of the object in the timeline, at the playhead, over everything that is there.
fn use_in_video(app: &mut App) {
    let Some(tg) = app.texture.target else { return };
    let at = app.playhead;
    let id = app.edit(STEPS[2], |p| {
        let s = p.scene(tg.scene)?;
        let c = Clip::new(s.name.clone(), Source::Scene(s.id), at, s.duration);
        let (id, end, q) = (c.id, c.end(), p.seq_mut());
        let free = q
            .video
            .iter()
            .rev()
            .find(|t| !t.locked && t.clips.iter().all(|x| x.end() <= at || x.start >= end))
            .map(|t| t.id);
        let track = free.unwrap_or_else(|| q.add_track(TrackKind::Video));
        q.place(track, c, ops::PlaceMode::Overwrite).ok().map(|_| id)
    });
    if let Some(id) = id {
        app.sync();
        app.select(&[id]);
        app.toasts.success(t("texture.used"));
    }
}

/// Opens the dialog to choose a picture.
fn ask_picture(app: &mut App, ctx: &egui::Context, what: Pick) {
    let filters = vec![(
        t("picker.image").to_owned(),
        ["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "tga"].map(String::from).to_vec(),
    )];
    app.picker.open(
        ctx,
        Purpose::Texture(what),
        Request { title: t("texture.pick_image").into(), filters, ..Default::default() },
    );
}

/// Draws the tab.
pub fn show(app: &mut App, ui: &mut Ui) {
    if app.texture.tips.is_empty() {
        app.texture.tips = presets::tips();
    }
    app.sync();
    // The object may have been deleted in another tab, or by undoing.
    let p = app.editor.snapshot();
    if app
        .texture
        .target
        .is_some_and(|t| p.scene(t.scene).and_then(|s| s.node(t.node)).is_none_or(|n| !can_paint(n)))
    {
        app.texture.target = None;
    }
    if app.texture.target.is_none()
        && let Some(t) = first_target(app)
    {
        choose(app, t);
    }
    let Some(tg) = app.texture.target else {
        empty(app, ui);
        return;
    };
    let ctx = ui.ctx().clone();
    let now = app.texture.model.take();
    app.texture.model = model::keep(app, &ctx, now, &tg);
    keys(app, &ctx);
    hand::drain(app, &ctx);

    let full = ui.available_rect_before_wrap();
    let g = GAP as i8;
    let side = |l, r| {
        Frame::new()
            .outer_margin(Margin { left: l, right: r, top: 0, bottom: g })
            .fill(theme::PANEL)
            .corner_radius(10)
    };
    let w = (full.width() * 0.19).clamp(270.0, 310.0);
    Panel::left("texture tools")
        .resizable(false)
        .show_separator_line(false)
        .exact_size(w)
        .frame(side(g, g / 2))
        .show(ui, |ui| tools::show(app, ui));
    Panel::right("texture layers")
        .resizable(false)
        .show_separator_line(false)
        .exact_size(w)
        .frame(side(g / 2, g))
        .show(ui, |ui| layers::show(app, ui));
    let c = Frame::new()
        .outer_margin(Margin { left: g / 2, right: g / 2, top: 0, bottom: g })
        .fill(theme::PANEL)
        .corner_radius(10);
    egui::CentralPanel::no_frame().frame(c).show(ui, |ui| view::show(app, ui));

    let id = texture(app);
    if ctx.input(|i| i.pointer.any_released())
        && app.texture.job.is_none()
        && let Some(d) = id.and_then(|i| app.engine.paint(i))
    {
        d.finish_edit();
    }
    let mut labels = [app.editor.undo_label(), app.editor.redo_label()]
        .map(|l| l.filter(|l| STEPS.iter().any(|s| t(s) == *l)).map(String::from));
    if app.texture.job.is_none()
        && let Some(d) = id.and_then(|i| app.engine.paint(i))
    {
        for (l, d) in labels.iter_mut().zip([d.undo_label(), d.redo_label()]) {
            if let Some(d) = d {
                *l = Some(d.to_lowercase());
            }
        }
    }
    // The buttons are in the top bar, already drawn.
    if labels != app.texture.labels {
        app.texture.labels = labels;
        ctx.request_repaint();
    }
}

fn keys(app: &mut App, ctx: &egui::Context) {
    if app.dialog.is_some() || ctx.text_edit_focused() {
        return;
    }
    let typed: Vec<String> = ctx.input(|i| {
        if i.modifiers.command || i.modifiers.alt {
            vec![]
        } else {
            i.events
                .iter()
                .filter_map(|e| if let egui::Event::Text(s) = e { Some(s.to_lowercase()) } else { None })
                .collect()
        }
    });
    // By the sign and not by the key: in a Spanish keyboard the brackets need Alt Gr, which counts as Ctrl + Alt.
    let signs: Vec<String> = ctx.input(|i| {
        i.events
            .iter()
            .filter_map(|e| if let egui::Event::Text(s) = e { Some(s.clone()) } else { None })
            .collect()
    });
    let s = &mut app.texture;
    for k in signs {
        match k.as_str() {
            "[" | "," => s.pencil.size = (s.pencil.size / 1.15).max(MIN_SIZE),
            "]" | "." => s.pencil.size = (s.pencil.size * 1.15).min(MAX_SIZE),
            _ => {}
        }
    }
    for k in typed {
        if let Some(x) = tools::TOOLS.iter().find(|x| x.key == k) {
            s.set_tool(x.tool);
        }
    }
}
/// Limits for the size of the brush.
const MIN_SIZE: f32 = 0.003;
const MAX_SIZE: f32 = 0.8;
impl State {
    fn set_tool(&mut self, k: Tool) {
        if self.tool != k {
            if self.tool != Tool::Pick {
                self.last_tool = self.tool;
            }
            self.tool = k;
        }
    }
    /// Notes a colour that was used.
    fn used(&mut self, c: [f32; 3]) {
        self.recent.retain(|x| *x != c);
        self.recent.insert(0, c);
        self.recent.truncate(8);
    }
}

/// There is nothing to paint yet.
fn empty(app: &mut App, ui: &mut Ui) {
    app.texture.labels = [app.editor.undo_label(), app.editor.redo_label()]
        .map(|l| l.filter(|l| STEPS.iter().any(|s| t(s) == *l)).map(String::from));
    let r = ui.available_rect_before_wrap();
    let r = Rect::from_min_max(pos2(r.left() + GAP, r.top()), pos2(r.right() - GAP, r.bottom() - GAP));
    let p = ui.painter();
    p.rect_filled(r, 10.0, theme::PANEL);
    let c = r.center() - vec2(0.0, 60.0);
    p.circle_filled(c - vec2(0.0, 50.0), 44.0, theme::RAISED);
    p.text(
        c - vec2(0.0, 50.0),
        Align2::CENTER_CENTER,
        icon::PAINT_BRUSH,
        theme::regular(40.0),
        theme::ACCENT,
    );
    p.text(
        c + vec2(0.0, 24.0),
        Align2::CENTER_CENTER,
        t("texture.empty.title"),
        theme::semibold(22.0),
        theme::TEXT,
    );
    p.text(
        c + vec2(0.0, 54.0),
        Align2::CENTER_CENTER,
        t("texture.empty.hint"),
        theme::regular(14.0),
        theme::TEXT_DIM,
    );
    let (w, h, gap) = (176.0, 118.0, 12.0);
    let list = [
        (icon::CUBE, "texture.empty.cube", "texture.empty.cube.hint"),
        (icon::SPHERE, "texture.empty.sphere", "texture.empty.sphere.hint"),
        (icon::ARROW_RIGHT, "texture.empty.go", "texture.empty.go.hint"),
    ];
    let x = c.x - (w * 3.0 + gap * 2.0) * 0.5;
    for (i, (ic, name, hint)) in list.into_iter().enumerate() {
        let b = Rect::from_min_size(pos2(x + (w + gap) * i as f32, c.y + 86.0), vec2(w, h));
        let resp = ui.interact(b, ui.scope_id().with(name), egui::Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t(name)));
        let p = ui.painter();
        p.rect_filled(b, 12.0, if resp.hovered() { theme::RAISED_2 } else { theme::RAISED });
        widgets::focus_ring(ui, &resp, b, 12.0);
        p.text(
            b.center_top() + vec2(0.0, 36.0),
            Align2::CENTER_CENTER,
            ic,
            theme::regular(34.0),
            if i < 2 { theme::ACCENT } else { theme::TEXT_DIM },
        );
        p.text(
            b.center_top() + vec2(0.0, 74.0),
            Align2::CENTER_CENTER,
            t(name),
            theme::semibold(14.0),
            theme::TEXT,
        );
        p.text(
            b.center_top() + vec2(0.0, 95.0),
            Align2::CENTER_CENTER,
            t(hint),
            theme::regular(11.5),
            theme::TEXT_FAINT,
        );
        if resp.clicked() {
            match i {
                0 => paint_shape(app, Shape::Cube, t("texture.cube")),
                1 => paint_shape(app, Shape::Sphere, t("texture.sphere")),
                _ => app.workspace = Workspace::Scene3d,
            }
        }
    }
}

/// Material of fill layers and of the background shown with a colour: any of them may be missing.
fn color_of(m: &ve_paint::PaintMaterial) -> [f32; 3] {
    m.color.map_or([1.0; 3], |[r, g, b, _]| [r, g, b])
}
/// Name for a new layer that is not used yet.
fn free_name(d: &PaintDoc, key: &str) -> String {
    (1..)
        .map(|n| tf(key, &[("n", &n.to_string())]))
        .find(|n| d.layers().all(|l| l.name != *n))
        .unwrap_or_default()
}
/// Whether the brush can go on a layer.
fn is_paint(d: &PaintDoc) -> bool {
    d.active_layer().and_then(|a| d.layer(a)).is_some_and(|l| l.kind == LayerKind::Paint)
}

#[cfg(test)]
mod tests;
