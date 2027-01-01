//! Compressor, gate and limiter.
use super::Params;
use crate::dsp::*;
use std::collections::VecDeque;

/// Peak level that rises at once and falls slowly enough not to follow the wave itself. Left and right linked.
#[derive(Default)]
struct Detector {
    level: f32,
}
impl Detector {
    fn next(&mut self, f: Frame, fall: f32) -> f32 {
        self.level = f[0].abs().max(f[1].abs()).max(self.level * fall);
        self.level
    }
}

/// dB taken away for a level `x`, both in dB. The knee is a parabola that joins both straight parts.
pub(crate) fn reduction(x: f32, threshold: f32, ratio: f32, knee: f32) -> f32 {
    let slope = 1.0 - 1.0 / ratio.max(1.0);
    let d = x - threshold;
    if 2.0 * d <= -knee {
        0.0
    } else if 2.0 * d < knee {
        slope * (d + knee / 2.0).powi(2) / (2.0 * knee)
    } else {
        slope * d
    }
}

pub(crate) struct Compressor {
    rate: u32,
    decay: f32,
    det: Detector,
    gr: f32,
    smooth: [Smooth; 4],
    /// dB removed, for the meter.
    pub shown: f32,
}
impl Compressor {
    pub fn new(rate: u32) -> Self {
        Self {
            rate,
            decay: block_decay(rate, 0.012),
            det: Detector::default(),
            gr: 0.0,
            smooth: Default::default(),
            shown: 0.0,
        }
    }
    pub fn reset(&mut self) {
        *self = Self::new(self.rate);
    }
    pub fn process(&mut self, x: &mut Block, key: Option<&Block>, p: &Params) {
        let s: [(f32, f32); 4] = std::array::from_fn(|i| {
            self.smooth[i].next(p.float(["threshold", "ratio", "knee", "makeup"][i]), self.decay)
        });
        let (attack, release) = (pole(p.float("attack").1, self.rate), pole(p.float("release").1, self.rate));
        let fall = pole((p.float("release").1 * 0.5).clamp(2.0, 8.0), self.rate);
        let quiet = db_to_gain(s[0].0.min(s[0].1) - s[2].0.max(s[2].1) / 2.0);
        self.shown = 0.0;
        for i in 0..Q {
            let k = i as f32 / Q as f32;
            let [thr, ratio, knee, makeup] = s.map(|(a, b)| lerp(a, b, k));
            let level = self.det.next(key.map_or(x[i], |k| k[i]), fall);
            let want = if level > quiet { reduction(gain_to_db(level), thr, ratio, knee) } else { 0.0 };
            let c = if want > self.gr { attack } else { release };
            self.gr = want + (self.gr - want) * c;
            if self.gr < 1e-5 {
                self.gr = 0.0;
            }
            self.shown = self.shown.max(self.gr);
            let g = db_to_gain(makeup - self.gr);
            x[i][0] *= g;
            x[i][1] *= g;
        }
        self.det.level = flush(self.det.level);
    }
}

/// Distance in dB between opening and closing, so that a level sitting on the threshold does not chatter.
const HYSTERESIS: f32 = 3.0;

pub(crate) struct Gate {
    rate: u32,
    det: Detector,
    gain: f32,
    hold: f32,
    open: bool,
    started: bool,
    pub shown: f32,
}
impl Gate {
    pub fn new(rate: u32) -> Self {
        Self { rate, det: Detector::default(), gain: 1.0, hold: 0.0, open: false, started: false, shown: 0.0 }
    }
    pub fn reset(&mut self) {
        *self = Self::new(self.rate);
    }
    pub fn process(&mut self, x: &mut Block, p: &Params) {
        let (thr, range) = (p.float("threshold").1, p.float("range").1);
        let (on, off) = (db_to_gain(thr), db_to_gain(thr - HYSTERESIS));
        let closed = if range <= -89.9 { 0.0 } else { db_to_gain(range) };
        let (attack, release) = (pole(p.float("attack").1, self.rate), pole(p.float("release").1, self.rate));
        let hold = p.float("hold").1 * 0.001 * self.rate as f32;
        let fall = pole(8.0, self.rate);
        if !self.started {
            self.started = true;
            self.gain = closed;
        }
        self.shown = 0.0;
        for f in x.iter_mut() {
            let level = self.det.next(*f, fall);
            if level >= on {
                self.open = true;
                self.hold = hold;
            } else if self.open && level < off {
                if self.hold > 0.0 {
                    self.hold -= 1.0;
                } else {
                    self.open = false;
                }
            } else if self.open {
                self.hold = hold;
            }
            if self.open {
                self.gain = 1.0 + (self.gain - 1.0) * attack;
                if self.gain > 0.99999 {
                    self.gain = 1.0;
                }
            } else {
                // Falls evenly in dB.
                self.gain = (self.gain * release).max(closed);
                if self.gain < 1e-6 {
                    self.gain = closed;
                }
            }
            self.shown = self.shown.max(-gain_to_db(self.gain.max(1e-5)));
            f[0] *= self.gain;
            f[1] *= self.gain;
        }
        self.det.level = flush(self.det.level);
    }
}

/// Taps on each side of the filter that finds peaks between samples.
const TP: usize = 12;
/// Values at 1/4, 2/4 and 3/4 between two samples.
fn between() -> &'static [[f32; 2 * TP]; 3] {
    static K: std::sync::OnceLock<[[f32; 2 * TP]; 3]> = std::sync::OnceLock::new();
    K.get_or_init(|| {
        std::array::from_fn(|p| {
            let at = TP as f64 - 1.0 + (p as f64 + 1.0) / 4.0;
            let w: [f64; 2 * TP] = std::array::from_fn(|i| {
                let d = i as f64 - at;
                let x = std::f64::consts::PI * d;
                x.sin() / x * (std::f64::consts::FRAC_PI_2 * d / TP as f64).cos().powi(2)
            });
            let sum: f64 = w.iter().sum();
            w.map(|v| (v / sum) as f32)
        })
    })
}

/// Look-ahead limiter. The gain is already down when a peak arrives, and peaks between samples count too.
pub(crate) struct Limiter {
    rate: u32,
    decay: f32,
    latency: usize,
    /// Distance from the gain computer to the output.
    look: usize,
    line: VecDeque<Frame>,
    /// Candidates for the smallest gain of the window: (time, gain), growing.
    mins: VecDeque<(u64, f32)>,
    now: u64,
    held: f32,
    /// Two moving averages in a row give a smooth, overshoot-free descent.
    boxes: [(VecDeque<f32>, f64); 2],
    smooth: [Smooth; 2],
    pub shown: f32,
}
impl Limiter {
    pub fn new(rate: u32) -> Self {
        let latency = latency_blocks(0.005, rate) * Q;
        let look = latency - TP;
        // Window lengths n1 and n2 cover look + 1 samples together when n1 + n2 - 1 = look + 1.
        let n1 = look / 2 + 1;
        let n2 = look + 2 - n1;
        let b = |n: usize| (VecDeque::from(vec![1.0; n]), n as f64);
        Self {
            rate,
            decay: block_decay(rate, 0.012),
            latency,
            look,
            line: VecDeque::from(vec![[0.0; 2]; latency]),
            mins: VecDeque::new(),
            now: 0,
            held: 1.0,
            boxes: [b(n1), b(n2)],
            smooth: Default::default(),
            shown: 0.0,
        }
    }
    pub fn reset(&mut self) {
        *self = Self::new(self.rate);
    }
    pub fn process(&mut self, x: &mut Block, p: &Params) {
        let ceil = self.smooth[0].next(p.float("ceiling"), self.decay);
        let gain = self.smooth[1].next(p.float("gain"), self.decay);
        let (ceil, gain) =
            ((db_to_gain(ceil.0), db_to_gain(ceil.1)), (db_to_gain(gain.0), db_to_gain(gain.1)));
        let back = 1.0 - pole(p.float("release").1, self.rate);
        let taps = between();
        self.shown = 0.0;
        for (i, out) in x.iter_mut().enumerate() {
            let k = i as f32 / Q as f32;
            let (c, g) = (lerp(ceil.0, ceil.1, k), lerp(gain.0, gain.1, k));
            self.line.push_back([out[0] * g, out[1] * g]);
            let n = self.line.len();
            // Peak around the sample that came in TP samples ago.
            let mid = self.line[n - 1 - TP];
            let mut peak = mid[0].abs().max(mid[1].abs());
            if peak > c * 0.5 {
                for t in taps {
                    let (mut l, mut r) = (0.0, 0.0);
                    for (j, w) in t.iter().enumerate() {
                        let f = self.line[n - 2 * TP + j];
                        l += f[0] * w;
                        r += f[1] * w;
                    }
                    peak = peak.max(l.abs()).max(r.abs());
                }
            }
            let need = if peak > c { c / peak } else { 1.0 };
            while self.mins.back().is_some_and(|m| m.1 >= need) {
                self.mins.pop_back();
            }
            self.mins.push_back((self.now, need));
            while self.mins.front().is_some_and(|m| m.0 + (self.look as u64) < self.now) {
                self.mins.pop_front();
            }
            self.now += 1;
            let low = self.mins.front().map_or(1.0, |m| m.1);
            self.held = (self.held + (1.0 - self.held) * back).min(low);
            let mut v = self.held;
            for (q, sum) in &mut self.boxes {
                q.push_back(v);
                *sum += v as f64 - q.pop_front().unwrap_or(1.0) as f64;
                v = (*sum / q.len() as f64) as f32;
            }
            let v = v.min(1.0);
            self.shown = self.shown.max(-gain_to_db(v));
            let f = self.line.pop_front().unwrap_or_default();
            // The clamp only removes rounding errors, and what a ceiling that has just been lowered did not foresee.
            *out = [(f[0] * v).clamp(-c, c), (f[1] * v).clamp(-c, c)];
        }
        if self.held > 0.999_999 {
            self.held = 1.0;
        }
    }
    pub fn delay(&self) -> usize {
        self.latency
    }
}
/// Blocks needed to hold a time. Latencies are whole blocks so that every stage stays on the same grid.
pub(crate) fn latency_blocks(secs: f32, rate: u32) -> usize {
    ((secs * rate as f32) / Q as f32).ceil().max(1.0) as usize
}
