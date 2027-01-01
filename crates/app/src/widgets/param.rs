//! Rows with a name, a slider, a number and the keyframe diamond.
//!
//! [`row`] never changes the value: it says what the user wants as an [`AnimEdit`], which can then be applied to one or to
//! many [`Animated`] values. It knows nothing about clips, so mixers and 3D scenes can use it with their own clock.
use crate::{
    i18n::{self, t},
    theme::{self, icon},
};
use egui::{Align2, Color32, CursorIcon, Key, Pos2, Rect, Response, Sense, Stroke, Ui, WidgetInfo, vec2};
use ve_core::{Animated, Time, anim::Animatable};

/// Width of the names.
pub const LABEL: f32 = 88.0;

/// How a number is shown and limited.
#[derive(Clone, Debug)]
pub struct Spec<'a> {
    pub label: &'a str,
    /// Ends of the slider.
    pub min: f32,
    pub max: f32,
    /// Where double click goes.
    pub default: f32,
    pub unit: &'a str,
    pub decimals: usize,
    /// The slider gives more room to small values.
    pub log: bool,
    /// What is shown is the value times this (100 for percentages).
    pub show: f32,
    /// Limits for what is typed, when wider than the slider.
    pub hard: (f32, f32),
}
impl<'a> Spec<'a> {
    pub fn new(label: &'a str, min: f32, max: f32, default: f32) -> Self {
        let decimals = if max - min >= 50.0 {
            0
        } else if max - min >= 5.0 {
            1
        } else {
            2
        };
        Self { label, min, max, default, unit: "", decimals, log: false, show: 1.0, hard: (min, max) }
    }
    /// Shown after the number.
    pub fn unit(mut self, u: &'a str) -> Self {
        self.unit = u;
        self
    }
    /// 0..1 shown as 0..100 %.
    pub fn percent(mut self) -> Self {
        self.show = 100.0;
        self.unit = "%";
        self.decimals = 0;
        self
    }
    pub fn decimals(mut self, n: usize) -> Self {
        self.decimals = n;
        self
    }
    pub fn log(mut self, on: bool) -> Self {
        self.log = on;
        self
    }
    /// Numbers outside of the slider can be typed.
    pub fn hard(mut self, a: f32, b: f32) -> Self {
        self.hard = (a, b);
        self
    }
    /// Row for a parameter of the effects catalogue. `None` when it is not a number.
    pub fn of_effect(label: &'a str, k: &ve_core::effects::ParamKind) -> Option<Self> {
        let ve_core::effects::ParamKind::Float { min, max, default, unit, log } = k else { return None };
        let s = Self::new(label, *min, *max, *default).unit(unit).log(*log);
        // Without a unit they are amounts: people understand percentages.
        Some(if unit.is_empty() && *max <= 3.0 { s.percent() } else { s })
    }
    /// Value as text.
    pub fn text(&self, v: f32) -> String {
        let n = i18n::number((v * self.show) as f64, self.decimals);
        if self.unit.is_empty() {
            n
        } else if matches!(self.unit, "°" | ":1") {
            format!("{n}{}", self.unit)
        } else {
            format!("{n} {}", self.unit)
        }
    }
    // A logarithm cannot start at 0: small values are squeezed near the beginning instead.
    fn bend(&self) -> f32 {
        (self.max - self.min) * 0.01
    }
    fn to_x(&self, v: f32) -> f32 {
        let v = v.clamp(self.min, self.max);
        if self.log {
            let b = self.bend();
            ((v - self.min) / b + 1.0).ln() / ((self.max - self.min) / b + 1.0).ln()
        } else {
            (v - self.min) / (self.max - self.min)
        }
    }
    fn from_x(&self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        let v = if self.log {
            let b = self.bend();
            ((((self.max - self.min) / b + 1.0).ln() * x).exp() - 1.0) * b + self.min
        } else {
            self.min + (self.max - self.min) * x
        };
        let step = 10f32.powi(-(self.decimals as i32)) / self.show;
        ((v / step).round() * step).clamp(self.min, self.max)
    }
}

/// What the user did to an animated value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AnimEdit {
    /// New value of one channel now. Makes a key when the value is animated.
    Set { channel: usize, value: f32 },
    /// Add a key now, or remove the one that is there.
    ToggleKey,
    /// Forget every key and keep the value of now.
    ClearKeys,
}
impl AnimEdit {
    /// Does it to a value. `t` is the clock of its keys.
    pub fn apply<T: Animatable>(&self, a: &mut Animated<T>, t: Time) {
        match *self {
            AnimEdit::Set { channel, value } => {
                let mut v = a.at(t);
                v.set_channel(channel, value);
                a.set_at(t, v);
            }
            AnimEdit::ToggleKey => a.toggle_key(t),
            AnimEdit::ClearKeys => *a = a.at(t).into(),
        }
    }
}

/// Result of a row.
#[derive(Clone, Copy, Debug, Default)]
pub struct RowOut {
    pub edit: Option<AnimEdit>,
    /// Go to this key (same clock as the keys).
    pub seek: Option<Time>,
}

/// Slider for one channel of an animated value at instant `t`. With `diamond` off the keys are left to another row.
pub fn row<T: Animatable>(
    ui: &mut Ui,
    spec: &Spec,
    a: &Animated<T>,
    channel: usize,
    t: Time,
    diamond: bool,
) -> RowOut {
    let mut out = RowOut::default();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.set_min_height(26.0);
        let v = a.at(t).channel(channel);
        let keys = if !diamond {
            20.0
        } else if a.is_animated() {
            20.0 + 26.0
        } else {
            20.0
        };
        if let Some(value) = control(ui, spec, v, ui.available_width() - keys - 6.0) {
            out.edit = Some(AnimEdit::Set { channel, value });
        }
        if diamond {
            let k = key_buttons(ui, a, t);
            out.edit = out.edit.or(k.edit);
            out.seek = k.seek;
        }
    });
    out
}

/// Diamond and arrows alone, for rows that draw their own control.
pub fn key_buttons<T: Animatable>(ui: &mut Ui, a: &Animated<T>, t: Time) -> RowOut {
    let mut out = RowOut::default();
    let here = a.key_at(t).is_some();
    let arrow = |ui: &mut Ui, ic: &str, to: Option<Time>, tip: &str| {
        let (r, resp) = ui.allocate_exact_size(
            vec2(13.0, 24.0),
            if to.is_some() { Sense::click() } else { Sense::hover() },
        );
        resp.widget_info(|| WidgetInfo::labeled(egui::Role::Button, to.is_some(), tip));
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            ic,
            theme::regular(10.0),
            if to.is_none() {
                theme::RAISED_2
            } else if resp.hovered() {
                Color32::WHITE
            } else {
                theme::TEXT_DIM
            },
        );
        if resp.on_hover_text(tip).clicked() { to } else { None }
    };
    ui.spacing_mut().item_spacing.x = 0.0;
    if a.is_animated() {
        out.seek = arrow(
            ui,
            icon::CARET_LEFT,
            a.keys.iter().rev().map(|k| k.t).find(|k| *k < t),
            t_("param.prev_key"),
        );
    }
    let (r, resp) = ui.allocate_exact_size(vec2(20.0, 24.0), Sense::click());
    let tip = t_(if here {
        "param.remove_key"
    } else if a.is_animated() {
        "param.add_key"
    } else {
        "param.animate"
    });
    resp.widget_info(|| WidgetInfo::selected(egui::Role::Button, true, here, tip));
    diamond_shape(
        ui.painter(),
        r.center(),
        if resp.hovered() { 6.0 } else { 5.0 },
        here,
        if here || a.is_animated() {
            theme::KEY
        } else if resp.hovered() {
            theme::TEXT
        } else {
            theme::TEXT_FAINT
        },
    );
    if resp.clicked() {
        out.edit = Some(AnimEdit::ToggleKey);
    }
    if a.is_animated() {
        resp.context_menu(|ui| {
            if crate::widgets::menu_danger(ui, icon::TRASH, t_("param.clear_keys"), "").clicked() {
                out.edit = Some(AnimEdit::ClearKeys);
                ui.close();
            }
        });
    }
    resp.on_hover_text(tip);
    if a.is_animated() {
        out.seek = out.seek.or(arrow(
            ui,
            icon::CARET_RIGHT,
            a.keys.iter().map(|k| k.t).find(|k| *k > t),
            t_("param.next_key"),
        ));
    }
    out
}
fn t_(k: &str) -> &'static str {
    t(k)
}

/// Keyframe mark.
pub fn diamond_shape(p: &egui::Painter, c: Pos2, r: f32, full: bool, color: Color32) {
    let pts = vec![c + vec2(0.0, -r), c + vec2(r, 0.0), c + vec2(0.0, r), c + vec2(-r, 0.0)];
    p.add(egui::Shape::convex_polygon(
        pts,
        if full { color } else { Color32::TRANSPARENT },
        Stroke::new(1.3, color),
    ));
}

/// Slider for a plain number. Returns whether it changed.
pub fn slider(ui: &mut Ui, spec: &Spec, v: &mut f32) -> bool {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.set_min_height(26.0);
        let w = ui.available_width() - 26.0;
        control(ui, spec, *v, w).map(|n| *v = n).is_some()
    })
    .inner
}

/// Name, slider and number in `width`. Returns the new value.
fn control(ui: &mut Ui, spec: &Spec, v: f32, width: f32) -> Option<f32> {
    let mut out = None;
    let number = 62.0;
    let (r, label) = ui.allocate_exact_size(vec2(LABEL, 24.0), Sense::click());
    let g = super::elide(ui, spec.label, theme::regular(13.0), theme::TEXT_DIM, LABEL);
    let cut = g.elided;
    ui.painter().galley(egui::pos2(r.left(), r.center().y - g.size().y * 0.5), g, theme::TEXT_DIM);
    let label = if cut { label.on_hover_text(spec.label) } else { label };
    if label.double_clicked() {
        out = Some(spec.default);
    }
    let rail_w = width - LABEL - number - 12.0;
    if rail_w > 24.0 {
        out = out.or(rail(ui, spec, v, rail_w));
    }
    let mut shown = v * spec.show;
    let step = ((spec.max - spec.min) * spec.show / 260.0).max(10f32.powi(-(spec.decimals as i32)) * 0.25);
    let (s, s2) = (spec.clone(), spec.clone());
    let d = egui::DragValue::new(&mut shown)
        .speed(step)
        .range(spec.hard.0 * spec.show..=spec.hard.1 * spec.show)
        .max_decimals(spec.decimals)
        .custom_formatter(move |n, _| s.text(n as f32 / s.show))
        .custom_parser(move |x| {
            let _ = &s2;
            i18n::parse_number(x)
        })
        .update_while_editing(false);
    let (at, _) = ui.allocate_exact_size(vec2(number, 22.0), Sense::hover());
    let resp = ui
        .scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
            ui.style_mut().drag_value_text_style = egui::TextStyle::Small;
            ui.spacing_mut().button_padding = vec2(4.0, 3.0);
            ui.spacing_mut().interact_size.y = at.height();
            ui.visuals_mut().widgets.inactive.weak_bg_fill = theme::SUNKEN;
            ui.put(at, d)
        })
        .inner;
    resp.widget_info(|| WidgetInfo::labeled(egui::Role::SpinButton, true, spec.label));
    if resp.changed() {
        out = Some(shown / spec.show);
    }
    if resp.double_clicked() && !resp.has_focus() {
        out = Some(spec.default);
    }
    out.map(|v| v.clamp(spec.hard.0, spec.hard.1))
}

fn rail(ui: &mut Ui, spec: &Spec, v: f32, width: f32) -> Option<f32> {
    let (r, resp): (Rect, Response) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::slider(true, (v * spec.show) as f64, spec.label));
    let (a, b) = (r.left() + 6.0, r.right() - 6.0);
    let at = |v: f32| a + (b - a) * spec.to_x(v);
    let mut out = None;
    if resp.double_clicked() {
        out = Some(spec.default);
    } else if (resp.dragged() || resp.clicked())
        && let Some(p) = resp.interact_pointer_pos()
    {
        // A bit of glue at the default value.
        let n = if (p.x - at(spec.default)).abs() < 3.5 {
            spec.default
        } else {
            spec.from_x((p.x - a) / (b - a).max(1.0))
        };
        if n != v {
            out = Some(n);
        }
    }
    if resp.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                resp.id,
                egui::EventFilter { horizontal_arrows: true, ..Default::default() },
            )
        });
        let d = ui.input(|i| i.num_presses(Key::ArrowRight) as f32 - i.num_presses(Key::ArrowLeft) as f32);
        if d != 0.0 {
            out = Some(spec.from_x(spec.to_x(v) + d * 0.01));
        }
    }
    let hot = resp.hovered() || resp.dragged();
    let (y, p) = (r.center().y, ui.painter());
    let bar = |x0: f32, x1: f32, c: Color32| {
        p.rect_filled(Rect::from_min_max(egui::pos2(x0, y - 2.0), egui::pos2(x1, y + 2.0)), 2.0, c);
    };
    bar(r.left() + 4.0, r.right() - 4.0, theme::RAISED_2);
    let (x, z) = (at(out.unwrap_or(v)), at(spec.default));
    let changed = (out.unwrap_or(v) - spec.default).abs() > 1e-6;
    bar(x.min(z), x.max(z), theme::ACCENT);
    if spec.default > spec.min && spec.default < spec.max {
        p.circle_filled(egui::pos2(z, y), 2.5, if changed { theme::ACCENT } else { theme::TEXT_FAINT });
    }
    p.circle_filled(
        egui::pos2(x, y),
        if hot { 7.0 } else { 6.0 },
        if hot { Color32::WHITE } else { theme::mix(theme::TEXT_DIM, Color32::WHITE, 0.5) },
    );
    super::focus_ring(ui, &resp, r, 6.0);
    resp.on_hover_cursor(CursorIcon::ResizeHorizontal);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slider_maths_goes_and_comes_back() {
        for log in [false, true] {
            let s = Spec::new("x", 0.0, 200.0, 12.0).log(log);
            for v in [0.0, 1.0, 12.0, 60.0, 200.0] {
                assert!((s.from_x(s.to_x(v)) - v).abs() < 0.51, "{v}");
            }
        }
        assert!(Spec::new("x", 0.0, 200.0, 12.0).log(true).to_x(12.0) > 0.4);
    }
    #[test]
    fn texts_use_the_comma() {
        assert_eq!(Spec::new("x", -24.0, 24.0, 0.0).unit("dB").text(-3.5), "-3,5 dB");
        assert_eq!(Spec::new("x", 0.0, 1.0, 0.0).percent().text(0.5), "50 %");
        assert_eq!(i18n::parse_number(" -3,5 dB"), Some(-3.5));
    }
    #[test]
    fn edits_reach_every_value() {
        let mut a = Animated::from(glam::Vec2::ONE);
        AnimEdit::ToggleKey.apply(&mut a, Time(10));
        AnimEdit::Set { channel: 1, value: 3.0 }.apply(&mut a, Time(20));
        assert_eq!(a.keys.len(), 2);
        assert_eq!(a.at(Time(20)), glam::Vec2::new(1.0, 3.0));
        AnimEdit::ClearKeys.apply(&mut a, Time(20));
        assert_eq!(a, glam::Vec2::new(1.0, 3.0).into());
    }
}
