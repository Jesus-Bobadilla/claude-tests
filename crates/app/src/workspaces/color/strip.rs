//! Row with the pictures of the timeline, to choose which one is coloured.
use super::{Target, fits, grade};
use crate::{
    app::App,
    i18n::t,
    theme::{self, Kind, icon},
    widgets,
};
use egui::{
    Align2, Color32, CursorIcon, Rect, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2,
    vec2,
};
use ve_core::*;

/// Height of the card.
pub(super) const HEIGHT: f32 = 98.0;
const W: f32 = 112.0;
const PIC: f32 = 63.0;
const STEP: f32 = W + 8.0;

/// Clips in the order they are seen.
fn list(s: &Sequence) -> Vec<&Clip> {
    let mut v: Vec<(usize, &Clip)> = s
        .video
        .iter()
        .enumerate()
        .flat_map(|(i, t)| t.clips.iter().map(move |c| (i, c)))
        .filter(|x| fits(x.1))
        .collect();
    v.sort_by_key(|(i, c)| (c.start, *i));
    v.into_iter().map(|x| x.1).collect()
}

/// Selects a clip and goes to its middle, away from the transitions. An adjustment layer is long and is already seen.
fn go(app: &mut App, id: ClipId) {
    let Some((a, d, here)) = app
        .editor
        .project()
        .seq()
        .clip(id)
        .map(|c| (c.start, c.duration, c.source == Source::Adjustment && c.contains(app.playhead)))
    else {
        return;
    };
    app.select(&[id]);
    if !here {
        app.pause();
        app.seek(a + d.scale(0.5));
    }
}
/// Goes to the clip before or after.
pub(super) fn jump(app: &mut App, target: Option<&Target>, forward: bool) {
    let all: Vec<ClipId> = list(app.editor.project().seq()).iter().map(|c| c.id).collect();
    let now = target.and_then(|t| all.iter().position(|i| *i == t.main.id));
    let to = match now {
        Some(i) => {
            if forward {
                (i + 1).min(all.len().saturating_sub(1))
            } else {
                i.saturating_sub(1)
            }
        }
        None => 0,
    };
    if let Some(id) = all.get(to) {
        go(app, *id);
    }
}

pub(super) fn show(app: &mut App, ui: &mut Ui, target: Option<&Target>) {
    let p = app.editor.snapshot();
    let clips = list(p.seq());
    let (main, ids) = target.map_or((None, &[][..]), |t| (Some(t.main.id), &t.ids[..]));
    let moved = main != app.color.strip_at;
    app.color.strip_at = main;
    let inner = ui.max_rect().shrink2(vec2(10.0, 0.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
        ScrollArea::horizontal().auto_shrink(false).id_salt("strip").show_viewport(ui, |ui, view| {
            ui.set_width(STEP * clips.len() as f32 - 8.0);
            ui.set_height(HEIGHT);
            let o = ui.max_rect().min;
            let place =
                |i: usize| Rect::from_min_size(pos2(o.x + STEP * i as f32, o.y + 8.0), vec2(W, PIC + 20.0));
            if moved && let Some(i) = clips.iter().position(|c| Some(c.id) == main) {
                ui.scroll_to_rect(place(i).expand2(vec2(STEP, 0.0)), None);
            }
            let (a, b) = (
                (view.left() / STEP).floor().max(0.0) as usize,
                ((view.right() / STEP).ceil().max(0.0) as usize).min(clips.len()),
            );
            for (i, c) in clips.iter().enumerate().take(b).skip(a) {
                let r = place(i);
                let resp = ui.interact(r, ui.scope_id().with(c.id), Sense::click());
                let on = Some(c.id) == main;
                resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &c.name));
                let pic = Rect::from_min_size(r.min, vec2(W, PIC));
                picture(app, ui, &p, c, pic);
                let edge = if on {
                    Stroke::new(2.5, theme::ACCENT)
                } else if ids.contains(&c.id) {
                    Stroke::new(2.0, theme::ACCENT.gamma_multiply(0.6))
                } else if resp.hovered() {
                    Stroke::new(1.5, theme::TEXT_DIM)
                } else {
                    Stroke::NONE
                };
                ui.painter().rect_stroke(pic, 7.0, edge, StrokeKind::Inside);
                widgets::focus_ring(ui, &resp, r, 7.0);
                if grade::has_grade(c) {
                    let q = pic.right_top() + vec2(-13.0, 13.0);
                    ui.painter().circle_filled(q, 9.0, Color32::from_black_alpha(170));
                    ui.painter().text(
                        q,
                        Align2::CENTER_CENTER,
                        icon::PALETTE,
                        theme::regular(12.0),
                        theme::ACCENT,
                    );
                }
                let col = if on { theme::TEXT } else { theme::TEXT_DIM };
                let g = widgets::elide(ui, &c.name, theme::medium(11.5), col, W - 4.0);
                ui.painter().galley(pos2(r.center().x - g.size().x * 0.5, pic.bottom() + 3.0), g, col);
                if resp.clicked() {
                    let m = ui.input(|i| i.modifiers);
                    if m.command || m.shift {
                        let mut all = ids.to_vec();
                        if all.contains(&c.id) {
                            if all.len() > 1 {
                                all.retain(|x| *x != c.id);
                            }
                        } else {
                            all.push(c.id);
                        }
                        app.select(&all);
                    } else {
                        go(app, c.id);
                    }
                }
                let tip = if grade::has_grade(c) {
                    format!("{}\n{}", c.name, t("color.strip.changed"))
                } else {
                    c.name.clone()
                };
                resp.on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(format!("{tip}\n{}", t("color.strip.tip")));
            }
        })
    });
}

fn picture(app: &mut App, ui: &Ui, p: &Project, c: &Clip, r: Rect) {
    let kind = Kind::of(p, c, TrackKind::Video);
    ui.painter().rect_filled(r, 7.0, theme::mix(theme::SUNKEN, kind.color(), 0.4));
    let tex = match c.source {
        Source::Media(m) => app.pictures.thumb(
            ui.ctx(),
            &mut app.engine,
            m,
            c.source_time(c.start + c.duration.scale(0.5)).max(Time::ZERO),
            (PIC * ui.ctx().pixels_per_point()).ceil() as u32,
        ),
        _ => None,
    };
    let Some(x) = tex else {
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            kind.icon(),
            theme::regular(24.0),
            theme::TEXT_DIM,
        );
        return;
    };
    // Fills the card: what does not fit is cut.
    let s = x.resolution_vec2();
    let k = (r.width() / s.x.max(1.0)).max(r.height() / s.y.max(1.0));
    let uv = Rect::from_center_size(pos2(0.5, 0.5), vec2(r.width() / (s.x * k), r.height() / (s.y * k)));
    egui::Image::from_texture((x.id(), r.size())).uv(uv).corner_radius(7).paint_at(ui, r);
}
