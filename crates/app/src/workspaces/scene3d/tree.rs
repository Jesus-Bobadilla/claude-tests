//! What there is in the scene, as a list, and the menu to add more.
use super::{
    Goal, State, ask_file, edit_once, model_box, s, shots, start,
    templates::{self, Thing},
    use_model, view,
};
use crate::{
    app::App,
    i18n::{t, tf},
    theme::{self, icon},
    widgets,
};
use egui::{Align2, Color32, Rect, RichText, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ve_core::{ops::Edge, *};

/// What travels while an object is dragged over the list.
struct Carried(NodeId);

/// Icon of an object.
pub fn icon_of(n: &Node) -> &'static str {
    match &n.kind {
        NodeKind::Empty => icon::FOLDER_SIMPLE,
        NodeKind::Model(_) => icon::CUBE_FOCUS,
        NodeKind::Shape { shape, .. } => match shape {
            Shape::Sphere => icon::SPHERE,
            Shape::Screen => icon::MONITOR_PLAY,
            Shape::Text { .. } => icon::TEXT_T,
            Shape::Cylinder => icon::CYLINDER,
            Shape::Plane => icon::SQUARE,
            _ => icon::CUBE,
        },
        NodeKind::Light(l) => match l.kind {
            LightKind::Directional => icon::SUN,
            LightKind::Point => icon::LIGHTBULB,
            LightKind::Spot => icon::FLASHLIGHT,
        },
        NodeKind::Camera(_) => icon::VIDEO_CAMERA,
        NodeKind::ShadowCatcher { .. } => icon::GHOST,
    }
}

/// Removes an object with everything inside of it.
pub(super) fn remove(app: &mut App, st: &mut State, scene: SceneId, n: NodeId) {
    edit_once(app, scene, "remove", |x| x.remove(n));
    st.selected = None;
}
/// Copies an object and selects the copy.
pub(super) fn duplicate(app: &mut App, st: &mut State, scene: SceneId, n: NodeId) {
    if let Some(c) = edit_once(app, scene, "duplicate", |x| templates::duplicate(x, n)).flatten() {
        st.selected = Some(c);
    }
}
/// Hides or shows an object.
pub(super) fn toggle_visible(app: &mut App, scene: SceneId, n: NodeId) {
    edit_once(app, scene, "visible", |x| {
        if let Some(n) = x.node_mut(n) {
            n.visible ^= true;
        }
    });
}

/// What can be done with an object.
pub(super) fn node_menu(app: &mut App, st: &mut State, ui: &mut Ui, sc: &Scene3D, n: NodeId) {
    let Some(node) = sc.node(n) else { return };
    if widgets::menu_item(ui, icon::PENCIL_SIMPLE, s("menu.rename"), "").clicked() {
        st.renaming = Some((n, node.name.clone()));
        ui.close();
    }
    let copy = ui.ctx().format_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::D));
    if widgets::menu_item(ui, icon::COPY, s("menu.duplicate"), &copy).clicked() {
        duplicate(app, st, sc.id, n);
        ui.close();
    }
    if widgets::menu_item(
        ui,
        if node.visible { icon::EYE_SLASH } else { icon::EYE },
        s(if node.visible { "menu.hide" } else { "menu.show" }),
        "H",
    )
    .clicked()
    {
        toggle_visible(app, sc.id, n);
        ui.close();
    }
    if widgets::menu_item(ui, icon::CORNERS_OUT, s("view.frame"), "F").clicked() {
        st.selected = Some(n);
        view::frame(app, st, sc);
        ui.close();
    }
    if node.parent.is_some()
        && widgets::menu_item(ui, icon::ARROW_ELBOW_LEFT_UP, s("menu.leave_group"), "").clicked()
    {
        let now = st.clock.time;
        edit_once(app, sc.id, "parent", |x| templates::reparent(x, n, None, now));
        ui.close();
    }
    ui.separator();
    if widgets::menu_danger(ui, icon::TRASH, s("menu.remove"), t("key.delete")).clicked() {
        remove(app, st, sc.id, n);
        ui.close();
    }
}

/// Draws the panel of the left.
pub(super) fn show(app: &mut App, st: &mut State, ui: &mut Ui, p: &Project, sc: &Scene3D) {
    egui::Frame::new().inner_margin(egui::Margin { left: 10, right: 10, top: 10, bottom: 6 }).show(
        ui,
        |ui| {
            scenes(app, st, ui, p, sc);
            ui.add_space(8.0);
            let w = ui.available_width();
            let b = ui
                .add(
                    egui::Button::new(
                        RichText::new(format!("{}  {}", icon::PLUS, s("add")))
                            .font(theme::semibold(14.0))
                            .color(theme::ON_ACCENT),
                    )
                    .fill(theme::ACCENT)
                    .min_size(vec2(w, 36.0))
                    .corner_radius(8),
                )
                .on_hover_text(s("add.tip"));
            egui::Popup::menu(&b).gap(6.0).show(|ui| add_menu(app, st, ui, p, sc));
        },
    );
    egui::ScrollArea::vertical().id_salt("scene3d list").auto_shrink(false).show(ui, |ui| {
        ui.set_max_width(ui.available_width() - 8.0);
        ui.spacing_mut().item_spacing.y = 1.0;
        let roots: Vec<NodeId> =
            sc.nodes.iter().filter(|n| n.parent.is_none_or(|p| sc.node(p).is_none())).map(|n| n.id).collect();
        for n in roots {
            branch(app, st, ui, sc, n, 0);
        }
        // The empty part takes things out of their groups, and lets go of the selection.
        let rest = ui.available_height().max(44.0);
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), rest), Sense::click());
        if resp.clicked() {
            st.selected = None;
            st.lanes = Default::default();
        }
        if resp.dnd_hover_payload::<Carried>().is_some() {
            ui.painter().rect_stroke(r.shrink(6.0), 8.0, Stroke::new(1.5, theme::ACCENT), StrokeKind::Inside);
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                s("tree.drop_out"),
                theme::medium(12.5),
                theme::ACCENT,
            );
        }
        if let Some(c) = resp.dnd_release_payload::<Carried>() {
            let (n, now) = (c.0, st.clock.time);
            edit_once(app, sc.id, "parent", |x| templates::reparent(x, n, None, now));
        } else if rest > 90.0 && resp.dnd_hover_payload::<Carried>().is_none() && sc.nodes.len() < 6 {
            let g = widgets::wrapped(
                ui,
                s("tree.hint"),
                theme::regular(12.0),
                theme::TEXT_FAINT,
                r.width() - 40.0,
                4,
                egui::Align::Center,
            );
            ui.painter().galley(pos2(r.center().x, r.top() + 22.0), g, theme::TEXT_FAINT);
        }
    });
}

fn branch(app: &mut App, st: &mut State, ui: &mut Ui, sc: &Scene3D, id: NodeId, depth: usize) {
    // Cycles cannot be made here, but a file can bring anything.
    if depth > 32 {
        return;
    }
    let Some(n) = sc.node(id) else { return };
    let kids: Vec<NodeId> = sc.nodes.iter().filter(|k| k.parent == Some(id)).map(|k| k.id).collect();
    let inside = st.selected.is_some_and(|x| x != id && sc.is_ancestor(id, x));
    let open = inside || st.opened.contains(&id);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click_and_drag());
    let on = st.selected == Some(id);
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &n.name));
    let row = r.shrink2(vec2(6.0, 0.0));
    let left = row.left() + 6.0 + depth as f32 * 16.0;
    let caret = Rect::from_center_size(pos2(left + 7.0, r.center().y), vec2(18.0, 24.0));
    let eye = Rect::from_center_size(pos2(row.right() - 15.0, r.center().y), vec2(24.0, 24.0));
    let over = resp.contains_pointer() || on;
    let mut pressed_part = false;
    if ui.is_rect_visible(r) {
        let fill = if on {
            theme::ACCENT_SOFT
        } else if resp.contains_pointer() {
            theme::RAISED
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(row, 7.0, fill);
        let dim = if n.visible { 1.0 } else { 0.45 };
        if !kids.is_empty() {
            ui.painter().text(
                caret.center(),
                Align2::CENTER_CENTER,
                if open { icon::CARET_DOWN } else { icon::CARET_RIGHT },
                theme::regular(11.0),
                theme::TEXT_DIM,
            );
        }
        let c = if on { theme::ACCENT } else { theme::TEXT_DIM };
        ui.painter().text(
            pos2(left + 24.0, r.center().y),
            Align2::CENTER_CENTER,
            icon_of(n),
            theme::regular(16.0),
            c.gamma_multiply(dim),
        );
        let name = Rect::from_min_max(pos2(left + 39.0, r.top()), pos2(eye.left() - 2.0, r.bottom()));
        if st.renaming.as_ref().is_some_and(|x| x.0 == id) {
            rename(app, st, ui, sc.id, name);
        } else {
            let active = sc.camera == Some(id)
                && sc.nodes.iter().filter(|n| matches!(n.kind, NodeKind::Camera(_))).count() > 1;
            let g = widgets::elide(
                ui,
                &n.name,
                theme::regular(13.5),
                theme::TEXT.gamma_multiply(dim),
                name.width() - if active { 20.0 } else { 0.0 },
            );
            let w = g.size();
            ui.painter().galley(pos2(name.left(), r.center().y - w.y * 0.5), g, theme::TEXT);
            if active {
                ui.painter().circle_filled(pos2(name.left() + w.x + 11.0, r.center().y), 3.5, theme::ACCENT);
            }
        }
        if over || !n.visible {
            ui.painter().text(
                eye.center(),
                Align2::CENTER_CENTER,
                if n.visible { icon::EYE } else { icon::EYE_SLASH },
                theme::regular(15.0),
                if n.visible { theme::TEXT_DIM } else { theme::TEXT_FAINT },
            );
        }
        widgets::focus_ring(ui, &resp, row, 7.0);
    }
    if resp.clicked()
        && let Some(q) = resp.interact_pointer_pos()
    {
        if eye.contains(q) {
            toggle_visible(app, sc.id, id);
            pressed_part = true;
        } else if caret.contains(q) && !kids.is_empty() {
            pressed_part = true;
            if open {
                st.opened.remove(&id);
                if inside {
                    st.selected = Some(id);
                }
            } else {
                st.opened.insert(id);
            }
        } else {
            st.selected = Some(id);
            st.material = 0;
            st.lanes = Default::default();
        }
    }
    if resp.double_clicked() && !pressed_part {
        st.renaming = Some((id, n.name.clone()));
    }
    if resp.secondary_clicked() {
        st.selected = Some(id);
    }
    resp.context_menu(|ui| node_menu(app, st, ui, sc, id));
    if resp.drag_started() {
        resp.dnd_set_drag_payload(Carried(id));
    }
    if resp.dragged()
        && let Some(q) = ui.ctx().pointer_latest_pos()
    {
        let l = ui
            .ctx()
            .layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("scene3d carried")));
        let g = l.layout_no_wrap(format!("{}  {}", icon_of(n), n.name), theme::medium(13.0), theme::TEXT);
        let b = Rect::from_min_size(q + vec2(12.0, 6.0), g.size() + vec2(16.0, 10.0));
        l.rect_filled(b, 7.0, theme::RAISED_2);
        l.galley(b.min + vec2(8.0, 5.0), g, theme::TEXT);
    }
    let fits = |c: &Carried| c.0 != id && !sc.is_ancestor(c.0, id);
    if resp.dnd_hover_payload::<Carried>().is_some_and(|c| fits(&c)) {
        ui.painter().rect_stroke(row, 7.0, Stroke::new(2.0, theme::ACCENT), StrokeKind::Inside);
    }
    if let Some(c) = resp.dnd_release_payload::<Carried>()
        && fits(&c)
    {
        let (n, now) = (c.0, st.clock.time);
        edit_once(app, sc.id, "parent", |x| templates::reparent(x, n, Some(id), now));
        st.opened.insert(id);
    }
    if open {
        for k in kids {
            branch(app, st, ui, sc, k, depth + 1);
        }
    }
}

fn rename(app: &mut App, st: &mut State, ui: &mut Ui, scene: SceneId, r: Rect) {
    let Some((id, mut text)) = st.renaming.take() else { return };
    let e = ui.put(
        r.shrink2(vec2(0.0, 2.0)),
        egui::TextEdit::singleline(&mut text).id_salt("scene3d rename").margin(egui::Margin::symmetric(4, 4)),
    );
    if e.lost_focus() {
        let text = text.trim().to_owned();
        if !text.is_empty() && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            edit_once(app, scene, "rename", |x| {
                if let Some(n) = x.node_mut(id) {
                    n.name = text;
                }
            });
        }
        return;
    }
    if !e.has_focus() {
        e.request_focus();
    }
    st.renaming = Some((id, text));
}

/// The name of the scene, the others there are, and what can be done with them.
fn scenes(app: &mut App, st: &mut State, ui: &mut Ui, p: &Project, sc: &Scene3D) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let w = ui.available_width() - 34.0;
        if let Some(mut text) = st.renaming_scene.take() {
            let e = ui.add_sized(
                vec2(w, 30.0),
                egui::TextEdit::singleline(&mut text).margin(egui::Margin::symmetric(8, 6)),
            );
            if e.lost_focus() {
                let text = text.trim().to_owned();
                if !text.is_empty() && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    let id = sc.id;
                    // The clips that had its name follow it.
                    let old = sc.name.clone();
                    app.edit("scene3d.undo.rename", |p| {
                        if let Some(x) = p.scene_mut(id) {
                            x.name = text.clone();
                        }
                        for q in &mut p.sequences {
                            for c in q.video.iter_mut().flat_map(|k| &mut k.clips) {
                                if c.source == Source::Scene(id) && c.name == old {
                                    c.name = text.clone();
                                }
                            }
                        }
                    });
                }
            } else {
                if !e.has_focus() {
                    e.request_focus();
                }
                st.renaming_scene = Some(text);
            }
        } else {
            let names: Vec<&str> = p.scenes.iter().map(|x| x.name.as_str()).collect();
            let now = p.scenes.iter().position(|x| x.id == sc.id).unwrap_or(0);
            ui.allocate_ui(vec2(w, 30.0), |ui| {
                if let Some(i) = widgets::combo(ui, "scene3d scenes", now, &names) {
                    st.scene = Some(p.scenes[i].id);
                    st.selected = None;
                    st.clock = Default::default();
                    st.lanes = Default::default();
                }
            });
        }
        let b = widgets::icon_button(ui, icon::DOTS_THREE, s("scene.more"));
        widgets::popup(&b, |ui| {
            if widgets::menu_item(ui, icon::PLUS, s("scene.new"), "").clicked() {
                st.creating = true;
                ui.close();
            }
            if widgets::menu_item(ui, icon::PENCIL_SIMPLE, s("scene.rename"), "").clicked() {
                st.renaming_scene = Some(sc.name.clone());
                ui.close();
            }
            if widgets::menu_item(ui, icon::COPY, s("scene.duplicate"), "").clicked() {
                let c = templates::duplicate_scene(sc, tf("scene3d.scene.copy_name", &[("name", &sc.name)]));
                let n = c.id;
                app.edit("scene3d.undo.create", |p| p.scenes.push(c));
                st.scene = Some(n);
                st.selected = None;
                ui.close();
            }
            ui.separator();
            if widgets::menu_danger(ui, icon::TRASH, s("scene.remove"), "").clicked() {
                let id = sc.id;
                app.edit("scene3d.undo.remove_scene", |p| {
                    p.scenes.retain(|x| x.id != id);
                    for q in &mut p.sequences {
                        for k in &mut q.video {
                            k.clips.retain(|c| c.source != Source::Scene(id));
                        }
                    }
                });
                app.sel = Default::default();
                st.scene = None;
                st.selected = None;
                app.toasts.info(s("scene.removed"));
                ui.close();
            }
        });
    });
}

/// Everything that can be added, with pictures.
fn add_menu(app: &mut App, st: &mut State, ui: &mut Ui, p: &Project, sc: &Scene3D) {
    const W: f32 = 348.0;
    ui.set_width(W);
    let tall = (ui.ctx().content_rect().height() - 190.0).clamp(260.0, 640.0);
    egui::ScrollArea::vertical().max_height(tall).min_scrolled_height(tall).show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        let title = |ui: &mut Ui, k: &str| {
            ui.add_space(2.0);
            ui.label(RichText::new(s(k)).font(theme::semibold(12.5)).color(theme::TEXT_DIM));
        };
        title(ui, "add.models");
        let b = ui
            .add(
                egui::Button::new(
                    RichText::new(format!("{}  {}", icon::FOLDER_OPEN, s("add.import")))
                        .font(theme::medium(13.5)),
                )
                .fill(theme::RAISED_2)
                .min_size(vec2(W - 8.0, 34.0))
                .corner_radius(8),
            )
            .on_hover_text(s("add.import.tip"));
        if b.clicked() {
            ask_file(st, ui.ctx(), Goal::Add(Some(sc.id)));
        }
        let size = vec2((W - 8.0 - 18.0) / 4.0, 92.0);
        let models: Vec<&MediaItem> = p.media.iter().filter(|m| m.kind == MediaKind::Model).collect();
        ui.horizontal_wrapped(|ui| {
            for m in models {
                let (resp, pic) =
                    widgets::tile(ui, size, m.name.rsplit_once('.').map_or(m.name.as_str(), |x| x.0), false);
                match model_picture(app, st, ui, m) {
                    Some(x) => whole(ui, pic, x),
                    None => glyph(ui, pic, icon::CUBE_FOCUS),
                }
                if resp.clicked() {
                    if matches!(st.model(app, Some(ui.ctx()), &m.path), Some(Ok(_))) {
                        use_model(app, st, m.id, Goal::Add(Some(sc.id)));
                    } else {
                        st.waiting.push((m.path.clone(), Goal::Add(Some(sc.id))));
                    }
                }
            }
        });
        for (k, list) in [
            ("add.shapes", &Thing::SHAPES[..]),
            ("add.special", &Thing::SPECIAL),
            ("add.lights", &Thing::LIGHTS),
        ] {
            title(ui, k);
            ui.horizontal_wrapped(|ui| {
                for x in list {
                    let (resp, pic) = widgets::tile(ui, size, x.short(), false);
                    let drawn = matches!(k, "add.shapes") || *x == Thing::Text;
                    let shot = if drawn {
                        st.shots.get(app, ui.ctx(), &format!("thing {x:?}"), (150, 124), || {
                            Some(shots::thing(x.make(None)))
                        })
                    } else {
                        None
                    };
                    match shot {
                        Some(t) => picture(ui, pic, t),
                        None => glyph(
                            ui,
                            pic,
                            match x {
                                Thing::Screen => icon::MONITOR_PLAY,
                                Thing::Floor => icon::GHOST,
                                Thing::Group => icon::FOLDER_SIMPLE,
                                Thing::Sun => icon::SUN,
                                Thing::Bulb => icon::LIGHTBULB,
                                Thing::Spot => icon::FLASHLIGHT,
                                Thing::Camera => icon::VIDEO_CAMERA,
                                _ => "",
                            },
                        ),
                    }
                    if resp.on_hover_text(x.hint()).clicked() {
                        let video = templates::some_video(p, app.playhead);
                        st.selected =
                            edit_once(app, sc.id, "add", |q| templates::add_beside(q, x.make(video)));
                        st.material = 0;
                    }
                }
            });
        }
    });
}
/// Small picture of a model of the project, once it is read.
pub(super) fn model_picture(
    app: &mut App,
    st: &mut State,
    ui: &Ui,
    m: &MediaItem,
) -> Option<egui::TextureId> {
    let ready = matches!(st.model(app, Some(ui.ctx()), &m.path), Some(Ok(_)));
    if !ready {
        return None;
    }
    let key = format!("model {}", m.path.display());
    let b = if st.shots.has(&key) { ve_scene3d::Aabb::EMPTY } else { model_box(app, m.id) };
    st.shots.get(app, ui.ctx(), &key, (150, 124), || Some(shots::model(m, b)))
}
/// Picture of a tile, without deforming it.
pub(super) fn picture(ui: &Ui, r: Rect, t: egui::TextureId) {
    start::gradient(
        ui.painter(),
        r,
        Color32::from_rgb(0x3A, 0x41, 0x50),
        Color32::from_rgb(0x1E, 0x22, 0x2B),
    );
    // All of them are drawn at 150 x 124.
    let (a, b) = (r.aspect_ratio(), 150.0 / 124.0);
    let uv = if a > b {
        let k = b / a * 0.5;
        Rect::from_min_max(pos2(0.0, 0.5 - k), pos2(1.0, 0.5 + k))
    } else {
        let k = a / b * 0.5;
        Rect::from_min_max(pos2(0.5 - k, 0.0), pos2(0.5 + k, 1.0))
    };
    ui.painter().image(t, r, uv, Color32::WHITE);
}
/// The same for a model, which is seen whole.
pub(super) fn whole(ui: &Ui, r: Rect, t: egui::TextureId) {
    start::gradient(
        ui.painter(),
        r,
        Color32::from_rgb(0x3A, 0x41, 0x50),
        Color32::from_rgb(0x1E, 0x22, 0x2B),
    );
    let size = vec2(150.0, 124.0);
    ui.painter().image(
        t,
        Rect::from_center_size(r.center(), size * (r.width() / size.x).min(r.height() / size.y)),
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}
fn glyph(ui: &Ui, r: Rect, ic: &str) {
    ui.painter().text(r.center(), Align2::CENTER_CENTER, ic, theme::regular(28.0), theme::TEXT_DIM);
}

/// Changes how long a scene lasts. The clip that showed it whole goes on showing it whole.
pub(super) fn set_duration(p: &mut Project, scene: SceneId, d: Time) {
    let Some(old) = p.scene_mut(scene).map(|x| std::mem::replace(&mut x.duration, d)) else { return };
    for q in &mut p.sequences {
        let fps = q.settings.fps;
        let whole: Vec<(ClipId, Time)> = q
            .video
            .iter()
            .flat_map(|k| &k.clips)
            .filter(|c| {
                c.source == Source::Scene(scene)
                    && c.source_in == Time::ZERO
                    && !c.speed.is_animated()
                    && c.speed.base == 1.0
                    && (c.duration - old).abs() <= fps.frame_duration()
            })
            .map(|c| (c.id, c.start))
            .collect();
        // Another clip may be in the way: then it grows as much as it can.
        for (c, start) in whole {
            let _ = q.trim(c, Edge::End, start + d.snap_to_frame(fps).max(fps.frame_duration()), false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_clip_follows_the_length_of_its_scene() {
        let mut p = Project::default();
        let sc = Scene3D::new("x");
        let (id, old) = (sc.id, sc.duration);
        p.scenes.push(sc);
        let c = templates::place(&mut p, id, Time::from_secs(2.0)).unwrap();
        assert_eq!(p.seq().clip(c).unwrap().duration, old);
        set_duration(&mut p, id, Time::from_secs(9.0));
        assert_eq!(p.seq().clip(c).unwrap().duration, Time::from_secs(9.0));
        // One that was cut by hand stays as it is.
        p.seq_mut().clip_mut(c).unwrap().duration = Time::from_secs(3.0);
        set_duration(&mut p, id, Time::from_secs(4.0));
        assert_eq!(
            (p.scene(id).unwrap().duration, p.seq().clip(c).unwrap().duration),
            (Time::from_secs(4.0), Time::from_secs(3.0))
        );
    }
}
