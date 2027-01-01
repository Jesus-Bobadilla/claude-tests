//! What the pointer does over the object and over the canvas.
//!
//! Every position of the pointer is turned at once into a ray or a place of the texture and kept in a queue, so a fast stroke is
//! never lost however slow the computer is: the queue is painted bit by bit, a moment in each frame.
use super::{
    Target, Tool, canvas, choose, free_name, is_paint,
    model::{Found, Lens},
    view::Place,
};
use crate::{
    app::App,
    i18n::{t, tf},
};
use egui::{Event, PointerButton, Pos2, Rect, Response, Ui};
use glam::{Vec2, Vec3};
use std::time::Instant;
use ve_engine::PaintDoc;
use ve_paint::{Brush, Gradient, GradientKind, HitPoint, LayerKind, PaintMaterial, Placement, StrokePoint};

/// What the main button started.
#[derive(Clone, Debug)]
pub enum Act {
    Stroke,
    Pick,
    /// From a place in UV.
    Gradient(Vec2, Pos2),
    /// Turn the object.
    Orbit,
    /// Move the canvas.
    Pan,
    /// Change the picture of a layer.
    Image(canvas::Grip, Placement, Pos2),
}
/// A button that is down.
pub struct Hand {
    pub act: Act,
    pub model: bool,
    pub last: Pos2,
}

/// Part of a stroke that is waiting to be painted.
pub enum Todo {
    /// Brush, and its radius over the object.
    Begin(Box<Brush>, f32),
    Ray((Vec3, Vec3)),
    Flat(Vec2),
    End,
}

/// Paints what is waiting, for a moment only.
pub fn drain(app: &mut App, ctx: &egui::Context) {
    let start = Instant::now();
    while let Some(x) = app.texture.queue.pop_front() {
        step(app, x);
        if start.elapsed().as_millis() > 24 {
            break;
        }
    }
    if !app.texture.queue.is_empty() {
        ctx.request_repaint();
    }
}
/// Paints everything that is waiting and ends what was being done.
pub fn finish(app: &mut App) {
    if app.texture.hand.take().is_some_and(|h| matches!(h.act, Act::Stroke)) {
        app.texture.queue.push_back(Todo::End);
    }
    while let Some(x) = app.texture.queue.pop_front() {
        step(app, x);
    }
}
fn step(app: &mut App, x: Todo) {
    let Some(id) = super::texture(app) else {
        app.texture.queue.clear();
        return;
    };
    let (e, s) = (&mut app.engine, &mut app.texture);
    let Some(d) = e.paint(id) else {
        s.queue.clear();
        return;
    };
    match x {
        Todo::Begin(b, r) => {
            if let Err(e) = d.begin_stroke(&b) {
                s.queue.clear();
                s.hand = None;
                let e = super::capital(&format!("{e:#}"));
                app.toasts.error(e);
                return;
            }
            s.touched.insert(id);
            s.radius = r;
        }
        Todo::Ray(ray) => {
            let Some(r) = s.model.as_ref().and_then(|m| m.ready()) else { return };
            match r.look(ray) {
                Found::Here(h) => {
                    if let Err(e) = d.stroke_to_3d(&r.mesh, h, s.radius, 1.0) {
                        log::warn!("{e:#}");
                    }
                }
                _ => d.lift(),
            }
        }
        Todo::Flat(uv) => d.stroke_to(StrokePoint::new(uv)),
        Todo::End => {
            if d.end_stroke() && s.tool == Tool::Brush {
                let c = s.stuff.color;
                s.used(c);
            }
        }
    }
}

/// Positions between two of the pointer, so that turns of the surface between them are not missed. The last one is `b`.
fn between(a: Pos2, b: Pos2, step: f32) -> impl Iterator<Item = Pos2> {
    let n = ((b - a).length() / step.max(1.0)).ceil().clamp(1.0, 400.0) as usize;
    (1..=n).map(move |i| a + (b - a) * (i as f32 / n as f32))
}

/// Place of the texture under a point of the screen, and the surface if it is over the object.
pub fn spot(app: &App, place: &Place, p: Pos2) -> Option<(Vec2, Option<HitPoint>)> {
    match place {
        Place::Model(l) => match app.texture.model.as_ref()?.ready()?.look(l.ray(p)) {
            Found::Here(h) => Some((h.uv - h.uv.floor(), Some(h))),
            _ => None,
        },
        Place::Canvas(r) => {
            let uv = canvas::uv(*r, p);
            (uv.min_element() >= 0.0 && uv.max_element() < 1.0).then(|| {
                (uv, app.texture.model.as_ref().and_then(|m| m.ready()).and_then(|m| m.mesh.surface_at(uv)))
            })
        }
    }
}

/// The brush as it is chosen now, for a document of this size.
pub fn brush(s: &super::State, d: &PaintDoc) -> Brush {
    let tip = s.tips.get(s.pencil.tip).or(s.tips.first());
    let used = d.layers().fold(ve_paint::Channels::NONE, |c, l| c.union(l.channels()));
    Brush {
        tool: match s.tool {
            Tool::Erase => ve_paint::Tool::Erase,
            Tool::Blur => ve_paint::Tool::Blur,
            Tool::Smudge => ve_paint::Tool::Smudge,
            Tool::Clone => ve_paint::Tool::Clone { source: s.source.unwrap_or(Vec2::splat(0.5)) },
            _ => ve_paint::Tool::Paint,
        },
        size: (s.pencil.size * d.size() as f32).max(1.0),
        hardness: s.pencil.hardness,
        // Far enough to notice it, and never for ever.
        opacity: if s.tool == Tool::Smudge { s.pencil.opacity * 0.85 } else { s.pencil.opacity },
        shape: tip.map_or(Default::default(), |t| t.shape.clone()),
        spacing: tip.map_or(0.08, |t| t.spacing),
        jitter: tip.map_or(0.0, |t| t.jitter),
        angle_jitter: tip.map_or(0.0, |t| t.turn),
        symmetry: s.pencil.symmetry,
        material: s.stuff.material(used),
        ..Default::default()
    }
}

/// Whether a layer has something around a place.
fn has_paint(d: &PaintDoc, l: ve_paint::LayerId, uv: Vec2) -> bool {
    const SIDE: u32 = 128;
    let (x, y) = ((uv.x * SIDE as f32) as u32, (uv.y * SIDE as f32) as u32);
    d.layer_thumbnail(l, SIDE).is_some_and(|p| {
        (y.saturating_sub(1)..(y + 2).min(SIDE))
            .any(|y| (x.saturating_sub(1)..(x + 2).min(SIDE)).any(|x| p.get_pixel(x, y).0[3] > 0))
    })
}

/// Tools that need a layer to paint on get one over the current one when it is a fill, a pattern or a picture.
fn ensure_layer(app: &mut App, uv: Vec2) -> bool {
    let needs = matches!(app.texture.tool, Tool::Brush | Tool::Fill | Tool::Gradient);
    let Some(d) = super::texture(app).and_then(|id| app.engine.paint(id)) else { return false };
    if app.texture.tool == Tool::Erase
        && is_paint(d)
        && d.active_layer().and_then(|l| d.layer(l)).is_some_and(|l| l.channels() == ve_paint::Channels::NONE)
    {
        app.toasts.info(t("texture.nothing_to_erase"));
        return false;
    }
    if matches!(app.texture.tool, Tool::Blur | Tool::Smudge | Tool::Clone) {
        // They work with what a layer already has. What is seen there may be in another one, and nobody thinks of that.
        let at = if app.texture.tool == Tool::Clone { app.texture.source.unwrap_or(uv) } else { uv };
        let found = d
            .active_layer()
            .into_iter()
            .chain(d.layers().rev().filter(|l| l.visible).map(|l| l.id))
            .find(|l| d.layer(*l).is_some_and(|l| l.kind == LayerKind::Paint) && has_paint(d, *l, at));
        let Some(l) = found else {
            app.toasts.info(t("texture.nothing_here"));
            return false;
        };
        if d.active_layer() != Some(l) {
            d.set_active_layer(l);
            let name = d.layer(l).map(|l| l.name.clone()).unwrap_or_default();
            app.toasts.info(tf("texture.layer.other", &[("name", &name)]));
        }
    }
    if needs && !is_paint(d) {
        let n = free_name(d, "texture.layer.paint");
        d.add_layer(&n, LayerKind::Paint);
        app.toasts.info(t("texture.layer.made"));
    }
    true
}

/// Is this what is seen at that point, and not a menu or a window over it? While a menu is open, a click only closes it.
fn on_top(ui: &Ui, p: Pos2) -> bool {
    !egui::Popup::is_any_open(ui.ctx()) && ui.ctx().layer_id_at(p).is_none_or(|l| l == ui.layer_id())
}

/// Reads the pointer over one of the two views.
pub fn run(app: &mut App, ui: &Ui, resp: &Response, rect: Rect, place: Place) {
    let model = matches!(place, Place::Model(_));
    let (events, space, now) = ui.input(|i| (i.events.clone(), i.key_down(egui::Key::Space), i.time));
    // Two fingers on a screen: what the first one started was not a stroke.
    if let Some(m) = ui.input(|i| i.multi_touch())
        && rect.contains(m.center_pos)
    {
        if app.texture.hand.take().is_some_and(|h| matches!(h.act, Act::Stroke)) {
            app.texture.queue.clear();
            if let Some(d) = super::texture(app).and_then(|id| app.engine.paint(id)) {
                d.cancel_stroke();
            }
        }
        turn(app, model, m.translation_delta, false, rect);
        zoom(app, model, m.zoom_delta, m.center_pos, rect);
        app.texture.moving = now + 0.3;
        return;
    }
    for e in events {
        match e {
            Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers }
                if rect.contains(pos) && resp.contains_pointer() && on_top(ui, pos) =>
            {
                finish(app);
                let act = if space {
                    Some(if model { Act::Orbit } else { Act::Pan })
                } else {
                    press(app, ui, &place, rect, pos, modifiers)
                };
                app.texture.hand = act.map(|act| Hand { act, model, last: pos });
            }
            Event::PointerMoved(pos) => drag(app, &place, model, pos, rect, now),
            Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, .. } => {
                drag(app, &place, model, pos, rect, now);
                if app.texture.hand.as_ref().is_some_and(|h| h.model == model)
                    && let Some(h) = app.texture.hand.take()
                {
                    release(app, &place, h, pos);
                }
            }
            Event::MouseWheel { unit, delta, modifiers, .. }
                if resp.contains_pointer() && !modifiers.command && !modifiers.ctrl =>
            {
                app.texture.moving = now + 0.3;
                // Two fingers on a trackpad give points; the wheel of a mouse gives lines.
                if unit == egui::MouseWheelUnit::Point {
                    turn(app, model, delta, modifiers.shift, rect);
                } else {
                    zoom(
                        app,
                        model,
                        1.14f32.powf(delta.y + delta.x),
                        ui.input(|i| i.pointer.hover_pos()).unwrap_or(rect.center()),
                        rect,
                    );
                }
            }
            _ => {}
        }
    }
    if resp.contains_pointer() {
        let k = ui.input(|i| i.zoom_delta());
        if k != 1.0 {
            zoom(app, model, k, ui.input(|i| i.pointer.hover_pos()).unwrap_or(rect.center()), rect);
            app.texture.moving = now + 0.3;
        }
    }
    if resp.dragged_by(PointerButton::Secondary) || resp.dragged_by(PointerButton::Middle) {
        let d = resp.drag_delta();
        if d != egui::Vec2::ZERO {
            turn(
                app,
                model,
                d,
                ui.input(|i| i.modifiers.shift) || resp.dragged_by(PointerButton::Middle),
                rect,
            );
            app.texture.moving = now + 0.3;
        }
    }
}

/// Turns the object (or moves it, with `slide`), or moves the canvas.
fn turn(app: &mut App, model: bool, d: egui::Vec2, slide: bool, rect: Rect) {
    let d = Vec2::new(d.x, d.y);
    if !model {
        app.texture.flat.pan(egui::vec2(d.x, d.y));
    } else if slide {
        app.texture.orbit.pan(d, rect.height());
        let t = &mut app.texture.orbit.target;
        *t = t.clamp(Vec3::splat(-1.5), Vec3::splat(1.5));
    } else {
        app.texture.orbit.orbit(d);
    }
}
fn zoom(app: &mut App, model: bool, k: f32, at: Pos2, rect: Rect) {
    if model {
        let o = &mut app.texture.orbit;
        o.distance = (o.distance / k).clamp(0.15, 20.0);
    } else {
        app.texture.flat.zoom(k, at, rect);
    }
}

fn press(app: &mut App, ui: &Ui, place: &Place, rect: Rect, pos: Pos2, m: egui::Modifiers) -> Option<Act> {
    let model = matches!(place, Place::Model(_));
    if let Place::Model(l) = place {
        // Until it is ready it can only be looked at.
        let Some(r) = app.texture.model.as_ref().and_then(|m| m.ready()) else { return Some(Act::Orbit) };
        match r.look(l.ray(pos)) {
            Found::Here(_) => {}
            Found::Other(material) => {
                if let Some(t) = app.texture.target {
                    choose(app, Target { material, ..t });
                }
                return None;
            }
            Found::Nothing => return Some(Act::Orbit),
        }
    }
    if app.texture.job.is_some() {
        return None;
    }
    let id = super::texture(app)?;
    if let Place::Canvas(r) = place
        && let Some((g, p)) = canvas::grip(app, *r, pos)
    {
        return Some(Act::Image(g, p, pos));
    }
    if let Place::Canvas(r) = place
        && !r.expand(app.texture.pencil.size * r.width() * 0.5).contains(pos)
    {
        return Some(Act::Pan);
    }
    let here = spot(app, place, pos);
    let s = &mut app.texture;
    let tool = if m.alt && matches!(s.tool, Tool::Brush | Tool::Fill | Tool::Gradient) {
        Tool::Pick
    } else {
        s.tool
    };
    match tool {
        Tool::Clone if m.alt || s.source.is_none() => {
            s.source = here.map(|h| h.0).or(s.source);
            return None;
        }
        Tool::Pick => {
            take(app, here?.0);
            return Some(Act::Pick);
        }
        Tool::Gradient => return Some(Act::Gradient(here?.0, pos)),
        Tool::Fill => {
            let h = here?;
            fill(app, h.0, h.1);
            return None;
        }
        _ => {}
    }
    if !ensure_layer(app, here.map_or(Vec2::splat(0.5), |h| h.0)) {
        return None;
    }
    let b = brush(&app.texture, app.engine.paint(id)?);
    // The object is two units long, so its size in the brush is a radius here.
    let r = app.texture.pencil.size;
    app.texture.queue.push_back(Todo::Begin(Box::new(b), r));
    push(app, place, pos);
    if model {
        app.texture.moving = ui.input(|i| i.time) + 0.3;
    }
    let _ = rect;
    Some(Act::Stroke)
}
fn push(app: &mut App, place: &Place, p: Pos2) {
    app.texture.queue.push_back(match place {
        Place::Model(l) => Todo::Ray(l.ray(p)),
        Place::Canvas(r) => Todo::Flat(canvas::uv(*r, p)),
    });
}

fn drag(app: &mut App, place: &Place, model: bool, pos: Pos2, rect: Rect, now: f64) {
    let Some(h) = app.texture.hand.as_mut().filter(|h| h.model == model) else { return };
    if h.last == pos {
        return;
    }
    let last = std::mem::replace(&mut h.last, pos);
    match h.act.clone() {
        Act::Stroke => {
            let size = match place {
                Place::Model(l) => app.texture.pencil.size * 2.0 * l.zoom(Vec3::ZERO),
                Place::Canvas(r) => app.texture.pencil.size * r.width(),
            };
            for p in between(last, pos, (size * 0.3).clamp(2.0, 14.0)) {
                push(app, place, p);
            }
            if model {
                app.texture.moving = now + 0.3;
            }
        }
        Act::Pick => {
            if let Some((uv, _)) = spot(app, place, pos) {
                take(app, uv);
            }
        }
        Act::Orbit => {
            turn(app, true, pos - last, false, rect);
            app.texture.moving = now + 0.3;
        }
        Act::Pan => app.texture.flat.pan(pos - last),
        Act::Image(g, p, from) => {
            if let Place::Canvas(r) = place {
                canvas::pull(app, *r, g, p, from, pos);
            }
        }
        Act::Gradient(..) => {}
    }
}
fn release(app: &mut App, place: &Place, h: Hand, pos: Pos2) {
    match h.act {
        Act::Stroke => app.texture.queue.push_back(Todo::End),
        // Back to what was being done: taking a colour is only a moment.
        Act::Pick => {
            let s = &mut app.texture;
            if s.tool == Tool::Pick {
                s.tool = s.last_tool;
            }
        }
        Act::Gradient(from, start) => {
            if start.distance(pos) > 4.0
                && let Some((to, _)) = spot(app, place, pos)
            {
                gradient(app, from, to);
            }
        }
        Act::Image(..) => canvas::put(app),
        Act::Orbit | Act::Pan => {}
    }
}

/// Takes the colour that is seen.
fn take(app: &mut App, uv: Vec2) {
    let Some(d) = super::texture(app).and_then(|id| app.engine.paint(id)) else { return };
    let (m, b) = (d.pick(uv), d.background());
    let s = &mut app.texture;
    if let Some(c) = m.color.or(b.color) {
        s.stuff.color = [c[0], c[1], c[2]];
    }
    if s.pick_all {
        if let Some(r) = m.roughness.or(b.roughness) {
            s.stuff.roughness = r;
        }
        if let Some(r) = m.metallic.or(b.metallic) {
            s.stuff.metallic = r;
        }
        s.stuff.glow = m.emission.map_or(0.0, |e| e.into_iter().fold(0.0, f32::max));
    }
}
fn stuff(app: &mut App) -> Option<PaintMaterial> {
    let d = super::texture(app).and_then(|id| app.engine.paint(id))?;
    let used = d.layers().fold(ve_paint::Channels::NONE, |c, l| c.union(l.channels()));
    Some(app.texture.stuff.material(used))
}
fn fill(app: &mut App, uv: Vec2, hit: Option<HitPoint>) {
    // A fill layer is not painted over: it takes the new material.
    let is_fill = super::texture(app).and_then(|id| app.engine.paint(id)).is_some_and(|d| {
        d.active_layer().and_then(|a| d.layer(a)).is_some_and(|l| matches!(l.kind, LayerKind::Fill(_)))
    });
    if !(is_fill && app.texture.reach == super::Reach::All) && !ensure_layer(app, uv) {
        return;
    }
    let Some(m) = stuff(app) else { return };
    let mesh = app.texture.model.as_ref().and_then(|m| m.ready()).map(|r| r.mesh.clone());
    let reach = app.texture.reach;
    super::change(app, |d| match (reach, mesh, hit) {
        (super::Reach::All, ..) => d.fill_layer(&m),
        (super::Reach::Piece, Some(mesh), Some(h)) => d.fill_island(&mesh, h.triangle, &m),
        (super::Reach::Piece, ..) => Ok(()),
        (super::Reach::Similar, ..) => d.fill(uv, 0.12, &m),
    });
    let c = app.texture.stuff.color;
    app.texture.used(c);
}
fn gradient(app: &mut App, from: Vec2, to: Vec2) {
    if !ensure_layer(app, from) {
        return;
    }
    let Some(a) = stuff(app) else { return };
    let s = &app.texture;
    let b = match s.fade_to {
        Some(c) => PaintMaterial { color: a.color.map(|_| [c[0], c[1], c[2], 1.0]), ..a },
        None => PaintMaterial::default(),
    };
    let kind = if s.radial { GradientKind::Radial } else { GradientKind::Linear };
    super::change(app, |d| d.gradient(&Gradient::new(kind, from, to, a, b)));
}

/// Ring of the brush over a surface, as points of the screen.
pub fn ring(l: &Lens, h: &HitPoint, radius: f32) -> Vec<Pos2> {
    let (a, b) = h.normal.any_orthonormal_pair();
    (0..48)
        .filter_map(|i| {
            let (s, c) = (i as f32 / 48.0 * std::f32::consts::TAU).sin_cos();
            l.place(h.position + (a * c + b * s) * radius)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_position_of_the_pointer_is_far_from_the_last() {
        let (a, b) = (Pos2::new(10.0, 10.0), Pos2::new(310.0, 410.0));
        let v: Vec<Pos2> = between(a, b, 8.0).collect();
        assert_eq!(v.last(), Some(&b));
        assert!(std::iter::once(&a).chain(&v).zip(&v).all(|(p, q)| p.distance(*q) < 8.01));
        assert_eq!(between(a, a + egui::vec2(0.5, 0.0), 8.0).count(), 1);
    }
}
