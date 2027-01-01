//! What is shown when there is no scene yet: templates as cards.
use super::{
    Goal, State, ask_file, s,
    templates::{self, Template},
};
use crate::{
    app::App,
    theme::{self, icon},
    widgets,
};
use egui::{Align2, Color32, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ve_core::*;

/// Adds a scene to the project and puts it in the timeline at the playhead, in one step.
pub(super) fn create(app: &mut App, st: &mut State, sc: Scene3D, select: Option<NodeId>, show: Time) {
    let (id, at) = (sc.id, app.playhead);
    app.pause();
    let r = app.edit("scene3d.undo.create", |p| {
        p.scenes.push(sc);
        templates::place(p, id, at)
    });
    if let Err(e) = r {
        app.toasts.error(e.to_string());
    } else {
        app.toasts.success(s("created"));
    }
    st.scene = Some(id);
    st.selected = select;
    st.creating = false;
    st.clock = Default::default();
    st.view.free = false;
    app.sync();
    // At a moment when what it has is already in sight.
    let p = app.editor.snapshot();
    if let Some(sc) = p.scene(id) {
        super::go(app, st, sc, show);
    }
}

pub(super) fn show(app: &mut App, st: &mut State, ui: &mut Ui) {
    let full = ui.max_rect();
    let again = !app.editor.project().scenes.is_empty();
    if again {
        let r = Rect::from_min_size(full.min + vec2(12.0, 12.0), vec2(200.0, 34.0));
        if ui
            .scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
                widgets::secondary(ui, &format!("{}  {}", icon::ARROW_LEFT, s("start.back"))).clicked()
            })
            .inner
        {
            st.creating = false;
        }
    }
    // As many cards in a row as fit, but never one alone under the others when it can be avoided.
    let gap = 14.0;
    let wide = (full.width() - 80.0).min(1440.0);
    let n = Template::ALL.len();
    let cols = if wide >= 1060.0 { n } else { 3 };
    let w = ((wide - gap * (cols as f32 - 1.0)) / cols as f32).min(290.0);
    let h = w * 9.0 / 16.0 + 78.0;
    let rows = n.div_ceil(cols);
    let total = 84.0 + rows as f32 * (h + gap) + 74.0;
    let top = full.center().y - (total * 0.5).min(full.height() * 0.5 - 16.0);
    let p = ui.painter();
    p.text(
        pos2(full.center().x, top + 14.0),
        Align2::CENTER_CENTER,
        s("start.title"),
        theme::semibold(24.0),
        theme::TEXT,
    );
    p.text(
        pos2(full.center().x, top + 46.0),
        Align2::CENTER_CENTER,
        s("start.hint"),
        theme::regular(14.0),
        theme::TEXT_DIM,
    );
    for (i, x) in Template::ALL.into_iter().enumerate() {
        let (row, col) = (i / cols, i % cols);
        let here = (n - row * cols).min(cols) as f32;
        let left = full.center().x - (here * w + (here - 1.0) * gap) * 0.5;
        let r = Rect::from_min_size(
            pos2(left + col as f32 * (w + gap), top + 84.0 + row as f32 * (h + gap)),
            vec2(w, h),
        );
        if card(app, st, ui, x, r) {
            let video = templates::some_video(app.editor.project(), app.playhead);
            let (sc, sel) = x.build(video);
            create(app, st, sc, sel, x.arrived());
            return;
        }
    }
    let b = Rect::from_center_size(
        pos2(full.center().x, top + 84.0 + rows as f32 * (h + gap) + 24.0),
        vec2(320.0, 36.0),
    );
    if ui
        .scope_builder(
            egui::UiBuilder::new()
                .max_rect(b)
                .layout(egui::Layout::centered_and_justified(egui::Direction::LeftToRight)),
            |ui| {
                widgets::secondary(ui, &format!("{}  {}", icon::FOLDER_OPEN, s("start.import")))
                    .on_hover_text(s("add.import.tip"))
                    .clicked()
            },
        )
        .inner
    {
        ask_file(st, ui.ctx(), Goal::Add(None));
    }
    let doing = if st.waiting.is_empty() { s("start.drop") } else { s("reading") };
    ui.painter().text(
        pos2(b.center().x, b.bottom() + 18.0),
        Align2::CENTER_CENTER,
        doing,
        theme::regular(12.5),
        theme::TEXT_FAINT,
    );
}

fn card(app: &mut App, st: &mut State, ui: &mut Ui, x: Template, r: Rect) -> bool {
    let resp = ui.interact(r, ui.scope_id().with(("template", x)), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, x.name()));
    let hot = resp.hovered();
    let pic = Rect::from_min_size(r.min, vec2(r.width(), r.width() * 9.0 / 16.0)).shrink(4.0);
    let shot = st.shots.get(
        app,
        ui.ctx(),
        &format!("template {x:?}"),
        (pic.width() as u32 * 2, pic.height() as u32 * 2),
        || {
            let (sc, _) = x.build(None);
            Some((
                Project::default(),
                sc,
                Time::from_secs(match x {
                    Template::Product => 0.7,
                    Template::Character => 0.3,
                    _ => 1.6,
                }),
            ))
        },
    );
    let p = ui.painter();
    p.rect_filled(r, 12.0, if hot { theme::RAISED_2 } else { theme::RAISED });
    // A sky at dusk, standing for the person's video.
    let (a, b) = match x {
        Template::Empty => (theme::SUNKEN, theme::mix(theme::SUNKEN, theme::RAISED_2, 0.6)),
        _ => (Color32::from_rgb(0x2B, 0x3A, 0x63), Color32::from_rgb(0xB5, 0x76, 0x8A)),
    };
    gradient(p, pic, a, b);
    if let (Some(t), true) = (shot, x != Template::Empty) {
        p.add(
            egui::epaint::RectShape::filled(pic, 9.0, Color32::WHITE)
                .with_texture(t, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))),
        );
    }
    if x == Template::Empty {
        p.text(
            pic.center(),
            Align2::CENTER_CENTER,
            icon::CUBE_TRANSPARENT,
            theme::regular(54.0),
            if hot { theme::ACCENT } else { theme::TEXT_DIM },
        );
    }
    let g = widgets::elide(ui, x.name(), theme::semibold(14.5), theme::TEXT, r.width() - 24.0);
    p.galley(pos2(r.left() + 12.0, pic.bottom() + 9.0), g, theme::TEXT);
    let mut j = egui::text::LayoutJob::simple(
        x.hint().to_owned(),
        theme::regular(12.0),
        theme::TEXT_DIM,
        r.width() - 24.0,
    );
    j.wrap.max_rows = 2;
    p.galley(pos2(r.left() + 12.0, pic.bottom() + 31.0), p.layout_job(j), theme::TEXT_DIM);
    if hot {
        p.rect_stroke(r, 12.0, Stroke::new(1.5, theme::ACCENT), StrokeKind::Inside);
    } else {
        widgets::focus_ring(ui, &resp, r, 12.0);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Vertical gradient with round corners.
pub(super) fn gradient(p: &egui::Painter, r: Rect, top: Color32, bottom: Color32) {
    let mut m = egui::Mesh::default();
    const N: usize = 9;
    let rad = 9.0f32.min(r.height() * 0.5);
    // Rows of two points; the ones of the corners come in as a circle does.
    let mut rows: Vec<(f32, f32)> = (0..=N)
        .map(|i| {
            let a = i as f32 / N as f32 * std::f32::consts::FRAC_PI_2;
            (rad * (1.0 - a.sin()), rad * (1.0 - a.cos()))
        })
        .collect();
    rows.sort_by(|a, b| a.1.total_cmp(&b.1));
    let low: Vec<(f32, f32)> = rows.iter().rev().map(|(x, y)| (*x, r.height() - y)).collect();
    rows.extend(low);
    for (i, (x, y)) in rows.iter().enumerate() {
        let c = theme::mix(top, bottom, y / r.height().max(1.0));
        m.colored_vertex(pos2(r.left() + x, r.top() + y), c);
        m.colored_vertex(pos2(r.right() - x, r.top() + y), c);
        if i > 0 {
            let k = i as u32 * 2;
            m.add_triangle(k - 2, k - 1, k);
            m.add_triangle(k - 1, k, k + 1);
        }
    }
    p.add(m);
}
