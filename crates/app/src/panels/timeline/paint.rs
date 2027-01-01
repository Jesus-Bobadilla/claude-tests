//! Drawing of the ruler and the clips.
use super::{View, curves};
use crate::{
    app::{App, Row},
    i18n::{self, t},
    library,
    theme::{self, Kind, icon},
    widgets,
};
use egui::{Align2, Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use ve_core::{ops::Edge, *};
use ve_engine::Waveform;

/// Height of the strip with the name.
pub const NAME: f32 = 18.0;

/// Fraction of the height (0 bottom, 1 top) for a volume.
pub fn volume_height(db: f32) -> f32 {
    ((db + 40.0) / 52.0).clamp(0.0, 1.0)
}
/// Volume at a fraction of the height. The bottom is silence.
pub fn volume_at(k: f32) -> f32 {
    if k <= 0.005 { -60.0 } else { (k.min(1.0) * 52.0 - 40.0).clamp(-40.0, 12.0) }
}

/// Peaks in a rectangle. `at` gives the time and the gain for a fraction of the width.
pub fn wave(p: &Painter, r: Rect, w: &Waveform, c: Color32, at: impl Fn(f32) -> (Time, f32)) {
    let clip = p.clip_rect().intersect(r);
    if clip.width() <= 0.0 {
        return;
    }
    const STEP: f32 = 2.0;
    let (mid, half) = (r.center().y, r.height() * 0.5);
    let mut m = Mesh::default();
    // Columns stay with the clip while scrolling.
    let first = ((clip.left() - r.left()) / STEP).floor().max(0.0) as i32;
    let mut a = at(first as f32 * STEP / r.width());
    for i in first.. {
        let x = r.left() + i as f32 * STEP;
        if x > clip.right() {
            break;
        }
        let b = at(((i + 1) as f32 * STEP / r.width()).min(1.0));
        let (lo, hi) = w.range(a.0.min(b.0), a.0.max(b.0));
        // Root of the level: closer to what is heard, and quiet sounds can still be seen.
        let (y0, y1) =
            (mid - (hi * a.1).clamp(0.0, 1.0).sqrt() * half, mid + (-lo * a.1).clamp(0.0, 1.0).sqrt() * half);
        m.add_colored_rect(
            Rect::from_min_max(pos2(x, y0.min(mid - 0.5)), pos2(x + STEP - 0.6, y1.max(mid + 0.5))),
            c,
        );
        a = b;
    }
    p.add(Shape::mesh(m));
}

pub(super) fn ruler(app: &App, p: &Painter, r: Rect, v: View, seq: &Sequence) {
    let fps = seq.settings.fps;
    let f = fps.frame_duration().secs();
    let steps = [
        f,
        f * 2.0,
        f * 5.0,
        f * 10.0,
        1.0,
        2.0,
        5.0,
        10.0,
        15.0,
        30.0,
        60.0,
        120.0,
        300.0,
        600.0,
        1800.0,
        3600.0,
        7200.0,
    ];
    let big = steps.iter().copied().find(|s| s * v.scale >= 84.0).unwrap_or(7200.0);
    let small = if big < 1.0 {
        f.max(big / 5.0)
    } else if [15.0, 30.0].contains(&big) {
        big / 3.0
    } else {
        big / if big == 2.0 { 4.0 } else { 5.0 }
    };
    // Everything outside of the range that will be exported is dimmed.
    if app.range != (None, None) {
        let (a, b) =
            (app.range.0.map_or(r.left(), |t| v.x(t)), app.range.1.map_or(v.x(seq.duration()), |t| v.x(t)));
        let band = Rect::from_min_max(pos2(a, r.top() + 2.0), pos2(b.max(a), r.bottom() - 2.0));
        p.rect_filled(band, 4.0, theme::ACCENT.gamma_multiply(0.22));
        for (x, k) in [(a, app.range.0.is_some()), (b, app.range.1.is_some())] {
            if k {
                p.rect_filled(
                    Rect::from_center_size(pos2(x, band.center().y), vec2(4.0, band.height())),
                    2.0,
                    theme::ACCENT,
                );
            }
        }
    }
    let n = (v.scroll / small).floor() as i64;
    for i in n.. {
        let s = i as f64 * small;
        let x = r.left() + ((s - v.scroll) * v.scale) as f32;
        if x > r.right() {
            break;
        }
        let k = s / big;
        let main = (k - k.round()).abs() < 1e-4;
        p.vline(
            x,
            r.bottom() - if main { 9.0 } else { 4.0 }..=r.bottom() - 1.0,
            Stroke::new(1.0, if main { theme::TEXT_FAINT } else { theme::RAISED_2 }),
        );
        if main {
            let at = Time::from_secs(s + f * 0.5);
            let tc = at.timecode(fps);
            let text = if big < 1.0 {
                &tc[3..]
            } else if s >= 3600.0 {
                &tc[..8]
            } else {
                &tc[3..8]
            };
            p.text(
                pos2(x + 4.0, r.top() + 11.0),
                Align2::LEFT_CENTER,
                text,
                theme::regular(10.5),
                theme::TEXT_FAINT,
            );
        }
    }
    p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, theme::BORDER));
    for m in &seq.markers {
        let x = v.x(m.t);
        if !r.x_range().expand(8.0).contains(x) {
            continue;
        }
        let c = theme::rgb(m.color);
        p.vline(x, r.bottom()..=p.clip_rect().bottom(), Stroke::new(1.0, c.gamma_multiply(0.35)));
        p.add(Shape::convex_polygon(
            vec![
                pos2(x - 5.0, r.bottom() - 13.0),
                pos2(x + 5.0, r.bottom() - 13.0),
                pos2(x + 5.0, r.bottom() - 6.0),
                pos2(x, r.bottom() - 1.0),
                pos2(x - 5.0, r.bottom() - 6.0),
            ],
            c,
            Stroke::NONE,
        ));
    }
}

/// Veil over what stays out of the range, above the clips.
pub(super) fn outside_range(app: &App, p: &Painter, area: Rect, v: View) {
    let veil = Color32::from_black_alpha(110);
    if let Some(a) = app.range.0 {
        let x = v.x(a);
        if x > area.left() {
            p.rect_filled(area.with_max_x(x), 0.0, veil);
        }
    }
    if let Some(b) = app.range.1 {
        let x = v.x(b);
        if x < area.right() {
            p.rect_filled(area.with_min_x(x), 0.0, veil);
        }
    }
}

/// Where a clip goes on screen.
pub(super) fn clip_rect(v: View, c: &Clip, top: f32, height: f32) -> Rect {
    Rect::from_min_max(
        pos2(v.x(c.start), top + 1.0),
        pos2(v.x(c.end()).max(v.x(c.start) + 1.5), top + height - 1.0),
    )
}

pub(super) fn clips(app: &mut App, ui: &Ui, p: &Project, area: Rect, v: View) {
    let paint = ui.painter_at(area);
    let (from, to) = (v.t(area.left()), v.t(area.right()));
    app.timeline.rects.clear();
    let lifted = app.timeline.drag.as_ref().map(|d| d.lifted().to_vec()).unwrap_or_default();
    for l in app.timeline.lanes.clone() {
        if l.top > area.bottom() || l.top + l.height < area.top() {
            continue;
        }
        let Some(tr) = p.seq().track(l.id) else { continue };
        // Sorted and without overlaps: only the visible ones are looked at.
        let first = tr.clips.partition_point(|c| c.end() < from);
        for (i, c) in tr.clips.iter().enumerate().skip(first) {
            if c.start > to {
                break;
            }
            let r = clip_rect(v, c, l.top, l.height);
            app.timeline.rects.push((c.id, r));
            let joined = i.checked_sub(1).is_some_and(|j| tr.clips[j].end() == c.start);
            let dim = if lifted.contains(&c.id) {
                0.35
            } else if tr.muted || !c.enabled {
                0.5
            } else {
                1.0
            };
            one(app, ui, &paint, p, tr, c, r, v, dim, joined);
        }
        if tr.locked {
            let r = Rect::from_min_size(pos2(area.left(), l.top), vec2(area.width(), l.height));
            paint.rect_filled(r, 0.0, Color32::from_black_alpha(70));
            let mut x = r.left() - r.height() - (v.scroll * v.scale % 14.0) as f32;
            let lines = paint.with_clip_rect(r.intersect(area));
            while x < r.right() {
                lines.line_segment(
                    [pos2(x, r.bottom()), pos2(x + r.height(), r.top())],
                    Stroke::new(1.0, Color32::from_white_alpha(10)),
                );
                x += 14.0;
            }
        }
    }
    if let Some((id, edge)) = app.sel.transition
        && let (Some(c), Some(r)) = (p.seq().clip(id), app.timeline.rect_of(id))
        && let Some(b) = transition_rect(c, r, edge, v)
    {
        paint.rect_stroke(b, 5.0, Stroke::new(2.0, theme::ACCENT), StrokeKind::Inside);
    }
    outside_range(app, &paint, area, v);
}

/// Block of a transition inside of its clip.
pub(super) fn transition_rect(c: &Clip, r: Rect, edge: Edge, v: View) -> Option<Rect> {
    let d = match edge {
        Edge::Start => c.transition_in,
        Edge::End => c.transition_out,
    }?
    .duration
    .min(c.duration);
    let w = ((d.secs() * v.scale) as f32).max(4.0);
    let (top, bottom) = (r.top() + NAME.min(r.height() * 0.4), r.bottom());
    Some(match edge {
        Edge::Start => Rect::from_min_max(pos2(r.left(), top), pos2(r.left() + w, bottom)),
        Edge::End => Rect::from_min_max(pos2(r.right() - w, top), pos2(r.right(), bottom)),
    })
}

fn one(
    app: &mut App,
    ui: &Ui,
    paint: &Painter,
    p: &Project,
    tr: &Track,
    c: &Clip,
    r: Rect,
    v: View,
    dim: f32,
    joined: bool,
) {
    let kind = Kind::of(p, c, tr.kind);
    let col = kind.color();
    let radius = (r.width() * 0.3).min(6.0);
    let selected = app.sel.clips.contains(&c.id);
    let ink = paint.with_clip_rect(r.intersect(paint.clip_rect()));
    let fade = |c: Color32| if dim < 1.0 { theme::mix(theme::PANEL, c, dim) } else { c };
    let body = Rect::from_min_max(pos2(r.left(), r.top() + NAME.min(r.height() * 0.4)), r.max);
    ink.rect_filled(r, radius, fade(col));
    if r.width() < 5.0 {
        if selected {
            ink.rect_filled(r, 1.0, theme::ACCENT);
        }
        return;
    }
    let well = body.shrink2(vec2(1.5, 0.0)).with_max_y(body.bottom() - 1.5);
    let missing = matches!(c.source, Source::Media(m) if app.media.is_missing(m));
    ink.rect_filled(
        well,
        radius * 0.6,
        fade(theme::mix(col, theme::SUNKEN, if kind == Kind::Audio { 0.62 } else { 0.45 })),
    );
    if missing {
        ink.text(
            body.center(),
            Align2::CENTER_CENTER,
            format!("{}  {}", icon::LINK_BREAK, t("clip.missing")),
            theme::medium(12.0),
            theme::DANGER,
        );
    } else if tr.kind == TrackKind::Audio {
        sound(app, &ink, c, body, col, dim, v);
    } else if let Source::Media(m) = c.source {
        film(app, ui, &ink, p, c, m, well, v, dim);
    } else if r.width() > 40.0 && body.height() > 16.0 {
        ink.text(
            pos2(r.left().max(ink.clip_rect().left()) + 9.0, body.center().y),
            Align2::LEFT_CENTER,
            kind.icon(),
            theme::regular(body.height().min(40.0) * 0.55),
            Color32::from_white_alpha((70.0 * dim) as u8),
        );
    }
    for e in [Edge::Start, Edge::End] {
        if let Some(b) = transition_rect(c, r, e, v) {
            transition(&ink, b, e, c, joined);
        }
    }
    name(ui, &ink, c, kind, tr, r, dim);
    if body.height() > 14.0 {
        dots(&ink, c, r, v);
    }
    if selected {
        ink.rect_stroke(r, radius, Stroke::new(2.0, theme::ACCENT), StrokeKind::Inside);
    } else {
        ink.rect_stroke(
            r,
            radius,
            Stroke::new(1.0, theme::mix(col, Color32::BLACK, 0.45)),
            StrokeKind::Inside,
        );
    }
}

/// Name, marks and speed.
fn name(ui: &Ui, ink: &Painter, c: &Clip, kind: Kind, tr: &Track, r: Rect, dim: f32) {
    if r.width() < 22.0 {
        return;
    }
    let y = r.top() + NAME.min(r.height() * 0.4) * 0.5 + 0.5;
    let left = r.left().max(ink.clip_rect().left()) + 7.0;
    let white = Color32::from_white_alpha((235.0 * dim) as u8);
    let mut right = r.right() - 6.0;
    let mut mark = |s: &str, size: f32| {
        let g = ink.layout_no_wrap(s.to_owned(), theme::medium(size), white);
        if right - g.size().x < left + 30.0 {
            return;
        }
        right -= g.size().x;
        ink.galley(pos2(right, y - g.size().y * 0.5), g, white);
        right -= 5.0;
    };
    let v = c.speed.at(Time::ZERO);
    if c.speed.is_animated() {
        mark(icon::GAUGE, 12.0);
    } else if v == 0.0 {
        mark(icon::SNOWFLAKE, 12.0);
    } else if v != 1.0 {
        mark(&format!("{}{} %", if v < 0.0 { "◀ " } else { "" }, i18n::number((v * 100.0).abs(), 0)), 10.5);
    }
    if !c.effects.is_empty() {
        mark(icon::MAGIC_WAND, 12.0);
    }
    if !c.masks.is_empty() {
        mark(icon::SELECTION, 12.0);
    }
    if c.link.is_some() {
        mark(icon::LINK_SIMPLE, 11.0);
    }
    let text = if let Source::Text(x) = &c.source {
        x.text.lines().collect::<Vec<_>>().join(" ")
    } else {
        c.name.clone()
    };
    let text = if tr.kind == TrackKind::Video && kind != Kind::Video {
        format!("{}  {}", kind.icon(), text)
    } else {
        text
    };
    let g = widgets::elide(ui, &text, theme::medium(11.0), white, right - left);
    ink.galley(pos2(left, y - g.size().y * 0.5), g, white);
}

/// Thumbnails along the clip.
fn film(
    app: &mut App,
    ui: &Ui,
    ink: &Painter,
    p: &Project,
    c: &Clip,
    m: MediaId,
    r: Rect,
    v: View,
    dim: f32,
) {
    if r.width() < 14.0 || r.height() < 16.0 {
        return;
    }
    let Some(item) = p.media(m) else { return };
    let aspect = if item.info.height > 0 {
        (item.info.width as f32 / item.info.height as f32).clamp(0.4, 3.0)
    } else {
        1.78
    };
    let w = r.height() * aspect;
    // Rounded to powers of two of half a second, so that zooming and trimming ask for few different pictures.
    let quantum = Time::from_secs(2f64.powf((w as f64 / v.scale).log2().floor().clamp(-1.0, 12.0)));
    let clip = ink.clip_rect().intersect(r);
    let first = ((clip.left() - r.left()) / w).floor().max(0.0) as i32;
    let still = item.info.duration == Time::ZERO;
    let tint = Color32::from_gray((255.0 * dim) as u8);
    let inner = ink.with_clip_rect(clip);
    for i in first.. {
        let x = r.left() + i as f32 * w;
        if x >= clip.right() {
            break;
        }
        let at = if still {
            Time::ZERO
        } else {
            let s = c.source_time(v.t(x + w * 0.5).min(c.end())).clamp(Time::ZERO, item.info.duration);
            Time(s.0 / quantum.0 * quantum.0)
        };
        if let Some(tex) = app.pictures.thumb(ui.ctx(), &mut app.engine, m, at, 90) {
            inner.image(
                tex.id(),
                Rect::from_min_size(pos2(x, r.top()), vec2(w - 1.0, r.height())),
                Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                tint,
            );
        }
    }
}

/// Waveform, fades and volume line.
fn sound(app: &mut App, ink: &Painter, c: &Clip, r: Rect, col: Color32, dim: f32, v: View) {
    let light = theme::mix(col, Color32::WHITE, 0.35).gamma_multiply(dim);
    let wanted = match c.source {
        Source::Media(m) => Some(m),
        _ => None,
    };
    let gain = |k: Time| {
        let db = c.audio.volume_db.at(k);
        let f =
            |d: Time, len: Time| if len.0 > 0 { (d.0 as f32 / len.0 as f32).clamp(0.0, 1.0) } else { 1.0 };
        10f32.powf(db / 20.0) * f(k, c.audio.fade_in) * f(c.duration - k, c.audio.fade_out)
    };
    if let Some(m) = wanted {
        match app.engine.waveform(m) {
            Some(w) => wave(ink, r.shrink2(vec2(0.0, 3.0)), &w, light, |x| {
                let k = c.duration.scale(x as f64);
                (c.source_time(c.start + k), gain(k))
            }),
            None => {
                app.pictures.wait();
                ink.hline(r.x_range(), r.center().y, Stroke::new(1.0, light));
            }
        }
    }
    if r.width() < 30.0 || r.height() < 18.0 {
        return;
    }
    let (x0, x1) = (v.x(c.start + c.audio.fade_in), v.x(c.end() - c.audio.fade_out));
    let dark = Color32::from_black_alpha(95);
    for (a, b) in [(r.left(), x0), (r.right(), x1)] {
        if (a - b).abs() > 0.5 {
            ink.add(Shape::convex_polygon(
                vec![pos2(a, r.top()), pos2(b, r.top()), pos2(a, r.bottom())],
                dark,
                Stroke::new(1.0, Color32::from_white_alpha(120)),
            ));
        }
    }
    let y = |t: Time| r.bottom() - volume_height(c.audio.volume_db.at(t)) * r.height();
    let line = Stroke::new(1.5, theme::KEY.gamma_multiply(0.9 * dim));
    if c.audio.volume_db.is_animated() {
        let (a, b) = (r.left().max(ink.clip_rect().left()), r.right().min(ink.clip_rect().right()));
        let n = ((b - a) / 3.0).max(1.0) as i32;
        ink.add(Shape::line(
            (0..=n)
                .map(|i| {
                    let x = a + (b - a) * i as f32 / n as f32;
                    pos2(x, y(v.t(x) - c.start))
                })
                .collect(),
            line,
        ));
        for k in &c.audio.volume_db.keys {
            ink.circle(pos2(v.x(c.start + k.t), y(k.t)), 3.5, theme::PANEL, Stroke::new(1.5, theme::KEY));
        }
    } else {
        ink.hline(r.x_range(), y(Time::ZERO), line);
    }
}

fn transition(ink: &Painter, b: Rect, e: Edge, c: &Clip, joined: bool) {
    let b = b.shrink2(vec2(0.0, 1.0));
    ink.rect_filled(b, 5.0, Color32::from_rgba_unmultiplied(0x10, 0x12, 0x17, 200));
    let line = Stroke::new(1.3, Color32::from_white_alpha(140));
    if e == Edge::Start && joined {
        ink.line_segment([b.left_top(), b.right_bottom()], line);
        ink.line_segment([b.left_bottom(), b.right_top()], line);
    } else if e == Edge::Start {
        ink.line_segment([b.left_bottom(), b.right_top()], line);
    } else {
        ink.line_segment([b.left_top(), b.right_bottom()], line);
    }
    ink.rect_stroke(b, 5.0, Stroke::new(1.0, Color32::from_white_alpha(70)), StrokeKind::Inside);
    let k = if e == Edge::Start { c.transition_in } else { c.transition_out };
    if let Some(k) = k
        && b.width() > 46.0
    {
        let g = ink.layout_no_wrap(
            library::transition_name(k.kind).to_owned(),
            theme::medium(10.0),
            Color32::WHITE,
        );
        let bg = Rect::from_center_size(b.center(), g.size() + vec2(8.0, 4.0));
        if bg.width() < b.width() {
            ink.rect_filled(bg, 4.0, Color32::from_rgb(0x10, 0x12, 0x17));
            ink.galley(bg.center() - g.size() * 0.5, g, Color32::WHITE);
        }
    }
}

/// Keyframes of anything in the clip, near its bottom.
fn dots(ink: &Painter, c: &Clip, r: Rect, v: View) {
    // Visiting needs a copy, so first see whether there is something to look for.
    let x = &c.transform;
    let fx = |e: &Effect| {
        e.params.values().any(|p| match p {
            ParamValue::Float(a) => a.is_animated(),
            ParamValue::Color(a) => a.is_animated(),
            _ => false,
        })
    };
    let any = x.position.is_animated()
        || x.scale.is_animated()
        || x.rotation.is_animated()
        || x.crop.is_animated()
        || x.opacity.is_animated()
        || c.speed.is_animated()
        || c.audio.pan.is_animated()
        || c.effects.iter().any(fx)
        || c.masks.iter().any(|m| {
            m.center.is_animated()
                || m.size.is_animated()
                || m.rotation.is_animated()
                || m.feather.is_animated()
        });
    if !any {
        return;
    }
    let mut times = std::collections::BTreeSet::new();
    let mut copy = c.clone();
    // The volume has its own points, on its line.
    copy.audio.volume_db = 0.0.into();
    curves::visit(&mut copy, &mut |_, k| times.extend(k.list().iter().map(|k| k.t)));
    let mut last = f32::MIN;
    for k in times {
        let x = v.x(c.start + k);
        if x - last < 5.0 || !r.x_range().contains(x) {
            continue;
        }
        last = x;
        widgets::param::diamond_shape(ink, pos2(x, r.bottom() - 8.0), 4.0, true, theme::KEY);
    }
}

/// Outline of clips that are being moved or are about to be dropped.
pub(super) fn ghost(ink: &Painter, r: Rect, name: &str, c: Color32, bad: bool) {
    let line = if bad { theme::DANGER } else { theme::ACCENT };
    ink.rect_filled(r, 6.0, c.gamma_multiply(0.6));
    ink.rect_stroke(r, 6.0, Stroke::new(2.0, line), StrokeKind::Inside);
    ink.with_clip_rect(r.intersect(ink.clip_rect())).text(
        r.left_top() + vec2(8.0, 9.5),
        Align2::LEFT_CENTER,
        name,
        theme::medium(11.0),
        Color32::WHITE,
    );
}
/// Row that will be created when dropping there.
pub(super) fn new_row(ink: &Painter, r: Rect, row: Row) {
    ink.rect(r, 5.0, theme::ACCENT_SOFT, Stroke::new(1.0, theme::ACCENT), StrokeKind::Inside);
    ink.text(
        r.left_center() + vec2(10.0, 0.0),
        Align2::LEFT_CENTER,
        format!(
            "{}  {}",
            icon::PLUS,
            t(if matches!(row, Row::Video(_)) { "track.new_video" } else { "track.new_audio" })
        ),
        theme::medium(11.0),
        theme::ACCENT,
    );
}
