//! The mixer: one strip for each track and group, and the final mix on the right.
use super::{
    desk::{self, Channel, Knob, Owner, SILENCE, TOP, Take},
    fader,
};
use crate::{
    app::App,
    i18n::{self, t, tf},
    library,
    theme::{self, icon},
    widgets,
};
use egui::{
    Align2, Color32, Rect, RichText, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo,
    pos2, vec2,
};
use ve_core::*;

const GAP: f32 = 6.0;

/// Colour of a strip. Tracks take one by their place.
pub fn color(s: &Sequence, c: Channel) -> Color32 {
    const TRACKS: [[u8; 3]; 7] = [
        [0x4F, 0xB0, 0x83],
        [0x58, 0xA6, 0xD6],
        [0xD9, 0xA6, 0x4A],
        [0xB2, 0x7F, 0xE0],
        [0xDD, 0x72, 0x9B],
        [0x6F, 0xC2, 0xC2],
        [0x9D, 0xB8, 0x52],
    ];
    match c {
        Channel::Track(id) => {
            let [r, g, b] = TRACKS[s.audio.iter().position(|t| t.id == id).unwrap_or(0) % TRACKS.len()];
            Color32::from_rgb(r, g, b)
        }
        Channel::Bus(_) => Color32::from_rgb(0x8A, 0x97, 0xE6),
        Channel::Master => theme::ACCENT,
    }
}
/// Icon of a kind of strip.
pub fn symbol(c: Channel) -> &'static str {
    match c {
        Channel::Track(_) => icon::WAVEFORM,
        Channel::Bus(_) => icon::STACK,
        Channel::Master => icon::SPEAKER_HIGH,
    }
}

/// Draws the mixer.
pub fn show(app: &mut App, ui: &mut Ui) {
    let full = ui.available_rect_before_wrap();
    let bar = Rect::from_min_size(full.min + vec2(14.0, 0.0), vec2(full.width() - 24.0, 42.0));
    ui.scope_builder(
        UiBuilder::new().max_rect(bar).layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| header(app, ui),
    );
    let p = app.editor.snapshot();
    let s = p.seq();
    let body = Rect::from_min_max(pos2(full.left() + 10.0, bar.bottom()), full.max - vec2(10.0, 10.0));
    let list: Vec<Channel> = s
        .audio
        .iter()
        .map(|t| Channel::Track(t.id))
        .chain(s.buses.iter().map(|b| Channel::Bus(b.id)))
        .collect();
    let n = list.len().max(1) as f32;
    // All the same width, as wide as they fit.
    let w = ((body.width() - 14.0) / (n + 1.0) - GAP).clamp(104.0, 158.0).floor();
    let master = Rect::from_min_max(pos2(body.right() - w, body.top()), body.max);
    let area = Rect::from_min_max(body.min, pos2(master.left() - 14.0, body.bottom()));
    ui.painter().vline(master.left() - 7.0, body.y_range().shrink(6.0), Stroke::new(1.0, theme::BORDER));
    // Every strip has the same rows of effects, so that the faders are level.
    let fit = ((body.height() - if s.buses.is_empty() { 328.0 } else { 352.0 }) / 21.0)
        .floor()
        .clamp(0.0, 5.0) as usize;
    let used = list
        .iter()
        .chain([&Channel::Master])
        .filter_map(|c| desk::effects(s, Owner::Channel(*c)))
        .map(Vec::len)
        .max()
        .unwrap_or(0);
    let rows = fit.min(used + 1);
    strip(app, ui, s, Channel::Master, master, rows);
    let reveal = app.audio.reveal.take();
    ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
        ui.style_mut().always_scroll_the_only_direction = true;
        ScrollArea::horizontal().id_salt("strips").auto_shrink(false).show(ui, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(n * (w + GAP) - GAP, area.height()), Sense::hover());
            for (i, c) in list.iter().enumerate() {
                let r = Rect::from_min_size(r.min + vec2(i as f32 * (w + GAP), 0.0), vec2(w, r.height()));
                if reveal == Some(*c) {
                    ui.scroll_to_rect(r, None);
                }
                if ui.is_rect_visible(r) {
                    strip(app, ui, s, *c, r, rows);
                }
            }
        });
    });
}

fn header(app: &mut App, ui: &mut Ui) {
    ui.label(RichText::new(t("audio.mixer")).font(theme::semibold(15.0)));
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let flat = |ui: &mut Ui, s: &str| {
            ui.add(
                egui::Button::new(RichText::new(s).font(theme::medium(12.5)).color(theme::TEXT_DIM))
                    .fill(Color32::TRANSPARENT),
            )
        };
        if flat(ui, &format!("{}  {}", icon::PLUS, t("audio.add_group")))
            .on_hover_text(t("audio.add_group.tip"))
            .clicked()
        {
            add_group(app);
        }
        if flat(ui, &format!("{}  {}", icon::PLUS, t("audio.add_track")))
            .on_hover_text(t("audio.add_track.tip"))
            .clicked()
        {
            let id = app.edit("undo.track", |p| p.seq_mut().add_track(TrackKind::Audio));
            app.audio.choose(Channel::Track(id));
        }
        let on = app.audio.armed;
        let (c, fill) = if on {
            (theme::DANGER, theme::mix(theme::PANEL, theme::DANGER, 0.18))
        } else {
            (theme::TEXT_DIM, Color32::TRANSPARENT)
        };
        let text = format!("{}  {}", icon::RECORD, t(if on { "audio.record.on" } else { "audio.record" }));
        if ui
            .add(egui::Button::new(RichText::new(text).font(theme::medium(12.5)).color(c)).fill(fill))
            .on_hover_text(t("audio.record.tip"))
            .clicked()
        {
            app.audio.armed ^= true;
            if app.audio.armed {
                app.toasts.info(t("audio.record.how"));
            }
        }
    });
}
/// New group, selected.
pub fn add_group(app: &mut App) -> BusId {
    let s = app.editor.project().seq();
    let name = (1..)
        .map(|i| tf("audio.group.name", &[("n", &i.to_string())]))
        .find(|n| s.buses.iter().all(|b| b.name != *n))
        .unwrap_or_default();
    let id = app.edit("audio.undo.group", |p| p.seq_mut().add_bus(name));
    app.audio.choose(Channel::Bus(id));
    id
}

/// Moves a knob: a new value, a point of its animation, or the whole movement while it plays.
fn turn(app: &mut App, c: Channel, k: Knob, m: fader::Moved, a: &Animated<f32>) {
    let key = format!("turn {c:?} {k:?}");
    let now = app.playhead;
    let mine = app.audio.take.filter(|x| x.channel == c && x.knob == k);
    if m.held && app.engine.is_playing() && (app.audio.armed || a.is_animated()) {
        let v = m.value.unwrap_or_else(|| a.at(now));
        let done = app.edit_merged("audio.undo.record", &key, |p| {
            let a = desk::knob_mut(p.seq_mut(), c, k)?;
            let mut take = match mine {
                Some(x) if x.follows(now) => x,
                other => {
                    if let Some(x) = other {
                        x.finish(a);
                    }
                    Take::begin(a, c, k, now)
                }
            };
            take.put(a, now, v);
            Some(take)
        });
        app.audio.take = done;
        return;
    }
    if let Some(x) = mine {
        app.edit_merged("audio.undo.record", &key, |p| {
            if let Some(a) = desk::knob_mut(p.seq_mut(), c, k) {
                x.finish(a);
            }
        });
        app.audio.take = None;
        return;
    }
    if let Some(v) = m.value
        && v != a.at(now)
    {
        app.edit_merged(if k == Knob::Volume { "undo.volume" } else { "undo.pan" }, &key, |p| {
            if let Some(a) = desk::knob_mut(p.seq_mut(), c, k) {
                a.set_at(now, v);
            }
        });
    }
}

fn child(ui: &mut Ui, r: Rect, f: impl FnOnce(&mut Ui)) {
    ui.scope_builder(
        UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center)),
        f,
    );
}

fn strip(app: &mut App, ui: &mut Ui, s: &Sequence, c: Channel, r: Rect, rows: usize) {
    ui.push_id(c, |ui| {
        let Some(name) = desk::name(s, c).map(str::to_owned) else { return };
        let Some(vol) = desk::volume(s, c).cloned() else { return };
        let now = app.playhead;
        let on = app.audio.channel == c && !app.audio.clip;
        let back = ui.interact(r, ui.scope_id().with("strip"), Sense::click());
        back.widget_info(|| WidgetInfo::selected(Role::Group, true, on, &name));
        if back.clicked() {
            app.audio.choose(c);
        }
        let (muted, solo) = match c {
            Channel::Track(id) => {
                s.audio.iter().find(|t| t.id == id).map_or((false, false), |t| (t.muted, t.solo))
            }
            Channel::Bus(id) => s.bus(id).map_or((false, false), |b| (b.muted, b.solo)),
            Channel::Master => (false, false),
        };
        let any_solo = s.audio.iter().any(|t| t.solo) || s.buses.iter().any(|b| b.solo);
        let quiet = muted || (any_solo && !solo && matches!(c, Channel::Track(_)));
        let col = color(s, c);
        let p = ui.painter().clone();
        p.rect_filled(
            r,
            10.0,
            theme::mix(
                theme::PANEL,
                theme::RAISED,
                if on {
                    0.85
                } else if back.hovered() {
                    0.6
                } else {
                    0.42
                },
            ),
        );
        p.with_clip_rect(Rect::from_min_size(r.min, vec2(r.width(), 4.0)).intersect(ui.clip_rect()))
            .rect_filled(
                Rect::from_min_size(r.min, vec2(r.width(), 24.0)),
                10.0,
                if quiet { theme::mix(theme::PANEL, col, 0.35) } else { col },
            );
        let inner = r.shrink2(vec2(7.0, 0.0));
        let mut top = r.top() + 8.0;

        // Name.
        let n = Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), 22.0));
        title(app, ui, c, &name, n, quiet);
        top = n.bottom() + 4.0;

        // Effects.
        let groups = !s.buses.is_empty();
        let fx = desk::effects(s, Owner::Channel(c)).cloned().unwrap_or_default();
        let hidden = if fx.len() > rows { fx.len() + 1 - rows.max(1) } else { 0 };
        for i in 0..rows {
            let b = Rect::from_min_size(pos2(inner.left(), top + i as f32 * 21.0), vec2(inner.width(), 19.0));
            if hidden > 0 && i + 1 == rows {
                more(app, ui, c, b, &tf("audio.fx.more", &[("n", &hidden.to_string())]));
            } else if let Some(e) = fx.get(i) {
                slot(app, ui, c, e, b);
            } else if i == fx.len() {
                more(app, ui, c, b, &format!("{}  {}", icon::PLUS, t("audio.fx.add")));
            }
        }
        top += rows as f32 * 21.0 + 5.0;

        // Left and right.
        if let Some(m) = desk::mix(s, c) {
            let b = Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), 30.0));
            let out = fader::pan(
                ui,
                b,
                ui.scope_id().with("pan"),
                m.pan.at(now),
                &format!("{}: {name}", t("prop.pan")),
                t("audio.pan.tip"),
            );
            turn(app, c, Knob::Pan, out, &m.pan);
        } else {
            p.text(
                pos2(inner.center().x, top + 15.0),
                Align2::CENTER_CENTER,
                t("audio.master.sub"),
                theme::regular(11.0),
                theme::TEXT_FAINT,
            );
        }
        top += 32.0;

        // From the bottom: groups, buttons and the number.
        let mut bottom = r.bottom() - 7.0;
        if groups {
            let b = Rect::from_min_max(pos2(inner.left(), bottom - 22.0), pos2(inner.right(), bottom));
            if let Channel::Track(id) = c {
                route(app, ui, s, id, b);
            }
            bottom = b.top() - 3.0;
        }
        let b = Rect::from_min_max(pos2(inner.left(), bottom - 26.0), pos2(inner.right(), bottom));
        buttons(app, ui, s, c, b, muted, solo, &vol);
        bottom = b.top() - 4.0;
        let b =
            Rect::from_min_max(pos2(inner.left() + 4.0, bottom - 23.0), pos2(inner.right() - 4.0, bottom));
        let label = format!("{}: {name}", t("prop.volume"));
        number(app, ui, c, b, &vol, &label);
        bottom = b.top() - 2.0;

        // Fader and meter.
        let zone = Rect::from_min_max(pos2(inner.left(), top), pos2(inner.right(), bottom));
        if zone.height() < 50.0 {
            return;
        }
        let x = zone.center().x;
        let scale = Rect::from_min_max(zone.min, pos2(zone.left() + 15.0, zone.bottom()));
        let bars = Rect::from_min_max(
            pos2(zone.right() - 20.0, zone.top()),
            pos2(zone.right() - 2.0, zone.bottom()),
        );
        fader::marks(&p, scale, bars.left() - 3.0);
        let levels = app.audio.levels.get(&c).copied().unwrap_or_default();
        fader::meter(&p, bars, &levels, quiet);
        light(app, ui, c, bars, &levels);
        let out = fader::fader(
            ui,
            Rect::from_min_max(pos2(x - 21.0, zone.top()), pos2(x + 17.0, zone.bottom())),
            ui.scope_id().with("fader"),
            vol.at(now),
            &label,
            t("audio.fader.tip"),
        );
        turn(app, c, Knob::Volume, out, &vol);
        if on {
            p.rect_stroke(r, 10.0, Stroke::new(1.5, theme::ACCENT), StrokeKind::Inside);
        }
        menu(app, &back, c, &name);
    });
}

fn title(app: &mut App, ui: &mut Ui, c: Channel, name: &str, r: Rect, quiet: bool) {
    if let Some((_, mut text)) = app.audio.renaming.clone().filter(|x| x.0 == c) {
        let e = ui.put(
            r,
            egui::TextEdit::singleline(&mut text)
                .margin(egui::Margin::symmetric(4, 2))
                .font(theme::medium(12.5)),
        );
        if e.lost_focus() {
            app.audio.renaming = None;
            let text = text.trim().to_owned();
            if !text.is_empty() && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                rename(app, c, text);
            }
        } else {
            e.request_focus();
            app.audio.renaming = Some((c, text));
        }
        return;
    }
    let resp = ui.interact(r, ui.scope_id().with("name"), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let g = widgets::elide(
        ui,
        name,
        theme::semibold(13.0),
        if quiet { theme::TEXT_FAINT } else { theme::TEXT },
        r.width() - 4.0,
    );
    ui.painter().galley(
        pos2(r.center().x - g.size().x * 0.5, r.center().y - g.size().y * 0.5),
        g,
        theme::TEXT,
    );
    if resp.clicked() {
        app.audio.choose(c);
    }
    menu(app, &resp, c, name);
    if c != Channel::Master {
        if resp.double_clicked() {
            app.audio.renaming = Some((c, name.to_owned()));
        }
        resp.on_hover_text(format!("{name}\n{}", t("audio.rename.tip")));
    }
}
/// Changes the name of a track or a group.
pub fn rename(app: &mut App, c: Channel, name: String) {
    app.edit("undo.rename", |p| match c {
        Channel::Track(id) => {
            if let Some(x) = p.seq_mut().track_mut(id) {
                x.name = name;
            }
        }
        Channel::Bus(id) => {
            if let Some(x) = p.seq_mut().bus_mut(id) {
                x.name = name;
            }
        }
        Channel::Master => {}
    });
}

fn slot(app: &mut App, ui: &mut Ui, c: Channel, e: &Effect, r: Rect) {
    let dot = Rect::from_min_size(r.min, vec2(20.0, r.height()));
    let body = ui.interact(r.with_min_x(dot.right()), ui.scope_id().with(("slot", e.id)), Sense::click());
    let led = ui.interact(dot, ui.scope_id().with(("led", e.id)), Sense::click());
    let name = if desk::is_duck(e) { t("audio.fx.duck") } else { library::effect_name(&e.kind) };
    body.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    led.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, e.enabled, name));
    let p = ui.painter();
    p.rect_filled(
        r,
        5.0,
        if body.hovered() || led.hovered() {
            theme::RAISED_2
        } else {
            theme::mix(theme::PANEL, theme::RAISED_2, 0.7)
        },
    );
    p.circle(
        dot.center(),
        if led.hovered() { 4.5 } else { 3.5 },
        if e.enabled { theme::ACCENT } else { Color32::TRANSPARENT },
        Stroke::new(1.3, if e.enabled { theme::ACCENT } else { theme::TEXT_FAINT }),
    );
    let g = widgets::elide(
        ui,
        name,
        theme::regular(11.5),
        if e.enabled { theme::TEXT } else { theme::TEXT_FAINT },
        r.width() - 24.0,
    );
    p.galley(pos2(dot.right(), r.center().y - g.size().y * 0.5), g, theme::TEXT);
    if led.on_hover_text(t(if e.enabled { "effects.off" } else { "effects.on" })).clicked() {
        let (id, now) = (e.id, !e.enabled);
        app.edit("undo.effect", |p| {
            if let Some(x) = desk::effects_mut(p.seq_mut(), Owner::Channel(c))
                .and_then(|v| v.iter_mut().find(|x| x.id == id))
            {
                x.enabled = now;
            }
        });
    }
    if body.on_hover_text(t("audio.fx.open")).clicked() {
        app.audio.choose(c);
        app.audio.open = Some(e.id);
    }
}
fn more(app: &mut App, ui: &mut Ui, c: Channel, r: Rect, text: &str) {
    let resp = ui.interact(r, ui.scope_id().with("more"), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
    ui.painter().rect_filled(
        r,
        5.0,
        if resp.hovered() { theme::RAISED_2 } else { theme::mix(theme::PANEL, theme::SUNKEN, 0.35) },
    );
    ui.painter().text(
        r.center(),
        Align2::CENTER_CENTER,
        text,
        theme::regular(11.5),
        if resp.hovered() { theme::TEXT } else { theme::TEXT_FAINT },
    );
    if text.starts_with(icon::PLUS) {
        widgets::popup(&resp, |ui| super::detail::add_menu(app, ui, Owner::Channel(c)));
    } else if resp.clicked() {
        app.audio.choose(c);
    }
}

/// Red light over the meter. It stays on until it is clicked.
fn light(app: &mut App, ui: &mut Ui, c: Channel, r: Rect, l: &fader::Levels) {
    let b = Rect::from_center_size(pos2(r.center().x, r.top() + 2.5), vec2(r.width(), 7.0));
    ui.painter().rect_filled(b, 2.5, if l.clipped { theme::DANGER } else { theme::BG });
    let resp = ui.interact(b.expand(3.0), ui.scope_id().with("light"), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, l.clipped, t("audio.clip.light")));
    if resp.clicked()
        && let Some(x) = app.audio.levels.get_mut(&c)
    {
        x.clipped = false;
    }
    resp.on_hover_text(t(if l.clipped { "audio.clip.on" } else { "audio.clip.off" }));
}

#[allow(clippy::too_many_arguments)]
fn buttons(
    app: &mut App,
    ui: &mut Ui,
    s: &Sequence,
    c: Channel,
    r: Rect,
    muted: bool,
    solo: bool,
    vol: &Animated<f32>,
) {
    let w = if c == Channel::Master { 26.0 } else { 84.0 };
    let extra = if vol.is_animated() { 26.0 } else { 0.0 };
    child(ui, Rect::from_center_size(r.center(), vec2(w + extra, r.height())), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if c != Channel::Master {
            let track = matches!(c, Channel::Track(_));
            if widgets::icon_toggle(
                ui,
                if muted { icon::SPEAKER_SLASH } else { icon::SPEAKER_HIGH },
                t(match (track, muted) {
                    (true, false) => "track.mute",
                    (true, true) => "track.unmute",
                    (false, false) => "audio.group.mute",
                    (false, true) => "audio.group.unmute",
                }),
                muted,
                26.0,
            )
            .clicked()
            {
                app.edit("undo.track", |p| match c {
                    Channel::Track(id) => {
                        if let Some(x) = p.seq_mut().track_mut(id) {
                            x.muted ^= true;
                        }
                    }
                    Channel::Bus(id) => {
                        if let Some(x) = p.seq_mut().bus_mut(id) {
                            x.muted ^= true;
                        }
                    }
                    Channel::Master => {}
                });
            }
            if widgets::icon_toggle(
                ui,
                icon::HEADPHONES,
                t(if track { "track.solo" } else { "audio.group.solo" }),
                solo,
                26.0,
            )
            .clicked()
            {
                app.edit("undo.track", |p| match c {
                    Channel::Track(id) => {
                        if let Some(x) = p.seq_mut().track_mut(id) {
                            x.solo ^= true;
                        }
                    }
                    Channel::Bus(id) => {
                        if let Some(x) = p.seq_mut().bus_mut(id) {
                            x.solo ^= true;
                        }
                    }
                    Channel::Master => {}
                });
            }
        }
        let out = widgets::param::key_buttons(ui, vol, app.playhead);
        if let Some(e) = out.edit {
            let now = app.playhead;
            app.edit("undo.keys", |p| {
                if let Some(a) = desk::knob_mut(p.seq_mut(), c, Knob::Volume) {
                    e.apply(a, now);
                }
            });
        }
        if let Some(to) = out.seek {
            app.pause();
            app.seek(desk::to_sequence(s, Owner::Channel(c), to));
        }
    });
}

/// Volume that can be typed.
fn number(app: &mut App, ui: &mut Ui, c: Channel, r: Rect, vol: &Animated<f32>, label: &str) {
    let now = app.playhead;
    let mut v = vol.at(now);
    let d = egui::DragValue::new(&mut v)
        .speed(0.1)
        .range(SILENCE..=TOP)
        .max_decimals(1)
        .update_while_editing(false)
        .custom_formatter(|n, _| fader::db_text(n as f32))
        .custom_parser(|x| {
            if x.contains('∞') { Some(SILENCE as f64) } else { i18n::parse_number(&x.replace('−', "-")) }
        });
    let resp = ui
        .scope(|ui| {
            ui.visuals_mut().widgets.inactive.weak_bg_fill = theme::SUNKEN;
            ui.style_mut().drag_value_text_style = egui::TextStyle::Small;
            ui.put(r, d)
        })
        .inner;
    resp.widget_info(|| WidgetInfo::labeled(Role::SpinButton, true, label));
    if resp.changed() {
        turn(app, c, Knob::Volume, fader::Moved { value: Some(v), held: false }, vol);
    }
}

/// Where a track goes, in one line that opens the options.
fn route(app: &mut App, ui: &mut Ui, s: &Sequence, id: TrackId, r: Rect) {
    let Some(tr) = s.audio.iter().find(|t| t.id == id) else { return };
    let resp = ui.interact(r, ui.scope_id().with("route"), Sense::click());
    let to = tr.mix.output.and_then(|b| s.bus(b)).map_or(t("audio.master"), |b| b.name.as_str());
    let text = format!(
        "{} {to}{}",
        icon::ARROW_RIGHT,
        if tr.mix.sends.is_empty() {
            String::new()
        } else {
            format!("  {}{}", icon::COPY_SIMPLE, tr.mix.sends.len())
        }
    );
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, tf("audio.route", &[("to", to)])));
    ui.painter().rect_filled(
        r,
        5.0,
        if resp.hovered() { theme::RAISED_2 } else { theme::mix(theme::PANEL, theme::SUNKEN, 0.35) },
    );
    let g = widgets::elide(ui, &text, theme::regular(11.0), theme::TEXT_DIM, r.width() - 8.0);
    ui.painter().galley(r.center() - g.size() * 0.5, g, theme::TEXT_DIM);
    egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(300.0);
        super::detail::routing(app, ui, id);
    });
    resp.on_hover_text(t("audio.route.tip"));
}

fn menu(app: &mut App, back: &egui::Response, c: Channel, name: &str) {
    if c == Channel::Master {
        return;
    }
    back.context_menu(|ui| {
        if widgets::menu_item(ui, icon::PENCIL_SIMPLE, t("menu.rename"), "").clicked() {
            app.audio.renaming = Some((c, name.to_owned()));
            ui.close();
        }
        ui.separator();
        match c {
            Channel::Track(id) => {
                if widgets::menu_danger(ui, icon::TRASH, t("track.remove"), "").clicked() {
                    if !app
                        .edit("undo.track", |p| p.seq_mut().audio.len() > 1 && p.seq_mut().remove_track(id))
                    {
                        app.toasts.info(t("toast.last_track"));
                    }
                    ui.close();
                }
            }
            Channel::Bus(id) => {
                if widgets::menu_danger(ui, icon::TRASH, t("audio.group.remove"), "").clicked() {
                    app.edit("audio.undo.group", |p| p.seq_mut().remove_bus(id));
                    ui.close();
                }
            }
            Channel::Master => {}
        }
    });
}
