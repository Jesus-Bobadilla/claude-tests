//! The timeline: clips over time, and everything done to them with the pointer.
mod curves;
mod menu;
mod paint;
mod pointer;

pub use paint::{volume_at, volume_height, wave};
pub use pointer::Drag;

use crate::{
    app::{App, Row, Tool},
    i18n::t,
    shortcuts::Command,
    theme::{self, icon},
    widgets,
};
use egui::{Align2, Color32, Pos2, Rect, RichText, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use std::collections::HashMap;
use ve_core::*;

/// Width of the track names.
pub const HEADER: f32 = 148.0;
const RULER: f32 = 28.0;
const TOOLBAR: f32 = 40.0;
const METER: f32 = 20.0;
/// The main modifier key, as written on it.
pub const CMD: &str = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" };

/// Conversion between time and the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Where the clips are drawn.
    pub area: Rect,
    /// Points per second.
    pub scale: f64,
    /// Seconds at the left border.
    pub scroll: f64,
}
impl View {
    /// Screen position of an instant.
    pub fn x(&self, t: Time) -> f32 {
        self.area.left() + ((t.secs() - self.scroll) * self.scale) as f32
    }
    /// Instant under a screen position. May be negative.
    pub fn t(&self, x: f32) -> Time {
        Time::from_secs((x - self.area.left()) as f64 / self.scale + self.scroll)
    }
    /// Time that some points take.
    pub fn span(&self, px: f32) -> Time {
        Time::from_secs(px as f64 / self.scale)
    }
}
impl Default for View {
    fn default() -> Self {
        Self { area: Rect::ZERO, scale: 60.0, scroll: 0.0 }
    }
}

/// A track on screen.
#[derive(Clone, Copy, Debug)]
pub struct Lane {
    pub row: Row,
    pub id: TrackId,
    pub top: f32,
    pub height: f32,
}

/// State of the timeline.
pub struct State {
    /// How time is shown. `area` is the one of the last frame.
    pub view: View,
    /// Show everything in the next frame.
    pub fit: bool,
    /// Keep the playhead in sight in the next frame.
    pub follow: bool,
    /// Another sequence was opened.
    pub opened: bool,
    /// The keyframe editor is open.
    pub curves: bool,
    /// Tracks of the last frame, from top to bottom.
    pub lanes: Vec<Lane>,
    /// Clips of the last frame and where they are.
    pub rects: Vec<(ClipId, Rect)>,
    scroll_y: f32,
    /// Vertical scroll of the view that is not open: all the tracks, or only the sound. `None` starts at its own place.
    other_scroll: Option<f32>,
    place_scroll: bool,
    heights: HashMap<TrackId, f32>,
    drag: Option<Drag>,
    zoom: Option<(f64, Option<f32>)>,
    renaming: Option<(TrackId, String)>,
    target: menu::Target,
    keys: widgets::keyframes::State,
    keys_of: Option<ClipId>,
    /// Only the sound tracks are shown.
    audio_only: bool,
}
impl Default for State {
    fn default() -> Self {
        Self {
            view: View::default(),
            fit: false,
            follow: false,
            opened: true,
            curves: false,
            lanes: vec![],
            rects: vec![],
            scroll_y: 0.0,
            other_scroll: None,
            place_scroll: true,
            heights: HashMap::new(),
            drag: None,
            zoom: None,
            renaming: None,
            target: Default::default(),
            keys: Default::default(),
            keys_of: None,
            audio_only: false,
        }
    }
}
impl State {
    /// Zooms towards a screen position, or the playhead.
    pub fn zoom_by(&mut self, k: f64, around: Option<f32>) {
        self.zoom = Some((k, around));
    }
    /// Where a clip was drawn in the last frame.
    pub fn rect_of(&self, id: ClipId) -> Option<Rect> {
        self.rects.iter().find(|r| r.0 == id).map(|r| r.1)
    }
    /// Vertical middle of a track in the last frame.
    pub fn row_y(&self, row: Row) -> Option<f32> {
        self.lanes.iter().find(|l| l.row == row).map(|l| l.top + l.height * 0.5)
    }
    fn look_at(&mut self, audio_only: bool) {
        if self.audio_only == audio_only {
            return;
        }
        self.audio_only = audio_only;
        let now = self.scroll_y;
        match self.other_scroll.replace(now) {
            Some(y) => self.scroll_y = y,
            None => self.place_scroll = true,
        }
    }
    fn height(&self, tr: &Track) -> f32 {
        self.heights.get(&tr.id).copied().unwrap_or(if tr.kind == TrackKind::Video { 56.0 } else { 46.0 })
    }
}

/// Draws the timeline.
pub fn show(app: &mut App, ui: &mut Ui) {
    app.timeline.look_at(false);
    draw(app, ui);
}
/// Draws it with the sound tracks only.
pub fn show_audio(app: &mut App, ui: &mut Ui) {
    app.timeline.look_at(true);
    draw(app, ui);
}

fn draw(app: &mut App, ui: &mut Ui) {
    let full = ui.available_rect_before_wrap();
    // Tracks half out of sight stick out, and a panel grows to hold what is drawn in it: on its own it would get taller
    // in every frame of a scroll. Here nobody tells it.
    let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(full));
    let bar = Rect::from_min_size(full.min, vec2(full.width(), TOOLBAR));
    ui.scope_builder(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(10.0, 0.0))), |ui| toolbar(app, ui));
    let mut rest = Rect::from_min_max(pos2(full.left(), bar.bottom()), full.max - vec2(0.0, 4.0));
    if app.timeline.curves {
        let h = (rest.height() * 0.5).clamp(110.0, 230.0);
        let drawer = Rect::from_min_max(pos2(rest.left(), rest.bottom() - h), rest.max);
        rest.max.y = drawer.top();
        ui.painter().hline(drawer.x_range(), drawer.top(), Stroke::new(1.0, theme::BORDER));
        ui.scope_builder(egui::UiBuilder::new().max_rect(drawer.shrink2(vec2(12.0, 8.0))), |ui| {
            curves::show(app, ui)
        });
    }
    let head = Rect::from_min_max(rest.min, pos2(rest.left() + HEADER, rest.bottom()));
    let ruler =
        Rect::from_min_max(pos2(head.right(), rest.top()), pos2(rest.right() - METER, rest.top() + RULER));
    let area = Rect::from_min_max(
        pos2(head.right(), ruler.bottom()),
        pos2(rest.right() - METER, rest.bottom() - 10.0),
    );
    let p = app.editor.snapshot();
    let seq = p.seq();
    layout(app, ui, seq, area);
    let view = app.timeline.view;

    let paint = ui.painter_at(area);
    for l in &app.timeline.lanes {
        let r = Rect::from_min_size(pos2(area.left(), l.top), vec2(area.width(), l.height));
        paint.rect_filled(
            r,
            0.0,
            theme::mix(theme::PANEL, theme::SUNKEN, if matches!(l.row, Row::Video(_)) { 0.55 } else { 0.85 }),
        );
    }
    paint::ruler(app, &ui.painter_at(ruler.union(area)), ruler, view, seq);
    ui.scope_builder(egui::UiBuilder::new().max_rect(head), |ui| headers(app, ui, seq, head, area));
    paint::clips(app, ui, &p, area, view);
    if seq.clips().next().is_none() && egui::DragAndDrop::payload::<crate::library::Item>(ui.ctx()).is_none()
    {
        let c = pos2(
            area.center().x,
            app.timeline
                .lanes
                .iter()
                .find(|l| l.row == Row::Video(0))
                .map_or(area.center().y, |l| l.top + l.height * 0.5),
        );
        paint.text(
            c,
            Align2::CENTER_CENTER,
            format!("{}   {}", icon::ARROW_BEND_DOWN_RIGHT, t("timeline.empty")),
            theme::medium(14.0),
            theme::TEXT_FAINT,
        );
    }
    pointer::ruler(app, ui, ruler, view, seq);
    pointer::area(app, ui, &p, area, view);
    playhead(app, ui, ruler, area, view);
    scrollbar(
        app,
        ui,
        Rect::from_min_max(pos2(area.left(), area.bottom() + 1.0), pos2(area.right(), rest.bottom())),
        seq,
    );
    meter(
        app,
        ui,
        Rect::from_min_max(
            pos2(area.right() + 5.0, ruler.top() + 8.0),
            pos2(rest.right() - 6.0, rest.bottom() - 8.0),
        ),
    );
}

/// Zoom, scroll and position of every track for this frame.
fn layout(app: &mut App, ui: &Ui, seq: &Sequence, area: Rect) {
    let end = seq.duration().secs();
    let st = &mut app.timeline;
    let w = area.width().max(1.0) as f64;
    st.view.area = area;
    if std::mem::take(&mut st.opened) {
        st.view.scroll = 0.0;
        st.fit = end > 0.0;
        st.other_scroll = None;
        st.place_scroll = true;
    }
    if std::mem::take(&mut st.fit) {
        st.view.scale = (w * 0.94 / end.max(1.0)).clamp(0.02, 400.0);
        st.view.scroll = 0.0;
    }
    let hover = ui.rect_contains_pointer(area.expand2(vec2(0.0, RULER)));
    let (wheel, pinch, pointer) =
        ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta(), i.pointer.hover_pos()));
    if hover && pinch != 1.0 {
        st.zoom = Some((pinch as f64, pointer.map(|p| p.x)));
    }
    if let Some((k, x)) = st.zoom.take() {
        let ph = st.view.x(app.playhead);
        let x = x.unwrap_or(if area.x_range().contains(ph) { ph } else { area.center().x });
        let under = st.view.t(x).secs();
        st.view.scale = (st.view.scale * k).clamp((w * 0.5 / end.max(10.0)).min(5.0), 3000.0);
        st.view.scroll = under - (x - area.left()) as f64 / st.view.scale;
    }
    let only = st.audio_only;
    let total: f32 =
        seq.tracks().filter(|t| !only || t.kind == TrackKind::Audio).map(|t| st.height(t) + 3.0).sum::<f32>()
            + 8.0;
    let slack = area.height() - total - 44.0;
    if hover && !pinch.ne(&1.0) {
        // With every track in sight the wheel moves along time, which is what people try first.
        let (dx, dy) = if slack < 0.0 { (wheel.x, wheel.y) } else { (wheel.x + wheel.y, 0.0) };
        st.view.scroll -= dx as f64 / st.view.scale;
        st.scroll_y -= dy;
    }
    // Start where the main tracks are, in the middle, and not at the highest title.
    if std::mem::take(&mut st.place_scroll) {
        st.scroll_y = if only {
            0.0
        } else {
            seq.video.iter().map(|t| st.height(t) + 3.0).sum::<f32>() + 30.0 - area.height() * 0.62
        };
    }
    st.scroll_y = st.scroll_y.clamp(0.0, (-slack).max(0.0));
    if std::mem::take(&mut st.follow) && st.drag.is_none() {
        let x = st.view.x(app.playhead);
        if !(area.left()..=area.right() - 8.0).contains(&x) {
            st.view.scroll =
                app.playhead.secs() - if app.engine.is_playing() { 0.08 } else { 0.5 } * w / st.view.scale;
        }
    }
    st.view.scroll = st.view.scroll.clamp(0.0, (end + w / st.view.scale * 0.5).max(0.0));
    if end == 0.0 {
        st.view.scroll = 0.0;
    }

    st.lanes.clear();
    let mut y = area.top() + 22.0 + (slack * 0.5).clamp(0.0, 60.0) - st.scroll_y;
    if !only {
        for (i, tr) in seq.video.iter().enumerate().rev() {
            let height = st.height(tr);
            st.lanes.push(Lane { row: Row::Video(i), id: tr.id, top: y, height });
            y += height + 3.0;
        }
        y += 8.0;
    }
    for (i, tr) in seq.audio.iter().enumerate() {
        let height = st.height(tr);
        st.lanes.push(Lane { row: Row::Audio(i), id: tr.id, top: y, height });
        y += height + 3.0;
    }
}

fn toolbar(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let keys = app.keys.clone();
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for (tool, c, ic) in [
            (Tool::Select, Command::SelectTool, icon::CURSOR),
            (Tool::Blade, Command::BladeTool, icon::KNIFE),
        ] {
            if widgets::icon_toggle(ui, ic, &keys.tip(c), app.tool == tool, 30.0).clicked() {
                app.run(&ctx, c);
            }
        }
        sep(ui);
        let some = !app.sel.clips.is_empty() || app.sel.transition.is_some();
        let b = egui::Button::new(
            RichText::new(format!("{}  {}", icon::SCISSORS, t("timeline.split"))).font(theme::medium(13.0)),
        )
        .fill(theme::RAISED);
        if ui.add(b).on_hover_text(keys.tip(Command::Split)).clicked() {
            app.run(&ctx, Command::Split);
        }
        for (c, ic) in
            [(Command::Delete, icon::TRASH), (Command::RippleDelete, icon::ARROWS_IN_LINE_HORIZONTAL)]
        {
            if widgets::icon_button_if(ui, some, ic, &keys.tip(c)).clicked() {
                app.run(&ctx, c);
            }
        }
        sep(ui);
        if widgets::icon_toggle(ui, icon::MAGNET, &keys.tip(Command::ToggleSnap), app.settings.snapping, 30.0)
            .clicked()
        {
            app.run(&ctx, Command::ToggleSnap);
        }
        if widgets::icon_button(ui, icon::MAP_PIN, &keys.tip(Command::AddMarker)).clicked() {
            app.run(&ctx, Command::AddMarker);
        }
        if widgets::icon_toggle(
            ui,
            icon::LINE_SEGMENTS,
            &keys.tip(Command::Curves),
            app.timeline.curves,
            30.0,
        )
        .clicked()
        {
            app.run(&ctx, Command::Curves);
        }
        crumbs(app, ui);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            if widgets::icon_button(ui, icon::ARROWS_OUT_LINE_HORIZONTAL, &keys.tip(Command::ZoomFit))
                .clicked()
            {
                app.timeline.fit = true;
            }
            if widgets::icon_button(ui, icon::MAGNIFYING_GLASS_PLUS, &keys.tip(Command::ZoomIn)).clicked() {
                app.run(&ctx, Command::ZoomIn);
            }
            zoom_slider(app, ui);
            if widgets::icon_button(ui, icon::MAGNIFYING_GLASS_MINUS, &keys.tip(Command::ZoomOut)).clicked() {
                app.run(&ctx, Command::ZoomOut);
            }
            sep(ui);
            hint(app, ui);
        });
    });
}
fn sep(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(11.0, 20.0), Sense::hover());
    ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0, theme::BORDER));
}

/// Which modifier keys change what is being done.
fn hint(app: &App, ui: &mut Ui) {
    let Some(k) = app
        .timeline
        .drag
        .as_ref()
        .and_then(Drag::hint)
        .or_else(|| {
            egui::DragAndDrop::payload::<crate::library::Item>(ui.ctx())
                .filter(|i| {
                    matches!(
                        **i,
                        crate::library::Item::Media(_)
                            | crate::library::Item::Text(_)
                            | crate::library::Item::Element(_)
                    )
                })
                .map(|_| "hint.drop")
        })
        .or((app.tool == Tool::Blade).then_some("hint.blade"))
    else {
        return;
    };
    ui.add(
        egui::Label::new(
            RichText::new(crate::i18n::tf(k, &[("cmd", CMD)])).size(12.0).color(theme::TEXT_DIM),
        )
        .truncate(),
    );
}

/// Way back from a compound clip.
fn crumbs(app: &mut App, ui: &mut Ui) {
    let p = app.editor.snapshot();
    if p.sequences.len() < 2 {
        return;
    }
    sep(ui);
    let first = p.sequences[0].id;
    if p.seq().id != first
        && ui
            .button(
                RichText::new(format!("{}  {}", icon::ARROW_LEFT, t("timeline.back"))).color(theme::ACCENT),
            )
            .clicked()
    {
        app.open_sequence(first);
    }
    let b = ui
        .button(format!("{}  {}  {}", icon::STACK, p.seq().name, icon::CARET_DOWN))
        .on_hover_text(t("timeline.sequences"));
    widgets::popup(&b, |ui| {
        for s in &p.sequences {
            if ui.selectable_label(s.id == p.seq().id, &s.name).clicked() {
                app.open_sequence(s.id);
                ui.close();
            }
        }
    });
}

fn zoom_slider(app: &mut App, ui: &mut Ui) {
    let (r, resp) = ui.allocate_exact_size(vec2(110.0, 24.0), Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::slider(true, app.timeline.view.scale, t("timeline.zoom")));
    let (lo, hi) = (2f64.ln(), 1500f64.ln());
    let (a, b) = (r.left() + 7.0, r.right() - 7.0);
    let x = a + (b - a) * ((app.timeline.view.scale.ln() - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
    if (resp.dragged() || resp.clicked())
        && let Some(p) = resp.interact_pointer_pos()
    {
        let s = (lo + (hi - lo) * ((p.x - a) / (b - a)).clamp(0.0, 1.0) as f64).exp();
        app.timeline.zoom_by(s / app.timeline.view.scale, None);
    }
    let p = ui.painter();
    p.rect_filled(
        Rect::from_min_max(pos2(a, r.center().y - 1.5), pos2(b, r.center().y + 1.5)),
        2.0,
        theme::RAISED_2,
    );
    p.circle_filled(
        pos2(x, r.center().y),
        if resp.hovered() { 6.5 } else { 5.5 },
        if resp.hovered() { Color32::WHITE } else { theme::TEXT_DIM },
    );
    resp.on_hover_text(crate::i18n::tf("timeline.zoom.tip", &[("cmd", CMD)]));
}

fn headers(app: &mut App, ui: &mut Ui, seq: &Sequence, head: Rect, area: Rect) {
    ui.painter().vline(head.right(), head.y_range(), Stroke::new(1.0, theme::BORDER));
    let add = Rect::from_min_size(head.min + vec2(10.0, 2.0), vec2(HEADER - 20.0, 24.0));
    let b = ui.put(
        add,
        egui::Button::new(
            RichText::new(format!("{}  {}", icon::PLUS, t("track.add")))
                .font(theme::medium(12.0))
                .color(theme::TEXT_DIM),
        )
        .fill(Color32::TRANSPARENT),
    );
    widgets::popup(&b, |ui| {
        for (k, ic, n) in [
            (TrackKind::Video, icon::FILM_STRIP, "track.video"),
            (TrackKind::Audio, icon::MUSIC_NOTES, "track.audio"),
        ] {
            if k == TrackKind::Video && app.timeline.audio_only {
                continue;
            }
            if widgets::menu_item(ui, ic, t(n), "").clicked() {
                app.edit("undo.track", |p| p.seq_mut().add_track(k));
                ui.close();
            }
        }
    });
    let clip = Rect::from_min_max(pos2(head.left(), area.top()), pos2(head.right(), area.bottom()));
    ui.set_clip_rect(clip.intersect(ui.clip_rect()));
    for l in app.timeline.lanes.clone() {
        let Some(tr) = seq.track(l.id) else { continue };
        let r = Rect::from_min_size(pos2(head.left() + 6.0, l.top), vec2(HEADER - 8.0, l.height));
        if !r.intersects(clip) {
            continue;
        }
        let resp = ui.interact(r, ui.scope_id().with(("track", tr.id)), Sense::click());
        resp.widget_info(|| WidgetInfo::labeled(Role::Group, true, &tr.name));
        let video = tr.kind == TrackKind::Video;
        let on = |ui: &Ui, c: Color32| ui.painter().rect_filled(r, 6.0, c);
        on(
            ui,
            if resp.hovered() {
                theme::mix(theme::PANEL, theme::RAISED, 0.8)
            } else {
                theme::mix(theme::PANEL, theme::RAISED, 0.4)
            },
        );
        let c = if video { theme::Kind::Video } else { theme::Kind::Audio }.color();
        ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(3.0, r.height())), 2.0, c);
        let top = Rect::from_min_size(r.min + vec2(10.0, 3.0), vec2(r.width() - 14.0, 24.0));
        let edit = app.timeline.renaming.as_ref().filter(|x| x.0 == tr.id).map(|x| x.1.clone());
        if let Some(mut s) = edit {
            let e = ui.put(
                top,
                egui::TextEdit::singleline(&mut s)
                    .margin(egui::Margin::symmetric(4, 2))
                    .font(theme::medium(12.5)),
            );
            if e.lost_focus() {
                app.timeline.renaming = None;
                if !s.trim().is_empty() && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    app.edit("undo.rename", |p| {
                        if let Some(t) = p.seq_mut().track_mut(l.id) {
                            t.name = s.trim().into();
                        }
                    });
                }
            } else {
                e.request_focus();
                app.timeline.renaming = Some((l.id, s));
            }
        } else {
            let compact = l.height < 46.0;
            let buttons = if video { 2.0 } else { 3.0 } * 23.0;
            let g = widgets::elide(
                ui,
                &tr.name,
                theme::semibold(12.5),
                if tr.muted { theme::TEXT_FAINT } else { theme::TEXT },
                if compact { top.width() - buttons } else { top.width() },
            );
            let y = if compact { r.center().y } else { top.center().y };
            ui.painter().galley(pos2(top.left(), y - g.size().y * 0.5), g, theme::TEXT);
            let row = if compact {
                Rect::from_min_max(
                    pos2(r.right() - buttons - 2.0, r.center().y - 11.0),
                    pos2(r.right() - 2.0, r.center().y + 11.0),
                )
            } else {
                Rect::from_min_size(pos2(r.left() + 7.0, r.bottom() - 27.0), vec2(buttons, 22.0))
            };
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(row).layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    let (ic, tip) = match (video, tr.muted) {
                        (true, false) => (icon::EYE, "track.hide"),
                        (true, true) => (icon::EYE_SLASH, "track.show"),
                        (false, false) => (icon::SPEAKER_HIGH, "track.mute"),
                        (false, true) => (icon::SPEAKER_SLASH, "track.unmute"),
                    };
                    if widgets::icon_toggle(ui, ic, t(tip), tr.muted, 22.0).clicked() {
                        app.edit("undo.track", |p| {
                            if let Some(t) = p.seq_mut().track_mut(l.id) {
                                t.muted ^= true;
                            }
                        });
                    }
                    if !video
                        && widgets::icon_toggle(ui, icon::HEADPHONES, t("track.solo"), tr.solo, 22.0)
                            .clicked()
                    {
                        app.edit("undo.track", |p| {
                            if let Some(t) = p.seq_mut().track_mut(l.id) {
                                t.solo ^= true;
                            }
                        });
                    }
                    if widgets::icon_toggle(
                        ui,
                        if tr.locked { icon::LOCK_SIMPLE } else { icon::LOCK_SIMPLE_OPEN },
                        t(if tr.locked { "track.unlock" } else { "track.lock" }),
                        tr.locked,
                        22.0,
                    )
                    .clicked()
                    {
                        app.edit("undo.track", |p| {
                            if let Some(t) = p.seq_mut().track_mut(l.id) {
                                t.locked ^= true;
                            }
                        });
                    }
                },
            );
        }
        if resp.double_clicked() {
            app.timeline.renaming = Some((l.id, tr.name.clone()));
        }
        resp.context_menu(|ui| menu::track(app, ui, tr));
        // The line under a track changes its height.
        let edge = Rect::from_min_max(
            pos2(head.left(), l.top + l.height - 2.0),
            pos2(head.right(), l.top + l.height + 3.0),
        );
        let e = ui
            .interact(edge, ui.scope_id().with(("height", tr.id)), Sense::drag())
            .on_hover_cursor(egui::CursorIcon::ResizeVertical);
        if e.dragged() {
            app.timeline.heights.insert(l.id, (l.height + e.drag_delta().y).clamp(34.0, 180.0));
        }
    }
}

fn playhead(app: &App, ui: &Ui, ruler: Rect, area: Rect, view: View) {
    let x = view.x(app.playhead);
    if x < area.left() - 1.0 || x > area.right() + 1.0 {
        return;
    }
    let p = ui.painter_at(Rect::from_min_max(pos2(area.left() - 8.0, ruler.top()), area.max));
    p.vline(x, ruler.top() + 12.0..=area.bottom(), Stroke::new(1.5, theme::ACCENT));
    let y = ruler.top() + 4.0;
    p.add(egui::Shape::convex_polygon(
        vec![
            pos2(x - 6.0, y),
            pos2(x + 6.0, y),
            pos2(x + 6.0, y + 9.0),
            pos2(x, y + 16.0),
            pos2(x - 6.0, y + 9.0),
        ],
        theme::ACCENT,
        Stroke::NONE,
    ));
}

fn scrollbar(app: &mut App, ui: &mut Ui, r: Rect, seq: &Sequence) {
    let st = &mut app.timeline;
    let shown = st.view.area.width() as f64 / st.view.scale;
    let total = (seq.duration().secs() + shown * 0.5).max(st.view.scroll + shown);
    if total <= shown * 1.001 || seq.duration().secs() <= shown && st.view.scroll == 0.0 {
        return;
    }
    let k = r.width() as f64 / total;
    let b = Rect::from_min_size(
        pos2(r.left() + (st.view.scroll * k) as f32, r.top() + 1.0),
        vec2(((shown * k) as f32).max(30.0), 6.0),
    );
    let resp = ui.interact(r, ui.scope_id().with("hscroll"), Sense::click_and_drag());
    if resp.dragged() {
        st.view.scroll = (st.view.scroll + resp.drag_delta().x as f64 / k).max(0.0);
    } else if resp.clicked()
        && let Some(p) = resp.interact_pointer_pos()
    {
        st.view.scroll = ((p.x - r.left()) as f64 / k - shown * 0.5).max(0.0);
    }
    ui.painter().rect_filled(
        b,
        3.0,
        if resp.hovered() || resp.dragged() { theme::TEXT_FAINT } else { theme::RAISED_2 },
    );
}

/// Level of the final mix, left and right.
fn meter(app: &App, ui: &Ui, r: Rect) {
    let m = app.engine.meters().master;
    let w = (r.width() - 2.0) * 0.5;
    for ch in 0..2 {
        let b = Rect::from_min_size(pos2(r.left() + (w + 2.0) * ch as f32, r.top()), vec2(w, r.height()));
        ui.painter().rect_filled(b, 2.0, theme::SUNKEN);
        let y = |v: f32| {
            let db = 20.0 * v.max(1e-5).log10();
            b.bottom() - ((db + 60.0) / 60.0).clamp(0.0, 1.0) * b.height()
        };
        let top = y(m.peak[ch]);
        for (from, to, c) in [(1e-5, 0.25, theme::OK), (0.25, 0.71, theme::KEY), (0.71, 1.0, theme::DANGER)] {
            let (a, z) = (y(to).max(top), y(from));
            if a < z {
                ui.painter().rect_filled(Rect::from_min_max(pos2(b.left(), a), pos2(b.right(), z)), 0.0, c);
            }
        }
    }
}

/// Position inside of the timeline, for whoever drops something there.
fn lane_at(app: &App, y: f32) -> Option<Lane> {
    app.timeline.lanes.iter().copied().find(|l| y >= l.top - 1.5 && y <= l.top + l.height + 1.5)
}
/// Row under a height, including the new ones above and below.
fn row_at(app: &App, y: f32) -> Option<Row> {
    if let Some(l) = lane_at(app, y) {
        return Some(l.row);
    }
    let (first, last) = (app.timeline.lanes.first()?, app.timeline.lanes.last()?);
    let n = |v: bool| app.timeline.lanes.iter().filter(|l| matches!(l.row, Row::Video(_)) == v).count();
    if y < first.top && app.timeline.audio_only {
        return Some(first.row);
    }
    if y < first.top {
        return Some(Row::Video(n(true)));
    }
    if y > last.top + last.height {
        return Some(Row::Audio(n(false)));
    }
    // The gap in the middle.
    app.timeline
        .lanes
        .iter()
        .min_by(|a, b| (a.top + a.height * 0.5 - y).abs().total_cmp(&(b.top + b.height * 0.5 - y).abs()))
        .map(|l| l.row)
}
/// Rectangle of a row, also when it does not exist yet.
fn row_rect(app: &App, row: Row, area: Rect) -> Rect {
    let of = |l: &Lane| Rect::from_min_size(pos2(area.left(), l.top), vec2(area.width(), l.height));
    if let Some(l) = app.timeline.lanes.iter().find(|l| l.row == row) {
        return of(l);
    }
    match row {
        Row::Video(_) => {
            app.timeline.lanes.first().map_or(area, |l| {
                Rect::from_min_size(pos2(area.left(), l.top - 23.0), vec2(area.width(), 20.0))
            })
        }
        Row::Audio(_) => app.timeline.lanes.last().map_or(area, |l| {
            Rect::from_min_size(pos2(area.left(), l.top + l.height + 3.0), vec2(area.width(), 20.0))
        }),
    }
}
/// Label that follows the pointer.
fn bubble(ui: &Ui, at: Pos2, text: &str) {
    let p =
        ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("timeline bubble")));
    let g = p.layout_no_wrap(text.to_owned(), theme::medium(12.0), theme::TEXT);
    let r = Align2::CENTER_BOTTOM.anchor_size(at - vec2(0.0, 14.0), g.size() + vec2(16.0, 9.0));
    p.rect(r, 7.0, theme::RAISED_2, Stroke::new(1.0, theme::BORDER), egui::StrokeKind::Inside);
    p.galley(r.center() - g.size() * 0.5, g, theme::TEXT);
}
