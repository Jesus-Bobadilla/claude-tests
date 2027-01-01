//! Menus of the right button.
use crate::{
    app::{App, Row, Tool},
    commands,
    dialogs::Dialog,
    i18n::t,
    library,
    shortcuts::Command,
    theme::icon,
    widgets::{menu_danger, menu_item, submenu},
};
use egui::Ui;
use ve_core::{ops::Edge, *};

/// What was under the pointer when the menu opened.
#[derive(Clone, Copy, Default, Debug)]
pub struct Target {
    pub clip: Option<ClipId>,
    pub edge: Option<(ClipId, Edge)>,
    pub time: Time,
    pub row: Option<Row>,
}

fn command(app: &mut App, ui: &mut Ui, ic: &str, c: Command) {
    if menu_item(ui, ic, c.name(), &app.keys.short(c)).clicked() {
        app.run(&ui.ctx().clone(), c);
        ui.close();
    }
}

/// Menu over the clips and the empty space.
pub(super) fn area(app: &mut App, ui: &mut Ui) {
    let at = app.timeline.target;
    if let Some((c, e)) = at.edge {
        transition(app, ui, c, e);
    } else if let Some(c) = at.clip {
        clip(app, ui, c, at.time);
    } else {
        empty(app, ui, at);
    }
}

fn transition(app: &mut App, ui: &mut Ui, c: ClipId, e: Edge) {
    submenu(ui, icon::SWAP, t("menu.transition"), |ui| {
        for k in TransitionKind::ALL {
            if menu_item(ui, "", library::transition_name(k), "").clicked() {
                app.add_transition(k, Some((c, e)));
                ui.close();
            }
        }
    });
    if menu_danger(ui, icon::TRASH, t("menu.remove_transition"), &app.keys.short(Command::Delete)).clicked() {
        app.sel = Default::default();
        app.sel.transition = Some((c, e));
        app.delete(false);
        ui.close();
    }
}

fn clip(app: &mut App, ui: &mut Ui, id: ClipId, time: Time) {
    let p = app.editor.snapshot();
    let s = p.seq();
    let Some(c) = s.clip(id) else { return };
    let video = s.track_of(id).is_some_and(|t| t.kind == TrackKind::Video);
    let timed = matches!(c.source, Source::Media(_) | Source::Sequence(_)) && !c.is_still();
    if menu_item(ui, icon::KNIFE, t("menu.split_here"), "").clicked() {
        app.op("undo.split", |s| s.split(&[id], time));
        ui.close();
    }
    command(app, ui, icon::COPY, Command::Copy);
    command(app, ui, icon::SCISSORS, Command::Cut);
    command(app, ui, icon::COPY_SIMPLE, Command::Duplicate);
    if !app.clipboard.is_empty() {
        command(app, ui, icon::PAINT_ROLLER, Command::PasteAttributes);
    }
    ui.separator();
    if timed {
        let now = c.speed.at(Time::ZERO);
        submenu(ui, icon::GAUGE, t("menu.speed"), |ui| {
            for v in [0.25, 0.5, 1.0, 1.5, 2.0, 4.0] {
                if menu_item(
                    ui,
                    if now == v && !c.speed.is_animated() { icon::CHECK } else { "" },
                    &format!("{}×", crate::i18n::number(v, 2)),
                    "",
                )
                .clicked()
                {
                    app.set_speed(v);
                    ui.close();
                }
            }
            if menu_item(ui, "", t("menu.speed.custom"), "").clicked() {
                app.dialog = Some(Dialog::Speed(now as f32 * 100.0));
                ui.close();
            }
            ui.separator();
            for r in commands::Ramp::ALL {
                if menu_item(ui, icon::CHART_LINE_UP, r.name(), "").clicked() {
                    app.set_ramp(r);
                    ui.close();
                }
            }
        });
        if menu_item(ui, icon::REWIND, t("menu.reverse"), "").clicked() {
            app.reverse();
            ui.close();
        }
        if video {
            command(app, ui, icon::SNOWFLAKE, Command::Freeze);
        }
    }
    if video {
        submenu(ui, icon::SWAP, t("menu.transition"), |ui| {
            for k in TransitionKind::ALL {
                if menu_item(ui, "", library::transition_name(k), "").clicked() {
                    app.add_transition(k, Some((id, Edge::Start)));
                    ui.close();
                }
            }
        });
    }
    if c.link.is_some() {
        if menu_item(ui, icon::MUSIC_NOTES_SIMPLE, t("menu.detach"), &app.keys.short(Command::Link)).clicked()
        {
            app.detach_audio();
            ui.close();
        }
    } else if app.sel.clips.len() > 1
        && menu_item(ui, icon::LINK, t("menu.link"), &app.keys.short(Command::Link)).clicked()
    {
        app.toggle_link();
        ui.close();
    }
    command(app, ui, icon::STACK, Command::Compound);
    if let Source::Sequence(q) = c.source
        && menu_item(ui, icon::ARROW_SQUARE_OUT, t("menu.open_compound"), "").clicked()
    {
        app.open_sequence(q);
        ui.close();
    }
    ui.separator();
    if menu_item(
        ui,
        if c.enabled { icon::EYE_SLASH } else { icon::EYE },
        t(if c.enabled { "menu.disable" } else { "menu.enable" }),
        "",
    )
    .clicked()
    {
        let (on, ids) = (!c.enabled, app.sel.clips.clone());
        app.edit("undo.enable", |p| {
            for i in &ids {
                if let Some(c) = p.seq_mut().clip_mut(*i) {
                    c.enabled = on;
                }
            }
        });
        ui.close();
    }
    if menu_item(ui, icon::PENCIL_SIMPLE, t("menu.rename"), "").clicked() {
        app.dialog = Some(Dialog::RenameClip(id, c.name.clone()));
        ui.close();
    }
    ui.separator();
    for (k, i) in [(Command::Delete, icon::TRASH), (Command::RippleDelete, icon::ARROWS_IN_LINE_HORIZONTAL)] {
        if menu_danger(ui, i, k.name(), &app.keys.short(k)).clicked() {
            app.run(&ui.ctx().clone(), k);
            ui.close();
        }
    }
}

fn empty(app: &mut App, ui: &mut Ui, at: Target) {
    if !app.clipboard.is_empty()
        && menu_item(ui, icon::CLIPBOARD_TEXT, t("menu.paste_here"), &app.keys.short(Command::Paste))
            .clicked()
    {
        app.seek(at.time);
        app.paste();
        ui.close();
    }
    let p = app.editor.snapshot();
    let tr = match at.row {
        Some(Row::Video(i)) => p.seq().video.get(i),
        Some(Row::Audio(i)) => p.seq().audio.get(i),
        None => None,
    };
    if let Some(tr) = tr
        && let Some(next) = tr.clips.iter().find(|c| c.start > at.time)
        && menu_item(ui, icon::ARROWS_IN_LINE_HORIZONTAL, t("menu.close_gap"), "").clicked()
    {
        let from = tr.clips.iter().rev().find(|c| c.end() <= at.time).map_or(Time::ZERO, |c| c.end());
        let (to, before) = (next.start, app.editor.revision());
        app.edit("undo.close_gap", |p| p.seq_mut().close_gap(from, to));
        if app.editor.revision() == before {
            app.toasts.info(t("toast.gap_busy"));
        }
        ui.close();
    }
    command(app, ui, icon::SELECTION_ALL, Command::SelectAll);
    if app.tool == Tool::Blade {
        command(app, ui, icon::CURSOR, Command::SelectTool);
    } else {
        command(app, ui, icon::KNIFE, Command::BladeTool);
    }
    ui.separator();
    for (k, ic, n) in [
        (TrackKind::Video, icon::FILM_STRIP, "track.new_video"),
        (TrackKind::Audio, icon::MUSIC_NOTES, "track.new_audio"),
    ] {
        if k == TrackKind::Video && app.timeline.audio_only {
            continue;
        }
        if menu_item(ui, ic, t(n), "").clicked() {
            app.edit("undo.track", |p| p.seq_mut().add_track(k));
            ui.close();
        }
    }
    command(app, ui, icon::ARROWS_OUT_LINE_HORIZONTAL, Command::ZoomFit);
}

/// Menu of a track name.
pub(super) fn track(app: &mut App, ui: &mut Ui, tr: &Track) {
    let id = tr.id;
    if menu_item(ui, icon::PENCIL_SIMPLE, t("menu.rename"), "").clicked() {
        app.timeline.renaming = Some((id, tr.name.clone()));
        ui.close();
    }
    for (up, ic, n) in [(true, icon::ARROW_UP, "track.up"), (false, icon::ARROW_DOWN, "track.down")] {
        if menu_item(ui, ic, t(n), "").clicked() {
            app.edit("undo.track", |p| p.seq_mut().move_track(id, up));
            ui.close();
        }
    }
    if menu_item(ui, icon::SELECTION_ALL, t("track.select"), "").clicked() {
        let ids: Vec<_> = tr.clips.iter().map(|c| c.id).collect();
        app.select(&ids);
        ui.close();
    }
    ui.separator();
    if menu_danger(ui, icon::TRASH, t("track.remove"), "").clicked() {
        if !app.edit("undo.track", |p| p.seq_mut().remove_track(id)) {
            app.toasts.info(t("toast.last_track"));
        }
        ui.close();
    }
}

/// Menu of the ruler.
pub(super) fn ruler(app: &mut App, ui: &mut Ui) {
    for (c, i) in [
        (Command::MarkIn, icon::ARROW_LINE_RIGHT),
        (Command::MarkOut, icon::ARROW_LINE_LEFT),
        (Command::ClearRange, icon::X),
        (Command::ToggleLoop, icon::REPEAT),
        (Command::AddMarker, icon::MAP_PIN),
    ] {
        command(app, ui, i, c);
    }
}
