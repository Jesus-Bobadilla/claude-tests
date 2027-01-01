//! Left panel: tools, brush and material. Only what the tool in use needs is shown.
use super::{
    MAX_SIZE, MIN_SIZE, Pick, Reach, State, Tool, ask_picture,
    presets::{COLORS, PRESETS},
};
use crate::{
    app::App,
    i18n::{t, tf},
    theme::{self, icon},
    widgets::{
        self, color,
        param::{Spec, slider},
    },
};
use egui::{
    Align2, Color32, Frame, Margin, Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui,
    pos2, vec2,
};
use ve_paint::{Channel, Symmetry};

/// A tool as it is offered.
pub struct Item {
    pub tool: Tool,
    pub icon: &'static str,
    /// Key of its name; its explanation is the same with `.tip`.
    pub text: &'static str,
    /// Letter that chooses it.
    pub key: &'static str,
}
/// Every tool, the most used first.
pub const TOOLS: [Item; 8] = [
    Item { tool: Tool::Brush, icon: icon::PAINT_BRUSH, text: "texture.tool.brush", key: "b" },
    Item { tool: Tool::Erase, icon: icon::ERASER, text: "texture.tool.erase", key: "e" },
    Item { tool: Tool::Fill, icon: icon::PAINT_BUCKET, text: "texture.tool.fill", key: "g" },
    Item { tool: Tool::Pick, icon: icon::EYEDROPPER, text: "texture.tool.pick", key: "i" },
    Item { tool: Tool::Blur, icon: icon::DROP_HALF, text: "texture.tool.blur", key: "u" },
    Item { tool: Tool::Smudge, icon: icon::FINGERPRINT, text: "texture.tool.smudge", key: "r" },
    Item { tool: Tool::Clone, icon: icon::STAMP, text: "texture.tool.clone", key: "s" },
    Item { tool: Tool::Gradient, icon: icon::GRADIENT, text: "texture.tool.gradient", key: "d" },
];

/// Draws the panel.
pub fn show(app: &mut App, ui: &mut Ui) {
    let on = super::texture(app).is_some() && app.texture.job.is_none();
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        Frame::new().inner_margin(Margin { left: 12, right: 12, top: 10, bottom: 12 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.add_enabled_ui(on, |ui| {
                tools(&mut app.texture, ui);
                ui.add_space(8.0);
                let k = app.texture.tool;
                match k {
                    Tool::Fill => {
                        title(ui, t("texture.fill"));
                        let o = [
                            (Reach::All, t("texture.fill.all"), t("texture.fill.all.tip")),
                            (Reach::Piece, t("texture.fill.piece"), t("texture.fill.piece.tip")),
                            (Reach::Similar, t("texture.fill.similar"), t("texture.fill.similar.tip")),
                        ];
                        if let Some(r) = widgets::segmented(ui, app.texture.reach, &o) {
                            app.texture.reach = r;
                        }
                    }
                    Tool::Gradient => gradient(&mut app.texture, ui),
                    Tool::Pick => {
                        note(ui, t("texture.pick.hint"));
                        if widgets::switch(ui, t("texture.pick.all"), app.texture.pick_all)
                            .on_hover_text(t("texture.pick.all.tip"))
                            .clicked()
                        {
                            app.texture.pick_all = !app.texture.pick_all;
                        }
                    }
                    _ => brush(app, ui),
                }
                ui.add_space(8.0);
                if matches!(k, Tool::Brush | Tool::Fill | Tool::Gradient | Tool::Pick) {
                    stuff(&mut app.texture, ui);
                }
                fine(app, ui);
            });
        })
    });
}

fn title(ui: &mut Ui, s: &str) {
    ui.label(RichText::new(s).font(theme::semibold(13.0)));
    ui.add_space(1.0);
}
fn note(ui: &mut Ui, s: &str) {
    ui.label(RichText::new(s).color(theme::TEXT_DIM).size(12.0));
}

/// Square of a grid with something drawn inside.
fn cell(ui: &mut Ui, size: egui::Vec2, name: &str, on: bool) -> (Response, Rect) {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), on, name));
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
    (resp, r)
}
/// Cells in rows, all with the same width.
fn grid(ui: &mut Ui, n: usize, columns: usize, height: f32, mut f: impl FnMut(&mut Ui, usize, egui::Vec2)) {
    const GAP: f32 = 6.0;
    let w = ((ui.available_width() - GAP * (columns - 1) as f32) / columns as f32).floor();
    for row in 0..n.div_ceil(columns) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for i in row * columns..n.min((row + 1) * columns) {
                f(ui, i, vec2(w, height));
            }
        });
        ui.add_space(2.0);
    }
}

fn tools(s: &mut State, ui: &mut Ui) {
    grid(ui, TOOLS.len(), 4, 52.0, |ui, i, size| {
        let x = &TOOLS[i];
        let on = s.tool == x.tool;
        let (resp, r) = cell(ui, size, t(x.text), on);
        let c = if on { theme::ACCENT } else { theme::TEXT };
        ui.painter().text(
            r.center_top() + vec2(0.0, 20.0),
            Align2::CENTER_CENTER,
            x.icon,
            theme::regular(21.0),
            c,
        );
        let g = widgets::elide(
            ui,
            t(x.text),
            theme::medium(if r.width() < 62.0 { 10.0 } else { 11.0 }),
            if on { theme::TEXT } else { theme::TEXT_DIM },
            r.width() - 2.0,
        );
        ui.painter().galley(pos2(r.center().x - g.size().x * 0.5, r.bottom() - 17.0), g, c);
        if resp.clicked() {
            s.set_tool(x.tool);
        }
        resp.on_hover_text(format!("{}  ({})", t(&format!("{}.tip", x.text)), x.key.to_uppercase()));
    });
}

fn brush(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    title(ui, t("texture.brush"));
    let s = &mut app.texture;
    let mut add = false;
    grid(ui, s.tips.len() + 1, 5, 44.0, |ui, i, size| {
        if i == s.tips.len() {
            let (resp, r) = cell(ui, size, t("texture.tip.add"), false);
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                icon::PLUS,
                theme::regular(18.0),
                theme::TEXT_DIM,
            );
            add |= resp.on_hover_text(t("texture.tip.add")).clicked();
            return;
        }
        let name = if s.tips[i].text.is_empty() { t("texture.tip.mine") } else { t(s.tips[i].text) };
        let (resp, r) = cell(ui, size, name, s.pencil.tip == i);
        let tip = &s.tips[i];
        let pic = s.pics.get(&ctx, &format!("tip {i}"), || tip.icon(72));
        let side = r.height().min(r.width()) - 12.0;
        ui.painter().image(
            pic.id(),
            Rect::from_center_size(r.center(), vec2(side, side)),
            UV,
            if s.pencil.tip == i { theme::ACCENT } else { theme::TEXT },
        );
        if resp.on_hover_text(name).clicked() {
            s.pencil.tip = i;
        }
    });
    slider(
        ui,
        &Spec::new(t("texture.size"), MIN_SIZE, MAX_SIZE, 0.07).percent().decimals(1).log(true),
        &mut s.pencil.size,
    );
    slider(ui, &Spec::new(t("texture.opacity"), 0.0, 1.0, 1.0).percent(), &mut s.pencil.opacity);
    let mirror = s.pencil.symmetry != Symmetry::None;
    if widgets::switch(ui, t("texture.symmetry"), mirror).on_hover_text(t("texture.symmetry.tip")).clicked() {
        s.pencil.symmetry = if mirror { Symmetry::None } else { Symmetry::X };
    }
    if add {
        ask_picture(app, &ctx, Pick::Tip);
    }
}
const UV: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1.0, 1.0) };

fn gradient(s: &mut State, ui: &mut Ui) {
    title(ui, t("texture.gradient"));
    if let Some(r) = widgets::segmented(
        ui,
        s.radial,
        &[(false, t("texture.gradient.line"), ""), (true, t("texture.gradient.round"), "")],
    ) {
        s.radial = r;
    }
    ui.add_space(4.0);
    let o = [
        (false, t("texture.gradient.fade"), t("texture.gradient.fade.tip")),
        (true, t("texture.gradient.color"), t("texture.gradient.color.tip")),
    ];
    if let Some(c) = widgets::segmented(ui, s.fade_to.is_some(), &o) {
        s.fade_to = c.then_some([0.13, 0.14, 0.17]);
    }
    if let Some(c) = &mut s.fade_to {
        widgets::field(ui, t("texture.gradient.end"), |ui| color::swatch3(ui, c));
    }
}

/// Materials and colour.
fn stuff(s: &mut State, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    title(ui, t("texture.material"));
    grid(ui, PRESETS.len(), 4, 66.0, |ui, i, size| {
        let p = &PRESETS[i];
        // The plain paint is the one of any colour: the others win when they are exactly it.
        let on = p.is(&s.stuff) && (i > 0 || !PRESETS[1..].iter().any(|q| q.is(&s.stuff)));
        let (resp, r) = cell(ui, size, t(p.text), on);
        let look = p.on(&s.stuff);
        let name = if i == 0 { format!("ball {:?}", look.color) } else { format!("ball {i}") };
        let pic = s.pics.get(&ctx, &name, || look.ball(88));
        ui.painter().image(
            pic.id(),
            Rect::from_center_size(r.center_top() + vec2(0.0, 27.0), vec2(40.0, 40.0)),
            UV,
            Color32::WHITE,
        );
        let g = widgets::elide(
            ui,
            t(p.text),
            theme::medium(11.0),
            if on { theme::TEXT } else { theme::TEXT_DIM },
            r.width() - 2.0,
        );
        ui.painter().galley(pos2(r.center().x - g.size().x * 0.5, r.bottom() - 17.0), g, theme::TEXT);
        if resp.on_hover_text(t(p.text)).clicked() {
            p.apply(&mut s.stuff);
        }
    });
    ui.add_space(2.0);
    // The ones used here first, and then the rest until eight.
    let mut list = s.recent.clone();
    list.extend(COLORS.iter().filter(|c| !s.recent.contains(c)));
    list.truncate(8);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        color::swatch3(ui, &mut s.stuff.color);
        let w = ((ui.available_width() - 7.0 * 4.0) / 8.0).min(24.0);
        for c in list {
            let (r, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click());
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), t("texture.color.recent"))
            });
            let k = w.min(24.0) * 0.5 - if resp.hovered() { 0.0 } else { 1.5 };
            ui.painter().circle(r.center(), k, theme::rgb(c), Stroke::new(1.0, theme::BORDER));
            if c == s.stuff.color {
                ui.painter().circle_stroke(r.center(), k + 0.5, Stroke::new(1.5, Color32::WHITE));
            }
            if resp.clicked() {
                s.stuff.color = c;
            }
        }
    });
    ui.add_space(6.0);
}

/// What is not needed to begin.
fn fine(app: &mut App, ui: &mut Ui) {
    let s = &mut app.texture;
    let brush = !matches!(s.tool, Tool::Fill | Tool::Gradient | Tool::Pick);
    let paints = matches!(s.tool, Tool::Brush | Tool::Fill | Tool::Gradient);
    if !brush && !paints {
        return;
    }
    widgets::section(
        ui,
        "texture fine",
        icon::SLIDERS_HORIZONTAL,
        t("texture.fine"),
        false,
        |_| {},
        |ui| {
            if brush {
                if s.tips.get(s.pencil.tip).is_none_or(|t| t.has_hardness()) {
                    slider(
                        ui,
                        &Spec::new(t("texture.hardness"), 0.0, 1.0, 0.6).percent(),
                        &mut s.pencil.hardness,
                    );
                }
                if s.pencil.symmetry != Symmetry::None {
                    let o = [
                        (Symmetry::X, t("texture.symmetry.x"), t("texture.symmetry.x.tip")),
                        (Symmetry::Y, t("texture.symmetry.y"), t("texture.symmetry.y.tip")),
                        (Symmetry::Both, t("texture.symmetry.both"), t("texture.symmetry.both.tip")),
                    ];
                    if let Some(k) = widgets::segmented(ui, s.pencil.symmetry, &o) {
                        s.pencil.symmetry = k;
                    }
                }
            }
            if !paints {
                return;
            }
            slider(ui, &Spec::new(t("texture.rough"), 0.0, 1.0, 0.45).percent(), &mut s.stuff.roughness);
            slider(ui, &Spec::new(t("texture.metal"), 0.0, 1.0, 0.0).percent(), &mut s.stuff.metallic);
            slider(ui, &Spec::new(t("texture.glow"), 0.0, 1.0, 0.0).percent(), &mut s.stuff.glow);
            // Shown from -100 to 100: 0 is flat.
            let mut h = s.stuff.height * 2.0 - 1.0;
            if slider(ui, &Spec::new(t("texture.relief"), -1.0, 1.0, 0.0).percent(), &mut h) {
                s.stuff.height = h * 0.5 + 0.5;
                s.stuff.on = s.stuff.on.with(Channel::Height);
            }
            ui.add_space(6.0);
            note(ui, t("texture.channels"));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                for c in Channel::ALL {
                    let on = s.stuff.on.has(c);
                    let b = ui.add(
                        egui::Button::new(RichText::new(channel_name(c)).size(12.0).color(if on {
                            theme::TEXT
                        } else {
                            theme::TEXT_FAINT
                        }))
                        .fill(if on { theme::ACCENT_SOFT } else { theme::SUNKEN })
                        .corner_radius(12),
                    );
                    if b.on_hover_text(tf(
                        "texture.channel.tip",
                        &[("name", &channel_name(c).to_lowercase())],
                    ))
                    .clicked()
                    {
                        s.stuff.on = if on { s.stuff.on.without(c) } else { s.stuff.on.with(c) };
                    }
                }
            });
        },
    );
}
/// Name of a channel.
pub fn channel_name(c: Channel) -> &'static str {
    t(match c {
        Channel::Color => "texture.see.color",
        Channel::Roughness => "texture.see.rough",
        Channel::Metallic => "texture.see.metal",
        Channel::Height => "texture.see.relief",
        Channel::Emission => "texture.see.light",
    })
}
