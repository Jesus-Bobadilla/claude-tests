//! Parametric equaliser: 24 dB/oct cuts, two shelves and two bells.
//!
//! Filters are topology preserving state variable ones: same responses as the usual RBJ biquads, but they stay stable and
//! quiet while their parameters move.
use super::Params;
use crate::dsp::*;
use std::f32::consts::PI;

const BANDS: usize = 8;
/// Smallest `low_cut` and largest `high_cut` mean "off".
const CUT_OFF: (f32, f32) = (10.0, 22000.0);
/// Quality factors of the two halves of a fourth order Butterworth filter.
const BUTTER: [f32; 2] = [0.541_196_1, 1.306_563];

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    LowCut,
    LowShelf,
    Bell,
    HighShelf,
    HighCut,
}

/// Frequency, gain in dB and Q of every filter.
type Values = [(f32, f32, f32); BANDS];
const SHAPES: [Shape; BANDS] = [
    Shape::LowCut,
    Shape::LowCut,
    Shape::LowShelf,
    Shape::Bell,
    Shape::Bell,
    Shape::HighShelf,
    Shape::HighCut,
    Shape::HighCut,
];

#[derive(Clone, Copy, Default)]
struct Coef {
    g: f32,
    k: f32,
    a: [f32; 3],
    m: [f32; 3],
}

impl Coef {
    fn new(shape: Shape, (freq, gain, q): (f32, f32, f32), rate: u32) -> Self {
        let r = rate as f32;
        let w = (PI * freq.clamp(1.0, r * 0.49) / r).tan();
        let a = 10f32.powf(gain / 40.0);
        let (g, k, m) = match shape {
            Shape::LowCut => (w, 1.0 / q, [1.0, -1.0 / q, -1.0]),
            Shape::HighCut => (w, 1.0 / q, [0.0, 0.0, 1.0]),
            Shape::Bell => {
                let k = 1.0 / (q * a);
                (w, k, [1.0, k * (a * a - 1.0), 0.0])
            }
            Shape::LowShelf => {
                let k = 1.0 / q;
                (w / a.sqrt(), k, [1.0, k * (a - 1.0), a * a - 1.0])
            }
            Shape::HighShelf => {
                let k = 1.0 / q;
                (w * a.sqrt(), k, [a * a, k * (1.0 - a) * a, 1.0 - a * a])
            }
        };
        let a1 = 1.0 / (1.0 + g * (g + k));
        Self { g, k, a: [a1, g * a1, g * g * a1], m }
    }
    /// Gain in dB at a frequency.
    fn response(&self, freq: f32, rate: u32) -> f32 {
        let x = (std::f64::consts::PI * (freq as f64 / rate as f64).clamp(0.0, 0.4999)).tan() / self.g as f64;
        // s = jx in 1/(s²+ks+1)
        let (re, im) = (1.0 - x * x, self.k as f64 * x);
        let d = re * re + im * im;
        let (lr, li) = (re / d, -im / d);
        let (br, bi) = (-li * x, lr * x);
        let [m0, m1, m2] = self.m.map(f64::from);
        let (hr, hi) = (m0 + m1 * br + m2 * lr, m1 * bi + m2 * li);
        (10.0 * (hr * hr + hi * hi).max(1e-20).log10()) as f32
    }
}
fn is_on(shape: Shape, (freq, gain, _): (f32, f32, f32)) -> bool {
    match shape {
        Shape::LowCut => freq > CUT_OFF.0 * 1.001,
        Shape::HighCut => freq < CUT_OFF.1 * 0.999,
        _ => gain.abs() > 1e-4,
    }
}

/// Everything that moves: logarithmic frequencies and Qs, gains in dB.
const PARAMS: [&str; 12] = [
    "low_cut",
    "low_freq",
    "low_gain",
    "mid1_freq",
    "mid1_gain",
    "mid1_q",
    "mid2_freq",
    "mid2_gain",
    "mid2_q",
    "high_freq",
    "high_gain",
    "high_cut",
];
fn is_log(i: usize) -> bool {
    !matches!(i, 2 | 4 | 7 | 10)
}
fn values(p: &[f32; 12]) -> Values {
    let e = |i: usize| p[i].exp();
    let shelf = std::f32::consts::FRAC_1_SQRT_2;
    [
        (e(0), 0.0, BUTTER[0]),
        (e(0), 0.0, BUTTER[1]),
        (e(1), p[2], shelf),
        (e(3), p[4], e(5)),
        (e(6), p[7], e(8)),
        (e(9), p[10], shelf),
        (e(11), 0.0, BUTTER[0]),
        (e(11), 0.0, BUTTER[1]),
    ]
}

pub(crate) struct Eq {
    rate: u32,
    decay: f32,
    smooth: [Smooth; 12],
    /// Parameters `coef` was made for.
    made: Option<[f32; 12]>,
    coef: [Coef; BANDS],
    on: [bool; BANDS],
    state: [[Frame; 2]; BANDS],
}

impl Eq {
    pub fn new(rate: u32) -> Self {
        Self {
            rate,
            decay: block_decay(rate, 0.012),
            smooth: Default::default(),
            made: None,
            coef: Default::default(),
            on: [false; BANDS],
            state: [[[0.0; 2]; 2]; BANDS],
        }
    }
    pub fn reset(&mut self) {
        *self = Self::new(self.rate);
    }
    fn run(&mut self, x: &mut [Frame], p: [f32; 12]) {
        if self.made != Some(p) {
            self.made = Some(p);
            let v = values(&p);
            for i in 0..BANDS {
                let on = is_on(SHAPES[i], v[i]);
                if on {
                    self.coef[i] = Coef::new(SHAPES[i], v[i], self.rate);
                }
                if on && !self.on[i] {
                    // Start as if the current sample had always been there, so the filter comes in without a step.
                    let now = x.first().copied().unwrap_or_default();
                    self.state[i] = [[0.0; 2], if SHAPES[i] == Shape::HighCut { now } else { [0.0; 2] }];
                }
                self.on[i] = on;
            }
        }
        for i in 0..BANDS {
            if !self.on[i] {
                continue;
            }
            let Coef { a: [a1, a2, a3], m: [m0, m1, m2], .. } = self.coef[i];
            let [mut s1, mut s2] = self.state[i];
            for f in x.iter_mut() {
                for c in 0..2 {
                    let v3 = f[c] - s2[c];
                    let v1 = a1 * s1[c] + a2 * v3;
                    let v2 = s2[c] + a2 * s1[c] + a3 * v3;
                    s1[c] = 2.0 * v1 - s1[c];
                    s2[c] = 2.0 * v2 - s2[c];
                    f[c] = m0 * f[c] + m1 * v1 + m2 * v2;
                }
            }
            self.state[i] = [s1.map(flush), s2.map(flush)];
        }
    }
    pub fn process(&mut self, x: &mut Block, p: &Params) {
        let (mut from, mut to) = ([0.0; 12], [0.0; 12]);
        for (i, id) in PARAMS.iter().enumerate() {
            let (a, b) = p.float(id);
            (from[i], to[i]) = self.smooth[i]
                .next(if is_log(i) { (a.max(1e-3).ln(), b.max(1e-3).ln()) } else { (a, b) }, self.decay);
        }
        if from == to {
            return self.run(x, to);
        }
        const SUB: usize = 8;
        for (n, part) in x.chunks_mut(SUB).enumerate() {
            let k = ((n + 1) * SUB) as f32 / Q as f32;
            self.run(
                part,
                std::array::from_fn(|i| if from[i] == to[i] { to[i] } else { lerp(from[i], to[i], k) }),
            );
        }
    }
}

/// Gain in dB of the whole effect at each frequency.
pub(crate) fn response(p: &Params, freqs: &[f32], rate: u32) -> Vec<f32> {
    let v: [f32; 12] = std::array::from_fn(|i| {
        let x = p.float(PARAMS[i]).0;
        if is_log(i) { x.max(1e-3).ln() } else { x }
    });
    let bands: Vec<Coef> = values(&v)
        .iter()
        .zip(SHAPES)
        .filter(|(v, s)| is_on(*s, **v))
        .map(|(v, s)| Coef::new(s, *v, rate))
        .collect();
    freqs.iter().map(|f| bands.iter().map(|c| c.response(*f, rate)).sum()).collect()
}
