//! Right side: looks first, then light and colour, then the finer tools.
use super::{Target, grade, looks, scopes};
use crate::{
    app::App,
    i18n::{t, tf},
    library::{effect_icon, param_name},
    picker::{Purpose, Request},
    theme::{self, Kind, icon},
    widgets::{
        self,
        param::{self, Spec},
    },
};
use egui::{Align2, Color32, Panel, RichText, Role, ScrollArea, Sense, Ui, WidgetInfo, vec2};
use std::{cell::Cell, path::PathBuf};
use ve_core::*;

/// Controls of light and colour that are always in sight, and the ones behind "more".
const MAIN: [&str; 6] = ["exposure", "contrast", "highlights", "shadows", "saturation", "temperature"];
const MORE: [&str; 4] = ["tint", "vibrance", "whites", "blacks"];

pub(super) fn show(app: &mut App, ui: &mut Ui, target: Option<&Target>) {
    let Some(x) = target else {
        let c = ui.max_rect().center();
        ui.painter().text(
            c - vec2(0.0, 24.0),
            Align2::CENTER_CENTER,
            icon::CURSOR_CLICK,
            theme::regular(34.0),
            theme::TEXT_FAINT,
        );
        ui.painter().text(
            c + vec2(0.0, 14.0),
            Align2::CENTER_CENTER,
            t("color.none.title"),
            theme::semibold(15.0),
            theme::TEXT,
        );
        ui.painter().text(
            c + vec2(0.0, 38.0),
            Align2::CENTER_CENTER,
            t("color.none.hint"),
            theme::regular(12.5),
            theme::TEXT_DIM,
        );
        return;
    };
    Panel::bottom("color share")
        .exact_size(54.0)
        .resizable(false)
        .show_separator_line(false)
        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 8)))
        .show(ui, |ui| share(app, ui, x));
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range().shrink(12.0), r.bottom(), egui::Stroke::new(1.0, theme::BORDER));
    ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink2(vec2(12.0, 0.0))), |ui| {
        ui.add_space(8.0);
        header(app, ui, x);
        ui.add_space(6.0);
        ScrollArea::vertical().id_salt("color").auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(ui.available_width() - 8.0);
            ui.spacing_mut().item_spacing.y = 4.0;
            fix(app, ui, x);
            styles(app, ui, x);
            light(app, ui, x);
            curves(app, ui, x);
            wheels(app, ui, x);
            hues(app, ui, x);
            lut(app, ui, x);
            widgets::section(
                ui,
                "color scopes",
                icon::CHART_BAR,
                t("color.group.scopes"),
                false,
                |_| (),
                |ui| scopes::show(app, ui),
            );
            ui.add_space(12.0);
        });
    });
}

fn header(app: &mut App, ui: &mut Ui, x: &Target) {
    let p = app.editor.snapshot();
    let kind = Kind::of(&p, &x.main, TrackKind::Video);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
    let i = egui::Rect::from_min_size(r.min + vec2(0.0, 2.0), vec2(36.0, 36.0));
    ui.painter().rect_filled(i, 9.0, kind.color());
    ui.painter().text(i.center(), Align2::CENTER_CENTER, kind.icon(), theme::regular(20.0), Color32::WHITE);
    let g = widgets::elide(ui, &x.main.name, theme::semibold(14.5), theme::TEXT, r.width() - 84.0);
    ui.painter().galley(egui::pos2(i.right() + 10.0, r.top() + 3.0), g, theme::TEXT);
    let sub = if x.ids.len() > 1 {
        tf("color.many", &[("n", &x.ids.len().to_string())])
    } else if x.main.source == Source::Adjustment {
        t("color.layer.hint").into()
    } else {
        t("color.one").into()
    };
    ui.painter().text(
        egui::pos2(i.right() + 10.0, r.top() + 29.0),
        Align2::LEFT_CENTER,
        sub,
        theme::regular(12.0),
        theme::TEXT_DIM,
    );
    let b = egui::Rect::from_center_size(egui::pos2(r.right() - 15.0, r.center().y), vec2(30.0, 30.0));
    let any = grade::has_grade(&x.main);
    if ui
        .scope_builder(egui::UiBuilder::new().max_rect(b), |ui| {
            widgets::icon_button_if(ui, any, icon::ARROW_COUNTER_CLOCKWISE, t("color.reset_all")).clicked()
        })
        .inner
    {
        x.edit(app, "color.undo.reset", "color reset", |c, _| grade::paste(c, &[]));
        app.editor.commit();
    }
}

/// Button that measures the frame and corrects it.
fn fix(app: &mut App, ui: &mut Ui, x: &Target) {
    // Only when what was measured is the frame on screen.
    let ready = app.color.measured.as_ref().filter(|m| m.0 == app.color.number).map(|m| m.2);
    let b = egui::Button::new(
        RichText::new(format!("{}  {}", icon::MAGIC_WAND, t("color.auto"))).font(theme::semibold(13.5)),
    )
    .fill(theme::RAISED)
    .corner_radius(8);
    if ui
        .add_enabled_ui(ready.is_some(), |ui| ui.add_sized(vec2(ui.available_width(), 36.0), b))
        .inner
        .on_hover_text(t("color.auto.tip"))
        .on_disabled_hover_text(t("color.auto.wait"))
        .clicked()
        && let Some(f) = ready
    {
        if f.is_small() {
            app.toasts.info(t("color.auto.fine"));
            return;
        }
        let only = Target { main: x.main.clone(), ids: vec![x.main.id], at: x.at };
        only.edit(app, "color.undo.auto", "color auto", move |c, at| {
            grade::change(c, "basic", |e| f.apply(e, at))
        });
        app.editor.commit();
        app.toasts.success(t("color.auto.done"));
    }
    ui.add_space(2.0);
}

/// Small button of a section that leaves it as it was.
fn reset(ui: &mut Ui, show: bool, flag: &Cell<bool>) {
    if show {
        flag.set(widgets::small_icon(ui, icon::ARROW_COUNTER_CLOCKWISE, t("inspector.reset")).clicked());
    }
}
/// Section for the user's effect of a kind, with its button to clear it.
fn section(
    app: &mut App,
    ui: &mut Ui,
    x: &Target,
    kind: &'static str,
    title: &str,
    open: bool,
    body: impl FnOnce(&mut App, &mut Ui),
) {
    let flag = Cell::new(false);
    widgets::section(
        ui,
        &format!("color {kind}"),
        effect_icon(kind),
        title,
        open,
        |ui| reset(ui, grade::own(&x.main, kind).is_some(), &flag),
        |ui| body(app, ui),
    );
    if flag.get() {
        x.edit(app, "color.undo.reset", "color reset", |c, _| grade::clear(c, kind));
        app.editor.commit();
    }
}

fn styles(app: &mut App, ui: &mut Ui, x: &Target) {
    let now = grade::look(&x.main);
    widgets::section(
        ui,
        "color looks",
        icon::IMAGES,
        t("color.group.looks"),
        true,
        |_| (),
        |ui| {
            let w = ((ui.available_width() - 16.0) / 3.0).floor();
            let shape = app.seq_settings();
            // The pictures have the shape of the project, within reason.
            let pic = (w * shape.height as f32 / shape.width.max(1) as f32).clamp(w * 0.5, w * 1.1);
            // While playing, the pictures may still be the ones of the clip before.
            let tint = if app.color.pictured == Some(x.main.id) {
                Color32::WHITE
            } else {
                Color32::from_white_alpha(70)
            };
            for (row, ids) in std::iter::once("").chain(looks::ALL).collect::<Vec<_>>().chunks(3).enumerate()
            {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for (i, id) in ids.iter().enumerate() {
                        let on = now.as_ref().map_or("", |n| n.0.as_str()) == *id;
                        let name = t(&if id.is_empty() {
                            "color.look.none".to_owned()
                        } else {
                            format!("color.look.{id}")
                        });
                        let (r, place) = tile(ui, vec2(w, pic + 22.0), name, on);
                        if let Some(tex) = app.color.pictures.get(row * 3 + i) {
                            let (s, b) = (tex.resolution_vec2(), place.size());
                            let k = (b.x / s.x).max(b.y / s.y);
                            let uv = egui::Rect::from_center_size(
                                egui::pos2(0.5, 0.5),
                                vec2(b.x / (s.x * k), b.y / (s.y * k)),
                            );
                            egui::Image::from_texture((tex.id(), b))
                                .uv(uv)
                                .tint(tint)
                                .corner_radius(6)
                                .paint_at(ui, place);
                        }
                        if r.clicked() && !on {
                            let k = now.as_ref().map_or(1.0, |n| n.1);
                            x.edit(app, "color.undo.look", "color look", |c, _| {
                                grade::set_look(c, Some(*id).filter(|i| !i.is_empty()), k)
                            });
                            app.editor.commit();
                        }
                    }
                });
                ui.add_space(3.0);
            }
            if let Some((id, k)) = &now {
                let mut k = *k;
                if param::slider(ui, &Spec::new(t("color.strength"), 0.0, 1.0, 1.0).percent(), &mut k) {
                    x.edit(app, "color.undo.strength", "color strength", |c, _| {
                        grade::set_look(c, Some(id), k)
                    });
                }
            }
        },
    );
}
/// Card of a look.
fn tile(ui: &mut Ui, size: egui::Vec2, label: &str, on: bool) -> (egui::Response, egui::Rect) {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, label));
    let pic = egui::Rect::from_min_max(r.min, egui::pos2(r.right(), r.bottom() - 22.0)).shrink(2.5);
    ui.painter().rect_filled(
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
    ui.painter().rect_filled(pic, 6.0, theme::SUNKEN);
    let c = if on { Color32::WHITE } else { theme::TEXT };
    let g = widgets::elide(ui, label, theme::medium(11.5), c, r.width() - 8.0);
    ui.painter().galley(
        egui::pos2(r.center().x - g.size().x * 0.5, r.bottom() - 11.5 - g.size().y * 0.5),
        g,
        c,
    );
    if on {
        ui.painter().rect_stroke(r, 9.0, egui::Stroke::new(2.0, theme::ACCENT), egui::StrokeKind::Inside);
    } else {
        widgets::focus_ring(ui, &resp, r, 9.0);
    }
    (resp.on_hover_cursor(egui::CursorIcon::PointingHand), pic)
}

/// Value of a parameter, or the neutral one while the effect does not exist.
fn value(x: &Target, kind: &str, id: &str) -> Option<(ParamValue, &'static effects::ParamDef)> {
    let d = effects::def(kind)?.params.iter().find(|p| p.id == id)?;
    Some((
        grade::own(&x.main, kind)
            .and_then(|e| e.params.get(id).cloned())
            .unwrap_or_else(|| d.default_value()),
        d,
    ))
}
fn change(app: &mut App, x: &Target, kind: &'static str, id: &'static str, f: impl Fn(&mut Effect, Time)) {
    x.edit(app, "undo.color", &format!("color {kind} {id}"), |c, at| grade::change(c, kind, |e| f(e, at)));
}

fn number(app: &mut App, ui: &mut Ui, x: &Target, kind: &'static str, id: &'static str, label: &str) {
    let Some((ParamValue::Float(a), d)) = value(x, kind, id) else { return };
    let Some(spec) = Spec::of_effect(label, &d.kind) else { return };
    let out = ui.push_id((kind, id), |ui| param::row(ui, &spec, &a, 0, x.at, true)).inner;
    if let Some(ed) = out.edit {
        change(app, x, kind, id, |e, at| {
            if let ParamValue::Float(v) = e.params.entry(id.into()).or_insert_with(|| d.default_value()) {
                ed.apply(v, at);
            }
        });
    }
    if let Some(s) = out.seek {
        let to = x.main.start + s;
        app.pause();
        app.seek(to);
    }
}

fn light(app: &mut App, ui: &mut Ui, x: &Target) {
    section(app, ui, x, "basic", t("color.group.light"), true, |app, ui| {
        for id in MAIN {
            number(app, ui, x, "basic", id, name("basic", id));
        }
        let open = app.color.fine;
        let b = egui::Button::new(
            RichText::new(format!(
                "{}  {}",
                if open { icon::CARET_UP } else { icon::CARET_DOWN },
                t(if open { "color.fine.less" } else { "color.fine" })
            ))
            .size(12.5)
            .color(theme::TEXT_DIM),
        )
        .fill(Color32::TRANSPARENT);
        if open {
            for id in MORE {
                number(app, ui, x, "basic", id, name("basic", id));
            }
        }
        if ui.add(b).clicked() {
            app.color.fine ^= true;
        }
    });
}
/// Plainer names than the ones of the effects list, where there is one.
fn name(kind: &str, id: &str) -> &'static str {
    let k = format!("color.{kind}.{id}");
    if crate::i18n::has(&k) { t(&k) } else { param_name(kind, id) }
}
fn hint(ui: &mut Ui, key: &str) {
    ui.label(RichText::new(t(key)).size(12.0).color(theme::TEXT_DIM));
    ui.add_space(2.0);
}

fn curves(app: &mut App, ui: &mut Ui, x: &Target) {
    section(app, ui, x, "curves", t("color.group.curves"), false, |app, ui| {
        hint(ui, "color.curves.text");
        const ALL: [(&str, Color32); 4] = [
            ("master", theme::TEXT),
            ("red", Color32::from_rgb(240, 90, 90)),
            ("green", Color32::from_rgb(90, 210, 120)),
            ("blue", Color32::from_rgb(100, 145, 255)),
        ];
        let names: Vec<_> = ALL.iter().enumerate().map(|(i, c)| (i, param_name("curves", c.0), "")).collect();
        if let Some(i) = widgets::segmented(ui, app.color.curve, &names) {
            app.color.curve = i;
        }
        let (id, color) = ALL[app.color.curve.min(3)];
        let Some((ParamValue::Curve(mut pts), _)) = value(x, "curves", id) else { return };
        let back = app.color.measured.as_ref().map(|m| {
            let h = &m.1.histogram;
            scopes::levels(
                match id {
                    "red" => &h.red,
                    "green" => &h.green,
                    "blue" => &h.blue,
                    _ => &h.luma,
                },
                64,
            )
        });
        let w = ui.available_width();
        if ui
            .push_id(id, |ui| {
                widgets::curve::curve(
                    ui,
                    param_name("curves", id),
                    vec2(w, w * 0.66),
                    &mut pts,
                    color,
                    back.as_deref(),
                )
            })
            .inner
        {
            change(app, x, "curves", id, |e, _| e.set(id, ParamValue::Curve(pts.clone())));
        }
    });
}

fn wheels(app: &mut App, ui: &mut Ui, x: &Target) {
    section(app, ui, x, "wheels", t("color.group.wheels"), false, |app, ui| {
        hint(ui, "color.wheels.text");
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let w = ((ui.available_width() - 16.0) / 3.0).floor();
            for id in ["shadows", "midtones", "highlights"] {
                let Some((ParamValue::Color(a), d)) = value(x, "wheels", id) else { continue };
                let mut c = a.at(x.at);
                if widgets::wheel::wheel(ui, param_name("wheels", id), w, &mut c) {
                    change(app, x, "wheels", id, |e, at| {
                        if let ParamValue::Color(a) =
                            e.params.entry(id.into()).or_insert_with(|| d.default_value())
                        {
                            a.set_at(at, c);
                        }
                    });
                }
            }
        });
    });
}

/// The eight colours: name, and the parameters that change it.
const HUES: [(&str, [u8; 3], [&str; 3]); 8] = [
    ("red", [235, 70, 70], ["red_h", "red_s", "red_l"]),
    ("orange", [240, 150, 60], ["orange_h", "orange_s", "orange_l"]),
    ("yellow", [235, 215, 70], ["yellow_h", "yellow_s", "yellow_l"]),
    ("green", [80, 190, 90], ["green_h", "green_s", "green_l"]),
    ("cyan", [70, 200, 210], ["cyan_h", "cyan_s", "cyan_l"]),
    ("blue", [75, 115, 235], ["blue_h", "blue_s", "blue_l"]),
    ("purple", [140, 90, 225], ["purple_h", "purple_s", "purple_l"]),
    ("magenta", [225, 85, 190], ["magenta_h", "magenta_s", "magenta_l"]),
];
fn hues(app: &mut App, ui: &mut Ui, x: &Target) {
    section(app, ui, x, "hsl", t("color.group.hsl"), false, |app, ui| {
        hint(ui, "color.hsl.text");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let w = (ui.available_width() / 8.0).floor();
            for (i, (n, c, params)) in HUES.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
                let (on, name) = (app.color.hue == i, t(&format!("hue.{n}")));
                resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name));
                ui.painter().circle_filled(r.center(), if on { 10.0 } else { 9.0 }, Color32::from_rgb(c[0], c[1], c[2]));
                if on { ui.painter().circle_stroke(r.center(), 13.0, egui::Stroke::new(2.0, Color32::WHITE)); }
                // A mark under the ones already changed.
                if params.iter().any(|p| matches!(value(x, "hsl", p), Some((ParamValue::Float(a), _)) if a.is_animated() || a.base != 0.0)) { ui.painter().circle_filled(r.center_bottom() - vec2(0.0, 0.5), 2.0, theme::ACCENT); }
                widgets::focus_ring(ui, &resp, r, 8.0);
                if resp.on_hover_text(name).clicked() { app.color.hue = i; }
            }
        });
        let h = HUES[app.color.hue.min(7)];
        ui.label(RichText::new(t(&format!("hue.{}", h.0))).font(theme::medium(12.5)));
        for (id, n) in h.2.into_iter().zip(["hsl.hue", "hsl.saturation", "hsl.lightness"]) {
            number(app, ui, x, "hsl", id, t(n));
        }
    });
}

fn lut(app: &mut App, ui: &mut Ui, x: &Target) {
    section(app, ui, x, "lut", t("color.group.lut"), false, |app, ui| {
        hint(ui, "color.lut.text");
        let file = grade::own(&x.main, "lut").and_then(|e| e.file("file"));
        let label = file
            .as_ref()
            .and_then(|p| p.file_name())
            .map_or_else(|| t("color.lut.choose").to_owned(), |n| n.to_string_lossy().into_owned());
        let b = egui::Button::new(format!("{}  {label}", icon::FOLDER_OPEN))
            .truncate()
            .min_size(vec2(ui.available_width(), 32.0));
        if ui.add(b).clicked() {
            app.color.lut_for = x.ids.clone();
            let r = Request {
                title: t("color.lut.choose").into(),
                filters: vec![(t("color.lut.files").into(), vec!["cube".into()])],
                folder: file.as_ref().and_then(|f| f.parent()).map(Into::into),
                ..Default::default()
            };
            app.color.picker.open(ui.ctx(), Purpose::File, r);
        }
        if file.is_some() {
            number(app, ui, x, "lut", "intensity", t("color.strength"));
        }
    });
}
/// The file chosen for a LUT, if the dialog was answered.
pub(super) fn take_lut(app: &mut App) {
    for (_, files) in app.color.picker.poll() {
        let Some(f) = files.into_iter().next() else { continue };
        let ids = std::mem::take(&mut app.color.lut_for);
        set_lut(app, &ids, f);
    }
}
fn set_lut(app: &mut App, ids: &[ClipId], f: PathBuf) {
    // Better to know now than to see nothing happen.
    let read = std::fs::read_to_string(&f)
        .map_err(|e| e.to_string())
        .and_then(|s| ve_render::parse_cube(&s).map(|_| ()));
    if let Err(e) = read {
        app.toasts.error(tf(
            "color.lut.bad",
            &[("name", &f.file_name().unwrap_or_default().to_string_lossy()), ("error", &e)],
        ));
        return;
    }
    app.edit("color.undo.lut", |p| {
        for id in ids {
            if let Some(c) = p.seq_mut().clip_mut(*id) {
                grade::change(c, "lut", |e| e.set("file", ParamValue::File(Some(f.clone()))));
            }
        }
    });
}

/// Copy, paste and give the colour to the rest.
fn share(app: &mut App, ui: &mut Ui, x: &Target) {
    let (any, layer) = (grade::has_grade(&x.main), x.main.source == Source::Adjustment);
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let w = ((ui.available_width() - 12.0) / 3.6).floor();
        let b = |ic: &str, k: &str, w: f32| {
            egui::Button::new(RichText::new(format!("{ic}  {}", t(k))).font(theme::medium(13.0)))
                .min_size(vec2(w, 34.0))
                .corner_radius(8)
        };
        if ui
            .add_enabled(any, b(icon::COPY, "color.copy", w))
            .on_hover_text(t("color.copy.tip"))
            .on_disabled_hover_text(t("color.compare.nothing"))
            .clicked()
        {
            app.color.clipboard = Some(grade::copy(&x.main));
            app.toasts.success(t("color.copied"));
        }
        let clip = app.color.clipboard.clone();
        if ui
            .add_enabled(clip.is_some(), b(icon::CLIPBOARD_TEXT, "color.paste", w))
            .on_hover_text(t("color.paste.tip"))
            .on_disabled_hover_text(t("color.paste.empty"))
            .clicked()
            && let Some(g) = clip
        {
            x.edit(app, "color.undo.paste", "color paste", |c, _| grade::paste(c, &g));
            app.editor.commit();
        }
        let m = ui
            .add_enabled(any && !layer, b(icon::STACK, "color.all", ui.available_width()))
            .on_hover_text(t("color.all.tip"))
            .on_disabled_hover_text(t(if layer { "color.all.layer" } else { "color.compare.nothing" }));
        egui::Popup::menu(&m).show(|ui| {
            ui.set_width(300.0);
            if x.ids.len() > 1 && choice(ui, icon::SELECTION_ALL, "color.all.selected") {
                let g = grade::copy(&x.main);
                x.edit(app, "color.undo.paste", "color paste", |c, _| grade::paste(c, &g));
                app.editor.commit();
                ui.close();
            }
            if choice(ui, icon::SQUARES_FOUR, "color.all.clips") {
                let n = app.edit("color.undo.all", |p| grade::paste_to_all(p.seq_mut(), x.main.id));
                app.toasts.success(tf("color.all.done", &[("n", &n.to_string())]));
                ui.close();
            }
            if choice(ui, icon::SLIDERS_HORIZONTAL, "color.all.adjustment") {
                if let Some(id) = app.edit("color.undo.all", |p| {
                    grade::to_layer(p.seq_mut(), x.main.id, t("color.layer.name"))
                }) {
                    app.select(&[id]);
                    app.toasts.success(t("color.all.layered"));
                }
                ui.close();
            }
        });
    });
}
/// Entry of a menu with an explanation under its name.
fn choice(ui: &mut Ui, ic: &str, key: &str) -> bool {
    let text = ui.painter().layout(
        t(&format!("{key}.text")).to_owned(),
        theme::regular(12.0),
        theme::TEXT_DIM,
        ui.available_width() - 48.0,
    );
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), text.size().y + 34.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, t(key)));
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 7.0, theme::RAISED_2);
    }
    ui.painter().text(
        r.left_top() + vec2(20.0, 20.0),
        Align2::CENTER_CENTER,
        ic,
        theme::regular(18.0),
        theme::ACCENT,
    );
    ui.painter().text(
        r.left_top() + vec2(40.0, 16.0),
        Align2::LEFT_CENTER,
        t(key),
        theme::medium(13.0),
        theme::TEXT,
    );
    ui.painter().galley(r.left_top() + vec2(40.0, 27.0), text, theme::TEXT_DIM);
    resp.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_style_file_is_checked_before_it_is_used() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::with_config(ve_gpu::Gpu::headless().unwrap(), None, dir.path().into()).unwrap();
        let id = app.editor.edit("x", |p| {
            let t = p.seq().video[0].id;
            p.seq_mut()
                .place(
                    t,
                    Clip::new("c", Source::Scene(SceneId(1)), Time::ZERO, Time::from_secs(2.0)),
                    ops::PlaceMode::Overwrite,
                )
                .unwrap()
        });
        let file = |n: &str, s: &str| {
            let f = dir.path().join(n);
            std::fs::write(&f, s).unwrap();
            f
        };
        let (good, bad) = (
            file("a.cube", "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n"),
            file("b.cube", "hola"),
        );
        let used = |app: &App| {
            grade::own(app.editor.project().seq().clip(id).unwrap(), "lut").and_then(|e| e.file("file"))
        };
        set_lut(&mut app, &[id], bad);
        set_lut(&mut app, &[id], dir.path().join("no.cube"));
        assert_eq!(used(&app), None);
        set_lut(&mut app, &[id], good.clone());
        assert_eq!(used(&app), Some(good));
    }
    #[test]
    fn every_control_exists_and_has_a_name() {
        for id in MAIN.iter().chain(&MORE) {
            assert!(effects::def("basic").unwrap().params.iter().any(|p| p.id == *id), "{id}");
        }
        for (n, _, ids) in HUES {
            assert!(crate::i18n::has(&format!("hue.{n}")));
            for id in ids {
                assert!(effects::def("hsl").unwrap().params.iter().any(|p| p.id == id), "{id}");
            }
        }
        for l in looks::ALL {
            assert!(crate::i18n::has(&format!("color.look.{l}")), "{l}");
        }
    }
}
