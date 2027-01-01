//! 3D scenes: see them, change them and move them along time.
//!
//! The state lives in [`State`], which is taken out of [`App`] while the tab is drawn so that both can be used at once.
mod animator;
mod clock;
pub mod looks;
mod motions;
mod props;
mod shots;
mod start;
mod templates;
mod tree;
mod view;

use crate::{
    app::App,
    i18n::t,
    picker::{MEDIA_EXTENSIONS, Picker, Purpose, Request},
    theme::{self, GAP},
    widgets::{keyframes, param::AnimEdit},
};
use clock::Clock;
use egui::{Frame, Key, Margin, Modifiers, Panel, Ui};
use glam::{Quat, Vec3};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};
use ve_core::{anim::Animatable, *};
use ve_scene3d::{Aabb, ModelInfo, gizmo};

/// Text of this tab.
pub(super) fn s(key: &str) -> &'static str {
    t(&format!("scene3d.{key}"))
}

type Loading = Arc<OnceLock<Result<Arc<ModelInfo>, String>>>;

/// What to do with a file once it is in the project and read.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Goal {
    /// A new object in this scene, or in a new one.
    Add(Option<SceneId>),
    /// In the place of an object.
    Replace(SceneId, NodeId),
    /// Picture of a material.
    Texture(SceneId, NodeId, usize),
    /// Panorama that gives light.
    Sky(SceneId),
}

/// State of the tab.
#[derive(Default)]
pub struct State {
    scene: Option<SceneId>,
    selected: Option<NodeId>,
    clock: Clock,
    /// Keys are made when something moves. Holds when it was switched on.
    rec: Option<Time>,
    /// Stop at the end instead of starting again.
    once: bool,
    view: view::State,
    shots: shots::Shots,
    workshop: shots::Workshop,
    lanes: keyframes::State,
    /// Groups whose parts are shown in the list.
    opened: std::collections::HashSet<NodeId>,
    renaming: Option<(NodeId, String)>,
    renaming_scene: Option<String>,
    /// Material being shown, for models with several.
    material: usize,
    /// Choosing a template although there are scenes.
    creating: bool,
    picker: Picker,
    asked: Option<Goal>,
    waiting: Vec<(PathBuf, Goal)>,
    models: HashMap<PathBuf, Loading>,
    last_pass: u64,
}
impl State {
    /// What is known of a model file. Starts reading it the first time, in another thread that wakes the window up.
    fn model(
        &mut self,
        app: &mut App,
        ctx: Option<&egui::Context>,
        path: &Path,
    ) -> Option<&Result<Arc<ModelInfo>, String>> {
        if !self.models.contains_key(path) {
            let (cell, cache): (Loading, _) = (Arc::default(), app.engine.models().models());
            let (c, p, ctx) = (cell.clone(), path.to_path_buf(), ctx.cloned());
            let work = move || {
                let _ = c.set(cache.load(&p).map_err(|e| format!("{e:#}")));
                if let Some(ctx) = ctx {
                    ctx.request_repaint();
                }
            };
            if let Err(e) = std::thread::Builder::new().name("modelo 3D".into()).spawn(work) {
                let _ = cell.set(Err(e.to_string()));
            }
            self.models.insert(path.into(), cell);
        }
        self.models.get(path)?.get()
    }
    /// Values written now make keys from this moment on.
    fn recording(&self) -> Option<Time> {
        self.rec
    }
}

/// Writes a value. While recording, something that did not move yet keeps its old value at the start of the recording.
fn set<T: Animatable>(a: &mut Animated<T>, t: Time, v: T, rec: Option<Time>) {
    match rec {
        Some(from) if !a.is_animated() && a.base != v => {
            if from < t {
                a.set_key(from, a.base);
            }
            a.set_key(t, v);
        }
        _ => a.set_at(t, v),
    }
}
/// The same for what a row asks.
fn apply<T: Animatable>(e: &AnimEdit, a: &mut Animated<T>, t: Time, rec: Option<Time>) {
    match *e {
        AnimEdit::Set { channel, value } => {
            let mut v = a.at(t);
            v.set_channel(channel, value);
            set(a, t, v, rec);
        }
        _ => e.apply(a, t),
    }
}

/// Changes a scene. Changes with the same key are one step until the pointer is released.
fn edit<T>(
    app: &mut App,
    scene: SceneId,
    label: &str,
    key: &str,
    f: impl FnOnce(&mut Scene3D) -> T,
) -> Option<T> {
    app.edit_merged(&format!("scene3d.undo.{label}"), &format!("scene3d {key}"), |p| {
        p.scene_mut(scene).map(f)
    })
}
/// Changes a scene in a step of its own.
fn edit_once<T>(app: &mut App, scene: SceneId, label: &str, f: impl FnOnce(&mut Scene3D) -> T) -> Option<T> {
    app.edit(&format!("scene3d.undo.{label}"), |p| p.scene_mut(scene).map(f))
}

/// Puts a node somewhere in the world, whatever it hangs from.
fn put_in_world(sc: &mut Scene3D, id: NodeId, at: Vec3, turn: Quat, t: Time, rec: Option<Time>) {
    let parent = sc.node(id).and_then(|n| n.parent).map_or(glam::Mat4::IDENTITY, |p| sc.world_matrix(p, t));
    let inv = parent.inverse();
    if !inv.is_finite() {
        return;
    }
    let (_, pr, _) = parent.to_scale_rotation_translation();
    if let Some(n) = sc.node_mut(id) {
        let r = looks::near_angles(pr.inverse() * turn, n.rotation.at(t));
        set(&mut n.position, t, inv.transform_point3(at), rec);
        if (r - n.rotation.at(t)).length() > 1e-3 {
            set(&mut n.rotation, t, r, rec);
        }
    }
}

/// Makes again the skies and textures of the program that the project uses and are not in this computer.
pub fn restore_pictures(app: &mut App) {
    let list = looks::make_again(app.editor.project(), &pictures_dir(app), &shots::cache(&app.config));
    if !list.is_empty() {
        app.editor.amend(|p| looks::use_instead(p, &list));
    }
}
/// The same for a project that is going to be exported without a window.
pub fn restore_pictures_of(p: &mut Project, file: &Path, config: &Path) {
    let list = looks::make_again(p, &io::assets_dir(file), &shots::cache(config));
    looks::use_instead(p, &list);
}
/// Where the pictures made by the program go: next to the project when it has a file, so that they travel with it.
fn pictures_dir(app: &App) -> PathBuf {
    app.files.path.as_ref().map_or_else(|| shots::cache(&app.config), |p| io::assets_dir(p))
}
/// Path of one of our pictures for this project.
fn our_picture(app: &mut App, name: &str) -> Option<PathBuf> {
    looks::fetch_picture(&pictures_dir(app), &shots::cache(&app.config), name)
        .inspect_err(|e| app.toasts.error(format!("{e:#}")))
        .ok()
}

/// Keys of the tab. Takes what it uses out of the input.
pub fn keys(app: &mut App, ctx: &egui::Context) {
    let Some(id) =
        app.scene3d.scene.filter(|i| app.editor.project().scene(*i).is_some() && !app.scene3d.creating)
    else {
        return;
    };
    let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
    let plain = |k| hit(Modifiers::NONE, k);
    let mut st = std::mem::take(&mut app.scene3d);
    if plain(Key::Space) {
        clock_toggle(app, &mut st, id);
    }
    let p = app.editor.snapshot();
    let fps = app.fps();
    if let Some(sc) = p.scene(id) {
        let step = |st: &mut State, app: &mut App, n: i64| {
            stop(app, st);
            let t = st.clock.time + Time::from_frame(n, fps);
            go(app, st, sc, t.max(Time::ZERO));
        };
        // Frame by frame the playhead does it alone, except when nothing shows this scene.
        if clock::clip_of(&p, id, app.playhead).is_none() {
            for (k, n) in [(Key::ArrowLeft, -1), (Key::ArrowRight, 1)] {
                for (m, by) in [(Modifiers::SHIFT, 10), (Modifiers::NONE, 1)] {
                    if hit(m, k) {
                        step(&mut st, app, n * by);
                    }
                }
            }
        }
        if plain(Key::Home) {
            stop(app, &mut st);
            let t = clock::clip_of(&p, id, app.playhead).map_or(Time::ZERO, |c| c.source_in);
            go(app, &mut st, sc, t);
        }
        if let Some(n) = st.selected {
            if plain(Key::Delete) || plain(Key::Backspace) {
                if !animator::remove_keys(app, &mut st, sc) {
                    tree::remove(app, &mut st, id, n);
                }
            } else if hit(Modifiers::COMMAND, Key::D) {
                tree::duplicate(app, &mut st, id, n);
            } else if plain(Key::H) {
                tree::toggle_visible(app, id, n);
            }
        }
        for (k, m) in
            [(Key::W, gizmo::Mode::Move), (Key::E, gizmo::Mode::Rotate), (Key::R, gizmo::Mode::Scale)]
        {
            if plain(k) {
                st.view.mode = m;
            }
        }
        for (k, v) in [
            (Key::Num1, view::Side::Front),
            (Key::Num2, view::Side::Right),
            (Key::Num3, view::Side::Top),
            (Key::Num4, view::Side::Corner),
        ] {
            if plain(k) {
                st.view.look_from(v);
            }
        }
        if plain(Key::Num0) {
            st.view.free = false;
        }
        if plain(Key::F) {
            view::frame(app, &mut st, sc);
        }
        if plain(Key::Escape) && !view::cancel(app, &mut st) {
            st.selected = None;
        }
    }
    app.scene3d = st;
}

/// Starts or stops the time of the scene.
fn clock_toggle(app: &mut App, st: &mut State, id: SceneId) {
    if st.clock.free.take().is_some() {
        return;
    }
    let p = app.editor.snapshot();
    let Some(sc) = p.scene(id) else { return };
    if app.engine.is_playing() {
        app.pause();
        return;
    }
    match clock::clip_of(&p, id, app.playhead) {
        Some(c) => {
            let last = c.end() - app.fps().frame_duration();
            if !c.contains(app.playhead) || app.playhead >= last {
                app.seek(c.start);
            }
            app.engine.set_rate(1.0);
            app.engine.play();
        }
        None => {
            let from = if st.clock.time >= clock::length(sc, None) { Time::ZERO } else { st.clock.time };
            st.clock.free = Some((std::time::Instant::now(), from));
        }
    }
}
fn stop(app: &mut App, st: &mut State) {
    st.clock.free = None;
    app.pause();
}

/// Goes to a scene time, moving the playhead when the clip shows it.
fn go(app: &mut App, st: &mut State, sc: &Scene3D, t: Time) {
    let p = app.editor.snapshot();
    st.clock.time = t;
    if let Some(c) = clock::clip_of(&p, sc.id, app.playhead)
        && let Some(at) = clock::when_shown(c, t)
    {
        // The end of a clip belongs to what comes after it.
        app.seek(at.min(c.end() - app.fps().frame_duration()).max(c.start));
    }
    st.clock.seen = Some(app.playhead);
}

/// Keeps the clock of the scene in step with the playhead, and both inside of the clip while playing.
fn tick(app: &mut App, st: &mut State, ctx: &egui::Context, p: &Project, sc: &Scene3D) {
    let fps = app.fps();
    if app.engine.is_playing() {
        // However late this frame comes, the end of the clip is not missed.
        if let Some(c) = st
            .clock
            .playing
            .and_then(|c| p.seq().clip(c))
            .filter(|c| app.playhead >= c.end() - Time(fps.frame_duration().0 / 2))
        {
            if st.once {
                app.pause();
                app.seek(c.end() - fps.frame_duration());
            } else {
                app.seek(c.start);
            }
        }
        st.clock.playing =
            clock::clip_of(p, sc.id, app.playhead).filter(|c| c.contains(app.playhead)).map(|c| c.id);
    } else {
        st.clock.playing = None;
    }
    let Some(c) = clock::clip_of(p, sc.id, app.playhead) else {
        // The play key of the program: with nothing of this scene in the timeline, it plays the scene alone.
        if app.engine.is_playing() {
            app.pause();
            if st.clock.free.take().is_none() {
                st.clock.free = Some((std::time::Instant::now(), st.clock.time));
            }
        }
        if let Some((since, from)) = st.clock.free {
            let len = clock::length(sc, None);
            let t = from + Time::from_secs(since.elapsed().as_secs_f64());
            if t < len {
                st.clock.time = t;
            } else if st.once {
                st.clock.time = len;
                st.clock.free = None;
            } else {
                st.clock.time = Time::ZERO;
                st.clock.free = Some((std::time::Instant::now(), Time::ZERO));
            }
            ctx.request_repaint();
        }
        return;
    };
    st.clock.free = None;
    if st.clock.seen == Some(app.playhead) || !c.contains(app.playhead) {
        st.clock.seen = Some(app.playhead);
        return;
    }
    st.clock.seen = Some(app.playhead);
    let t = c.source_time(app.playhead);
    let keys = st.selected.and_then(|n| sc.node(n)).map(clock::key_times).unwrap_or_default();
    st.clock.time = if app.engine.is_playing() { t } else { clock::stick(t, keys.into_iter(), fps) };
}

/// The scene to show: the one being edited, or else the one that is selected or in sight in the timeline.
fn choose(app: &App, st: &State, entering: bool) -> Option<SceneId> {
    let p = app.editor.project();
    let of = |c: &Clip| if let Source::Scene(i) = c.source { p.scene(i).map(|x| x.id) } else { None };
    let now = st.scene.filter(|i| p.scene(*i).is_some());
    let asked = || app.sel.clips.iter().filter_map(|c| p.seq().clip(*c)).find_map(of);
    let seen = || p.seq().video.iter().rev().filter_map(|k| k.clip_at(app.playhead)).find_map(of);
    (if entering { asked().or_else(seen) } else { None })
        .or(now)
        .or_else(asked)
        .or_else(seen)
        .or(p.scenes.first().map(|x| x.id))
}

/// Opens the dialog to choose a file for something.
fn ask_file(st: &mut State, ctx: &egui::Context, goal: Goal) {
    let names: &[&str] = match goal {
        Goal::Add(_) | Goal::Replace(..) => &["model"],
        Goal::Texture(..) => &["image", "video"],
        Goal::Sky(_) => &[],
    };
    let mut filters: Vec<(String, Vec<String>)> = MEDIA_EXTENSIONS
        .iter()
        .filter(|e| names.contains(&e.0))
        .map(|(k, e)| (t(&format!("picker.{k}")).to_owned(), e.iter().map(|x| x.to_string()).collect()))
        .collect();
    if let Goal::Sky(_) = goal {
        filters.push((s("sky.files").into(), ["hdr", "exr"].map(String::from).to_vec()));
    }
    st.asked = Some(goal);
    st.picker.open(
        ctx,
        Purpose::Import,
        Request {
            title: s(match goal {
                Goal::Add(_) | Goal::Replace(..) => "pick.model",
                Goal::Texture(..) => "pick.picture",
                Goal::Sky(_) => "sky.own",
            })
            .into(),
            filters,
            ..Default::default()
        },
    );
}
/// Brings files to the project and remembers what they are for.
fn bring(app: &mut App, st: &mut State, files: Vec<PathBuf>, goal: Goal) {
    if let Goal::Sky(id) = goal {
        if let Some(f) = files.into_iter().next() {
            edit_once(app, id, "ambient", |x| x.environment.hdri = Some(f));
        }
        return;
    }
    let files: Vec<PathBuf> = files.into_iter().map(|f| std::path::absolute(&f).unwrap_or(f)).collect();
    let new: Vec<_> =
        files.iter().filter(|f| !app.editor.project().media.iter().any(|m| m.path == **f)).cloned().collect();
    st.waiting.extend(files.into_iter().map(|f| (f, goal)));
    if !new.is_empty() {
        app.import(new, None);
    }
}
/// Files dropped over the tab.
fn take_dropped(app: &mut App, st: &mut State, ctx: &egui::Context) {
    let dropped: Vec<PathBuf> = if app.dialog.is_none() {
        ctx.input_mut(|i| std::mem::take(&mut i.raw.dropped_files))
            .iter()
            .map(|f| crate::system::composed(f.path().to_path_buf()))
            .collect()
    } else {
        vec![]
    };
    let (other, mine): (Vec<_>, Vec<_>) = dropped.into_iter().partition(|f| crate::picker::is_project(f));
    app.take_files(ctx, other, None);
    if !mine.is_empty() {
        let g = Goal::Add(st.scene.filter(|i| !st.creating && app.editor.project().scene(*i).is_some()));
        bring(app, st, mine, g);
    }
}
/// Work that goes on whatever tab is shown. Call once in each frame, before drawing.
pub fn background(app: &mut App, ctx: &egui::Context) {
    let mut st = std::mem::take(&mut app.scene3d);
    st.shots.begin();
    arrivals(app, &mut st, ctx);
    app.scene3d = st;
}
/// Whether something is on its way to a scene.
pub fn is_waiting(app: &App) -> bool {
    !app.scene3d.waiting.is_empty()
}
/// Whether a file can be used at once. Models have to be read first, and asking starts it.
pub fn is_read(app: &mut App, media: MediaId) -> bool {
    let Some(path) =
        app.editor.project().media(media).filter(|m| m.kind == MediaKind::Model).map(|m| m.path.clone())
    else {
        return true;
    };
    let mut st = std::mem::take(&mut app.scene3d);
    let r = st.model(app, None, &path).is_some();
    app.scene3d = st;
    r
}
/// A scene with a model of the project ready to be shown: of a sensible size, standing on a floor that catches its
/// shadow and with its first movement. `None` while the model is being read.
pub fn scene_of_model(app: &mut App, media: MediaId) -> Option<Result<Scene3D, String>> {
    let path = app.editor.project().media(media)?.path.clone();
    let mut st = std::mem::take(&mut app.scene3d);
    let r = st.model(app, None, &path).map(|r| r.as_ref().map(|_| ()).map_err(Clone::clone));
    // Another try may go better.
    if let Some(Err(_)) = r {
        st.models.remove(&path);
    }
    let r = r.map(|r| r.map(|_| alone(model_node(app, &st, media)).0));
    app.scene3d = st;
    r
}
/// Draws the picture of a model, which is read and drawn little by little. Returns whether it is ready.
pub fn model_picture(app: &mut App, ui: &Ui, m: &MediaItem, r: egui::Rect) -> bool {
    let mut st = std::mem::take(&mut app.scene3d);
    // Few at once: big ones need a lot of memory while they are read.
    let wait =
        !st.models.contains_key(&m.path) && st.models.values().filter(|c| c.get().is_none()).count() >= 2;
    let t = if wait { None } else { tree::model_picture(app, &mut st, ui, m) };
    app.scene3d = st;
    if let Some(t) = t {
        tree::whole(ui, r, t);
    }
    t.is_some()
}
/// Files that arrived and can be used now.
fn arrivals(app: &mut App, st: &mut State, ctx: &egui::Context) {
    for (_, files) in st.picker.poll() {
        if let Some(g) = st.asked.take()
            && !files.is_empty()
        {
            bring(app, st, files, g);
        }
    }
    // Not in the middle of a gesture, which is a step of its own.
    if ctx.input(|i| i.pointer.any_down()) {
        return;
    }
    let mut left = vec![];
    for (path, goal) in std::mem::take(&mut st.waiting) {
        let Some(m) = app.editor.project().media.iter().find(|m| m.path == path).map(|m| (m.id, m.kind))
        else {
            // Not in the project and nobody is reading it: it failed, and the person was told.
            if app.importing.iter().any(|x| x.0 == path) {
                left.push((path, goal));
            }
            continue;
        };
        if let (Goal::Texture(scene, node, i), MediaKind::Image | MediaKind::Video) = (goal, m.1) {
            props::set_picture(app, st, scene, node, i, m);
            continue;
        }
        match m.1 {
            MediaKind::Model => match st.model(app, Some(ctx), &path) {
                None => left.push((path, goal)),
                Some(Ok(_)) => use_model(app, st, m.0, goal),
                Some(Err(e)) => {
                    let e = e.clone();
                    st.models.remove(&path);
                    app.toasts.error(e);
                }
            },
            // A picture or a video dropped in a scene becomes a screen that shows it.
            MediaKind::Image | MediaKind::Video => {
                if let Goal::Add(Some(scene)) = goal {
                    st.selected = edit_once(app, scene, "add", |x| {
                        templates::add_beside(x, templates::Thing::Screen.make(Some(m)))
                    });
                }
            }
            MediaKind::Audio => {}
        }
    }
    st.waiting.extend(left);
}
/// Box of a model at its own size.
fn model_box(app: &mut App, media: MediaId) -> Aabb {
    let p = app.editor.snapshot();
    let mut sc = Scene3D::new("");
    sc.add(Node::new(
        "",
        NodeKind::Model(ModelNode { media, animation: None, materials: Default::default() }),
    ));
    app.engine.models().bounds(&p, &sc, None, Time::ZERO)
}
/// Object for a model that is already in memory, standing on the floor and with its first movement.
fn model_node(app: &mut App, st: &State, media: MediaId) -> Node {
    let b = model_box(app, media);
    let m = app.editor.project().media(media);
    let moves = m
        .and_then(|m| st.models.get(&m.path)?.get()?.as_ref().ok())
        .is_some_and(|i| !i.animations.is_empty());
    let name = m.map_or("", |m| m.name.rsplit_once('.').map_or(m.name.as_str(), |x| x.0)).to_owned();
    let mut n = Node::new(
        name,
        NodeKind::Model(ModelNode {
            media,
            animation: moves.then_some(ModelAnimation {
                index: 0,
                speed: 1.0,
                offset: Time::ZERO,
                looped: true,
            }),
            materials: Default::default(),
        }),
    );
    if !b.is_empty() {
        templates::settle(&mut n, b.min, b.max, None);
    }
    n
}
/// Scene with only an object, called like it.
fn alone(n: Node) -> (Scene3D, NodeId) {
    let (mut sc, _) = templates::Template::Empty.build(None);
    sc.name = n.name.clone();
    let id = sc.add(n);
    (sc, id)
}
/// Puts a model that is already in memory where it was asked.
fn use_model(app: &mut App, st: &mut State, media: MediaId, goal: Goal) {
    let p = app.editor.snapshot();
    if p.media(media).is_none() {
        return;
    }
    let new = model_node(app, st, media);
    match goal {
        Goal::Add(Some(scene)) => {
            st.selected = edit_once(app, scene, "add", |x| templates::add_beside(x, new))
        }
        Goal::Add(None) => {
            let (sc, n) = alone(new);
            start::create(app, st, sc, Some(n), Time::ZERO);
        }
        Goal::Replace(scene, node) => {
            // As tall as what was there.
            let t = st.clock.time;
            let (old, local) = p.scene(scene).map_or((Aabb::EMPTY, 1.0), |sc| {
                (
                    app.engine.models().bounds(&p, sc, Some(node), t),
                    sc.node(node).and_then(|n| n.parent).map_or(1.0, |q| {
                        sc.world_matrix(q, t).to_scale_rotation_translation().0.y.abs().max(1e-6)
                    }),
                )
            });
            let height = (!old.is_empty() && old.size().y > 0.05).then(|| old.size().y / local);
            let (b, name, kind) = (model_box(app, media), new.name, new.kind);
            edit_once(app, scene, "replace", |x| {
                let gone: Vec<NodeId> =
                    x.nodes.iter().filter(|n| n.parent == Some(node)).map(|n| n.id).collect();
                let group = x.node(node).is_some_and(|n| matches!(n.kind, NodeKind::Empty));
                if group {
                    for g in gone {
                        x.remove(g);
                    }
                }
                let mut fit = Node::new("", kind.clone());
                if !b.is_empty() {
                    templates::settle(&mut fit, b.min, b.max, height);
                }
                if group {
                    // The group keeps its movement; the model goes inside, standing on its origin.
                    fit.name = name.clone();
                    fit.parent = Some(node);
                    x.add(fit);
                } else if let Some(n) = x.node_mut(node) {
                    let same = matches!(n.kind, NodeKind::Model(_));
                    n.kind = kind.clone();
                    n.name = name.clone();
                    if !same || n.scale.is_animated() || height.is_some() {
                        n.scale = fit.scale;
                    }
                }
            });
        }
        Goal::Texture(..) | Goal::Sky(_) => {}
    }
}

/// Draws the tab.
pub fn show(app: &mut App, ui: &mut Ui) {
    let mut st = std::mem::take(&mut app.scene3d);
    body(app, &mut st, ui);
    app.scene3d = st;
}

fn body(app: &mut App, st: &mut State, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let pass = ctx.cumulative_pass_nr();
    let entering = st.last_pass == 0 || pass > st.last_pass + 1;
    if entering {
        st.clock.seen = None;
    }
    st.last_pass = pass;
    st.workshop.start(&app.config, &ctx);
    take_dropped(app, st, &ctx);
    app.sync();
    let now = choose(app, st, entering);
    if now != st.scene {
        st.scene = now;
        st.selected = None;
        st.clock = Clock::default();
        st.lanes = Default::default();
    }
    let p = app.editor.snapshot();
    let g = GAP as i8;
    let Some(sc) = st.scene.filter(|_| !st.creating).and_then(|i| p.scene(i)) else {
        st.clock.free = None;
        egui::CentralPanel::no_frame()
            .frame(
                Frame::new()
                    .outer_margin(Margin { left: g, right: g, top: 0, bottom: g })
                    .fill(theme::PANEL)
                    .corner_radius(10),
            )
            .show(ui, |ui| start::show(app, st, ui));
        return;
    };
    if st.selected.is_some_and(|n| sc.node(n).is_none()) {
        st.selected = None;
    }
    tick(app, st, &ctx, &p, sc);
    let full = ui.available_rect_before_wrap();
    let size = super::remembered(
        app,
        ui,
        "scene3d animator",
        "scene3d animator",
        true,
        (full.height() * 0.27).clamp(176.0, 250.0),
    );
    Panel::bottom("scene3d animator")
        .resizable(true)
        .show_separator_line(false)
        .default_size(size)
        .size_range(150.0..=(full.height() - 260.0).max(160.0))
        .frame(
            Frame::new()
                .outer_margin(Margin { left: g, right: g, top: g / 2, bottom: g })
                .fill(theme::PANEL)
                .corner_radius(10),
        )
        .show(ui, |ui| animator::show(app, st, ui, &p, sc));
    let side = |l, r| {
        Frame::new()
            .outer_margin(Margin { left: l, right: r, top: 0, bottom: g / 2 })
            .fill(theme::PANEL)
            .corner_radius(10)
    };
    let size = super::remembered(
        app,
        ui,
        "scene3d tree",
        "scene3d tree",
        false,
        (full.width() * 0.17).clamp(230.0, 280.0),
    );
    Panel::left("scene3d tree")
        .resizable(true)
        .show_separator_line(false)
        .default_size(size)
        .size_range(210.0..=420.0)
        .frame(side(g, g / 2))
        .show(ui, |ui| tree::show(app, st, ui, &p, sc));
    let size = super::remembered(
        app,
        ui,
        "scene3d props",
        "scene3d props",
        false,
        (full.width() * 0.22).clamp(310.0, 350.0),
    );
    Panel::right("scene3d props")
        .resizable(true)
        .show_separator_line(false)
        .default_size(size)
        .size_range(296.0..=460.0)
        .frame(side(g / 2, g))
        .show(ui, |ui| props::show(app, st, ui, &p, sc));
    let c = Frame::new()
        .outer_margin(Margin { left: g / 2, right: g / 2, top: 0, bottom: g / 2 })
        .fill(theme::PANEL)
        .corner_radius(10);
    egui::CentralPanel::no_frame().frame(c).show(ui, |ui| view::show(app, st, ui, sc.id));
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod checks {
    use super::*;
    #[test]
    fn every_text_of_the_tab_exists() {
        let src = [
            include_str!("mod.rs"),
            include_str!("animator.rs"),
            include_str!("props.rs"),
            include_str!("start.rs"),
            include_str!("tree.rs"),
            include_str!("view.rs"),
            include_str!("templates.rs"),
            include_str!("motions.rs"),
            include_str!("looks.rs"),
        ];
        let mut missing = vec![];
        for f in src {
            let f = f.split("#[cfg(test)]").next().unwrap_or(f);
            for part in f.split("s(\"").skip(1) {
                let k = part.split('"').next().unwrap_or("");
                if k.contains('.')
                    && !k.contains('{')
                    && !k.contains(' ')
                    && !crate::i18n::has(&format!("scene3d.{k}"))
                {
                    missing.push(k.to_owned());
                }
            }
            for (mark, pre) in [("edit(app, ", "undo."), ("edit_once(app, ", "undo.")] {
                for part in f.split(mark).skip(1) {
                    if let Some(k) = part
                        .split('"')
                        .nth(1)
                        .filter(|k| k.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
                        && !crate::i18n::has(&format!("scene3d.{pre}{k}"))
                    {
                        missing.push(format!("{pre}{k}"));
                    }
                }
            }
        }
        for x in templates::Template::ALL {
            for k in [x.name(), x.hint()] {
                if k.starts_with("scene3d.") {
                    missing.push(k.into());
                }
            }
        }
        for x in
            templates::Thing::SHAPES.iter().chain(&templates::Thing::SPECIAL).chain(&templates::Thing::LIGHTS)
        {
            for k in [x.name(), x.hint()] {
                if k.starts_with("scene3d.") {
                    missing.push(k.into());
                }
            }
        }
        for k in [None, Some(NodeKind::Empty)] {
            for m in motions::Motion::for_kind(k.as_ref()) {
                for k in [m.name(), m.hint()] {
                    if k.starts_with("scene3d.") {
                        missing.push(k.into());
                    }
                }
            }
        }
        for x in looks::Look::ALL {
            if x.name().starts_with("scene3d.") {
                missing.push(x.name().into());
            }
        }
        for x in looks::Ambient::ALL {
            if x.name().starts_with("scene3d.") {
                missing.push(x.name().into());
            }
        }
        missing.sort();
        missing.dedup();
        assert!(missing.is_empty(), "{missing:#?}");
    }
    #[test]
    fn recording_keeps_where_it_was_before() {
        let s = Time::from_secs;
        let mut a = Animated::from(1.0f32);
        set(&mut a, s(2.0), 5.0, None);
        assert!(!a.is_animated() && a.base == 5.0);
        set(&mut a, s(2.0), 8.0, Some(s(0.0)));
        assert_eq!((a.at(s(0.0)), a.at(s(2.0)), a.keys.len()), (5.0, 8.0, 2));
        // More changes at the same instant belong to the same key.
        set(&mut a, s(2.0), 9.0, Some(s(0.0)));
        assert_eq!((a.at(s(2.0)), a.keys.len()), (9.0, 2));
        let mut b = Animated::from(1.0f32);
        set(&mut b, s(2.0), 3.0, Some(s(2.0)));
        assert_eq!(b.keys.len(), 1);
    }
    #[test]
    fn putting_in_the_world_respects_the_parent() {
        let mut sc = Scene3D::new("x");
        let p = sc.add(Node::new("p", NodeKind::Empty).at(Vec3::X).rotated(Vec3::new(0.0, 90.0, 0.0)));
        let c = sc.camera.unwrap();
        sc.set_parent(c, Some(p));
        let q = Quat::from_rotation_y(0.3);
        put_in_world(&mut sc, c, Vec3::new(4.0, 5.0, 6.0), q, Time::ZERO, None);
        let (m, _) = sc.active_camera(Time::ZERO).unwrap();
        assert!(m.w_axis.truncate().distance(Vec3::new(4.0, 5.0, 6.0)) < 1e-3);
        assert!((m.transform_vector3(Vec3::NEG_Z) - q * Vec3::NEG_Z).length() < 1e-3);
    }
}
