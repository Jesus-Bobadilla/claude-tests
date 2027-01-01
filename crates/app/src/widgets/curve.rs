//! Curve of light: what comes in against what goes out.
use crate::theme;
use egui::{Color32, Pos2, Rect, Role, Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo};

/// Value of a curve with these points, without going past them (monotone cubic, flat outside).
pub fn eval(p: &[[f32; 2]], x: f32) -> f32 {
    let Some(first) = p.first() else { return x };
    let n = p.len();
    if n == 1 || x <= first[0] {
        return first[1];
    }
    if x >= p[n - 1][0] {
        return p[n - 1][1];
    }
    let slope = |i: usize| (p[i + 1][1] - p[i][1]) / (p[i + 1][0] - p[i][0]).max(1e-6);
    let tangent = |i: usize| {
        if i == 0 {
            return slope(0);
        }
        if i == n - 1 {
            return slope(n - 2);
        }
        let (a, b) = (slope(i - 1), slope(i));
        // Harmonic mean of both sides: zero at peaks, never overshoots.
        if a * b <= 0.0 {
            return 0.0;
        }
        let (h0, h1) = (p[i][0] - p[i - 1][0], p[i + 1][0] - p[i][0]);
        let (w1, w2) = (2.0 * h1 + h0, h1 + 2.0 * h0);
        (w1 + w2) / (w1 / a + w2 / b)
    };
    let i = p.partition_point(|q| q[0] <= x).clamp(1, n - 1) - 1;
    let h = (p[i + 1][0] - p[i][0]).max(1e-6);
    let s = (x - p[i][0]) / h;
    let (s2, s3) = (s * s, s * s * s);
    (2.0 * s3 - 3.0 * s2 + 1.0) * p[i][1]
        + (s3 - 2.0 * s2 + s) * h * tangent(i)
        + (3.0 * s2 - 2.0 * s3) * p[i + 1][1]
        + (s3 - s2) * h * tangent(i + 1)
}

/// Editor: click adds a point, drag moves it, double click or dragging it out removes it. `histogram` (0..=1, dark to
/// bright) is drawn behind. Returns whether the points changed.
pub fn curve(
    ui: &mut Ui,
    label: &str,
    size: egui::Vec2,
    pts: &mut Vec<[f32; 2]>,
    color: Color32,
    histogram: Option<&[f32]>,
) -> bool {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::labeled(Role::Slider, true, label));
    let inner = r.shrink(7.0);
    let to = |q: [f32; 2]| -> Pos2 {
        egui::pos2(inner.left() + q[0] * inner.width(), inner.bottom() - q[1] * inner.height())
    };
    let from = |p: Pos2| {
        [
            ((p.x - inner.left()) / inner.width()).clamp(0.0, 1.0),
            ((inner.bottom() - p.y) / inner.height()).clamp(0.0, 1.0),
        ]
    };
    let key = resp.id.with("point");
    let near = |pts: &[[f32; 2]], p: Pos2| {
        pts.iter()
            .enumerate()
            .map(|(i, q)| (i, to(*q).distance(p)))
            .filter(|x| x.1 < 12.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|x| x.0)
    };
    let mut changed = false;
    if pts.len() < 2 {
        *pts = vec![[0.0, 0.0], [1.0, 1.0]];
    }
    if let Some(p) = resp.interact_pointer_pos() {
        if resp.double_clicked() {
            match near(pts, p) {
                Some(i) if i > 0 && i + 1 < pts.len() => {
                    pts.remove(i);
                }
                _ => *pts = vec![[0.0, 0.0], [1.0, 1.0]],
            }
            changed = true;
        } else if (resp.is_pointer_button_down_on() || resp.clicked())
            && ui.input(|i| i.pointer.any_pressed())
        {
            // Only when it is pressed: the drag is noticed later, when a fast hand is already far from the point.
            let p = ui.input(|i| i.pointer.press_origin()).unwrap_or(p);
            let i = near(pts, p).unwrap_or_else(|| {
                let q = from(p);
                let i = pts.partition_point(|x| x[0] < q[0]).clamp(1, pts.len() - 1);
                pts.insert(i, q);
                changed = true;
                i
            });
            ui.data_mut(|d| d.insert_temp(key, i));
        } else if resp.dragged()
            && let Some(i) = ui.data(|d| d.get_temp::<usize>(key)).filter(|i| *i < pts.len())
        {
            let (mut q, last) = (from(p), pts.len() - 1);
            if i > 0 && i < last && !r.expand(30.0).contains(p) {
                pts.remove(i);
                ui.data_mut(|d| d.insert_temp(key, usize::MAX));
                changed = true;
            } else {
                let lo = if i == 0 { 0.0 } else { pts[i - 1][0] + 0.01 };
                let hi = if i == last { 1.0 } else { pts[i + 1][0] - 0.01 };
                q[0] = q[0].clamp(lo, hi.max(lo));
                if pts[i] != q {
                    pts[i] = q;
                    changed = true;
                }
            }
        }
    }
    let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    p.rect_filled(r, 8.0, theme::SUNKEN);
    if let Some(h) = histogram.filter(|h| !h.is_empty()) {
        let w = inner.width() / h.len() as f32;
        for (i, v) in h.iter().enumerate() {
            let x = inner.left() + w * i as f32;
            p.rect_filled(
                Rect::from_min_max(
                    egui::pos2(x, inner.bottom() - v.clamp(0.0, 1.0) * inner.height()),
                    egui::pos2(x + w + 0.3, inner.bottom()),
                ),
                0.0,
                theme::TEXT_FAINT.gamma_multiply(0.35),
            );
        }
    }
    let grid = Stroke::new(1.0, theme::BORDER);
    for k in 1..4 {
        let k = k as f32 / 4.0;
        p.vline(inner.left() + inner.width() * k, inner.y_range(), grid);
        p.hline(inner.x_range(), inner.top() + inner.height() * k, grid);
    }
    p.line_segment([to([0.0, 0.0]), to([1.0, 1.0])], Stroke::new(1.0, theme::RAISED_2));
    let n = (inner.width() / 2.0).max(8.0) as usize;
    p.add(Shape::line(
        (0..=n)
            .map(|i| {
                let x = i as f32 / n as f32;
                to([x, eval(pts, x).clamp(0.0, 1.0)])
            })
            .collect(),
        Stroke::new(2.0, color),
    ));
    let hover = resp.hover_pos().and_then(|q| near(pts, q));
    for (i, q) in pts.iter().enumerate() {
        p.circle(
            to(*q),
            if hover == Some(i) { 6.0 } else { 4.5 },
            theme::PANEL,
            Stroke::new(2.0, if hover == Some(i) { Color32::WHITE } else { color }),
        );
    }
    p.rect_stroke(r, 8.0, Stroke::new(1.0, theme::BORDER), StrokeKind::Inside);
    resp.on_hover_cursor(egui::CursorIcon::Crosshair);
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn passes_by_the_points_without_overshoot() {
        let p = [[0.0, 0.0], [0.3, 0.1], [0.5, 0.8], [1.0, 1.0]];
        for q in p {
            assert!((eval(&p, q[0]) - q[1]).abs() < 1e-5);
        }
        let mut last = -1.0;
        for i in 0..=200 {
            let y = eval(&p, i as f32 / 200.0);
            assert!(y >= last - 1e-5 && (0.0..=1.0).contains(&y));
            last = y;
        }
        assert!((eval(&[[0.0, 0.0], [1.0, 1.0]], 0.37) - 0.37).abs() < 1e-5);
    }
    #[test]
    fn a_fast_drag_adds_one_point() {
        use egui::{Event, Modifiers, PointerButton, vec2};
        let draw = |ui: &mut Ui, pts: &mut Vec<[f32; 2]>| {
            curve(ui, "Luz", vec2(214.0, 214.0), pts, Color32::WHITE, None);
        };
        let mut h = egui_kittest::Harness::builder()
            .with_size(vec2(260.0, 260.0))
            .build_ui_state(draw, vec![[0.0, 0.0], [1.0, 1.0]]);
        h.run_steps(2);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut at = egui::pos2(110.0, 130.0);
        h.hover_at(at);
        h.step();
        h.event(button(at, true));
        h.step();
        for _ in 0..5 {
            at += vec2(14.0, -9.0);
            h.hover_at(at);
            h.step();
        }
        h.event(button(at, false));
        h.run_steps(2);
        let pts = h.state().clone();
        assert_eq!(pts.len(), 3, "{pts:?}");
        assert!((pts[1][0] - (at.x - 15.0) / 200.0).abs() < 0.03, "it followed the pointer: {pts:?}");
    }
}
