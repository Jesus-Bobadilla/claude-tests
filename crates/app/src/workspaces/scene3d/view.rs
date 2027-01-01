//! The big picture of the scene: looking around, choosing things and moving them with handles.
use super::{State as Tab, clock, edit, put_in_world, s, set, start, templates, tree};
use crate::{
    app::App,
    i18n::number,
    theme::{self, icon},
    widgets,
};
use egui::{
    Color32, CursorIcon, Painter, PointerButton, Pos2, Rect, RichText, Role, Sense, Stroke, Ui, WidgetInfo,
    pos2, vec2,
};
use glam::{Vec2, Vec3};
use std::{sync::Arc, time::Instant};
use ve_core::*;
use ve_gpu::GpuImage;
use ve_scene3d::{
    Aabb, EditorOverlay, OrbitCamera, SceneRenderer, SceneView, ViewCamera,
    gizmo::{self, Handle, Mode, Space},
};

/// Sides to look from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Front,
    Right,
    Top,
    Corner,
}
impl Side {
    const ALL: [Side; 4] = [Side::Front, Side::Right, Side::Top, Side::Corner];
    fn name(self) -> &'static str {
        s(match self {
            Self::Front => "side.front",
            Self::Right => "side.right",
            Self::Top => "side.top",
            Self::Corner => "side.corner",
        })
    }
    fn angles(self) -> (f32, f32) {
        match self {
            Self::Front => (0.0, 0.0),
            Self::Right => (90.0, 0.0),
            Self::Top => (0.0, 89.9),
            Self::Corner => (35.0, 22.0),
        }
    }
}

/// What the pointer is doing with the view.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Nav {
    Orbit,
    Pan,
}
#[derive(Clone, Debug)]
struct Drag {
    drag: gizmo::Drag,
    mode: Mode,
    before: Node,
}

/// State of the view.
pub struct State {
    /// Looking around freely instead of through the camera of the scene.
    pub free: bool,
    pub orbit: OrbitCamera,
    /// What the handles do.
    pub mode: Mode,
    local: bool,
    /// Steps without holding any key.
    magnet: bool,
    /// Looking around moves the camera of the scene.
    move_camera: bool,
    framed: Option<SceneId>,
    drag: Option<Drag>,
    nav: Option<Nav>,
    moved: Option<Instant>,
    picture: Picture,
}
impl Default for State {
    fn default() -> Self {
        Self {
            free: false,
            orbit: OrbitCamera { yaw: 35.0, pitch: 22.0, ..Default::default() },
            mode: Mode::Move,
            local: false,
            magnet: false,
            move_camera: false,
            framed: None,
            drag: None,
            nav: None,
            moved: None,
            picture: Picture::default(),
        }
    }
}
impl State {
    /// Turns the free view to a side.
    pub fn look_from(&mut self, side: Side) {
        (self.orbit.yaw, self.orbit.pitch) = side.angles();
        self.free = true;
        self.moved = None;
    }
}

/// The last picture, and how long the GPU takes to make them. There is never more than one on its way.
#[derive(Default)]
struct Picture {
    shown: Option<GpuImage>,
    /// The same, as the engine gave it.
    made: Option<GpuImage>,
    blend: super::shots::Blend,
    scene: Option<SceneId>,
    work: Arc<parking_lot::Mutex<Work>>,
}
#[derive(Default)]
struct Work {
    since: Option<Instant>,
    /// Nanoseconds for each pixel, smoothed.
    cost: f32,
}

/// Part of the full resolution that keeps the movement fluid, in a few steps so that sizes do not dance.
fn quality(cost: f32, pixels: f32) -> f32 {
    const BUDGET: f32 = 45e6;
    let k = (BUDGET / (cost * pixels).max(1.0)).sqrt();
    [1.0, 0.75, 0.5, 0.35].into_iter().find(|q| *q <= k).unwrap_or(0.25)
}

/// The place of the picture, and the questions about it.
#[derive(Clone, Copy)]
struct Map {
    rect: Rect,
    scene: SceneId,
    time: Time,
    camera: Option<ViewCamera>,
    overlay: EditorOverlay,
}
impl Map {
    fn size(&self) -> (u32, u32) {
        (self.rect.width().max(1.0) as u32, self.rect.height().max(1.0) as u32)
    }
    fn to(&self, p: Vec2) -> Pos2 {
        self.rect.min + vec2(p.x, p.y)
    }
    fn from(&self, p: Pos2) -> Vec2 {
        let d = p - self.rect.min;
        Vec2::new(d.x, d.y)
    }
    fn ask<R>(&self, app: &mut App, f: impl FnOnce(&mut SceneRenderer, &SceneView) -> R) -> Option<R> {
        app.sync();
        app.engine.with_scene(self.scene, self.time, self.size(), self.camera, |r, v| {
            f(r, &SceneView { editor: Some(self.overlay), ..*v })
        })
    }
}

/// Box of what is worth looking at: a huge floor does not count unless it is all there is.
fn interesting(app: &mut App, sc: &Scene3D, only: Option<NodeId>, t: Time) -> Aabb {
    app.sync();
    let p = app.editor.snapshot();
    let r = app.engine.models();
    if only.is_some() {
        let b = r.bounds(&p, sc, only, t);
        if !b.is_empty() {
            return b;
        }
        // Lights, cameras and groups have no body.
        let c = only.map_or(Vec3::ZERO, |n| sc.world_matrix(n, t).w_axis.truncate());
        return Aabb::of([c - 0.6, c + 0.6]);
    }
    let all: Vec<Aabb> = sc
        .nodes
        .iter()
        .filter(|n| matches!(n.kind, NodeKind::Shape { .. } | NodeKind::Model(_)))
        .map(|n| r.bounds(&p, sc, Some(n.id), t))
        .filter(|b| !b.is_empty())
        .collect();
    let small = all.iter().filter(|b| b.size().max_element() < 8.0).fold(Aabb::EMPTY, |a, b| a.union(*b));
    if !small.is_empty() {
        small
    } else if all.is_empty() {
        Aabb::of([Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 1.5, 1.0)])
    } else {
        all.into_iter().fold(Aabb::EMPTY, Aabb::union)
    }
}
/// Walls and floors: dragging the picture must not carry them away.
fn scenery(app: &mut App, sc: &Scene3D, n: NodeId, t: Time) -> bool {
    interesting(app, sc, Some(n), t).size().max_element() > 8.0
}
fn ready(app: &mut App, st: &mut Tab, ctx: &egui::Context, p: &Project, sc: &Scene3D) -> bool {
    // All of them are asked for, so that they are read at the same time.
    sc.nodes
        .iter()
        .filter_map(|n| if let NodeKind::Model(m) = &n.kind { p.media(m.media) } else { None })
        .map(|m| st.model(app, Some(ctx), &m.path).is_some())
        .fold(true, |a, b| a & b)
}

/// Brings the selected object, or everything, into view. Through the camera of the scene it moves that camera.
pub fn frame(app: &mut App, st: &mut Tab, sc: &Scene3D) {
    let t = st.clock.time;
    let b = interesting(app, sc, st.selected, t);
    if st.view.free {
        st.view.orbit.frame(b);
    } else {
        let Some((mut o, cam)) = camera_orbit(sc, st.selected, t) else { return };
        if st.selected == Some(cam) {
            return;
        }
        o.frame(b);
        write_camera(app, st, sc, cam, &o);
        app.editor.commit();
    }
}
/// Gives up the drag of a handle. Returns whether there was one.
pub fn cancel(app: &mut App, st: &mut Tab) -> bool {
    let (Some(d), Some(id)) = (st.view.drag.take(), st.scene) else { return false };
    edit(app, id, "move", "handle", |x| {
        if let Some(n) = x.node_mut(d.before.id) {
            *n = d.before;
        }
    });
    app.editor.commit();
    true
}

/// The camera of the scene as if it turned around what it looks at.
fn camera_orbit(sc: &Scene3D, selected: Option<NodeId>, t: Time) -> Option<(OrbitCamera, NodeId)> {
    let (m, c) = sc.active_camera(t)?;
    let (eye, back) = (m.w_axis.truncate(), m.z_axis.truncate());
    let of = |n: NodeId| sc.world_matrix(n, t).w_axis.truncate();
    let depth = |p: Vec3| (eye - p).dot(back);
    let id = sc.camera?;
    let things: Vec<Vec3> = sc
        .nodes
        .iter()
        .filter(|n| matches!(n.kind, NodeKind::Shape { .. } | NodeKind::Model(_)))
        .map(|n| of(n.id))
        .collect();
    let d = c
        .look_at
        .or(selected.filter(|n| *n != id))
        .map(|n| depth(of(n)))
        .filter(|d| *d > 0.1)
        .unwrap_or_else(|| {
            if things.is_empty() {
                4.0
            } else {
                things.iter().map(|p| depth(*p)).sum::<f32>() / things.len() as f32
            }
        })
        .clamp(0.5, 100.0);
    Some((
        OrbitCamera {
            target: eye - back * d,
            distance: d,
            yaw: back.x.atan2(back.z).to_degrees(),
            pitch: back.y.clamp(-1.0, 1.0).asin().to_degrees(),
            fov: c.fov.at(t),
        },
        id,
    ))
}
fn write_camera(app: &mut App, st: &Tab, sc: &Scene3D, cam: NodeId, o: &OrbitCamera) {
    let m = o.to_view().cam_to_world;
    let (_, turn, at) = m.to_scale_rotation_translation();
    let (t, rec) = (st.clock.time, st.recording());
    edit(app, sc.id, "camera", "camera", |x| put_in_world(x, cam, at, turn, t, rec));
}
/// Makes the camera of the scene see what the free view sees.
pub fn use_view(app: &mut App, st: &mut Tab, sc: &Scene3D, cam: NodeId) {
    let (fov, now) = (st.view.orbit.fov, st.clock.time);
    // It has to be seen like this all the time, not only now, unless a movement is being recorded.
    if st.recording().is_none() {
        edit(app, sc.id, "camera", "camera", |x| super::animator::freeze(x, cam, now));
    }
    write_camera(app, st, sc, cam, &st.view.orbit);
    edit(app, sc.id, "camera", "camera", |x| {
        // It would go on looking at something else.
        if let Some(Node { kind: NodeKind::Camera(c), .. }) = x.node_mut(cam) {
            c.look_at = None;
            if !c.fov.is_animated() {
                c.fov = fov.into();
            }
        }
        x.camera = Some(cam);
    });
    app.editor.commit();
    st.view.free = false;
}

fn navigate(app: &mut App, st: &mut Tab, sc: &Scene3D, f: impl Fn(&mut OrbitCamera)) {
    st.view.moved = Some(Instant::now());
    if st.view.free {
        f(&mut st.view.orbit);
        return;
    }
    if !st.view.move_camera {
        return;
    }
    if let Some((mut o, cam)) = camera_orbit(sc, st.selected, st.clock.time) {
        f(&mut o);
        write_camera(app, st, sc, cam, &o);
    }
}

pub fn show(app: &mut App, st: &mut Tab, ui: &mut Ui, id: SceneId) {
    let full = ui.max_rect();
    let bar = Rect::from_min_size(full.min, vec2(full.width(), 48.0));
    let area = Rect::from_min_max(pos2(full.left(), bar.bottom()), full.max);
    // What changed in the other panels in this same frame is already seen here.
    let p = app.editor.snapshot();
    let Some(sc) = p.scene(id) else { return };
    let ctx = ui.ctx().clone();
    let clip = clock::clip_of(&p, id, app.playhead);
    top(st, ui, bar);
    let loaded = ready(app, st, &ctx, &p, sc);
    if loaded && st.view.framed != Some(id) {
        st.view.framed = Some(id);
        let b = interesting(app, sc, None, st.clock.time);
        st.view.orbit = OrbitCamera { yaw: 35.0, pitch: 22.0, ..Default::default() };
        st.view.orbit.frame(b);
    }

    let playing = app.engine.is_playing() || st.clock.free.is_some();
    let rect = if st.view.free {
        area.shrink(2.0)
    } else {
        let q = &p.seq().settings;
        let (w, h) = (q.width.max(1) as f32, q.height.max(1) as f32);
        let fit = area.shrink2(vec2(10.0, 6.0));
        let k = (fit.width() / w).min(fit.height() / h).max(0.01);
        Rect::from_center_size(fit.center(), vec2(w, h) * k)
    };
    let ppp = ctx.pixels_per_point();
    let rect = Rect::from_min_size(((rect.min.to_vec2() * ppp).round() / ppp).to_pos2(), rect.size());
    let overlay = EditorOverlay {
        grid: st.view.free,
        selected: st.selected.filter(|_| !playing),
        show_helpers: st.view.free,
    };
    let m = Map {
        rect,
        scene: id,
        time: st.clock.time,
        camera: st.view.free.then(|| st.view.orbit.to_view()),
        overlay,
    };
    let resp = ui.interact(area, ui.scope_id().with("3d view"), Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, s("view.picture")));

    let ink = ui.painter_at(area.expand2(vec2(0.0, 2.0)).intersect(ui.clip_rect()));
    ink.rect_filled(area, widgets::round(10), theme::mix(theme::PANEL, theme::SUNKEN, 0.6));
    if st.view.free {
        start::gradient(&ink, rect, Color32::from_rgb(0x2E, 0x35, 0x43), Color32::from_rgb(0x17, 0x1A, 0x21));
    } else {
        ink.rect_filled(rect, 0.0, Color32::BLACK);
        if clip.is_none() {
            squares(&ink, rect);
        }
    }
    if loaded {
        draw(app, st, ui, &m, clip.is_some(), playing);
    }
    if let (Some(img), Some(rs)) = (&st.view.picture.shown, app.render_state.clone())
        && st.view.picture.scene == Some(id)
    {
        let tex = app.pictures.preview(&rs, img);
        ink.image(tex, rect, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    }
    if !loaded {
        note(&ink, area.center(), &format!("{}  {}", icon::HOURGLASS, s("view.loading")));
    }

    pointer(app, st, ui, &resp, &ink, &m, sc, playing);
    menu(app, st, &resp, &m, sc);
    buttons(app, st, ui, area, sc);
    if clip.is_none() {
        lonely(app, st, ui, area, id);
    }
}

/// Asks for a picture when the last one is not the one wanted and no other is on its way.
fn draw(app: &mut App, st: &mut Tab, ui: &Ui, m: &Map, over: bool, playing: bool) {
    let Some(rs) = app.render_state.clone() else { return };
    let ctx = ui.ctx();
    let _ = rs.device.poll(wgpu::PollType::Poll);
    let (since, cost) = {
        let w = st.view.picture.work.lock();
        (w.since, w.cost)
    };
    let moving = playing
        || st.view.drag.is_some()
        || st.view.nav.is_some()
        || st.view.moved.is_some_and(|t| t.elapsed().as_millis() < 300)
        || ui.input(|i| i.pointer.any_down());
    if st.view.moved.is_some() && moving {
        ctx.request_repaint_after_secs(0.31);
    }
    if since.is_some() {
        ctx.request_repaint_after_secs(0.02);
        return;
    }
    app.sync();
    let ppp = ctx.pixels_per_point();
    let (w, h) = (m.rect.width() * ppp, m.rect.height() * ppp);
    // More than this is not noticed while editing.
    let cap = (1920.0 * 1080.0 / (w * h)).sqrt().min(1.0);
    let k = cap * if moving { quality(cost, w * h * cap * cap) } else { 1.0 };
    let even = |v: f32| ((v * k / 2.0).round() as u32 * 2).max(2);
    let size = (even(w), even(h));
    let Some(img) = app.engine.scene_preview(
        m.scene,
        m.time,
        size,
        m.camera,
        (!playing).then_some(m.overlay),
        over && !st.view.free,
    ) else {
        return;
    };
    let pic = &mut st.view.picture;
    let new = pic.made.as_ref().is_none_or(|x| x.texture != img.texture);
    pic.scene = Some(m.scene);
    if new {
        pic.shown = Some(pic.blend.apply(app.engine.gpu(), &img));
        pic.made = Some(img);
    }
    if new {
        let (work, wake) = (st.view.picture.work.clone(), ctx.clone());
        let begun = Instant::now();
        work.lock().since = Some(begun);
        let pixels = (size.0 * size.1) as f32;
        rs.queue.on_submitted_work_done(move || {
            let mut w = work.lock();
            let c = begun.elapsed().as_nanos() as f32 / pixels;
            w.cost = if w.cost == 0.0 { c } else { w.cost * 0.6 + c * 0.4 };
            w.since = None;
            drop(w);
            wake.request_repaint();
        });
        ctx.request_repaint_after_secs(0.02);
    } else if app.engine.scene_pending() {
        ctx.request_repaint_after_secs(0.05);
    }
}

/// Grey squares that mean "nothing behind".
fn squares(ink: &Painter, r: Rect) {
    ink.rect_filled(r, 0.0, Color32::from_rgb(0x1E, 0x21, 0x29));
    let n = 16.0;
    let (w, h) = ((r.width() / n).ceil() as i32, (r.height() / n).ceil() as i32);
    for y in 0..h {
        for x in (y % 2..w).step_by(2) {
            ink.rect_filled(
                Rect::from_min_size(r.min + vec2(x as f32, y as f32) * n, vec2(n, n)).intersect(r),
                0.0,
                Color32::from_rgb(0x25, 0x29, 0x32),
            );
        }
    }
}
fn note(ink: &Painter, at: Pos2, text: &str) {
    let g = ink.layout_no_wrap(text.to_owned(), theme::medium(13.5), theme::TEXT);
    let r = Rect::from_center_size(at, g.size() + vec2(28.0, 18.0));
    ink.rect_filled(r, 10.0, Color32::from_black_alpha(200));
    ink.galley(r.center() - g.size() * 0.5, g, theme::TEXT);
}
fn say(ink: &Painter, at: Pos2, text: &str) {
    let g = ink.layout_no_wrap(text.to_owned(), theme::medium(12.5), theme::TEXT);
    let r = Rect::from_min_size(at + vec2(18.0, 16.0), g.size() + vec2(14.0, 8.0));
    ink.rect_filled(r, 6.0, Color32::from_black_alpha(200));
    ink.galley(r.min + vec2(7.0, 4.0), g, theme::TEXT);
}

/// The object a click means: the whole group first, and its parts when the group is already chosen.
pub(super) fn meant(sc: &Scene3D, hit: NodeId, selected: Option<NodeId>) -> NodeId {
    let mut top = hit;
    for _ in 0..sc.nodes.len() {
        match sc
            .node(top)
            .and_then(|n| n.parent)
            .filter(|p| sc.node(*p).is_some_and(|n| matches!(n.kind, NodeKind::Empty)))
        {
            Some(p) => top = p,
            None => break,
        }
    }
    if selected.is_some_and(|x| sc.is_ancestor(top, x)) { hit } else { top }
}

/// Step of the handles while a key is held. `coarse` is the one of Ctrl.
pub(super) fn step(mode: Mode, coarse: bool) -> f32 {
    match (mode, coarse) {
        (Mode::Move, true) => 0.25,
        (Mode::Move, false) => 0.05,
        (Mode::Rotate, true) => 15.0,
        (Mode::Rotate, false) => 5.0,
        (Mode::Scale, true) => 0.25,
        (Mode::Scale, false) => 0.05,
    }
}

#[allow(clippy::too_many_arguments)]
fn pointer(
    app: &mut App,
    st: &mut Tab,
    ui: &Ui,
    resp: &egui::Response,
    ink: &Painter,
    m: &Map,
    sc: &Scene3D,
    playing: bool,
) {
    let (mods, origin, latest, down) =
        ui.input(|i| (i.modifiers, i.pointer.press_origin(), i.pointer.latest_pos(), i.pointer.any_down()));
    let space = if st.view.local { Space::Local } else { Space::World };
    // Looking around with the wheel, or with two fingers.
    if resp.contains_pointer() && (st.view.free || st.view.move_camera) {
        let pinch = ui.input(|i| i.zoom_delta());
        if pinch != 1.0 {
            navigate(app, st, sc, |o| o.zoom(pinch.ln() * 7.0));
        }
        let wheel: Vec<_> = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|e| {
                    if let egui::Event::MouseWheel { unit, delta, source, modifiers, .. } = e {
                        Some((*unit, *delta, *source, *modifiers))
                    } else {
                        None
                    }
                })
                .collect()
        });
        for (unit, d, source, k) in wheel {
            if k.command {
                continue;
            }
            let fingers = unit == egui::MouseWheelUnit::Point && source != egui::MouseWheelSource::Wheel;
            if fingers {
                navigate(app, st, sc, |o| {
                    if k.shift {
                        o.pan(Vec2::new(d.x, d.y), m.rect.height())
                    } else {
                        o.orbit(Vec2::new(d.x, d.y))
                    }
                });
            } else {
                let n = if unit == egui::MouseWheelUnit::Point { d.y / 50.0 } else { d.y };
                navigate(app, st, sc, |o| o.zoom(n));
            }
        }
    }
    if playing {
        // A click on something stops and selects it.
        if resp.clicked()
            && let Some(q) = resp.interact_pointer_pos()
        {
            super::stop(app, st);
            choose(app, st, m, sc, q);
        }
        return;
    }
    // A handle being dragged.
    if let Some(mut d) = st.view.drag.take() {
        if let (true, Some(q)) = (down, latest) {
            let snap = if mods.command != st.view.magnet {
                Some(step(d.mode, true))
            } else if mods.shift {
                Some(step(d.mode, false))
            } else {
                None
            };
            if let Some(l) = m.ask(app, |_, v| d.drag.update(v, m.from(q), snap)) {
                let (t, rec, mode) = (st.clock.time, st.recording(), d.mode);
                edit(
                    app,
                    sc.id,
                    match mode {
                        Mode::Move => "move",
                        Mode::Rotate => "turn",
                        Mode::Scale => "size",
                    },
                    "handle",
                    |x| {
                        if let Some(n) = x.node_mut(d.before.id) {
                            match mode {
                                Mode::Move => set(&mut n.position, t, l.position, rec),
                                Mode::Rotate => set(&mut n.rotation, t, l.rotation, rec),
                                Mode::Scale => set(&mut n.scale, t, l.scale, rec),
                            }
                        }
                    },
                );
                let (a, b) = (d.before.clone(), l);
                let deg = |v: Vec3| {
                    let d = v - a.rotation.at(t);
                    d.to_array().into_iter().fold(0.0f32, |m, x| if x.abs() > m.abs() { x } else { m })
                };
                say(
                    ink,
                    q,
                    &match mode {
                        Mode::Move => {
                            let v = b.position - a.position.at(t);
                            let l: Vec<String> = [("axis.x", v.x), ("axis.y", v.y), ("axis.z", v.z)]
                                .into_iter()
                                .filter(|a| a.1.abs() >= 0.005)
                                .map(|(k, v)| format!("{} {} m", s(k), number(v as f64, 2)))
                                .collect();
                            if l.is_empty() { "0 m".into() } else { l.join("   ") }
                        }
                        Mode::Rotate => format!("{}°", number(deg(b.rotation) as f64, 0)),
                        Mode::Scale => {
                            let (v, w) = (b.scale, a.scale.at(t));
                            let k = (v / w)
                                .to_array()
                                .into_iter()
                                .fold(1.0f32, |m, x| if (x - 1.0).abs() > (m - 1.0).abs() { x } else { m });
                            format!("{} %", number(k as f64 * 100.0, 0))
                        }
                    },
                );
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            }
            st.view.drag = Some(d);
        } else {
            app.editor.commit();
            st.view.moved = Some(Instant::now());
        }
    }
    // Looking around with the buttons of the mouse.
    if let Some(n) = st.view.nav {
        if down {
            let d = ui.input(|i| i.pointer.delta());
            if d != egui::Vec2::ZERO {
                let h = m.rect.height();
                navigate(app, st, sc, |o| match n {
                    Nav::Orbit => o.orbit(Vec2::new(d.x, d.y)),
                    Nav::Pan => o.pan(Vec2::new(d.x, d.y), h),
                });
            }
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else {
            st.view.nav = None;
            app.editor.commit();
        }
    }
    let list = st
        .selected
        .and_then(|n| m.ask(app, |_, v| gizmo::shapes(v, n, st.view.mode, space)))
        .unwrap_or_default();
    let over = latest
        .filter(|q| resp.contains_pointer() && m.rect.contains(*q))
        .filter(|_| st.view.drag.is_none() && st.view.nav.is_none())
        .and_then(|q| gizmo::hit(&list, m.from(q)));
    if over.is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::Grab);
    }
    if st.view.nav.is_none() {
        handles(ink, m, &list, over);
    }

    if resp.drag_started()
        && st.view.drag.is_none()
        && let Some(o) = origin
    {
        let primary = resp.drag_started_by(PointerButton::Primary);
        let grabbed = if primary { gizmo::hit(&list, m.from(o)) } else { None };
        let mut take = st.selected.zip(grabbed).map(|(n, h)| (n, st.view.mode, h));
        // Through the camera there is nothing to turn around: things are taken directly, as in the edit tab.
        if take.is_none()
            && primary
            && !st.view.free
            && !st.view.move_camera
            && let Some(h) = pick(app, m, sc, o)
            && !scenery(app, sc, h.node, m.time)
        {
            let n = meant(sc, h.node, st.selected);
            let n = st.selected.filter(|x| sc.is_ancestor(*x, h.node)).unwrap_or(n);
            st.selected = Some(n);
            take = Some((n, Mode::Move, Handle::Center));
        }
        if let Some((n, mode, h)) = take {
            if let (Some(Some(drag)), Some(before)) =
                (m.ask(app, |_, v| gizmo::Drag::start(v, n, mode, space, h, m.from(o))), sc.node(n))
            {
                st.view.drag = Some(Drag { drag, mode, before: before.clone() });
                ui.ctx().request_repaint();
            }
        } else if st.view.free || st.view.move_camera {
            st.view.nav = Some(if primary && !mods.shift { Nav::Orbit } else { Nav::Pan });
        } else if primary {
            app.toasts.info(s("view.locked"));
        }
    } else if resp.double_clicked()
        && let Some(q) = resp.interact_pointer_pos()
    {
        choose(app, st, m, sc, q);
        if st.view.free && st.selected.is_some() {
            frame(app, st, sc);
        }
    } else if resp.clicked()
        && over.is_none()
        && let Some(q) = resp.interact_pointer_pos()
    {
        choose(app, st, m, sc, q);
    }
}
/// What is seen at a place. The floor of the shadows is invisible: it is chosen in the list.
fn pick(app: &mut App, m: &Map, sc: &Scene3D, q: Pos2) -> Option<ve_scene3d::PickHit> {
    if !m.rect.contains(q) {
        return None;
    }
    m.ask(app, |r, v| r.pick(v, m.from(q)))
        .flatten()
        .filter(|h| !sc.node(h.node).is_some_and(|n| matches!(n.kind, NodeKind::ShadowCatcher { .. })))
}
fn choose(app: &mut App, st: &mut Tab, m: &Map, sc: &Scene3D, q: Pos2) {
    let hit = pick(app, m, sc, q);
    if let Some(h) = hit {
        let i = h.material;
        st.material = i;
    }
    st.selected = hit.map(|h| meant(sc, h.node, st.selected));
    st.lanes = Default::default();
}

fn handles(ink: &Painter, m: &Map, list: &[gizmo::GizmoShape], over: Option<Handle>) {
    for g in list {
        let on = over == Some(g.handle);
        let c = if on { theme::KEY } else { Color32::from_rgb(g.color[0], g.color[1], g.color[2]) };
        let pts: Vec<Pos2> = g.points.iter().map(|p| m.to(*p)).collect();
        if pts.len() < 2 {
            continue;
        }
        if g.filled {
            let plane = matches!(g.handle, Handle::Plane(_));
            let edge =
                if plane { Stroke::new(1.0, c) } else { Stroke::new(1.0, Color32::from_black_alpha(120)) };
            ink.add(egui::Shape::convex_polygon(
                pts,
                if plane { c.gamma_multiply(if on { 0.6 } else { 0.35 }) } else { c },
                edge,
            ));
        } else {
            // A dark border keeps them in sight over any picture.
            for (w, c) in [
                (g.width + 2.0, Color32::from_black_alpha(90)),
                (if on { g.width + 1.5 } else { g.width }, c),
            ] {
                ink.add(if g.closed {
                    egui::Shape::closed_line(pts.clone(), Stroke::new(w, c))
                } else {
                    egui::Shape::line(pts.clone(), Stroke::new(w, c))
                });
            }
        }
    }
}

/// Options of what is under the pointer.
fn menu(app: &mut App, st: &mut Tab, resp: &egui::Response, m: &Map, sc: &Scene3D) {
    if resp.secondary_clicked()
        && let Some(q) = resp.interact_pointer_pos()
        && let Some(h) = pick(app, m, sc, q)
        && st.selected.is_none_or(|x| !sc.is_ancestor(x, h.node))
    {
        st.selected = Some(meant(sc, h.node, None));
    }
    resp.context_menu(|ui| match st.selected {
        Some(n) => tree::node_menu(app, st, ui, sc, n),
        None => {
            if widgets::menu_item(ui, icon::CORNERS_OUT, s("view.frame"), "F").clicked() {
                frame(app, st, sc);
                ui.close();
            }
        }
    });
}

/// The strip above the picture.
fn top(st: &mut Tab, ui: &mut Ui, r: Rect) {
    let narrow = r.width() < 640.0;
    let w = if narrow { 250.0 } else { 310.0 };
    let left = Rect::from_min_size(r.min + vec2(10.0, 9.0), vec2(w, 30.0));
    let before = st.view.free;
    ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
        if let Some(v) = widgets::segmented(
            ui,
            st.view.free,
            &[
                (false, s(if narrow { "view.over.short" } else { "view.over" }), s("view.over.tip")),
                (true, s("view.free"), s("view.free.tip")),
            ],
        ) {
            st.view.free = v;
        }
    });
    if before != st.view.free {
        st.view.moved = Some(Instant::now());
    }
    let right = Rect::from_min_max(pos2(left.right() + 8.0, r.top()), r.max - vec2(10.0, 0.0));
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(right).layout(egui::Layout::right_to_left(egui::Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            if widgets::icon_toggle(ui, icon::MAGNET, s("tool.magnet"), st.view.magnet, 32.0).clicked() {
                st.view.magnet ^= true;
            }
            if widgets::icon_toggle(
                ui,
                icon::GLOBE_SIMPLE,
                s(if st.view.local { "tool.world" } else { "tool.local" }),
                st.view.local,
                32.0,
            )
            .clicked()
            {
                st.view.local ^= true;
            }
            let (l, _) = ui.allocate_exact_size(vec2(9.0, 22.0), Sense::hover());
            ui.painter().vline(l.center().x, l.y_range(), Stroke::new(1.0, theme::BORDER));
            let words = ui.available_width() > 300.0;
            for (mode, ic, name, tip) in [
                (Mode::Scale, icon::RESIZE, "tool.scale", "tool.scale.tip"),
                (Mode::Rotate, icon::ARROW_CLOCKWISE, "tool.rotate", "tool.rotate.tip"),
                (Mode::Move, icon::ARROWS_OUT_CARDINAL, "tool.move", "tool.move.tip"),
            ] {
                let on = st.view.mode == mode;
                if !words {
                    if widgets::icon_toggle(ui, ic, s(tip), on, 32.0).clicked() {
                        st.view.mode = mode;
                    }
                    continue;
                }
                let c = if on { theme::ACCENT } else { theme::TEXT_DIM };
                let b = ui.add(
                    egui::Button::new(
                        RichText::new(format!("{ic}  {}", s(name))).font(theme::medium(13.0)).color(c),
                    )
                    .fill(if on { theme::ACCENT_SOFT } else { Color32::TRANSPARENT })
                    .min_size(vec2(0.0, 32.0)),
                );
                if b.on_hover_text(s(tip)).clicked() {
                    st.view.mode = mode;
                }
            }
        },
    );
}

/// Behind what is written over the picture.
const CHIP: Color32 = Color32::from_rgba_premultiplied(0x15, 0x17, 0x1D, 228);

/// Buttons over the picture, for who does not use the mouse wheel or the keys.
fn buttons(app: &mut App, st: &mut Tab, ui: &mut Ui, area: Rect, sc: &Scene3D) {
    let chip = |ui: &mut Ui, r: Rect, f: &mut dyn FnMut(&mut Ui)| {
        ui.painter().rect_filled(r, 9.0, CHIP);
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(r.shrink2(vec2(4.0, 2.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                f(ui)
            },
        );
    };
    let y = area.bottom() - 46.0;
    if st.view.free {
        let r = Rect::from_min_size(pos2(area.right() - 12.0 - 102.0, y), vec2(102.0, 34.0));
        chip(ui, r, &mut |ui| {
            if widgets::icon_button(ui, icon::MINUS, s("view.zoom_out")).clicked() {
                navigate(app, st, sc, |o| o.zoom(-2.0));
            }
            if widgets::icon_button(ui, icon::PLUS, s("view.zoom_in")).clicked() {
                navigate(app, st, sc, |o| o.zoom(2.0));
            }
            if widgets::icon_button(ui, icon::CORNERS_OUT, s("view.frame.tip")).clicked() {
                frame(app, st, sc);
            }
        });
        let w = 262.0;
        let r = Rect::from_min_size(pos2(r.left() - 8.0 - w, y), vec2(w, 34.0));
        chip(ui, r, &mut |ui| {
            for (i, v) in Side::ALL.into_iter().enumerate() {
                let on = (st.view.orbit.yaw, st.view.orbit.pitch) == v.angles();
                let b = egui::Button::new(RichText::new(v.name()).font(theme::medium(12.5)).color(if on {
                    theme::ACCENT
                } else {
                    theme::TEXT_DIM
                }))
                .fill(if on { theme::ACCENT_SOFT } else { Color32::TRANSPARENT })
                .min_size(vec2(62.0, 28.0));
                if ui
                    .add(b)
                    .on_hover_text(crate::i18n::tf("scene3d.side.tip", &[("key", &(i + 1).to_string())]))
                    .clicked()
                {
                    st.view.look_from(v);
                }
            }
        });
        if area.width() > 820.0 {
            let g =
                ui.painter().layout_no_wrap(s("view.help").to_owned(), theme::regular(12.0), theme::TEXT_DIM);
            let r = Rect::from_min_size(pos2(area.left() + 12.0, y), vec2(g.size().x + 24.0, 34.0));
            ui.painter().rect_filled(r, 9.0, CHIP);
            ui.painter().galley(pos2(r.left() + 12.0, r.center().y - g.size().y * 0.5), g, theme::TEXT_DIM);
        }
        let cam = st
            .selected
            .filter(|n| sc.node(*n).is_some_and(|n| matches!(n.kind, NodeKind::Camera(_))))
            .or(sc.camera);
        if let Some(c) = cam {
            let r =
                Rect::from_min_size(pos2(area.right() - 12.0 - 214.0, area.top() + 10.0), vec2(214.0, 34.0));
            let mut go = false;
            chip(ui, r, &mut |ui| {
                go = ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("{}  {}", icon::VIDEO_CAMERA, s("camera.use_view")))
                                .font(theme::medium(12.5)),
                        )
                        .fill(Color32::TRANSPARENT)
                        .min_size(vec2(206.0, 28.0)),
                    )
                    .on_hover_text(s("camera.use_view.tip"))
                    .clicked()
            });
            if go {
                use_view(app, st, sc, c);
            }
        }
    } else if sc.camera.is_some() {
        let r = Rect::from_min_size(
            pos2(area.left() + 14.0, y),
            vec2(if st.view.move_camera { 268.0 } else { 168.0 }, 34.0),
        );
        chip(ui, r, &mut |ui| {
            let on = st.view.move_camera;
            let b = egui::Button::new(
                RichText::new(format!("{}  {}", icon::VIDEO_CAMERA, s("camera.move")))
                    .font(theme::medium(12.5))
                    .color(if on { theme::ACCENT } else { theme::TEXT }),
            )
            .fill(if on { theme::ACCENT_SOFT } else { Color32::TRANSPARENT })
            .min_size(vec2(160.0, 28.0));
            if ui.add(b).on_hover_text(s("camera.move.tip")).clicked() {
                st.view.move_camera ^= true;
            }
            if on {
                if widgets::icon_button(ui, icon::MINUS, s("view.zoom_out")).clicked() {
                    navigate(app, st, sc, |o| o.zoom(-1.0));
                    app.editor.commit();
                }
                if widgets::icon_button(ui, icon::PLUS, s("view.zoom_in")).clicked() {
                    navigate(app, st, sc, |o| o.zoom(1.0));
                    app.editor.commit();
                }
                if widgets::icon_button(ui, icon::CORNERS_OUT, s("view.frame.camera")).clicked() {
                    frame(app, st, sc);
                }
            }
        });
    }
}

/// The scene is not in the video yet: says so, with the button that puts it there.
fn lonely(app: &mut App, st: &mut Tab, ui: &mut Ui, area: Rect, id: SceneId) {
    let r = Rect::from_min_size(
        pos2(area.left() + 12.0, area.top() + 10.0),
        vec2((area.width() - 250.0).clamp(240.0, 440.0), 40.0),
    );
    ui.painter().rect_filled(r, 10.0, Color32::from_rgba_unmultiplied(0x17, 0x1A, 0x20, 235));
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(r.shrink2(vec2(12.0, 5.0)))
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
        |ui| {
            let b = ui.add(
                egui::Button::new(
                    RichText::new(s("lonely.place")).font(theme::semibold(12.5)).color(theme::ON_ACCENT),
                )
                .fill(theme::ACCENT)
                .min_size(vec2(0.0, 28.0)),
            );
            if b.on_hover_text(s("lonely.place.tip")).clicked() {
                let at = app.playhead;
                match app.edit("scene3d.undo.place", |p| templates::place(p, id, at)) {
                    Ok(_) => {
                        st.clock = Default::default();
                        app.toasts.success(s("created"))
                    }
                    Err(e) => app.toasts.error(e.to_string()),
                }
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("{}  {}", icon::INFO, s("lonely")))
                            .size(12.5)
                            .color(theme::TEXT),
                    )
                    .truncate(),
                )
            });
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slow_computers_get_smaller_pictures_while_moving() {
        let px = 1280.0 * 720.0;
        assert_eq!(quality(0.0, px), 1.0);
        assert_eq!(quality(20.0, px), 1.0);
        // A second for each picture, as without a graphics card.
        assert_eq!(quality(1e9 / px, px), 0.25);
        assert_eq!(quality(150.0, px), 0.5);
    }
    #[test]
    fn a_click_takes_the_group_and_another_one_its_part() {
        let (sc, g) = templates::Template::Product.build(None);
        let g = g.unwrap();
        let part = sc.nodes.iter().find(|n| n.parent == Some(g)).unwrap().id;
        assert_eq!(meant(&sc, part, None), g);
        assert_eq!(meant(&sc, part, Some(g)), part);
        let other = sc.nodes.iter().filter(|n| n.parent == Some(g)).nth(1).unwrap().id;
        assert_eq!(meant(&sc, other, Some(part)), other);
    }
    #[test]
    fn the_camera_as_an_orbit_is_the_same_camera() {
        for x in templates::Template::ALL {
            let (sc, sel) = x.build(None);
            let (o, id) = camera_orbit(&sc, sel, Time::ZERO).unwrap();
            assert_eq!(Some(id), sc.camera);
            assert!(
                o.to_view().cam_to_world.abs_diff_eq(sc.active_camera(Time::ZERO).unwrap().0, 1e-3),
                "{x:?}"
            );
        }
    }
}
