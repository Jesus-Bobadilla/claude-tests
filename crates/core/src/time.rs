//! Exact integer time. Floating point seconds are never stored.
use serde::{Deserialize, Serialize};
use std::ops::{Add, AddAssign, Mul, Neg, Sub, SubAssign};

/// Units per second. Divides exactly by every usual frame rate (also 1000/1001 ones) and sample rate.
pub const TICKS_PER_SECOND: i64 = 705_600_000;

/// An instant or a duration, in units of 1/705 600 000 s.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Time(pub i64);

impl Time {
    pub const ZERO: Time = Time(0);
    pub const MAX: Time = Time(i64::MAX / 4);

    pub fn from_secs(s: f64) -> Self {
        Time((s * TICKS_PER_SECOND as f64).round() as i64)
    }
    pub fn from_millis(ms: i64) -> Self {
        Time(ms * (TICKS_PER_SECOND / 1000))
    }
    pub fn secs(self) -> f64 {
        self.0 as f64 / TICKS_PER_SECOND as f64
    }
    /// Start of frame `n`. Rounds up, so that `to_frame` gives `n` back also with rates that do not divide a second exactly.
    pub fn from_frame(n: i64, fps: FrameRate) -> Self {
        Time(-(-(n as i128 * TICKS_PER_SECOND as i128 * fps.den as i128)).div_euclid(fps.num as i128) as i64)
    }
    /// Frame being shown at this instant (floor).
    pub fn to_frame(self, fps: FrameRate) -> i64 {
        (self.0 as i128 * fps.num as i128).div_euclid(TICKS_PER_SECOND as i128 * fps.den as i128) as i64
    }
    /// Nearest frame boundary.
    pub fn snap_to_frame(self, fps: FrameRate) -> Self {
        let half = Time::from_frame(1, fps).0 / 2;
        Time::from_frame(Time(self.0 + half).to_frame(fps), fps)
    }
    pub fn from_samples(n: i64, rate: u32) -> Self {
        Time((n as i128 * TICKS_PER_SECOND as i128 / rate as i128) as i64)
    }
    pub fn to_samples(self, rate: u32) -> i64 {
        (self.0 as i128 * rate as i128).div_euclid(TICKS_PER_SECOND as i128) as i64
    }
    pub fn scale(self, k: f64) -> Self {
        Time((self.0 as f64 * k).round() as i64)
    }
    pub fn abs(self) -> Self {
        Time(self.0.abs())
    }
    /// `HH:MM:SS:FF`
    pub fn timecode(self, fps: FrameRate) -> String {
        let neg = if self.0 < 0 { "-" } else { "" };
        let f = self.abs().to_frame(fps);
        let base = fps.nominal();
        let s = f / base;
        format!("{neg}{:02}:{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60, f % base)
    }
}
impl Add for Time {
    type Output = Time;
    fn add(self, o: Time) -> Time {
        Time(self.0 + o.0)
    }
}
impl Sub for Time {
    type Output = Time;
    fn sub(self, o: Time) -> Time {
        Time(self.0 - o.0)
    }
}
impl Neg for Time {
    type Output = Time;
    fn neg(self) -> Time {
        Time(-self.0)
    }
}
impl Mul<i64> for Time {
    type Output = Time;
    fn mul(self, k: i64) -> Time {
        Time(self.0 * k)
    }
}
impl AddAssign for Time {
    fn add_assign(&mut self, o: Time) {
        self.0 += o.0
    }
}
impl SubAssign for Time {
    fn sub_assign(&mut self, o: Time) {
        self.0 -= o.0
    }
}

/// Rational frame rate, e.g. 30000/1001.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct FrameRate {
    pub num: u32,
    pub den: u32,
}

impl FrameRate {
    pub const FPS_24: Self = Self { num: 24, den: 1 };
    pub const FPS_25: Self = Self { num: 25, den: 1 };
    pub const FPS_30: Self = Self { num: 30, den: 1 };
    pub const FPS_60: Self = Self { num: 60, den: 1 };
    pub const FPS_23_976: Self = Self { num: 24000, den: 1001 };
    pub const FPS_29_97: Self = Self { num: 30000, den: 1001 };
    pub const FPS_59_94: Self = Self { num: 60000, den: 1001 };
    pub fn as_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }
    /// Integer frames per timecode second (30 for 29.97).
    pub fn nominal(self) -> i64 {
        ((self.num as f64 / self.den as f64).round() as i64).max(1)
    }
    pub fn frame_duration(self) -> Time {
        Time::from_frame(1, self)
    }
    /// Closest usual rate for a measured value.
    pub fn from_f64(v: f64) -> Self {
        for r in [
            Self::FPS_23_976,
            Self::FPS_24,
            Self::FPS_25,
            Self::FPS_29_97,
            Self::FPS_30,
            Self::FPS_59_94,
            Self::FPS_60,
        ] {
            if (r.as_f64() - v).abs() < 0.005 {
                return r;
            }
        }
        Self { num: (v * 1000.0).round().max(1.0) as u32, den: 1000 }
    }
}
impl Default for FrameRate {
    fn default() -> Self {
        Self::FPS_30
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn usual_rates_are_exact() {
        for r in [
            FrameRate::FPS_23_976,
            FrameRate::FPS_24,
            FrameRate::FPS_25,
            FrameRate::FPS_29_97,
            FrameRate::FPS_30,
            FrameRate::FPS_59_94,
            FrameRate::FPS_60,
        ] {
            assert_eq!(TICKS_PER_SECOND as i128 * r.den as i128 % r.num as i128, 0);
            for n in [0, 1, 7, 1799, 107_892, 5_000_000] {
                assert_eq!(Time::from_frame(n, r).to_frame(r), n);
            }
        }
        for s in [44_100, 48_000, 96_000] {
            assert_eq!(TICKS_PER_SECOND % s, 0);
        }
    }
    #[test]
    fn floor_for_negative_times() {
        assert_eq!(Time(-1).to_frame(FrameRate::FPS_30), -1);
        assert_eq!(Time(-1).to_samples(48_000), -1);
    }
    #[test]
    fn timecode() {
        assert_eq!(Time::from_secs(3661.5).timecode(FrameRate::FPS_30), "01:01:01:15");
    }
    #[test]
    fn odd_rates_come_back() {
        for fps in [
            FrameRate { num: 2983, den: 100 },
            FrameRate { num: 1499, den: 100 },
            FrameRate::FPS_29_97,
            FrameRate { num: 7, den: 3 },
        ] {
            for n in -2000..2000 {
                assert_eq!(Time::from_frame(n, fps).to_frame(fps), n);
            }
        }
    }
}
