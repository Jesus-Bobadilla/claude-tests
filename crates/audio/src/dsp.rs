//! Small building blocks shared by the mixer and the effects.
use std::sync::OnceLock;

/// Left and right.
pub(crate) type Frame = [f32; 2];
/// Everything is computed in blocks of this many frames, aligned to multiples of it in the timeline. That is what makes
/// the result independent of the size of the buffers asked for.
pub(crate) const Q: usize = 64;
pub(crate) const QI: i64 = Q as i64;
pub(crate) type Block = [Frame; Q];
pub(crate) const SILENCE: Block = [[0.0; 2]; Q];
/// Levels from here down are treated as true silence, so a fader can really close.
pub(crate) const MIN_DB: f32 = -96.0;

pub(crate) fn db_to_gain(db: f32) -> f32 {
    if db == 0.0 {
        1.0
    } else if db <= MIN_DB || db.is_nan() {
        0.0
    } else {
        10f32.powf(db.min(60.0) / 20.0)
    }
}
pub(crate) fn gain_to_db(g: f32) -> f32 {
    20.0 * g.max(1e-10).log10()
}

/// Equal power balance with 0 dB in the centre: both gains squared always add up to 2.
pub(crate) fn pan_gains(pan: f32) -> Frame {
    let p = if pan.is_finite() { pan.clamp(-1.0, 1.0) } else { 0.0 };
    if p == 0.0 {
        return [1.0, 1.0];
    }
    let (s, c) = ((p as f64 + 1.0) * std::f64::consts::FRAC_PI_4).sin_cos();
    let k = std::f64::consts::SQRT_2;
    [if p >= 1.0 { 0.0 } else { (k * c) as f32 }, if p <= -1.0 { 0.0 } else { (k * s) as f32 }]
}

/// Equal power mix: gains of the processed and the original sound.
pub(crate) fn wet_dry(mix: f32) -> (f32, f32) {
    if mix >= 1.0 { (1.0, 0.0) } else { (mix.max(0.0) * std::f32::consts::FRAC_PI_2).sin_cos() }
}

/// Follows a parameter. Automation is followed exactly (the value is known at both ends of every block), while sudden
/// edits, which show up as a mismatch with the previous block, fade away in about 30 ms.
#[derive(Clone, Copy, Default)]
pub(crate) struct Smooth {
    cur: f32,
    init: bool,
}
impl Smooth {
    pub fn at(v: f32) -> Self {
        Self { cur: v, init: true }
    }
    pub fn value(&self) -> f32 {
        self.cur
    }
    pub fn is_init(&self) -> bool {
        self.init
    }
    /// `a` and `b` are the wanted values at the start and the end of the block. Returns what to ramp between.
    pub fn next(&mut self, (a, b): (f32, f32), decay: f32) -> (f32, f32) {
        if !self.init {
            *self = Self::at(a);
        }
        let from = self.cur;
        let mut rest = (from - a) * decay;
        if rest.abs() < 1e-5 * (1.0 + b.abs()) {
            rest = 0.0;
        }
        self.cur = b + rest;
        (from, self.cur)
    }
}
/// Decay per block for [`Smooth`].
pub(crate) fn block_decay(rate: u32, tau: f32) -> f32 {
    (-(Q as f32) / (rate as f32 * tau)).exp()
}
/// Coefficient of a one pole filter that covers 63 % of a step in `ms`.
pub(crate) fn pole(ms: f32, rate: u32) -> f32 {
    (-1000.0 / (ms.max(0.001) * rate as f32)).exp()
}

pub(crate) fn lerp(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

/// Multiply by a pair of gains that travel from `a` to `b` along the block.
pub(crate) fn apply_gain(x: &mut Block, a: Frame, b: Frame) {
    if a == b {
        if a == [1.0, 1.0] {
            return;
        }
        for f in x.iter_mut() {
            f[0] *= a[0];
            f[1] *= a[1];
        }
    } else {
        for (i, f) in x.iter_mut().enumerate() {
            let k = i as f32 / Q as f32;
            f[0] *= lerp(a[0], b[0], k);
            f[1] *= lerp(a[1], b[1], k);
        }
    }
}

/// Very small numbers turn into zero, so that decaying feedback never reaches the slow denormal range.
pub(crate) fn flush(x: f32) -> f32 {
    if x.abs() < 1e-18 { 0.0 } else { x }
}

/// Sound already computed, addressed by absolute position. Readers may be at different places.
#[derive(Default)]
pub(crate) struct Tape {
    base: i64,
    data: Vec<Frame>,
}
impl Tape {
    pub fn restart(&mut self, at: i64) {
        self.base = at;
        self.data.clear();
    }
    pub fn end(&self) -> i64 {
        self.base + self.data.len() as i64
    }
    pub fn push(&mut self, b: &Block) {
        self.data.extend_from_slice(b);
    }
    /// What is not there is silence.
    pub fn read(&self, pos: i64) -> Block {
        let mut out = SILENCE;
        let a = pos.max(self.base);
        let b = (pos + QI).min(self.end());
        if a < b {
            out[(a - pos) as usize..(b - pos) as usize]
                .copy_from_slice(&self.data[(a - self.base) as usize..(b - self.base) as usize]);
        }
        out
    }
    /// Forget what is before `pos`. Done in big steps because it moves the rest.
    pub fn trim(&mut self, pos: i64) {
        let n = (pos - self.base).clamp(0, self.data.len() as i64);
        if n >= 4096 {
            self.data.drain(..n as usize);
            self.base += n;
        }
    }
}

/// Delay line of one channel.
pub(crate) struct DelayLine {
    buf: Vec<f32>,
    w: usize,
}
impl DelayLine {
    pub fn new(max: usize) -> Self {
        Self { buf: vec![0.0; (max + 8).next_power_of_two()], w: 0 }
    }
    pub fn clear(&mut self) {
        self.buf.fill(0.0);
    }
    pub fn push(&mut self, x: f32) {
        self.w = (self.w + 1) & (self.buf.len() - 1);
        self.buf[self.w] = flush(x);
    }
    /// `read(0)` is the last sample pushed.
    pub fn read(&self, d: usize) -> f32 {
        self.buf[self.w.wrapping_sub(d) & (self.buf.len() - 1)]
    }
    /// Cubic interpolation. Exact at whole numbers. Needs `d >= 1`.
    pub fn read_frac(&self, d: f32) -> f32 {
        let d = d.clamp(1.0, (self.buf.len() - 4) as f32);
        let i = d as usize;
        let f = d - i as f32;
        if f == 0.0 {
            return self.read(i);
        }
        let [a, b, c, e] = [self.read(i - 1), self.read(i), self.read(i + 1), self.read(i + 2)];
        let c1 = 0.5 * (c - a);
        let c2 = a - 2.5 * b + 2.0 * c - 0.5 * e;
        let c3 = 0.5 * (e - a) + 1.5 * (b - c);
        ((c3 * f + c2) * f + c1) * f + b
    }
}

/// Zero crossings of the interpolation kernel on each side.
const HALF: usize = 24;
const PHASES: usize = 256;

/// Zero order modified Bessel function.
fn bessel(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > sum * 1e-12 {
        term *= (x / (2.0 * k)) * (x / (2.0 * k));
        sum += term;
        k += 1.0;
    }
    sum
}
/// Sinc with a Kaiser window, positive half, value and difference to the next one.
fn kernel() -> &'static [(f32, f32)] {
    static K: OnceLock<Vec<(f32, f32)>> = OnceLock::new();
    K.get_or_init(|| {
        let f = |i: usize| {
            let x = i as f64 / PHASES as f64;
            if i >= HALF * PHASES {
                return 0.0;
            }
            if i > 0 && i.is_multiple_of(PHASES) {
                return 0.0;
            }
            let w = bessel(9.0 * (1.0 - (x / HALF as f64).powi(2)).max(0.0).sqrt()) / bessel(9.0);
            let p = x * std::f64::consts::PI;
            w * if i == 0 { 1.0 } else { p.sin() / p }
        };
        (0..=HALF * PHASES + 1).map(|i| (f(i) as f32, (f(i + 1) - f(i)) as f32)).collect()
    })
}
/// How many samples [`sinc`] looks at on each side when reading `speed` samples per output sample.
pub(crate) fn sinc_reach(speed: f64) -> i64 {
    (HALF as f64 * speed.clamp(1.0, 32.0)).ceil() as i64 + 1
}
/// Band limited value of `x` at a fractional index. Over speed 1 the cutoff goes down so that nothing folds back.
pub(crate) fn sinc(x: &[Frame], at: f64, speed: f64) -> Frame {
    let scale = 1.0 / speed.clamp(1.0, 32.0);
    let half = HALF as f64 / scale;
    let lo = ((at - half).ceil().max(0.0)) as usize;
    let hi = ((at + half).floor().min(x.len() as f64 - 1.0)).max(-1.0) as i64;
    let k = kernel();
    let step = (scale * PHASES as f64) as f32;
    let (mut l, mut r, mut sum) = (0.0f32, 0.0f32, 0.0f32);
    for (i, f) in x.iter().enumerate().take((hi + 1) as usize).skip(lo) {
        let d = (i as f64 - at).abs() as f32 * step;
        let j = (d as usize).min(HALF * PHASES);
        let (v, dv) = k[j];
        let w = v + dv * (d - j as f32);
        l += f[0] * w;
        r += f[1] * w;
        sum += w;
    }
    if sum.abs() < 1e-3 {
        return [0.0; 2];
    }
    [l / sum, r / sum]
}

/// A piece of a longer sound kept in memory. It grows in the direction it is being read, asking for each sample once.
pub(crate) struct Window {
    base: i64,
    data: Vec<Frame>,
    chunk: i64,
    blend: usize,
}
impl Window {
    /// `blend`: samples mixed at the joint when reading backwards, for sounds that depend on their own past.
    pub fn new(chunk: usize, blend: usize) -> Self {
        Self { base: 0, data: vec![], chunk: chunk as i64, blend }
    }
    pub fn clear(&mut self) {
        self.data.clear();
    }
    fn end(&self) -> i64 {
        self.base + self.data.len() as i64
    }
    pub fn fetch(&mut self, a: i64, b: i64, read: &mut dyn FnMut(i64, &mut [Frame])) -> &[Frame] {
        if self.data.is_empty() || a > self.end() || b <= self.base {
            self.base = a;
            self.data.clear();
        }
        if a < self.base {
            // Backwards: put more in front and drop the far end.
            let lo = a.min(self.base - self.chunk);
            let extra = (self.base - lo) as usize;
            let blend = self.blend.min(self.data.len());
            let mut front = vec![[0.0; 2]; extra + blend];
            read(lo, &mut front);
            for i in 0..blend {
                let k = (i as f32 + 0.5) / blend as f32;
                for c in 0..2 {
                    self.data[i][c] = lerp(front[extra + i][c], self.data[i][c], k);
                }
            }
            front.truncate(extra);
            self.data.truncate((b - self.base).max(blend as i64) as usize);
            front.append(&mut self.data);
            self.data = front;
            self.base = lo;
        }
        if b > self.end() {
            let drop = (a - self.base).clamp(0, self.data.len() as i64);
            self.data.drain(..drop as usize);
            self.base += drop;
            let old = self.data.len();
            let n = (b - self.end()).max(self.chunk) as usize;
            self.data.resize(old + n, [0.0; 2]);
            let at = self.base + old as i64;
            read(at, &mut self.data[old..]);
        }
        &self.data[(a - self.base) as usize..(b - self.base) as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sinc_is_exact_at_samples_and_accurate_between() {
        let x: Vec<Frame> = (0..400)
            .map(|i| {
                let v = (i as f32 * 0.9).sin();
                [v, -v]
            })
            .collect();
        assert_eq!(sinc(&x, 200.0, 1.0)[0], x[200][0]);
        for i in 0..50 {
            let at = 150.0 + i as f64 * 1.37;
            let want = (at * 0.9).sin() as f32;
            assert!((sinc(&x, at, 1.0)[0] - want).abs() < 2e-4, "{at}");
        }
    }
    #[test]
    fn window_reads_each_sample_once_in_both_directions() {
        for dir in [1i64, -1] {
            let mut w = Window::new(50, 0);
            let mut count = std::collections::HashMap::new();
            for k in 0..200i64 {
                let a = dir * k * 13;
                let got = w
                    .fetch(a, a + 40, &mut |s, o| {
                        for (i, f) in o.iter_mut().enumerate() {
                            let p = s + i as i64;
                            *count.entry(p).or_insert(0) += 1;
                            *f = [p as f32, 0.0];
                        }
                    })
                    .to_vec();
                assert_eq!(got.len(), 40);
                for (i, f) in got.iter().enumerate() {
                    assert_eq!(f[0], (a + i as i64) as f32);
                }
            }
            assert!(count.values().all(|c| *c == 1));
        }
    }
    #[test]
    fn delay_line_cubic_is_exact_on_samples() {
        let mut d = DelayLine::new(100);
        for i in 0..300 {
            d.push((i as f32 * 0.1).sin());
        }
        assert_eq!(d.read_frac(10.0), (289.0f32 * 0.1).sin());
        assert!((d.read_frac(10.5) - (288.5f32 * 0.1).sin()).abs() < 1e-4);
    }
}
