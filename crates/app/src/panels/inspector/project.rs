//! Settings of the project, shown while nothing is selected.
use crate::{
    app::App,
    i18n::{number, t, tf},
    shortcuts::Command,
    theme::{self, icon},
    widgets,
};
use egui::{Align2, Color32, RichText, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, vec2};
use ve_core::*;

/// Name, short explanation, size.
pub(crate) const FORMATS: [(&str, &str, (u32, u32)); 6] = [
    ("format.wide", "format.wide.hint", (1920, 1080)),
    ("format.vertical", "format.vertical.hint", (1080, 1920)),
    ("format.square", "format.square.hint", (1080, 1080)),
    ("format.portrait", "format.portrait.hint", (1080, 1350)),
    ("format.uhd", "format.uhd.hint", (3840, 2160)),
    ("format.cinema", "format.cinema.hint", (2560, 1080)),
];
const RATES: [f64; 7] = [23.976, 24.0, 25.0, 29.97, 30.0, 50.0, 60.0];

pub(super) fn show(app: &mut App, ui: &mut Ui) {
    let old = app.seq_settings();
    let mut s = old.clone();
    ui.label(RichText::new(t("project.title")).font(theme::semibold(16.0)));
    ui.label(RichText::new(t("project.hint")).size(12.0).color(theme::TEXT_FAINT));
    ui.add_space(8.0);
    ui.label(RichText::new(t("project.format")).font(theme::semibold(12.5)).color(theme::TEXT_DIM));
    let w = ((ui.available_width() - 16.0) / 3.0).floor();
    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
    for row in FORMATS.chunks(3) {
        ui.horizontal(|ui| {
            for (n, hint, size) in row {
                if format(ui, w, t(n), t(hint), *size, *size == (s.width, s.height)) {
                    (s.width, s.height) = *size;
                }
            }
        });
    }
    ui.spacing_mut().item_spacing.y = 4.0;
    ui.add_space(6.0);
    // While typing, the number may be half written: it is used when the field is left.
    widgets::field(ui, t("project.size"), |ui| {
        let (mut a, mut b) = app.inspector.size.unwrap_or((s.width, s.height));
        let num = |v| egui::DragValue::new(v).range(16..=8192).update_while_editing(false).speed(2.0);
        let w = (ui.available_width() - 26.0) * 0.5;
        let x = ui.add_sized(vec2(w, 26.0), num(&mut a));
        ui.label(RichText::new("×").color(theme::TEXT_FAINT));
        let y = ui.add_sized(vec2(w, 26.0), num(&mut b));
        for (r, n) in [(&x, "prop.width"), (&y, "prop.height")] {
            r.widget_info(|| WidgetInfo::labeled(Role::SpinButton, true, t(n)));
        }
        if x.dragged() || y.dragged() {
            app.inspector.size = Some((a, b));
        } else if x.changed() || y.changed() || app.inspector.size.is_some() {
            app.inspector.size = None;
            // Video formats need even numbers.
            (s.width, s.height) = (a / 2 * 2, b / 2 * 2);
        }
    });
    let now = s.fps.as_f64();
    let names: Vec<String> = RATES
        .iter()
        .map(|r| format!("{} {}", number(*r, if r.fract() == 0.0 { 0 } else { 3 }), t("project.fps.unit")))
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let i = RATES.iter().position(|r| (r - now).abs() < 0.01).unwrap_or(usize::MAX);
    if let Some(i) = widgets::field(ui, t("project.fps"), |ui| widgets::combo(ui, "fps", i, &names)) {
        s.fps = FrameRate::from_f64(RATES[i]);
    }
    widgets::field(ui, t("project.background"), |ui| widgets::color::swatch3(ui, &mut s.background));
    if s != old {
        app.edit_merged("undo.settings", "settings", |p| p.seq_mut().settings = s);
    }
    ui.add_space(12.0);
    egui::Frame::new()
        .fill(theme::mix(theme::PANEL, theme::SUNKEN, 0.6))
        .corner_radius(8)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(format!("{}  {}", icon::LIGHTBULB, t("project.tips")))
                    .font(theme::semibold(12.5))
                    .color(theme::KEY),
            );
            for k in ["tip.select", "tip.split", "tip.undo"] {
                ui.label(
                    RichText::new(tf(k, &[("undo", &app.keys.short(Command::Undo))]))
                        .size(12.5)
                        .color(theme::TEXT_DIM),
                );
            }
        });
}

fn format(ui: &mut Ui, w: f32, name: &str, hint: &str, (a, b): (u32, u32), on: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 78.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name));
    let p = ui.painter();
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
    let k = 34.0 / a.max(b) as f32;
    let f = egui::Rect::from_center_size(r.center_top() + vec2(0.0, 28.0), vec2(a as f32 * k, b as f32 * k));
    p.rect(
        f,
        3.0,
        Color32::TRANSPARENT,
        Stroke::new(2.0, if on { theme::ACCENT } else { theme::TEXT_DIM }),
        StrokeKind::Inside,
    );
    p.text(
        r.center_bottom() - vec2(0.0, 15.0),
        Align2::CENTER_CENTER,
        name,
        theme::medium(12.0),
        theme::TEXT,
    );
    resp.on_hover_text(format!("{hint}\n{a} × {b}")).clicked()
}
