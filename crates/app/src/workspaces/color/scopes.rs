//! Measuring instruments, each with what it is for.
use crate::{app::App, i18n::t, theme, widgets};
use egui::{
    Color32, Mesh, Pos2, Rect, RichText, Sense, Shape, Stroke, TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use std::sync::Arc;
use ve_engine::Scopes;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Kind {
    #[default]
    Histogram,
    Waveform,
    Vectorscope,
    Parade,
}

/// What is shown.
#[derive(Default)]
pub(super) struct State {
    kind: Kind,
    tex: Option<(Arc<Scopes>, Kind, TextureHandle)>,
    seen: Option<(u64, ve_core::Time)>,
}

/// Levels from dark to bright in `n` groups, 0..=1. The square root lets small amounts be seen.
pub(super) fn levels(h: &[u32; 256], n: usize) -> Vec<f32> {
    // Both ends are often full of black bars or burnt sky and would flatten the rest.
    let each = 256 / n.clamp(1, 256);
    let v: Vec<f32> = h.chunks(each).map(|c| c.iter().sum::<u32>() as f32).collect();
    let inside = v.get(1..v.len().saturating_sub(1)).unwrap_or(&[]).iter().copied().fold(0.0, f32::max);
    let top = if inside > 0.0 { inside } else { v.iter().copied().fold(1.0, f32::max) };
    v.iter().map(|x| (x / top).min(1.0).sqrt()).collect()
}

pub(super) fn show(app: &mut App, ui: &mut Ui) {
    let options = [
        (Kind::Histogram, "histogram"),
        (Kind::Waveform, "waveform"),
        (Kind::Vectorscope, "vectorscope"),
        (Kind::Parade, "parade"),
    ];
    let names = options.map(|(k, n)| (k, t(&format!("color.scope.{n}")), ""));
    if let Some(k) = widgets::segmented(ui, app.color.scopes.kind, &names) {
        app.color.scopes.kind = k;
    }
    let kind = app.color.scopes.kind;
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(
        vec2(w, if kind == Kind::Vectorscope { w.min(250.0) } else { 150.0 }),
        Sense::hover(),
    );
    ui.painter().rect_filled(r, 8.0, theme::SUNKEN);
    let now = (app.editor.revision(), app.playhead);
    if let Some(s) = app.engine.scopes() {
        // They are renewed ten times per second: look again after the last change.
        if app.color.scopes.seen != Some(now) {
            app.color.scopes.seen = Some(now);
            ui.ctx().request_repaint_after_secs(0.12);
        }
        if kind == Kind::Histogram {
            histogram(ui, r.shrink(8.0), &s);
        } else {
            image(app, ui, r.shrink(8.0), &s, kind);
        }
    }
    let name = options.iter().find(|o| o.0 == kind).map_or("", |o| o.1);
    ui.label(RichText::new(t(&format!("color.scope.{name}.text"))).size(12.0).color(theme::TEXT_DIM));
}

fn grid(ui: &Ui, r: Rect, vertical: bool) {
    let s = Stroke::new(1.0, theme::BORDER);
    for i in 0..=4 {
        let k = i as f32 / 4.0;
        if vertical {
            ui.painter().vline(r.left() + r.width() * k, r.y_range(), s);
        } else {
            ui.painter().hline(r.x_range(), r.top() + r.height() * k, s);
        }
    }
}

fn histogram(ui: &Ui, r: Rect, s: &Scopes) {
    grid(ui, r, true);
    let h = &s.histogram;
    for (v, c) in [
        (&h.luma, Color32::from_gray(200)),
        (&h.red, Color32::from_rgb(240, 80, 80)),
        (&h.green, Color32::from_rgb(80, 210, 110)),
        (&h.blue, Color32::from_rgb(90, 140, 255)),
    ] {
        let l = levels(v, 128);
        let at = |i: usize| {
            pos2(r.left() + r.width() * i as f32 / (l.len() - 1) as f32, r.bottom() - l[i] * r.height())
        };
        let mut m = Mesh::default();
        for i in 0..l.len() {
            let p = at(i);
            m.colored_vertex(p, c.gamma_multiply(0.3));
            m.colored_vertex(pos2(p.x, r.bottom()), c.gamma_multiply(0.1));
            if i > 0 {
                let k = i as u32 * 2;
                m.add_triangle(k - 2, k - 1, k);
                m.add_triangle(k - 1, k + 1, k);
            }
        }
        ui.painter().add(Shape::mesh(m));
        ui.painter().add(Shape::line(
            (0..l.len()).map(at).collect::<Vec<Pos2>>(),
            Stroke::new(1.2, c.gamma_multiply(0.8)),
        ));
    }
}

fn image(app: &mut App, ui: &Ui, r: Rect, s: &Arc<Scopes>, kind: Kind) {
    let st = &mut app.color.scopes;
    if !st.tex.as_ref().is_some_and(|x| Arc::ptr_eq(&x.0, s) && x.1 == kind) {
        let i = match kind {
            Kind::Vectorscope => &s.vectorscope,
            Kind::Parade => &s.parade,
            _ => &s.waveform,
        };
        let c = egui::ColorImage::from_rgba_unmultiplied([i.width as usize, i.height as usize], &i.rgba);
        st.tex = Some((s.clone(), kind, ui.ctx().load_texture("scope", c, TextureOptions::LINEAR)));
    }
    let Some((_, _, tex)) = &st.tex else { return };
    let r = if kind == Kind::Vectorscope {
        Rect::from_center_size(r.center(), egui::Vec2::splat(r.height().min(r.width())))
    } else {
        grid(ui, r, false);
        r
    };
    if kind == Kind::Vectorscope {
        let (c, rad, line) = (r.center(), r.width() * 0.5, Stroke::new(1.0, theme::BORDER));
        for k in [0.5, 1.0] {
            ui.painter().circle_stroke(c, rad * k, line);
        }
        ui.painter().hline(r.x_range(), c.y, line);
        ui.painter().vline(c.x, r.y_range(), line);
        // Where skin of any tone falls: the same hue with more or less colour.
        let skin = Stroke::new(1.5, theme::KEY.gamma_multiply(0.7));
        ui.painter().line_segment([c, c + vec2(-0.545, -0.838) * rad], skin);
    }
    ui.painter().image(tex.id(), r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn black_bars_do_not_flatten_the_histogram() {
        let mut h = [0u32; 256];
        h[0] = 1_000_000;
        h[100] = 100;
        h[200] = 25;
        let l = levels(&h, 64);
        assert_eq!((l.len(), l[0], l[25], l[50]), (64, 1.0, 1.0, 0.5));
        assert!(levels(&[0; 256], 64).iter().all(|v| *v == 0.0));
    }
}
