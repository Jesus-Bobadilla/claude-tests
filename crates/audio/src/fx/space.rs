//! Reverb and delay.
use super::Params;
use crate::dsp::*;
use std::f32::consts::TAU;

const N: usize = 8;
/// Lengths in ms of the diffusion steps, each one spread over eight lines.
const DIFFUSION: [f32; 4] = [7.0, 13.0, 23.0, 37.0];
/// Relative places inside each step; irregular so that echoes never pile up.
const SPREAD: [[f32; N]; 4] = [
    [0.093, 0.181, 0.329, 0.462, 0.557, 0.701, 0.812, 0.977],
    [0.871, 0.118, 0.604, 0.257, 0.983, 0.402, 0.746, 0.521],
    [0.439, 0.967, 0.152, 0.683, 0.291, 0.827, 0.074, 0.588],
    [0.716, 0.338, 0.904, 0.061, 0.512, 0.227, 0.991, 0.641],
];
const FLIP: [[f32; N]; 4] = [
    [1.0, -1.0, 1.0, 1.0, -1.0, 1.0, -1.0, -1.0],
    [-1.0, 1.0, 1.0, -1.0, 1.0, 1.0, -1.0, 1.0],
    [1.0, 1.0, -1.0, 1.0, -1.0, -1.0, 1.0, 1.0],
    [-1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, 1.0],
];
/// Lengths of the feedback lines relative to the room, not harmonically related.
const ROOM: [f32; N] = [1.0, 1.0937, 1.2081, 1.3217, 1.4543, 1.6021, 1.7643, 1.9429];
/// Speed of the slow movement of each line, in Hz. It keeps resonances from ringing in place.
const WOBBLE: [f32; N] = [0.31, 0.47, 0.59, 0.73, 0.37, 0.53, 0.67, 0.83];

/// Every output is a mix of every input with the same energy.
fn hadamard(v: &mut [f32; N]) {
    for h in [1, 2, 4] {
        for i in (0..N).step_by(2 * h) {
            for j in i..i + h {
                let (a, b) = (v[j], v[j + h]);
                v[j] = a + b;
                v[j + h] = a - b;
            }
        }
    }
    for x in v {
        *x *= 0.353_553_4;
    }
}
fn room_ms(size: f32) -> f32 {
    lerp(22.0, 78.0, size)
}
/// Seconds to fall 60 dB.
pub(crate) fn rt60(size: f32) -> f32 {
    0.35 * 18f32.powf(size)
}

/// Feedback delay network fed by a diffuser: eight lines split the sound into thousands of echoes within 80 ms, then eight
/// longer ones keep it going.
pub(crate) struct Reverb {
    rate: u32,
    decay: f32,
    pre: [DelayLine; 2],
    diff: Vec<[(DelayLine, usize); N]>,
    lines: [DelayLine; N],
    len: [f32; N],
    damp: [f32; N],
    low: Frame,
    phase: [f32; N],
    smooth: [Smooth; 5],
}
impl Reverb {
    pub fn new(rate: u32) -> Self {
        let ms = rate as f32 / 1000.0;
        Self {
            rate,
            decay: block_decay(rate, 0.03),
            pre: std::array::from_fn(|_| DelayLine::new((ms * 205.0) as usize)),
            diff: (0..4)
                .map(|s| {
                    std::array::from_fn(|i| {
                        let d = (SPREAD[s][i] * DIFFUSION[s] * ms) as usize;
                        (DelayLine::new(d), d)
                    })
                })
                .collect(),
            lines: std::array::from_fn(|i| DelayLine::new((room_ms(1.0) * ROOM[i] * ms) as usize + 64)),
            len: [0.0; N],
            damp: [0.0; N],
            low: [0.0; 2],
            phase: std::array::from_fn(|i| i as f32 / N as f32),
            smooth: Default::default(),
        }
    }
    pub fn reset(&mut self) {
        for d in &mut self.pre {
            d.clear();
        }
        for d in self.diff.iter_mut().flatten() {
            d.0.clear();
        }
        for d in &mut self.lines {
            d.clear();
        }
        self.damp = [0.0; N];
        self.low = [0.0; 2];
        self.smooth = Default::default();
    }
    pub fn process(&mut self, x: &mut Block, p: &Params) {
        let ms = self.rate as f32 / 1000.0;
        let first = !self.smooth[0].is_init();
        let s: [(f32, f32); 5] = std::array::from_fn(|i| {
            self.smooth[i].next(p.float(["size", "damping", "predelay", "width", "mix"][i]), self.decay)
        });
        let size = s[0].1;
        // Line lengths glide slowly: moving them bends the pitch of the tail.
        let glide = block_decay(self.rate, 0.25);
        let want: [f32; N] = ROOM.map(|r| r * room_ms(size) * ms);
        if first {
            self.len = want;
        }
        let from = self.len;
        for i in 0..N {
            let d = (self.len[i] - want[i]) * glide;
            self.len[i] = want[i] + if d.abs() < 1e-2 { 0.0 } else { d };
        }
        let depth = 0.16 * ms;
        let keep: [f32; N] =
            std::array::from_fn(|i| 10f32.powf(-3.0 * self.len[i] / (rt60(size) * self.rate as f32)));
        // Every turn of the loop loses treble. With no damping it must lose none, hence the last factor.
        let cut = (-TAU * (17000.0 * 0.07f32.powf(s[1].1)).min(self.rate as f32 * 0.45) / self.rate as f32)
            .exp()
            * (s[1].1 * 8.0).min(1.0);
        let hp = (-TAU * 35.0 / self.rate as f32).exp();
        // Longer tails add up more energy. This keeps the wet level near the dry one at any size.
        let level = 1.6 * (1.0 - keep[N / 2] * keep[N / 2]).sqrt();
        let ((w0, d0), (w1, d1)) = (wet_dry(s[4].0), wet_dry(s[4].1));
        for (i, f) in x.iter_mut().enumerate() {
            let k = i as f32 / Q as f32;
            let pre = lerp(s[2].0, s[2].1, k) * ms;
            let mut inp = [0.0; 2];
            for c in 0..2 {
                self.pre[c].push(f[c]);
                let v = if pre < 1.0 { self.pre[c].read(0) } else { self.pre[c].read_frac(pre) };
                self.low[c] = v + (self.low[c] - v) * hp;
                inp[c] = v - self.low[c];
            }
            let mut v: [f32; N] = std::array::from_fn(|i| inp[i & 1] * 0.5);
            for (s, step) in self.diff.iter_mut().enumerate() {
                for (i, (d, n)) in step.iter_mut().enumerate() {
                    d.push(v[i]);
                    v[i] = d.read(*n) * FLIP[s][i];
                }
                hadamard(&mut v);
            }
            let mut r = [0.0; N];
            let mut sum = 0.0;
            for i in 0..N {
                self.phase[i] += WOBBLE[i] / self.rate as f32;
                if self.phase[i] >= 1.0 {
                    self.phase[i] -= 1.0;
                }
                // A parabola is close enough to a sine here and much cheaper.
                let t = self.phase[i] * 2.0 - 1.0;
                let wob = 4.0 * t * (1.0 - t.abs());
                let o =
                    self.lines[i].read_frac(lerp(from[i], self.len[i], k) + depth * (1.0 + wob)) * keep[i];
                self.damp[i] = o + (self.damp[i] - o) * cut;
                r[i] = self.damp[i];
                sum += r[i];
            }
            sum *= 2.0 / N as f32;
            for i in 0..N {
                self.lines[i].push(v[i] + r[i] - sum);
            }
            let (l, rr) = (r[0] + r[2] + r[4] + r[6] + v[0] + v[2], r[1] + r[3] + r[5] + r[7] + v[1] + v[3]);
            let (mid, side) = ((l + rr) * 0.5, (l - rr) * 0.5 * lerp(s[3].0, s[3].1, k));
            let (w, d) = (lerp(w0, w1, k) * level, lerp(d0, d1, k));
            f[0] = f[0] * d + (mid + side) * w;
            f[1] = f[1] * d + (mid - side) * w;
        }
        for v in self.damp.iter_mut().chain(&mut self.low) {
            *v = flush(*v);
        }
    }
}

/// Echoes, with a low pass inside the loop: each one is darker than the last.
pub(crate) struct Delay {
    rate: u32,
    decay: f32,
    lines: [DelayLine; 2],
    tone: Frame,
    smooth: [Smooth; 4],
}
impl Delay {
    pub fn new(rate: u32) -> Self {
        Self {
            rate,
            decay: block_decay(rate, 0.04),
            lines: std::array::from_fn(|_| DelayLine::new((rate as f32 * 2.01) as usize)),
            tone: [0.0; 2],
            smooth: Default::default(),
        }
    }
    pub fn reset(&mut self) {
        for l in &mut self.lines {
            l.clear();
        }
        self.tone = [0.0; 2];
        self.smooth = Default::default();
    }
    pub fn process(&mut self, x: &mut Block, p: &Params) {
        let s: [(f32, f32); 4] = std::array::from_fn(|i| {
            self.smooth[i].next(p.float(["time", "feedback", "tone", "mix"][i]), self.decay)
        });
        let ping = p.bool("ping_pong");
        let ms = self.rate as f32 / 1000.0;
        let tone = s[2].1;
        let cut = if tone > 0.999 {
            0.0
        } else {
            (-TAU * (500.0 * 40f32.powf(tone)).min(self.rate as f32 * 0.45) / self.rate as f32).exp()
        };
        let ((w0, d0), (w1, d1)) = (wet_dry(s[3].0), wet_dry(s[3].1));
        for (i, f) in x.iter_mut().enumerate() {
            let k = i as f32 / Q as f32;
            // Read before writing, hence one sample less.
            let d = (lerp(s[0].0, s[0].1, k) * ms - 1.0).max(1.0);
            let fb = lerp(s[1].0, s[1].1, k);
            let mut y = [0.0; 2];
            for c in 0..2 {
                let v = self.lines[c].read_frac(d);
                self.tone[c] = v + (self.tone[c] - v) * cut;
                y[c] = self.tone[c];
            }
            if ping {
                self.lines[0].push((f[0] + f[1]) * 0.5 + y[1] * fb);
                self.lines[1].push(y[0] * fb);
            } else {
                for c in 0..2 {
                    self.lines[c].push(f[c] + y[c] * fb);
                }
            }
            let (w, d) = (lerp(w0, w1, k), lerp(d0, d1, k));
            for c in 0..2 {
                f[c] = f[c] * d + y[c] * w;
            }
        }
        self.tone = self.tone.map(flush);
    }
}
