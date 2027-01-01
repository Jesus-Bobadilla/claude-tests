//! Masks: show only a part of the clip.
use super::{Edits, Target, apply};
use crate::{
    app::App,
    i18n::t,
    panels::viewer::Mode,
    theme::{self, icon},
    widgets::{
        self,
        param::{self, Spec},
    },
};
use egui::{RichText, Ui, vec2};
use glam::Vec2;
use ve_core::*;

fn name(s: &MaskShape) -> (&'static str, &'static str) {
    match s {
        MaskShape::Rect => (icon::RECTANGLE, t("mask.rect")),
        MaskShape::Ellipse => (icon::CIRCLE, t("mask.ellipse")),
        MaskShape::Polygon(_) => (icon::POLYGON, t("mask.free")),
    }
}

pub(super) fn show(app: &mut App, ui: &mut Ui, v: &Target) {
    let mut e = Edits::default();
    let n = v.first.masks.len();
    widgets::section(
        ui,
        "masks",
        icon::SELECTION,
        t("group.masks"),
        n > 0,
        |_| (),
        |ui| {
            for (i, m) in v.first.masks.iter().enumerate() {
                let on = app.viewer.mode == Mode::Mask(i);
                let (ic, label) = name(&m.shape);
                egui::Frame::new()
                    .fill(theme::mix(theme::PANEL, theme::SUNKEN, 0.6))
                    .corner_radius(8)
                    .inner_margin(8)
                    .show(ui, |ui| {
                        ui.push_id(i, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(format!("{ic}  {label}")).font(theme::medium(13.0)));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if widgets::small_icon(ui, icon::TRASH, t("mask.remove")).clicked() {
                                        e.add("undo.mask", move |c, _| {
                                            if i < c.masks.len() {
                                                c.masks.remove(i);
                                            }
                                        });
                                        app.viewer.mode = Mode::Transform;
                                    }
                                    if widgets::icon_toggle(ui, icon::PENCIL_SIMPLE, t("mask.edit"), on, 22.0)
                                        .clicked()
                                    {
                                        app.viewer.mode = if on { Mode::Transform } else { Mode::Mask(i) };
                                    }
                                });
                            });
                            if on {
                                ui.label(
                                    RichText::new(t(if matches!(m.shape, MaskShape::Polygon(_)) {
                                        "mask.hint.free"
                                    } else {
                                        "mask.hint"
                                    }))
                                    .size(11.5)
                                    .color(theme::TEXT_FAINT),
                                );
                            }
                            let mut take = |out: param::RowOut, get: fn(&mut Mask) -> &mut Animated<f32>| {
                                if let Some(ed) = out.edit {
                                    e.add("undo.mask", move |c, t| {
                                        if let Some(m) = c.masks.get_mut(i) {
                                            ed.apply(get(m), t);
                                        }
                                    });
                                }
                                e.seek = e.seek.or(out.seek);
                            };
                            let out = param::row(
                                ui,
                                &Spec::new(t("mask.feather"), 0.0, 1.0, 0.0).percent(),
                                &m.feather,
                                0,
                                v.at,
                                true,
                            );
                            take(out, |m| &mut m.feather);
                            if !matches!(m.shape, MaskShape::Polygon(_)) {
                                let out = param::row(
                                    ui,
                                    &Spec::new(t("mask.rotation"), -180.0, 180.0, 0.0).unit("°"),
                                    &m.rotation,
                                    0,
                                    v.at,
                                    true,
                                );
                                take(out, |m| &mut m.rotation);
                            }
                            if widgets::switch(ui, t("mask.invert"), m.invert).clicked() {
                                let on = !m.invert;
                                e.add("undo.mask", move |c, _| {
                                    if let Some(m) = c.masks.get_mut(i) {
                                        m.invert = on;
                                    }
                                });
                            }
                        })
                    });
                ui.add_space(2.0);
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let w = (ui.available_width() - 12.0) / 3.0;
                let free =
                    vec![Vec2::new(0.5, 0.2), Vec2::new(0.8, 0.5), Vec2::new(0.5, 0.8), Vec2::new(0.2, 0.5)];
                for s in [MaskShape::Rect, MaskShape::Ellipse, MaskShape::Polygon(free)] {
                    let (ic, label) = name(&s);
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!("{ic} {label}")).font(theme::medium(12.0)),
                            )
                            .truncate()
                            .fill(theme::RAISED)
                            .min_size(vec2(w, 30.0)),
                        )
                        .on_hover_text(t("mask.add"))
                        .clicked()
                    {
                        e.add("undo.mask", move |c, _| {
                            c.masks.push(Mask {
                                shape: s.clone(),
                                center: Vec2::splat(0.5).into(),
                                size: Vec2::splat(0.6).into(),
                                rotation: 0.0.into(),
                                feather: 0.0.into(),
                                invert: false,
                            })
                        });
                        app.viewer.mode = Mode::Mask(n);
                    }
                }
            });
        },
    );
    apply(app, v, e);
}
