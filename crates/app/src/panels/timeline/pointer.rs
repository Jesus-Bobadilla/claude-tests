//! What the pointer does over the ruler and the clips.
use super::{View, bubble, lane_at, menu, paint, row_at, row_rect};
use crate::{
    app::{App, Row, Selection, Spot, Tool},
    commands,
    i18n::{self, tf},
    library::{Element, Item},
    theme::{self, Kind},
};
use egui::{
    Color32, CursorIcon, DragAndDrop, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use ve_core::{
    ops::{Edge, snap},
    *,
};

/// Something being dragged inside the timeline.
#[derive(Clone, Debug)]
pub enum Drag {
    /// Clips, by this one. `at` is where it was taken.
    Move { clip: ClipId, ids: Vec<ClipId>, at: Time, copy: bool },
    /// An edge. The sequence is how it was before, so that going back undoes what the drag did.
    Trim { clip: ClipId, edge: Edge, base: Box<Sequence>, grab: Time },
    /// Other part of the source under the same clip.
    Slip { clip: ClipId, base: Box<Sequence>, at: Time },
    /// Rectangle that selects. Vertical position counts from the top of the first track.
    Marquee { at: Time, y: f32, keep: Vec<ClipId> },
    /// Volume line of a sound.
    Volume { clip: ClipId, y: f32, base: Animated<f32>, near: Time },
    /// Fade at one side of a sound.
    Fade { clip: ClipId, edge: Edge },
    /// Length of a transition.
    Transition { clip: ClipId, edge: Edge },
}
impl Drag {
    /// Clips drawn as if they were not there.
    pub fn lifted(&self) -> &[ClipId] {
        match self {
            Drag::Move { ids, copy: false, .. } => ids,
            _ => &[],
        }
    }
    /// Key of the text about modifiers.
    pub fn hint(&self) -> Option<&'static str> {
        match self {
            Drag::Move { .. } => Some("hint.move"),
            Drag::Trim { .. } => Some("hint.trim"),
            _ => None,
        }
    }
}

/// Part of the timeline under the pointer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Hit {
    Empty,
    Body(ClipId),
    Edge(ClipId, Edge),
    Volume(ClipId),
    Fade(ClipId, Edge),
    Transition(ClipId, Edge),
    TransitionEnd(ClipId, Edge),
}

const GLUE: f32 = 9.0;

pub(super) fn hit(app: &App, seq: &Sequence, v: View, p: Pos2) -> Hit {
    let Some(l) = lane_at(app, p.y) else { return Hit::Empty };
    let Some(tr) = seq.track(l.id) else { return Hit::Empty };
    let at = v.t(p.x);
    let i = tr.clips.partition_point(|c| c.start <= at);
    // Very short clips can be taken from a bit further.
    let over = |r: &Rect| {
        let m = if r.width() < 14.0 { 2.0 } else { 0.0 };
        p.x >= r.left() - m && p.x < r.right() + m
    };
    let Some((c, r)) = tr.clips[i.saturating_sub(1)..(i + 1).min(tr.clips.len())]
        .iter()
        .map(|c| (c, paint::clip_rect(v, c, l.top, l.height)))
        .find(|(_, r)| over(r))
    else {
        return Hit::Empty;
    };
    if tr.locked {
        return Hit::Body(c.id);
    }
    let near = (r.width() * 0.25).min(8.0);
    let body_top = r.top() + paint::NAME.min(r.height() * 0.4);
    if tr.kind == TrackKind::Audio && r.width() > 40.0 && r.height() > 36.0 && (p.y - body_top).abs() < 8.0 {
        for (e, x) in
            [(Edge::Start, v.x(c.start + c.audio.fade_in)), (Edge::End, v.x(c.end() - c.audio.fade_out))]
        {
            let x = if e == Edge::Start { x.max(r.left() + 7.0) } else { x.min(r.right() - 7.0) };
            if (p.x - x).abs() < 7.0 {
                return Hit::Fade(c.id, e);
            }
        }
    }
    if p.x < r.left() + near {
        return Hit::Edge(c.id, Edge::Start);
    }
    if p.x > r.right() - near {
        return Hit::Edge(c.id, Edge::End);
    }
    for e in [Edge::Start, Edge::End] {
        if let Some(b) = paint::transition_rect(c, r, e, v)
            && b.contains(p)
        {
            let far = if e == Edge::Start { b.right() } else { b.left() };
            return if (p.x - far).abs() < near.min(b.width() * 0.3) {
                Hit::TransitionEnd(c.id, e)
            } else {
                Hit::Transition(c.id, e)
            };
        }
    }
    if tr.kind == TrackKind::Audio && r.height() > 36.0 && r.width() > 30.0 {
        let y =
            r.bottom() - paint::volume_height(c.audio.volume_db.at(c.local(at))) * (r.bottom() - body_top);
        if (p.y - y).abs() < 5.0 {
            return Hit::Volume(c.id);
        }
    }
    Hit::Body(c.id)
}

/// Places worth sticking to.
fn points(app: &App, seq: &Sequence, except: &[ClipId], playhead: bool) -> Vec<Time> {
    let mut pts = seq.snap_points(except);
    if playhead {
        let i = pts.partition_point(|x| *x < app.playhead);
        pts.insert(i, app.playhead);
    }
    pts
}
/// Moves `t` to something interesting nearby. Returns it with whether it stuck.
fn stick(app: &App, seq: &Sequence, v: View, t: Time, except: &[ClipId], playhead: bool) -> (Time, bool) {
    if app.settings.snapping
        && let Some((_, to)) = snap(&[t], &points(app, seq, except, playhead), v.span(GLUE))
    {
        return (to, true);
    }
    (t.max(Time::ZERO).snap_to_frame(seq.settings.fps), false)
}

pub(super) fn ruler(app: &mut App, ui: &mut Ui, r: Rect, v: View, seq: &Sequence) {
    let resp = ui.interact(r, ui.scope_id().with("ruler"), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, i18n::t("timeline.ruler")));
    // A quick click may press and release in the same frame.
    if ((resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down())) || resp.clicked())
        && let Some(p) = resp.interact_pointer_pos()
    {
        // Clicking sticks to cuts only very close, to be able to go next to them.
        let to = stick(app, seq, View { scale: v.scale * 1.8, ..v }, v.t(p.x), &[], false).0;
        edge_scroll(app, ui, p, v.area);
        if to != app.playhead {
            app.pause();
            app.seek(to);
        }
        app.timeline.follow = false;
    }
    resp.context_menu(|ui| menu::ruler(app, ui));
}

/// Scrolls while something is dragged past the sides.
fn edge_scroll(app: &mut App, ui: &Ui, p: Pos2, area: Rect) {
    let d = if p.x < area.left() + 12.0 {
        p.x - area.left() - 12.0
    } else if p.x > area.right() - 24.0 {
        p.x - area.right() + 24.0
    } else {
        return;
    };
    let st = &mut app.timeline.view;
    let next = (st.scroll + d.clamp(-60.0, 60.0) as f64 * 0.25 / st.scale).max(0.0);
    if next != st.scroll {
        st.scroll = next;
        ui.ctx().request_repaint();
    }
}

pub(super) fn area(app: &mut App, ui: &mut Ui, p: &Project, area: Rect, v: View) {
    let seq = p.seq();
    let resp = ui.interact(area, ui.scope_id().with("clips"), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, i18n::t("timeline.title")));
    let ink = ui.painter_at(area);
    let mods = ui.input(|i| i.modifiers);
    if external(app, ui, p, &ink, area, v, mods) {
        return;
    }

    if resp.drag_started_by(egui::PointerButton::Primary)
        && let Some(o) = ui.input(|i| i.pointer.press_origin())
    {
        begin(app, seq, v, o, mods);
    }
    if let Some(d) = app.timeline.drag.clone() {
        let pos = ui.ctx().pointer_latest_pos().unwrap_or(area.center());
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            cancel(app, &d);
            return;
        }
        let done = resp.drag_stopped() || !ui.input(|i| i.pointer.any_down());
        edge_scroll(app, ui, pos, area);
        drag(app, ui, p, &ink, area, v, d, pos, mods, done);
        if done {
            app.timeline.drag = None;
        }
        return;
    }
    if let Some(pos) = resp.hover_pos() {
        let h = hit(app, seq, v, pos);
        if app.tool == Tool::Blade {
            blade(app, ui, seq, &ink, area, v, pos, h, resp.clicked(), mods);
        } else {
            hover(app, ui, seq, &ink, v, pos, h, mods);
            if resp.double_clicked() {
                match h {
                    Hit::Volume(c) => app.edit("undo.volume", |p| {
                        if let Some(c) = p.seq_mut().clip_mut(c) {
                            c.audio.volume_db = 0.0.into();
                        }
                    }),
                    Hit::Body(c) => open(app, p, c),
                    _ => {}
                }
            } else if resp.clicked() {
                click(app, seq, v, pos, h, mods);
            }
        }
        if resp.secondary_clicked() {
            app.timeline.target = menu::Target {
                clip: clip_of(h),
                edge: match h {
                    Hit::Transition(c, e) | Hit::TransitionEnd(c, e) => Some((c, e)),
                    _ => None,
                },
                time: v.t(pos.x).max(Time::ZERO).snap_to_frame(seq.settings.fps),
                row: row_at(app, pos.y),
            };
            if let Some(c) = clip_of(h)
                && !app.sel.clips.contains(&c)
            {
                app.select(&[c]);
            }
            if let Some(e) = app.timeline.target.edge {
                app.sel = Selection { transition: Some(e), ..Default::default() };
            }
        }
    }
    resp.context_menu(|ui| menu::area(app, ui));
}

fn clip_of(h: Hit) -> Option<ClipId> {
    match h {
        Hit::Body(c) | Hit::Edge(c, _) | Hit::Volume(c) | Hit::Fade(c, _) => Some(c),
        _ => None,
    }
}

/// Opens what is inside of a clip, or its text.
fn open(app: &mut App, p: &Project, c: ClipId) {
    let Some(c) = p.seq().clip(c) else { return };
    match &c.source {
        Source::Sequence(s) => app.open_sequence(*s),
        Source::Scene(_) => app.workspace = crate::workspaces::Workspace::Scene3d,
        Source::Text(x) => {
            app.pause();
            if !c.contains(app.playhead) {
                app.seek(c.start + c.duration.scale(0.5).min(x.animation_time));
            }
            app.viewer.edit_text(c.id);
        }
        _ => {}
    }
}

fn click(app: &mut App, seq: &Sequence, v: View, pos: Pos2, h: Hit, mods: egui::Modifiers) {
    match h {
        Hit::Transition(c, e) | Hit::TransitionEnd(c, e) => {
            app.sel = Selection { transition: Some((c, e)), ..Default::default() }
        }
        Hit::Volume(c) if mods.command => {
            // One more point in the line.
            let at = v.t(pos.x).snap_to_frame(seq.settings.fps);
            app.edit("undo.volume", |p| {
                if let Some(c) = p.seq_mut().clip_mut(c) {
                    let k = c.local(at);
                    c.audio.volume_db.toggle_key(k);
                }
            });
        }
        _ => match clip_of(h) {
            Some(c) if mods.command || mods.shift => {
                let all = seq.with_links(&[c]);
                let mut now = app.sel.clips.clone();
                if now.contains(&c) {
                    now.retain(|x| !all.contains(x));
                } else {
                    now.extend(all);
                }
                app.sel = Selection { clips: now, ..Default::default() };
            }
            // Only this one, without what is linked to it.
            Some(c) if mods.alt => app.sel = Selection { clips: vec![c], ..Default::default() },
            Some(c) => app.select(&[c]),
            None => {
                app.sel = Selection::default();
                let t = stick(app, seq, v, v.t(pos.x), &[], false).0;
                app.pause();
                app.seek(t);
            }
        },
    }
}

fn hover(
    app: &App,
    ui: &Ui,
    seq: &Sequence,
    ink: &Painter,
    v: View,
    pos: Pos2,
    h: Hit,
    mods: egui::Modifiers,
) {
    let ctx = ui.ctx();
    match h {
        Hit::Edge(c, e) => {
            ctx.set_cursor_icon(match (mods.command && partner(seq, c, e).is_some(), e) {
                (true, _) => CursorIcon::ResizeColumn,
                (_, Edge::Start) => CursorIcon::ResizeEast,
                _ => CursorIcon::ResizeWest,
            });
            if let Some(r) = app.timeline.rect_of(c) {
                let x = if e == Edge::Start { r.left() + 2.0 } else { r.right() - 2.0 };
                ink.rect_filled(
                    Rect::from_center_size(pos2(x, r.center().y), vec2(4.0, r.height() - 4.0)),
                    2.0,
                    Color32::WHITE,
                );
            }
        }
        Hit::TransitionEnd(..) | Hit::Fade(..) => ctx.set_cursor_icon(CursorIcon::ResizeHorizontal),
        Hit::Volume(c) => {
            ctx.set_cursor_icon(CursorIcon::ResizeVertical);
            if let Some(c) = seq.clip(c) {
                bubble(ui, pos, &db(c.audio.volume_db.at(c.local(v.t(pos.x)))));
            }
        }
        _ => {}
    }
    // Handles of the fades appear when the pointer is over a sound.
    if let Some(c) = clip_of(h).and_then(|c| seq.clip(c))
        && seq.track_of(c.id).is_some_and(|t| t.kind == TrackKind::Audio && !t.locked)
        && let Some(r) = app.timeline.rect_of(c.id)
        && r.width() > 40.0
        && r.height() > 36.0
    {
        let y = r.top() + paint::NAME.min(r.height() * 0.4);
        for (x, e) in [
            (v.x(c.start + c.audio.fade_in).max(r.left() + 7.0), Edge::Start),
            (v.x(c.end() - c.audio.fade_out).min(r.right() - 7.0), Edge::End),
        ] {
            let on = h == Hit::Fade(c.id, e);
            ink.circle(
                pos2(x, y),
                if on { 5.5 } else { 4.5 },
                if on { Color32::WHITE } else { theme::PANEL },
                Stroke::new(1.5, Color32::WHITE),
            );
        }
    }
}

fn db(v: f32) -> String {
    if v <= -59.9 {
        i18n::t("volume.silence").into()
    } else {
        format!("{}{} dB", if v > 0.0 { "+" } else { "" }, i18n::number(v as f64, 1))
    }
}

/// The clips at both sides of a cut: (left, right).
fn partner(seq: &Sequence, c: ClipId, e: Edge) -> Option<(ClipId, ClipId)> {
    let tr = seq.track_of(c)?;
    let i = tr.clips.iter().position(|x| x.id == c)?;
    let (a, b) = if e == Edge::Start {
        (tr.clips.get(i.checked_sub(1)?)?, &tr.clips[i])
    } else {
        (&tr.clips[i], tr.clips.get(i + 1)?)
    };
    (a.end() == b.start).then_some((a.id, b.id))
}

fn blade(
    app: &mut App,
    ui: &Ui,
    seq: &Sequence,
    ink: &Painter,
    area: Rect,
    v: View,
    pos: Pos2,
    h: Hit,
    clicked: bool,
    mods: egui::Modifiers,
) {
    let (t, _) = stick(app, seq, v, v.t(pos.x), &[], true);
    let x = v.x(t);
    ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
    let c = clip_of(h);
    let y = match (mods.shift, c.and_then(|c| app.timeline.rect_of(c))) {
        (true, _) => area.y_range(),
        (_, Some(r)) => r.y_range(),
        _ => return,
    };
    ink.vline(x, y, Stroke::new(1.5, Color32::WHITE));
    ink.text(
        pos2(x + 6.0, y.min + 10.0),
        egui::Align2::LEFT_CENTER,
        theme::icon::SCISSORS,
        theme::regular(13.0),
        Color32::WHITE,
    );
    if !clicked {
        return;
    }
    if mods.shift {
        app.edit("undo.split", |p| p.seq_mut().split_all(t));
    } else if let Some(c) = c {
        app.op("undo.split", |s| s.split(&[c], t));
    }
}

fn begin(app: &mut App, seq: &Sequence, v: View, o: Pos2, mods: egui::Modifiers) {
    if app.tool == Tool::Blade {
        return;
    }
    let at = v.t(o.x);
    let locked = |c: ClipId| seq.track_of(c).is_some_and(|t| t.locked);
    app.timeline.drag = match hit(app, seq, v, o) {
        Hit::Edge(c, edge) => {
            let Some(x) = seq.clip(c) else { return };
            if !app.sel.clips.contains(&c) {
                app.select(&[c]);
            }
            Some(Drag::Trim {
                clip: c,
                edge,
                base: Box::new(seq.clone()),
                grab: at - if edge == Edge::Start { x.start } else { x.end() },
            })
        }
        Hit::Volume(c) => seq.clip(c).map(|x| Drag::Volume {
            clip: c,
            y: o.y,
            base: x.audio.volume_db.clone(),
            near: x.local(at),
        }),
        Hit::Fade(clip, edge) => Some(Drag::Fade { clip, edge }),
        Hit::TransitionEnd(clip, edge) => {
            app.sel = Selection { transition: Some((clip, edge)), ..Default::default() };
            Some(Drag::Transition { clip, edge })
        }
        Hit::Body(c) if locked(c) => {
            app.toasts.info(i18n::t("toast.locked"));
            None
        }
        Hit::Body(c) if mods.command && mods.alt => {
            app.select(&[c]);
            Some(Drag::Slip { clip: c, base: Box::new(seq.clone()), at })
        }
        Hit::Body(c) => {
            if !app.sel.clips.contains(&c) {
                app.select(&[c]);
            }
            // The one in hand leads.
            let ids = std::iter::once(c).chain(app.sel.clips.iter().copied().filter(|x| *x != c)).collect();
            Some(Drag::Move { clip: c, ids, at, copy: mods.alt })
        }
        Hit::Transition(..) => None,
        Hit::Empty => Some(Drag::Marquee {
            at,
            y: o.y - app.timeline.lanes.first().map_or(0.0, |l| l.top),
            keep: if mods.command || mods.shift { app.sel.clips.clone() } else { vec![] },
        }),
    };
}

fn cancel(app: &mut App, d: &Drag) {
    match d {
        Drag::Trim { base, .. } | Drag::Slip { base, .. } => {
            let b = base.clone();
            app.edit_merged("undo.trim", "timeline", |p| *p.seq_mut() = *b);
        }
        Drag::Volume { clip, base, .. } => {
            let (c, b) = (*clip, base.clone());
            app.edit_merged("undo.volume", "timeline", |p| {
                if let Some(c) = p.seq_mut().clip_mut(c) {
                    c.audio.volume_db = b;
                }
            });
        }
        _ => {}
    }
    app.editor.commit();
    app.timeline.drag = None;
}

fn guide(ink: &Painter, area: Rect, x: f32) {
    ink.vline(x, area.y_range(), Stroke::new(1.5, theme::GUIDE));
}
fn seconds(t: Time, fps: FrameRate) -> String {
    format!("{} s", i18n::number(t.secs(), if fps.as_f64() > 50.0 { 3 } else { 2 }))
}
fn signed(t: Time, fps: FrameRate) -> String {
    format!("{}{}", if t.0 > 0 { "+" } else { "" }, seconds(t, fps))
}

fn drag(
    app: &mut App,
    ui: &Ui,
    p: &Project,
    ink: &Painter,
    area: Rect,
    v: View,
    d: Drag,
    pos: Pos2,
    mods: egui::Modifiers,
    done: bool,
) {
    let seq = p.seq();
    let fps = seq.settings.fps;
    match d {
        Drag::Move { clip, ids, at, copy } => {
            shift(app, ui, p, ink, area, v, clip, &ids, at, copy, pos, mods, done)
        }
        Drag::Trim { clip, edge, base, grab } => {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            let Some(old) = base.clip(clip) else { return };
            let from = if edge == Edge::Start { old.start } else { old.end() };
            let pair = partner(&base, clip, edge).filter(|_| mods.command);
            let mut except = base.with_links(&[clip]);
            if let Some((a, b)) = pair {
                except.extend(base.with_links(&[a, b]));
            }
            let (to, stuck) = stick(app, &base, v, v.t(pos.x) - grab, &except, true);
            let ripple = mods.shift;
            let got = app.edit_merged("undo.trim", "timeline", |p| {
                let s = p.seq_mut();
                *s = (*base).clone();
                match pair {
                    Some((a, b)) => commands::roll(s, a, b, to),
                    None => commands::trim_keeping(s, clip, edge, to, ripple),
                }
            });
            match got {
                Ok(g) => {
                    if stuck && g == to && !(ripple && edge == Edge::Start) {
                        guide(ink, area, v.x(to));
                    }
                    let len = app.editor.project().seq().clip(clip).map_or(Time::ZERO, |c| c.duration);
                    // When it cannot go further it says why.
                    let stop = if (g - to).abs() > fps.frame_duration() {
                        format!("  ·  {}", i18n::t("trim.limit"))
                    } else {
                        String::new()
                    };
                    bubble(
                        ui,
                        pos,
                        &format!(
                            "{}  ·  {}{stop}",
                            signed(g - from, fps),
                            tf("trim.length", &[("t", &seconds(len, fps))])
                        ),
                    );
                }
                Err(e) => {
                    if done {
                        app.toasts.error(e.to_string());
                    }
                }
            }
        }
        Drag::Slip { clip, base, at } => {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            let d = (at - v.t(pos.x)).snap_to_frame(fps);
            let r = app.edit_merged("undo.slip", "timeline", |p| {
                let s = p.seq_mut();
                *s = (*base).clone();
                s.slip(clip, d)
            });
            if let Err(e) = r
                && done
            {
                app.toasts.error(e.to_string());
            }
            bubble(ui, pos, &signed(d, fps));
        }
        Drag::Marquee { at, y, keep } => {
            let top = app.timeline.lanes.first().map_or(0.0, |l| l.top);
            let r = Rect::from_two_pos(pos2(v.x(at), y + top), pos);
            ink.rect(
                r,
                3.0,
                theme::ACCENT.gamma_multiply(0.12),
                Stroke::new(1.0, theme::ACCENT),
                StrokeKind::Inside,
            );
            let mut ids = keep.clone();
            for l in &app.timeline.lanes {
                if l.top > r.bottom() || l.top + l.height < r.top() {
                    continue;
                }
                let Some(tr) = seq.track(l.id).filter(|t| !t.locked) else { continue };
                ids.extend(
                    tr.clips
                        .iter()
                        .filter(|c| v.x(c.start) < r.right() && v.x(c.end()) > r.left())
                        .map(|c| c.id),
                );
            }
            app.sel = Selection { clips: seq.with_links(&ids), ..Default::default() };
        }
        Drag::Volume { clip, y, base, near } => {
            let Some(r) = app.timeline.rect_of(clip) else { return };
            let h = r.height() - paint::NAME.min(r.height() * 0.4);
            let start = base.at(near);
            let k = (paint::volume_height(start) + (y - pos.y) / h).clamp(0.0, 1.0);
            let mut now = paint::volume_at(k);
            if now.abs() < 0.7 {
                now = 0.0;
            }
            let (mut a, delta) = (base.clone(), now - start);
            if a.is_animated() {
                // The part between two points moves with both.
                let i = a.keys.partition_point(|k| k.t <= near);
                for j in [i.checked_sub(1), Some(i)].into_iter().flatten() {
                    if let Some(k) = a.keys.get_mut(j) {
                        k.value = (k.value + delta).clamp(-60.0, 12.0);
                    }
                }
            } else {
                a.base = now;
            }
            app.edit_merged("undo.volume", "timeline", |p| {
                if let Some(c) = p.seq_mut().clip_mut(clip) {
                    c.audio.volume_db = a;
                }
            });
            bubble(ui, pos, &db(now));
        }
        Drag::Fade { clip, edge } => {
            let Some(c) = seq.clip(clip) else { return };
            let d = if edge == Edge::Start { v.t(pos.x) - c.start } else { c.end() - v.t(pos.x) };
            let other = if edge == Edge::Start { c.audio.fade_out } else { c.audio.fade_in };
            let d = d.clamp(Time::ZERO, (c.duration - other).max(Time::ZERO)).snap_to_frame(fps);
            app.edit_merged("undo.fade", "timeline", |p| {
                if let Some(c) = p.seq_mut().clip_mut(clip) {
                    if edge == Edge::Start { c.audio.fade_in = d } else { c.audio.fade_out = d }
                }
            });
            bubble(ui, pos, &seconds(d, fps));
        }
        Drag::Transition { clip, edge } => {
            let Some(c) = seq.clip(clip) else { return };
            let one = fps.frame_duration();
            let d = if edge == Edge::Start { v.t(pos.x) - c.start } else { c.end() - v.t(pos.x) }
                .min(c.duration)
                .snap_to_frame(fps)
                .max(one);
            app.edit_merged("undo.transition", "timeline", |p| {
                if let Some(x) = p.seq_mut().clip_mut(clip).and_then(|c| {
                    if edge == Edge::Start { c.transition_in.as_mut() } else { c.transition_out.as_mut() }
                }) {
                    x.duration = d;
                }
            });
            bubble(ui, pos, &seconds(d, fps));
        }
    }
}

fn row_index(r: Row) -> i32 {
    match r {
        Row::Video(i) | Row::Audio(i) => i as i32,
    }
}
fn row_of(k: TrackKind, i: usize) -> Row {
    if k == TrackKind::Video { Row::Video(i) } else { Row::Audio(i) }
}

fn shift(
    app: &mut App,
    ui: &Ui,
    p: &Project,
    ink: &Painter,
    area: Rect,
    v: View,
    clip: ClipId,
    ids: &[ClipId],
    at: Time,
    copy: bool,
    pos: Pos2,
    mods: egui::Modifiers,
    done: bool,
) {
    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    let seq = p.seq();
    let fps = seq.settings.fps;
    let Some(main) = seq.clip(clip) else { return };
    let Some(kind) = seq.track_of(clip).map(|t| t.kind) else { return };
    let rows = |k: TrackKind| if k == TrackKind::Video { &seq.video } else { &seq.audio };
    let mut group: Vec<(ClipId, TrackKind, i32, &Clip)> = vec![];
    for k in [TrackKind::Video, TrackKind::Audio] {
        for (i, t) in rows(k).iter().enumerate() {
            group.extend(t.clips.iter().filter(|c| ids.contains(&c.id)).map(|c| (c.id, k, i as i32, c)));
        }
    }
    let from = group.iter().find(|g| g.0 == clip).map_or(0, |g| g.2);
    // Sound stays with sound: over the other half only time changes.
    let to = match (kind, row_at(app, pos.y)) {
        (TrackKind::Video, Some(r @ Row::Video(_))) | (TrackKind::Audio, Some(r @ Row::Audio(_))) => {
            row_index(r)
        }
        _ => from,
    };
    // What comes along only because it is linked keeps its row.
    let leads =
        |c: &Clip, k: TrackKind| k == kind && (c.id == clip || c.link.is_none() || c.link != main.link);
    let low = group.iter().filter(|x| leads(x.3, x.1)).map(|x| x.2).min().unwrap_or(from);
    let drow = (to - from).max(-low);
    let first = group.iter().map(|x| x.3.start).min().unwrap_or(Time::ZERO);
    let free = (v.t(pos.x) - at).max(-first);
    let edges: Vec<Time> = group.iter().flat_map(|x| [x.3.start + free, x.3.end() + free]).collect();
    let pts = points(app, seq, if copy { &[] } else { ids }, true);
    let glue = if app.settings.snapping { snap(&edges, &pts, v.span(GLUE)) } else { None };
    let mut dt = glue
        .map_or_else(|| (main.start + free).snap_to_frame(fps) - main.start, |(d, _)| free + d)
        .max(-first);
    let insert = mods.command && !copy;
    if insert {
        // Goes between clips: the cut nearest to the pointer in that row.
        let t = v.t(pos.x);
        if let Some(tr) = rows(kind).get((from + drow) as usize) {
            let cut = tr
                .clips
                .iter()
                .filter(|c| !ids.contains(&c.id))
                .flat_map(|c| [c.start, c.end()])
                .chain([Time::ZERO])
                .min_by_key(|c| (*c - t).abs());
            if let Some(c) = cut {
                dt = c - first;
            }
        }
        insertion(ink, area, v.x(first + dt));
    } else if let Some((_, to)) = glue {
        guide(ink, area, v.x(to));
    }
    let top = group.iter().filter(|x| leads(x.3, x.1)).map(|x| x.2).max().unwrap_or(from) + drow;
    if top as usize >= rows(kind).len() {
        let r = row_of(kind, rows(kind).len());
        paint::new_row(ink, row_rect(app, r, area), r);
    }
    for (_, k, i, c) in &group {
        let i = if leads(c, *k) { i + drow } else { *i } as usize;
        let rr = row_rect(app, row_of(*k, i), area);
        let locked = rows(*k).get(i).is_some_and(|t| t.locked);
        let r = Rect::from_min_max(
            pos2(v.x(c.start + dt), rr.top() + 1.0),
            pos2(v.x(c.end() + dt).max(v.x(c.start + dt) + 2.0), rr.bottom() - 1.0),
        );
        paint::ghost(ink, r, &c.name, Kind::of(p, c, *k).color(), locked);
    }
    bubble(ui, pos, &format!("{}  ·  {}", (main.start + dt).timecode(fps), signed(dt, fps)));
    if !done || (dt == Time::ZERO && drow == 0) {
        return;
    }
    let lead: Vec<ClipId> = std::iter::once(clip)
        .chain(group.iter().filter(|x| x.0 != clip && leads(x.3, x.1)).map(|x| x.0))
        .collect();
    let others: Vec<ClipId> = ids.iter().copied().filter(|i| !lead.contains(i)).collect();
    let r = app.op(if copy { "undo.duplicate" } else { "undo.move" }, |s| {
        while (if kind == TrackKind::Video { s.video.len() } else { s.audio.len() }) as i32 <= top {
            s.add_track(kind);
        }
        if copy {
            return copy_moved(s, &lead, &others, dt, drow).map(Some);
        }
        if insert {
            return commands::move_inserting(s, &lead, first + dt, drow).map(|_| None);
        }
        // Links bring the rest. The ones that are not linked come by themselves.
        let linked = s.with_links(&lead);
        let all: Vec<ClipId> =
            lead.iter().chain(others.iter().filter(|o| !linked.contains(o))).copied().collect();
        s.move_clips(&all, dt, drow).map(|_| None)
    });
    if let Some(Some(new)) = r {
        app.select(&new);
    }
}

/// Copies of some clips at another place. The ones in `others` stay in their rows.
fn copy_moved(
    s: &mut Sequence,
    lead: &[ClipId],
    others: &[ClipId],
    dt: Time,
    drow: i32,
) -> Result<Vec<ClipId>, ops::OpError> {
    let all: Vec<ClipId> = lead.iter().chain(others).copied().collect();
    let first = s.clips().filter(|c| all.contains(&c.id)).map(|c| c.start).min().unwrap_or(Time::ZERO);
    let mut out = vec![];
    for (tr, mut c) in s.copy(&all) {
        c.start += first;
        let (kind, row, source) = [(TrackKind::Video, &s.video), (TrackKind::Audio, &s.audio)]
            .into_iter()
            .find_map(|(k, l)| {
                l.iter()
                    .position(|t| t.id == tr)
                    .map(|i| (k, i, l[i].clips.iter().find(|x| x.start == c.start).map(|x| x.id)))
            })
            .ok_or(ops::OpError::NotFound)?;
        let list = if kind == TrackKind::Video { &s.video } else { &s.audio };
        let row =
            if source.is_some_and(|i| lead.contains(&i)) { (row as i32 + drow).max(0) as usize } else { row };
        c.start += dt;
        out.push((list.get(row).map(|t| t.id).ok_or(ops::OpError::NoRoom)?, c));
    }
    out.into_iter().map(|(t, c)| s.place(t, c, ops::PlaceMode::Overwrite)).collect()
}

/// Mark of "it goes between these two".
fn insertion(ink: &Painter, area: Rect, x: f32) {
    ink.vline(x, area.y_range(), Stroke::new(3.0, theme::ACCENT));
    for (y, d) in [(area.top() + 2.0, 1.0), (area.bottom() - 2.0, -1.0)] {
        ink.add(egui::Shape::convex_polygon(
            vec![pos2(x - 7.0, y), pos2(x + 7.0, y), pos2(x, y + 8.0 * d)],
            theme::ACCENT,
            Stroke::NONE,
        ));
    }
}

/// Things that come from the left panel or from other programs. Returns whether something is over the clips.
fn external(
    app: &mut App,
    ui: &Ui,
    p: &Project,
    ink: &Painter,
    area: Rect,
    v: View,
    mods: egui::Modifiers,
) -> bool {
    let Some(pos) = ui.ctx().pointer_latest_pos() else { return false };
    let seq = p.seq();
    let inside = area.contains(pos);
    let (hovering, dropped) =
        ui.input(|i| (!i.raw.hovered_files.is_empty(), !i.raw.dropped_files.is_empty()));
    if (hovering || dropped) && inside {
        let (t, _) = stick(app, seq, v, v.t(pos.x), &[], true);
        guide(ink, area, v.x(t));
        if dropped {
            let files = ui
                .ctx()
                .input_mut(|i| std::mem::take(&mut i.raw.dropped_files))
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect();
            let row = row_at(app, pos.y);
            app.take_files(ui.ctx(), files, Some(Spot { time: t, row, insert: mods.command }));
        }
        return true;
    }
    let Some(item) = DragAndDrop::payload::<Item>(ui.ctx()) else { return false };
    if !inside {
        return true;
    }
    let release = ui.input(|i| i.pointer.any_released());
    edge_scroll(app, ui, pos, area);
    match &*item {
        Item::Effect(id) => {
            let under = clip_of(hit(app, seq, v, pos));
            if let Some(c) = under
                && let Some(r) = app.timeline.rect_of(c)
            {
                ink.rect(
                    r,
                    6.0,
                    theme::ACCENT.gamma_multiply(0.25),
                    Stroke::new(2.5, theme::ACCENT),
                    StrokeKind::Inside,
                );
            }
            if release && let Some(c) = under {
                if !app.sel.clips.contains(&c) {
                    app.select(&[c]);
                }
                app.add_effect(id);
            }
        }
        Item::Transition(k) => {
            let spot = nearest_edge(app, seq, v, pos);
            if let Some((c, e)) = spot
                && let Some(r) = app.timeline.rect_of(c)
            {
                let x = if e == Edge::Start { r.left() } else { r.right() };
                ink.rect(
                    Rect::from_center_size(pos2(x, r.center().y), vec2(34.0, r.height())),
                    6.0,
                    theme::ACCENT.gamma_multiply(0.4),
                    Stroke::new(2.0, theme::ACCENT),
                    StrokeKind::Inside,
                );
            }
            if release && spot.is_some() {
                app.add_transition(*k, spot);
            }
        }
        _ => {
            let (len, name, kind) = about(p, &item);
            let video = kind != Kind::Audio;
            let raw = v.t(pos.x);
            let glue = if app.settings.snapping {
                snap(&[raw, raw + len], &points(app, seq, &[], true), v.span(GLUE))
            } else {
                None
            };
            let mut t = glue.map_or(raw.snap_to_frame(seq.settings.fps), |(d, _)| raw + d).max(Time::ZERO);
            let row = row_at(app, pos.y).filter(|r| matches!(r, Row::Video(_)) == video);
            let insert = mods.command;
            if insert {
                let tr = match row {
                    Some(Row::Video(i)) => seq.video.get(i),
                    Some(Row::Audio(i)) => seq.audio.get(i),
                    None => None,
                };
                let cut = tr.and_then(|k| {
                    k.clips
                        .iter()
                        .flat_map(|c| [c.start, c.end()])
                        .filter(|c| (*c - raw).abs() < v.span(24.0))
                        .min_by_key(|c| (*c - raw).abs())
                });
                if let Some(c) = cut {
                    t = c;
                }
                insertion(ink, area, v.x(t));
            } else if let Some((_, to)) = glue {
                guide(ink, area, v.x(to));
            }
            let show = row.unwrap_or(if video { Row::Video(0) } else { Row::Audio(0) });
            let rr = row_rect(app, show, area);
            if !app.timeline.lanes.iter().any(|l| l.row == show) {
                paint::new_row(ink, rr, show);
            }
            paint::ghost(
                ink,
                Rect::from_min_max(
                    pos2(v.x(t), rr.top() + 1.0),
                    pos2(v.x(t + len).max(v.x(t) + 3.0), rr.bottom() - 1.0),
                ),
                &name,
                kind.color(),
                false,
            );
            if release {
                app.place(&item, Spot { time: t, row, insert });
            }
        }
    }
    if release {
        DragAndDrop::clear_payload(ui.ctx());
    }
    true
}

/// Length, name and kind of something that is going to be dropped.
fn about(p: &Project, item: &Item) -> (Time, String, Kind) {
    match item {
        Item::Media(ids) => {
            let list: Vec<&MediaItem> = ids.iter().filter_map(|i| p.media(*i)).collect();
            let len = list.iter().fold(Time::ZERO, |a, m| {
                a + if m.info.duration.0 > 0 { m.info.duration } else { Time::from_secs(5.0) }
            });
            (
                len,
                list.first().map(|m| m.name.clone()).unwrap_or_default(),
                list.first().map_or(Kind::Video, |m| Kind::of_media(m.kind)),
            )
        }
        Item::Text(i) => (
            Time::from_secs(4.0),
            crate::library::texts().get(*i).map(|x| x.name.to_owned()).unwrap_or_default(),
            Kind::Text,
        ),
        Item::Element(e) => (
            Time::from_secs(5.0),
            e.name().into(),
            match e {
                Element::Scene => Kind::Scene,
                Element::Adjustment => Kind::Adjustment,
                _ => Kind::Shape,
            },
        ),
        Item::Effect(_) | Item::Transition(_) => (Time::ZERO, String::new(), Kind::Video),
    }
}

/// Closest end of a clip in the row under the pointer, for transitions.
fn nearest_edge(app: &App, seq: &Sequence, v: View, pos: Pos2) -> Option<(ClipId, Edge)> {
    let tr = seq.track(lane_at(app, pos.y)?.id).filter(|t| t.kind == TrackKind::Video && !t.locked)?;
    tr.clips
        .iter()
        .filter(|c| v.x(c.start) < pos.x + 40.0 && v.x(c.end()) > pos.x - 40.0)
        .flat_map(|c| [(c.id, Edge::Start, v.x(c.start)), (c.id, Edge::End, v.x(c.end()))])
        .min_by(|a, b| (a.2 - pos.x).abs().total_cmp(&(b.2 - pos.x).abs()))
        .map(|x| (x.0, x.1))
}
