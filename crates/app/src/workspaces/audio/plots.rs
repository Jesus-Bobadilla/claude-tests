//! Pictures of what an effect does, which can be changed by dragging them.
use crate::{
    i18n::{number, t, tf},
    theme,
};
use egui::{
    Align2, Color32, CursorIcon, Mesh, Pos2, Rect, Role, Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo,
    pos2, vec2,
};
use ve_core::{Effect, Time};

/// New values for parameters of the effect.
pub type Changes = Vec<(&'static str, f32)>;

/// A point of the equaliser: its name and the parameters for both directions and for the wheel.
struct Band {
    name: &'static str,
    freq: &'static str,
    gain: Option<&'static str>,
    q: Option<&'static str>,
    limits: (f32, f32),
}
const BANDS: [Band; 6] = [
    Band { name: "audio.eq.low_cut", freq: "low_cut", gain: None, q: None, limits: (10.0, 1000.0) },
    Band { name: "audio.eq.low", freq: "low_freq", gain: Some("low_gain"), q: None, limits: (20.0, 1000.0) },
    Band {
        name: "audio.eq.mid1",
        freq: "mid1_freq",
        gain: Some("mid1_gain"),
        q: Some("mid1_q"),
        limits: (50.0, 5000.0),
    },
    Band {
        name: "audio.eq.mid2",
        freq: "mid2_freq",
        gain: Some("mid2_gain"),
        q: Some("mid2_q"),
        limits: (200.0, 16000.0),
    },
    Band {
        name: "audio.eq.high",
        freq: "high_freq",
        gain: Some("high_gain"),
        q: None,
        limits: (1000.0, 20000.0),
    },
    Band { name: "audio.eq.high_cut", freq: "high_cut", gain: None, q: None, limits: (1000.0, 22000.0) },
];
const LOW: f32 = 20.0;
const HIGH: f32 = 20000.0;
/// dB shown over and under the middle line.
const SPAN: f32 = 24.0;

/// Frequency to 0..=1, each octave as wide as the others.
fn place(hz: f32) -> f32 {
    ((hz / LOW).max(1e-6).ln() / (HIGH / LOW).ln()).clamp(0.0, 1.0)
}
fn hertz(k: f32) -> f32 {
    LOW * ((HIGH / LOW).ln() * k.clamp(0.0, 1.0)).exp()
}
fn hz_text(v: f32) -> String {
    if v >= 1000.0 {
        format!("{} kHz", number(v as f64 / 1000.0, 1))
    } else {
        format!("{} Hz", number(v as f64, 0))
    }
}
/// Values for a band taken to a place. The ends of the scale switch the cuts off.
fn moved(b: &Band, k: f32, db: f32) -> Changes {
    let hz = match b.freq {
        "low_cut" if k <= 0.012 => 10.0,
        "high_cut" if k >= 0.988 => 22000.0,
        _ => {
            let v = hertz(k).clamp(b.limits.0, b.limits.1);
            if v < 200.0 { v.round() } else { (v / 10.0).round() * 10.0 }
        }
    };
    let mut v = vec![(b.freq, hz)];
    if let Some(g) = b.gain {
        let db = db.clamp(-SPAN, SPAN);
        v.push((g, if db.abs() < 0.7 { 0.0 } else { (db * 10.0).round() / 10.0 }));
    }
    v
}

fn fill(ui: &Ui, r: Rect, pts: &[Pos2], base: f32, c: Color32) {
    let mut m = Mesh::default();
    for w in pts.windows(2) {
        let i = m.vertices.len() as u32;
        for p in [w[0], w[1], pos2(w[1].x, base), pos2(w[0].x, base)] {
            m.colored_vertex(p, c);
        }
        m.add_triangle(i, i + 1, i + 2);
        m.add_triangle(i, i + 2, i + 3);
    }
    ui.painter().with_clip_rect(r.intersect(ui.clip_rect())).add(Shape::mesh(m));
}

/// Curve of an equaliser. Each point moves in frequency and gain, the wheel makes it wider or narrower and a double click
/// leaves it flat.
pub fn eq(ui: &mut Ui, e: &Effect, at: Time, rate: u32) -> Changes {
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(vec2(w, 178.0), Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::labeled(Role::Slider, true, t("fx.eq")));
    let plot = Rect::from_min_max(r.min + vec2(8.0, 18.0), r.max - vec2(8.0, 16.0));
    let to = |k: f32, db: f32| {
        pos2(plot.left() + k * plot.width(), plot.center().y - db / SPAN * plot.height() * 0.5)
    };
    let value = |p: &str| e.float(p, at);
    let point = |b: &Band| to(place(value(b.freq)), b.gain.map_or(0.0, value));
    let near = |p: Pos2| {
        BANDS
            .iter()
            .enumerate()
            .map(|(i, b)| (i, point(b).distance(p)))
            .filter(|x| x.1 < 22.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|x| x.0)
    };
    let key = resp.id;
    let mut out = vec![];
    let hover = resp.hover_pos().and_then(near);
    if resp.drag_started()
        && let Some(o) = ui.input(|i| i.pointer.press_origin())
    {
        let n = near(o);
        ui.data_mut(|d| d.insert_temp(key, n));
    }
    let held = if resp.dragged() { ui.data(|d| d.get_temp::<Option<usize>>(key)).flatten() } else { None };
    if let (Some(i), Some(p)) = (held, resp.interact_pointer_pos()) {
        out = moved(
            &BANDS[i],
            (p.x - plot.left()) / plot.width(),
            (plot.center().y - p.y) / (plot.height() * 0.5) * SPAN,
        );
    } else if resp.double_clicked()
        && let Some(i) = hover
    {
        let b = &BANDS[i];
        out.push(match (b.gain, b.freq) {
            (Some(g), _) => (g, 0.0),
            (None, "low_cut") => ("low_cut", 10.0),
            _ => ("high_cut", 22000.0),
        });
    } else if let Some(q) = hover.and_then(|i| BANDS[i].q) {
        let d = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
        if d != 0.0 {
            out.push((q, (value(q) * (d * 0.006).exp()).clamp(0.1, 10.0)));
        }
    }
    out.retain(|(p, v)| (value(p) - v).abs() > 1e-4);

    let p = ui.painter().clone();
    p.rect_filled(r, 8.0, theme::SUNKEN);
    for f in [50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0] {
        let x = to(place(f), 0.0).x;
        p.vline(x, plot.y_range(), Stroke::new(1.0, theme::BORDER.gamma_multiply(0.55)));
        if matches!(f as i32, 50 | 200 | 1000 | 5000 | 10000) {
            p.text(
                pos2(x, r.bottom() - 8.0),
                Align2::CENTER_CENTER,
                if f >= 1000.0 { format!("{}k", f as i32 / 1000) } else { (f as i32).to_string() },
                theme::regular(10.0),
                theme::TEXT_FAINT,
            );
        }
    }
    for g in [-12.0, 0.0, 12.0] {
        let y = to(0.0, g).y;
        p.hline(
            plot.x_range(),
            y,
            Stroke::new(1.0, if g == 0.0 { theme::RAISED_2 } else { theme::BORDER.gamma_multiply(0.55) }),
        );
    }
    for (f, k) in [
        (50.0, "audio.eq.zone.low"),
        (300.0, "audio.eq.zone.body"),
        (2000.0, "audio.eq.zone.voice"),
        (9500.0, "audio.eq.zone.air"),
    ] {
        p.text(
            pos2(to(place(f), 0.0).x, r.top() + 10.0),
            Align2::CENTER_CENTER,
            t(k),
            theme::regular(10.5),
            theme::TEXT_FAINT,
        );
    }
    let n = (plot.width() / 2.0).max(16.0) as usize;
    let freqs: Vec<f32> = (0..=n).map(|i| hertz(i as f32 / n as f32)).collect();
    let pts: Vec<Pos2> = ve_audio::eq_response_at(e, at, &freqs, rate)
        .iter()
        .enumerate()
        .map(|(i, g)| to(i as f32 / n as f32, g.clamp(-SPAN - 6.0, SPAN + 6.0)))
        .collect();
    fill(ui, plot, &pts, to(0.0, 0.0).y, theme::ACCENT.gamma_multiply(if e.enabled { 0.22 } else { 0.08 }));
    p.with_clip_rect(plot.expand2(vec2(2.0, 2.0)).intersect(ui.clip_rect()))
        .add(Shape::line(pts, Stroke::new(2.0, if e.enabled { theme::ACCENT } else { theme::TEXT_FAINT })));
    let active = held.or(hover);
    for (i, b) in BANDS.iter().enumerate() {
        let (c, on) = (point(b), active == Some(i));
        if b.gain.is_some() {
            p.circle(
                c,
                if on { 7.5 } else { 6.0 },
                if on { theme::ACCENT } else { theme::PANEL },
                Stroke::new(2.0, Color32::WHITE),
            );
        } else {
            // Cuts are doors at both sides.
            p.rect(
                Rect::from_center_size(c, vec2(7.0, 20.0)),
                3.0,
                if on { theme::ACCENT } else { theme::PANEL },
                Stroke::new(1.5, if on { Color32::WHITE } else { theme::TEXT_DIM }),
                StrokeKind::Inside,
            );
        }
    }
    p.rect_stroke(r, 8.0, Stroke::new(1.0, theme::BORDER), StrokeKind::Inside);
    if active.is_some() {
        ui.ctx().set_cursor_icon(if held.is_some() { CursorIcon::Grabbing } else { CursorIcon::Grab });
    }
    let text = match active.map(|i| &BANDS[i]) {
        None => t("audio.eq.help").to_owned(),
        Some(b) => {
            let f = value(b.freq);
            match b.gain {
                Some(g) => {
                    format!("{}  ·  {}  ·  {}", t(b.name), hz_text(f), super::fader::db_text(value(g)))
                }
                None if f <= 10.5 || f >= 21500.0 => format!("{}  ·  {}", t(b.name), t("audio.eq.cut_off")),
                None => tf(&format!("{}.at", b.name), &[("f", &hz_text(f))]),
            }
        }
    };
    line(ui, &text, active.is_some());
    out
}
/// One line of help that changes with what is under the pointer.
fn line(ui: &mut Ui, text: &str, strong: bool) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
    let g = crate::widgets::elide(
        ui,
        text,
        theme::regular(11.5),
        if strong { theme::TEXT } else { theme::TEXT_FAINT },
        r.width(),
    );
    ui.painter().galley(pos2(r.left() + 2.0, r.center().y - g.size().y * 0.5), g, theme::TEXT);
}

/// Range of levels drawn for a compressor.
const FLOOR: f32 = -60.0;
/// What goes in against what comes out, with how much is being lowered now. The corner and the right end can be dragged.
pub fn compressor(ui: &mut Ui, e: &Effect, at: Time, reduction: f32) -> Changes {
    let w = ui.available_width();
    let (full, _) = ui.allocate_exact_size(vec2(w, 142.0), Sense::hover());
    let r = full.with_max_x(full.right() - 50.0);
    let resp = ui.interact(r, ui.scope_id().with("comp"), Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::labeled(Role::Slider, true, t("fx.compressor")));
    let plot = r.shrink(9.0);
    let to = |i: f32, o: f32| {
        pos2(
            plot.left() + (i - FLOOR) / -FLOOR * plot.width(),
            plot.bottom() - (o - FLOOR) / -FLOOR * plot.height(),
        )
    };
    let from = |p: Pos2| {
        (
            (p.x - plot.left()) / plot.width() * -FLOOR + FLOOR,
            (plot.bottom() - p.y) / plot.height() * -FLOOR + FLOOR,
        )
    };
    let (thr, ratio, makeup) = (e.float("threshold", at), e.float("ratio", at), e.float("makeup", at));
    let end = thr - thr / ratio.max(1.0);
    let handles = [to(thr, (thr + makeup).min(0.0)), to(0.0, (end + makeup).min(0.0))];
    let near = |p: Pos2| {
        (0..2)
            .map(|i| (i, handles[i].distance(p)))
            .filter(|x| x.1 < 22.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|x| x.0)
    };
    let hover = resp.hover_pos().and_then(near);
    if resp.drag_started()
        && let Some(o) = ui.input(|i| i.pointer.press_origin())
    {
        let n = near(o);
        ui.data_mut(|d| d.insert_temp(resp.id, n));
    }
    let held =
        if resp.dragged() { ui.data(|d| d.get_temp::<Option<usize>>(resp.id)).flatten() } else { None };
    let mut out = vec![];
    if let (Some(i), Some(q)) = (held, resp.interact_pointer_pos()) {
        let (x, y) = from(q);
        if i == 0 {
            out.push(("threshold", (x.clamp(FLOOR, 0.0) * 2.0).round() / 2.0));
        } else if thr < -0.5 {
            out.push(("ratio", (ratio_for(thr, y - makeup) * 10.0).round() / 10.0));
        }
    }
    out.retain(|(p, v)| (e.float(p, at) - v).abs() > 1e-4);
    let p = ui.painter().clone();
    p.rect_filled(r, 8.0, theme::SUNKEN);
    for k in 1..4 {
        let v = FLOOR + k as f32 * 15.0;
        p.vline(to(v, 0.0).x, plot.y_range(), Stroke::new(1.0, theme::BORDER.gamma_multiply(0.55)));
        p.hline(plot.x_range(), to(0.0, v).y, Stroke::new(1.0, theme::BORDER.gamma_multiply(0.55)));
    }
    p.line_segment([to(FLOOR, FLOOR), to(0.0, 0.0)], Stroke::new(1.0, theme::RAISED_2));
    let n = 80;
    let xs: Vec<f32> = (0..=n).map(|i| FLOOR - FLOOR * i as f32 / n as f32).collect();
    let pts: Vec<Pos2> =
        ve_audio::compressor_curve(e, at, &xs).iter().zip(&xs).map(|(o, i)| to(*i, *o)).collect();
    let ink = p.with_clip_rect(plot.expand(2.0).intersect(ui.clip_rect()));
    ink.vline(to(thr, 0.0).x, plot.y_range(), Stroke::new(1.0, theme::KEY.gamma_multiply(0.5)));
    ink.add(Shape::line(pts, Stroke::new(2.0, if e.enabled { theme::ACCENT } else { theme::TEXT_FAINT })));
    for (i, h) in handles.iter().enumerate() {
        let on = held.or(hover) == Some(i);
        p.circle(
            *h,
            if on { 7.5 } else { 6.0 },
            if on { theme::ACCENT } else { theme::PANEL },
            Stroke::new(2.0, Color32::WHITE),
        );
    }
    for (a, s, k) in [
        (Align2::RIGHT_BOTTOM, pos2(plot.right(), plot.bottom()), "audio.comp.in"),
        (Align2::LEFT_TOP, plot.min, "audio.comp.out"),
    ] {
        p.text(s, a, t(k), theme::regular(10.0), theme::TEXT_FAINT);
    }
    p.rect_stroke(r, 8.0, Stroke::new(1.0, theme::BORDER), StrokeKind::Inside);
    if held.or(hover).is_some() {
        ui.ctx().set_cursor_icon(if held.or(hover) == Some(0) {
            CursorIcon::ResizeHorizontal
        } else {
            CursorIcon::ResizeVertical
        });
    }
    // How much is being lowered, from the top.
    let b = Rect::from_min_max(pos2(r.right() + 16.0, r.top()), pos2(r.right() + 28.0, r.bottom() - 18.0));
    p.rect_filled(b, 3.0, theme::RAISED_2);
    p.rect_filled(b.with_max_y(b.top() + (reduction / 24.0).clamp(0.0, 1.0) * b.height()), 3.0, theme::KEY);
    for k in [0.0, 12.0, 24.0] {
        p.text(
            pos2(b.right() + 4.0, b.top() + 5.0 + k / 24.0 * (b.height() - 10.0)),
            Align2::LEFT_CENTER,
            number(k as f64, 0),
            theme::regular(9.5),
            theme::TEXT_FAINT,
        );
    }
    p.text(
        pos2(b.center().x + 4.0, r.bottom() - 7.0),
        Align2::CENTER_CENTER,
        format!("−{}", number(reduction as f64, 0)),
        theme::medium(11.0),
        if reduction > 0.5 { theme::KEY } else { theme::TEXT_FAINT },
    );
    line(
        ui,
        t(match held.or(hover) {
            Some(0) => "audio.comp.threshold",
            Some(_) => "audio.comp.ratio",
            None => "audio.comp.help",
        }),
        held.or(hover).is_some(),
    );
    out
}
/// Ratio with which the loudest sound (0 dB) comes out at `out`.
fn ratio_for(threshold: f32, out: f32) -> f32 {
    let up = out - threshold;
    if up <= 0.0 { 20.0 } else { (-threshold / up).clamp(1.0, 20.0) }
}

/// Bar with how much an effect is lowering the sound now.
pub fn lowering(ui: &mut Ui, reduction: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
    let p = ui.painter();
    p.text(r.left_center(), Align2::LEFT_CENTER, t("audio.lowering"), theme::regular(12.0), theme::TEXT_DIM);
    let b = Rect::from_min_max(
        pos2(r.left() + 110.0, r.center().y - 3.0),
        pos2(r.right() - 52.0, r.center().y + 3.0),
    );
    p.rect_filled(b, 3.0, theme::SUNKEN);
    p.rect_filled(b.with_max_x(b.left() + (reduction / 40.0).clamp(0.0, 1.0) * b.width()), 3.0, theme::KEY);
    p.text(
        r.right_center(),
        Align2::RIGHT_CENTER,
        format!("−{} dB", number(reduction as f64, 0)),
        theme::regular(11.5),
        if reduction > 0.5 { theme::KEY } else { theme::TEXT_FAINT },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use ve_core::effects::ParamKind;
    #[test]
    fn frequencies_go_and_come_back() {
        for f in [20.0, 100.0, 1000.0, 20000.0] {
            assert!((hertz(place(f)) / f - 1.0).abs() < 1e-3, "{f}");
        }
        assert!((place(200.0) - 1.0 / 3.0).abs() < 1e-4 && place(10.0) == 0.0);
    }
    #[test]
    fn points_stay_inside_the_limits_of_the_effect() {
        let d = ve_core::effects::def("eq").unwrap();
        for b in &BANDS {
            for k in [-1.0, 0.0, 0.3, 0.7, 1.0, 2.0] {
                for (p, v) in moved(b, k, k * 90.0 - 45.0) {
                    let Some(ParamKind::Float { min, max, .. }) =
                        d.params.iter().find(|x| x.id == p).map(|x| &x.kind)
                    else {
                        panic!("{p}")
                    };
                    assert!((*min..=*max).contains(&v), "{p} {v}");
                }
            }
        }
        assert_eq!((moved(&BANDS[0], 0.0, 0.0)[0].1, moved(&BANDS[5], 1.0, 0.0)[0].1), (10.0, 22000.0));
    }
    #[test]
    fn the_end_of_the_compressor_gives_its_ratio() {
        for r in [1.0, 2.5, 8.0] {
            let thr = -24.0f32;
            assert!((ratio_for(thr, thr - thr / r) - r).abs() < 1e-3);
        }
        assert_eq!((ratio_for(-20.0, -40.0), ratio_for(-20.0, 30.0)), (20.0, 1.0));
    }
}
