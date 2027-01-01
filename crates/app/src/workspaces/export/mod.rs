//! Writing the finished video: choose what it is for, where it goes, and follow it while it is made.
mod form;
mod jobs;
mod place;

use super::{
    Workspace,
    color::{button_at, play_button, scrub},
};
use crate::{
    app::App,
    i18n::{number, t, tf},
    picker::{Picker, Purpose, Request},
    shortcuts::Command,
    theme::{self, GAP, icon},
    widgets,
};
use egui::{
    Align2, Color32, Frame, Margin, Panel, Rect, RichText, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui,
    WidgetInfo, pos2, vec2,
};
use form::{Form, length};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::mpsc::{Receiver, Sender, channel},
};
use ve_core::*;
use ve_export::{ExportQueue, ExportSettings, Format, JobId, JobState, Quality};
use ve_media::VideoCodec;

/// State of the tab. The queue goes on working while other tabs are open.
pub struct State {
    form: Form,
    /// First sequence of the project the form was filled for.
    project: Option<SequenceId>,
    queue: Option<ExportQueue>,
    /// Jobs whose end was already told.
    told: HashSet<JobId>,
    /// Jobs the user wants to stop, until they do.
    stopping: HashSet<JobId>,
    picker: Picker,
    /// Waiting for an answer about a file that exists.
    replace: Option<ExportSettings>,
    chip: Chip,
    image: (Sender<Result<PathBuf, String>>, Receiver<Result<PathBuf, String>>),
    saving: bool,
    last_image: Option<PathBuf>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            form: Form::default(),
            project: None,
            queue: None,
            told: HashSet::new(),
            stopping: HashSet::new(),
            picker: Picker::default(),
            replace: None,
            chip: Chip::Unknown,
            image: channel(),
            saving: false,
            last_image: None,
        }
    }
}
/// What the graphics chip can write. Asking takes a moment, so it is done apart.
enum Chip {
    Unknown,
    Asking(Receiver<Vec<VideoCodec>>),
    Known(Vec<VideoCodec>),
}
impl Chip {
    fn can(&mut self, ctx: &egui::Context, f: Format) -> Option<bool> {
        if let Chip::Unknown = self {
            let ((tx, rx), ctx) = (channel(), ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(ve_media::available_encoders().0.clone());
                ctx.request_repaint();
            });
            *self = Chip::Asking(rx);
        }
        if let Chip::Asking(rx) = self
            && let Ok(v) = rx.try_recv()
        {
            *self = Chip::Known(v);
        }
        let Chip::Known(v) = self else { return None };
        Some(v.iter().any(|c| match f {
            Format::H264 => matches!(c, VideoCodec::H264VideoToolbox | VideoCodec::H264Vaapi),
            Format::H265 => *c == VideoCodec::H265VideoToolbox,
            _ => false,
        }))
    }
}

/// Call once per frame: tells when an export ends, also from other tabs.
pub fn tick(app: &mut App, _ctx: &egui::Context) {
    while let Ok(r) = app.export.image.1.try_recv() {
        app.export.saving = false;
        match r {
            Ok(p) => {
                app.toasts.success(tf("export.image.done", &[("name", &file_name(&p))]));
                app.export.last_image = Some(p);
            }
            Err(e) => app.toasts.error(tf("export.image.failed", &[("error", &e)])),
        }
    }
    let Some(jobs) = app.export.queue.as_ref().map(|q| q.jobs()) else { return };
    for j in jobs.iter().filter(|j| j.state.is_over()) {
        app.export.stopping.remove(&j.id);
        if !app.export.told.insert(j.id) {
            continue;
        }
        let name = shown(&j.settings);
        match &j.state {
            JobState::Done(_) => app.toasts.success(tf("export.toast.done", &[("name", &name)])),
            JobState::Failed(_) => app.toasts.error(tf("export.toast.failed", &[("name", &name)])),
            _ => {}
        }
    }
}
/// How much of what is being exported is done (0..=1). `None` when nothing is.
pub fn progress(app: &App) -> Option<f32> {
    let jobs = app.export.queue.as_ref()?.jobs();
    let mut left = jobs.iter().filter(|j| !j.state.is_over());
    left.clone()
        .find_map(|j| match &j.state {
            JobState::Running(p) => Some(p.map_or(0.0, |p| p.fraction)),
            _ => None,
        })
        .or(left.next().map(|_| 0.0))
}
/// Whether closing now would lose an export.
pub fn is_busy(app: &App) -> bool {
    app.export.queue.as_ref().is_some_and(|q| q.is_busy())
}

fn file_name(p: &std::path::Path) -> String {
    p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned()
}

/// Name of what is made: a file, or a folder when it is many pictures.
fn shown(s: &ExportSettings) -> String {
    if s.format == Format::PngSequence {
        s.path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
    } else {
        file_name(&s.path)
    }
}

/// Draws the tab.
pub fn show(app: &mut App, ui: &mut Ui) {
    let first = app.editor.project().sequences.first().map(|s| s.id);
    if app.export.project != first {
        app.export.form = Form::default();
        app.export.project = first;
        app.export.last_image = None;
    }
    for (_, files) in app.export.picker.poll() {
        if let Some(d) = files.into_iter().next() {
            app.export.form.folder = Some(d);
        }
    }
    let g = GAP as i8;
    let card = |m: Margin| Frame::new().outer_margin(m).fill(theme::PANEL).corner_radius(10);
    let full = ui.available_rect_before_wrap();
    if app.editor.project().seq().duration() == Time::ZERO && !is_busy(app) {
        egui::CentralPanel::no_frame()
            .frame(card(Margin { left: g, right: g, top: 0, bottom: g }))
            .show(ui, |ui| empty(app, ui));
        return;
    }
    Panel::left("export left")
        .exact_size((full.width() * 0.38).clamp(360.0, 680.0))
        .resizable(false)
        .show_separator_line(false)
        .frame(card(Margin { left: g, right: g / 2, top: 0, bottom: g }))
        .show(ui, |ui| left(app, ui));
    egui::CentralPanel::no_frame()
        .frame(card(Margin { left: g / 2, right: g, top: 0, bottom: g }))
        .show(ui, |ui| right(app, ui));
    ask_replace(app, ui);
}

fn empty(app: &mut App, ui: &mut Ui) {
    let c = ui.max_rect().center() - vec2(0.0, 40.0);
    let p = ui.painter();
    p.text(c - vec2(0.0, 36.0), Align2::CENTER_CENTER, icon::EXPORT, theme::regular(48.0), theme::ACCENT);
    p.text(
        c + vec2(0.0, 18.0),
        Align2::CENTER_CENTER,
        t("export.empty.title"),
        theme::semibold(20.0),
        theme::TEXT,
    );
    p.text(
        c + vec2(0.0, 46.0),
        Align2::CENTER_CENTER,
        t("export.empty.hint"),
        theme::regular(13.5),
        theme::TEXT_DIM,
    );
    if button_at(ui, c + vec2(0.0, 92.0), t("export.empty.go")) {
        app.workspace = Workspace::Edit;
    }
}

/// The picture, the button to keep it as an image, and what is being made.
fn left(app: &mut App, ui: &mut Ui) {
    let full = ui.available_rect_before_wrap();
    let set = app.seq_settings();
    let canvas = vec2(set.width.max(1) as f32, set.height.max(1) as f32);
    let wide = full.width() - 24.0;
    let high = (wide * canvas.y / canvas.x).min((full.height() * 0.46).max(160.0));
    let area = Rect::from_min_size(full.min + vec2(12.0, 12.0), vec2(wide, high));
    app.sync();
    let k = (area.width() / canvas.x).min(area.height() / canvas.y);
    let pic = Rect::from_center_size(area.center(), canvas * k);
    ui.painter().rect_filled(area, 8.0, theme::SUNKEN);
    ui.painter().rect_filled(pic, 0.0, Color32::BLACK);
    if let Some(rs) = app.render_state.clone() {
        let s = (ui.ctx().pixels_per_point() * k).min(1.0);
        let even = |v: f32| ((v * s / 2.0).round() as u32 * 2).max(2);
        if let Some(img) = app.engine.preview((even(canvas.x), even(canvas.y))) {
            let id = app.pictures.preview(&rs, &img);
            ui.painter().image(id, pic, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
    }
    let bar = Rect::from_min_size(area.left_bottom() + vec2(0.0, 6.0), vec2(wide, 42.0));
    let play = Rect::from_min_size(bar.min + vec2(0.0, 2.0), vec2(38.0, 38.0));
    if ui.scope_builder(egui::UiBuilder::new().max_rect(play), |ui| play_button(app, ui).clicked()).inner {
        app.run(&ui.ctx().clone(), Command::PlayPause);
    }
    let time = widgets::tabular(
        ui.painter(),
        bar.right_center(),
        Align2::RIGHT_CENTER,
        &app.playhead.timecode(app.fps()),
        theme::medium(13.0),
        theme::TEXT_DIM,
    );
    scrub(
        app,
        ui,
        Rect::from_min_max(pos2(play.right() + 6.0, bar.top()), pos2(time.left() - 8.0, bar.bottom())),
        t("export.scrub"),
    );

    let rest = Rect::from_min_max(pos2(area.left(), bar.bottom() + 4.0), full.max - vec2(12.0, 10.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(rest), |ui| {
        let b = egui::Button::new(
            RichText::new(format!("{}  {}", icon::IMAGE, t("export.image"))).font(theme::medium(13.5)),
        )
        .corner_radius(8);
        let free = !app.export.saving;
        if ui
            .add_enabled_ui(free, |ui| ui.add_sized(vec2(wide, 34.0), b))
            .inner
            .on_hover_text(tf("export.image.tip", &[("folder", &place::short(&place::folder(app)))]))
            .clicked()
        {
            save_image(app, ui.ctx());
        }
        if let Some(p) = app.export.last_image.clone() {
            ui.horizontal(|ui| {
                ui.set_min_height(28.0);
                ui.label(RichText::new(icon::CHECK_CIRCLE).color(theme::OK));
                ui.add(
                    egui::Label::new(RichText::new(file_name(&p)).size(12.5).color(theme::TEXT_DIM))
                        .truncate(),
                );
            });
            ui.horizontal(|ui| {
                if ui.button(t("export.image.see")).clicked() {
                    place::open(app, &p);
                }
                if ui.button(t("export.job.folder")).clicked() {
                    place::reveal(app, &p);
                }
            });
        }
        ui.add_space(8.0);
        jobs::show(app, ui);
    });
}

/// Writes the frame on screen in the chosen folder.
fn save_image(app: &mut App, ctx: &egui::Context) {
    if !ready(app) {
        return;
    }
    app.pause();
    let p = app.editor.snapshot();
    let (seq, at, s) = (p.seq().id, app.playhead, app.seq_settings());
    let clock = at.timecode(s.fps).replace(':', "-");
    let path = place::free(
        &place::folder(app).join(format!("{} {clock}.png", place::clean(&app.export.form.name(&p)))),
        |x| x.exists(),
    );
    let (tx, gpu, ctx) = (app.export.image.0.clone(), app.engine.gpu().clone(), ctx.clone());
    let work = move || {
        let r = ve_export::export_frame(&gpu, &p, seq, at, (s.width.max(1), s.height.max(1)), false, &path)
            .map(|_| path)
            .map_err(|e| format!("{e:#}"));
        let _ = tx.send(r);
        ctx.request_repaint();
    };
    match std::thread::Builder::new().name("imagen".into()).spawn(work) {
        Ok(_) => app.export.saving = true,
        Err(e) => app.toasts.error(tf("export.image.failed", &[("error", &e.to_string())])),
    }
}

/// Leaves everything on disk and checks that no file is missing. Says what to do when something is wrong.
fn ready(app: &mut App) -> bool {
    app.sync();
    if let Err(e) = app.engine.save_textures() {
        app.toasts.error(tf("export.textures", &[("error", &format!("{e:#}"))]));
        return false;
    }
    let p = app.editor.project();
    let lost = io::missing_media(p);
    let used = p
        .sequences
        .iter()
        .flat_map(|s| s.clips())
        .any(|c| matches!(c.source, Source::Media(m) if lost.contains(&m)));
    if used {
        app.dialog = Some(crate::dialogs::Dialog::Missing);
    }
    !used
}

fn right(app: &mut App, ui: &mut Ui) {
    Panel::bottom("export go")
        .exact_size(76.0)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().inner_margin(Margin::symmetric(20, 12)))
        .show(ui, |ui| go(app, ui));
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range().shrink(20.0), r.bottom(), Stroke::new(1.0, theme::BORDER));
    ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink2(vec2(20.0, 0.0))), |ui| {
        ScrollArea::vertical().id_salt("export").auto_shrink(false).show(ui, |ui| {
            ui.set_max_width((ui.available_width() - 8.0).min(1040.0));
            ui.add_space(14.0);
            presets(app, ui);
            ui.add_space(10.0);
            destination(app, ui);
            ui.add_space(8.0);
            fine(app, ui);
            ui.add_space(16.0);
        })
    });
}

fn title(ui: &mut Ui, s: &str) {
    ui.label(RichText::new(s).font(theme::semibold(16.0)));
    ui.add_space(2.0);
}

fn presets(app: &mut App, ui: &mut Ui) {
    title(ui, t("export.for"));
    let set = app.seq_settings();
    let vertical = set.height > set.width;
    let list = ve_export::presets();
    let video = list.iter().take_while(|p| p.id != "alpha").count().max(1);
    for (from, group) in [(0, &list[..video]), (video, &list[video..])] {
        if group.is_empty() {
            continue;
        }
        if from > 0 {
            ui.add_space(4.0);
            ui.label(RichText::new(t("export.other")).size(12.5).color(theme::TEXT_DIM));
        }
        let w = ((ui.available_width() - 10.0 * (group.len() - 1) as f32) / group.len() as f32).floor();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            for (i, p) in group.iter().enumerate() {
                let i = from + i;
                let key = if vertical && p.id == "youtube" {
                    "export.preset.vertical".to_owned()
                } else {
                    format!("export.preset.{}", p.id)
                };
                let ic = match p.id {
                    "youtube" => {
                        if vertical {
                            icon::DEVICE_MOBILE
                        } else {
                            icon::YOUTUBE_LOGO
                        }
                    }
                    "messages" => icon::CHAT_CIRCLE_DOTS,
                    "master" => icon::STAR,
                    "small" => icon::FEATHER,
                    "alpha" => icon::CHECKERBOARD,
                    "gif" => icon::GIF,
                    _ => icon::MUSIC_NOTES,
                };
                if option(
                    ui,
                    vec2(
                        w,
                        if from > 0 {
                            74.0
                        } else if w < 215.0 {
                            128.0
                        } else {
                            112.0
                        },
                    ),
                    ic,
                    t(&key),
                    t(&format!("{key}.text")),
                    app.export.form.preset == i,
                    from > 0,
                ) {
                    app.export.form.choose(i);
                }
            }
        });
    }
    if vertical {
        ui.add_space(2.0);
        ui.label(
            RichText::new(format!("{}  {}", icon::DEVICE_MOBILE, t("export.vertical")))
                .size(12.5)
                .color(theme::TEXT_DIM),
        );
    }
}

/// Card with an icon, a name and what it is good for. `flat` puts the icon on the left.
fn option(ui: &mut Ui, size: egui::Vec2, ic: &str, name: &str, text: &str, on: bool, flat: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name));
    let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    p.rect_filled(
        r,
        10.0,
        if on {
            theme::ACCENT_SOFT
        } else if resp.hovered() {
            theme::RAISED_2
        } else {
            theme::RAISED
        },
    );
    let c = if on { theme::ACCENT } else { theme::TEXT_DIM };
    let (at, left) =
        if flat { (r.left_top() + vec2(28.0, 24.0), 52.0) } else { (r.left_top() + vec2(26.0, 26.0), 14.0) };
    p.text(at, Align2::CENTER_CENTER, ic, theme::regular(24.0), c);
    let y = if flat { 24.0 } else { 56.0 };
    p.text(
        r.left_top() + vec2(left, y),
        Align2::LEFT_CENTER,
        name,
        theme::semibold(14.0),
        if on { Color32::WHITE } else { theme::TEXT },
    );
    let g = p.layout(text.to_owned(), theme::regular(12.0), theme::TEXT_DIM, r.width() - left - 10.0);
    p.galley(r.left_top() + vec2(left, y + 12.0), g, theme::TEXT_DIM);
    if on {
        ui.painter().rect_stroke(r, 10.0, Stroke::new(2.0, theme::ACCENT), StrokeKind::Inside);
        if !flat {
            p.text(
                r.right_top() + vec2(-20.0, 20.0),
                Align2::CENTER_CENTER,
                theme::icon_fill::CHECK_CIRCLE,
                theme::filled(20.0),
                theme::ACCENT,
            );
        }
    } else {
        widgets::focus_ring(ui, &resp, r, 10.0);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Name on the left with more room than in the narrow panels.
fn row<R>(ui: &mut Ui, label: &str, f: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.set_min_height(34.0);
        let (r, _) = ui.allocate_exact_size(vec2(130.0, 30.0), Sense::hover());
        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, label, theme::regular(13.5), theme::TEXT_DIM);
        let size = vec2(ui.available_width().min(620.0), 34.0);
        ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_max_width(size.x);
            f(ui)
        })
        .inner
    })
    .inner
}

fn destination(app: &mut App, ui: &mut Ui) {
    title(ui, t("export.where"));
    let p = app.editor.snapshot();
    let s = app.export.form.settings(&p, app.range, &place::folder(app));
    row(ui, t("export.name"), |ui| {
        let mut name = app.export.form.name(&p);
        let ext = format!(".{}", s.format.extension());
        let w = ui.available_width() - 56.0;
        let e = ui.add(
            egui::TextEdit::singleline(&mut name)
                .desired_width(w)
                .margin(Margin::symmetric(10, 7))
                .font(theme::medium(13.5))
                .hint_text(t("export.name.hint")),
        );
        if e.changed() {
            app.export.form.name = Some(name);
        }
        ui.label(
            RichText::new(if s.format == Format::PngSequence { "" } else { &ext }).color(theme::TEXT_DIM),
        );
    });
    row(ui, t("export.folder"), |ui| {
        let d = place::folder(app);
        let b = egui::Button::new(RichText::new(format!("{}  {}", icon::FOLDER, place::short(&d))))
            .truncate()
            .right_text(RichText::new(t("export.folder.change")).color(theme::ACCENT))
            .min_size(vec2(ui.available_width(), 32.0));
        if ui.add(b).on_hover_text(d.display().to_string()).clicked() {
            app.export.picker.open(
                ui.ctx(),
                Purpose::Folder,
                Request { title: t("export.folder.title").into(), folder: Some(d), ..Default::default() },
            );
        }
    });
    row(ui, t("export.what"), |ui| {
        let all = format!("{} ({})", t("export.all"), length(p.seq().duration()));
        match form::marked(p.seq(), app.range) {
            Some((a, b)) => {
                let part = format!("{} ({})", t("export.part"), length(b - a));
                if let Some(v) = widgets::segmented(
                    ui,
                    app.export.form.part,
                    &[(false, &all, ""), (true, &part, t("export.part.tip"))],
                ) {
                    app.export.form.part = v;
                }
            }
            None => {
                ui.label(all);
                ui.label(RichText::new(icon::INFO).color(theme::TEXT_FAINT)).on_hover_text(tf(
                    "export.part.how",
                    &[("in", &app.keys.short(Command::MarkIn)), ("out", &app.keys.short(Command::MarkOut))],
                ));
            }
        }
    });
}

fn fine(app: &mut App, ui: &mut Ui) {
    let p = app.editor.snapshot();
    let set = app.seq_settings();
    let s = app.export.form.settings(&p, app.range, std::path::Path::new(""));
    let changed = app.export.form.is_changed();
    let reset = std::cell::Cell::new(false);
    widgets::section(
        ui,
        "export fine",
        icon::SLIDERS_HORIZONTAL,
        t("export.fine"),
        false,
        |ui| {
            if changed {
                reset.set(
                    widgets::small_icon(ui, icon::ARROW_COUNTER_CLOCKWISE, t("export.fine.reset")).clicked(),
                );
            }
        },
        |ui| {
            let f = &mut app.export.form;
            ui.add_space(4.0);
            row(ui, t("export.format"), |ui| {
                let names = Format::ALL.map(|f| t(&format!("export.format.{f:?}")));
                if let Some(i) = widgets::combo(
                    ui,
                    "format",
                    Format::ALL.iter().position(|x| *x == s.format).unwrap_or(0),
                    &names,
                ) {
                    f.set_format(Format::ALL[i]);
                }
            });
            if s.format.has_video() {
                row(ui, t("export.size"), |ui| {
                    let list = form::sizes(&set);
                    let names: Vec<String> = list
                        .iter()
                        .map(|x| {
                            let (w, h) = ve_export::size_for(&set, *x);
                            let n = match x {
                                None => t("export.same"),
                                Some(2160) => "4K",
                                Some(1440) => "2K",
                                Some(1080) => "Full HD",
                                Some(720) => "HD",
                                _ => t("export.size.small"),
                            };
                            format!("{w} × {h}   {n}")
                        })
                        .collect();
                    let now = list.iter().position(|x| ve_export::size_for(&set, *x) == s.size).unwrap_or(0);
                    if let Some(i) =
                        widgets::combo(ui, "size", now, &names.iter().map(String::as_str).collect::<Vec<_>>())
                    {
                        f.short_side = Some(list[i]);
                    }
                });
                row(ui, t("export.fps"), |ui| {
                    let list = form::rates(set.fps, s.format);
                    let names: Vec<String> = list
                        .iter()
                        .map(|r| {
                            let n = tf("export.fps.value", &[("n", &number(r.as_f64(), 2))]);
                            if *r == set.fps { format!("{n}   {}", t("export.same")) } else { n }
                        })
                        .collect();
                    if let Some(i) = widgets::combo(
                        ui,
                        "fps",
                        list.iter().position(|r| *r == s.fps).unwrap_or(0),
                        &names.iter().map(String::as_str).collect::<Vec<_>>(),
                    ) {
                        f.fps = Some(list[i]);
                    }
                });
            }
            if !matches!(s.format, Format::Gif | Format::PngSequence | Format::ProRes4444 | Format::Wav) {
                row(ui, t("export.quality"), |ui| {
                    let list = [Quality::Light, Quality::Normal, Quality::High, Quality::Master].map(|q| {
                        (q, t(&format!("export.quality.{q:?}")), t(&format!("export.quality.{q:?}.tip")))
                    });
                    if let Some(q) = widgets::segmented(ui, s.quality, &list) {
                        f.quality = Some(q);
                    }
                });
            }
            let switch = |ui: &mut Ui, name: &str, tip: &str, on: bool| {
                ui.scope(|ui| {
                    ui.set_max_width(ui.available_width().min(758.0));
                    widgets::switch(ui, name, on).on_hover_text(tip).clicked()
                })
                .inner
            };
            ui.add_space(4.0);
            if s.format.has_audio()
                && switch(ui, t("export.loudness"), t("export.loudness.tip"), s.loudness.is_some())
            {
                f.loudness = Some(s.loudness.is_none());
            }
            if s.format.has_alpha()
                && switch(ui, t("export.transparent"), t("export.transparent.tip"), s.transparent)
            {
                f.transparent = Some(!s.transparent);
            }
            if matches!(s.format, Format::H264 | Format::H265) {
                match app.export.chip.can(ui.ctx(), s.format) {
                    Some(true) => {
                        if switch(ui, t("export.chip"), t("export.chip.tip"), s.hardware) {
                            f.hardware = !s.hardware;
                        }
                    }
                    Some(false) => {
                        ui.label(RichText::new(t("export.chip.no")).size(12.0).color(theme::TEXT_FAINT));
                    }
                    None => {}
                }
            }
        },
    );
    if reset.get() {
        app.export.form.choose(app.export.form.preset);
    }
}

/// What is going to be made, and the button that makes it.
fn go(app: &mut App, ui: &mut Ui) {
    let p = app.editor.snapshot();
    let s = app.export.form.settings(&p, app.range, &place::folder(app));
    let (a, b) = s.range.unwrap_or((Time::ZERO, p.seq().duration()));
    let named = !app.export.form.name(&p).trim().is_empty();
    let r = ui.max_rect();
    let button = Rect::from_min_size(pos2(r.right() - 210.0, r.center().y - 24.0), vec2(210.0, 48.0));
    let words = ui.painter().with_clip_rect(
        Rect::from_min_max(r.min, pos2(button.left() - 12.0, r.max.y)).intersect(ui.clip_rect()),
    );
    let mut parts = vec![t(&format!("export.kind.{:?}", s.format)).to_owned()];
    if s.format.has_video() {
        parts.push(format!("{} × {}", s.size.0, s.size.1));
    }
    parts.push(tf("export.lasts", &[("time", &length(b - a))]));
    words.text(
        pos2(r.left(), r.center().y - 11.0),
        Align2::LEFT_CENTER,
        parts.join("  ·  "),
        theme::medium(14.0),
        theme::TEXT,
    );
    let (note, color) = if !named {
        (t("export.name.missing").to_owned(), theme::DANGER)
    } else {
        let key = if place::being_made(app, &s) {
            "export.note.making"
        } else if place::taken(app, &s) {
            "export.taken"
        } else if is_busy(app) {
            "export.note.queue"
        } else {
            "export.note"
        };
        (t(key).to_owned(), theme::TEXT_DIM)
    };
    words.text(pos2(r.left(), r.center().y + 11.0), Align2::LEFT_CENTER, note, theme::regular(12.5), color);
    let text = RichText::new(format!("{}  {}", icon::EXPORT, t("ws.export")))
        .font(theme::bold(16.0))
        .color(theme::ON_ACCENT);
    let clicked = ui
        .scope_builder(egui::UiBuilder::new().max_rect(button), |ui| {
            ui.add_enabled_ui(named && b > a, |ui| {
                ui.add_sized(button.size(), egui::Button::new(text).fill(theme::ACCENT).corner_radius(10))
                    .clicked()
            })
            .inner
        })
        .inner;
    if clicked && crate::files::is_own_media(app.editor.project(), &s.path) {
        app.toasts
            .error(tf("export.own", &[("name", &s.path.file_name().unwrap_or_default().to_string_lossy())]));
        return;
    }
    if clicked && ready(app) {
        if place::taken(app, &s) {
            app.export.replace = Some(s);
        } else {
            start(app, ui.ctx(), s);
        }
    }
}

fn start(app: &mut App, ctx: &egui::Context, s: ExportSettings) {
    let (gpu, c) = (app.engine.gpu().clone(), ctx.clone());
    // A few times per second is enough to see it move, and leaves the graphics chip for the work.
    let q = app.export.queue.get_or_insert_with(|| {
        ExportQueue::new(gpu, move || c.request_repaint_after(std::time::Duration::from_millis(200)))
    });
    q.add(app.editor.snapshot(), s);
}

fn ask_replace(app: &mut App, ui: &Ui) {
    let Some(s) = app.export.replace.take() else { return };
    let m = egui::Modal::new(egui::Id::unique("export replace")).frame(
        Frame::new()
            .fill(theme::PANEL)
            .corner_radius(14)
            .inner_margin(22)
            .stroke(Stroke::new(1.0, theme::BORDER)),
    );
    let other = place::renamed(app, &s);
    let many = s.format == Format::PngSequence;
    let mut keep = true;
    let r = m.show(ui.ctx(), |ui| {
        ui.set_width(470.0);
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.label(
            RichText::new(t(if many { "export.replace.folder" } else { "export.replace.title" }))
                .font(theme::semibold(18.0)),
        );
        ui.label(
            RichText::new(tf(
                if many { "export.replace.folder.text" } else { "export.replace.text" },
                &[("name", &shown(&s)), ("other", &shown(&other))],
            ))
            .color(theme::TEXT_DIM),
        );
        ui.add_space(10.0);
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 36.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                if widgets::primary(ui, t("export.replace.other")).clicked() {
                    keep = false;
                    start(app, ui.ctx(), other.clone());
                }
                // Old and new pictures would be mixed in the same folder.
                if !many && widgets::secondary(ui, t("export.replace.yes")).clicked() {
                    keep = false;
                    start(app, ui.ctx(), s.clone());
                }
                if widgets::secondary(ui, t("cancel")).clicked() {
                    keep = false;
                }
            },
        );
    });
    if keep && !r.should_close() {
        app.export.replace = Some(s);
    }
}
