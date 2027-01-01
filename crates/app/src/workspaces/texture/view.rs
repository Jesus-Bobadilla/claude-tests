//! The middle of the tab: the object in three dimensions, the canvas, and the bar over them.
use super::{
    State, Target, Tool, View, canvas, choose, hand,
    model::{self, Lens},
    start, texture, texture_of, use_in_video,
};
use crate::{
    app::App,
    i18n::{t, tf},
    picker::{Purpose, Request},
    theme::{self, icon},
    widgets,
};
use egui::{Align2, Color32, ColorImage, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, pos2, vec2};
use glam::Vec2;
use std::collections::HashMap;
use ve_core::*;
use ve_gpu::GpuImage;

/// Where the pointer is being used.
pub enum Place {
    Model(Lens),
    /// Place of the whole canvas on the screen.
    Canvas(Rect),
}

/// A picture of the GPU inside the interface.
#[derive(Default)]
pub struct Native {
    now: Option<(wgpu::Texture, egui::TextureId)>,
    rs: Option<eframe::egui_wgpu::RenderState>,
}
impl Native {
    pub fn show(&mut self, rs: &eframe::egui_wgpu::RenderState, img: &GpuImage) -> egui::TextureId {
        if let Some((t, id)) = &self.now
            && *t == img.texture
        {
            return *id;
        }
        let mut r = rs.renderer.write();
        let f = wgpu::FilterMode::Linear;
        let id = match self.now.take() {
            Some((_, id)) => {
                r.update_egui_texture_from_wgpu_texture(&rs.device, &img.view, f, id);
                id
            }
            None => r.register_native_texture(&rs.device, &img.view, f),
        };
        self.now = Some((img.texture.clone(), id));
        if self.rs.is_none() {
            self.rs = Some(rs.clone());
        }
        id
    }
}
impl Drop for Native {
    fn drop(&mut self) {
        if let (Some((_, id)), Some(rs)) = (&self.now, &self.rs) {
            rs.renderer.write().free_texture(id);
        }
    }
}

/// Pictures of the tab that were already sent to the GPU.
#[derive(Default)]
pub struct Pics {
    model: Native,
    pub canvas: Native,
    /// By name.
    small: HashMap<String, egui::TextureHandle>,
    /// Layers, for one state of the document.
    pub layers: HashMap<ve_paint::LayerId, egui::TextureHandle>,
    pub layers_of: Option<(TextureId, u64)>,
    patterns: Option<std::sync::mpsc::Receiver<(usize, ColorImage)>>,
    /// Where the pointer is over the object, in UV.
    pub over: Option<Vec2>,
}
impl Pics {
    /// Picture made once.
    pub fn get(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        make: impl FnOnce() -> ColorImage,
    ) -> egui::TextureHandle {
        if let Some(t) = self.small.get(name) {
            return t.clone();
        }
        let t = ctx.load_texture(name, make(), egui::TextureOptions::LINEAR);
        self.small.insert(name.into(), t.clone());
        t
    }
    pub fn forget_tips(&mut self) {
        self.small.retain(|k, _| !k.starts_with("tip"));
    }
    /// Picture of a pattern, when it is ready.
    pub fn pattern(&mut self, ctx: &egui::Context, i: usize) -> Option<egui::TextureHandle> {
        let rx = self.patterns.get_or_insert_with(|| {
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                for (i, p) in super::presets::patterns().iter().enumerate() {
                    if let Some(c) = p.picture(72) {
                        let _ = tx.send((i, c));
                        ctx.request_repaint();
                    }
                }
            });
            rx
        });
        for (i, c) in rx.try_iter() {
            self.small
                .insert(format!("pattern {i}"), ctx.load_texture("pattern", c, egui::TextureOptions::LINEAR));
        }
        self.small.get(&format!("pattern {i}")).cloned()
    }
}

/// Draws the middle.
pub fn show(app: &mut App, ui: &mut Ui) {
    let full = ui.available_rect_before_wrap();
    let bar = Rect::from_min_size(full.min, vec2(full.width(), 46.0));
    top(app, ui, bar);
    let area = Rect::from_min_max(pos2(full.left(), bar.bottom()), full.max);
    let round = egui::CornerRadius { nw: 0, ne: 0, sw: 10, se: 10 };
    ui.painter().rect_filled(area, round, theme::SUNKEN);
    if !ui.input(|i| i.pointer.has_pointer()) {
        app.texture.pics.over = None;
    }
    match app.texture.view {
        View::Model => object(app, ui, area),
        View::Canvas => {
            app.texture.pics.over = None;
            canvas::show(app, ui, area)
        }
        View::Both => {
            let w = (area.width() * 0.5).round();
            object(app, ui, Rect::from_min_max(area.min, pos2(area.left() + w - 1.0, area.bottom())));
            canvas::show(app, ui, Rect::from_min_max(pos2(area.left() + w + 1.0, area.top()), area.max));
            ui.painter().vline(area.left() + w, area.y_range(), Stroke::new(2.0, theme::BG));
        }
    }
    let painted = texture(app).is_some();
    if let Some(j) = &app.texture.job {
        let p = ui.painter().with_clip_rect(area);
        p.rect_filled(area, round, Color32::from_black_alpha(90));
        model::waiting(&p, area, ui.ctx(), t(j.text));
    } else if app.texture.making.is_some() {
        let p = ui.painter().with_clip_rect(area);
        p.rect_filled(area, round, Color32::from_black_alpha(90));
        model::waiting(&p, area, ui.ctx(), t("texture.doing.create"));
    } else if !painted && app.texture.model.as_ref().is_none_or(|m| m.error().is_none()) {
        begin(app, ui, area);
    }
    if painted {
        hints(app, ui, area);
    }
}

/// Card over an object without texture.
fn begin(app: &mut App, ui: &mut Ui, area: Rect) {
    let Some(tg) = app.texture.target else { return };
    let w = 380.0f32.min(area.width() - 24.0);
    egui::Area::new(ui.scope_id().with("begin"))
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(pos2(area.center().x, area.bottom() - 16.0))
        .order(egui::Order::Middle)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(theme::mix(theme::PANEL, theme::RAISED, 0.5))
                .corner_radius(14)
                .stroke((1.0, theme::BORDER))
                .inner_margin(16)
                .show(ui, |ui| {
                    ui.set_width(w - 32.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(t("texture.begin.title")).font(theme::semibold(16.0)));
                        ui.label(RichText::new(t("texture.begin.hint")).color(theme::TEXT_DIM).size(12.5));
                        ui.add_space(4.0);
                        if widgets::primary(ui, &format!("{}  {}", icon::PAINT_BRUSH, t("texture.begin")))
                            .clicked()
                        {
                            let size = app.texture.new_size;
                            start(app, tg, size);
                        }
                    });
                    widgets::section(
                        ui,
                        "texture new",
                        icon::SLIDERS_HORIZONTAL,
                        t("texture.fine"),
                        false,
                        |_| {},
                        |ui| {
                            ui.label(
                                RichText::new(t("texture.size.hint")).color(theme::TEXT_FAINT).size(11.5),
                            );
                            let o = [
                                (1024, t("texture.size.1k"), "1024 × 1024"),
                                (2048, t("texture.size.2k"), "2048 × 2048"),
                                (4096, t("texture.size.4k"), "4096 × 4096"),
                            ];
                            if let Some(s) = widgets::segmented(ui, app.texture.new_size, &o) {
                                app.texture.new_size = s;
                            }
                        },
                    );
                });
        });
}

/// Names of the parts of an object: one for each material.
fn part_name(app: &mut App, p: &Project, n: &Node, i: usize) -> String {
    let name = match &n.kind {
        NodeKind::Model(m) => m.materials.get(&i).map(|m| m.name.clone()).or_else(|| {
            app.engine
                .models()
                .model_info(&p.media(m.media)?.path)
                .ok()?
                .materials
                .get(i)
                .map(|m| m.name.clone())
        }),
        _ => None,
    }
    .unwrap_or_default();
    if name.is_empty() { tf("texture.part", &[("n", &(i + 1).to_string())]) } else { name }
}

fn top(app: &mut App, ui: &mut Ui, bar: Rect) {
    let p = app.editor.snapshot();
    let Some(tg) = app.texture.target else { return };
    let mut ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(bar.shrink2(vec2(10.0, 7.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    ui.spacing_mut().item_spacing.x = 6.0;
    // What is being painted, and the way to change it.
    let Some(n) = p.scene(tg.scene).and_then(|s| s.node(tg.node)) else { return };
    let narrow = bar.width() < 820.0;
    let name = if model::parts(app, &p, n) > 1 {
        format!("{}  ·  {}", n.name, part_name(app, &p, n, tg.material))
    } else {
        n.name.clone()
    };
    let middle = if narrow { 210.0 } else { 270.0 };
    let side = ((bar.width() - middle) * 0.5 - 24.0).max(90.0);
    let ic = if matches!(n.kind, NodeKind::Shape { shape: ve_core::Shape::Sphere, .. }) {
        icon::SPHERE
    } else {
        icon::CUBE
    };
    let g = widgets::elide(&ui, &name, theme::semibold(13.5), theme::TEXT, side.min(260.0) - 62.0);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 62.0, 32.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("texture.object")));
    let k = ui.painter();
    k.rect_filled(r, 8.0, if resp.hovered() { theme::RAISED_2 } else { theme::RAISED });
    widgets::focus_ring(&ui, &resp, r, 8.0);
    k.text(r.left_center() + vec2(17.0, 0.0), Align2::CENTER_CENTER, ic, theme::regular(17.0), theme::ACCENT);
    k.galley(pos2(r.left() + 32.0, r.center().y - g.size().y * 0.5), g, theme::TEXT);
    k.text(
        r.right_center() - vec2(14.0, 0.0),
        Align2::CENTER_CENTER,
        icon::CARET_DOWN,
        theme::regular(11.0),
        theme::TEXT_DIM,
    );
    egui::Popup::menu(&resp).show(|ui| {
        ui.set_min_width(240.0);
        objects(app, ui, &p);
    });
    resp.on_hover_text(t("texture.object.tip"));

    let mid = Rect::from_center_size(bar.center(), vec2(middle, 30.0));
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(mid));
    let o = [
        (View::Model, t("texture.view.model"), t("texture.view.model.tip")),
        (View::Canvas, t("texture.view.canvas"), t("texture.view.canvas.tip")),
        (View::Both, t("texture.view.both"), t("texture.view.both.tip")),
    ];
    if let Some(v) = widgets::segmented(&mut c, app.texture.view, &o) {
        app.texture.view = v;
    }

    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let painted = texture(app).is_some();
        ui.add_enabled_ui(painted && app.texture.job.is_none(), |ui| {
            if widgets::icon_button(ui, icon::EXPORT, t("texture.export.tip")).clicked() {
                app.picker.open(
                    ui.ctx(),
                    Purpose::Texture(super::Pick::Export),
                    Request { title: t("texture.export.title").into(), ..Default::default() },
                );
            }
        });
        if widgets::icon_button(ui, icon::CORNERS_OUT, t("texture.center")).clicked() {
            (app.texture.orbit, app.texture.fit) = (model::start_camera(), true);
            app.texture.flat.reset();
        }
        if app.texture.view != View::Model {
            let b = widgets::icon_button(ui, icon::EYE, t("texture.see.tip"));
            widgets::popup(&b, |ui| canvas::channel_menu(app, ui));
        }
        if painted && !p.sequences.iter().any(|s| s.clips().any(|c| c.source == Source::Scene(tg.scene))) {
            let text = if narrow {
                icon::FILM_SLATE.to_owned()
            } else {
                format!("{}  {}", icon::FILM_SLATE, t("texture.use"))
            };
            if ui
                .add(
                    egui::Button::new(RichText::new(text).font(theme::medium(13.0)))
                        .fill(theme::RAISED)
                        .min_size(vec2(0.0, 30.0)),
                )
                .on_hover_text(t("texture.use.tip"))
                .clicked()
            {
                use_in_video(app);
            }
        }
    });
}

/// List of everything that can be painted.
fn objects(app: &mut App, ui: &mut Ui, p: &Project) {
    egui::ScrollArea::vertical().max_height((ui.ctx().content_rect().height() - 260.0).max(200.0)).show(
        ui,
        |ui| {
            for s in &p.scenes {
                let list: Vec<&Node> = s.nodes.iter().filter(|n| super::can_paint(n)).collect();
                if list.is_empty() {
                    continue;
                }
                ui.add_space(4.0);
                ui.label(RichText::new(&s.name).font(theme::medium(11.5)).color(theme::TEXT_FAINT));
                for n in list {
                    let parts = model::parts(app, p, n).max(1);
                    for i in 0..parts {
                        let tg = Target { scene: s.id, node: n.id, material: i };
                        let name = if parts > 1 {
                            format!("{}  ·  {}", n.name, part_name(app, p, n, i))
                        } else {
                            n.name.clone()
                        };
                        let mark = if texture_of(p, &tg).is_some() { icon::PAINT_BRUSH } else { "" };
                        let b = widgets::menu_item(
                            ui,
                            if app.texture.target == Some(tg) { icon::CHECK } else { icon::CUBE },
                            &name,
                            mark,
                        );
                        if b.clicked() {
                            choose(app, tg);
                            ui.close();
                        }
                    }
                }
            }
        },
    );
    ui.separator();
    if widgets::menu_item(ui, icon::PLUS, t("texture.empty.cube"), "").clicked() {
        super::paint_shape(app, ve_core::Shape::Cube, t("texture.cube"));
        ui.close();
    }
    if widgets::menu_item(ui, icon::PLUS, t("texture.empty.sphere"), "").clicked() {
        super::paint_shape(app, ve_core::Shape::Sphere, t("texture.sphere"));
        ui.close();
    }
}

/// The object, where it is painted directly.
fn object(app: &mut App, ui: &mut Ui, view: Rect) {
    let resp = ui.interact(view, ui.scope_id().with("texture object"), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, t("texture.view.model")));
    let ink = ui.painter_at(view);
    let m = app.texture.model.as_ref();
    if let Some(e) = m.and_then(|m| m.error()) {
        ink.text(
            view.center() - vec2(0.0, 24.0),
            Align2::CENTER_CENTER,
            icon::WARNING_CIRCLE,
            theme::regular(40.0),
            theme::DANGER,
        );
        ink.text(
            view.center() + vec2(0.0, 18.0),
            Align2::CENTER_CENTER,
            t("texture.cannot"),
            theme::semibold(16.0),
            theme::TEXT,
        );
        ink.text(
            view.center() + vec2(0.0, 42.0),
            Align2::CENTER_CENTER,
            super::capital(e),
            theme::regular(12.5),
            theme::TEXT_DIM,
        );
        return;
    }
    if m.and_then(|m| m.ready()).is_none() {
        // Choosing something else for the same object keeps its last picture meanwhile.
        if let (Some(i), Some(rs)) = (app.texture.picture.image().cloned(), app.render_state.clone()) {
            let id = app.texture.pics.model.show(&rs, &i);
            ink.image(id, view, FULL, Color32::from_gray(90));
        }
        model::waiting(&ink, view, ui.ctx(), t("texture.preparing"));
        return;
    }
    let s = &mut app.texture;
    if s.fit
        && let Some(r) = s.model.as_ref().and_then(|m| m.ready())
    {
        (s.fit, s.narrow) = (false, 1.0);
        model::fit(&mut s.orbit, r.reach);
    }
    // The same is seen when the view gets narrower.
    let narrow = view.aspect_ratio().clamp(0.2, 1.0);
    if narrow != s.narrow {
        s.orbit.distance *= s.narrow / narrow;
        s.narrow = narrow;
    }
    let lens = Lens::new(&app.texture.orbit.to_view(), view);
    hand::run(app, ui, &resp, view, Place::Model(lens));
    hand::drain(app, ui.ctx());
    picture(app, ui, view);
    if let Some(i) = app.texture.picture.image().cloned()
        && let Some(rs) = app.render_state.clone()
    {
        let id = app.texture.pics.model.show(&rs, &i);
        ink.image(id, view, FULL, Color32::WHITE);
    }
    let lens = Lens::new(&app.texture.orbit.to_view(), view);
    marks(app, ui, &resp, &ink, &lens);
}
const FULL: Rect = Rect { min: Pos2::ZERO, max: Pos2::new(1.0, 1.0) };

/// Draws the object, with fewer points while something moves if this computer needs it.
fn picture(app: &mut App, ui: &Ui, view: Rect) {
    let Some(rs) = app.render_state.clone() else { return };
    let ctx = ui.ctx();
    let now = ctx.input(|i| i.time);
    let moving = now < app.texture.moving
        || app.texture.hand.as_ref().is_some_and(|h| h.model && matches!(h.act, hand::Act::Stroke))
        || !app.texture.queue.is_empty();
    // A processor drawing in place of a graphics card: begin low.
    let slow = rs.adapter.get_info().device_type == wgpu::DeviceType::Cpu;
    let s = &mut app.texture;
    if slow && s.quality == 1.0 {
        s.quality = 0.4;
    }
    if let Some(at) = s.drew.take()
        && moving
    {
        let ms = at.elapsed().as_secs_f32() * 1000.0;
        if ms > 45.0 {
            s.quality = (s.quality * (32.0 / ms).sqrt().clamp(0.6, 0.95)).max(0.2);
        } else if ms < 20.0 {
            s.quality = (s.quality * 1.08).min(0.99);
        }
    }
    let full = view.size() * ctx.pixels_per_point();
    let k = if moving { s.quality } else { (1800.0 / full.max_elem()).min(1.0) };
    let size = ((full.x * k).round().max(16.0) as u32, (full.y * k).round().max(16.0) as u32);
    if moving {
        ctx.request_repaint_after_secs(0.12);
    }
    // Nothing is taken out of the engine while a thread has the document.
    let hold = s.job.is_some();
    let Some(m) = s.model.take() else { return };
    let mut pic = std::mem::take(&mut s.picture);
    let orbit = s.orbit;
    let drawn = m.ready().is_some_and(|r| model::draw(app, r, &mut pic, &orbit, size, hold));
    let s = &mut app.texture;
    (s.model, s.picture) = (Some(m), pic);
    // One more frame, to know how long this one took.
    if drawn && moving {
        s.drew = Some(std::time::Instant::now());
        ctx.request_repaint();
    }
}

/// Brush and other marks over the object.
fn marks(app: &mut App, ui: &Ui, resp: &egui::Response, ink: &egui::Painter, l: &Lens) {
    let Some(pos) = resp.hover_pos() else {
        app.texture.pics.over = None;
        return;
    };
    if let Some(h) = app.texture.hand.as_ref().filter(|h| h.model) {
        match h.act {
            hand::Act::Orbit => {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                return;
            }
            hand::Act::Gradient(_, from) => gradient_line(ink, from, h.last),
            _ => {}
        }
    }
    let found = app.texture.model.as_ref().and_then(|m| m.ready()).map(|r| r.look(l.ray(pos)));
    let painted = texture(app).is_some();
    let s = &mut app.texture;
    s.pics.over = None;
    if let Some(uv) = s.source.filter(|_| s.tool == Tool::Clone)
        && let Some(h) = s.model.as_ref().and_then(|m| m.ready()).and_then(|r| r.mesh.surface_at(uv))
        && let Some(p) = l.place(h.position)
    {
        target_mark(ink, p);
    }
    match found {
        Some(model::Found::Here(h)) if painted => {
            s.pics.over = Some(h.uv - h.uv.floor());
            match s.tool {
                Tool::Fill | Tool::Gradient | Tool::Pick => {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                    tool_mark(ink, pos, s.tool, s.stuff.color);
                }
                _ => {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::None);
                    let r = hand::ring(l, &h, s.pencil.size);
                    ink.add(Shape::closed_line(r.clone(), Stroke::new(3.4, Color32::from_black_alpha(150))));
                    ink.add(Shape::closed_line(r, Stroke::new(1.5, Color32::WHITE)));
                    ink.circle_filled(pos, 1.4, Color32::WHITE);
                }
            }
        }
        Some(model::Found::Other(_)) => {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            egui::Tooltip::always_open(
                ui.ctx().clone(),
                ui.layer_id(),
                ui.scope_id().with("other"),
                egui::PopupAnchor::Pointer,
            )
            .show(|ui| ui.label(t("texture.other_part")));
        }
        _ => ui.ctx().set_cursor_icon(egui::CursorIcon::Grab),
    }
}

/// Small picture of the tool next to the pointer.
pub fn tool_mark(ink: &egui::Painter, p: Pos2, k: Tool, c: [f32; 3]) {
    let (ic, q) = (
        match k {
            Tool::Fill => icon::PAINT_BUCKET,
            Tool::Pick => icon::EYEDROPPER,
            _ => icon::GRADIENT,
        },
        p + vec2(20.0, 18.0),
    );
    ink.circle(q, 13.0, Color32::from_black_alpha(190), Stroke::new(2.0, theme::rgb(c)));
    ink.text(q, Align2::CENTER_CENTER, ic, theme::regular(14.0), Color32::WHITE);
}
/// Place where the clone tool copies from.
pub fn target_mark(ink: &egui::Painter, p: Pos2) {
    for (w, c) in [(3.5, Color32::from_black_alpha(140)), (1.5, theme::KEY)] {
        ink.circle_stroke(p, 8.0, Stroke::new(w, c));
        for d in [vec2(13.0, 0.0), vec2(0.0, 13.0)] {
            ink.line_segment([p - d, p + d], Stroke::new(w, c));
        }
    }
}
/// From the beginning to the end of a gradient.
pub fn gradient_line(ink: &egui::Painter, a: Pos2, b: Pos2) {
    ink.line_segment([a, b], Stroke::new(3.5, Color32::from_black_alpha(120)));
    ink.line_segment([a, b], Stroke::new(1.5, Color32::WHITE));
    ink.circle(a, 5.0, theme::ACCENT, Stroke::new(1.5, Color32::WHITE));
    ink.circle(b, 5.0, Color32::WHITE, Stroke::new(1.5, theme::ACCENT));
}

/// What can be done now, in one line.
fn hints(app: &mut App, ui: &Ui, area: Rect) {
    let s: &State = &app.texture;
    let tool = match s.tool {
        Tool::Clone if s.source.is_none() => "texture.hint.clone_from",
        Tool::Clone => "texture.hint.clone",
        Tool::Fill => "texture.hint.fill",
        Tool::Gradient => "texture.hint.gradient",
        Tool::Pick => "texture.hint.pick",
        Tool::Erase => "texture.hint.erase",
        Tool::Blur => "texture.hint.blur",
        Tool::Smudge => "texture.hint.smudge",
        Tool::Brush => "texture.hint.brush",
    };
    let way = if s.view == View::Canvas { "texture.hint.move_canvas" } else { "texture.hint.turn" };
    let text = format!("{}   ·   {}", t(tool), t(way));
    let g =
        widgets::elide(ui, &text, theme::regular(12.0), Color32::from_white_alpha(190), area.width() - 40.0);
    let r = Rect::from_center_size(pos2(area.center().x, area.bottom() - 20.0), g.size() + vec2(20.0, 9.0));
    let p = ui.painter().with_clip_rect(area);
    p.rect_filled(r, r.height() * 0.5, Color32::from_black_alpha(110));
    p.galley(r.center() - g.size() * 0.5, g, Color32::WHITE);
}
