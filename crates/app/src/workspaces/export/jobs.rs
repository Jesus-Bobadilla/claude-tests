//! List of what is being exported and what is done.
use super::{
    form::{length, remaining, weight},
    place, shown,
};
use crate::{
    app::App,
    i18n::{t, tf},
    theme::{self, icon},
    widgets,
};
use egui::{Color32, RichText, ScrollArea, Sense, Ui, WidgetInfo, vec2};
use ve_core::Time;
use ve_export::{Format, JobState, JobView, Phase};

pub(super) fn show(app: &mut App, ui: &mut Ui) {
    let jobs = app.export.queue.as_ref().map(|q| q.jobs()).unwrap_or_default();
    if jobs.is_empty() {
        ui.add_space(6.0);
        ui.label(RichText::new(t("export.jobs.hint")).size(12.5).color(theme::TEXT_FAINT));
        return;
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new(t("export.jobs")).font(theme::semibold(14.5)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if jobs.iter().any(|j| j.state.is_over())
                && ui
                    .add(
                        egui::Button::new(
                            RichText::new(t("export.jobs.clear")).size(12.5).color(theme::TEXT_DIM),
                        )
                        .fill(Color32::TRANSPARENT),
                    )
                    .clicked()
                && let Some(q) = &app.export.queue
            {
                q.clear_finished();
            }
        });
    });
    ScrollArea::vertical().id_salt("jobs").auto_shrink(false).show(ui, |ui| {
        for j in order(&jobs) {
            ui.push_id(j.id, |ui| card(app, ui, j));
        }
    });
}

/// What is being made, what waits for its turn, and then what ended, the last one first.
fn order(jobs: &[JobView]) -> Vec<&JobView> {
    let (mut v, over): (Vec<_>, Vec<_>) = jobs.iter().partition(|j| !j.state.is_over());
    v.sort_by_key(|j| !matches!(j.state, JobState::Running(_)));
    v.extend(over.into_iter().rev());
    v
}

fn card(app: &mut App, ui: &mut Ui, j: &JobView) {
    egui::Frame::new().fill(theme::RAISED).corner_radius(9).inner_margin(12).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 6.0;
        let (ic, color) = match &j.state {
            JobState::Waiting => (icon::CLOCK, theme::TEXT_DIM),
            JobState::Running(_) => (icon::FILM_SLATE, theme::ACCENT),
            JobState::Done(_) => (icon::CHECK_CIRCLE, theme::OK),
            JobState::Failed(_) => (icon::WARNING_CIRCLE, theme::DANGER),
            JobState::Cancelled => (icon::PROHIBIT, theme::TEXT_FAINT),
        };
        let stopping = app.export.stopping.contains(&j.id);
        ui.horizontal(|ui| {
            ui.label(RichText::new(ic).size(18.0).color(color));
            let w = ui.available_width() - 104.0;
            let g = widgets::elide(ui, &shown(&j.settings), theme::medium(13.5), theme::TEXT, w);
            ui.label(g).on_hover_text(j.settings.path.display().to_string());
            if !j.state.is_over() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(!stopping, egui::Button::new(t("cancel")).fill(theme::RAISED_2))
                        .clicked()
                        && let Some(q) = &app.export.queue
                    {
                        q.cancel(j.id);
                        app.export.stopping.insert(j.id);
                    }
                });
            }
        });
        let small = |ui: &mut Ui, s: String, c: Color32| {
            ui.add(egui::Label::new(RichText::new(s).size(12.5).color(c)).wrap());
        };
        match &j.state {
            JobState::Waiting => small(ui, t("export.job.waiting").into(), theme::TEXT_DIM),
            JobState::Running(p) => {
                let k = p.map_or(0.0, |p| p.fraction);
                bar(ui, k);
                let say = match p {
                    _ if stopping => t("export.job.stopping").to_owned(),
                    None => t("export.job.starting").into(),
                    Some(p) => match (p.phase, p.remaining) {
                        (Phase::Measuring, _) => t("export.job.measuring").into(),
                        (Phase::Finishing, _) => t("export.job.finishing").into(),
                        (_, Some(d)) => remaining(d),
                        _ => t("export.job.counting").into(),
                    },
                };
                ui.horizontal(|ui| {
                    small(ui, say, theme::TEXT_DIM);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{} %", (k * 100.0) as u32)).font(theme::semibold(12.5)),
                        )
                    });
                });
            }
            JobState::Done(r) => {
                let took = length(Time::from_secs(r.elapsed.as_secs_f64()));
                small(
                    ui,
                    if r.bytes > 0 {
                        tf("export.job.done", &[("time", &took), ("size", &weight(r.bytes))])
                    } else {
                        tf("export.job.done.short", &[("time", &took)])
                    },
                    theme::TEXT_DIM,
                );
                let many = j.settings.format == Format::PngSequence;
                ui.horizontal(|ui| {
                    let see = match j.settings.format {
                        Format::Wav | Format::Mp3 => "export.job.hear",
                        Format::Gif => "export.image.see",
                        _ => "export.job.see",
                    };
                    if !many
                        && ui
                            .add(
                                egui::Button::new(
                                    RichText::new(format!("{}  {}", icon::PLAY, t(see)))
                                        .color(theme::ON_ACCENT)
                                        .font(theme::semibold(13.0)),
                                )
                                .fill(theme::ACCENT)
                                .min_size(vec2(0.0, 30.0)),
                            )
                            .clicked()
                    {
                        place::open(app, &r.path);
                    }
                    if ui
                        .add(
                            egui::Button::new(format!("{}  {}", icon::FOLDER_OPEN, t("export.job.folder")))
                                .fill(theme::RAISED_2)
                                .min_size(vec2(0.0, 30.0)),
                        )
                        .clicked()
                    {
                        // The pictures have numbers after the name.
                        if many {
                            if let Some(d) = r.path.parent() {
                                let d = d.to_path_buf();
                                place::open(app, &d);
                            }
                        } else {
                            place::reveal(app, &r.path);
                        }
                    }
                });
            }
            JobState::Failed(e) => small(ui, tf("export.job.failed", &[("error", e)]), theme::DANGER),
            JobState::Cancelled => small(ui, t("export.job.cancelled").into(), theme::TEXT_FAINT),
        }
    });
    ui.add_space(2.0);
}

fn bar(ui: &mut Ui, k: f32) {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
    resp.widget_info(|| {
        WidgetInfo::labeled(egui::Role::ProgressIndicator, true, format!("{} %", (k * 100.0) as u32))
    });
    ui.painter().rect_filled(r, 4.0, theme::SUNKEN);
    ui.painter().rect_filled(
        egui::Rect::from_min_size(r.min, vec2((r.width() * k).max(8.0), 8.0)),
        4.0,
        theme::ACCENT,
    );
}
