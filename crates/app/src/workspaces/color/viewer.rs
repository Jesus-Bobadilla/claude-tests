//! The picture with its before and after.
use super::{Target, grade};
use crate::{
    app::App,
    geometry,
    i18n::t,
    shortcuts::Command,
    theme::{self, icon},
    widgets,
};
use egui::{
    Align2, Color32, CursorIcon, Painter, Pos2, Rect, RichText, Role, Sense, Stroke, Ui, WidgetInfo, pos2,
    vec2,
};
use ve_core::*;
use ve_engine::RenderOptions;

const BAR: f32 = 46.0;
const WHOLE: Rect = Rect { min: Pos2::ZERO, max: Pos2 { x: 1.0, y: 1.0 } };

pub(super) fn show(app: &mut App, ui: &mut Ui, target: Option<&Target>) {
    let full = ui.available_rect_before_wrap();
    let area = Rect::from_min_max(full.min, pos2(full.right(), full.bottom() - BAR));
    let holding = bar(app, ui, Rect::from_min_max(pos2(full.left(), area.bottom()), full.max), target);
    picture(app, ui, area, target, holding);
}

fn picture(app: &mut App, ui: &mut Ui, area: Rect, target: Option<&Target>, holding: bool) {
    app.sync();
    let set = app.seq_settings();
    let canvas = vec2(set.width.max(1) as f32, set.height.max(1) as f32);
    let fit = area.shrink(12.0);
    let k = (fit.width() / canvas.x).min(fit.height() / canvas.y).max(0.01);
    let ppp = ui.ctx().pixels_per_point();
    let pic = Rect::from_min_size(((fit.center() - canvas * k * 0.5) * ppp).round() / ppp, canvas * k);
    let ink = ui.painter_at(area);
    ink.rect_filled(area, widgets::round(10), theme::mix(theme::PANEL, theme::SUNKEN, 0.6));
    ink.rect_filled(pic, 0.0, Color32::BLACK);
    let resp = ui.interact(pic, ui.scope_id().with("color picture"), Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, t("viewer.picture")));
    let can = target.is_some_and(|x| grade::has_grade(&x.main));
    let split = app.color.compare && can && !holding;
    let Some(rs) = app.render_state.clone() else { return };
    let s = (ppp * k).min(1.0) * app.viewer.quality;
    let even = |v: f32| ((v * s / 2.0).round() as u32 * 2).max(2);
    let size = (even(canvas.x), even(canvas.y));
    if let Some(img) = app.engine.preview(size) {
        let id = app.pictures.preview(&rs, &img);
        ink.image(id, pic, WHOLE, Color32::WHITE);
    }
    if let Some(x) = target
        && can
        && (split || holding)
    {
        let st = &mut app.color;
        let p = st.before.get(&app.editor, &x.ids, |q| {
            for i in &x.ids {
                if let Some(c) = q.clip_mut(*i) {
                    c.effects.retain(|e| !grade::is_grade(e));
                }
            }
        });
        if let Some(img) = app.engine.picture("color before", &p, &RenderOptions::new(size)) {
            let id = app.color.before_screen.id(&rs, &img);
            let x = if split { pic.left() + pic.width() * app.color.split } else { pic.right() };
            ink.with_clip_rect(Rect::from_min_max(pic.min, pos2(x, pic.bottom())).intersect(area)).image(
                id,
                pic,
                WHOLE,
                Color32::WHITE,
            );
        }
        if app.engine.picture_pending("color before") {
            ui.ctx().request_repaint_after_secs(0.03);
        }
    }
    if holding {
        tag(&ink, pic.left_top() + vec2(10.0, 10.0), Align2::LEFT_TOP, t("color.before"));
    }
    if split {
        divide(app, ui, &ink, pic, &resp);
    } else if resp.clicked()
        && let Some(o) = resp.interact_pointer_pos()
    {
        // A click on a picture chooses it.
        let at = (o - pic.min) / k;
        let p = app.editor.snapshot();
        if let Some(id) = geometry::clip_at_point(&p, p.seq(), app.playhead, glam::Vec2::new(at.x, at.y))
            && p.seq().clip(id).is_some_and(super::fits)
        {
            app.select(&[id]);
        }
    }
}

/// Line between before and after. It goes wherever the pointer drags.
fn divide(app: &mut App, ui: &Ui, ink: &Painter, pic: Rect, resp: &egui::Response) {
    if (resp.dragged() || resp.clicked())
        && let Some(p) = resp.interact_pointer_pos()
    {
        app.color.split = ((p.x - pic.left()) / pic.width()).clamp(0.02, 0.98);
        ui.ctx().request_repaint();
    }
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    let x = pic.left() + pic.width() * app.color.split;
    ink.vline(x, pic.y_range(), Stroke::new(4.0, Color32::from_black_alpha(80)));
    ink.vline(x, pic.y_range(), Stroke::new(2.0, Color32::WHITE));
    let c = pos2(x, pic.center().y);
    ink.circle(c, 15.0, Color32::WHITE, Stroke::new(1.0, Color32::from_black_alpha(80)));
    ink.text(c, Align2::CENTER_CENTER, icon::ARROWS_HORIZONTAL, theme::regular(18.0), theme::BG);
    if x - pic.left() > 70.0 {
        tag(ink, pic.left_top() + vec2(10.0, 10.0), Align2::LEFT_TOP, t("color.before"));
    }
    if pic.right() - x > 70.0 {
        tag(ink, pic.right_top() + vec2(-10.0, 10.0), Align2::RIGHT_TOP, t("color.after"));
    }
}
fn tag(ink: &Painter, at: Pos2, a: Align2, s: &str) {
    let g = ink.layout_no_wrap(s.to_owned(), theme::medium(12.5), Color32::WHITE);
    let r = a.anchor_size(at, g.size() + vec2(18.0, 9.0));
    ink.rect_filled(r, 7.0, Color32::from_black_alpha(170));
    ink.galley(r.center() - g.size() * 0.5, g, Color32::WHITE);
}

/// Controls under the picture. Returns whether the original has to be shown.
fn bar(app: &mut App, ui: &mut Ui, r: Rect, target: Option<&Target>) -> bool {
    let ctx = ui.ctx().clone();
    let mid = Rect::from_center_size(r.center(), vec2(124.0, 40.0));
    widgets::tabular(
        ui.painter(),
        r.left_center() + vec2(14.0, 0.0),
        Align2::LEFT_CENTER,
        &app.playhead.timecode(app.fps()),
        theme::semibold(15.0),
        theme::TEXT,
    );
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(mid).layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if widgets::icon_button(ui, icon::SKIP_BACK, t("color.prev_clip")).clicked() {
                super::strip::jump(app, target, false);
            }
            if play_button(app, ui).clicked() {
                app.run(&ctx, Command::PlayPause);
            }
            if widgets::icon_button(ui, icon::SKIP_FORWARD, t("color.next_clip")).clicked() {
                super::strip::jump(app, target, true);
            }
        },
    );
    let can = target.is_some_and(|x| grade::has_grade(&x.main));
    let right = Rect::from_min_max(pos2(mid.right() + 12.0, r.top()), r.max - vec2(12.0, 0.0));
    let short = right.width() < 300.0;
    let label = |ic: &str, k: &str| if short { ic.to_owned() } else { format!("{ic}  {}", t(k)) };
    let tip = |k: &str| t(if can { k } else { "color.compare.nothing" });
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(right).layout(egui::Layout::right_to_left(egui::Align::Center)),
        |ui| {
            ui.add_enabled_ui(can, |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let on = app.color.compare;
                let text = RichText::new(label(icon::SQUARE_SPLIT_HORIZONTAL, "color.compare"))
                    .font(theme::medium(13.0))
                    .color(if on && can { theme::ACCENT } else { theme::TEXT });
                let b = ui
                    .add(
                        egui::Button::new(text)
                            .fill(if on && can { theme::ACCENT_SOFT } else { theme::RAISED })
                            .min_size(vec2(0.0, 30.0)),
                    )
                    .on_hover_text(tip("color.compare.tip"))
                    .on_disabled_hover_text(tip("color.compare.tip"));
                b.widget_info(|| WidgetInfo::selected(Role::Button, can, on, t("color.compare")));
                if b.clicked() {
                    app.color.compare ^= true;
                }
                let h = ui
                    .add(
                        egui::Button::new(
                            RichText::new(label(icon::EYE, "color.original")).font(theme::medium(13.0)),
                        )
                        .sense(Sense::click_and_drag())
                        .min_size(vec2(0.0, 30.0)),
                    )
                    .on_disabled_hover_text(tip("color.original.tip"));
                let down = h.is_pointer_button_down_on();
                if !down {
                    h.on_hover_text(tip("color.original.tip"));
                }
                down
            })
            .inner
        },
    )
    .inner
        && can
}

/// Round button to play and stop.
pub(crate) fn play_button(app: &App, ui: &mut Ui) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::click());
    let on = app.engine.is_playing();
    let name = t(if on { "viewer.pause" } else { "viewer.play" });
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    ui.painter().circle_filled(
        r.center(),
        if resp.hovered() { 19.0 } else { 18.0 },
        if resp.hovered() { Color32::WHITE } else { theme::TEXT },
    );
    ui.painter().text(
        r.center() + vec2(if on { 0.0 } else { 1.0 }, 0.0),
        Align2::CENTER_CENTER,
        if on { theme::icon_fill::PAUSE } else { theme::icon_fill::PLAY },
        theme::filled(18.0),
        theme::BG,
    );
    widgets::focus_ring(ui, &resp, r, 19.0);
    resp.on_hover_text(format!("{name}  ({})", app.keys.text(Command::PlayPause)))
}

/// Bar to go to any instant of the timeline.
pub(crate) fn scrub(app: &mut App, ui: &mut Ui, r: Rect, label: &str) {
    let resp = ui.interact(r, ui.scope_id().with("scrub"), Sense::click_and_drag());
    let end = app.editor.project().seq().duration();
    resp.widget_info(|| WidgetInfo::slider(true, app.playhead.secs(), label));
    let (a, b) = (r.left() + 7.0, r.right() - 7.0);
    if (resp.dragged() || resp.clicked())
        && let Some(p) = resp.interact_pointer_pos()
    {
        app.pause();
        app.seek(end.scale(((p.x - a) / (b - a).max(1.0)).clamp(0.0, 1.0) as f64));
    }
    let k = if end.0 > 0 { (app.playhead.0 as f64 / end.0 as f64).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let (x, y, p) = (a + (b - a) * k, r.center().y, ui.painter());
    for (to, c) in [(b, theme::RAISED_2), (x, theme::ACCENT)] {
        p.rect_filled(Rect::from_min_max(pos2(a, y - 2.0), pos2(to, y + 2.0)), 2.0, c);
    }
    p.circle_filled(pos2(x, y), if resp.hovered() || resp.dragged() { 7.0 } else { 6.0 }, Color32::WHITE);
    widgets::focus_ring(ui, &resp, r, 6.0);
    resp.on_hover_cursor(CursorIcon::PointingHand);
}
