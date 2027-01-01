//! Mixer and sound effects: helpers on the left, the strips in the middle, what is chosen on the right and the sound
//! tracks below.
mod assist;
mod desk;
mod detail;
mod fader;
mod plots;
mod presets;
mod strips;

use crate::{
    app::App,
    i18n::t,
    library::Item,
    panels,
    shortcuts::Command,
    theme::{self, GAP, icon},
    widgets,
};
use desk::{Channel, Take};
use egui::{
    Align2, Color32, Frame, Margin, Panel, Rect, RichText, Role, ScrollArea, Sense, Ui, UiBuilder,
    WidgetInfo, pos2, vec2,
};
use std::collections::HashMap;
use ve_core::*;

/// State of the tab.
#[derive(Default)]
pub struct State {
    /// Strip chosen.
    channel: Channel,
    /// The chosen clip is being shown instead of the strip.
    clip: bool,
    /// Clip that was chosen in the last frame, to notice when it changes.
    seen: Option<ClipId>,
    /// Strip to bring into view.
    reveal: Option<Channel>,
    levels: HashMap<Channel, fader::Levels>,
    meters: ve_engine::MeterSnapshot,
    time: f64,
    playing: bool,
    /// Moving a fader while playing is written down.
    armed: bool,
    take: Option<Take>,
    renaming: Option<(Channel, String)>,
    /// Effect to open and bring into view.
    open: Option<EffectId>,
    assist: assist::State,
}
impl State {
    fn choose(&mut self, c: Channel) {
        self.channel = c;
        self.clip = false;
        self.reveal = Some(c);
    }
}

/// Draws the tab.
pub fn show(app: &mut App, ui: &mut Ui) {
    refresh(app, ui);
    assist::tick(app);
    let full = ui.available_rect_before_wrap();
    let g = GAP as i8;
    let card = |l, r, t, b| {
        Frame::new()
            .outer_margin(Margin { left: l, right: r, top: t, bottom: b })
            .fill(theme::PANEL)
            .corner_radius(10)
    };
    // A window of another size starts again with the sizes that suit it.
    let class = ((full.width() / 260.0) as u32, (full.height() / 160.0) as u32);
    let id = |n: &str| egui::Id::unique((n, class));
    let size = super::remembered(
        app,
        ui,
        id("audio timeline"),
        "audio timeline",
        true,
        (full.height() * 0.3).clamp(178.0, 320.0),
    );
    Panel::bottom(id("audio timeline"))
        .resizable(true)
        .show_separator_line(false)
        .default_size(size)
        .size_range(150.0..=(full.height() - 330.0).max(160.0))
        .frame(card(g, g, g / 2, g))
        .show(ui, |ui| {
            fill(ui);
            panels::timeline::show_audio(app, ui)
        });
    let size = super::remembered(
        app,
        ui,
        id("audio helpers"),
        "audio helpers",
        false,
        (full.width() * 0.19).clamp(262.0, 312.0),
    );
    Panel::left(id("audio helpers"))
        .resizable(true)
        .show_separator_line(false)
        .default_size(size)
        .size_range(250.0..=420.0)
        .frame(card(g, g / 2, 0, g / 2))
        .show(ui, |ui| {
            fill(ui);
            helpers(app, ui)
        });
    let size = super::remembered(
        app,
        ui,
        id("audio detail"),
        "audio detail",
        false,
        (full.width() * 0.235).clamp(312.0, 380.0),
    );
    Panel::right(id("audio detail"))
        .resizable(true)
        .show_separator_line(false)
        .default_size(size)
        .size_range(300.0..=480.0)
        .frame(card(g / 2, g, 0, g / 2))
        .show(ui, |ui| {
            fill(ui);
            detail::show(app, ui)
        });
    egui::CentralPanel::no_frame().frame(card(g / 2, g / 2, 0, g / 2)).show(ui, |ui| {
        if app.editor.project().seq().audio.iter().all(|t| t.clips.is_empty()) {
            empty(app, ui)
        } else {
            strips::show(app, ui)
        }
    });
}
/// A panel takes the size of what it holds: without this it would shrink a little in every frame.
fn fill(ui: &mut Ui) {
    ui.set_min_size(ui.available_size());
}

/// Levels of this frame, and what is chosen after the changes of the project.
fn refresh(app: &mut App, ui: &Ui) {
    let (now, dt) = ui.input(|i| (i.time, i.stable_dt.min(0.1)));
    let p = app.editor.snapshot();
    let s = p.seq();
    let playing = app.engine.is_playing();
    let meters = app.engine.meters();
    let st = &mut app.audio;
    // The time the tab was closed does not count.
    let dt = if now - st.time > 1.0 { 10.0 } else { dt };
    st.time = now;
    if playing && !st.playing {
        for l in st.levels.values_mut() {
            l.clipped = false;
        }
    }
    st.playing = playing;
    st.levels.retain(|c, _| desk::name(s, *c).is_some());
    let all = s
        .audio
        .iter()
        .map(|t| (Channel::Track(t.id), meters.tracks.get(&t.id)))
        .chain(s.buses.iter().map(|b| (Channel::Bus(b.id), meters.buses.get(&b.id))))
        .chain([(Channel::Master, Some(&meters.master))]);
    for (c, m) in all {
        st.levels.entry(c).or_default().feed(m.copied().unwrap_or_default().peak, now, dt);
    }
    if !playing && st.levels.values().any(|l| l.moving()) {
        ui.ctx().request_repaint();
    }
    st.meters = meters;
    if desk::name(s, st.channel).is_none() {
        st.channel = Channel::Master;
    }
    // Pictures are not in sight here, so nothing that is done to the selection may reach them. The ones that go with a
    // sound stay, because they move together.
    let sounds: Vec<ClipId> = app.audio_selection();
    if sounds.len() < app.sel.clips.len() {
        let keep = s.with_links(&sounds);
        app.sel.clips.retain(|c| sounds.contains(c) || keep.contains(c));
    }
    let clip =
        app.sel.clips.iter().copied().find(|c| s.audio.iter().any(|t| t.clips.iter().any(|x| x.id == *c)));
    let st = &mut app.audio;
    if clip != st.seen {
        st.seen = clip;
        st.clip = clip.is_some();
        // The strip of its track is the one that goes with it.
        if let Some(tr) = clip.and_then(|c| s.track_of(c)) {
            st.channel = Channel::Track(tr.id);
            st.reveal = Some(st.channel);
        }
    }
    // A movement that lost its fader (another tab, another project) ends as it is.
    if let Some(x) = st.take
        && !ui.input(|i| i.pointer.any_down())
        && !ui.input(|i| i.pointer.any_released())
    {
        st.take = None;
        app.edit_merged("audio.undo.record", &format!("turn {:?} {:?}", x.channel, x.knob), |p| {
            if let Some(a) = desk::knob_mut(p.seq_mut(), x.channel, x.knob) {
                x.finish(a);
            }
        });
    }
}

fn helpers(app: &mut App, ui: &mut Ui) {
    let full = ui.available_rect_before_wrap();
    let s = app.seq_settings();
    let w = full.width() - 16.0;
    let h = (w * s.height.max(1) as f32 / s.width.max(1) as f32).min(full.height() * 0.36);
    let pic = Rect::from_min_size(full.min + vec2(8.0, 8.0), vec2(w, h));
    picture(app, ui, pic, (s.width, s.height));
    let bar = Rect::from_min_size(pos2(full.left(), pic.bottom() + 2.0), vec2(full.width(), 44.0));
    transport(app, ui, bar);
    let rest = Rect::from_min_max(pos2(full.left() + 8.0, bar.bottom() + 2.0), full.max - vec2(2.0, 2.0));
    ui.scope_builder(UiBuilder::new().max_rect(rest), |ui| {
        ScrollArea::vertical().id_salt("helpers").auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(ui.available_width() - 6.0);
            assist::show(app, ui);
            ui.add_space(12.0);
        })
    });
}

/// The video, small: enough to know where one is.
fn picture(app: &mut App, ui: &mut Ui, r: Rect, size: (u32, u32)) {
    app.sync();
    let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let k = (r.width() / w).min(r.height() / h);
    let pic = Rect::from_center_size(r.center(), vec2(w, h) * k);
    ui.painter().rect_filled(r, 8.0, theme::SUNKEN);
    ui.painter().rect_filled(pic, 4.0, Color32::BLACK);
    let Some(rs) = app.render_state.clone() else { return };
    let even = |v: f32| ((v * (k * ui.ctx().pixels_per_point()).min(1.0) / 2.0).round() as u32 * 2).max(2);
    if let Some(img) = app.engine.preview((even(w), even(h))) {
        let id = app.pictures.preview(&rs, &img);
        ui.painter().add(
            egui::epaint::RectShape::filled(pic, 4.0, Color32::WHITE)
                .with_texture(id, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))),
        );
    }
    let resp = ui.interact(pic, ui.scope_id().with("picture"), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, t("viewer.picture")));
    if resp.on_hover_text(app.keys.tip(Command::PlayPause)).clicked() {
        app.run(&ui.ctx().clone(), Command::PlayPause);
    }
}

fn transport(app: &mut App, ui: &mut Ui, r: Rect) {
    let ctx = ui.ctx().clone();
    let fps = app.fps();
    let p = ui.painter().clone();
    widgets::tabular(
        &p,
        pos2(r.left() + 12.0, r.center().y),
        Align2::LEFT_CENTER,
        &app.playhead.timecode(fps),
        theme::semibold(13.0),
        theme::TEXT,
    );
    let b = Rect::from_center_size(pos2(r.center().x + 12.0, r.center().y), vec2(36.0, 36.0));
    let on = app.engine.is_playing();
    let play = ui.interact(b, ui.scope_id().with("play"), Sense::click());
    let name = t(if on { "viewer.pause" } else { "viewer.play" });
    play.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    p.circle_filled(b.center(), 17.5, if play.hovered() { Color32::WHITE } else { theme::TEXT });
    p.text(
        b.center() + vec2(if on { 0.0 } else { 1.0 }, 0.0),
        Align2::CENTER_CENTER,
        if on { theme::icon_fill::PAUSE } else { theme::icon_fill::PLAY },
        theme::filled(17.0),
        theme::BG,
    );
    widgets::focus_ring(ui, &play, b, 18.0);
    if play.on_hover_text(app.keys.tip(Command::PlayPause)).clicked() {
        app.run(&ctx, Command::PlayPause);
    }
    let right = Rect::from_min_max(pos2(b.right() + 8.0, r.top()), r.max - vec2(6.0, 0.0));
    ui.scope_builder(
        UiBuilder::new().max_rect(right).layout(egui::Layout::right_to_left(egui::Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if widgets::icon_toggle(
                ui,
                icon::REPEAT,
                &app.keys.tip(Command::ToggleLoop),
                app.settings.looping,
                28.0,
            )
            .clicked()
            {
                app.run(&ctx, Command::ToggleLoop);
            }
            if widgets::icon_toggle(ui, icon::SKIP_BACK, &app.keys.tip(Command::GoStart), false, 28.0)
                .clicked()
            {
                app.run(&ctx, Command::GoStart);
            }
        },
    );
}

/// Nothing sounds yet: what to do about it.
fn empty(app: &mut App, ui: &mut Ui) {
    let p = app.editor.snapshot();
    let sounds: Vec<&MediaItem> = p
        .media
        .iter()
        .filter(|m| m.info.has_audio && matches!(m.kind, MediaKind::Audio | MediaKind::Video))
        .collect();
    let r = ui.available_rect_before_wrap();
    let h = 190.0 + sounds.len().min(4) as f32 * 40.0;
    let b = Rect::from_center_size(r.center(), vec2(r.width().min(360.0), h.min(r.height())));
    ui.scope_builder(
        UiBuilder::new().max_rect(b).layout(egui::Layout::top_down(egui::Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(RichText::new(icon::MUSIC_NOTES_PLUS).size(46.0).color(theme::ACCENT));
            ui.label(RichText::new(t("audio.empty.title")).font(theme::semibold(18.0)));
            ui.label(
                RichText::new(t(if sounds.is_empty() { "audio.empty.hint" } else { "audio.empty.choose" }))
                    .color(theme::TEXT_DIM),
            );
            ui.add_space(2.0);
            for m in sounds.iter().rev().take(4) {
                let w = ui.available_width() - 40.0;
                if ui
                    .add(
                        egui::Button::new(RichText::new(format!(
                            "{}  {}",
                            theme::Kind::of_media(m.kind).icon(),
                            m.name
                        )))
                        .truncate()
                        .fill(theme::RAISED)
                        .min_size(vec2(w, 32.0))
                        .corner_radius(8),
                    )
                    .on_hover_text(t("audio.empty.add"))
                    .clicked()
                {
                    app.add(&Item::Media(vec![m.id]));
                    app.seek(Time::ZERO);
                }
            }
            let text = format!("{}  {}", icon::FOLDER_OPEN, t("media.import"));
            let c =
                if sounds.is_empty() { widgets::primary(ui, &text) } else { widgets::secondary(ui, &text) };
            if c.clicked() {
                app.ask_import(&ui.ctx().clone());
            }
        },
    );
}
