//! Right panel: properties of what is selected. Only what makes sense for it is shown.
//!
//! Each group reads from a copy of the first selected clip and leaves its changes in [`Edits`], which are then applied to
//! every selected clip.
mod effects;
mod masks;
mod project;
mod text;

use crate::{
    app::App,
    commands::{self, Ramp},
    i18n::{number, t, tf},
    library,
    shortcuts::Command,
    theme::{self, Kind, icon},
    widgets::{
        self,
        param::{self, AnimEdit, Spec},
    },
};
use egui::{Align2, Color32, RichText, ScrollArea, Sense, Ui, vec2};
use glam::Vec2;
use ve_core::{anim::Animatable, ops::Edge, *};

/// State of the panel.
#[derive(Default)]
pub struct State {
    /// Width and height change together.
    unlinked: bool,
    font_search: String,
    /// Curve shown of the effects with several.
    curve: usize,
    /// Typed size of the project.
    size: Option<(u32, u32)>,
    /// Effect just added, to bring it into view.
    pub reveal: Option<EffectId>,
}

type Change = Box<dyn Fn(&mut Clip, Time)>;
/// Changes asked in this frame.
#[derive(Default)]
pub(super) struct Edits {
    list: Vec<(&'static str, Change)>,
    seek: Option<Time>,
}
impl Edits {
    /// `label` is the key of the name of the undo step. The function gets each clip and the time inside of it.
    fn add(&mut self, label: &'static str, f: impl Fn(&mut Clip, Time) + 'static) {
        self.list.push((label, Box::new(f)));
    }
    /// Row for an animated value of the clip.
    fn row<T: Animatable + 'static>(
        &mut self,
        ui: &mut Ui,
        label: &'static str,
        spec: &Spec,
        (c, at): (&mut Clip, Time),
        channel: usize,
        diamond: bool,
        get: fn(&mut Clip) -> &mut Animated<T>,
    ) {
        let out = param::row(ui, spec, get(c), channel, at, diamond);
        self.take(label, out, get);
    }
    fn take<T: Animatable + 'static>(
        &mut self,
        label: &'static str,
        out: param::RowOut,
        get: fn(&mut Clip) -> &mut Animated<T>,
    ) {
        if let Some(e) = out.edit {
            self.add(label, move |c, t| e.apply(get(c), t));
        }
        self.seek = self.seek.or(out.seek);
    }
}

/// Clips being shown.
struct Target {
    ids: Vec<ClipId>,
    first: Clip,
    at: Time,
}
impl Target {
    fn new(app: &App, ids: Vec<ClipId>) -> Option<Self> {
        let first = app.editor.project().seq().clip(*ids.first()?)?.clone();
        let at = first.local(app.playhead).clamp(Time::ZERO, first.duration);
        Some(Self { ids, first, at })
    }
}

/// Draws the panel.
pub fn show(app: &mut App, ui: &mut Ui) {
    let r = ui.available_rect_before_wrap();
    ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink2(vec2(12.0, 0.0))), |ui| {
        ui.add_space(8.0);
        if let Some((c, e)) = app.sel.transition {
            transition(app, ui, c, e);
            return;
        }
        let (video, audio) =
            (Target::new(app, app.visual_selection()), Target::new(app, app.audio_selection()));
        let Some(main) = video.as_ref().or(audio.as_ref()) else {
            scroll(ui, "project", |ui| project::show(app, ui));
            return;
        };
        header(app, ui, main);
        ui.add_space(4.0);
        scroll(ui, "clip", |ui| {
            if let Some(v) = &video {
                match &v.first.source {
                    Source::Text(_) => text::show(app, ui, v),
                    Source::Solid(_) | Source::Gradient { .. } => fill(app, ui, v),
                    _ => {}
                }
                if !matches!(v.first.source, Source::Adjustment) {
                    transform(app, ui, v);
                } else {
                    mixing(app, ui, v);
                }
            }
            if !main.first.is_still() {
                speed(app, ui, main);
            }
            if let Some(v) = &video {
                color(app, ui, v);
                effects::show(app, ui, v, "fx", t("group.effects"));
                masks::show(app, ui, v);
                transitions(app, ui, v);
            }
            if let Some(a) = &audio {
                sound(app, ui, a);
                effects::show(app, ui, a, "afx", t("group.audio_effects"));
            } else if let Some(v) = &video
                && matches!(v.first.source, Source::Sequence(_))
            {
                sound(app, ui, v);
            }
        });
    });
}

fn scroll(ui: &mut Ui, id: &str, f: impl FnOnce(&mut Ui)) {
    ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| {
        ui.set_max_width(ui.available_width() - 8.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        f(ui);
        ui.add_space(20.0);
    });
}

/// Applies what was asked to all the clips.
fn apply(app: &mut App, v: &Target, e: Edits) {
    let now = app.playhead;
    for (label, f) in e.list {
        app.edit_merged(label, label, |p| {
            for id in &v.ids {
                if let Some(c) = p.seq_mut().clip_mut(*id) {
                    let t = c.local(now).clamp(Time::ZERO, c.duration);
                    f(c, t);
                }
            }
        });
    }
    if let Some(t) = e.seek {
        let to = v.first.start + t;
        app.pause();
        app.seek(to);
    }
}

fn header(app: &mut App, ui: &mut Ui, v: &Target) {
    let p = app.editor.snapshot();
    let c = &v.first;
    let kind = Kind::of(&p, c, p.seq().track_of(c.id).map_or(TrackKind::Video, |t| t.kind));
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
    let i = egui::Rect::from_min_size(r.min + vec2(0.0, 3.0), vec2(36.0, 36.0));
    ui.painter().rect_filled(i, 9.0, kind.color());
    ui.painter().text(i.center(), Align2::CENTER_CENTER, kind.icon(), theme::regular(20.0), Color32::WHITE);
    let extra = v.ids.len();
    let name = if extra > 1 { tf("inspector.many", &[("n", &extra.to_string())]) } else { c.name.clone() };
    let g = widgets::elide(ui, &name, theme::semibold(14.5), theme::TEXT, r.width() - 46.0);
    ui.painter().galley(egui::pos2(i.right() + 10.0, r.top() + 4.0), g, theme::TEXT);
    let sub = if extra > 1 {
        t("inspector.many.hint").to_owned()
    } else {
        format!("{} s", number(c.duration.secs(), 2))
    };
    ui.painter().text(
        egui::pos2(i.right() + 10.0, r.top() + 31.0),
        Align2::LEFT_CENTER,
        sub,
        theme::regular(12.0),
        theme::TEXT_FAINT,
    );
    if extra == 1 && resp.on_hover_text(t("inspector.rename")).clicked() {
        app.dialog = Some(crate::dialogs::Dialog::RenameClip(c.id, c.name.clone()));
    }
}

fn reset(ui: &mut Ui) -> bool {
    widgets::small_icon(ui, icon::ARROW_COUNTER_CLOCKWISE, t("inspector.reset")).clicked()
}

fn transform(app: &mut App, ui: &mut Ui, v: &Target) {
    let s = app.seq_settings();
    let (w, h) = (s.width as f32, s.height as f32);
    let (mut e, mut c, at) = (Edits::default(), v.first.clone(), v.at);
    let clear = std::cell::Cell::new(false);
    let linked = !app.inspector.unlinked;
    widgets::section(
        ui,
        "transform",
        icon::FRAME_CORNERS,
        t("group.transform"),
        true,
        |ui| clear.set(reset(ui)),
        |ui| {
            for (i, n, m) in [(0, "prop.x", w), (1, "prop.y", h)] {
                e.row(
                    ui,
                    "undo.move_picture",
                    &Spec::new(t(n), -m, m, 0.0).unit("px").hard(-1e5, 1e5),
                    (&mut c, at),
                    i,
                    i == 0,
                    |c| &mut c.transform.position,
                );
            }
            let scale = |n| Spec::new(t(n), 0.0, 4.0, 1.0).percent().hard(-100.0, 100.0).log(true);
            if linked {
                let now = c.transform.scale.at(at);
                let out = param::row(ui, &scale("prop.size"), &c.transform.scale, 0, at, true);
                match out.edit {
                    // The proportion between both stays as it is.
                    Some(AnimEdit::Set { value, .. }) => {
                        let k = if now.x.abs() > 1e-4 { now.y / now.x } else { 1.0 };
                        e.add("undo.scale", move |c, t| {
                            c.transform.scale.set_at(t, Vec2::new(value, value * k))
                        });
                    }
                    _ => e.take("undo.scale", out, |c| &mut c.transform.scale),
                }
            } else {
                for (i, n) in [(0, "prop.width"), (1, "prop.height")] {
                    e.row(ui, "undo.scale", &scale(n), (&mut c, at), i, i == 0, |c| &mut c.transform.scale);
                }
            }
            e.row(
                ui,
                "undo.rotate",
                &Spec::new(t("prop.rotation"), -180.0, 180.0, 0.0).unit("°").hard(-3600.0, 3600.0),
                (&mut c, at),
                0,
                true,
                |c| &mut c.transform.rotation,
            );
            e.row(
                ui,
                "undo.opacity",
                &Spec::new(t("prop.opacity"), 0.0, 1.0, 1.0).percent(),
                (&mut c, at),
                0,
                true,
                |c| &mut c.transform.opacity,
            );
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if widgets::icon_toggle(ui, icon::LINK_SIMPLE, t("transform.linked"), linked, 30.0).clicked()
                {
                    app.inspector.unlinked ^= true;
                }
                if widgets::icon_button(ui, icon::CROSSHAIR_SIMPLE, t("transform.center")).clicked() {
                    e.add("undo.move_picture", |c, t| c.transform.position.set_at(t, Vec2::ZERO));
                }
                for (ic, n, i) in [
                    (icon::FLIP_HORIZONTAL, "transform.flip_h", 0),
                    (icon::FLIP_VERTICAL, "transform.flip_v", 1),
                ] {
                    if widgets::icon_button(ui, ic, t(n)).clicked() {
                        e.add("undo.flip", move |c, _| {
                            let s = &mut c.transform.scale;
                            s.base[i] = -s.base[i];
                            for k in &mut s.keys {
                                k.value[i] = -k.value[i];
                            }
                        });
                    }
                }
                if widgets::icon_button(ui, icon::ARROW_CLOCKWISE, t("transform.turn")).clicked() {
                    e.add("undo.rotate", |c, t| {
                        let r = c.transform.rotation.at(t);
                        c.transform.rotation.set_at(t, (r + 90.0 + 180.0).rem_euclid(360.0) - 180.0);
                    });
                }
                let crop = app.viewer.mode == super::viewer::Mode::Crop;
                if widgets::icon_toggle(ui, icon::CROP, t("viewer.crop"), crop, 30.0).clicked() {
                    app.viewer.mode = if crop { Default::default() } else { super::viewer::Mode::Crop };
                }
            });
            if app.viewer.mode == super::viewer::Mode::Crop
                || c.transform.crop.is_animated()
                || c.transform.crop.base != [0.0; 4]
            {
                for (i, n) in ["crop.left", "crop.top", "crop.right", "crop.bottom"].into_iter().enumerate() {
                    e.row(
                        ui,
                        "undo.crop",
                        &Spec::new(t(n), 0.0, 1.0, 0.0).percent(),
                        (&mut c, at),
                        i,
                        i == 0,
                        |c| &mut c.transform.crop,
                    );
                }
            }
            if matches!(c.source, Source::Media(_) | Source::Sequence(_)) {
                const FITS: [(FitMode, &str); 4] = [
                    (FitMode::Fit, "fit.fit"),
                    (FitMode::Fill, "fit.fill"),
                    (FitMode::Stretch, "fit.stretch"),
                    (FitMode::Original, "fit.original"),
                ];
                if let Some(i) = widgets::field(ui, t("prop.fit"), |ui| {
                    widgets::combo(
                        ui,
                        "fit",
                        FITS.iter().position(|f| f.0 == c.transform.fit).unwrap_or(0),
                        &FITS.map(|f| t(f.1)),
                    )
                }) {
                    e.add("undo.fit", move |c, _| c.transform.fit = FITS[i].0);
                }
            }
            blend(ui, &mut e, &c);
        },
    );
    if clear.get() {
        e.add("undo.reset", |c, _| {
            c.transform =
                Transform2D { fit: c.transform.fit, anchor: c.transform.anchor, ..Default::default() };
            c.blend = BlendMode::Normal;
        });
    }
    apply(app, v, e);
}

fn blend(ui: &mut Ui, e: &mut Edits, c: &Clip) {
    let names = BlendMode::ALL.map(|b| t(&format!("blend.{b:?}")));
    if let Some(i) = widgets::field(ui, t("prop.blend"), |ui| {
        widgets::combo(ui, "blend", BlendMode::ALL.iter().position(|b| *b == c.blend).unwrap_or(0), &names)
    }) {
        e.add("undo.blend", move |c, _| c.blend = BlendMode::ALL[i]);
    }
}

/// What can be done to an adjustment layer: it has no picture to move.
fn mixing(app: &mut App, ui: &mut Ui, v: &Target) {
    let (mut e, mut c) = (Edits::default(), v.first.clone());
    widgets::section(
        ui,
        "mixing",
        icon::SLIDERS_HORIZONTAL,
        t("element.adjustment"),
        true,
        |_| (),
        |ui| {
            ui.label(RichText::new(t("element.adjustment.hint")).size(12.0).color(theme::TEXT_FAINT));
            e.row(
                ui,
                "undo.opacity",
                &Spec::new(t("prop.opacity"), 0.0, 1.0, 1.0).percent(),
                (&mut c, v.at),
                0,
                true,
                |c| &mut c.transform.opacity,
            );
        },
    );
    apply(app, v, e);
}

fn fill(app: &mut App, ui: &mut Ui, v: &Target) {
    let mut e = Edits::default();
    widgets::section(
        ui,
        "fill",
        icon::PALETTE,
        t("group.fill"),
        true,
        |_| (),
        |ui| match v.first.source.clone() {
            Source::Solid(mut c) => {
                if widgets::field(ui, t("prop.color"), |ui| widgets::color::swatch(ui, &mut c)) {
                    e.add("undo.color", move |x, _| {
                        if let Source::Solid(y) = &mut x.source {
                            *y = c;
                        }
                    });
                }
            }
            Source::Gradient { from: mut a, to: mut b, mut angle } => {
                let mut ch = widgets::field(ui, t("prop.from"), |ui| widgets::color::swatch(ui, &mut a));
                ch |= widgets::field(ui, t("prop.to"), |ui| widgets::color::swatch(ui, &mut b));
                ch |= param::slider(ui, &Spec::new(t("prop.angle"), 0.0, 360.0, 90.0).unit("°"), &mut angle);
                if ch {
                    e.add("undo.color", move |x, _| {
                        if let Source::Gradient { .. } = x.source {
                            x.source = Source::Gradient { from: a, to: b, angle };
                        }
                    });
                }
            }
            _ => {}
        },
    );
    apply(app, v, e);
}

fn speed(app: &mut App, ui: &mut Ui, v: &Target) {
    let c = &v.first;
    let base = c.speed.at(v.at);
    widgets::section(
        ui,
        "speed",
        icon::GAUGE,
        t("group.speed"),
        false,
        |_| (),
        |ui| {
            let fixed = |x: f64| !c.speed.is_animated() && base == x;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let w = (ui.available_width() - 20.0) / 6.0;
                for x in [0.25, 0.5, 1.0, 1.5, 2.0, 4.0] {
                    let b = egui::Button::new(
                        RichText::new(format!(
                            "{}×",
                            number(
                                x,
                                if x == 0.25 {
                                    2
                                } else if x.fract() == 0.0 {
                                    0
                                } else {
                                    1
                                }
                            )
                        ))
                        .font(theme::medium(12.0))
                        .color(if fixed(x) {
                            theme::ON_ACCENT
                        } else {
                            theme::TEXT
                        }),
                    )
                    .fill(if fixed(x) { theme::ACCENT } else { theme::RAISED })
                    .min_size(vec2(w, 28.0));
                    if ui.add(b).clicked() {
                        app.set_speed(x);
                    }
                }
            });
            if c.speed.is_animated() {
                ui.label(RichText::new(t("speed.ramp.on")).size(12.0).color(theme::TEXT_DIM));
                ui.horizontal(|ui| {
                    if ui.button(t("speed.ramp.edit")).clicked() {
                        app.timeline.curves = true;
                    }
                    if ui.button(t("speed.ramp.remove")).clicked() {
                        app.set_speed(1.0);
                    }
                });
            } else {
                let mut s = base.abs() as f32;
                // The length changes when the slider is released: meanwhile the clips that follow must not move.
                let key = ui.scope_id().with("speed drag");
                if let Some(x) = ui.data(|d| d.get_temp::<f32>(key)) {
                    s = x;
                }
                if param::slider(
                    ui,
                    &Spec::new(t("prop.speed"), 0.1, 8.0, 1.0).percent().log(true).hard(0.05, 20.0),
                    &mut s,
                ) {
                    ui.data_mut(|d| d.insert_temp(key, s));
                }
                if !ui.input(|i| i.pointer.any_down())
                    && let Some(x) = ui.data_mut(|d| d.remove_temp::<f32>(key))
                {
                    app.set_speed(x as f64 * if base < 0.0 { -1.0 } else { 1.0 });
                }
            }
            ui.horizontal(|ui| {
                let b = ui
                    .button(format!("{}  {}  {}", icon::CHART_LINE_UP, t("speed.ramp"), icon::CARET_DOWN))
                    .on_hover_text(t("speed.ramp.tip"));
                widgets::popup(&b, |ui| {
                    for r in Ramp::ALL {
                        if widgets::menu_item(ui, icon::CHART_LINE_UP, r.name(), "").clicked() {
                            app.set_ramp(r);
                            ui.close();
                        }
                    }
                });
                if ui.button(format!("{}  {}", icon::REWIND, t("menu.reverse"))).clicked() {
                    app.reverse();
                }
            });
            if !app.visual_selection().is_empty()
                && ui
                    .button(format!("{}  {}", icon::SNOWFLAKE, Command::Freeze.name()))
                    .on_hover_text(app.keys.tip(Command::Freeze))
                    .clicked()
            {
                app.freeze();
            }
            if widgets::switch(ui, t("speed.keep_pitch"), c.keep_pitch).clicked() {
                let (on, ids) = (!c.keep_pitch, app.sel.clips.clone());
                app.edit("undo.speed", |p| {
                    for i in &ids {
                        if let Some(c) = p.seq_mut().clip_mut(*i) {
                            c.keep_pitch = on;
                        }
                    }
                });
            }
        },
    );
}

/// The corrections everybody needs. They live in the "basic" effect, which appears with the first change.
fn color(app: &mut App, ui: &mut Ui, v: &Target) {
    const MAIN: [&str; 6] = ["exposure", "contrast", "saturation", "temperature", "highlights", "shadows"];
    let Some(def) = ve_core::effects::def("basic") else { return };
    let existing = v.first.effects.iter().find(|e| e.kind == "basic").cloned();
    let Some(fx) = existing.clone().or_else(|| Effect::new("basic")) else { return };
    let mut e = Edits::default();
    let clear = std::cell::Cell::new(false);
    widgets::section(
        ui,
        "color",
        icon::PALETTE,
        t("group.color"),
        false,
        |ui| {
            if existing.is_some() {
                clear.set(reset(ui))
            }
        },
        |ui| {
            for p in def.params.iter().filter(|p| MAIN.contains(&p.id)) {
                let (Some(spec), Some(ParamValue::Float(a))) = (
                    Spec::of_effect(library::param_name("basic", p.id), &p.kind),
                    fx.params.get(p.id).cloned().or_else(|| Some(p.default_value())),
                ) else {
                    continue;
                };
                let out = param::row(ui, &spec, &a, 0, v.at, true);
                if let Some(ed) = out.edit {
                    let (id, a) = (p.id, p.default_value());
                    e.add("undo.color", move |c, t| {
                        if !c.effects.iter().any(|x| x.kind == "basic")
                            && let Some(n) = Effect::new("basic")
                        {
                            c.effects.insert(0, n);
                        }
                        let Some(x) = c.effects.iter_mut().find(|x| x.kind == "basic") else { return };
                        if let ParamValue::Float(f) = x.params.entry(id.into()).or_insert_with(|| a.clone()) {
                            ed.apply(f, t);
                        }
                    });
                }
                e.seek = e.seek.or(out.seek);
            }
            if ui.button(format!("{}  {}", icon::ARROW_SQUARE_OUT, t("color.more"))).clicked() {
                app.workspace = crate::workspaces::Workspace::Color;
            }
        },
    );
    if clear.get() {
        e.add("undo.reset", |c, _| c.effects.retain(|x| x.kind != "basic"));
    }
    apply(app, v, e);
}

fn sound(app: &mut App, ui: &mut Ui, v: &Target) {
    let (mut e, mut c, at) = (Edits::default(), v.first.clone(), v.at);
    let clear = std::cell::Cell::new(false);
    widgets::section(
        ui,
        "audio",
        icon::SPEAKER_HIGH,
        t("group.audio"),
        true,
        |ui| clear.set(reset(ui)),
        |ui| {
            e.row(
                ui,
                "undo.volume",
                &Spec::new(t("prop.volume"), -60.0, 12.0, 0.0).unit("dB").decimals(1),
                (&mut c, at),
                0,
                true,
                |c| &mut c.audio.volume_db,
            );
            e.row(
                ui,
                "undo.pan",
                &Spec::new(t("prop.pan"), -1.0, 1.0, 0.0).percent(),
                (&mut c, at),
                0,
                true,
                |c| &mut c.audio.pan,
            );
            let max = (c.duration.secs() as f32).min(10.0);
            let (mut a, mut b) = (c.audio.fade_in.secs() as f32, c.audio.fade_out.secs() as f32);
            let spec =
                |n| Spec::new(t(n), 0.0, max, 0.0).unit("s").decimals(2).hard(0.0, c.duration.secs() as f32);
            if param::slider(ui, &spec("prop.fade_in"), &mut a) {
                e.add("undo.fade", move |c, _| {
                    c.audio.fade_in =
                        Time::from_secs(a as f64).min(c.duration - c.audio.fade_out).max(Time::ZERO)
                });
            }
            if param::slider(ui, &spec("prop.fade_out"), &mut b) {
                e.add("undo.fade", move |c, _| {
                    c.audio.fade_out =
                        Time::from_secs(b as f64).min(c.duration - c.audio.fade_in).max(Time::ZERO)
                });
            }
            if c.link.is_some()
                && ui
                    .button(format!("{}  {}", icon::LINK_BREAK, t("menu.detach")))
                    .on_hover_text(t("menu.detach.tip"))
                    .clicked()
            {
                app.detach_audio();
            }
        },
    );
    if clear.get() {
        e.add("undo.reset", |c, _| c.audio = ClipAudio::default());
    }
    apply(app, v, e);
}

/// Transitions at both sides of the clip.
fn transitions(app: &mut App, ui: &mut Ui, v: &Target) {
    let c = &v.first;
    if v.ids.len() > 1 || (c.transition_in.is_none() && c.transition_out.is_none()) {
        return;
    }
    widgets::section(
        ui,
        "transitions",
        icon::SWAP,
        t("group.transition"),
        false,
        |_| (),
        |ui| {
            for (e, x, n) in [
                (Edge::Start, c.transition_in, "transition.start"),
                (Edge::End, c.transition_out, "transition.end"),
            ] {
                if let Some(x) = x {
                    ui.label(RichText::new(t(n)).size(12.0).color(theme::TEXT_DIM));
                    transition_rows(app, ui, c.id, e, x, c.duration);
                }
            }
        },
    );
}

fn transition(app: &mut App, ui: &mut Ui, id: ClipId, edge: Edge) {
    let p = app.editor.snapshot();
    let Some(c) = p.seq().clip(id) else { return };
    let Some(x) = (if edge == Edge::Start { c.transition_in } else { c.transition_out }) else { return };
    ui.label(RichText::new(format!("{}  {}", icon::SWAP, t("group.transition"))).font(theme::semibold(15.0)));
    ui.add_space(8.0);
    transition_rows(app, ui, id, edge, x, c.duration);
    ui.add_space(8.0);
    if ui
        .button(
            RichText::new(format!("{}  {}", icon::TRASH, t("menu.remove_transition"))).color(theme::DANGER),
        )
        .clicked()
    {
        app.edit("undo.transition", |p| commands::set_transition(p.seq_mut(), id, edge, None));
    }
}
fn transition_rows(app: &mut App, ui: &mut Ui, id: ClipId, edge: Edge, x: Transition, max: Time) {
    let names = TransitionKind::ALL.map(library::transition_name);
    let now = TransitionKind::ALL.iter().position(|k| *k == x.kind).unwrap_or(0);
    let mut new = x;
    if let Some(i) = widgets::field(ui, t("prop.kind"), |ui| {
        widgets::combo(ui, ("transition", edge == Edge::Start), now, &names)
    }) {
        new.kind = TransitionKind::ALL[i];
    }
    let mut d = x.duration.secs() as f32;
    let top = (max.secs() as f32).min(3.0);
    if param::slider(
        ui,
        &Spec::new(t("prop.duration"), 0.1, top.max(0.2), 0.5)
            .unit("s")
            .decimals(2)
            .hard(0.04, max.secs() as f32),
        &mut d,
    ) {
        new.duration = Time::from_secs(d as f64).min(max);
    }
    if new != x {
        app.edit_merged("undo.transition", "transition", |p| {
            if let Some(c) = p.seq_mut().clip_mut(id) {
                if edge == Edge::Start { c.transition_in = Some(new) } else { c.transition_out = Some(new) }
            }
        });
    }
}
