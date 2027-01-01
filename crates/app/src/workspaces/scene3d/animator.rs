//! Time of the scene: playing it, the keys of the chosen object and the movements in one click.
use super::{State, clock, clock_toggle, edit, edit_once, go, motions::Motion, s, stop};
use crate::{
    app::App,
    i18n::{number, t, tf},
    theme::{self, icon, icon_fill},
    widgets::{
        self,
        keyframes::{self, KeyEdit, Keys, Lane},
    },
};
use egui::{Align2, Color32, Rect, RichText, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ve_core::*;

/// Something of an object that can change along time.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Field {
    Position,
    Rotation,
    Scale,
    Color,
    Metal,
    Rough,
    Glow,
    GlowPower,
    Light,
    LightColor,
    Fov,
    Shadow,
}
impl Field {
    const ALL: [Field; 12] = [
        Self::Position,
        Self::Rotation,
        Self::Scale,
        Self::Color,
        Self::Metal,
        Self::Rough,
        Self::Glow,
        Self::GlowPower,
        Self::Light,
        Self::LightColor,
        Self::Fov,
        Self::Shadow,
    ];
    fn name(self) -> &'static str {
        s(match self {
            Self::Position => "lane.position",
            Self::Rotation => "lane.rotation",
            Self::Scale => "lane.scale",
            Self::Color => "lane.color",
            Self::Metal => "lane.metal",
            Self::Rough => "lane.rough",
            Self::Glow => "lane.glow",
            Self::GlowPower => "lane.glow_power",
            Self::Light => "lane.light",
            Self::LightColor => "lane.light_color",
            Self::Fov => "lane.fov",
            Self::Shadow => "lane.shadow",
        })
    }
    /// The value in a node, if it has it. In models, the one of the first material that moves.
    fn of(self, n: &mut Node) -> Option<&mut dyn Keys> {
        fn mat(f: Field, m: &mut Material) -> Option<&mut dyn Keys> {
            Some(match f {
                Field::Color => &mut m.base_color,
                Field::Metal => &mut m.metallic,
                Field::Rough => &mut m.roughness,
                Field::Glow => &mut m.emissive,
                Field::GlowPower => &mut m.emissive_strength,
                _ => return None,
            })
        }
        match (self, &mut n.kind) {
            (Self::Position, _) => Some(&mut n.position),
            (Self::Rotation, _) => Some(&mut n.rotation),
            (Self::Scale, _) => Some(&mut n.scale),
            (Self::Light, NodeKind::Light(l)) => Some(&mut l.intensity),
            (Self::LightColor, NodeKind::Light(l)) => Some(&mut l.color),
            (Self::Fov, NodeKind::Camera(c)) => Some(&mut c.fov),
            (Self::Shadow, NodeKind::ShadowCatcher { opacity }) => Some(opacity),
            (_, NodeKind::Shape { material, .. }) => mat(self, material),
            (_, NodeKind::Model(m)) => m.materials.values_mut().find_map(|m| {
                let has = mat(self, m).is_some_and(|k| !k.list().is_empty());
                has.then(|| mat(self, m)).flatten()
            }),
            _ => None,
        }
    }
}
/// The object that carries the camera around, when the turn was made by the program.
fn carrier(sc: &Scene3D, n: NodeId) -> Option<NodeId> {
    let n = sc.node(n).filter(|n| matches!(n.kind, NodeKind::Camera(_)))?;
    n.parent.filter(|p| {
        sc.node(*p).is_some_and(|p| matches!(p.kind, NodeKind::Empty) && p.rotation.is_animated())
    })
}
/// Lanes to show for an object: where it is, and whatever else moves.
pub(super) fn lanes(sc: &Scene3D, id: NodeId) -> Vec<(NodeId, Field, Lane)> {
    let Some(n) = sc.node(id) else { return vec![] };
    let mut n = n.clone();
    // The size of a light or a camera does nothing.
    let sized = !matches!(n.kind, NodeKind::Light(_) | NodeKind::Camera(_));
    let always = |f| matches!(f, Field::Position | Field::Rotation) || (sized && f == Field::Scale);
    let mut v: Vec<_> = Field::ALL
        .into_iter()
        .filter_map(|f| {
            let k = f.of(&mut n)?;
            let l = Lane::new(f.name(), &*k);
            (always(f) || !l.keys.is_empty()).then_some((id, f, l))
        })
        .collect();
    if let Some(c) = carrier(sc, id)
        && let Some(p) = sc.node(c)
    {
        v.insert(0, (c, Field::Rotation, Lane::new(s("lane.orbit"), &p.rotation)));
    }
    v
}
/// Leaves an object still, as it is at `now`.
pub(super) fn freeze(sc: &mut Scene3D, id: NodeId, now: Time) {
    for c in [carrier(sc, id), Some(id)].into_iter().flatten() {
        if let Some(n) = sc.node_mut(c) {
            for f in Field::ALL {
                while let Some(k) = f.of(n).filter(|k| !k.list().is_empty()) {
                    k.edit(&KeyEdit::Clear { t: now });
                }
            }
        }
    }
}
/// Removes the keys chosen in the lanes. Returns whether there were.
pub(super) fn remove_keys(app: &mut App, st: &mut State, sc: &Scene3D) -> bool {
    let Some(n) = st.selected else { return false };
    if st.lanes.selected.is_empty() {
        return false;
    }
    let list = lanes(sc, n);
    let gone: Vec<(usize, KeyEdit)> = std::mem::take(&mut st.lanes.selected)
        .into_iter()
        .rev()
        .map(|(l, k)| (l, KeyEdit::Remove { index: k }))
        .collect();
    edit_once(app, sc.id, "keys", |x| write(x, &list, &gone));
    true
}
fn write(sc: &mut Scene3D, list: &[(NodeId, Field, Lane)], edits: &[(usize, KeyEdit)]) {
    for (l, e) in edits {
        if let Some((id, f, _)) = list.get(*l)
            && let Some(k) = sc.node_mut(*id).and_then(|n| f.of(n))
        {
            k.edit(e);
        }
    }
}

/// Draws the panel of the bottom.
pub(super) fn show(app: &mut App, st: &mut State, ui: &mut Ui, p: &Project, sc: &Scene3D) {
    let full = ui.max_rect();
    // Everything has its place: this keeps the panel from shrinking to fit.
    ui.allocate_rect(full, Sense::hover());
    let len = clock::length(sc, clock::clip_of(p, sc.id, app.playhead));
    let list = st.selected.map(|n| lanes(sc, n)).unwrap_or_default();
    let moves = list.iter().any(|l| !l.2.keys.is_empty());
    header(app, st, ui, Rect::from_min_size(full.min, vec2(full.width(), 46.0)), sc, len, moves);
    let body = Rect::from_min_max(full.min + vec2(14.0, 46.0), full.max - vec2(14.0, 8.0));
    let time = keyframes::time_area(body);
    ruler(
        app,
        st,
        ui,
        Rect::from_min_max(pos2(time.left(), body.top()), pos2(time.right(), body.top() + 24.0)),
        sc,
        len,
    );
    let rest = Rect::from_min_max(pos2(body.left(), body.top() + 28.0), body.max);
    if !moves {
        cards(app, st, ui, rest, sc);
        return;
    }
    let drawn: Vec<Lane> = list.iter().map(|l| l.2.clone()).collect();
    let out = ui
        .scope_builder(egui::UiBuilder::new().max_rect(rest), |ui| {
            keyframes::editor(ui, &mut st.lanes, &drawn, len, st.clock.time, app.fps())
        })
        .inner;
    if !out.edits.is_empty() {
        edit(app, sc.id, "keys", "keys", |x| write(x, &list, &out.edits));
    }
    if let Some(x) = out.seek {
        stop(app, st);
        go(app, st, sc, x);
    }
}

fn header(app: &mut App, st: &mut State, ui: &mut Ui, r: Rect, sc: &Scene3D, len: Time, moves: bool) {
    let inner = r.shrink2(vec2(12.0, 5.0));
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if widgets::icon_button(ui, icon::SKIP_BACK, s("time.start")).clicked() {
                stop(app, st);
                let from = clock::clip_of(app.editor.project(), sc.id, app.playhead)
                    .map_or(Time::ZERO, |c| c.source_time(c.start));
                go(app, st, sc, from);
            }
            let (pr, play) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
            let on = app.engine.is_playing() || st.clock.free.is_some();
            let name = t(if on { "viewer.pause" } else { "viewer.play" });
            play.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
            ui.painter().circle_filled(
                pr.center(),
                17.0,
                if play.hovered() { Color32::WHITE } else { theme::TEXT },
            );
            ui.painter().text(
                pr.center() + vec2(if on { 0.0 } else { 1.0 }, 0.0),
                Align2::CENTER_CENTER,
                if on { icon_fill::PAUSE } else { icon_fill::PLAY },
                theme::filled(17.0),
                theme::BG,
            );
            widgets::focus_ring(ui, &play, pr, 18.0);
            if play.on_hover_text(s("time.play.tip")).clicked() {
                clock_toggle(app, st, sc.id);
            }
            if widgets::icon_toggle(ui, icon::REPEAT, s("time.loop"), !st.once, 30.0).clicked() {
                st.once ^= true;
            }
            let (c, resp) = ui.allocate_exact_size(vec2(126.0, 30.0), Sense::hover());
            let now = widgets::tabular(
                ui.painter(),
                c.left_center() + vec2(4.0, 0.0),
                Align2::LEFT_CENTER,
                &format!("{:.2}", st.clock.time.secs()).replace('.', ","),
                theme::semibold(14.5),
                theme::TEXT,
            );
            ui.painter().text(
                pos2(now.right() + 7.0, c.center().y),
                Align2::LEFT_CENTER,
                format!("/ {} s", number(len.secs(), 1)),
                theme::regular(13.0),
                theme::TEXT_FAINT,
            );
            resp.on_hover_text(s("time.tip"));
            ui.add_space(4.0);
            // Recording is the one thing that must never go unnoticed.
            let on = st.rec.is_some();
            let red = theme::DANGER;
            let b = egui::Button::new(
                RichText::new(format!("{}  {}", icon::RECORD, s(if on { "record.on" } else { "record" })))
                    .font(theme::medium(13.0))
                    .color(if on { Color32::WHITE } else { theme::TEXT }),
            )
            .fill(if on { theme::mix(theme::PANEL, red, 0.75) } else { theme::RAISED })
            .min_size(vec2(0.0, 32.0))
            .corner_radius(8);
            if ui.add(b).on_hover_text(s("record.tip")).clicked() {
                st.rec = if on { None } else { Some(st.clock.time) };
            }
            if on && ui.available_width() > 560.0 {
                ui.label(RichText::new(s("record.help")).size(12.5).color(theme::TEXT_DIM));
            }
        },
    );
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::right_to_left(egui::Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if !moves {
                return;
            }
            let b = ui
                .add(
                    egui::Button::new(
                        RichText::new(format!("{}  {}", icon::SPARKLE, s("motion.add")))
                            .font(theme::medium(13.0)),
                    )
                    .fill(theme::RAISED)
                    .min_size(vec2(0.0, 32.0))
                    .corner_radius(8),
                )
                .on_hover_text(s("motion.add.tip"));
            let kind = st.selected.and_then(|n| sc.node(n)).map(|n| n.kind.clone());
            widgets::popup(&b, |ui| {
                for m in Motion::for_kind(kind.as_ref()) {
                    if widgets::menu_item(ui, glyph(*m), m.name(), "").on_hover_text(m.hint()).clicked() {
                        give(app, st, sc, *m);
                        ui.close();
                    }
                }
            });
            if widgets::icon_button(ui, icon::ERASER, s("motion.remove")).clicked()
                && let Some(n) = st.selected
            {
                let now = st.clock.time;
                edit_once(app, sc.id, "still", |x| freeze(x, n, now));
                st.lanes = Default::default();
            }
        },
    );
}
fn glyph(m: Motion) -> &'static str {
    match m {
        Motion::Spin => icon::ARROWS_CLOCKWISE,
        Motion::Float => icon::WAVES,
        Motion::Rise => icon::ARROW_FAT_UP,
        Motion::Bounce => icon::BASKETBALL,
        Motion::Pulse => icon::HEARTBEAT,
        Motion::Orbit => icon::PLANET,
        Motion::PushIn => icon::MAGNIFYING_GLASS_PLUS,
    }
}

fn give(app: &mut App, st: &mut State, sc: &Scene3D, m: Motion) {
    let (n, now, fps) = (st.selected, st.clock.time, app.fps());
    edit_once(app, sc.id, "motion", |x| m.apply(x, n, now, fps));
    st.lanes = Default::default();
    if matches!(m, Motion::Orbit | Motion::PushIn) {
        st.selected = app.editor.project().scene(sc.id).and_then(|x| x.camera);
        app.toasts.success(s(if m == Motion::Orbit { "motion.orbit.done" } else { "motion.push_in.done" }));
    }
    // To see it at once.
    if !app.engine.is_playing() && st.clock.free.is_none() {
        clock_toggle(app, st, sc.id);
    }
}

/// Seconds, and the place to go to any of them.
fn ruler(app: &mut App, st: &mut State, ui: &mut Ui, r: Rect, sc: &Scene3D, len: Time) {
    let resp =
        ui.interact(r.expand2(vec2(8.0, 0.0)), ui.scope_id().with("scene ruler"), Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::labeled(Role::Slider, true, s("time.tip")));
    let p = ui.painter();
    let secs = len.secs().max(0.01);
    let x = |v: f64| r.left() + (v / secs) as f32 * r.width();
    // As many numbers as fit without touching.
    let step = [0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0, 300.0, 900.0]
        .into_iter()
        .find(|v| (*v / secs) as f32 * r.width() >= 54.0)
        .unwrap_or(3600.0);
    let decimals = if step < 0.5 {
        2
    } else if step < 1.0 {
        1
    } else {
        0
    };
    p.rect_filled(
        Rect::from_min_max(pos2(r.left() - 8.0, r.top() + 2.0), pos2(r.right() + 8.0, r.bottom())),
        5.0,
        theme::SUNKEN,
    );
    for i in 0..=(secs / step + 1e-6) as usize {
        let v = i as f64 * step;
        p.vline(x(v), (r.bottom() - 6.0)..=r.bottom(), Stroke::new(1.0, theme::TEXT_FAINT));
        let at = if i == 0 {
            Align2::LEFT_CENTER
        } else if x(v) > r.right() - 16.0 {
            Align2::RIGHT_CENTER
        } else {
            Align2::CENTER_CENTER
        };
        p.text(
            pos2(x(v), r.top() + 10.5),
            at,
            format!("{} s", number(v, decimals)),
            theme::regular(11.0),
            theme::TEXT_FAINT,
        );
    }
    let now = x(st.clock.time.secs().clamp(0.0, secs));
    p.vline(now, r.top()..=(r.bottom() + 4.0), Stroke::new(1.5, theme::ACCENT));
    p.add(egui::Shape::convex_polygon(
        vec![
            pos2(now - 6.0, r.top() + 1.0),
            pos2(now + 6.0, r.top() + 1.0),
            pos2(now + 6.0, r.top() + 8.0),
            pos2(now, r.top() + 14.0),
            pos2(now - 6.0, r.top() + 8.0),
        ],
        theme::ACCENT,
        Stroke::NONE,
    ));
    if (resp.dragged() || resp.clicked())
        && let Some(q) = resp.interact_pointer_pos()
    {
        let fps = app.fps();
        let v = Time::from_secs(((q.x - r.left()) / r.width().max(1.0)).clamp(0.0, 1.0) as f64 * secs)
            .snap_to_frame(fps)
            .min(len);
        if v != st.clock.time {
            stop(app, st);
            go(app, st, sc, v);
        }
    }
}

/// Nothing moves yet: the movements, with their names.
fn cards(app: &mut App, st: &mut State, ui: &mut Ui, r: Rect, sc: &Scene3D) {
    let node = st.selected.and_then(|n| sc.node(n));
    let list = Motion::for_kind(node.map(|n| &n.kind));
    let title = node
        .map_or_else(|| s("motion.none").to_owned(), |n| tf("scene3d.motion.choose", &[("name", &n.name)]));
    let p = ui.painter();
    if list.is_empty() {
        p.text(
            r.center(),
            Align2::CENTER_CENTER,
            s("motion.nothing"),
            theme::regular(13.0),
            theme::TEXT_FAINT,
        );
        return;
    }
    p.text(
        pos2(r.left() + 2.0, r.top() + 11.0),
        Align2::LEFT_CENTER,
        title,
        theme::medium(13.0),
        theme::TEXT_DIM,
    );
    let gap = 8.0;
    let w = ((r.width() - gap * (list.len() as f32 - 1.0)) / list.len() as f32).min(210.0);
    let h = (r.height() - 30.0).clamp(36.0, 84.0);
    for (i, m) in list.iter().enumerate() {
        let c = Rect::from_min_size(pos2(r.left() + i as f32 * (w + gap), r.top() + 26.0), vec2(w, h));
        let resp = ui.interact(c, ui.scope_id().with(("motion", *m)), Sense::click());
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, m.name()));
        let hot = resp.hovered();
        ui.painter().rect_filled(c, 10.0, if hot { theme::RAISED_2 } else { theme::RAISED });
        let two = h >= 62.0 && w > 150.0;
        ui.painter().text(
            pos2(c.left() + 26.0, c.center().y),
            Align2::CENTER_CENTER,
            glyph(*m),
            theme::regular(24.0),
            if hot { theme::ACCENT } else { theme::TEXT_DIM },
        );
        let wide = w - 58.0;
        let g = widgets::wrapped(
            ui,
            m.name(),
            theme::semibold(13.5),
            theme::TEXT,
            wide,
            if two { 1 } else { 2 },
            egui::Align::LEFT,
        );
        if two {
            let d = widgets::wrapped(
                ui,
                m.hint(),
                theme::regular(11.5),
                theme::TEXT_DIM,
                wide,
                2,
                egui::Align::LEFT,
            );
            let top = c.center().y - (g.size().y + d.size().y + 3.0) * 0.5;
            let y = top + g.size().y + 3.0;
            ui.painter().galley(pos2(c.left() + 50.0, top), g, theme::TEXT);
            ui.painter().galley(pos2(c.left() + 50.0, y), d, theme::TEXT_DIM);
        } else {
            ui.painter().galley(pos2(c.left() + 50.0, c.center().y - g.size().y * 0.5), g, theme::TEXT);
        }
        if hot {
            ui.painter().rect_stroke(c, 10.0, Stroke::new(1.5, theme::ACCENT), StrokeKind::Inside);
        } else {
            widgets::focus_ring(ui, &resp, c, 10.0);
        }
        if resp.on_hover_text(m.hint()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            give(app, st, sc, *m);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(v: f64) -> Time {
        Time::from_secs(v)
    }
    #[test]
    fn freezing_leaves_everything_where_it_is() {
        let mut sc = Scene3D::new("x");
        let m = Material {
            roughness: Animated::from(0.2).with_key(s(0.0), 0.2, Interp::Linear).with_key(
                s(2.0),
                1.0,
                Interp::Linear,
            ),
            ..Default::default()
        };
        let n = sc.add(Node::new("n", NodeKind::Shape { shape: Shape::Cube, material: m }));
        Motion::Float.apply(&mut sc, Some(n), s(0.0), FrameRate::FPS_30);
        let at = sc.node(n).unwrap().position.at(s(1.0));
        assert_eq!(lanes(&sc, n).iter().filter(|l| !l.2.keys.is_empty()).count(), 2);
        freeze(&mut sc, n, s(1.0));
        assert!(lanes(&sc, n).iter().all(|l| l.2.keys.is_empty()));
        assert_eq!(sc.node(n).unwrap().position.at(s(4.0)), at);
        freeze(&mut sc, NodeId(u64::MAX), s(1.0));
    }
    #[test]
    fn the_turn_of_the_camera_is_seen_and_stopped_from_the_camera() {
        let mut sc = Scene3D::new("x");
        let c = sc.camera.unwrap();
        Motion::Orbit.apply(&mut sc, None, s(0.0), FrameRate::FPS_30);
        assert_eq!(lanes(&sc, c)[0].2.keys.len(), 2);
        let eye = sc.active_camera(s(2.0)).unwrap().0;
        freeze(&mut sc, c, s(2.0));
        assert!(sc.active_camera(s(5.0)).unwrap().0.abs_diff_eq(eye, 1e-3));
    }
}
