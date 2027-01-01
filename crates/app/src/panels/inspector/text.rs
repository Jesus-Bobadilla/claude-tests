//! Everything about a title.
use super::{Edits, Target, apply};
use crate::{
    app::App,
    i18n::t,
    theme::{self, icon},
    widgets::{
        self,
        param::{self, Spec},
    },
};
use egui::{RichText, Ui, vec2};
use ve_core::*;

const WEIGHTS: [(u16, &str); 6] = [
    (300, "weight.light"),
    (400, "weight.regular"),
    (500, "weight.medium"),
    (600, "weight.semibold"),
    (700, "weight.bold"),
    (900, "weight.black"),
];

pub(super) fn show(app: &mut App, ui: &mut Ui, v: &Target) {
    let Source::Text(old) = &v.first.source else { return };
    let mut e = Edits::default();
    let mut x = old.clone();
    let short = {
        let s = app.seq_settings();
        s.width.min(s.height) as f32
    };
    // What changed is copied to the others, without touching the rest of their style.
    macro_rules! put {
        ($f:ident) => {{
            let n = x.$f.clone();
            e.add("undo.text", move |c, _| {
                if let Source::Text(y) = &mut c.source {
                    y.$f = n.clone();
                }
            });
        }};
    }
    widgets::section(
        ui,
        "text",
        icon::TEXT_T,
        t("group.text"),
        true,
        |_| (),
        |ui| {
            let r = ui.add(
                egui::TextEdit::multiline(&mut x.text)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::same(8))
                    .hint_text(t("text.write")),
            );
            r.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::MultilineTextInput, true, t("group.text"))
            });
            if r.changed() {
                put!(text);
            }
            ui.add_space(2.0);
            if let Some(f) = font(app, ui, &x.font) {
                x.font = f;
                put!(font);
            }
            let now = WEIGHTS.iter().enumerate().min_by_key(|w| w.1.0.abs_diff(x.weight)).map_or(0, |w| w.0);
            widgets::field(ui, t("text.weight"), |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::icon_toggle(ui, icon::TEXT_ITALIC, t("text.italic"), x.italic, 28.0).clicked()
                    {
                        x.italic ^= true;
                        put!(italic);
                    }
                    if let Some(i) = widgets::combo(ui, "weight", now, &WEIGHTS.map(|w| t(w.1))) {
                        x.weight = WEIGHTS[i].0;
                        put!(weight);
                    }
                })
            });
            if param::slider(
                ui,
                &Spec::new(t("text.size"), 8.0, short * 0.5, 96.0).unit("px").log(true).hard(1.0, 4000.0),
                &mut x.size,
            ) {
                put!(size);
            }
            if widgets::field(ui, t("prop.color"), |ui| widgets::color::swatch(ui, &mut x.color)) {
                put!(color);
            }
            let a = [
                (TextAlign::Left, icon::TEXT_ALIGN_LEFT, t("align.left")),
                (TextAlign::Center, icon::TEXT_ALIGN_CENTER, t("align.center")),
                (TextAlign::Right, icon::TEXT_ALIGN_RIGHT, t("align.right")),
            ];
            if let Some(n) = widgets::field(ui, t("text.align"), |ui| widgets::segmented(ui, x.align, &a)) {
                x.align = n;
                put!(align);
            }
            ui.add_space(4.0);

            ui.label(RichText::new(t("text.animation")).font(theme::semibold(12.5)).color(theme::TEXT_DIM));
            let names = TextAnimation::ALL.map(|a| t(&format!("anim.{a:?}")));
            if let Some(i) = widgets::field(ui, t("text.enter"), |ui| {
                widgets::combo(
                    ui,
                    "anim",
                    TextAnimation::ALL.iter().position(|a| *a == x.animation).unwrap_or(0),
                    &names,
                )
            }) {
                x.animation = TextAnimation::ALL[i];
                put!(animation);
            }
            if x.animation != TextAnimation::None {
                let mut d = x.animation_time.secs() as f32;
                if param::slider(
                    ui,
                    &Spec::new(t("prop.duration"), 0.1, 4.0, 0.5).unit("s").decimals(2),
                    &mut d,
                ) {
                    x.animation_time = Time::from_secs(d as f64);
                    put!(animation_time);
                }
                if widgets::switch(ui, t("text.animate_out"), x.animate_out).clicked() {
                    x.animate_out ^= true;
                    put!(animate_out);
                }
            }
        },
    );
    widgets::section(
        ui,
        "text style",
        icon::PAINT_BRUSH_BROAD,
        t("group.text_style"),
        false,
        |_| (),
        |ui| {
            let k = short / 1080.0;
            if param::slider(
                ui,
                &Spec::new(t("text.outline"), 0.0, 40.0 * k, 0.0).unit("px").decimals(1),
                &mut x.outline_width,
            ) {
                put!(outline_width);
            }
            if x.outline_width > 0.0
                && widgets::field(ui, t("text.outline_color"), |ui| {
                    widgets::color::swatch(ui, &mut x.outline_color)
                })
            {
                put!(outline_color);
            }
            let shadow = x.shadow_color[3] > 0.0;
            if widgets::switch(ui, t("text.shadow"), shadow).clicked() {
                x.shadow_color[3] = if shadow { 0.0 } else { 0.6 };
                put!(shadow_color);
            }
            if shadow {
                if widgets::field(ui, t("prop.color"), |ui| widgets::color::swatch(ui, &mut x.shadow_color)) {
                    put!(shadow_color);
                }
                if param::slider(
                    ui,
                    &Spec::new(t("text.shadow_blur"), 0.0, 60.0 * k, 8.0 * k).unit("px").decimals(0),
                    &mut x.shadow_blur,
                ) {
                    put!(shadow_blur);
                }
                let mut c = param::slider(
                    ui,
                    &Spec::new(t("text.shadow_x"), -40.0 * k, 40.0 * k, 0.0).unit("px").decimals(0),
                    &mut x.shadow_offset.x,
                );
                c |= param::slider(
                    ui,
                    &Spec::new(t("text.shadow_y"), -40.0 * k, 40.0 * k, 4.0 * k).unit("px").decimals(0),
                    &mut x.shadow_offset.y,
                );
                if c {
                    put!(shadow_offset);
                }
            }
            let boxed = x.box_color[3] > 0.0;
            if widgets::switch(ui, t("text.box"), boxed).clicked() {
                x.box_color[3] = if boxed { 0.0 } else { 0.75 };
                put!(box_color);
            }
            if boxed {
                if widgets::field(ui, t("prop.color"), |ui| widgets::color::swatch(ui, &mut x.box_color)) {
                    put!(box_color);
                }
                if param::slider(
                    ui,
                    &Spec::new(t("text.box_padding"), 0.0, 120.0 * k, 24.0 * k).unit("px").decimals(0),
                    &mut x.box_padding,
                ) {
                    put!(box_padding);
                }
                if param::slider(
                    ui,
                    &Spec::new(t("text.box_radius"), 0.0, 120.0 * k, 12.0 * k).unit("px").decimals(0),
                    &mut x.box_radius,
                ) {
                    put!(box_radius);
                }
            }
            if param::slider(
                ui,
                &Spec::new(t("text.letter_spacing"), -20.0 * k, 80.0 * k, 0.0).unit("px").decimals(1),
                &mut x.letter_spacing,
            ) {
                put!(letter_spacing);
            }
            if param::slider(
                ui,
                &Spec::new(t("text.line_height"), 0.7, 2.5, 1.2).decimals(2),
                &mut x.line_height,
            ) {
                put!(line_height);
            }
            let mut w = x.max_width > 0.0;
            if widgets::switch(ui, t("text.wrap"), w).clicked() {
                w = !w;
                x.max_width = if w { app.seq_settings().width as f32 * 0.8 } else { 0.0 };
                put!(max_width);
            }
            if w && param::slider(
                ui,
                &Spec::new(t("text.max_width"), 100.0, app.seq_settings().width as f32, 0.0).unit("px"),
                &mut x.max_width,
            ) {
                put!(max_width);
            }
        },
    );
    apply(app, v, e);
}

/// Font with a list that can be searched.
fn font(app: &mut App, ui: &mut Ui, now: &str) -> Option<String> {
    let mut out = None;
    widgets::field(ui, t("text.font"), |ui| {
        let w = ui.available_width();
        let b =
            ui.add(egui::Button::new(now).truncate().right_text(icon::CARET_DOWN).min_size(vec2(w, 28.0)));
        let mut search = std::mem::take(&mut app.inspector.font_search);
        egui::Popup::menu(&b)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .width(w.max(220.0))
            .show(|ui| {
                let list = app.fonts.list(ui.ctx());
                widgets::search(ui, &mut search, t("text.font.search"));
                let q = search.to_lowercase();
                let list: Vec<_> = list.iter().filter(|f| f.to_lowercase().contains(&q)).collect();
                egui::ScrollArea::vertical().max_height(280.0).auto_shrink([false, true]).show_rows(
                    ui,
                    24.0,
                    list.len(),
                    |ui, rows| {
                        for i in rows {
                            if ui.selectable_label(list[i] == now, list[i].as_str()).clicked() {
                                out = Some(list[i].clone());
                                ui.close();
                            }
                        }
                    },
                );
            });
        app.inspector.font_search = if out.is_some() { String::new() } else { search };
    });
    out
}
