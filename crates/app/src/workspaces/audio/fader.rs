//! Faders and level meters. Both use the same scale, so a mark of 0 dB is at the same height for the two.
use super::desk::{SILENCE, TOP};
use crate::{i18n::number, theme, widgets};
use egui::{
    Align2, Color32, CursorIcon, Id, Key, Painter, Rect, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2,
    vec2,
};

/// dB against height (0 bottom, 1 top). Most of the room is for what is used most.
const SCALE: [(f32, f32); 9] = [
    (SILENCE, 0.0),
    (-60.0, 0.04),
    (-40.0, 0.17),
    (-20.0, 0.42),
    (-10.0, 0.6),
    (-5.0, 0.7),
    (0.0, 0.8),
    (6.0, 0.91),
    (TOP, 1.0),
];
/// Marks with a number.
const MARKS: [f32; 8] = [12.0, 6.0, 0.0, -5.0, -10.0, -20.0, -40.0, -60.0];
/// Room over and under the travel, half a handle.
const PAD: f32 = 11.0;

/// Height of a level, 0..=1.
pub fn height(db: f32) -> f32 {
    let db = db.clamp(SILENCE, TOP);
    let i = SCALE.partition_point(|s| s.0 <= db).clamp(1, SCALE.len() - 1);
    let (a, b) = (SCALE[i - 1], SCALE[i]);
    a.1 + (b.1 - a.1) * (db - a.0) / (b.0 - a.0)
}
/// Level at a height.
pub fn level(k: f32) -> f32 {
    let k = k.clamp(0.0, 1.0);
    let i = SCALE.partition_point(|s| s.1 <= k).clamp(1, SCALE.len() - 1);
    let (a, b) = (SCALE[i - 1], SCALE[i]);
    a.0 + (b.0 - a.0) * (k - a.1) / (b.1 - a.1)
}
/// `+3 dB`, `-2,5 dB`, or the sign of infinity for silence.
pub fn db_text(v: f32) -> String {
    if v <= SILENCE + 0.5 {
        return "−∞ dB".into();
    }
    format!("{}{} dB", if v > 0.04 { "+" } else { "" }, number(v as f64, 1))
}
/// Linear to dB, never below silence.
pub fn to_db(v: f32) -> f32 {
    if v > 1.6e-5 { 20.0 * v.log10() } else { SILENCE }
}

fn y(r: Rect, db: f32) -> f32 {
    r.bottom() - PAD - height(db) * (r.height() - 2.0 * PAD)
}

/// Numbers of the scale, aligned to the right of `r`, and faint lines up to `to`.
pub fn marks(p: &Painter, r: Rect, to: f32) {
    let small = r.height() < 190.0;
    for m in MARKS {
        if small && matches!(m, 6.0 | -5.0 | -60.0) {
            continue;
        }
        let y = y(r, m);
        let zero = m == 0.0;
        p.hline(
            r.right() + 3.0..=to,
            y,
            Stroke::new(1.0, if zero { theme::TEXT_FAINT } else { theme::RAISED_2 }),
        );
        p.text(
            pos2(r.right(), y),
            Align2::RIGHT_CENTER,
            number(m.abs() as f64, 0),
            if zero { theme::semibold(10.5) } else { theme::regular(10.0) },
            if zero { theme::TEXT } else { theme::TEXT_FAINT },
        );
    }
}

/// What happened to a fader.
#[derive(Clone, Copy, Default, Debug)]
pub struct Moved {
    /// Value asked for.
    pub value: Option<f32>,
    /// It is being held.
    pub held: bool,
}

/// Vertical fader in `r`. Double click goes to 0 dB.
pub fn fader(ui: &mut Ui, r: Rect, id: Id, v: f32, label: &str, tip: &str) -> Moved {
    let resp = ui.interact(r, id, Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::slider(true, v as f64, label));
    let handle =
        |v: f32| Rect::from_center_size(pos2(r.center().x, y(r, v)), vec2((r.width() - 4.0).min(34.0), 20.0));
    let mut out = Moved { held: resp.dragged(), ..Default::default() };
    if resp.double_clicked() {
        out.value = Some(0.0);
    }
    if resp.drag_started()
        && let Some(o) = ui.input(|i| i.pointer.press_origin())
    {
        // Taken by the handle it does not jump; taken somewhere else it comes to the pointer.
        let h = handle(v);
        ui.data_mut(|d| d.insert_temp(id, if h.contains(o) { o.y - h.center().y } else { 0.0 }));
    }
    if resp.dragged()
        && let Some(p) = resp.interact_pointer_pos()
    {
        let at = p.y - ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
        let n = if (at - y(r, 0.0)).abs() < 3.0 {
            0.0
        } else {
            (level((r.bottom() - PAD - at) / (r.height() - 2.0 * PAD)) * 10.0).round() / 10.0
        };
        out.value = Some(if n < -72.0 { SILENCE } else { n });
    }
    if resp.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(id, egui::EventFilter { vertical_arrows: true, ..Default::default() })
        });
        let d = ui.input(|i| i.num_presses(Key::ArrowUp) as f32 - i.num_presses(Key::ArrowDown) as f32);
        if d != 0.0 {
            out.value = Some((v + d * 0.5).clamp(SILENCE, TOP));
        }
    }
    let p = ui.painter();
    let groove = Rect::from_min_max(
        pos2(r.center().x - 2.5, r.top() + PAD - 4.0),
        pos2(r.center().x + 2.5, r.bottom() - PAD + 4.0),
    );
    p.rect_filled(groove, 2.5, theme::BG);
    let h = handle(out.value.unwrap_or(v));
    let hot = resp.hovered() || resp.dragged();
    p.rect_filled(h.translate(vec2(0.0, 2.0)), 5.0, Color32::from_black_alpha(90));
    p.rect_filled(h, 5.0, if hot { Color32::WHITE } else { Color32::from_rgb(0xC6, 0xCB, 0xD5) });
    p.rect_filled(
        Rect::from_center_size(h.center(), vec2(h.width() - 8.0, 2.5)),
        1.0,
        if resp.dragged() { theme::ACCENT } else { theme::PANEL },
    );
    widgets::focus_ring(ui, &resp, h.expand(2.0), 6.0);
    let resp = resp.on_hover_cursor(CursorIcon::ResizeVertical);
    if !resp.dragged() {
        resp.on_hover_text(tip);
    }
    out
}

/// What a meter shows: levels that rise at once and fall slowly, the last peak, and whether it went over the limit.
#[derive(Clone, Copy, Debug)]
pub struct Levels {
    level: [f32; 2],
    hold: [f32; 2],
    since: [f64; 2],
    /// Some sample went over 0 dB.
    pub clipped: bool,
}
impl Default for Levels {
    fn default() -> Self {
        Self { level: [SILENCE; 2], hold: [SILENCE; 2], since: [0.0; 2], clipped: false }
    }
}
impl Levels {
    /// New peaks (linear) at `now`, `dt` seconds after the last ones.
    pub fn feed(&mut self, peak: [f32; 2], now: f64, dt: f32) {
        for c in 0..2 {
            let v = to_db(peak[c]);
            self.level[c] = v.max(self.level[c] - 34.0 * dt).max(SILENCE);
            if v >= self.hold[c] {
                (self.hold[c], self.since[c]) = (v, now);
            } else if now - self.since[c] > 1.4 {
                self.hold[c] = (self.hold[c] - 26.0 * dt).max(self.level[c]);
            }
        }
        self.clipped |= peak[0].max(peak[1]) > 1.0;
    }
    /// Still falling: it has to be drawn again.
    pub fn moving(&self) -> bool {
        self.level.iter().chain(&self.hold).any(|v| *v > SILENCE)
    }
}

/// Two bars with the colours of a traffic light and a line on the last peak.
pub fn meter(p: &Painter, r: Rect, l: &Levels, dim: bool) {
    let w = (r.width() - 2.0) * 0.5;
    for c in 0..2 {
        let b = Rect::from_min_size(
            pos2(r.left() + (w + 2.0) * c as f32, r.top() + PAD - 2.0),
            vec2(w, r.height() - 2.0 * PAD + 4.0),
        );
        p.rect_filled(b, 2.0, theme::BG);
        let top = y(r, l.level[c]);
        for (from, to, col) in
            [(SILENCE, -12.0, theme::OK), (-12.0, -3.0, theme::KEY), (-3.0, TOP, theme::DANGER)]
        {
            let (a, z) = (y(r, to).max(top), y(r, from));
            if a < z - 0.2 {
                p.rect_filled(
                    Rect::from_min_max(pos2(b.left(), a), pos2(b.right(), z)),
                    1.0,
                    if dim { col.gamma_multiply(0.35) } else { col },
                );
            }
        }
        if l.hold[c] > -60.0 {
            let col = if l.hold[c] > -3.0 {
                theme::DANGER
            } else if l.hold[c] > -12.0 {
                theme::KEY
            } else {
                theme::OK
            };
            p.hline(b.x_range(), y(r, l.hold[c]), Stroke::new(1.5, col));
        }
    }
}

/// Small horizontal knob between left and right. Returns the value asked for and whether it is being held.
pub fn pan(ui: &mut Ui, r: Rect, id: Id, v: f32, label: &str, tip: &str) -> Moved {
    let resp = ui.interact(r, id, Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::slider(true, v as f64 * 100.0, label));
    let mut out = Moved { held: resp.dragged(), ..Default::default() };
    let (a, b, m) = (r.left() + 8.0, r.right() - 8.0, r.center().x);
    if resp.double_clicked() {
        out.value = Some(0.0);
    } else if resp.dragged()
        && let Some(p) = resp.interact_pointer_pos()
    {
        out.value = Some(if (p.x - m).abs() < 4.0 {
            0.0
        } else {
            (((p.x - a) / (b - a)).clamp(0.0, 1.0) * 200.0 - 100.0).round() / 100.0
        });
    }
    if resp.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, ..Default::default() })
        });
        let d = ui.input(|i| i.num_presses(Key::ArrowRight) as f32 - i.num_presses(Key::ArrowLeft) as f32);
        if d != 0.0 {
            out.value = Some((v + d * 0.05).clamp(-1.0, 1.0));
        }
    }
    let v = out.value.unwrap_or(v);
    let (x, y) = (m + (b - a) * 0.5 * v, r.bottom() - 9.0);
    let p = ui.painter();
    let bar = |x0: f32, x1: f32, c: Color32| {
        p.rect_filled(Rect::from_min_max(pos2(x0.min(x1), y - 2.0), pos2(x0.max(x1), y + 2.0)), 2.0, c);
    };
    bar(a - 2.0, b + 2.0, theme::BG);
    bar(m, x, theme::ACCENT);
    p.vline(m, y - 4.0..=y + 4.0, Stroke::new(1.0, theme::TEXT_FAINT));
    p.circle_filled(
        pos2(x, y),
        5.5,
        if resp.hovered() || resp.dragged() {
            Color32::WHITE
        } else {
            theme::mix(theme::TEXT_DIM, Color32::WHITE, 0.5)
        },
    );
    p.text(
        pos2(m, r.top() + 6.0),
        Align2::CENTER_CENTER,
        pan_text(v),
        theme::regular(10.5),
        if v == 0.0 { theme::TEXT_FAINT } else { theme::TEXT_DIM },
    );
    if resp.has_focus() {
        p.rect_stroke(r, 5.0, Stroke::new(1.5, theme::ACCENT), StrokeKind::Inside);
    }
    let resp = resp.on_hover_cursor(CursorIcon::ResizeHorizontal);
    if !resp.dragged() {
        resp.on_hover_text(tip);
    }
    out
}
/// `Centro`, `Izq. 30` or `Der. 30`.
pub fn pan_text(v: f32) -> String {
    let n = number((v.abs() * 100.0) as f64, 0);
    if v.abs() < 0.005 {
        crate::i18n::t("audio.pan.center").into()
    } else {
        crate::i18n::tf(if v < 0.0 { "audio.pan.left" } else { "audio.pan.right" }, &[("n", &n)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_scale_goes_and_comes_back() {
        for db in [-96.0, -70.0, -60.0, -33.0, -12.0, -1.5, 0.0, 4.0, 12.0] {
            assert!((level(height(db)) - db).abs() < 0.01, "{db}");
        }
        assert_eq!((height(-500.0), height(500.0), height(0.0)), (0.0, 1.0, 0.8));
    }
    #[test]
    fn meters_hold_the_peak_and_then_let_it_fall() {
        let mut l = Levels::default();
        l.feed([0.5, 0.0], 0.0, 0.016);
        assert!((l.hold[0] + 6.02).abs() < 0.01 && !l.clipped);
        let mut t = 0.0;
        while t < 1.3 {
            t += 0.02;
            l.feed([0.0; 2], t, 0.02);
        }
        assert!((l.hold[0] + 6.02).abs() < 0.01 && l.level[0] < -45.0);
        while t < 6.0 {
            t += 0.02;
            l.feed([0.0; 2], t, 0.02);
        }
        assert!(!l.moving());
        l.feed([0.1, 1.01], t, 0.02);
        l.feed([0.0; 2], t + 1.0, 1.0);
        assert!(l.clipped);
    }
    #[test]
    fn values_read_well() {
        assert_eq!(
            (db_text(-2.5), db_text(3.0), db_text(0.0), db_text(SILENCE)),
            ("-2,5 dB".into(), "+3 dB".into(), "0 dB".into(), "−∞ dB".into())
        );
    }
}
