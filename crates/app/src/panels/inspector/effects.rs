//! Effects of the selected clips, one card for each.
use super::{Edits, Target, apply};
use crate::{
    app::App,
    i18n::t,
    library::{self, effect_name, param_name},
    panels::media::Tab,
    picker::{Purpose, Request},
    theme::{self, icon},
    widgets::{
        self,
        param::{self, Spec},
    },
};
use egui::{Align2, Color32, RichText, Role, Sense, Ui, WidgetInfo, vec2};
use ve_core::{effects::ParamKind, *};

/// Finds the same effect in another clip: by identity, or else the first of its kind.
fn find<'a>(c: &'a mut Clip, like: &(EffectId, String)) -> Option<&'a mut Effect> {
    let i = c
        .effects
        .iter()
        .position(|e| e.id == like.0)
        .or_else(|| c.effects.iter().position(|e| e.kind == like.1))?;
    c.effects.get_mut(i)
}

pub(super) fn show(app: &mut App, ui: &mut Ui, v: &Target, id: &str, title: &str) {
    let mut e = Edits::default();
    let n = v.first.effects.len();
    let title = if n > 0 { format!("{title}  ({n})") } else { title.to_owned() };
    if app.inspector.reveal.is_some_and(|r| v.first.effects.iter().any(|x| x.id == r)) {
        widgets::open_section(ui, id);
    }
    widgets::section(
        ui,
        id,
        icon::MAGIC_WAND,
        &title,
        true,
        |_| (),
        |ui| {
            for (i, fx) in v.first.effects.iter().enumerate() {
                card(app, ui, &mut e, v, fx, i, n);
                ui.add_space(2.0);
            }
            let b = egui::Button::new(
                RichText::new(format!("{}  {}", icon::PLUS, t("effects.add"))).font(theme::medium(13.0)),
            )
            .fill(theme::RAISED)
            .min_size(vec2(ui.available_width(), 32.0));
            if ui.add(b).clicked() {
                app.media.tab = Tab::Effects;
            }
        },
    );
    apply(app, v, e);
}

fn card(app: &mut App, ui: &mut Ui, e: &mut Edits, v: &Target, fx: &Effect, i: usize, n: usize) {
    let key = egui::Id::unique(("effect open", fx.id));
    let mut open = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(n <= 2 || i + 1 == n);
    let like = (fx.id, fx.kind.clone());
    egui::Frame::new()
        .fill(theme::mix(theme::PANEL, theme::SUNKEN, 0.6))
        .corner_radius(8)
        .inner_margin(egui::Margin { left: 8, right: 8, top: 2, bottom: if open { 8 } else { 2 } })
        .show(ui, |ui| {
            ui.push_id(fx.id, |ui| {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
                resp.widget_info(|| {
                    WidgetInfo::selected(Role::DisclosureTriangle, true, open, effect_name(&fx.kind))
                });
                if resp.clicked() {
                    open = !open;
                    ui.data_mut(|d| d.insert_temp(key, open));
                }
                if app.inspector.reveal == Some(fx.id) {
                    app.inspector.reveal = None;
                    ui.data_mut(|d| d.insert_temp(key, true));
                    ui.scroll_to_rect(r, Some(egui::Align::TOP));
                }
                let c = if fx.enabled { theme::TEXT } else { theme::TEXT_FAINT };
                ui.painter().text(
                    r.left_center() + vec2(5.0, 0.0),
                    Align2::CENTER_CENTER,
                    if open { icon::CARET_DOWN } else { icon::CARET_RIGHT },
                    theme::regular(10.0),
                    theme::TEXT_FAINT,
                );
                ui.painter().text(
                    r.left_center() + vec2(22.0, 0.0),
                    Align2::CENTER_CENTER,
                    library::effect_icon(&fx.kind),
                    theme::regular(15.0),
                    c,
                );
                let g = widgets::elide(ui, effect_name(&fx.kind), theme::medium(13.0), c, r.width() - 84.0);
                ui.painter().galley(egui::pos2(r.left() + 36.0, r.center().y - g.size().y * 0.5), g, c);
                let mut side = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(r)
                        .layout(egui::Layout::right_to_left(egui::Align::Center)),
                );
                side.spacing_mut().item_spacing.x = 1.0;
                let m = widgets::small_icon(&mut side, icon::DOTS_THREE_VERTICAL, t("effects.options"));
                widgets::popup(&m, |ui| {
                    let mv = |e: &mut Edits, d: isize| {
                        let like = like.clone();
                        e.add("undo.effect", move |c, _| {
                            if let Some(i) = c.effects.iter().position(|x| x.id == like.0)
                                && let Some(j) = i.checked_add_signed(d).filter(|j| *j < c.effects.len())
                            {
                                c.effects.swap(i, j);
                            }
                        });
                    };
                    if i > 0 && widgets::menu_item(ui, icon::ARROW_UP, t("effects.up"), "").clicked() {
                        mv(e, -1);
                        ui.close();
                    }
                    if i + 1 < n && widgets::menu_item(ui, icon::ARROW_DOWN, t("effects.down"), "").clicked()
                    {
                        mv(e, 1);
                        ui.close();
                    }
                    if widgets::menu_item(ui, icon::ARROW_COUNTER_CLOCKWISE, t("inspector.reset"), "")
                        .clicked()
                    {
                        let like = like.clone();
                        e.add("undo.effect", move |c, _| {
                            if let Some(x) = find(c, &like)
                                && let Some(n) = Effect::new(&x.kind)
                            {
                                x.params = n.params;
                            }
                        });
                        ui.close();
                    }
                    if widgets::menu_danger(ui, icon::TRASH, t("effects.remove"), "").clicked() {
                        let like = like.clone();
                        e.add("undo.effect", move |c, _| {
                            if let Some(x) = find(c, &like).map(|x| x.id) {
                                c.effects.retain(|e| e.id != x);
                            }
                        });
                        ui.close();
                    }
                });
                if widgets::icon_toggle(
                    &mut side,
                    if fx.enabled { icon::EYE } else { icon::EYE_SLASH },
                    t(if fx.enabled { "effects.off" } else { "effects.on" }),
                    !fx.enabled,
                    22.0,
                )
                .clicked()
                {
                    let (like, on) = (like.clone(), !fx.enabled);
                    e.add("undo.effect", move |c, _| {
                        if let Some(x) = find(c, &like) {
                            x.enabled = on;
                        }
                    });
                }
                if open {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    params(app, ui, e, v, fx, &like);
                }
            })
        });
}

/// Row of eight colours to choose which one the three sliders change.
fn hues(ui: &mut Ui, key: egui::Id) -> &'static str {
    const ALL: [(&str, [u8; 3]); 8] = [
        ("red", [235, 70, 70]),
        ("orange", [240, 150, 60]),
        ("yellow", [235, 215, 70]),
        ("green", [80, 190, 90]),
        ("cyan", [70, 200, 210]),
        ("blue", [75, 115, 235]),
        ("purple", [140, 90, 225]),
        ("magenta", [225, 85, 190]),
    ];
    let mut now = ui.data(|d| d.get_temp::<usize>(key)).unwrap_or(0);
    ui.horizontal(|ui| {
        for (i, (n, c)) in ALL.iter().enumerate() {
            let (r, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
            let name = t(&format!("hue.{n}"));
            resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, i == now, name));
            ui.painter().circle_filled(
                r.center(),
                if i == now { 9.0 } else { 8.0 },
                Color32::from_rgb(c[0], c[1], c[2]),
            );
            if i == now {
                ui.painter().circle_stroke(r.center(), 12.0, egui::Stroke::new(2.0, Color32::WHITE));
            }
            if resp.on_hover_text(name).clicked() {
                now = i;
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(key, now));
    ALL[now].0
}

fn params(app: &mut App, ui: &mut Ui, e: &mut Edits, v: &Target, fx: &Effect, like: &(EffectId, String)) {
    let Some(def) = fx.def() else { return };
    let value = |d: &effects::ParamDef| fx.params.get(d.id).cloned().unwrap_or_else(|| d.default_value());
    let curves: Vec<_> = def.params.iter().filter(|d| matches!(d.kind, ParamKind::Curve)).collect();
    if !curves.is_empty() {
        let i = app.inspector.curve.min(curves.len() - 1);
        let names: Vec<_> =
            curves.iter().enumerate().map(|(i, d)| (i, param_name(&fx.kind, d.id), "")).collect();
        if let Some(i) = widgets::segmented(ui, i, &names) {
            app.inspector.curve = i;
        }
        let d = curves[i];
        let c = match d.id {
            "red" => Color32::from_rgb(240, 90, 90),
            "green" => Color32::from_rgb(90, 210, 120),
            "blue" => Color32::from_rgb(100, 145, 255),
            _ => theme::TEXT,
        };
        if let ParamValue::Curve(mut pts) = value(d) {
            let w = ui.available_width();
            if widgets::curve::curve(ui, param_name(&fx.kind, d.id), vec2(w, w * 0.7), &mut pts, c, None) {
                set(e, like, d.id, ParamValue::Curve(pts));
            }
        }
    }
    if def.params.iter().any(|d| matches!(d.kind, ParamKind::Wheel)) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let w = ((ui.available_width() - 16.0) / 3.0).floor();
            for d in &def.params {
                let (ParamKind::Wheel, ParamValue::Color(a)) = (&d.kind, value(d)) else { continue };
                let old = a.at(v.at);
                let mut c = old;
                if widgets::wheel::wheel(ui, param_name(&fx.kind, d.id), w, &mut c) {
                    let (like, id) = (like.clone(), d.id);
                    e.add("undo.effect", move |x, t| {
                        if let Some(ParamValue::Color(a)) = find(x, &like).and_then(|x| x.params.get_mut(id))
                        {
                            a.set_at(t, c);
                        }
                    });
                }
            }
        });
    }
    let hue = (fx.kind == "hsl").then(|| hues(ui, ui.scope_id().with("hue")));
    for d in &def.params {
        if hue.is_some_and(|h| d.id.split('_').next() != Some(h)) {
            continue;
        }
        // The name of the colour is already above.
        let name = match hue {
            Some(_) => t(match d.id.rsplit('_').next() {
                Some("h") => "hsl.hue",
                Some("s") => "hsl.saturation",
                _ => "hsl.lightness",
            }),
            None => param_name(&fx.kind, d.id),
        };
        let (like, id) = (like.clone(), d.id);
        match (&d.kind, value(d)) {
            (ParamKind::Float { .. }, ParamValue::Float(a)) => {
                let Some(spec) = Spec::of_effect(name, &d.kind) else { continue };
                let out = param::row(ui, &spec, &a, 0, v.at, true);
                if let Some(ed) = out.edit {
                    let def = a.clone();
                    e.add("undo.effect", move |c, t| {
                        if let Some(x) = find(c, &like)
                            && let ParamValue::Float(a) =
                                x.params.entry(id.into()).or_insert_with(|| ParamValue::Float(def.clone()))
                        {
                            ed.apply(a, t);
                        }
                    });
                }
                e.seek = e.seek.or(out.seek);
            }
            (ParamKind::Color { .. }, ParamValue::Color(a)) => {
                let (list, seek) = widgets::color::row(ui, name, &a, v.at);
                if !list.is_empty() {
                    let def = a.clone();
                    e.add("undo.effect", move |c, t| {
                        if let Some(x) = find(c, &like)
                            && let ParamValue::Color(a) =
                                x.params.entry(id.into()).or_insert_with(|| ParamValue::Color(def.clone()))
                        {
                            for ed in &list {
                                ed.apply(a, t);
                            }
                        }
                    });
                }
                e.seek = e.seek.or(seek);
            }
            (ParamKind::Bool { .. }, ParamValue::Bool(b)) => {
                if widgets::switch(ui, name, b).clicked() {
                    set(e, &like, id, ParamValue::Bool(!b));
                }
            }
            (ParamKind::Choice { options, .. }, ParamValue::Choice(c)) => {
                let names: Vec<&str> =
                    options.iter().map(|o| t(&format!("fx.{}.{}.{o}", fx.kind, d.id))).collect();
                if let Some(i) = widgets::field(ui, name, |ui| widgets::combo(ui, d.id, c as usize, &names)) {
                    set(e, &like, id, ParamValue::Choice(i as u32));
                }
            }
            (ParamKind::File { extensions }, ParamValue::File(f)) => {
                let label = f.as_ref().and_then(|p| p.file_name()).map_or_else(
                    || t("effects.choose_file").to_owned(),
                    |n| n.to_string_lossy().into_owned(),
                );
                let w = ui.available_width();
                if ui
                    .add(
                        egui::Button::new(format!("{}  {label}", icon::FOLDER_OPEN))
                            .truncate()
                            .min_size(vec2(w, 30.0)),
                    )
                    .clicked()
                {
                    let r = Request {
                        title: t("picker.effect_file").into(),
                        filters: vec![(
                            param_name(&fx.kind, d.id).into(),
                            extensions.iter().map(|s| s.to_string()).collect(),
                        )],
                        ..Default::default()
                    };
                    app.picker.open(ui.ctx(), Purpose::EffectFile { effect: fx.id, param: d.id.into() }, r);
                }
            }
            (ParamKind::Track, ParamValue::Track(k)) => {
                let p = app.editor.snapshot();
                let tracks = &p.seq().audio;
                let names: Vec<&str> = std::iter::once(t("effects.no_track"))
                    .chain(tracks.iter().map(|t| t.name.as_str()))
                    .collect();
                let now = k.and_then(|k| tracks.iter().position(|t| t.id == k)).map_or(0, |i| i + 1);
                if let Some(i) = widgets::field(ui, name, |ui| widgets::combo(ui, d.id, now, &names)) {
                    set(e, &like, id, ParamValue::Track(i.checked_sub(1).map(|i| tracks[i].id)));
                }
            }
            _ => {}
        }
    }
}
fn set(e: &mut Edits, like: &(EffectId, String), id: &'static str, v: ParamValue) {
    let like = like.clone();
    e.add("undo.effect", move |c, _| {
        if let Some(x) = find(c, &like) {
            x.set(id, v.clone());
        }
    });
}
