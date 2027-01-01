//! The editing tab: media on the left, picture in the middle, properties on the right, timeline below.
use crate::{
    app::App,
    panels,
    theme::{self, GAP},
};
use egui::{Frame, Margin, Panel, Ui};

/// Draws the tab.
pub fn show(app: &mut App, ui: &mut Ui) {
    let full = ui.available_rect_before_wrap();
    let g = GAP as i8;
    // A window of a very different size starts again with sizes that suit it.
    let class = ((full.width() / 260.0) as u32, (full.height() / 160.0) as u32);
    let size = super::remembered(
        app,
        ui,
        egui::Id::unique(("timeline", class)),
        "timeline",
        true,
        (full.height() * 0.42).clamp(290.0, 390.0).min(full.height() * 0.5),
    );
    Panel::bottom(egui::Id::unique(("timeline", class)))
        .resizable(true)
        .show_separator_line(false)
        .default_size(size)
        .size_range(160.0..=(full.height() - 220.0).max(170.0))
        .frame(
            Frame::new()
                .outer_margin(Margin { left: g, right: g, top: g / 2, bottom: g })
                .fill(theme::PANEL)
                .corner_radius(10),
        )
        .show(ui, |ui| {
            fill(ui);
            panels::timeline::show(app, ui)
        });
    let side = |l, r| {
        Frame::new()
            .outer_margin(Margin { left: l, right: r, top: 0, bottom: g / 2 })
            .fill(theme::PANEL)
            .corner_radius(10)
    };
    let size = super::remembered(
        app,
        ui,
        egui::Id::unique(("library", class)),
        "library",
        false,
        (full.width() * 0.25).clamp(330.0, 410.0),
    );
    Panel::left(egui::Id::unique(("library", class)))
        .resizable(true)
        .show_separator_line(false)
        .default_size(size)
        .size_range(300.0..=560.0)
        .frame(side(g, g / 2))
        .show(ui, |ui| {
            fill(ui);
            panels::media::show(app, ui)
        });
    let size = super::remembered(
        app,
        ui,
        egui::Id::unique(("inspector", class)),
        "inspector",
        false,
        (full.width() * 0.22).clamp(310.0, 350.0),
    );
    Panel::right(egui::Id::unique(("inspector", class)))
        .resizable(true)
        .show_separator_line(false)
        .default_size(size)
        .size_range(296.0..=460.0)
        .frame(side(g / 2, g))
        .show(ui, |ui| {
            fill(ui);
            panels::inspector::show(app, ui)
        });
    let c = Frame::new()
        .outer_margin(Margin { left: g / 2, right: g / 2, top: 0, bottom: g / 2 })
        .fill(theme::PANEL)
        .corner_radius(10);
    egui::CentralPanel::no_frame().frame(c).show(ui, |ui| panels::viewer::show(app, ui));
}

/// A panel takes the size of what it holds: without this it would shrink a little in every frame.
fn fill(ui: &mut Ui) {
    ui.set_min_size(ui.available_size());
}
