//! The flat canvas: the texture as a picture, with the edges of the object over it.
use super::{Tool, hand, presets::checker, view::Place};
use crate::{app::App, i18n::t, theme, widgets};
use egui::{Color32, Mesh, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use glam::Vec2;
use std::{collections::HashMap, sync::Arc};
use ve_gpu::GpuImage;
use ve_paint::{LayerKind, Placement};

/// What the canvas shows.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Shown {
    #[default]
    Color,
    Roughness,
    Metallic,
    Relief,
    Light,
}
impl Shown {
    pub const ALL: [Shown; 5] =
        [Shown::Color, Shown::Roughness, Shown::Metallic, Shown::Relief, Shown::Light];
    pub fn name(self) -> &'static str {
        t(match self {
            Shown::Color => "texture.see.color",
            Shown::Roughness => "texture.see.rough",
            Shown::Metallic => "texture.see.metal",
            Shown::Relief => "texture.see.relief",
            Shown::Light => "texture.see.light",
        })
    }
    fn shader(self) -> &'static str {
        match self {
            Shown::Color => "return vec4f(srgb_encode(c.rgb) * c.a, c.a);",
            Shown::Light => "return vec4f(srgb_encode(c.rgb), 1.);",
            Shown::Relief => "return vec4f(c.rgb, 1.);",
            Shown::Roughness => "return vec4f(c.ggg, 1.);",
            Shown::Metallic => "return vec4f(c.bbb, 1.);",
        }
    }
}

/// State of the canvas.
pub struct Flat {
    /// 1 fits in the view.
    zoom: f32,
    pan: egui::Vec2,
    pub shown: Shown,
    /// Edges of the object.
    pub lines: bool,
    image: Option<((u64, u32, Shown), GpuImage)>,
    pipes: HashMap<Shown, wgpu::RenderPipeline>,
    net: Option<(Rect, usize, Arc<Mesh>)>,
}
impl Default for Flat {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
            shown: Shown::Color,
            lines: true,
            image: None,
            pipes: HashMap::new(),
            net: None,
        }
    }
}
impl Flat {
    /// Sees all the canvas again.
    pub fn reset(&mut self) {
        (self.zoom, self.pan, self.image, self.net) = (1.0, egui::Vec2::ZERO, None, None);
    }
    pub fn pan(&mut self, d: egui::Vec2) {
        self.pan += d;
    }
    /// What is under `at` stays there.
    pub fn zoom(&mut self, k: f32, at: Pos2, view: Rect) {
        let new = (self.zoom * k).clamp(0.5, 24.0);
        let from = at - view.center() - self.pan;
        self.pan += from * (1.0 - new / self.zoom);
        self.zoom = new;
    }
    /// Place of the whole canvas on the screen.
    fn place(&mut self, view: Rect) -> Rect {
        let side = (view.width().min(view.height()) - 32.0).max(32.0) * self.zoom;
        // It never gets lost outside.
        let room = ((vec2(side, side) + view.size()) * 0.5 - vec2(60.0, 60.0)).max(egui::Vec2::ZERO);
        self.pan = self.pan.clamp(-room, room);
        Rect::from_center_size(view.center() + self.pan, vec2(side, side))
    }
}

/// Place in the texture of a point of the screen.
pub fn uv(r: Rect, p: Pos2) -> Vec2 {
    let d = (p - r.min) / r.width().max(1.0);
    Vec2::new(d.x, d.y)
}
fn at(r: Rect, uv: Vec2) -> Pos2 {
    r.min + vec2(uv.x, uv.y) * r.width()
}

/// Draws it and takes care of the pointer.
pub fn show(app: &mut App, ui: &mut Ui, view: Rect) {
    let resp = ui.interact(view, ui.scope_id().with("texture canvas"), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, t("texture.view.canvas")));
    let r = app.texture.flat.place(view);
    let id = super::texture(app);
    if id.is_some() {
        hand::run(app, ui, &resp, view, Place::Canvas(r));
        hand::drain(app, ui.ctx());
    }
    // It may have moved just now.
    let r = app.texture.flat.place(view);
    let ink = ui.painter_at(view);
    ink.rect_filled(view, 0.0, theme::mix(theme::PANEL, theme::SUNKEN, 0.6));
    checker(&ink.with_clip_rect(view.intersect(r)), r, 12.0);
    picture(app, ui, &ink, r);
    ink.rect_stroke(r, 0.0, Stroke::new(1.0, theme::BORDER), StrokeKind::Outside);
    if app.texture.flat.lines {
        net(app, ui, &ink, r);
    }
    image_handles(app, ui, &ink, r, resp.hover_pos());
    cursor(app, ui, &resp, &ink, r);
}

fn picture(app: &mut App, ui: &Ui, ink: &egui::Painter, r: Rect) {
    let (Some(id), Some(rs)) = (super::texture(app), app.render_state.clone()) else { return };
    let busy = app.texture.job.is_some();
    let gpu = app.engine.gpu().clone();
    let Some(d) = app.engine.paint(id) else { return };
    let s = &mut app.texture;
    let shown = s.flat.shown;
    if !(busy && s.flat.image.is_some()) {
        let want =
            ((r.width() * ui.ctx().pixels_per_point()) as u32).next_power_of_two().clamp(256, d.size());
        let key = (d.revision(), want, shown);
        if s.flat.image.as_ref().is_none_or(|i| i.0 != key) {
            let m = d.maps(&gpu);
            let map = match shown {
                Shown::Color => m.base_color,
                Shown::Roughness | Shown::Metallic => m.metal_rough,
                Shown::Relief => m.normal,
                Shown::Light => m.emissive,
            };
            s.flat.image = None;
            let b = d.background();
            match map {
                Some(src) => {
                    let pipe = s.flat.pipes.entry(shown).or_insert_with(|| gpu.fullscreen_pipeline("canvas", &format!("{}\n@fragment fn canvas(i: VsOut) -> @location(0) vec4f {{ let c = textureSample(tex, smp, i.uv); {} }}", ve_gpu::SRGB_WGSL, shown.shader()), "canvas", wgpu::TextureFormat::Rgba8Unorm, None));
                    let out = gpu.texture(want, want, wgpu::TextureFormat::Rgba8Unorm, 1, "canvas");
                    let mut e = gpu.device.create_command_encoder(&Default::default());
                    gpu.fullscreen(
                        &mut e,
                        pipe,
                        &src.view,
                        &out.view,
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    );
                    gpu.queue.submit([e.finish()]);
                    s.flat.image = Some((key, out));
                }
                // Nothing painted in this channel: all of it is the background.
                None => {
                    let g = |v: Option<f32>, o: f32| {
                        let v = v.unwrap_or(o);
                        [v, v, v, 1.0]
                    };
                    let c = match shown {
                        Shown::Color => b.color.unwrap_or([1.0; 4]),
                        Shown::Roughness => g(b.roughness, 0.5),
                        Shown::Metallic => g(b.metallic, 0.0),
                        Shown::Relief => [0.5, 0.5, 1.0, 1.0],
                        Shown::Light => {
                            let e = b.emission.unwrap_or([0.0; 3]);
                            [e[0], e[1], e[2], 1.0]
                        }
                    };
                    ink.rect_filled(r, 0.0, theme::rgba(c));
                }
            }
        }
    }
    let Some((_, i)) = &s.flat.image else { return };
    let tex = s.pics.canvas.show(&rs, i);
    ink.image(tex, r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
}

/// Edges of the object. The drawing is kept while the canvas does not move.
fn net(app: &mut App, ui: &Ui, ink: &egui::Painter, r: Rect) {
    let s = &mut app.texture;
    let Some(m) = s.model.as_ref().and_then(|m| m.ready()) else { return };
    let key = (r, Arc::as_ptr(&m.mesh) as usize);
    if s.flat.net.as_ref().is_none_or(|n| (n.0, n.1) != key) {
        let px = 1.0 / ui.ctx().pixels_per_point();
        // Many lines together would hide the paint.
        let dense = (m.lines.len() as f32 / (r.width() * 2.0)).clamp(1.0, 4.0);
        let c = Color32::from_white_alpha((105.0 / dense) as u8);
        let mut out = Mesh::default();
        for [a, b] in &m.lines {
            let (a, b) = (at(r, *a), at(r, *b));
            let n = (b - a).normalized().rot90() * px;
            let k = out.vertices.len() as u32;
            // A line with soft sides.
            for (p, c) in [
                (a - n, Color32::TRANSPARENT),
                (b - n, Color32::TRANSPARENT),
                (a, c),
                (b, c),
                (a + n, Color32::TRANSPARENT),
                (b + n, Color32::TRANSPARENT),
            ] {
                out.colored_vertex(p, c);
            }
            for t in [[0, 1, 2], [1, 3, 2], [2, 3, 4], [3, 5, 4]] {
                out.add_triangle(k + t[0], k + t[1], k + t[2]);
            }
        }
        s.flat.net = Some((key.0, key.1, Arc::new(out)));
    }
    if let Some((_, _, m)) = &s.flat.net {
        ink.add(Shape::Mesh(m.clone()));
    }
}

/// Circle of the brush, also where it is over the object.
fn cursor(app: &mut App, ui: &Ui, resp: &egui::Response, ink: &egui::Painter, r: Rect) {
    let held = resp.hover_pos().is_some_and(|p| grip(app, r, p).is_some());
    let s = &app.texture;
    let size = s.pencil.size * r.width() * 0.5;
    let round = |p: Pos2| {
        ink.circle_stroke(p, size.max(2.0), Stroke::new(3.4, Color32::from_black_alpha(150)));
        ink.circle_stroke(p, size.max(2.0), Stroke::new(1.5, Color32::WHITE));
    };
    let brush = !matches!(s.tool, Tool::Fill | Tool::Gradient | Tool::Pick);
    if let Some(uv) = s.source.filter(|_| s.tool == Tool::Clone) {
        super::view::target_mark(ink, at(r, uv));
    }
    if let Some(hand::Hand { act: hand::Act::Gradient(_, from), last, model: false }) = &s.hand {
        super::view::gradient_line(ink, *from, *last);
    }
    if let Some(p) = resp.hover_pos() {
        if !r.expand(size).contains(p) || super::texture(app).is_none() {
            return;
        }
        if held {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
            return;
        }
        if brush {
            ui.ctx().set_cursor_icon(egui::CursorIcon::None);
            round(p);
            ink.circle_filled(p, 1.2, Color32::WHITE);
        } else {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            super::view::tool_mark(ink, p, s.tool, s.stuff.color);
        }
    } else if let Some(uv) = s.pics.over {
        for (w, c) in [(4.0, Color32::from_black_alpha(150)), (1.8, Color32::WHITE)] {
            ink.circle_stroke(at(r, uv), 6.0, Stroke::new(w, c));
        }
    }
}

// ---- Picture of a layer

/// What is held of a picture.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Grip {
    Move,
    Scale,
    Turn,
}

/// The picture that can be moved now, if the layer in use is one.
fn placing(app: &mut App) -> Option<Placement> {
    let d = super::texture(app).and_then(|id| app.engine.paint(id))?;
    let l = d.layer(d.active_layer()?)?;
    let LayerKind::Image(i) = &l.kind else { return None };
    Some(app.texture.placing.filter(|p| p.0 == l.id).map_or(i.placement, |p| p.1))
}
fn corners(r: Rect, p: &Placement) -> [Pos2; 4] {
    let t = Vec2::from_angle(p.rotation.to_radians());
    [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)]
        .map(|(x, y)| at(r, p.center + t.rotate(Vec2::new(x, y) * p.size)))
}
fn rotor(c: &[Pos2; 4]) -> Pos2 {
    let (top, mid) = (c[0] + (c[1] - c[0]) * 0.5, c[0] + (c[2] - c[0]) * 0.5);
    let d = top - mid;
    top + if d.length() > 0.5 { d.normalized() } else { vec2(0.0, -1.0) } * 24.0
}
/// Part of the picture of the layer that is under a point.
pub fn grip(app: &mut App, r: Rect, p: Pos2) -> Option<(Grip, Placement)> {
    if app.texture.job.is_some() {
        return None;
    }
    let k = placing(app)?;
    let c = corners(r, &k);
    if rotor(&c).distance(p) < 12.0 {
        return Some((Grip::Turn, k));
    }
    if c.iter().any(|c| c.distance(p) < 12.0) {
        return Some((Grip::Scale, k));
    }
    let q = Vec2::from_angle(-k.rotation.to_radians()).rotate(uv(r, p) - k.center).abs() * 2.0;
    q.cmple(k.size.abs()).all().then_some((Grip::Move, k))
}
/// Moves it with the pointer. The pixels are made when it is left.
pub fn pull(app: &mut App, r: Rect, g: Grip, k: Placement, from: Pos2, to: Pos2) {
    let Some(id) = super::texture(app).and_then(|id| app.engine.paint(id)).and_then(|d| d.active_layer())
    else {
        return;
    };
    app.texture.placing = Some((id, pulled(r, g, k, from, to)));
}
fn pulled(r: Rect, g: Grip, mut k: Placement, from: Pos2, to: Pos2) -> Placement {
    let (a, b) = (uv(r, from), uv(r, to));
    match g {
        Grip::Move => k.center += b - a,
        Grip::Scale => {
            k.size *= ((b - k.center).length() / (a - k.center).length().max(1e-4)).clamp(0.02, 50.0)
        }
        Grip::Turn => {
            let d = (b - k.center).to_angle() - (a - k.center).to_angle();
            k.rotation = (k.rotation + d.to_degrees() + 180.0).rem_euclid(360.0) - 180.0;
            // A bit of glue at the right angles.
            let n = (k.rotation / 90.0).round() * 90.0;
            if (k.rotation - n).abs() < 3.0 {
                k.rotation = n;
            }
        }
    }
    k
}
/// Makes the picture where it was left.
pub fn put(app: &mut App) {
    let Some((id, p)) = app.texture.placing else { return };
    super::run(app, "texture.doing.image", None, move |d| d.set_placement(id, p));
}
fn image_handles(app: &mut App, ui: &Ui, ink: &egui::Painter, r: Rect, hover: Option<Pos2>) {
    let Some(k) = placing(app) else { return };
    let c = corners(r, &k);
    let g = hover.and_then(|p| grip(app, r, p)).map(|g| g.0);
    let line = |a: Pos2, b: Pos2| {
        ink.line_segment([a, b], Stroke::new(3.0, Color32::from_black_alpha(90)));
        ink.line_segment([a, b], Stroke::new(1.5, theme::ACCENT));
    };
    for i in 0..4 {
        line(c[i], c[(i + 1) % 4]);
    }
    let t = rotor(&c);
    line(c[0] + (c[1] - c[0]) * 0.5, t);
    let knob = |p: Pos2, on: bool| {
        ink.circle(
            p,
            if on { 7.0 } else { 5.5 },
            if on { theme::ACCENT } else { Color32::WHITE },
            Stroke::new(1.5, if on { Color32::WHITE } else { theme::ACCENT }),
        );
    };
    for p in c {
        knob(p, g == Some(Grip::Scale) && hover.is_some_and(|h| h.distance(p) < 12.0));
    }
    knob(t, g == Some(Grip::Turn));
    if app.texture.placing.is_some() && app.texture.job.is_some() {
        ui.ctx().request_repaint_after_secs(0.05);
    }
}

/// Chooses what the canvas shows.
pub fn channel_menu(app: &mut App, ui: &mut Ui) {
    let f = &mut app.texture.flat;
    for s in Shown::ALL {
        if widgets::menu_item(ui, if f.shown == s { theme::icon::CHECK } else { "" }, s.name(), "").clicked()
        {
            f.shown = s;
            ui.close();
        }
    }
    ui.separator();
    if widgets::menu_item(ui, if f.lines { theme::icon::CHECK } else { "" }, t("texture.lines"), "").clicked()
    {
        f.lines = !f.lines;
        ui.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const VIEW: Rect = Rect { min: Pos2::new(100.0, 50.0), max: Pos2::new(900.0, 650.0) };
    #[test]
    fn zoom_keeps_what_is_under_the_pointer() {
        let mut f = Flat::default();
        let p = pos2(420.0, 300.0);
        let before = uv(f.place(VIEW), p);
        f.zoom(3.0, p, VIEW);
        let r = f.place(VIEW);
        assert!((uv(r, p) - before).length() < 1e-4);
        assert!((at(r, before) - p).length() < 1e-2);
        f.pan(vec2(1e6, 0.0));
        assert!(f.place(VIEW).left() < VIEW.right());
    }
    #[test]
    fn a_picture_follows_the_pointer() {
        let r = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 200.0));
        let k = Placement { center: Vec2::splat(0.5), size: Vec2::new(0.5, 0.25), rotation: 0.0 };
        assert_eq!(
            pulled(r, Grip::Move, k, pos2(100.0, 100.0), pos2(120.0, 90.0)).center,
            Vec2::new(0.6, 0.45)
        );
        let big = pulled(r, Grip::Scale, k, pos2(150.0, 125.0), pos2(200.0, 150.0));
        assert!((big.size - Vec2::new(1.0, 0.5)).length() < 1e-4);
        assert!(
            (pulled(r, Grip::Turn, k, pos2(100.0, 50.0), pos2(150.0, 101.0)).rotation - 90.0).abs() < 1e-3
        );
    }
}
