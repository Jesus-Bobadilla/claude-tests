//! One keyframe system for everything that can change over time.
use crate::time::Time;
use glam::{Vec2, Vec3, Vec4};
use serde::{Deserialize, Serialize};

/// How the value travels from a key to the next one.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Interp {
    Hold,
    Linear,
    /// Ease in and out.
    #[default]
    Smooth,
    EaseIn,
    EaseOut,
    /// CSS style cubic bezier. `x` values stay in 0..=1, `y` can overshoot.
    Bezier {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
    },
}

impl Interp {
    /// Control points, for the curve editor. `None` for `Hold`.
    pub fn handles(self) -> Option<[f32; 4]> {
        Some(match self {
            Interp::Hold => return None,
            Interp::Linear => [1.0 / 3.0, 1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0],
            Interp::Smooth => [0.42, 0.0, 0.58, 1.0],
            Interp::EaseIn => [0.42, 0.0, 1.0, 1.0],
            Interp::EaseOut => [0.0, 0.0, 0.58, 1.0],
            Interp::Bezier { x1, y1, x2, y2 } => [x1, y1, x2, y2],
        })
    }
    /// Progress 0..1 to eased progress.
    pub fn ease(self, x: f32) -> f32 {
        if matches!(self, Interp::Linear) {
            return x;
        }
        let Some([x1, y1, x2, y2]) = self.handles() else { return if x >= 1.0 { 1.0 } else { 0.0 } };
        let (x1, x2) = (x1.clamp(0.0, 1.0), x2.clamp(0.0, 1.0));
        let b = |a: f32, c: f32, s: f32| {
            let r = 1.0 - s;
            3.0 * r * r * s * a + 3.0 * r * s * s * c + s * s * s
        };
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        for _ in 0..24 {
            let m = 0.5 * (lo + hi);
            if b(x1, x2, m) < x { lo = m } else { hi = m }
        }
        b(y1, y2, 0.5 * (lo + hi))
    }
}

/// A value made of one or more `f32` channels that can be animated.
pub trait Animatable: Copy + PartialEq {
    const CHANNELS: usize;
    fn channel(&self, i: usize) -> f32;
    fn set_channel(&mut self, i: usize, v: f32);
    fn lerp(self, o: Self, k: f32) -> Self {
        let mut r = self;
        for i in 0..Self::CHANNELS {
            r.set_channel(i, self.channel(i) + (o.channel(i) - self.channel(i)) * k);
        }
        r
    }
}
impl Animatable for f32 {
    const CHANNELS: usize = 1;
    fn channel(&self, _: usize) -> f32 {
        *self
    }
    fn set_channel(&mut self, _: usize, v: f32) {
        *self = v
    }
}
impl Animatable for f64 {
    const CHANNELS: usize = 1;
    fn channel(&self, _: usize) -> f32 {
        *self as f32
    }
    fn set_channel(&mut self, _: usize, v: f32) {
        *self = v as f64
    }
    fn lerp(self, o: f64, k: f32) -> f64 {
        self + (o - self) * k as f64
    }
}
macro_rules! vec_anim {($($t:ty, $n:expr);*) => {$(impl Animatable for $t {
    const CHANNELS: usize = $n;
    fn channel(&self, i: usize) -> f32 { self[i] }
    fn set_channel(&mut self, i: usize, v: f32) { self[i] = v }
})*}}
vec_anim!(Vec2, 2; Vec3, 3; Vec4, 4; [f32; 3], 3; [f32; 4], 4);

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Keyframe<T> {
    pub t: Time,
    pub value: T,
    /// Easing of the segment that starts at this key.
    #[serde(default)]
    pub interp: Interp,
}

/// A constant, or a curve when it has keys. Keys are always sorted and have distinct times.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Animated<T> {
    pub base: T,
    #[serde(default = "Vec::new", skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<Keyframe<T>>,
}

impl<T> From<T> for Animated<T> {
    fn from(base: T) -> Self {
        Self { base, keys: Vec::new() }
    }
}
impl<T: Default> Default for Animated<T> {
    fn default() -> Self {
        T::default().into()
    }
}

impl<T: Animatable> Animated<T> {
    pub fn is_animated(&self) -> bool {
        !self.keys.is_empty()
    }
    pub fn at(&self, t: Time) -> T {
        let Some(first) = self.keys.first() else { return self.base };
        if t <= first.t {
            return first.value;
        }
        let i = self.keys.partition_point(|k| k.t <= t);
        let a = &self.keys[i - 1];
        let Some(b) = self.keys.get(i) else { return a.value };
        let x = ((t - a.t).0 as f64 / (b.t - a.t).0 as f64) as f32;
        a.value.lerp(b.value, a.interp.ease(x))
    }
    pub fn key_at(&self, t: Time) -> Option<usize> {
        self.keys.binary_search_by_key(&t, |k| k.t).ok()
    }
    /// Insert or replace the key at `t`. New keys inherit the easing of the segment they split.
    pub fn set_key(&mut self, t: Time, value: T) -> usize {
        match self.keys.binary_search_by_key(&t, |k| k.t) {
            Ok(i) => {
                self.keys[i].value = value;
                i
            }
            Err(i) => {
                let interp = if i > 0 { self.keys[i - 1].interp } else { Interp::default() };
                self.keys.insert(i, Keyframe { t, value, interp });
                i
            }
        }
    }
    pub fn with_key(mut self, t: Time, value: T, interp: Interp) -> Self {
        let i = self.set_key(t, value);
        self.keys[i].interp = interp;
        self
    }
    /// What every slider in the interface calls: edits the constant, or the key under the playhead.
    pub fn set_at(&mut self, t: Time, value: T) {
        if self.keys.is_empty() {
            self.base = value
        } else {
            self.set_key(t, value);
        }
    }
    /// The diamond button. Adds a key at `t`, or removes the one already there.
    pub fn toggle_key(&mut self, t: Time) {
        match self.key_at(t) {
            Some(i) => {
                let k = self.keys.remove(i);
                if self.keys.is_empty() {
                    self.base = k.value;
                }
            }
            None => {
                let v = self.at(t);
                self.set_key(t, v);
            }
        }
    }
    /// Move key `i`, never crossing its neighbours. Returns the time it really got.
    pub fn move_key(&mut self, i: usize, t: Time) -> Time {
        let lo = if i > 0 { self.keys[i - 1].t + Time(1) } else { Time(i64::MIN / 4) };
        let hi = self.keys.get(i + 1).map_or(Time::MAX, |k| k.t - Time(1));
        let t = if lo > hi { self.keys[i].t } else { t.clamp(lo, hi) };
        self.keys[i].t = t;
        t
    }
    pub fn shift(&mut self, d: Time) {
        for k in &mut self.keys {
            k.t += d;
        }
    }
    pub fn stretch(&mut self, k: f64) {
        for key in &mut self.keys {
            key.t = key.t.scale(k);
        }
        self.keys.dedup_by_key(|k| k.t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(x: f64) -> Time {
        Time::from_secs(x)
    }
    #[test]
    fn interpolates_and_clamps() {
        let a = Animated::from(0.0f32)
            .with_key(s(1.0), 10.0, Interp::Linear)
            .with_key(s(2.0), 20.0, Interp::Hold)
            .with_key(s(3.0), 0.0, Interp::Linear);
        assert_eq!(a.at(s(0.0)), 10.0);
        assert!((a.at(s(1.5)) - 15.0).abs() < 1e-3);
        assert_eq!(a.at(s(2.9)), 20.0);
        assert_eq!(a.at(s(9.0)), 0.0);
    }
    #[test]
    fn easing_hits_ends_and_is_monotonic() {
        for i in [Interp::Linear, Interp::Smooth, Interp::EaseIn, Interp::EaseOut] {
            assert!(i.ease(0.0).abs() < 1e-3 && (i.ease(1.0) - 1.0).abs() < 1e-3);
            let mut p = -1.0;
            for x in 0..=50 {
                let y = i.ease(x as f32 / 50.0);
                assert!(y >= p - 1e-4);
                p = y;
            }
        }
        assert!((Interp::Smooth.ease(0.5) - 0.5).abs() < 1e-3);
    }
    #[test]
    fn toggling_last_key_keeps_value() {
        let mut a = Animated::from(1.0f32);
        a.toggle_key(s(1.0));
        a.set_at(s(1.0), 7.0);
        a.toggle_key(s(1.0));
        assert!(!a.is_animated() && a.base == 7.0);
    }
}
