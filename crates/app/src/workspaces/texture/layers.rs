//! Right panel: the layers, from the top one to the background.
use super::{Pick, ask_picture, change, color_of, free_name, in_engine, presets, run, texture};
use crate::{
    app::App,
    i18n::t,
    theme::{self, icon},
    widgets::{
        self, color,
        param::{Spec, slider},
    },
};
use egui::{
    Align2, Color32, ColorImage, CursorIcon, Frame, Margin, Rect, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, pos2, vec2,
};
use ve_core::*;
use ve_paint::{LayerId, LayerKind, Noise, NoiseKind, PaintMaterial};

/// What is shown of a layer. Kept apart from the document, which may be in another thread.
#[derive(Clone)]
pub struct Row {
    id: LayerId,
    name: String,
    visible: bool,
    opacity: f32,
    blend: BlendMode,
    clip: bool,
    lock: bool,
    kind: LayerKind,
}
/// What is shown of the document.
#[derive(Default)]
pub struct List {
    /// From the top.
    rows: Vec<Row>,
    active: Option<LayerId>,
    back: PaintMaterial,
    relief: f32,
    has_relief: bool,
}

const ROW: f32 = 50.0;

/// Brings the list up to date, and the small pictures when nothing is being painted.
fn refresh(app: &mut App, ui: &Ui, id: TextureId) {
    if app.texture.job.is_some() {
        return;
    }
    let Some(d) = app.engine.paint(id) else { return };
    let s = &mut app.texture;
    s.list = List {
        rows: d
            .layers()
            .rev()
            .map(|l| Row {
                id: l.id,
                name: l.name.clone(),
                visible: l.visible,
                opacity: l.opacity,
                blend: l.blend,
                clip: l.clip,
                lock: l.lock_alpha,
                kind: l.kind.clone(),
            })
            .collect(),
        active: d.active_layer(),
        back: d.background(),
        relief: d.height_scale(),
        has_relief: d.layers().any(|l| l.channels().has(ve_paint::Channel::Height)),
    };
    let key = Some((id, d.revision()));
    if s.pics.layers_of == key
        || s.hand.is_some()
        || !s.queue.is_empty()
        || ui.input(|i| i.pointer.any_down())
    {
        return;
    }
    s.pics.layers_of = key;
    let keep: Vec<LayerId> = d.layers().map(|l| l.id).collect();
    s.pics.layers.retain(|k, _| keep.contains(k));
    for l in keep {
        let Some(p) = d.layer_thumbnail(l, 64) else { continue };
        let img = ColorImage::from_rgba_unmultiplied([64, 64], p.as_raw());
        match s.pics.layers.get_mut(&l) {
            Some(t) => t.set(img, egui::TextureOptions::LINEAR),
            None => {
                s.pics.layers.insert(l, ui.ctx().load_texture("layer", img, egui::TextureOptions::LINEAR));
            }
        }
    }
}

/// Draws the panel.
pub fn show(app: &mut App, ui: &mut Ui) {
    let Some(id) = texture(app) else {
        let r = ui.available_rect_before_wrap();
        ui.painter().text(
            r.center_top() + vec2(0.0, 70.0),
            Align2::CENTER_CENTER,
            icon::STACK,
            theme::regular(34.0),
            theme::TEXT_FAINT,
        );
        let g = widgets::wrapped(
            ui,
            t("texture.layers.none"),
            theme::regular(12.5),
            theme::TEXT_FAINT,
            r.width() - 40.0,
            3,
            egui::Align::Center,
        );
        ui.painter().galley(pos2(r.center().x, r.top() + 98.0), g, theme::TEXT_FAINT);
        return;
    };
    refresh(app, ui, id);
    let free = app.texture.job.is_none();
    Frame::new().inner_margin(Margin { left: 12, right: 12, top: 10, bottom: 10 }).show(ui, |ui| {
        ui.add_enabled_ui(free, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(t("texture.layers")).font(theme::semibold(14.5)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let b = ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!("{}  {}", icon::PLUS, t("texture.add")))
                                    .font(theme::medium(13.0)),
                            )
                            .fill(theme::RAISED)
                            .min_size(vec2(0.0, 30.0))
                            .corner_radius(8),
                        )
                        .on_hover_text(t("texture.add.tip"));
                    widgets::popup(&b, |ui| add(app, ui));
                });
            });
            ui.add_space(4.0);
            // The settings of the layer stay in sight however many layers there are.
            let rows = app.texture.list.rows.len() as f32 * (ROW + 4.0);
            let most = (ui.available_height() - 290.0).max(3.0 * ROW);
            ScrollArea::vertical()
                .id_salt("texture layers")
                .max_height(rows.min(most))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    list(app, ui);
                });
            ui.spacing_mut().item_spacing.y = 4.0;
            background(app, ui);
            ui.add_space(8.0);
            ScrollArea::vertical()
                .id_salt("texture layer")
                .auto_shrink(false)
                .show(ui, |ui| settings(app, ui));
        })
    });
}

fn list(app: &mut App, ui: &mut Ui) {
    let rows = app.texture.list.rows.clone();
    let top = ui.cursor().top();
    let n = rows.len();
    for l in &rows {
        row(app, ui, l, n);
    }
    let Some(id) = app.texture.dragging else { return };
    let Some(from) = rows.iter().position(|l| l.id == id) else {
        app.texture.dragging = None;
        return;
    };
    let Some(p) = ui.input(|i| i.pointer.interact_pos()) else { return };
    let gap = drop_gap(p.y - top, n);
    let moves = gap != from && gap != from + 1;
    let y = top + gap as f32 * (ROW + 4.0) - 2.0;
    if moves {
        ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(3.0, theme::ACCENT));
    }
    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    if ui.input(|i| i.pointer.any_released()) {
        app.texture.dragging = None;
        if moves {
            change(app, |d| d.move_layer(id, index_from_bottom(from, gap, n)));
        }
    }
}
/// Space between rows nearest to a height: 0 is over the first.
fn drop_gap(y: f32, n: usize) -> usize {
    (y / (ROW + 4.0)).round().clamp(0.0, n as f32) as usize
}
/// Position for the document of the row `from` (from the top) dropped in a space, once it is out of its place.
fn index_from_bottom(from: usize, gap: usize, n: usize) -> usize {
    let to = if gap > from { gap - 1 } else { gap };
    n - 1 - to.min(n - 1)
}

fn row(app: &mut App, ui: &mut Ui, l: &Row, n: usize) {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click_and_drag());
    let on = app.texture.list.active == Some(l.id);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), on, &l.name));
    let dim = if l.visible { 1.0 } else { 0.4 };
    let p = ui.painter().clone();
    let lifted = app.texture.dragging == Some(l.id);
    p.rect_filled(
        r,
        9.0,
        if on {
            theme::ACCENT_SOFT
        } else if resp.hovered() {
            theme::RAISED_2
        } else {
            theme::RAISED
        },
    );
    if on {
        p.rect_stroke(r, 9.0, Stroke::new(1.5, theme::ACCENT), StrokeKind::Inside);
    } else {
        widgets::focus_ring(ui, &resp, r, 9.0);
    }
    let x = r.left() + if l.clip { 48.0 } else { 36.0 };
    if l.clip {
        p.text(
            pos2(x - 8.0, r.center().y),
            Align2::CENTER_CENTER,
            icon::ARROW_ELBOW_LEFT_DOWN,
            theme::regular(13.0),
            theme::TEXT_DIM,
        );
    }
    let pic = Rect::from_min_size(pos2(x, r.top() + 6.0), vec2(38.0, 38.0));
    presets::checker(&p, pic, 6.5);
    if let Some(t) = app.texture.pics.layers.get(&l.id) {
        p.image(
            t.id(),
            pic,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE.gamma_multiply(dim),
        );
    }
    p.rect_stroke(pic, 4.0, Stroke::new(1.0, theme::BORDER), StrokeKind::Outside);
    let text = Rect::from_min_max(pos2(pic.right() + 9.0, r.top()), pos2(r.right() - 30.0, r.bottom()));

    let inside = |ui: &mut Ui, r: Rect| {
        ui.new_child(
            egui::UiBuilder::new()
                .max_rect(r)
                .id_salt(("layer", l.id))
                .layout(egui::Layout::centered_and_justified(egui::Direction::LeftToRight)),
        )
    };
    let mut eye = inside(ui, Rect::from_center_size(pos2(r.left() + 18.0, r.center().y), vec2(26.0, 26.0)));
    if widgets::icon_toggle(
        &mut eye,
        if l.visible { icon::EYE } else { icon::EYE_SLASH },
        t(if l.visible { "texture.hide" } else { "texture.unhide" }),
        false,
        26.0,
    )
    .clicked()
    {
        let (id, v) = (l.id, !l.visible);
        change(app, |d| d.set_visible(id, v));
    }

    if app.texture.renaming.as_ref().is_some_and(|x| x.0 == l.id) {
        let mut ui = inside(ui, text.shrink2(vec2(0.0, 11.0)));
        let Some((id, name)) = &mut app.texture.renaming else { return };
        let (id, e) = (*id, ui.add(egui::TextEdit::singleline(name).font(theme::medium(13.0))));
        let new = name.trim().to_owned();
        if e.lost_focus() {
            app.texture.renaming = None;
            if !ui.input(|i| i.key_pressed(egui::Key::Escape)) && !new.is_empty() && new != l.name {
                change(app, |d| d.rename_layer(id, &new));
            }
        } else {
            e.request_focus();
        }
    } else {
        let g = widgets::elide(ui, &l.name, theme::medium(13.0), theme::TEXT, text.width());
        p.galley_with_override_text_color(
            pos2(text.left(), r.center().y - 17.0),
            g,
            theme::TEXT.gamma_multiply(dim),
        );
        let mut sub = kind_name(&l.kind).to_owned();
        if l.opacity < 0.995 {
            sub = format!("{sub} · {} %", (l.opacity * 100.0).round());
        }
        if l.blend != BlendMode::Normal {
            sub = format!("{sub} · {}", t(&format!("blend.{:?}", l.blend)));
        }
        let g = widgets::elide(ui, &sub, theme::regular(11.0), theme::TEXT_FAINT, text.width());
        p.galley(pos2(text.left(), r.center().y + 2.0), g, theme::TEXT_FAINT);
    }

    let mut more = inside(ui, Rect::from_center_size(pos2(r.right() - 17.0, r.center().y), vec2(24.0, 24.0)));
    let b = widgets::icon_toggle(&mut more, icon::DOTS_THREE_VERTICAL, t("texture.more"), false, 24.0);
    widgets::popup(&b, |ui| menu(app, ui, l, n));
    resp.context_menu(|ui| {
        ui.set_min_width(180.0);
        menu(app, ui, l, n);
    });
    if resp.clicked() || resp.drag_started() {
        let id = l.id;
        if let Some(d) = in_engine(app) {
            d.set_active_layer(id);
        }
    }
    if resp.double_clicked() {
        app.texture.renaming = Some((l.id, l.name.clone()));
    }
    if resp.drag_started() {
        app.texture.dragging = Some(l.id);
    }
    if lifted {
        p.rect_filled(r, 9.0, Color32::from_black_alpha(110));
    }
}
fn kind_name(k: &LayerKind) -> &'static str {
    t(match k {
        LayerKind::Paint => "texture.kind.paint",
        LayerKind::Fill(_) => "texture.kind.fill",
        LayerKind::Noise(_) => "texture.kind.noise",
        LayerKind::Image(_) => "texture.kind.image",
    })
}

fn menu(app: &mut App, ui: &mut Ui, l: &Row, n: usize) {
    let id = l.id;
    let bottom = app.texture.list.rows.last().is_some_and(|x| x.id == id);
    if widgets::menu_item(ui, icon::PENCIL_SIMPLE, t("texture.rename"), "").clicked() {
        app.texture.renaming = Some((id, l.name.clone()));
        ui.close();
    }
    if widgets::menu_item(ui, icon::COPY, t("texture.duplicate"), "").clicked() {
        change(app, |d| d.duplicate_layer(id).map(|_| ()));
        ui.close();
    }
    ui.add_enabled_ui(!bottom, |ui| {
        if widgets::menu_item(ui, icon::ARROWS_MERGE, t("texture.merge"), "").clicked() {
            run(app, "texture.doing.merge", None, move |d| d.merge_down(id));
            ui.close();
        }
    });
    if l.kind == LayerKind::Paint {
        if widgets::menu_item(ui, icon::BROOM, t("texture.clear"), "").clicked() {
            change(app, |d| d.clear_layer(id));
            ui.close();
        }
    } else if widgets::menu_item(ui, icon::PAINT_BRUSH, t("texture.rasterize"), "").clicked() {
        run(app, "texture.doing.merge", None, move |d| d.rasterize_layer(id));
        ui.close();
    }
    ui.separator();
    if widgets::menu_danger(ui, icon::TRASH, t("texture.delete"), "").clicked() {
        // There is always something to paint on.
        change(app, |d| {
            d.remove_layer(id)?;
            if n == 1 {
                let name = free_name(d, "texture.layer.paint");
                d.add_layer(&name, LayerKind::Paint);
            }
            Ok(())
        });
        ui.close();
    }
}

/// Mesh of the object, for patterns that follow its shape.
fn mesh(app: &App) -> Option<std::sync::Arc<ve_paint::MeshIndex>> {
    app.texture.model.as_ref().and_then(|m| m.ready()).map(|r| r.mesh.clone())
}

/// What can be added.
fn add(app: &mut App, ui: &mut Ui) {
    ui.set_width(252.0);
    if widgets::menu_item(ui, icon::PAINT_BRUSH, t("texture.add.paint"), "").clicked() {
        change(app, |d| {
            let n = free_name(d, "texture.layer.paint");
            d.add_layer(&n, LayerKind::Paint);
            Ok(())
        });
        ui.close();
    }
    if widgets::menu_item(ui, icon::PAINT_BUCKET, t("texture.add.fill"), "").clicked() {
        let m = app.texture.stuff.material(Default::default());
        change(app, |d| {
            let n = free_name(d, "texture.layer.fill");
            d.add_layer(&n, LayerKind::Fill(m));
            Ok(())
        });
        ui.close();
    }
    if widgets::menu_item(ui, icon::IMAGE, t("texture.add.image"), "").clicked() {
        ask_picture(app, ui.ctx(), Pick::Layer);
        ui.close();
    }
    ui.separator();
    ui.label(RichText::new(t("texture.add.patterns")).font(theme::medium(11.5)).color(theme::TEXT_FAINT));
    let list = presets::patterns();
    for (r, three) in list.chunks(3).enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (c, p) in three.iter().enumerate() {
                let (resp, pic) = widgets::tile(ui, vec2(80.0, 84.0), t(p.text), false);
                if let Some(x) = app.texture.pics.pattern(ui.ctx(), r * 3 + c) {
                    egui::Image::new((x.id(), pic.size())).corner_radius(7).paint_at(ui, pic);
                }
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    let (noise, name, mesh) = (p.noise, t(p.text), mesh(app));
                    run(app, "texture.doing.pattern", None, move |d| {
                        d.add_named_noise_layer(name, noise, mesh.as_deref()).map(|_| ())
                    });
                    ui.close();
                }
            }
        });
    }
}

/// What there is where nothing was painted: always the last.
fn background(app: &mut App, ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    ui.painter().rect_filled(r, 9.0, theme::RAISED.gamma_multiply(0.6));
    ui.painter().text(
        r.left_center() + vec2(18.0, 0.0),
        Align2::CENTER_CENTER,
        icon::PAINT_ROLLER,
        theme::regular(16.0),
        theme::TEXT_DIM,
    );
    ui.painter().text(
        r.left_center() + vec2(36.0, 0.0),
        Align2::LEFT_CENTER,
        t("texture.background"),
        theme::medium(13.0),
        theme::TEXT_DIM,
    );
    let mut side = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(r.shrink2(vec2(8.0, 6.0)))
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    let back = app.texture.list.back;
    let mut c = color_of(&back);
    if color::swatch3(&mut side, &mut c) {
        let a = back.color.map_or(1.0, |c| c[3]);
        change(app, |d| d.set_background(PaintMaterial { color: Some([c[0], c[1], c[2], a]), ..back }));
    }
    ui.interact(r.with_max_x(r.right() - 70.0), ui.scope_id().with("background"), Sense::hover())
        .on_hover_text(t("texture.background.tip"));
}

/// Settings of the layer in use.
fn settings(app: &mut App, ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 4.0;
    let Some(l) =
        app.texture.list.active.and_then(|a| app.texture.list.rows.iter().find(|l| l.id == a)).cloned()
    else {
        return;
    };
    let id = l.id;
    let g = widgets::elide(ui, &l.name, theme::semibold(13.0), theme::TEXT, ui.available_width());
    ui.label(g);
    let mut o = l.opacity;
    if slider(ui, &Spec::new(t("texture.layer.opacity"), 0.0, 1.0, 1.0).percent(), &mut o) {
        change(app, |d| d.set_opacity(id, o));
    }
    match l.kind {
        LayerKind::Fill(m) => {
            widgets::field(ui, t("texture.color"), |ui| {
                let mut c = color_of(&m);
                if color::swatch3(ui, &mut c) {
                    change(app, |d| {
                        d.set_fill(id, PaintMaterial { color: Some([c[0], c[1], c[2], 1.0]), ..m })
                    });
                }
            });
            let b = ui
                .add_sized(
                    vec2(ui.available_width(), 30.0),
                    egui::Button::new(RichText::new(t("texture.fill.use")).font(theme::medium(12.5)))
                        .fill(theme::RAISED),
                )
                .on_hover_text(t("texture.fill.use.tip"));
            if b.clicked() {
                let m = app.texture.stuff.material(Default::default());
                change(app, |d| d.set_fill(id, m));
            }
        }
        LayerKind::Noise(n) => pattern(app, ui, id, n),
        LayerKind::Image(_) => {
            ui.label(RichText::new(t("texture.image.hint")).color(theme::TEXT_DIM).size(12.0));
            if app.texture.view == super::View::Model
                && ui
                    .add_sized(
                        vec2(ui.available_width(), 30.0),
                        egui::Button::new(RichText::new(t("texture.image.show")).font(theme::medium(12.5)))
                            .fill(theme::RAISED),
                    )
                    .clicked()
            {
                app.texture.view = super::View::Both;
            }
        }
        LayerKind::Paint => {}
    }
    ui.add_space(4.0);
    widgets::section(
        ui,
        "texture layer fine",
        icon::SLIDERS_HORIZONTAL,
        t("texture.fine"),
        false,
        |_| {},
        |ui| {
            let names: Vec<String> =
                BlendMode::ALL.iter().map(|b| t(&format!("blend.{b:?}")).to_owned()).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            widgets::field(ui, t("texture.blend"), |ui| {
                if let Some(i) = widgets::combo(
                    ui,
                    "texture blend",
                    BlendMode::ALL.iter().position(|b| *b == l.blend).unwrap_or(0),
                    &names,
                ) {
                    change(app, |d| d.set_blend(id, BlendMode::ALL[i]));
                }
            });
            if widgets::switch(ui, t("texture.clip"), l.clip).on_hover_text(t("texture.clip.tip")).clicked() {
                change(app, |d| d.set_clip(id, !l.clip));
            }
            if widgets::switch(ui, t("texture.lock"), l.lock).on_hover_text(t("texture.lock.tip")).clicked() {
                change(app, |d| d.set_lock_alpha(id, !l.lock));
            }
            if app.texture.list.has_relief {
                // Of the whole texture, in hundredths of its side, which is how it is usually thought of.
                let mut h = app.texture.list.relief;
                if slider(
                    ui,
                    &Spec::new(t("texture.relief.all"), 0.0, 0.1, 0.02).percent().decimals(1),
                    &mut h,
                ) {
                    change(app, |d| d.set_height_scale(h));
                }
            }
        },
    );
}

fn pattern(app: &mut App, ui: &mut Ui, id: LayerId, old: Noise) {
    let mut n = app.texture.shaping.filter(|s| s.0 == id).map_or(old, |s| s.1);
    let was = n;
    for (k, m) in [("texture.pattern.high", &mut n.high), ("texture.pattern.low", &mut n.low)] {
        let Some(mut c) = m.color else { continue };
        widgets::field(ui, t(k), |ui| {
            let mut x = [c[0], c[1], c[2]];
            if color::swatch3(ui, &mut x) {
                c[..3].copy_from_slice(&x);
                m.color = Some(c);
            }
        });
    }
    let mut s = n.scale as f32;
    if n.kind != NoiseKind::Grain
        && slider(ui, &Spec::new(t("texture.pattern.scale"), 1.0, 40.0, 5.0).decimals(0).log(true), &mut s)
    {
        n.scale = s.round().clamp(1.0, 512.0) as u32;
    }
    slider(ui, &Spec::new(t("texture.pattern.amount"), -1.0, 1.0, 0.0).percent(), &mut n.balance);
    slider(ui, &Spec::new(t("texture.pattern.contrast"), 0.2, 8.0, 1.5).decimals(1), &mut n.contrast);
    if ui
        .add_sized(
            vec2(ui.available_width(), 30.0),
            egui::Button::new(
                RichText::new(format!("{}  {}", icon::DICE_FIVE, t("texture.pattern.other")))
                    .font(theme::medium(12.5)),
            )
            .fill(theme::RAISED),
        )
        .on_hover_text(t("texture.pattern.other.tip"))
        .clicked()
    {
        n.seed = n.seed.wrapping_mul(31).wrapping_add(17);
    }
    if n != was {
        // Colours are immediate. The shape takes longer, so it waits for the slider to be left.
        if (Noise { low: old.low, high: old.high, ..n }) == old {
            change(app, |d| d.set_noise(id, n, None));
        } else {
            app.texture.shaping = Some((id, n));
        }
    }
    if let Some((l, n)) = app.texture.shaping.filter(|s| s.0 == id)
        && app.texture.job.is_none()
        && !ui.input(|i| i.pointer.any_down())
        && !ui.ctx().text_edit_focused()
    {
        let mesh = mesh(app);
        run(app, "texture.doing.pattern", None, move |d| d.set_noise(l, n, mesh.as_deref()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dropping_a_row_gives_its_place_in_the_document() {
        // Three layers, from the top: 0, 1, 2. In the document: 2, 1, 0.
        assert_eq!(index_from_bottom(0, 2, 3), 1);
        assert_eq!(index_from_bottom(0, 3, 3), 0);
        assert_eq!(index_from_bottom(2, 0, 3), 2);
        assert_eq!(index_from_bottom(2, 1, 3), 1);
        assert_eq!((drop_gap(-40.0, 3), drop_gap(60.0, 3), drop_gap(900.0, 3)), (0, 1, 3));
    }
}
