//! Right side: the strip or the clip that is chosen. Sounds ready to use first, then the effects one by one.
use super::{
    desk::{self, Channel, Owner},
    plots,
    presets::{self, Preset},
    strips,
};
use crate::{
    app::App,
    i18n::{number, t, tf},
    library::{effect_icon, effect_name, param_name},
    theme::{self, Kind, icon},
    widgets::{
        self,
        param::{self, AnimEdit, RowOut, Spec},
    },
};
use egui::{
    Align2, Color32, Rect, RichText, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo,
    pos2, vec2,
};
use ve_core::{
    effects::{ParamDef, ParamKind},
    *,
};

type Change = Box<dyn Fn(&mut Vec<Effect>, Time)>;
/// Changes of a chain asked in this frame. They go to every owner, each with its own clock.
#[derive(Default)]
struct Asked {
    list: Vec<(&'static str, String, Change)>,
    seek: Option<Time>,
}
impl Asked {
    /// Steps with the same `key` join while the button of the mouse is down.
    fn add(
        &mut self,
        label: &'static str,
        key: impl Into<String>,
        f: impl Fn(&mut Vec<Effect>, Time) + 'static,
    ) {
        self.list.push((label, key.into(), Box::new(f)));
    }
    /// A change of one effect. In other clips it goes to the first of the same kind.
    fn one(&mut self, e: &Effect, what: &str, f: impl Fn(&mut Effect, Time) + 'static) {
        let (id, kind) = (e.id, e.kind.clone());
        self.add("undo.effect", format!("fx {id:?} {what}"), move |v, t| {
            if let Some(i) =
                v.iter().position(|x| x.id == id).or_else(|| v.iter().position(|x| x.kind == kind))
            {
                f(&mut v[i], t);
            }
        });
    }
    fn anim(&mut self, e: &Effect, p: &ParamDef, edit: AnimEdit) {
        let (id, d) = (p.id, p.default_value());
        self.one(e, id, move |x, t| {
            if let ParamValue::Float(a) = x.params.entry(id.into()).or_insert_with(|| d.clone()) {
                edit.apply(a, t);
            }
        });
    }
}

/// Draws the panel.
pub fn show(app: &mut App, ui: &mut Ui) {
    let p = app.editor.snapshot();
    let s = p.seq();
    let r = ui.available_rect_before_wrap();
    ui.scope_builder(UiBuilder::new().max_rect(r.shrink2(vec2(12.0, 0.0))), |ui| {
        ui.add_space(10.0);
        let c = app.audio.channel;
        let clips = app.audio_selection();
        let clip = clips.first().and_then(|c| s.clip(*c));
        if clip.is_some() {
            let name = desk::name(s, c).unwrap_or_default();
            let (a, b) = (tf("audio.tab.channel", &[("name", name)]), t("audio.tab.clip"));
            if let Some(x) = widgets::segmented(
                ui,
                app.audio.clip,
                &[(true, b, t("audio.tab.clip.tip")), (false, a.as_str(), t("audio.tab.channel.tip"))],
            ) {
                app.audio.clip = x;
            }
            ui.add_space(2.0);
        }
        if let (Some(clip), true) = (clip, app.audio.clip) {
            clip_panel(app, ui, &p, clip, &clips)
        } else {
            channel_panel(app, ui, s, c)
        }
    });
}
fn scroll(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, f: impl FnOnce(&mut Ui)) {
    ScrollArea::vertical().id_salt(egui::Id::unique(id)).auto_shrink(false).show(ui, |ui| {
        ui.set_max_width(ui.available_width() - 8.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        f(ui);
        ui.add_space(20.0);
    });
}

fn header(ui: &mut Ui, ic: &str, c: Color32, name: &str, sub: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
    let i = Rect::from_min_size(r.min + vec2(0.0, 4.0), vec2(36.0, 36.0));
    ui.painter().rect_filled(i, 9.0, theme::mix(theme::PANEL, c, 0.8));
    ui.painter().text(i.center(), Align2::CENTER_CENTER, ic, theme::regular(20.0), Color32::WHITE);
    let g = widgets::elide(ui, name, theme::semibold(14.5), theme::TEXT, r.width() - 46.0);
    ui.painter().galley(pos2(i.right() + 10.0, r.top() + 5.0), g, theme::TEXT);
    let g = widgets::elide(ui, sub, theme::regular(12.0), theme::TEXT_FAINT, r.width() - 46.0);
    ui.painter().galley(pos2(i.right() + 10.0, r.top() + 25.0), g, theme::TEXT_FAINT);
    resp
}

fn channel_panel(app: &mut App, ui: &mut Ui, s: &Sequence, c: Channel) {
    let sub = match c {
        Channel::Track(id) => {
            let n = s.audio.iter().find(|t| t.id == id).map_or(0, |t| t.clips.len());
            if n == 0 {
                t("audio.track.none").to_owned()
            } else if n == 1 {
                t("audio.track.one").to_owned()
            } else {
                tf("audio.track.many", &[("n", &n.to_string())])
            }
        }
        Channel::Bus(id) => {
            let n = s
                .audio
                .iter()
                .filter(|t| t.mix.output == Some(id) || t.mix.sends.iter().any(|x| x.bus == id))
                .count();
            if n == 0 {
                t("audio.group.none").to_owned()
            } else if n == 1 {
                t("audio.group.one").to_owned()
            } else {
                tf("audio.group.many", &[("n", &n.to_string())])
            }
        }
        Channel::Master => t("audio.master.hint").to_owned(),
    };
    header(ui, strips::symbol(c), strips::color(s, c), desk::name(s, c).unwrap_or_default(), &sub);
    scroll(ui, ("channel", c), |ui| {
        let o = Owner::Channel(c);
        styles(app, ui, s, o, &[o], if c == Channel::Master { presets::MASTER } else { presets::VOICES });
        chain(app, ui, s, o, &[o]);
        if let Channel::Track(id) = c {
            widgets::section(
                ui,
                "audio routing",
                icon::GIT_FORK,
                t("audio.routing"),
                false,
                |_| (),
                |ui| routing(app, ui, id),
            );
        }
        if let Channel::Bus(id) = c {
            if s.audio.iter().all(|t| t.mix.output != Some(id) && t.mix.sends.iter().all(|x| x.bus != id)) {
                ui.add_space(8.0);
                ui.add(
                    egui::Label::new(RichText::new(t("audio.group.how")).size(12.5).color(theme::TEXT_DIM))
                        .wrap(),
                );
            }
            ui.add_space(8.0);
            if ui
                .button(
                    RichText::new(format!("{}  {}", icon::TRASH, t("audio.group.remove")))
                        .color(theme::DANGER),
                )
                .clicked()
            {
                app.edit("audio.undo.group", |p| p.seq_mut().remove_bus(id));
            }
        }
    });
}

fn clip_panel(app: &mut App, ui: &mut Ui, p: &Project, c: &Clip, all: &[ClipId]) {
    let many = all.len() > 1;
    let name = if many { tf("inspector.many", &[("n", &all.len().to_string())]) } else { c.name.clone() };
    let sub = if many {
        t("inspector.many.hint").to_owned()
    } else {
        format!("{} s", number(c.duration.secs(), 2))
    };
    header(ui, icon::MUSIC_NOTES, Kind::Audio.color(), &name, &sub);
    let s = p.seq();
    let owners: Vec<Owner> = all.iter().map(|c| Owner::Clip(*c)).collect();
    scroll(ui, ("clip", c.id), |ui| {
        tools(app, ui, s, c, all);
        styles(app, ui, s, owners[0], &owners, presets::VOICES);
        chain(app, ui, s, owners[0], &owners);
    });
}

/// Volume and fades of a clip.
fn tools(app: &mut App, ui: &mut Ui, s: &Sequence, c: &Clip, all: &[ClipId]) {
    let at = desk::clock(s, Owner::Clip(c.id), app.playhead);
    let mut list: Vec<(&'static str, Box<dyn Fn(&mut Clip, Time)>)> = vec![];
    let mut seek = None;
    widgets::section(
        ui,
        "audio tools",
        icon::SPEAKER_HIGH,
        t("audio.clip.volume"),
        true,
        |_| (),
        |ui| {
            let mut row = |ui: &mut Ui,
                           label,
                           spec: Spec,
                           a: &Animated<f32>,
                           get: fn(&mut ClipAudio) -> &mut Animated<f32>| {
                let o = param::row(ui, &spec, a, 0, at, true);
                if let Some(e) = o.edit {
                    list.push((label, Box::new(move |c, t| e.apply(get(&mut c.audio), t))));
                }
                seek = seek.or(o.seek);
            };
            row(
                ui,
                "undo.volume",
                Spec::new(t("prop.volume"), -60.0, 12.0, 0.0).unit("dB").decimals(1),
                &c.audio.volume_db,
                |a| &mut a.volume_db,
            );
            row(ui, "undo.pan", Spec::new(t("prop.pan"), -1.0, 1.0, 0.0).percent(), &c.audio.pan, |a| {
                &mut a.pan
            });
            let len = c.duration.secs() as f32;
            let spec =
                |n| Spec::new(t(n), 0.0, len.clamp(0.1, 10.0), 0.0).unit("s").decimals(2).hard(0.0, len);
            let (mut a, mut b) = (c.audio.fade_in.secs() as f32, c.audio.fade_out.secs() as f32);
            if param::slider(ui, &spec("audio.fade_in"), &mut a) {
                list.push((
                    "undo.fade",
                    Box::new(move |c, _| {
                        c.audio.fade_in =
                            Time::from_secs(a as f64).min(c.duration - c.audio.fade_out).max(Time::ZERO)
                    }),
                ));
            }
            if param::slider(ui, &spec("audio.fade_out"), &mut b) {
                list.push((
                    "undo.fade",
                    Box::new(move |c, _| {
                        c.audio.fade_out =
                            Time::from_secs(b as f64).min(c.duration - c.audio.fade_in).max(Time::ZERO)
                    }),
                ));
            }
            ui.add_space(4.0);
            let busy = app.audio.assist.busy_with_clips();
            let text = format!(
                "{}  {}",
                icon::WAVEFORM,
                t(if busy { "audio.normalize.working" } else { "audio.normalize" })
            );
            let b = egui::Button::new(RichText::new(text).font(theme::medium(13.0)))
                .fill(theme::RAISED)
                .min_size(vec2(ui.available_width(), 32.0));
            if ui.add_enabled(!busy, b).on_hover_text(t("audio.normalize.tip")).clicked() {
                super::assist::normalize(app, &ui.ctx().clone(), all.to_vec());
            }
        },
    );
    let now = app.playhead;
    for (label, f) in list {
        app.edit_merged(label, label, |p| {
            for id in all {
                if let Some(c) = p.seq_mut().clip_mut(*id) {
                    let t = c.local(now).clamp(Time::ZERO, c.duration);
                    f(c, t);
                }
            }
        });
    }
    if let Some(x) = seek {
        app.pause();
        app.seek(c.start + x);
    }
}

/// Sounds ready to use.
fn styles(app: &mut App, ui: &mut Ui, s: &Sequence, o: Owner, all: &[Owner], list: &'static [Preset]) {
    let Some(now) = desk::effects(s, o) else { return };
    let mut a = Asked::default();
    widgets::section(
        ui,
        "audio styles",
        icon::SPARKLE,
        t("audio.styles"),
        true,
        |_| (),
        |ui| {
            let n = 3;
            let w = ((ui.available_width() - 6.0 * (n - 1) as f32) / n as f32).floor();
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for row in list.chunks(n) {
                ui.horizontal(|ui| {
                    for p in row {
                        let on = p.is(now);
                        let name = t(&format!("audio.preset.{}", p.id));
                        if tile(ui, vec2(w, 62.0), p.icon, name, on)
                            .on_hover_text(t(&format!("audio.preset.{}.hint", p.id)))
                            .clicked()
                        {
                            a.add(
                                "audio.undo.style",
                                "",
                                move |v, _| if on { presets::clear(v) } else { p.put(v) },
                            );
                        }
                    }
                });
            }
            if now.iter().any(|e| !desk::is_duck(e)) {
                let b = egui::Button::new(
                    RichText::new(format!("{}  {}", icon::PROHIBIT, t("audio.styles.none")))
                        .font(theme::medium(12.5))
                        .color(theme::TEXT_DIM),
                )
                .fill(Color32::TRANSPARENT)
                .min_size(vec2(ui.available_width(), 28.0));
                if ui.add(b).on_hover_text(t("audio.styles.none.tip")).clicked() {
                    a.add("audio.undo.style", "", |v, _| presets::clear(v));
                }
            }
        },
    );
    let touched = !a.list.is_empty();
    apply(app, s, o, all, a);
    if touched {
        app.editor.commit();
    }
}
fn tile(ui: &mut Ui, size: egui::Vec2, ic: &str, name: &str, on: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
    let c = if on {
        theme::ACCENT
    } else if resp.hovered() {
        Color32::WHITE
    } else {
        theme::TEXT
    };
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
    p.text(pos2(r.center().x, r.top() + 21.0), Align2::CENTER_CENTER, ic, theme::regular(22.0), c);
    let mut j = egui::text::LayoutJob::simple(name.to_owned(), theme::medium(11.5), c, r.width() - 6.0);
    j.halign = egui::Align::Center;
    j.wrap.max_rows = 1;
    let g = p.layout_job(j);
    p.galley(pos2(r.center().x, r.bottom() - 15.0 - g.size().y * 0.5), g, c);
    if on {
        p.rect_stroke(r, 9.0, Stroke::new(1.5, theme::ACCENT), StrokeKind::Inside);
    } else {
        widgets::focus_ring(ui, &resp, r, 9.0);
    }
    resp
}

/// Applies what was asked to all the owners.
fn apply(app: &mut App, s: &Sequence, o: Owner, all: &[Owner], a: Asked) {
    let now = app.playhead;
    for (label, key, f) in a.list {
        app.edit_merged(label, &key, |p| {
            for o in all {
                let t = desk::clock(p.seq(), *o, now);
                if let Some(v) = desk::effects_mut(p.seq_mut(), *o) {
                    f(v, t);
                }
            }
        });
    }
    if let Some(t) = a.seek {
        let to = desk::to_sequence(s, o, t);
        app.pause();
        app.seek(to);
    }
}

/// The parameters that matter most. The others are folded.
fn main_params(kind: &str) -> &'static [&'static str] {
    match kind {
        "compressor" => &["threshold", "ratio", "makeup"],
        "gate" => &["threshold", "range"],
        "limiter" => &["gain", "ceiling"],
        "reverb" => &["mix", "size"],
        "delay" => &["mix", "time", "feedback"],
        "pitch" => &["semitones"],
        _ => &[],
    }
}

/// The effects, in the order they are applied.
fn chain(app: &mut App, ui: &mut Ui, s: &Sequence, o: Owner, all: &[Owner]) {
    let Some(list) = desk::effects(s, o) else { return };
    let mut a = Asked::default();
    let title = if list.is_empty() {
        t("audio.chain").to_owned()
    } else {
        format!("{}  ({})", t("audio.chain"), list.len())
    };
    widgets::section(
        ui,
        "audio chain",
        icon::MAGIC_WAND,
        &title,
        true,
        |_| (),
        |ui| {
            if list.is_empty() {
                ui.add(
                    egui::Label::new(
                        RichText::new(t("audio.chain.empty")).size(12.5).color(theme::TEXT_FAINT),
                    )
                    .wrap(),
                );
                ui.add_space(2.0);
            }
            for (i, e) in list.iter().enumerate() {
                card(app, ui, &mut a, s, o, e, (i, list.len()));
                ui.add_space(2.0);
            }
            let b = ui.add(
                egui::Button::new(
                    RichText::new(format!("{}  {}", icon::PLUS, t("effects.add"))).font(theme::medium(13.0)),
                )
                .fill(theme::RAISED)
                .min_size(vec2(ui.available_width(), 32.0)),
            );
            widgets::popup(&b, |ui| {
                for d in effects::audio_effects() {
                    if effect_entry(ui, d.id) {
                        let id = d.id;
                        a.add("undo.add_effect", "", move |v, _| v.extend(Effect::new(id)));
                        ui.close();
                    }
                }
            });
        },
    );
    let grown = a.list.iter().any(|x| x.0 == "undo.add_effect");
    apply(app, s, o, all, a);
    if grown {
        app.editor.commit();
        app.audio.open = desk::effects(app.editor.project().seq(), o).and_then(|v| v.last()).map(|e| e.id);
    }
}
fn effect_entry(ui: &mut Ui, id: &str) -> bool {
    widgets::menu_item(ui, effect_icon(id), effect_name(id), "")
        .on_hover_text(t(&format!("audio.fx.{id}.hint")))
        .clicked()
}
/// List of effects to add to a strip.
pub fn add_menu(app: &mut App, ui: &mut Ui, o: Owner) {
    for d in effects::audio_effects() {
        if effect_entry(ui, d.id)
            && let Some(e) = Effect::new(d.id)
        {
            let id = e.id;
            app.edit("undo.add_effect", |p| {
                if let Some(v) = desk::effects_mut(p.seq_mut(), o) {
                    v.push(e);
                }
            });
            if let Owner::Channel(c) = o {
                app.audio.choose(c);
            }
            app.audio.open = Some(id);
            ui.close();
        }
    }
}

fn card(
    app: &mut App,
    ui: &mut Ui,
    a: &mut Asked,
    s: &Sequence,
    o: Owner,
    e: &Effect,
    (i, n): (usize, usize),
) {
    let key = egui::Id::unique(("audio effect open", e.id));
    let wanted = app.audio.open == Some(e.id);
    if wanted {
        app.audio.open = None;
        ui.data_mut(|d| d.insert_temp(key, true));
    }
    let mut open = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(n == 1);
    let at = desk::clock(s, o, app.playhead);
    let duck = desk::is_duck(e);
    let name = if duck { t("audio.fx.duck") } else { effect_name(&e.kind) };
    let out = egui::Frame::new()
        .fill(theme::mix(theme::PANEL, theme::SUNKEN, 0.6))
        .corner_radius(8)
        .inner_margin(egui::Margin { left: 9, right: 9, top: 2, bottom: if open { 9 } else { 2 } })
        .show(ui, |ui| {
            ui.push_id(e.id, |ui| {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                resp.widget_info(|| WidgetInfo::selected(Role::DisclosureTriangle, true, open, name));
                if resp.clicked() {
                    open = !open;
                    ui.data_mut(|d| d.insert_temp(key, open));
                }
                let c = if e.enabled { theme::TEXT } else { theme::TEXT_FAINT };
                ui.painter().text(
                    r.left_center() + vec2(5.0, 0.0),
                    Align2::CENTER_CENTER,
                    if open { icon::CARET_DOWN } else { icon::CARET_RIGHT },
                    theme::regular(10.0),
                    theme::TEXT_FAINT,
                );
                ui.painter().text(
                    r.left_center() + vec2(23.0, 0.0),
                    Align2::CENTER_CENTER,
                    if duck { icon::CHATS_CIRCLE } else { effect_icon(&e.kind) },
                    theme::regular(15.0),
                    c,
                );
                let g = widgets::elide(ui, name, theme::medium(13.0), c, r.width() - 90.0);
                ui.painter().galley(pos2(r.left() + 37.0, r.center().y - g.size().y * 0.5), g, c);
                let mut side = ui.new_child(
                    UiBuilder::new().max_rect(r).layout(egui::Layout::right_to_left(egui::Align::Center)),
                );
                side.spacing_mut().item_spacing.x = 1.0;
                options(&mut side, a, e, i, n);
                if widgets::icon_toggle(
                    &mut side,
                    icon::POWER,
                    t(if e.enabled { "effects.off" } else { "effects.on" }),
                    e.enabled,
                    22.0,
                )
                .clicked()
                {
                    let on = !e.enabled;
                    a.one(e, "on", move |x, _| x.enabled = on);
                }
                if open {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    body(app, ui, a, s, e, at);
                }
            })
        });
    if wanted {
        out.response.scroll_to_me(None);
    }
}
fn options(ui: &mut Ui, a: &mut Asked, e: &Effect, i: usize, n: usize) {
    let m = widgets::small_icon(ui, icon::DOTS_THREE_VERTICAL, t("effects.options"));
    let id = e.id;
    widgets::popup(&m, |ui| {
        for (show, d, ic, k) in
            [(i > 0, -1isize, icon::ARROW_UP, "effects.up"), (i + 1 < n, 1, icon::ARROW_DOWN, "effects.down")]
        {
            if show && widgets::menu_item(ui, ic, t(k), "").clicked() {
                a.add("undo.effect", "", move |v, _| {
                    if let Some(i) = v.iter().position(|x| x.id == id)
                        && let Some(j) = i.checked_add_signed(d).filter(|j| *j < v.len())
                    {
                        v.swap(i, j);
                    }
                });
                ui.close();
            }
        }
        if widgets::menu_item(ui, icon::ARROW_COUNTER_CLOCKWISE, t("inspector.reset"), "").clicked() {
            // The track it listens to is not a setting of the sound.
            a.one(e, "reset", |x, _| {
                if let Some(n) = Effect::new(&x.kind) {
                    let k = x.params.get("sidechain").cloned();
                    x.params = n.params;
                    if let Some(k) = k {
                        x.set("sidechain", k);
                    }
                }
            });
            ui.close();
        }
        if widgets::menu_danger(ui, icon::TRASH, t("effects.remove"), "").clicked() {
            let kind = e.kind.clone();
            a.add("undo.effect", "", move |v, _| {
                if let Some(i) =
                    v.iter().position(|x| x.id == id).or_else(|| v.iter().position(|x| x.kind == kind))
                {
                    v.remove(i);
                }
            });
            ui.close();
        }
    });
}

fn body(app: &App, ui: &mut Ui, a: &mut Asked, s: &Sequence, e: &Effect, at: Time) {
    let Some(def) = e.def() else { return };
    ui.add(
        egui::Label::new(
            RichText::new(t(&if desk::is_duck(e) {
                "audio.fx.duck.hint".to_owned()
            } else {
                format!("audio.fx.{}.hint", e.kind)
            }))
            .size(12.0)
            .color(theme::TEXT_FAINT),
        )
        .wrap(),
    );
    let reduction = app.audio.meters.reduction.get(&e.id).copied().unwrap_or(0.0);
    let changes = match e.kind.as_str() {
        "eq" => plots::eq(ui, e, at, s.settings.sample_rate.max(8_000)),
        "compressor" => plots::compressor(ui, e, at, reduction),
        "gate" | "limiter" => {
            plots::lowering(ui, reduction);
            vec![]
        }
        _ => vec![],
    };
    for (id, value) in changes {
        if let Some(p) = def.params.iter().find(|p| p.id == id) {
            let d = p.default_value();
            // One step for both directions of a point.
            a.one(e, "plot", move |x, t| {
                if let ParamValue::Float(f) = x.params.entry(id.into()).or_insert_with(|| d.clone()) {
                    f.set_at(t, value);
                }
            });
        }
    }
    let main = main_params(&e.kind);
    for id in main {
        if let Some(p) = def.params.iter().find(|p| p.id == *id) {
            row(ui, a, s, e, p, at);
        }
    }
    let rest: Vec<_> = def.params.iter().filter(|p| !main.contains(&p.id)).collect();
    if rest.is_empty() {
        return;
    }
    let key = egui::Id::unique(("audio fine", e.id));
    let mut open = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::DisclosureTriangle, true, open, t("audio.fine")));
    ui.painter().text(
        r.left_center() + vec2(2.0, 0.0),
        Align2::LEFT_CENTER,
        format!("{}  {}", if open { icon::CARET_DOWN } else { icon::CARET_RIGHT }, t("audio.fine")),
        theme::medium(12.0),
        if resp.hovered() { theme::TEXT } else { theme::TEXT_DIM },
    );
    if resp.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(key, open));
    }
    if open {
        for p in rest {
            row(ui, a, s, e, p, at);
        }
    }
}
fn row(ui: &mut Ui, a: &mut Asked, s: &Sequence, e: &Effect, p: &ParamDef, at: Time) {
    let name = param_name(&e.kind, p.id);
    match (&p.kind, e.params.get(p.id).cloned().unwrap_or_else(|| p.default_value())) {
        (ParamKind::Float { .. }, ParamValue::Float(v)) => {
            let Some(mut spec) = Spec::of_effect(name, &p.kind) else { return };
            // A quality factor is not a percentage.
            if p.id.ends_with("_q") {
                spec = Spec { show: 1.0, unit: "", decimals: 1, ..spec };
            }
            let RowOut { edit, seek } = param::row(ui, &spec, &v, 0, at, true);
            if let Some(x) = edit {
                a.anim(e, p, x);
            }
            a.seek = a.seek.or(seek);
        }
        (ParamKind::Bool { .. }, ParamValue::Bool(b)) => {
            if widgets::switch(ui, name, b).clicked() {
                let id = p.id;
                a.one(e, id, move |x, _| x.set(id, ParamValue::Bool(!b)));
            }
        }
        (ParamKind::Track, ParamValue::Track(k)) => {
            let names: Vec<&str> = std::iter::once(t("effects.no_track"))
                .chain(s.audio.iter().map(|t| t.name.as_str()))
                .collect();
            let now = k.and_then(|k| s.audio.iter().position(|t| t.id == k)).map_or(0, |i| i + 1);
            if let Some(i) = widgets::field(ui, name, |ui| widgets::combo(ui, p.id, now, &names)) {
                let (id, v) = (p.id, i.checked_sub(1).map(|i| s.audio[i].id));
                a.one(e, id, move |x, _| x.set(id, ParamValue::Track(v)));
            }
        }
        _ => {}
    }
}

/// Where a track goes and its copies to groups.
pub fn routing(app: &mut App, ui: &mut Ui, id: TrackId) {
    let p = app.editor.snapshot();
    let s = p.seq();
    let Some(tr) = s.audio.iter().find(|t| t.id == id) else { return };
    ui.spacing_mut().item_spacing.y = 4.0;
    // Menus stretch the text to both sides, which reads badly.
    let text = |ui: &mut Ui, k: &str| {
        ui.vertical(|ui| {
            ui.add(egui::Label::new(RichText::new(t(k)).size(12.0).color(theme::TEXT_FAINT)).wrap())
        });
    };
    if s.buses.is_empty() {
        text(ui, "audio.routing.none");
        if ui.button(format!("{}  {}", icon::PLUS, t("audio.routing.create"))).clicked() {
            let b = super::strips::add_group(app);
            app.edit("audio.undo.group", |p| {
                if let Some(x) = p.seq_mut().track_mut(id) {
                    x.mix.output = Some(b);
                }
            });
        }
        return;
    }
    let names: Vec<&str> =
        std::iter::once(t("audio.master")).chain(s.buses.iter().map(|b| b.name.as_str())).collect();
    let now = tr.mix.output.and_then(|o| s.buses.iter().position(|b| b.id == o)).map_or(0, |i| i + 1);
    if let Some(i) =
        widgets::field(ui, t("audio.routing.to"), |ui| widgets::combo(ui, ("output", id), now, &names))
    {
        let b = i.checked_sub(1).map(|i| s.buses[i].id);
        app.edit("audio.undo.route", |p| {
            if let Some(x) = p.seq_mut().track_mut(id) {
                x.mix.output = b;
            }
        });
    }
    ui.add_space(4.0);
    text(ui, "audio.routing.sends");
    for b in &s.buses {
        let bus = b.id;
        let send = tr.mix.sends.iter().find(|x| x.bus == bus);
        ui.push_id(bus, |ui| {
            if widgets::switch(ui, &b.name, send.is_some()).clicked() {
                let on = send.is_some();
                app.edit("audio.undo.route", |p| {
                    if let Some(x) = p.seq_mut().track_mut(id) {
                        if on {
                            x.mix.sends.retain(|x| x.bus != bus);
                        } else {
                            x.mix.sends.push(Send { bus, level_db: (-12.0).into() });
                        }
                    }
                });
            }
            let Some(send) = send else { return };
            let at = app.playhead;
            let o = param::row(
                ui,
                &Spec::new(t("audio.routing.amount"), -60.0, 12.0, -12.0).unit("dB").decimals(1),
                &send.level_db,
                0,
                at,
                true,
            );
            if let Some(e) = o.edit {
                app.edit_merged("audio.undo.route", &format!("send {id:?} {bus:?}"), |p| {
                    if let Some(x) =
                        p.seq_mut().track_mut(id).and_then(|t| t.mix.sends.iter_mut().find(|x| x.bus == bus))
                    {
                        e.apply(&mut x.level_db, at);
                    }
                });
            }
            if let Some(x) = o.seek {
                app.pause();
                app.seek(x);
            }
        });
    }
}
