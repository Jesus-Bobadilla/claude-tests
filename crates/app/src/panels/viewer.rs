//! The picture, its controls and the handles to change clips directly on it.
use crate::{
    app::App,
    geometry::{self, ClipQuad},
    i18n::{self, t, tf},
    library::Item,
    shortcuts::Command,
    theme::{self, icon},
    widgets,
};
use egui::{
    Align2, Color32, CursorIcon, DragAndDrop, Painter, Pos2, Rect, RichText, Role, Sense, Stroke, StrokeKind,
    Ui, WidgetInfo, pos2, vec2,
};
use glam::Vec2;
use ve_core::*;

/// Which handles are shown over the selected clip.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    /// Move, scale and turn.
    #[default]
    Transform,
    /// Cut the sides.
    Crop,
    /// Shape of this mask.
    Mask(usize),
}

/// State of the viewer.
pub struct State {
    /// Handles shown.
    pub mode: Mode,
    /// Text being written over the picture.
    pub editing_text: Option<ClipId>,
    /// Where the picture was drawn in the last frame.
    pub picture: Rect,
    /// Part of the full resolution used to draw: 1, 0.5 or 0.25.
    pub quality: f32,
    focus: bool,
    /// Screen pixels per sequence pixel, or as big as possible.
    zoom: Option<f32>,
    pan: egui::Vec2,
    drag: Option<Drag>,
    typing_time: Option<String>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            mode: Mode::Transform,
            editing_text: None,
            picture: Rect::ZERO,
            quality: 1.0,
            focus: false,
            zoom: None,
            pan: egui::Vec2::ZERO,
            drag: None,
            typing_time: None,
        }
    }
}
impl State {
    /// Starts writing in a text clip.
    pub fn edit_text(&mut self, id: ClipId) {
        self.editing_text = Some(id);
        self.focus = true;
    }
}

/// What is being done with the pointer. Everything is measured from how it was at the beginning.
#[derive(Clone, Debug)]
enum Act {
    Move,
    /// Direction of the handle, -1..=1 in each axis.
    Scale(Vec2),
    Rotate,
    Crop(Vec2),
    MaskMove,
    MaskScale(Vec2),
    MaskRotate,
    MaskPoint(usize),
}
#[derive(Clone, Debug)]
struct Drag {
    act: Act,
    from: Vec2,
    clips: Vec<Clip>,
    quad: ClipQuad,
}

/// Conversion between the canvas and the screen.
#[derive(Clone, Copy)]
struct Map {
    pic: Rect,
    k: f32,
}
impl Map {
    fn to(&self, v: Vec2) -> Pos2 {
        self.pic.min + vec2(v.x, v.y) * self.k
    }
    fn from(&self, p: Pos2) -> Vec2 {
        let d = (p - self.pic.min) / self.k;
        Vec2::new(d.x, d.y)
    }
}

/// Draws the viewer.
pub fn show(app: &mut App, ui: &mut Ui) {
    let full = ui.available_rect_before_wrap();
    let bar = Rect::from_min_max(pos2(full.left(), full.bottom() - 46.0), full.max);
    let area = Rect::from_min_max(full.min, pos2(full.right(), bar.top()));
    picture(app, ui, area);
    transport(app, ui, bar);
}

fn picture(app: &mut App, ui: &mut Ui, area: Rect) {
    app.sync();
    let p = app.editor.snapshot();
    let seq = p.seq();
    let canvas = Vec2::new(seq.settings.width.max(1) as f32, seq.settings.height.max(1) as f32);
    let resp = ui.interact(area, ui.scope_id().with("picture"), Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, t("viewer.picture")));
    let fit = area.shrink(12.0);
    let best = (fit.width() / canvas.x).min(fit.height() / canvas.y).max(0.01);
    if resp.contains_pointer() {
        let (pinch, wheel) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta()));
        if pinch != 1.0 {
            let k = (app.viewer.zoom.unwrap_or(best) * pinch).clamp(best * 0.5, 8.0);
            app.viewer.zoom = (k > best * 1.02).then_some(k);
        } else if app.viewer.zoom.is_some() {
            app.viewer.pan += wheel;
        }
        if resp.dragged_by(egui::PointerButton::Middle) {
            app.viewer.pan += resp.drag_delta();
        }
    }
    let k = app.viewer.zoom.unwrap_or(best);
    let size = vec2(canvas.x, canvas.y) * k;
    let room = ((size - fit.size()) * 0.5).max(egui::Vec2::ZERO);
    app.viewer.pan =
        if app.viewer.zoom.is_none() { egui::Vec2::ZERO } else { app.viewer.pan.clamp(-room, room) };
    let ppp = ui.ctx().pixels_per_point();
    let min = ((fit.center() + app.viewer.pan - size * 0.5) * ppp).round() / ppp;
    let m = Map { pic: Rect::from_min_size(min, size), k };
    app.viewer.picture = m.pic;
    let ink = ui.painter_at(area.expand2(vec2(0.0, 2.0)).intersect(ui.clip_rect()));
    ink.rect_filled(area, widgets::round(10), theme::mix(theme::PANEL, theme::SUNKEN, 0.6));
    ink.rect_filled(m.pic, 0.0, Color32::BLACK);

    if let Some(rs) = app.render_state.clone() {
        // More pixels than the sequence has would be wasted work.
        let s = (ppp * k).min(1.0) * app.viewer.quality;
        let even = |v: f32| ((v * s / 2.0).round() as u32 * 2).max(2);
        if let Some(img) = app.engine.preview((even(canvas.x), even(canvas.y))) {
            let id = app.pictures.preview(&rs, &img);
            ink.image(id, m.pic, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        }
    }
    if app.settings.safe_area {
        safe_area(&ink, m.pic);
    }
    if seq.clips().next().is_none() {
        empty(app, ui, m.pic, p.media.is_empty());
    }
    drop_target(app, ui, area, &ink);
    handles(app, ui, &p, &resp, &ink, m, canvas);
    if app.viewer.editing_text.is_some() {
        write(app, ui, &p, m);
    }
}

fn empty(app: &mut App, ui: &mut Ui, r: Rect, nothing: bool) {
    let c = r.center() - vec2(0.0, 26.0);
    let p = ui.painter();
    p.text(
        c - vec2(0.0, 34.0),
        Align2::CENTER_CENTER,
        if nothing { icon::DOWNLOAD_SIMPLE } else { icon::ARROW_FAT_LINE_DOWN },
        theme::regular(44.0),
        theme::ACCENT,
    );
    p.text(
        c + vec2(0.0, 14.0),
        Align2::CENTER_CENTER,
        t(if nothing { "viewer.empty.title" } else { "viewer.empty.next" }),
        theme::semibold(18.0),
        theme::TEXT,
    );
    p.text(
        c + vec2(0.0, 40.0),
        Align2::CENTER_CENTER,
        t(if nothing { "viewer.empty.hint" } else { "viewer.empty.next.hint" }),
        theme::regular(13.0),
        theme::TEXT_DIM,
    );
    if nothing {
        let b = Rect::from_center_size(c + vec2(0.0, 82.0), vec2(190.0, 38.0));
        if ui
            .scope_builder(
                egui::UiBuilder::new()
                    .max_rect(b)
                    .layout(egui::Layout::centered_and_justified(egui::Direction::LeftToRight)),
                |ui| {
                    widgets::primary(ui, &format!("{}  {}", icon::FOLDER_OPEN, t("media.import")))
                        .on_hover_text(app.keys.tip(Command::Import))
                        .clicked()
                },
            )
            .inner
        {
            app.ask_import(&ui.ctx().clone());
        }
    }
}

fn safe_area(ink: &Painter, r: Rect) {
    let c = Color32::from_white_alpha(110);
    for k in [0.05, 0.1] {
        ink.rect_stroke(r.shrink2(r.size() * k), 2.0, Stroke::new(1.0, c), StrokeKind::Middle);
    }
    let m = r.center();
    for d in [vec2(9.0, 0.0), vec2(0.0, 9.0)] {
        ink.line_segment([m - d, m + d], Stroke::new(1.0, c));
    }
}

/// Leaving something on the picture adds it at the playhead.
fn drop_target(app: &mut App, ui: &Ui, area: Rect, ink: &Painter) {
    let Some(item) = DragAndDrop::payload::<Item>(ui.ctx()) else { return };
    if !ui.ctx().pointer_latest_pos().is_some_and(|p| area.contains(p)) {
        return;
    }
    ink.rect(
        area.shrink(3.0),
        9.0,
        theme::ACCENT.gamma_multiply(0.1),
        Stroke::new(2.0, theme::ACCENT),
        StrokeKind::Inside,
    );
    if ui.input(|i| i.pointer.any_released()) {
        app.add(&item);
        DragAndDrop::clear_payload(ui.ctx());
    }
}

fn line(ink: &Painter, a: Pos2, b: Pos2) {
    ink.line_segment([a, b], Stroke::new(3.0, Color32::from_black_alpha(90)));
    ink.line_segment([a, b], Stroke::new(1.5, theme::ACCENT));
}
fn outline(ink: &Painter, c: [Pos2; 4]) {
    for i in 0..4 {
        line(ink, c[i], c[(i + 1) % 4]);
    }
}
fn knob(ink: &Painter, p: Pos2, on: bool) {
    ink.circle(
        p,
        if on { 7.0 } else { 5.5 },
        if on { theme::ACCENT } else { Color32::WHITE },
        Stroke::new(1.5, if on { Color32::WHITE } else { theme::ACCENT }),
    );
}
fn bar(ink: &Painter, p: Pos2, dir: egui::Vec2, on: bool) {
    let d = dir.normalized() * 9.0;
    ink.line_segment([p - d, p + d], Stroke::new(8.0, Color32::from_black_alpha(90)));
    ink.line_segment([p - d, p + d], Stroke::new(5.0, if on { theme::ACCENT } else { Color32::WHITE }));
}

/// Corners and middles of the sides, as directions.
const SIDES: [Vec2; 8] = [
    Vec2::new(-1.0, -1.0),
    Vec2::new(1.0, -1.0),
    Vec2::new(1.0, 1.0),
    Vec2::new(-1.0, 1.0),
    Vec2::new(0.0, -1.0),
    Vec2::new(1.0, 0.0),
    Vec2::new(0.0, 1.0),
    Vec2::new(-1.0, 0.0),
];
/// Point of a quadrilateral in a direction.
fn on_quad(c: &[Vec2; 4], d: Vec2) -> Vec2 {
    let (u, v) = ((d.x + 1.0) * 0.5, (d.y + 1.0) * 0.5);
    c[0] + (c[1] - c[0]) * u + (c[3] - c[0]) * v
}
/// Point above a shape to turn it.
fn rotor(m: Map, c: &[Vec2; 4]) -> Pos2 {
    let (top, mid) = (m.to(on_quad(c, Vec2::new(0.0, -1.0))), m.to(on_quad(c, Vec2::ZERO)));
    let d = top - mid;
    // A flat shape has no direction.
    top + if d.length() > 0.5 { d.normalized() } else { vec2(0.0, -1.0) } * 26.0
}
fn cursor_for(c: &[Vec2; 4], d: Vec2) -> CursorIcon {
    let v = on_quad(c, d) - on_quad(c, Vec2::ZERO);
    let a = v.y.atan2(v.x).to_degrees().rem_euclid(180.0);
    match a {
        22.5..67.5 => CursorIcon::ResizeNwSe,
        67.5..112.5 => CursorIcon::ResizeVertical,
        112.5..157.5 => CursorIcon::ResizeNeSw,
        _ => CursorIcon::ResizeHorizontal,
    }
}

/// Corners of a mask, in fractions of the picture.
fn mask_corners(k: &Mask, q: &ClipQuad, at: Time) -> [Vec2; 4] {
    let (c, s, r) = (k.center.at(at), k.size.at(at) * 0.5, k.rotation.at(at).to_radians());
    let rot = Vec2::from_angle(r);
    // It turns in picture pixels, not in fractions.
    [Vec2::new(-1.0, -1.0), Vec2::new(1.0, -1.0), Vec2::new(1.0, 1.0), Vec2::new(-1.0, 1.0)]
        .map(|d| q.from_fraction(c + rot.rotate(d * s * q.size) / q.size))
}
fn mask_outline(k: &Mask, q: &ClipQuad, at: Time) -> Vec<Vec2> {
    let c = mask_corners(k, q, at);
    match &k.shape {
        MaskShape::Rect => c.to_vec(),
        MaskShape::Ellipse => {
            (0..48).map(|i| on_quad(&c, Vec2::from_angle(i as f32 / 48.0 * std::f32::consts::TAU))).collect()
        }
        MaskShape::Polygon(v) => v.iter().map(|p| q.from_fraction(*p)).collect(),
    }
}

fn handles(app: &mut App, ui: &Ui, p: &Project, resp: &egui::Response, ink: &Painter, m: Map, canvas: Vec2) {
    let seq = p.seq();
    let t = app.shown();
    let pos = ui.ctx().pointer_latest_pos().filter(|_| resp.contains_pointer() || app.viewer.drag.is_some());
    let mods = ui.input(|i| i.modifiers);
    if let Some(d) = app.viewer.drag.clone() {
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            app.edit_merged("undo.picture", "viewer", |p| {
                for c in &d.clips {
                    if let Some(x) = p.seq_mut().clip_mut(c.id) {
                        *x = c.clone();
                    }
                }
            });
            app.editor.commit();
            app.viewer.drag = None;
            return;
        }
        if let Some(pos) = pos {
            act(app, ui, ink, m, canvas, &d, pos, mods);
        }
        if !ui.input(|i| i.pointer.any_down()) {
            app.viewer.drag = None;
            app.editor.commit();
        }
    }
    if app.engine.is_playing() && app.viewer.drag.is_none() {
        // Handles would dance over the picture. A click selects what it hits.
        if resp.clicked()
            && let Some(q) = resp.interact_pointer_pos()
        {
            app.pause();
            pick(app, p, t, m.from(q), mods);
        }
        return;
    }
    let p = app.editor.snapshot();
    let seq = if p.seq().id == seq.id { p.seq() } else { seq };
    let here: Vec<&Clip> = app
        .sel
        .clips
        .iter()
        .filter_map(|c| seq.clip(*c))
        .filter(|c| {
            c.contains(t)
                && !matches!(c.source, Source::Adjustment)
                && seq.track_of(c.id).is_some_and(|k| k.kind == TrackKind::Video && !k.locked && !k.muted)
        })
        .collect();
    let quads: Vec<ClipQuad> = here.iter().map(|c| geometry::clip_quad(&p, seq, c, t)).collect();
    if here.is_empty() && matches!(app.viewer.mode, Mode::Mask(_)) || here.len() > 1 {
        app.viewer.mode = Mode::Transform;
    }
    if let Mode::Mask(i) = app.viewer.mode
        && here.first().is_none_or(|c| c.masks.len() <= i)
    {
        app.viewer.mode = Mode::Transform;
    }

    let near = |a: Pos2, r: f32| pos.is_some_and(|p| p.distance(a) < r);
    let mut over: Option<(Act, CursorIcon)> = None;
    let busy = app.viewer.editing_text.is_some();
    if let ([c], [q]) = (&here[..], &quads[..])
        && !busy
    {
        let at = c.local(t);
        match app.viewer.mode {
            Mode::Transform => {
                outline(ink, q.corners.map(|v| m.to(v)));
                let turn = rotor(m, &q.corners);
                line(ink, m.to(on_quad(&q.corners, Vec2::new(0.0, -1.0))), turn);
                if near(turn, 11.0) {
                    over = Some((Act::Rotate, CursorIcon::Grab));
                }
                ink.circle(
                    turn,
                    9.0,
                    if over.is_some() { theme::ACCENT } else { Color32::WHITE },
                    Stroke::new(1.5, theme::ACCENT),
                );
                ink.text(
                    turn,
                    Align2::CENTER_CENTER,
                    icon::ARROW_CLOCKWISE,
                    theme::regular(12.0),
                    if over.is_some() { Color32::WHITE } else { theme::ON_ACCENT },
                );
                let long = m
                    .to(q.corners[0])
                    .distance(m.to(q.corners[1]))
                    .min(m.to(q.corners[0]).distance(m.to(q.corners[3])))
                    > 60.0;
                for d in SIDES {
                    let side = d.x == 0.0 || d.y == 0.0;
                    if side && !long {
                        continue;
                    }
                    let a = m.to(on_quad(&q.corners, d));
                    let on = over.is_none() && near(a, 11.0);
                    if on {
                        over = Some((Act::Scale(d), cursor_for(&q.corners, d)));
                    }
                    if side {
                        let v = on_quad(&q.corners, Vec2::new(d.y, d.x))
                            - on_quad(&q.corners, -Vec2::new(d.y, d.x));
                        bar(ink, a, vec2(v.x, v.y), on);
                    } else {
                        knob(ink, a, on);
                    }
                }
                if over.is_none() && pos.is_some_and(|x| q.contains(m.from(x))) {
                    over = Some((Act::Move, CursorIcon::Move));
                }
            }
            Mode::Crop => {
                // What is cut stays visible as a shade.
                let (a, b) = (q.full_corners.map(|v| m.to(v)), q.corners.map(|v| m.to(v)));
                for i in 0..4 {
                    let j = (i + 1) % 4;
                    ink.add(egui::Shape::convex_polygon(
                        vec![a[i], a[j], b[j], b[i]],
                        Color32::from_black_alpha(150),
                        Stroke::NONE,
                    ));
                }
                outline(ink, b);
                for d in SIDES {
                    let a = m.to(on_quad(&q.corners, d));
                    let on = over.is_none() && near(a, 12.0);
                    if on {
                        over = Some((Act::Crop(d), cursor_for(&q.corners, d)));
                    }
                    let (x, y) = (q.corners[1] - q.corners[0], q.corners[3] - q.corners[0]);
                    if d.y != 0.0 && (d.x == 0.0) {
                        bar(ink, a, vec2(x.x, x.y), on);
                    } else if d.x != 0.0 && d.y == 0.0 {
                        bar(ink, a, vec2(y.x, y.y), on);
                    } else {
                        knob(ink, a, on);
                    }
                }
                if over.is_none() && pos.is_some_and(|x| q.contains(m.from(x))) {
                    over = Some((Act::Move, CursorIcon::Move));
                }
            }
            Mode::Mask(i) => {
                let k = &c.masks[i];
                let pts = mask_outline(k, q, at);
                for (a, b) in pts.iter().zip(pts.iter().cycle().skip(1)) {
                    line(ink, m.to(*a), m.to(*b));
                }
                if let MaskShape::Polygon(_) = k.shape {
                    for (n, v) in pts.iter().enumerate() {
                        let on = over.is_none() && near(m.to(*v), 11.0);
                        if on {
                            over = Some((Act::MaskPoint(n), CursorIcon::Grab));
                        }
                        knob(ink, m.to(*v), on);
                    }
                    if over.is_none() && pos.is_some_and(|x| inside(&pts, m.from(x))) {
                        over = Some((Act::MaskMove, CursorIcon::Move));
                    }
                } else {
                    let cs = mask_corners(k, q, at);
                    let turn = rotor(m, &cs);
                    line(ink, m.to(on_quad(&cs, Vec2::new(0.0, -1.0))), turn);
                    if near(turn, 11.0) {
                        over = Some((Act::MaskRotate, CursorIcon::Grab));
                    }
                    knob(ink, turn, over.is_some());
                    for d in SIDES {
                        let a = m.to(on_quad(&cs, d));
                        let on = over.is_none() && near(a, 11.0);
                        if on {
                            over = Some((Act::MaskScale(d), cursor_for(&cs, d)));
                        }
                        knob(ink, a, on);
                    }
                    if over.is_none() && pos.is_some_and(|x| inside(&cs, m.from(x))) {
                        over = Some((Act::MaskMove, CursorIcon::Move));
                    }
                }
            }
        }
    } else if !busy {
        for q in &quads {
            outline(ink, q.corners.map(|v| m.to(v)));
        }
        if pos.is_some_and(|x| quads.iter().any(|q| q.contains(m.from(x)))) {
            over = Some((Act::Move, CursorIcon::Move));
        }
    }
    if app.viewer.drag.is_some() {
        return;
    }
    if let Some((_, c)) = &over {
        ui.ctx().set_cursor_icon(*c);
    }

    if resp.drag_started_by(egui::PointerButton::Primary)
        && let Some(o) = ui.input(|i| i.pointer.press_origin())
    {
        // Taking a clip that was not selected selects it and moves it in the same gesture.
        let (mut act, mut clips) = (over.map(|o| o.0), here.iter().map(|c| (*c).clone()).collect::<Vec<_>>());
        if act.is_none()
            && !busy
            && let Some(id) = geometry::clip_at_point(&p, seq, t, m.from(o))
            && let Some(c) = seq.clip(id)
        {
            app.select(&[id]);
            act = Some(Act::Move);
            clips = vec![c.clone()];
        }
        if let Some(act) = act
            && let Some(c) = clips.first()
        {
            let quad = geometry::clip_quad(&p, seq, c, t);
            app.viewer.drag = Some(Drag { act, from: m.from(o), clips, quad });
        }
    } else if resp.double_clicked()
        && let Some(o) = resp.interact_pointer_pos()
    {
        if let (Mode::Mask(i), [c], [q]) = (app.viewer.mode, &here[..], &quads[..])
            && let MaskShape::Polygon(_) = c.masks[i].shape
        {
            polygon_point(app, c.id, i, q, m.from(o), m.k);
        } else if let Some(id) = geometry::clip_at_point(&p, seq, t, m.from(o)) {
            app.select(&[id]);
            match seq.clip(id).map(|c| &c.source) {
                Some(Source::Text(_)) => app.viewer.edit_text(id),
                Some(Source::Scene(_)) => app.workspace = crate::workspaces::Workspace::Scene3d,
                _ => {}
            }
        }
    } else if resp.clicked()
        && over.as_ref().is_none_or(|o| matches!(o.0, Act::Move))
        && let Some(o) = resp.interact_pointer_pos()
        && !matches!(app.viewer.mode, Mode::Mask(_))
    {
        pick(app, &p, t, m.from(o), mods);
    }
}

fn inside(pts: &[Vec2], p: Vec2) -> bool {
    let mut odd = false;
    for (a, b) in pts.iter().zip(pts.iter().cycle().skip(1)) {
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            odd = !odd;
        }
    }
    odd
}

fn pick(app: &mut App, p: &Project, t: Time, at: Vec2, mods: egui::Modifiers) {
    match geometry::clip_at_point(p, p.seq(), t, at) {
        Some(id) if mods.shift || mods.command => {
            let mut all = app.sel.clips.clone();
            if all.contains(&id) {
                all.retain(|x| *x != id);
            } else {
                all.push(id);
            }
            app.select(&all);
        }
        Some(id) => app.select(&[id]),
        None => app.sel = Default::default(),
    }
}

/// Adds a corner to a free mask, or removes the one that is there.
fn polygon_point(app: &mut App, id: ClipId, i: usize, q: &ClipQuad, at: Vec2, k: f32) {
    app.edit("undo.mask", |p| {
        let Some(MaskShape::Polygon(v)) =
            p.seq_mut().clip_mut(id).and_then(|c| c.masks.get_mut(i)).map(|m| &mut m.shape)
        else {
            return;
        };
        if let Some(n) = v.iter().position(|x| q.from_fraction(*x).distance(at) * k < 11.0) {
            if v.len() > 3 {
                v.remove(n);
            }
            return;
        }
        let Some(f) = q.to_fraction(at) else { return };
        // Between the two corners whose side is closest.
        let far = |a: Vec2, b: Vec2| {
            let d = b - a;
            let u = ((at - a).dot(d) / d.length_squared().max(1e-6)).clamp(0.0, 1.0);
            (a + d * u).distance(at)
        };
        let n = (0..v.len()).min_by(|a, b| {
            let g = |i: usize| far(q.from_fraction(v[i]), q.from_fraction(v[(i + 1) % v.len()]));
            g(*a).total_cmp(&g(*b))
        });
        if let Some(n) = n {
            v.insert(n + 1, f);
        }
    });
}

fn guides(ink: &Painter, m: Map, list: &[(bool, f32)]) {
    for (vertical, v) in list {
        if *vertical {
            let x = m.to(Vec2::new(*v, 0.0)).x;
            ink.vline(x, m.pic.y_range(), Stroke::new(1.5, theme::GUIDE));
        } else {
            let y = m.to(Vec2::new(0.0, *v)).y;
            ink.hline(m.pic.x_range(), y, Stroke::new(1.5, theme::GUIDE));
        }
    }
}
fn say(ink: &Painter, at: Pos2, s: &str) {
    let g = ink.layout_no_wrap(s.to_owned(), theme::medium(12.0), theme::TEXT);
    let r = Rect::from_min_size(at + vec2(16.0, 14.0), g.size() + vec2(14.0, 8.0));
    ink.rect_filled(r, 6.0, Color32::from_black_alpha(190));
    ink.galley(r.min + vec2(7.0, 4.0), g, theme::TEXT);
}
/// Angle that sticks to 45° steps, or to 15° ones with `step`.
fn stick_angle(a: f32, step: bool) -> f32 {
    if step {
        return (a / 15.0).round() * 15.0;
    }
    let n = (a / 45.0).round() * 45.0;
    if (a - n).abs() < 3.0 { n } else { (a * 10.0).round() / 10.0 }
}

fn act(
    app: &mut App,
    ui: &Ui,
    ink: &Painter,
    m: Map,
    canvas: Vec2,
    d: &Drag,
    pos: Pos2,
    mods: egui::Modifiers,
) {
    let t = app.shown();
    let (now, q) = (m.from(pos), &d.quad);
    let snap = app.settings.snapping && !mods.command;
    let Some(main) = d.clips.first() else { return };
    let at = main.local(t);
    let inv = |v: Vec2| q.to_fraction(v);
    let mut set = |f: &dyn Fn(&mut Clip, &Clip, Time)| {
        app.edit_merged("undo.picture", "viewer", |p| {
            for c in &d.clips {
                if let Some(x) = p.seq_mut().clip_mut(c.id) {
                    let k = c.local(t);
                    *x = c.clone();
                    f(x, c, k);
                }
            }
        })
    };
    match &d.act {
        Act::Move => {
            let mut by = now - d.from;
            // Shift keeps it in one direction.
            if mods.shift {
                if by.x.abs() > by.y.abs() { by.y = 0.0 } else { by.x = 0.0 }
            }
            if snap {
                let (fix, g) = geometry::snap_move(&q.corners.map(|c| c + by), canvas, 8.0 / m.k);
                let fix = if mods.shift {
                    fix * Vec2::new((by.x != 0.0) as u8 as f32, (by.y != 0.0) as u8 as f32)
                } else {
                    fix
                };
                by += fix;
                guides(ink, m, &g);
            }
            set(&|x, c, k| x.transform.position.set_at(k, (c.transform.position.at(k) + by).round()));
            ui.ctx().set_cursor_icon(CursorIcon::Move);
        }
        Act::Scale(dir) => {
            let axes = glam::Mat2::from_angle(-main.transform.rotation.at(at).to_radians());
            let (a, b) = (axes * (d.from - q.pivot), axes * (now - q.pivot));
            let ratio = |i: usize| if a[i].abs() > 1e-3 { b[i] / a[i] } else { 1.0 };
            let corner = dir.x != 0.0 && dir.y != 0.0;
            let k = if corner && !mods.shift {
                Vec2::splat(a.dot(b) / a.length_squared().max(1e-3))
            } else if corner {
                Vec2::new(ratio(0), ratio(1))
            } else if dir.x != 0.0 {
                Vec2::new(ratio(0), 1.0)
            } else {
                Vec2::new(1.0, ratio(1))
            };
            let k = k.max(Vec2::splat(0.01));
            let new = |v: Vec2| {
                let n = v * k;
                if snap && corner && !mods.shift && v.x.abs() == v.y.abs() && (n.x.abs() - 1.0).abs() < 0.015
                {
                    n.signum()
                } else {
                    (n * 1000.0).round() / 1000.0
                }
            };
            set(&|x, c, k| x.transform.scale.set_at(k, new(c.transform.scale.at(k))));
            let n = new(main.transform.scale.at(at));
            let pc = |v: f32| format!("{} %", i18n::number(v as f64 * 100.0, 0));
            say(
                ink,
                pos,
                &if (n.x - n.y).abs() < 1e-3 { pc(n.x) } else { format!("{} × {}", pc(n.x), pc(n.y)) },
            );
            ui.ctx().set_cursor_icon(cursor_for(&q.corners, *dir));
        }
        Act::Rotate => {
            let by = ((now - q.pivot).to_angle() - (d.from - q.pivot).to_angle()).to_degrees();
            let by = (by + 180.0).rem_euclid(360.0) - 180.0;
            set(&|x, c, k| {
                x.transform.rotation.set_at(k, stick_angle(c.transform.rotation.at(k) + by, mods.shift))
            });
            say(
                ink,
                pos,
                &format!(
                    "{}°",
                    i18n::number(stick_angle(main.transform.rotation.at(at) + by, mods.shift) as f64, 1)
                ),
            );
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
        Act::Crop(dir) => {
            let (Some(a), Some(b)) = (inv(d.from), inv(now)) else { return };
            let by = b - a;
            set(&|x, c, k| {
                let mut v = c.transform.crop.at(k);
                if dir.x < 0.0 {
                    v[0] = (v[0] + by.x).clamp(0.0, 0.99 - v[2]);
                }
                if dir.x > 0.0 {
                    v[2] = (v[2] - by.x).clamp(0.0, 0.99 - v[0]);
                }
                if dir.y < 0.0 {
                    v[1] = (v[1] + by.y).clamp(0.0, 0.99 - v[3]);
                }
                if dir.y > 0.0 {
                    v[3] = (v[3] - by.y).clamp(0.0, 0.99 - v[1]);
                }
                x.transform.crop.set_at(k, v);
            });
            ui.ctx().set_cursor_icon(cursor_for(&q.corners, *dir));
        }
        Act::MaskMove | Act::MaskScale(_) | Act::MaskRotate | Act::MaskPoint(_) => {
            let (Mode::Mask(i), Some(a), Some(b)) = (app.viewer.mode, inv(d.from), inv(now)) else { return };
            let Some(k0) = main.masks.get(i) else { return };
            let c0 = k0.center.at(at);
            let act = d.act.clone();
            let id = main.id;
            let base = main.clone();
            app.edit_merged("undo.mask", "viewer", |p| {
                let Some(x) = p.seq_mut().clip_mut(id) else { return };
                *x = base;
                let Some(k) = x.masks.get_mut(i) else { return };
                let turn = |v: Vec2, deg: f32| Vec2::from_angle(deg.to_radians()).rotate(v * q.size);
                match act {
                    Act::MaskMove => {
                        if let MaskShape::Polygon(v) = &mut k.shape {
                            for x in v {
                                *x += b - a;
                            }
                        } else {
                            k.center.set_at(at, c0 + b - a);
                        }
                    }
                    Act::MaskPoint(n) => {
                        if let MaskShape::Polygon(v) = &mut k.shape
                            && let Some(x) = v.get_mut(n)
                        {
                            *x = b;
                        }
                    }
                    Act::MaskScale(dir) => {
                        let (r, s) = (k.rotation.at(at), k.size.at(at));
                        let half = (turn(b - c0, -r) / q.size).abs() * 2.0;
                        let mut n = Vec2::new(
                            if dir.x != 0.0 { half.x } else { s.x },
                            if dir.y != 0.0 { half.y } else { s.y },
                        );
                        // Shift keeps the proportions.
                        if mods.shift && dir.x != 0.0 && dir.y != 0.0 {
                            n = s * (n / s.max(Vec2::splat(1e-3))).max_element();
                        }
                        k.size.set_at(at, n.max(Vec2::splat(0.01)));
                    }
                    _ => {
                        let g = |v: Vec2| (v * q.size).to_angle();
                        k.rotation.set_at(
                            at,
                            stick_angle(k.rotation.at(at) + (g(b - c0) - g(a - c0)).to_degrees(), mods.shift),
                        );
                    }
                }
            });
        }
    }
}

/// Writing directly over the picture.
fn write(app: &mut App, ui: &mut Ui, p: &Project, m: Map) {
    let Some(id) = app.viewer.editing_text else { return };
    let (Some(c), now) = (p.seq().clip(id), app.shown()) else {
        app.viewer.editing_text = None;
        return;
    };
    let Source::Text(x) = &c.source else {
        app.viewer.editing_text = None;
        return;
    };
    if !c.contains(now) {
        app.viewer.editing_text = None;
        return;
    }
    let q = geometry::clip_quad(p, p.seq(), c, now);
    let size = (x.size * m.k * c.transform.scale.at(c.local(now)).y.abs()).clamp(13.0, 120.0);
    let w = (m.to(q.corners[0]).distance(m.to(q.corners[1])) + 60.0).clamp(160.0, m.pic.width().max(160.0));
    let mut s = x.text.clone();
    let font = egui::FontId::new(
        size,
        match x.weight {
            0..=449 => theme::regular(1.0),
            450..=549 => theme::medium(1.0),
            550..=649 => theme::semibold(1.0),
            _ => theme::bold(1.0),
        }
        .family,
    );
    let lines = s.split('\n').count().max(1) as f32;
    let r = Rect::from_center_size(m.to(q.center), vec2(w, size * 1.25 * lines + 26.0));
    let align = match x.align {
        TextAlign::Left => egui::Align::Min,
        TextAlign::Center => egui::Align::Center,
        TextAlign::Right => egui::Align::Max,
    };
    let out = egui::Area::new(ui.scope_id().with("write"))
        .order(egui::Order::Middle)
        .fixed_pos(r.min)
        .constrain_to(ui.ctx().content_rect())
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(Color32::from_rgba_unmultiplied(0x12, 0x14, 0x1A, 235))
                .stroke(Stroke::new(2.0, theme::ACCENT))
                .corner_radius(8)
                .inner_margin(8)
                .show(ui, |ui| {
                    // An area offers the width it had before, and the text grows.
                    ui.set_width(w - 16.0);
                    let e = ui.add(
                        egui::TextEdit::multiline(&mut s)
                            .id_source("canvas text")
                            .font(font)
                            .frame(egui::Frame::NONE)
                            .desired_width(w - 16.0)
                            .desired_rows(1)
                            .align(egui::Align2([align, egui::Align::Min]))
                            .text_color(theme::rgba([x.color[0], x.color[1], x.color[2], 1.0])),
                    );
                    ui.label(RichText::new(t("viewer.text.done")).size(11.0).color(theme::TEXT_FAINT));
                    e
                })
                .inner
        })
        .inner;
    if std::mem::take(&mut app.viewer.focus) {
        out.request_focus();
        select_all(ui.ctx(), out.id, &s);
    }
    if out.changed() {
        app.edit_merged("undo.text", "text", |p| {
            if let Some(Source::Text(x)) = p.seq_mut().clip_mut(id).map(|c| &mut c.source) {
                x.text = s;
            }
        });
    }
    if out.lost_focus() || ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Enter)) {
        app.viewer.editing_text = None;
        app.editor.commit();
    }
}
/// The sample text disappears with the first letter typed.
fn select_all(ctx: &egui::Context, id: egui::Id, s: &str) {
    let mut st = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
        egui::text::CCursor::new(0),
        egui::text::CCursor::new(s.chars().count()),
    )));
    st.store(ctx, id);
}

fn transport(app: &mut App, ui: &mut Ui, r: Rect) {
    let ctx = ui.ctx().clone();
    let fps = app.fps();
    let keys = app.keys.clone();
    let narrow = r.width() < 560.0;
    // Time, on the left.
    let left = Rect::from_min_max(r.min + vec2(14.0, 0.0), pos2(r.center().x - 110.0, r.max.y));
    clock(app, ui, left, fps, narrow);
    // Controls, in the middle.
    let mid = Rect::from_center_size(r.center(), vec2(216.0, 40.0));
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(mid).layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let b = |app: &mut App, ui: &mut Ui, ic: &str, c: Command| {
                if widgets::icon_button(ui, ic, &keys.tip(c)).clicked() {
                    app.run(&ctx, c);
                }
            };
            b(app, ui, icon::SKIP_BACK, Command::GoStart);
            b(app, ui, icon::CARET_LEFT, Command::PrevFrame);
            let (pr, play) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
            let on = app.engine.is_playing();
            let name = t(if on { "viewer.pause" } else { "viewer.play" });
            play.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
            ui.painter().circle_filled(
                pr.center(),
                if play.hovered() { 20.0 } else { 19.0 },
                if play.hovered() { Color32::WHITE } else { theme::TEXT },
            );
            ui.painter().text(
                pr.center() + vec2(if on { 0.0 } else { 1.0 }, 0.0),
                Align2::CENTER_CENTER,
                if on { theme::icon_fill::PAUSE } else { theme::icon_fill::PLAY },
                theme::filled(19.0),
                theme::BG,
            );
            widgets::focus_ring(ui, &play, pr, 20.0);
            if play.on_hover_text(format!("{name}  ({})", keys.text(Command::PlayPause))).clicked() {
                app.run(&ctx, Command::PlayPause);
            }
            b(app, ui, icon::CARET_RIGHT, Command::NextFrame);
            b(app, ui, icon::SKIP_FORWARD, Command::GoEnd);
        },
    );
    // View options, on the right.
    let right = Rect::from_min_max(pos2(r.center().x + 110.0, r.top()), r.max - vec2(10.0, 0.0));
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(right).layout(egui::Layout::right_to_left(egui::Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let name = app.viewer.zoom.map_or_else(
                || t("viewer.fit").to_owned(),
                |z| format!("{} %", i18n::number(z as f64 * 100.0, 0)),
            );
            let b = ui
                .add(
                    egui::Button::new(
                        RichText::new(if narrow {
                            icon::MAGNIFYING_GLASS.to_owned()
                        } else {
                            format!("{name}  {}", icon::CARET_DOWN)
                        })
                        .font(theme::medium(12.5))
                        .color(theme::TEXT_DIM),
                    )
                    .fill(Color32::TRANSPARENT),
                )
                .on_hover_text(t("viewer.zoom.tip"));
            widgets::popup(&b, |ui| {
                for (z, n) in [
                    (None, t("viewer.fit")),
                    (Some(0.25), "25 %"),
                    (Some(0.5), "50 %"),
                    (Some(1.0), "100 %"),
                    (Some(2.0), "200 %"),
                ] {
                    if widgets::menu_item(ui, if app.viewer.zoom == z { icon::CHECK } else { "" }, n, "")
                        .clicked()
                    {
                        app.viewer.zoom = z;
                        app.viewer.pan = egui::Vec2::ZERO;
                        ui.close();
                    }
                }
                ui.separator();
                ui.label(RichText::new(t("viewer.quality")).size(11.5).color(theme::TEXT_FAINT));
                for (q, n) in [
                    (1.0, "viewer.quality.full"),
                    (0.5, "viewer.quality.half"),
                    (0.25, "viewer.quality.quarter"),
                ] {
                    if widgets::menu_item(
                        ui,
                        if app.viewer.quality == q { icon::CHECK } else { "" },
                        t(n),
                        "",
                    )
                    .clicked()
                    {
                        app.viewer.quality = q;
                        ui.close();
                    }
                }
            });
            if widgets::icon_toggle(ui, icon::FRAME_CORNERS, t("viewer.safe"), app.settings.safe_area, 30.0)
                .clicked()
            {
                app.settings.safe_area ^= true;
                app.save_settings();
            }
            if widgets::icon_toggle(
                ui,
                icon::REPEAT,
                &keys.tip(Command::ToggleLoop),
                app.settings.looping,
                30.0,
            )
            .clicked()
            {
                app.run(&ctx, Command::ToggleLoop);
            }
            let one = app.visual_selection().len() == 1;
            ui.add_enabled_ui(one, |ui| {
                if widgets::icon_toggle(ui, icon::CROP, t("viewer.crop"), app.viewer.mode == Mode::Crop, 30.0)
                    .clicked()
                {
                    app.viewer.mode =
                        if app.viewer.mode == Mode::Crop { Mode::Transform } else { Mode::Crop };
                }
            });
        },
    );
}

/// Position and length. Clicking it allows typing a time.
fn clock(app: &mut App, ui: &mut Ui, r: Rect, fps: FrameRate, narrow: bool) {
    if let Some(mut s) = app.viewer.typing_time.clone() {
        let e = ui.put(
            Rect::from_min_size(pos2(r.left() - 4.0, r.center().y - 13.0), vec2(120.0, 26.0)),
            egui::TextEdit::singleline(&mut s).font(theme::medium(15.0)).hint_text("0:00"),
        );
        if e.lost_focus() {
            app.viewer.typing_time = None;
            if !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                match parse_time(&s, fps) {
                    Some(t) => {
                        app.pause();
                        app.seek(t);
                    }
                    None => {
                        if !s.trim().is_empty() {
                            app.toasts.error(tf("toast.bad_time", &[("text", &s)]))
                        }
                    }
                }
            }
        } else {
            e.request_focus();
            app.viewer.typing_time = Some(s);
        }
        return;
    }
    let p = ui.painter().clone();
    let a = widgets::tabular(
        &p,
        r.left_center(),
        Align2::LEFT_CENTER,
        &app.playhead.timecode(fps),
        theme::semibold(15.0),
        theme::TEXT,
    );
    let b = ui
        .interact(a.expand(4.0), ui.scope_id().with("clock"), Sense::click())
        .on_hover_text(t("viewer.time.tip"))
        .on_hover_cursor(CursorIcon::Text);
    b.widget_info(|| WidgetInfo::labeled(Role::Button, true, t("viewer.time")));
    if b.clicked() {
        app.viewer.typing_time = Some(String::new());
    }
    let len = app.editor.project().seq().duration();
    if !narrow {
        widgets::tabular(
            &p,
            a.right_center() + vec2(8.0, 0.0),
            Align2::LEFT_CENTER,
            &format!("/ {}", len.timecode(fps)),
            theme::regular(12.5),
            theme::TEXT_FAINT,
        );
    }
}

/// `12`, `1:05`, `1:02:05`, `2,5` or a whole timecode with frames.
pub fn parse_time(s: &str, fps: FrameRate) -> Option<Time> {
    let parts: Vec<&str> = s.trim().split([':', ';']).collect();
    if parts.len() > 4 {
        return None;
    }
    let (body, frames) =
        if parts.len() == 4 { (&parts[..3], parts[3].parse::<i64>().ok()?) } else { (&parts[..], 0) };
    let mut v = 0.0;
    for p in body {
        v = v * 60.0 + i18n::parse_number(p).filter(|n| *n >= 0.0)?;
    }
    Some(Time::from_secs(v).snap_to_frame(fps) + Time::from_frame(frames, fps))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn times_can_be_typed_in_several_ways() {
        let f = FrameRate::FPS_30;
        let p = |s| parse_time(s, f).map(|t| t.secs());
        assert_eq!(
            (p("12"), p("1:05"), p("1:02:05"), p("2,5"), p("00:00:03:15")),
            (Some(12.0), Some(65.0), Some(3725.0), Some(2.5), Some(3.5))
        );
        assert_eq!((p("hola"), p(""), p("-3")), (None, None, None));
    }
    #[test]
    fn angles_stick() {
        assert_eq!(
            (
                stick_angle(44.0, false),
                stick_angle(50.0, false),
                stick_angle(50.0, true),
                stick_angle(-91.5, false)
            ),
            (45.0, 50.0, 45.0, -90.0)
        );
    }
    #[test]
    fn a_turned_mask_keeps_its_size() {
        let mut p = Project::default();
        let mut c = Clip::new("x", Source::Solid([1.0; 4]), Time::ZERO, Time::from_secs(1.0));
        c.masks.push(Mask {
            shape: MaskShape::Rect,
            center: Vec2::splat(0.5).into(),
            size: Vec2::new(0.5, 0.5).into(),
            rotation: 90.0.into(),
            feather: 0.0.into(),
            invert: false,
        });
        let id = p.seq().video[0].id;
        p.seq_mut().place(id, c.clone(), ops::PlaceMode::Overwrite).unwrap();
        let q = geometry::clip_quad(&p, p.seq(), &c, Time::ZERO);
        let k = mask_corners(&c.masks[0], &q, Time::ZERO);
        // 960x540 standing on its side, around the middle of 1920x1080.
        assert!(k[0].distance(Vec2::new(960.0 + 270.0, 540.0 - 480.0)) < 0.01, "{k:?}");
    }
}
