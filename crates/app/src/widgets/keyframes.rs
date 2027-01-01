//! Keys along time and the easing between them. It knows nothing about clips: 2D, sound and 3D give it [`Lane`]s and
//! apply the [`KeyEdit`]s it returns.
//!
//! ```ignore
//! let lanes = [Lane::new("Posición", &node.position), Lane::new("Rotación", &node.rotation)];
//! let out = keyframes::editor(ui, &mut state, &lanes, scene.duration, playhead, fps);
//! for (lane, e) in out.edits { match lane { 0 => node.position.edit(&e), _ => node.rotation.edit(&e) } }
//! ```
use crate::{
    i18n::t,
    theme::{self, icon},
    widgets,
};
use egui::{Align2, Color32, Key, Pos2, Rect, Role, Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo, vec2};
use std::collections::BTreeSet;
use ve_core::{Animated, FrameRate, Interp, Time, anim::Animatable};

/// A change to the keys of one value. Indices are those of `Animated::keys`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KeyEdit {
    Move {
        index: usize,
        to: Time,
    },
    Interp {
        index: usize,
        interp: Interp,
    },
    Remove {
        index: usize,
    },
    /// Keeps the value it has there.
    Add {
        t: Time,
    },
    /// Forget the animation, keeping the value at `t`.
    Clear {
        t: Time,
    },
}

/// Any animated value, whatever it is made of.
pub trait Keys {
    /// Time, channels and easing of each key.
    fn list(&self) -> Vec<LaneKey>;
    /// Applies what the editor returned.
    fn edit(&mut self, e: &KeyEdit);
}
impl<T: Animatable> Keys for Animated<T> {
    fn list(&self) -> Vec<LaneKey> {
        self.keys
            .iter()
            .map(|k| LaneKey {
                t: k.t,
                interp: k.interp,
                value: (0..T::CHANNELS.min(4)).map(|i| k.value.channel(i)).collect(),
            })
            .collect()
    }
    fn edit(&mut self, e: &KeyEdit) {
        match *e {
            KeyEdit::Move { index, to } if index < self.keys.len() => {
                self.move_key(index, to);
            }
            KeyEdit::Interp { index, interp } => {
                if let Some(k) = self.keys.get_mut(index) {
                    k.interp = interp;
                }
            }
            KeyEdit::Remove { index } => {
                if let Some(k) = self.keys.get(index) {
                    let t = k.t;
                    self.toggle_key(t);
                }
            }
            KeyEdit::Add { t } => {
                if self.key_at(t).is_none() {
                    self.toggle_key(t);
                }
            }
            KeyEdit::Clear { t } => *self = self.at(t).into(),
            KeyEdit::Move { .. } => {}
        }
    }
}

/// One key, for drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct LaneKey {
    pub t: Time,
    pub interp: Interp,
    pub value: Vec<f32>,
}

/// One animated value, for drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    pub name: String,
    pub keys: Vec<LaneKey>,
}
impl Lane {
    /// Copies what is needed from a value.
    pub fn new(name: impl Into<String>, a: &dyn Keys) -> Self {
        Self { name: name.into(), keys: a.list() }
    }
    fn at(&self, t: Time, ch: usize) -> f32 {
        let i = self.keys.partition_point(|k| k.t <= t);
        let v = |k: &LaneKey| k.value.get(ch).copied().unwrap_or(0.0);
        if i == 0 {
            return self.keys.first().map_or(0.0, v);
        }
        let (a, Some(b)) = (&self.keys[i - 1], self.keys.get(i)) else {
            return self.keys.last().map_or(0.0, v);
        };
        let x = (t - a.t).0 as f32 / (b.t - a.t).0.max(1) as f32;
        v(a) + (v(b) - v(a)) * a.interp.ease(x)
    }
}

/// What is selected in the editor, kept by who shows it.
#[derive(Clone, Default, Debug)]
pub struct State {
    /// (lane, key).
    pub selected: BTreeSet<(usize, usize)>,
    /// Time under the pointer minus time of the key when the drag began.
    grab: Option<(Time, Vec<(usize, usize, Time)>)>,
}

/// What the user asked for.
#[derive(Clone, Default, Debug)]
pub struct Out {
    /// (lane, change), to be applied in order.
    pub edits: Vec<(usize, KeyEdit)>,
    /// Move the playhead here.
    pub seek: Option<Time>,
}

const ROW: f32 = 26.0;
const NAMES: f32 = 150.0;
const EASE: f32 = 250.0;

/// Lanes with their keys on the left and the easing of the selected key on the right. Uses all the space there is.
/// Times go from 0 to `length`; `fps` is where keys stick.
pub fn editor(
    ui: &mut Ui,
    st: &mut State,
    lanes: &[Lane],
    length: Time,
    playhead: Time,
    fps: FrameRate,
) -> Out {
    let mut out = Out::default();
    st.selected.retain(|(l, k)| lanes.get(*l).is_some_and(|l| *k < l.keys.len()));
    let full = ui.available_rect_before_wrap();
    let split = if full.width() > 620.0 { full.right() - EASE } else { full.right() };
    let left = Rect::from_min_max(full.min, egui::pos2(split - 10.0, full.bottom()));
    if lanes.is_empty() {
        ui.painter().text(
            left.center(),
            Align2::CENTER_CENTER,
            t("keys.empty"),
            theme::regular(13.0),
            theme::TEXT_FAINT,
        );
    } else {
        ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("lanes")
                .auto_shrink(false)
                .show(ui, |ui| table(ui, st, lanes, length, playhead, fps, &mut out))
        });
    }
    if split < full.right() {
        let right = Rect::from_min_max(egui::pos2(split, full.top()), full.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| easing(ui, st, lanes, &mut out));
    }
    ui.allocate_rect(full, Sense::hover());
    out
}

/// Where time runs inside the editor, when it fills `full`: to line up a ruler with it.
pub fn time_area(full: Rect) -> Rect {
    let split = if full.width() > 620.0 { full.right() - EASE } else { full.right() };
    Rect::from_min_max(egui::pos2(full.left() + NAMES, full.top()), egui::pos2(split - 20.0, full.bottom()))
}

fn table(
    ui: &mut Ui,
    st: &mut State,
    lanes: &[Lane],
    length: Time,
    playhead: Time,
    fps: FrameRate,
    out: &mut Out,
) {
    let (r, resp) = ui.allocate_exact_size(
        vec2(ui.available_width(), ROW * lanes.len() as f32 + 6.0),
        Sense::click_and_drag(),
    );
    resp.widget_info(|| WidgetInfo::labeled(Role::Group, true, t("keys.title")));
    let area =
        Rect::from_min_max(egui::pos2(r.left() + NAMES, r.top()), egui::pos2(r.right() - 10.0, r.bottom()));
    let len = length.0.max(1) as f64;
    let x_of = |t: Time| area.left() + (t.0 as f64 / len) as f32 * area.width();
    let t_of =
        |x: f32| Time((((x - area.left()) / area.width().max(1.0)).clamp(0.0, 1.0) as f64 * len) as i64);
    let y_of = |i: usize| r.top() + ROW * (i as f32 + 0.5);
    let hit = |p: Pos2| {
        let l = ((p.y - r.top()) / ROW).floor();
        if l < 0.0 || l as usize >= lanes.len() {
            return None;
        }
        let l = l as usize;
        lanes[l]
            .keys
            .iter()
            .enumerate()
            .map(|(k, x)| (l, k, (x_of(x.t) - p.x).abs()))
            .filter(|x| x.2 < 9.0)
            .min_by(|a, b| a.2.total_cmp(&b.2))
            .map(|x| (x.0, x.1))
    };
    let many = ui.input(|i| i.modifiers.shift || i.modifiers.command);
    if let Some(p) = resp.interact_pointer_pos() {
        if ui.input(|i| i.pointer.any_pressed()) {
            match hit(p) {
                Some(k) => {
                    if many {
                        if !st.selected.remove(&k) {
                            st.selected.insert(k);
                        }
                    } else if !st.selected.contains(&k) {
                        st.selected = [k].into();
                    }
                    st.grab = Some((
                        t_of(p.x),
                        st.selected.iter().map(|(l, k)| (*l, *k, lanes[*l].keys[*k].t)).collect(),
                    ));
                }
                None => {
                    if !many {
                        st.selected.clear();
                    }
                    st.grab = None;
                }
            }
        }
        if resp.double_clicked() && hit(p).is_none() && p.x > area.left() - 6.0 {
            let l = ((p.y - r.top()) / ROW) as usize;
            if l < lanes.len() {
                out.edits.push((l, KeyEdit::Add { t: t_of(p.x).snap_to_frame(fps) }));
            }
        } else if resp.clicked()
            && let Some((l, k)) = hit(p)
        {
            out.seek = Some(lanes[l].keys[k].t);
        } else if resp.dragged() {
            match &st.grab {
                Some((from, keys)) => {
                    let d = t_of(p.x) - *from;
                    let mut moves: Vec<_> = keys
                        .iter()
                        .map(|(l, k, t)| {
                            (
                                *l,
                                KeyEdit::Move {
                                    index: *k,
                                    to: (*t + d).clamp(Time::ZERO, length).snap_to_frame(fps),
                                },
                            )
                        })
                        .collect();
                    // Start with the ones in front, so that keys do not block each other.
                    if d.0 > 0 {
                        moves.reverse();
                    }
                    if resp.drag_delta().x != 0.0 {
                        out.edits.extend(moves);
                    }
                }
                None if p.x >= area.left() - 8.0 => out.seek = Some(t_of(p.x)),
                None => {}
            }
        }
    }
    if resp.hovered() && ui.input(|i| i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace)) {
        out.edits.extend(st.selected.iter().rev().map(|(l, k)| (*l, KeyEdit::Remove { index: *k })));
        st.selected.clear();
    }
    resp.context_menu(|ui| {
        ui.add_enabled_ui(!st.selected.is_empty(), |ui| {
            for (i, name, _) in PRESETS {
                if widgets::menu_item(ui, "", t(name), "").clicked() {
                    out.edits.extend(
                        st.selected.iter().map(|(l, k)| (*l, KeyEdit::Interp { index: *k, interp: *i })),
                    );
                    ui.close();
                }
            }
            ui.separator();
            if widgets::menu_danger(ui, icon::TRASH, t("keys.remove"), "").clicked() {
                out.edits.extend(st.selected.iter().rev().map(|(l, k)| (*l, KeyEdit::Remove { index: *k })));
                st.selected.clear();
                ui.close();
            }
        });
    });
    let p = ui.painter_at(r);
    let over = resp.hover_pos().and_then(hit);
    for (i, l) in lanes.iter().enumerate() {
        let y = y_of(i);
        let row = Rect::from_min_max(
            egui::pos2(area.left() - 8.0, y - ROW * 0.5 + 2.0),
            egui::pos2(r.right(), y + ROW * 0.5 - 2.0),
        );
        p.rect_filled(row, 5.0, theme::SUNKEN);
        let g = widgets::elide(ui, &l.name, theme::regular(12.5), theme::TEXT_DIM, NAMES - 20.0);
        p.galley(egui::pos2(r.left() + 4.0, y - g.size().y * 0.5), g, theme::TEXT_DIM);
        // Faint shape of the value behind its keys.
        for ch in 0..l.keys.first().map_or(0, |k| k.value.len()) {
            let v: Vec<f32> = (0..=80).map(|s| l.at(length.scale(s as f64 / 80.0), ch)).collect();
            let (lo, hi) = v.iter().fold((f32::MAX, f32::MIN), |m, x| (m.0.min(*x), m.1.max(*x)));
            if hi - lo < 1e-6 {
                continue;
            }
            let line = v
                .iter()
                .enumerate()
                .map(|(s, v)| {
                    egui::pos2(
                        area.left() + area.width() * s as f32 / 80.0,
                        row.bottom() - 3.0 - (v - lo) / (hi - lo) * (row.height() - 6.0),
                    )
                })
                .collect();
            p.add(Shape::line(line, Stroke::new(1.0, theme::KEY.gamma_multiply(0.28))));
        }
        for (k, key) in l.keys.iter().enumerate() {
            let on = st.selected.contains(&(i, k));
            let c = if on { Color32::WHITE } else { theme::KEY };
            widgets::param::diamond_shape(
                &p,
                egui::pos2(x_of(key.t), y),
                if on || over == Some((i, k)) { 6.5 } else { 5.0 },
                true,
                c,
            );
        }
    }
    if playhead >= Time::ZERO && playhead <= length {
        p.vline(x_of(playhead), r.y_range(), Stroke::new(1.5, theme::ACCENT));
    }
    if over.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
}

const PRESETS: &[(Interp, &str, [f32; 4])] = &[
    (Interp::Smooth, "ease.smooth", [0.42, 0.0, 0.58, 1.0]),
    (Interp::Linear, "ease.linear", [0.0, 0.0, 1.0, 1.0]),
    (Interp::EaseIn, "ease.in", [0.42, 0.0, 1.0, 1.0]),
    (Interp::EaseOut, "ease.out", [0.0, 0.0, 0.58, 1.0]),
    (Interp::Hold, "ease.hold", [0.0; 4]),
];

/// How the value travels from the selected key to the next one.
fn easing(ui: &mut Ui, st: &State, lanes: &[Lane], out: &mut Out) {
    let now = st.selected.iter().next().and_then(|(l, k)| Some(lanes.get(*l)?.keys.get(*k)?.interp));
    let Some(now) = now else {
        ui.painter().text(
            ui.max_rect().center(),
            Align2::CENTER_CENTER,
            t("ease.choose"),
            theme::regular(12.5),
            theme::TEXT_FAINT,
        );
        return;
    };
    let set = |i: Interp, out: &mut Out| {
        out.edits.extend(st.selected.iter().map(|(l, k)| (*l, KeyEdit::Interp { index: *k, interp: i })))
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (i, name, h) in PRESETS {
            let (r, resp) = ui.allocate_exact_size(vec2(46.0, 34.0), Sense::click());
            let on = now == *i;
            resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, t(name)));
            ui.painter().rect_filled(
                r,
                7.0,
                if on {
                    theme::ACCENT_SOFT
                } else if resp.hovered() {
                    theme::RAISED_2
                } else {
                    theme::RAISED
                },
            );
            let b = r.shrink2(vec2(11.0, 9.0));
            let c = Stroke::new(2.0, if on { theme::ACCENT } else { theme::TEXT_DIM });
            if *i == Interp::Hold {
                ui.painter().add(Shape::line(vec![b.left_bottom(), b.right_bottom(), b.right_top()], c));
            } else {
                bezier(ui.painter(), b, *h, c);
            }
            if resp.on_hover_text(t(name)).clicked() {
                set(*i, out);
            }
        }
    });
    ui.add_space(4.0);
    let side = ui.available_height().min(ui.available_width()).max(40.0);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), side), Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::labeled(Role::Group, true, t("ease.curve")));
    ui.painter().rect_filled(r, 8.0, theme::SUNKEN);
    let b = Rect::from_center_size(r.center(), vec2(r.width() - 60.0, side * 0.56));
    ui.painter().rect_stroke(b, 0.0, Stroke::new(1.0, theme::BORDER), StrokeKind::Middle);
    let Some(h) = now.handles() else {
        ui.painter().add(Shape::line(
            vec![b.left_bottom(), b.right_bottom(), b.right_top()],
            Stroke::new(2.0, theme::KEY),
        ));
        return;
    };
    let to = |x: f32, y: f32| egui::pos2(b.left() + x * b.width(), b.bottom() - y * b.height());
    let hs = [to(h[0], h[1]), to(h[2], h[3])];
    let key = resp.id.with("handle");
    if let Some(p) = resp.interact_pointer_pos() {
        if resp.drag_started() {
            let i = if hs[0].distance(p) < hs[1].distance(p) { 0usize } else { 1 };
            ui.data_mut(|d| d.insert_temp(key, i));
        }
        if resp.dragged()
            && let Some(i) = ui.data(|d| d.get_temp::<usize>(key))
        {
            let (x, y) = (
                ((p.x - b.left()) / b.width()).clamp(0.0, 1.0),
                ((b.bottom() - p.y) / b.height()).clamp(-0.35, 1.35),
            );
            let mut n = h;
            (n[i * 2], n[i * 2 + 1]) = (x, y);
            set(Interp::Bezier { x1: n[0], y1: n[1], x2: n[2], y2: n[3] }, out);
        }
    }
    let p = ui.painter_at(r);
    bezier(&p, b, h, Stroke::new(2.5, theme::KEY));
    for (from, at) in [(to(0.0, 0.0), hs[0]), (to(1.0, 1.0), hs[1])] {
        p.line_segment([from, at], Stroke::new(1.0, theme::TEXT_FAINT));
        p.circle(at, 5.5, theme::PANEL, Stroke::new(2.0, Color32::WHITE));
    }
}

fn bezier(p: &egui::Painter, r: Rect, h: [f32; 4], s: Stroke) {
    let to = |x: f32, y: f32| egui::pos2(r.left() + x * r.width(), r.bottom() - y * r.height());
    p.add(egui::epaint::CubicBezierShape::from_points_stroke(
        [to(0.0, 0.0), to(h[0], h[1]), to(h[2], h[3]), to(1.0, 1.0)],
        false,
        Color32::TRANSPARENT,
        s,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_go_through_any_animated_value() {
        let mut a = Animated::from([0.0f32; 4]);
        let k: &mut dyn Keys = &mut a;
        k.edit(&KeyEdit::Add { t: Time(10) });
        k.edit(&KeyEdit::Add { t: Time(20) });
        k.edit(&KeyEdit::Move { index: 0, to: Time(50) });
        k.edit(&KeyEdit::Interp { index: 1, interp: Interp::Hold });
        let l = Lane::new("x", k);
        assert_eq!(
            l.keys.iter().map(|k| (k.t, k.interp)).collect::<Vec<_>>(),
            [(Time(19), Interp::Smooth), (Time(20), Interp::Hold)]
        );
        k.edit(&KeyEdit::Remove { index: 9 });
        k.edit(&KeyEdit::Clear { t: Time(0) });
        assert!(!a.is_animated());
    }
}
