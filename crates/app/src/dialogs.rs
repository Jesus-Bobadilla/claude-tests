//! Windows that ask something before going on.
use crate::{
    app::App,
    files::{self, Recovery},
    i18n::{self, t, tf},
    picker::{Purpose, Request},
    shortcuts::{self, Command, Group},
    theme::{self, icon},
    widgets,
};
use egui::{Align, Key, KeyboardShortcut, Layout, Modal, RichText, ScrollArea, Ui, vec2};
use std::path::PathBuf;
use ve_core::*;

/// What waits for the answer about unsaved changes.
#[derive(Clone, PartialEq, Debug)]
pub enum After {
    Quit,
    New,
    /// A project file, or the system dialog to choose one.
    Open(Option<PathBuf>),
}

/// State of the preferences window.
#[derive(Clone, Default, Debug)]
pub struct Preferences {
    search: String,
    /// Command waiting for a key.
    waiting: Option<Command>,
}

/// The window that is open.
#[derive(Clone, Debug)]
pub enum Dialog {
    /// There are changes that are not saved.
    Unsaved(After),
    /// A video is being written.
    Exporting,
    /// The last session did not end well.
    Recover(Recovery),
    /// Some files are not where they were.
    Missing,
    Settings(Preferences),
    /// List of keys.
    Shortcuts,
    /// The files are used in a timeline or in a 3D scene.
    RemoveMedia {
        ids: Vec<MediaId>,
        /// Clips with them.
        used: usize,
        /// 3D scenes with them.
        scenes: usize,
    },
    /// There is another project with that name, which the system dialog did not see.
    Overwrite(PathBuf),
    /// Speed of the selected clips, in percent.
    Speed(f32),
    RenameClip(ClipId, String),
}

/// Draws the open window, if any.
pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(d) = app.dialog.take() else { return };
    let m = Modal::new(egui::Id::unique("dialog")).frame(
        egui::Frame::new()
            .fill(theme::PANEL)
            .corner_radius(14)
            .inner_margin(22)
            .stroke(egui::Stroke::new(1.0, theme::BORDER)),
    );
    let r = m.show(ctx, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        match d.clone() {
            Dialog::Unsaved(a) => unsaved(app, ui, a),
            Dialog::Exporting => exporting(app, ui),
            Dialog::Recover(r) => recover(app, ui, &r),
            Dialog::Missing => missing(app, ui),
            Dialog::Settings(s) => settings(app, ui, s),
            Dialog::Shortcuts => sheet(app, ui),
            Dialog::RemoveMedia { ids, used, scenes } => remove(app, ui, ids, used, scenes),
            Dialog::Overwrite(p) => overwrite(app, ui, &p),
            Dialog::Speed(v) => speed(app, ui, v),
            Dialog::RenameClip(id, s) => rename(app, ui, id, s),
        }
    });
    // Each window puts itself back to stay open.
    if r.should_close() && !matches!(d, Dialog::Recover(_)) {
        app.dialog = None;
        if matches!(d, Dialog::Overwrite(_)) {
            app.files.after_save = None;
        }
    }
}

fn title(ui: &mut Ui, s: &str) {
    ui.label(RichText::new(s).font(theme::semibold(18.0)));
}
fn text(ui: &mut Ui, s: &str) {
    ui.label(RichText::new(s).color(theme::TEXT_DIM));
}
/// Buttons at the bottom right, the main one last.
fn buttons(ui: &mut Ui, f: impl FnOnce(&mut Ui)) {
    ui.add_space(10.0);
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 36.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            f(ui)
        },
    );
}
fn enter(ui: &Ui) -> bool {
    ui.input(|i| i.key_pressed(Key::Enter))
}

fn unsaved(app: &mut App, ui: &mut Ui, a: After) {
    ui.set_width(430.0);
    title(ui, t("unsaved.title"));
    text(ui, &tf("unsaved.text", &[("name", &app.editor.project().name)]));
    app.dialog = Some(Dialog::Unsaved(a.clone()));
    buttons(ui, |ui| {
        if widgets::primary(ui, t("unsaved.save")).clicked() || enter(ui) {
            app.dialog = None;
            app.files.after_save = Some(a.clone());
            app.save(&ui.ctx().clone());
        }
        if widgets::secondary(ui, t("unsaved.discard")).clicked() {
            app.dialog = None;
            app.proceed(&ui.ctx().clone(), a);
        }
        if widgets::secondary(ui, t("cancel")).clicked() {
            app.dialog = None;
        }
    });
}

fn exporting(app: &mut App, ui: &mut Ui) {
    ui.set_width(430.0);
    title(ui, t("exporting.title"));
    text(ui, t("exporting.text"));
    app.dialog = Some(Dialog::Exporting);
    buttons(ui, |ui| {
        if widgets::primary(ui, t("exporting.wait")).clicked() || enter(ui) {
            app.dialog = None;
        }
        if widgets::secondary(ui, t("exporting.close")).clicked() {
            app.dialog = None;
            app.guard(&ui.ctx().clone(), After::Quit);
        }
    });
}

fn recover(app: &mut App, ui: &mut Ui, r: &Recovery) {
    ui.set_width(450.0);
    title(ui, t("recover.title"));
    let ago = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
        .saturating_sub(r.when)
        / 60;
    let ago = if ago < 60 {
        tf("recover.minutes", &[("n", &ago.max(1).to_string())])
    } else if ago < 60 * 48 {
        tf("recover.hours", &[("n", &(ago / 60).to_string())])
    } else {
        tf("recover.days", &[("n", &(ago / 1440).to_string())])
    };
    text(ui, &tf("recover.text", &[("name", &r.name), ("ago", &ago)]));
    app.dialog = Some(Dialog::Recover(r.clone()));
    buttons(ui, |ui| {
        if widgets::primary(ui, t("recover.yes")).clicked() || enter(ui) {
            app.dialog = None;
            app.recover(r);
        }
        if widgets::secondary(ui, t("recover.no")).clicked() {
            app.dialog = None;
            files::discard(r);
        }
    });
}

fn missing(app: &mut App, ui: &mut Ui) {
    ui.set_width(560.0);
    let p = app.editor.snapshot();
    let list = io::missing_media(&p);
    title(ui, t("missing.title"));
    let searching = app.files.is_searching();
    if searching {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(16.0).color(theme::ACCENT));
            text(ui, t("missing.searching"));
        });
    } else {
        text(ui, t("missing.text"));
    }
    ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
        for m in list.iter().filter_map(|i| p.media(*i)) {
            egui::Frame::new().fill(theme::SUNKEN).corner_radius(8).inner_margin(10).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::LINK_BREAK).size(18.0).color(theme::DANGER));
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width() - 130.0);
                        ui.label(RichText::new(&m.name).font(theme::medium(13.0)));
                        ui.add(
                            egui::Label::new(
                                RichText::new(m.path.display().to_string())
                                    .size(11.0)
                                    .color(theme::TEXT_FAINT),
                            )
                            .truncate(),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(t("missing.choose")).clicked() {
                            app.picker.open(
                                ui.ctx(),
                                Purpose::Relink(m.id),
                                Request {
                                    title: tf("picker.relink", &[("name", &m.name)]),
                                    ..Default::default()
                                },
                            );
                        }
                    });
                })
            });
        }
    });
    app.dialog = if list.is_empty() { None } else { Some(Dialog::Missing) };
    buttons(ui, |ui| {
        if ui.add_enabled_ui(!searching, |ui| widgets::primary(ui, t("missing.search"))).inner.clicked() {
            app.picker.open(
                ui.ctx(),
                Purpose::SearchMissing,
                Request { title: t("picker.folder").into(), ..Default::default() },
            );
        }
        if widgets::secondary(ui, t("missing.later")).clicked() {
            app.dialog = None;
        }
    });
}

fn overwrite(app: &mut App, ui: &mut Ui, path: &std::path::Path) {
    ui.set_width(430.0);
    title(ui, t("overwrite.title"));
    text(ui, &tf("overwrite.text", &[("name", &path.file_name().unwrap_or_default().to_string_lossy())]));
    app.dialog = Some(Dialog::Overwrite(path.into()));
    buttons(ui, |ui| {
        if widgets::primary(ui, t("overwrite.other")).clicked() || enter(ui) {
            app.dialog = None;
            app.ask_save(&ui.ctx().clone());
        }
        if widgets::secondary(ui, t("overwrite.yes")).clicked() {
            app.dialog = None;
            app.save_to(&ui.ctx().clone(), path);
        }
        if widgets::secondary(ui, t("cancel")).clicked() {
            app.dialog = None;
            app.files.after_save = None;
        }
    });
}

fn remove(app: &mut App, ui: &mut Ui, ids: Vec<MediaId>, used: usize, scenes: usize) {
    ui.set_width(430.0);
    title(ui, t("remove.title"));
    if used > 0 {
        text(ui, &tf("remove.text", &[("n", &used.to_string())]));
    }
    if scenes > 0 {
        text(ui, &tf("remove.scenes", &[("n", &scenes.to_string())]));
    }
    text(ui, t("remove.file"));
    app.dialog = Some(Dialog::RemoveMedia { ids: ids.clone(), used, scenes });
    buttons(ui, |ui| {
        if widgets::primary(ui, t("remove.yes")).clicked() || enter(ui) {
            app.dialog = None;
            app.remove_media(&ids);
        }
        if widgets::secondary(ui, t("cancel")).clicked() {
            app.dialog = None;
        }
    });
}

fn speed(app: &mut App, ui: &mut Ui, mut v: f32) {
    ui.set_width(340.0);
    title(ui, t("speed.title"));
    text(ui, t("speed.text"));
    let r = ui.add_sized(
        vec2(ui.available_width(), 36.0),
        egui::DragValue::new(&mut v)
            .range(-2000.0..=2000.0)
            .speed(1.0)
            .suffix(" %")
            .custom_formatter(|n, _| i18n::number(n, 0))
            .custom_parser(|s| i18n::parse_number(s.trim_end_matches('%'))),
    );
    app.dialog = Some(Dialog::Speed(v));
    let typed = r.lost_focus() && enter(ui);
    buttons(ui, |ui| {
        if (widgets::primary(ui, t("apply")).clicked() || typed) && v.abs() >= 1.0 {
            app.dialog = None;
            app.set_speed(v as f64 / 100.0);
        }
        if widgets::secondary(ui, t("cancel")).clicked() {
            app.dialog = None;
        }
    });
}

fn rename(app: &mut App, ui: &mut Ui, id: ClipId, mut s: String) {
    ui.set_width(360.0);
    title(ui, t("rename.title"));
    let first = ui.memory(|m| m.focused().is_none());
    let r =
        ui.add(egui::TextEdit::singleline(&mut s).desired_width(f32::INFINITY).margin(egui::Margin::same(9)));
    if first {
        r.request_focus();
    }
    app.dialog = Some(Dialog::RenameClip(id, s.clone()));
    let ok = r.lost_focus() && enter(ui);
    buttons(ui, |ui| {
        if widgets::primary(ui, t("apply")).clicked() || ok {
            app.dialog = None;
            let s = s.trim().to_owned();
            if !s.is_empty() {
                app.edit("undo.rename", |p| {
                    if let Some(c) = p.seq_mut().clip_mut(id) {
                        c.name = s;
                    }
                });
            }
        }
        if widgets::secondary(ui, t("cancel")).clicked() {
            app.dialog = None;
        }
    });
}

/// Keys drawn as small caps.
fn caps(ui: &mut Ui, s: &str, hot: bool) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(s).font(theme::medium(12.0)).color(if hot {
            theme::ON_ACCENT
        } else {
            theme::TEXT
        }))
        .fill(if hot { theme::ACCENT } else { theme::RAISED_2 })
        .corner_radius(5)
        .min_size(vec2(26.0, 22.0)),
    )
}

fn sheet(app: &mut App, ui: &mut Ui) {
    let size = ui.ctx().content_rect().size();
    ui.set_width((size.x - 120.0).min(1080.0));
    ui.horizontal(|ui| {
        title(ui, t("shortcuts.title"));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::icon_button(ui, icon::X, t("close")).clicked() {
                app.dialog = None;
            } else {
                app.dialog = Some(Dialog::Shortcuts);
            }
            if ui.button(format!("{}  {}", icon::PENCIL_SIMPLE, t("shortcuts.change"))).clicked() {
                app.dialog = Some(Dialog::Settings(Default::default()));
            }
        });
    });
    ScrollArea::vertical().max_height(size.y - 190.0).min_scrolled_height(size.y - 190.0).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 26.0;
        ui.columns(4, |cols| {
            for (ui, g) in cols.iter_mut().zip(Group::ALL) {
                ui.label(RichText::new(g.name()).font(theme::semibold(13.5)).color(theme::ACCENT));
                ui.spacing_mut().item_spacing.y = 3.0;
                for c in Command::ALL.iter().filter(|c| c.group() == g) {
                    ui.horizontal(|ui| {
                        ui.set_min_height(24.0);
                        let k = app.keys.short(*c);
                        let w = ui.available_width();
                        ui.allocate_ui_with_layout(
                            vec2(w - 84.0, 24.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.set_width(w - 84.0);
                                ui.add(egui::Label::new(RichText::new(c.name()).size(12.5)).truncate())
                                    .on_hover_text(app.keys.tip(*c));
                            },
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(if k.is_empty() { "—".into() } else { k })
                                    .font(theme::medium(12.0))
                                    .color(theme::TEXT_DIM),
                            )
                        });
                    });
                }
                if g == Group::Timeline {
                    ui.add_space(6.0);
                    for k in [
                        "mouse.zoom",
                        "mouse.ripple",
                        "mouse.roll",
                        "mouse.insert",
                        "mouse.copy",
                        "mouse.slip",
                    ] {
                        ui.label(
                            RichText::new(tf(k, &[("cmd", crate::panels::timeline::CMD)]))
                                .size(12.0)
                                .color(theme::TEXT_FAINT),
                        );
                    }
                }
            }
        })
    });
}

fn settings(app: &mut App, ui: &mut Ui, mut s: Preferences) {
    let size = ui.ctx().content_rect().size();
    ui.set_width(600.0_f32.min(size.x - 80.0));
    title(ui, t("settings.title"));
    for (k, get) in [
        ("settings.autosave", (|s| &mut s.autosave) as fn(&mut crate::settings::Settings) -> &mut bool),
        ("settings.snapping", |s| &mut s.snapping),
        ("settings.safe_area", |s| &mut s.safe_area),
        ("settings.chip", |s| &mut s.chip_decoding),
    ] {
        let on = *get(&mut app.settings);
        let mut r = widgets::switch(ui, t(k), on);
        if k == "settings.chip" {
            r = r.on_hover_text(t("settings.chip.tip"));
        }
        if r.clicked() {
            *get(&mut app.settings) = !on;
            app.engine.use_hardware(app.settings.chip_decoding);
            app.save_settings();
        }
    }
    ui.add_space(6.0);
    ui.label(RichText::new(t("settings.shortcuts")).font(theme::semibold(14.0)));
    text(ui, t("settings.shortcuts.hint"));
    if s.waiting.is_none() {
        widgets::search(ui, &mut s.search, t("settings.search"));
    }
    if let Some(c) = s.waiting {
        // The next key is the new one. Escape leaves it as it was.
        let key = ui.input_mut(|i| {
            let k = i.events.iter().find_map(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } => {
                    Some(KeyboardShortcut::new(*modifiers, *key))
                }
                egui::Event::Copy => Some(KeyboardShortcut::new(i.modifiers, Key::C)),
                egui::Event::Cut => Some(KeyboardShortcut::new(i.modifiers, Key::X)),
                egui::Event::Paste(_) => Some(KeyboardShortcut::new(i.modifiers, Key::V)),
                _ => None,
            });
            if k.is_some() {
                i.events.clear();
            }
            k
        });
        if let Some(k) = key {
            s.waiting = None;
            if k.logical_key != Key::Escape {
                if let Some(o) = app.keys.assign(c, k) {
                    app.toasts
                        .info(tf("settings.taken", &[("key", &shortcuts::show(&k)), ("other", o.name())]));
                }
                keep_keys(app);
            }
        }
    }
    let q = s.search.to_lowercase();
    ScrollArea::vertical().max_height((size.y - 430.0).clamp(140.0, 380.0)).auto_shrink([false, false]).show(
        ui,
        |ui| {
            for g in Group::ALL {
                let list: Vec<_> = Command::ALL
                    .iter()
                    .copied()
                    .filter(|c| c.group() == g && c.name().to_lowercase().contains(&q))
                    .collect();
                if list.is_empty() {
                    continue;
                }
                ui.label(RichText::new(g.name()).font(theme::semibold(12.5)).color(theme::ACCENT));
                ui.spacing_mut().item_spacing.y = 2.0;
                for c in list {
                    ui.horizontal(|ui| {
                        ui.set_min_height(28.0);
                        ui.label(c.name());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(10.0);
                            let hot = s.waiting == Some(c);
                            let k = app.keys.text(c);
                            if caps(
                                ui,
                                if hot {
                                    t("settings.press")
                                } else if k.is_empty() {
                                    t("settings.none")
                                } else {
                                    &k
                                },
                                hot,
                            )
                            .on_hover_text(t("settings.change"))
                            .clicked()
                            {
                                s.waiting = if hot { None } else { Some(c) };
                            }
                            if app.keys.is_custom(c)
                                && widgets::small_icon(ui, icon::ARROW_COUNTER_CLOCKWISE, t("settings.reset"))
                                    .clicked()
                            {
                                app.keys.reset(c);
                                keep_keys(app);
                            }
                        });
                    });
                }
            }
        },
    );
    app.dialog = Some(Dialog::Settings(s));
    buttons(ui, |ui| {
        if widgets::primary(ui, t("done")).clicked() {
            app.dialog = None;
        }
        if !app.settings.shortcuts.is_empty() && widgets::secondary(ui, t("settings.reset_all")).clicked() {
            app.keys = Default::default();
            keep_keys(app);
        }
    });
}
fn keep_keys(app: &mut App) {
    app.settings.shortcuts = app.keys.overrides();
    app.save_settings();
}
