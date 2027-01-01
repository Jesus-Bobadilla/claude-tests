//! A clip being played: reading its source at any speed, its effects, its volume and its fades.
use crate::{dsp::*, fx::*, mixer::Mixer};
use signalsmith_stretch::Stretch;
use ve_core::*;

/// What a clip needs from outside while it is rendered.
pub(crate) trait Host: Keys {
    fn read_media(&mut self, media: MediaId, start: i64, out: &mut [Frame]);
    fn read_sequence(&mut self, mixer: &mut Mixer, seq: SequenceId, start: i64, out: &mut [Frame]);
}

/// Position in samples, with fraction.
fn samples(t: Time, rate: u32) -> f64 {
    t.0 as f64 * rate as f64 / time::TICKS_PER_SECOND as f64
}
/// First sample at or after an instant.
fn first_sample(t: Time, rate: u32) -> i64 {
    -(-t).to_samples(rate)
}

/// Level of a clip along the timeline: which samples it covers, its fades and the crossfades with its neighbours.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Envelope {
    /// Samples where it sounds, crossfade after its end included.
    pub from: i64,
    pub to: i64,
    /// (start, length) of each part, in samples. Length 0 means none.
    fade_in: [(f64, f64); 2],
    fade_out: [(f64, f64); 2],
    cross_in: (f64, f64),
    cross_out: (f64, f64),
}
impl Envelope {
    /// `None` when the clip is silent. Where two clips crossfade, their own fades at that side do not apply.
    pub fn new(clips: &[Clip], i: usize, rate: u32) -> Option<Self> {
        let c = &clips[i];
        if !c.enabled || !matches!(c.source, Source::Media(_) | Source::Sequence(_)) {
            return None;
        }
        let none = (0.0, 0.0);
        let (start, end, full) = (samples(c.start, rate), samples(c.end(), rate), samples(c.duration, rate));
        let len = |t: Time| samples(t, rate).clamp(0.0, full);
        let mut e = Self {
            from: first_sample(c.start, rate),
            to: first_sample(c.end(), rate),
            fade_in: [none; 2],
            fade_out: [none; 2],
            cross_in: none,
            cross_out: none,
        };
        let joined = i.checked_sub(1).is_some_and(|p| clips[p].end() == c.start && clips[p].enabled);
        match c.transition_in {
            Some(t) if joined && t.duration > Time::ZERO => e.cross_in = (start, len(t.duration)),
            t => e.fade_in = [(start, len(c.audio.fade_in)), (start, t.map_or(0.0, |t| len(t.duration)))],
        }
        let next = clips
            .get(i + 1)
            .filter(|n| n.start == c.end())
            .and_then(|n| n.transition_in.map(|t| t.duration.min(n.duration)));
        match next {
            Some(d) if d > Time::ZERO => {
                e.cross_out = (end, samples(d, rate));
                e.to = first_sample(c.end() + d, rate);
            }
            _ => {
                let (a, b) = (
                    len(c.audio.fade_out),
                    if next.is_some() { 0.0 } else { c.transition_out.map_or(0.0, |t| len(t.duration)) },
                );
                e.fade_out = [(end - a, a), (end - b, b)];
            }
        }
        Some(e)
    }
    fn gain(&self, s: f64) -> f32 {
        use std::f64::consts::FRAC_PI_2;
        let part = |(a, n): (f64, f64)| ((s - a) / n).clamp(0.0, 1.0) * FRAC_PI_2;
        let mut g = 1.0;
        // Fades follow a sine squared: no corner at either end.
        for f in self.fade_in {
            if f.1 > 0.0 {
                g *= part(f).sin().powi(2);
            }
        }
        for f in self.fade_out {
            if f.1 > 0.0 {
                g *= part(f).cos().powi(2);
            }
        }
        if self.cross_in.1 > 0.0 {
            g *= part(self.cross_in).sin();
        }
        if self.cross_out.1 > 0.0 {
            g *= part(self.cross_out).cos();
        }
        g as f32
    }
    fn is_flat(&self, a: f64, b: f64) -> bool {
        let clear = |(s, n): (f64, f64), before: bool| n == 0.0 || if before { a >= s + n } else { b <= s };
        self.fade_in.iter().chain([&self.cross_in]).all(|f| clear(*f, true))
            && self.fade_out.iter().chain([&self.cross_out]).all(|f| clear(*f, false))
    }
}

enum Material {
    Media(MediaId),
    Nested(Box<Mixer>, SequenceId),
}
impl Material {
    fn read(&mut self, host: &mut dyn Host, start: i64, out: &mut [Frame]) {
        match self {
            Material::Media(m) => host.read_media(*m, start, out),
            Material::Nested(mixer, seq) => host.read_sequence(mixer, *seq, start, out),
        }
    }
}

enum Reader {
    /// Normal speed: samples are copied, moved by a whole number of samples.
    Direct(i64),
    /// Tape style: pitch follows the speed.
    Varispeed,
    Stretch(Box<Stretcher>),
}
struct Stretcher {
    st: Stretch,
    /// Next block to come out. `None` before the first one.
    next: Option<i64>,
    /// 1 or -1: the direction the source is being read.
    dir: i64,
    /// Samples of the source, counted in the direction of reading, already given to the stretcher.
    fed: i64,
}

/// Under this speed a sound is only a slow thump; it fades out towards a full stop.
const SLOW: f64 = 0.04;
/// Frames run before the first useful one when a chain starts in the middle, so that filters and levels settle.
pub(crate) const PREROLL: i64 = 16 * QI;

/// Fields that decide which source sample sounds at each instant. When they change the reader starts again.
#[derive(Clone, PartialEq)]
struct Mapping {
    source: Source,
    start: Time,
    source_in: Time,
    speed: Animated<f64>,
    keep_pitch: bool,
}
impl Mapping {
    fn matches(&self, c: &Clip) -> bool {
        self.start == c.start
            && self.source_in == c.source_in
            && self.keep_pitch == c.keep_pitch
            && self.speed == c.speed
            && self.source == c.source
    }
}

pub(crate) struct Voice {
    pub clip: ClipId,
    rate: u32,
    map: Mapping,
    material: Material,
    window: Window,
    reader: Reader,
    pub chain: Chain,
    /// Next block the chain will take.
    chain_in: i64,
    volume: Smooth,
    pan: Smooth,
    decay: f32,
    block: Block,
    /// Timeline position of `block`.
    at: Option<i64>,
    /// Last block that used this voice, for cleaning up.
    pub used: i64,
}

impl Voice {
    pub fn new(c: &Clip, rate: u32, parent: &Mixer) -> Option<Self> {
        let (material, blend) = match &c.source {
            Source::Media(m) => (Material::Media(*m), 0),
            Source::Sequence(s) => (Material::Nested(Box::new(parent.nested()), *s), 128),
            _ => return None,
        };
        let chunk = if blend > 0 { 1024 } else { 512 };
        let map = Mapping {
            source: c.source.clone(),
            start: c.start,
            source_in: c.source_in,
            speed: c.speed.clone(),
            keep_pitch: c.keep_pitch,
        };
        let reader = if !c.speed.is_animated() && c.speed.base == 1.0 {
            let d = (c.source_in - c.start).0 as i128 * rate as i128;
            let tps = time::TICKS_PER_SECOND as i128;
            Reader::Direct((d + tps / 2).div_euclid(tps) as i64)
        } else if c.keep_pitch && (c.speed.is_animated() || c.speed.base.abs() != 1.0) {
            Reader::Stretch(Box::new(Stretcher {
                st: Stretch::preset_default(2, rate),
                next: None,
                dir: 1,
                fed: 0,
            }))
        } else {
            Reader::Varispeed
        };
        Some(Self {
            clip: c.id,
            rate,
            map,
            material,
            window: Window::new(chunk, blend),
            reader,
            chain: Chain::new(rate),
            chain_in: 0,
            volume: Smooth::default(),
            pan: Smooth::default(),
            decay: block_decay(rate, 0.012),
            block: SILENCE,
            at: None,
            used: 0,
        })
    }
    /// Is it still reading what the clip says?
    pub fn matches(&self, c: &Clip) -> bool {
        self.clip == c.id && self.map.matches(c)
    }

    /// Source of the timeline block at `g`, before effects.
    fn raw(&mut self, c: &Clip, g: i64, host: &mut dyn Host) -> Block {
        let Self { reader, window, material, rate, .. } = self;
        let rate = *rate;
        let mut out = SILENCE;
        let place = |s: i64| samples(c.source_time(Time::from_samples(s, rate)), rate);
        let speed = |s: i64| c.speed.at(c.local(Time::from_samples(s, rate)));
        let level = |v: f64| if v.is_finite() { (v.abs() / SLOW).min(1.0) as f32 } else { 0.0 };
        match reader {
            Reader::Direct(shift) => {
                out.copy_from_slice(
                    window.fetch(g + *shift, g + *shift + QI, &mut |a, o| material.read(host, a, o)),
                );
                return out;
            }
            Reader::Varispeed => {
                let (a, b) = (level(speed(g)), level(speed(g + QI)));
                if a == 0.0 && b == 0.0 {
                    return out;
                }
                let (p0, p1) = (place(g), place(g + QI));
                let step = (p1 - p0) / Q as f64;
                if step.abs() > 1000.0 {
                    return out;
                }
                let reach = sinc_reach(step.abs());
                let lo = p0.min(p1).floor() as i64 - reach;
                let x = window
                    .fetch(lo, p0.max(p1).ceil() as i64 + reach + 1, &mut |a, o| material.read(host, a, o));
                for (i, f) in out.iter_mut().enumerate() {
                    *f = sinc(x, p0 + step * i as f64 - lo as f64, step.abs());
                }
                apply_gain(&mut out, [a; 2], [b; 2]);
            }
            Reader::Stretch(s) => {
                let (a, b) = (level(speed(g)), level(speed(g + QI)));
                if a == 0.0 && b == 0.0 {
                    return out;
                }
                let (li, lo) = (s.st.input_latency() as i64, s.st.output_latency() as i64);
                let v = speed(g + QI / 2);
                let dir = if v < 0.0 {
                    -1
                } else if v > 0.0 {
                    1
                } else {
                    s.dir
                };
                // What has to be fed before the block that starts at `p` comes out: the middle of the analysis window must be
                // over the source of the sample that is `lo` samples ahead.
                let target = |p: i64| (place(p + lo) * dir as f64).round() as i64 + li;
                let mut feed = |from: i64, to: i64| -> Vec<Frame> {
                    if dir > 0 {
                        return window.fetch(from, to, &mut |a, o| material.read(host, a, o)).to_vec();
                    }
                    window
                        .fetch(1 - to, 1 - from, &mut |a, o| material.read(host, a, o))
                        .iter()
                        .rev()
                        .copied()
                        .collect()
                };
                let whole = li + lo;
                let mut from = s.next.unwrap_or(i64::MIN);
                if from != g || s.dir != dir || target(g + QI) - s.fed > 1 << 17 {
                    // Start early enough for every window that overlaps this block to be complete.
                    from = g - (whole as usize).div_ceil(Q) as i64 * QI;
                    s.dir = dir;
                    s.fed = target(from);
                    s.st.reset();
                    s.st.seek(feed(s.fed - whole * 3 / 2, s.fed).as_flattened(), v.abs());
                }
                while from <= g {
                    let end = target(from + QI).max(s.fed).min(s.fed + (1 << 17));
                    let input = if end > s.fed { feed(s.fed, end) } else { vec![] };
                    s.fed = end;
                    s.st.process(input.as_flattened(), out.as_flattened_mut());
                    from += QI;
                }
                s.next = Some(from);
                apply_gain(&mut out, [a; 2], [b; 2]);
            }
        }
        out
    }

    /// The timeline block at `g` (a multiple of the block size), with effects, volume, pan and fades.
    pub fn block(&mut self, c: &Clip, env: &Envelope, g: i64, host: &mut dyn Host) -> &Block {
        if self.at == Some(g) {
            return &self.block;
        }
        let rate = self.rate;
        let local = |s: i64| c.local(Time::from_samples(s, rate));
        let follows = self.at == Some(g - QI);
        if !follows {
            self.volume = Smooth::default();
            self.pan = Smooth::default();
        }
        self.chain.sync(&c.effects);
        let mut x = if self.chain.is_empty() {
            self.raw(c, g, host)
        } else {
            let need = g + self.chain.latency();
            if !follows || self.chain_in < need - PREROLL {
                self.chain.reset();
                self.chain_in = g - PREROLL;
            }
            self.chain_in = self.chain_in.min(need);
            loop {
                let pos = self.chain_in;
                let mut x = self.raw(c, pos, host);
                self.chain.process(&mut x, pos, env.from, &c.effects, &|p| (local(p), local(p + QI)), host);
                self.chain_in += QI;
                if pos >= need {
                    break x;
                }
            }
        };
        let (t0, t1) = (local(g), local(g + QI));
        let v = self
            .volume
            .next((db_to_gain(c.audio.volume_db.at(t0)), db_to_gain(c.audio.volume_db.at(t1))), self.decay);
        let p = self.pan.next((c.audio.pan.at(t0), c.audio.pan.at(t1)), self.decay);
        apply_gain(&mut x, pan_gains(p.0).map(|g| g * v.0), pan_gains(p.1).map(|g| g * v.1));
        if !env.is_flat(g as f64, (g + QI) as f64) {
            for (i, f) in x.iter_mut().enumerate() {
                let k = env.gain((g + i as i64) as f64);
                f[0] *= k;
                f[1] *= k;
            }
        }
        self.block = x;
        self.at = Some(g);
        &self.block
    }
}
