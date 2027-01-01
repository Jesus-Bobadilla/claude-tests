//! Colour wheel for shadows, midtones and highlights.
use crate::theme;
use egui::{Color32, Mesh, Pos2, Role, Sense, Shape, Stroke, Ui, WidgetInfo, ecolor::Hsva, vec2};
use glam::Vec2;
use std::f32::consts::TAU;

/// Offsets (r, g, b) in -1..=1 of a point of the wheel. Red is on the right, as in the hue circle.
pub fn to_rgb(p: Vec2) -> [f32; 3] {
    let (a, m) = (p.y.atan2(p.x), p.length().min(1.0));
    [0.0, TAU / 3.0, TAU * 2.0 / 3.0].map(|h| m * (a - h).cos())
}
/// Point of the wheel for some offsets.
pub fn to_point(c: [f32; 3]) -> Vec2 {
    Vec2::new((2.0 * c[0] - c[1] - c[2]) / 3.0, (c[1] - c[2]) / 3f32.sqrt()).clamp_length_max(1.0)
}

/// Wheel of `size` points for r, g, b offsets, with a brightness slider under it (fourth value).
/// Double click goes back to neutral. Returns whether something changed.
pub fn wheel(ui: &mut Ui, label: &str, size: f32, v: &mut [f32; 4]) -> bool {
    let mut changed = false;
    ui.vertical(|ui| {
        ui.set_width(size);
        let (r, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click_and_drag());
        resp.widget_info(|| WidgetInfo::labeled(Role::Slider, true, label));
        let (c, rad) = (r.center(), size * 0.5 - 7.0);
        if resp.double_clicked() {
            v[..3].fill(0.0);
            changed = true;
        } else if resp.dragged()
            && let Some(p) = resp.interact_pointer_pos()
        {
            // Drag is relative and slow, so the small corrections that colour needs are possible.
            let fine = if ui.input(|i| i.modifiers.shift) { 0.25 } else { 1.0 };
            let d = resp.drag_delta() * fine / rad;
            let now = to_point([v[0], v[1], v[2]]);
            let next = if resp.drag_started() && (p - c).length() < rad && now == Vec2::ZERO {
                now
            } else {
                now + Vec2::new(d.x, -d.y)
            };
            if next != now {
                v[..3].copy_from_slice(&to_rgb(next.clamp_length_max(1.0)));
                changed = true;
            }
        }
        let p = ui.painter();
        const N: u32 = 64;
        let (mut ring, mut disc) = (Mesh::default(), Mesh::default());
        disc.colored_vertex(c, theme::RAISED);
        for i in 0..=N {
            let a = i as f32 / N as f32 * TAU;
            let dir = vec2(a.cos(), -a.sin());
            let col: Color32 = Hsva::new(a / TAU % 1.0, 0.75, 0.9, 1.0).into();
            ring.colored_vertex(c + dir * (rad + 1.0), col);
            ring.colored_vertex(c + dir * (rad + 5.5), col);
            disc.colored_vertex(c + dir * rad, theme::mix(theme::RAISED, col, 0.42));
            if i < N {
                let k = i * 2;
                ring.add_triangle(k, k + 1, k + 2);
                ring.add_triangle(k + 1, k + 3, k + 2);
                disc.add_triangle(0, i + 1, i + 2);
            }
        }
        p.add(Shape::mesh(disc));
        p.add(Shape::mesh(ring));
        let line = Stroke::new(1.0, Color32::from_white_alpha(28));
        p.line_segment([c - vec2(rad, 0.0), c + vec2(rad, 0.0)], line);
        p.line_segment([c - vec2(0.0, rad), c + vec2(0.0, rad)], line);
        let q = to_point([v[0], v[1], v[2]]);
        let at: Pos2 = c + vec2(q.x, -q.y) * rad;
        p.line_segment([c, at], Stroke::new(1.0, Color32::from_white_alpha(120)));
        p.circle(at, 5.5, Color32::TRANSPARENT, Stroke::new(2.0, Color32::WHITE));
        super::focus_ring(ui, &resp, r, size * 0.5);
        // Brightness.
        let (b, resp) = ui.allocate_exact_size(vec2(size, 18.0), Sense::click_and_drag());
        resp.widget_info(|| WidgetInfo::slider(true, v[3] as f64, label));
        let (x0, x1) = (b.left() + 8.0, b.right() - 8.0);
        if resp.double_clicked() {
            v[3] = 0.0;
            changed = true;
        } else if resp.dragged()
            && let Some(p) = resp.interact_pointer_pos()
        {
            let n = ((p.x - x0) / (x1 - x0) * 2.0 - 1.0).clamp(-1.0, 1.0);
            let n = if n.abs() < 0.04 { 0.0 } else { n };
            if n != v[3] {
                v[3] = n;
                changed = true;
            }
        }
        let mut m = Mesh::default();
        for (x, c) in [(x0, Color32::from_gray(15)), (x1, Color32::from_gray(225))] {
            m.colored_vertex(egui::pos2(x, b.center().y - 2.5), c);
            m.colored_vertex(egui::pos2(x, b.center().y + 2.5), c);
        }
        m.add_triangle(0, 1, 2);
        m.add_triangle(1, 3, 2);
        ui.painter().add(Shape::mesh(m));
        ui.painter().circle(
            egui::pos2(x0 + (x1 - x0) * (v[3] + 1.0) * 0.5, b.center().y),
            6.0,
            Color32::WHITE,
            Stroke::new(1.5, theme::PANEL),
        );
        ui.vertical_centered(|ui| ui.label(egui::RichText::new(label).size(12.0).color(theme::TEXT_DIM)));
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn points_and_offsets_agree() {
        for p in [Vec2::new(0.5, 0.2), Vec2::new(-0.3, 0.6), Vec2::new(0.1, -0.9)] {
            assert!((to_point(to_rgb(p)) - p).length() < 1e-5);
        }
        let red = to_rgb(Vec2::X);
        assert!(red[0] > 0.99 && red[1] < 0.0 && red[2] < 0.0 && red.iter().sum::<f32>().abs() < 1e-5);
    }
}
