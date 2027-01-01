//! The audio effects of the catalogue and the chains they form.
pub(crate) mod dynamics;
pub(crate) mod eq;
pub(crate) mod space;

use crate::dsp::*;
use signalsmith_stretch::Stretch;
use std::collections::HashMap;
use ve_core::{
    Effect, EffectId, ParamValue, Time, TrackId,
    effects::{EffectDef, ParamKind},
};

/// Parameters of one effect at both ends of a block, always inside the limits of the catalogue.
pub(crate) struct Params<'a> {
    pub effect: &'a Effect,
    pub def: &'static EffectDef,
    pub t: (Time, Time),
}
impl Params<'_> {
    pub fn float(&self, id: &str) -> (f32, f32) {
        let Some(ParamKind::Float { min, max, default, .. }) =
            self.def.params.iter().find(|p| p.id == id).map(|p| &p.kind)
        else {
            return (0.0, 0.0);
        };
        let fix = |v: f32| if v.is_nan() { *default } else { v.clamp(*min, *max) };
        match self.effect.params.get(id) {
            Some(ParamValue::Float(a)) if a.is_animated() => (fix(a.at(self.t.0)), fix(a.at(self.t.1))),
            Some(ParamValue::Float(a)) => (fix(a.base), fix(a.base)),
            _ => (*default, *default),
        }
    }
    pub fn bool(&self, id: &str) -> bool {
        self.effect.bool(id)
    }
}

/// Where the side-chain signals come from.
pub(crate) trait Keys {
    /// The block starting at `pos` of a track, after its effects and before its fader.
    fn key(&mut self, track: TrackId, pos: i64) -> Option<Block>;
}

/// Pitch shifter. Neutral settings do not touch the sound, see [`Fx::idle`].
pub(crate) struct Pitch {
    st: Stretch,
    latency: usize,
    /// Fills the latency up to whole blocks.
    pad: std::collections::VecDeque<Frame>,
    rate: u32,
    decay: f32,
    smooth: Smooth,
}
impl Pitch {
    fn new(rate: u32) -> Self {
        let st = Stretch::preset_default(2, rate);
        let own = st.input_latency() + st.output_latency();
        let latency = own.div_ceil(Q) * Q;
        Self {
            st,
            latency,
            pad: vec![[0.0; 2]; latency - own].into(),
            rate,
            decay: block_decay(rate, 0.03),
            smooth: Smooth::default(),
        }
    }
    fn reset(&mut self) {
        self.st.reset();
        self.pad.iter_mut().for_each(|f| *f = [0.0; 2]);
        self.smooth = Smooth::default();
    }
    fn process(&mut self, x: &mut Block, p: &Params) {
        let (_, semi) = self.smooth.next(p.float("semitones"), self.decay);
        // Over 8 kHz partials move by a fixed distance, which sounds less metallic.
        self.st.set_transpose_factor_semitones(semi, Some(8000.0 / self.rate as f32));
        for f in x.iter_mut() {
            self.pad.push_back(*f);
            *f = self.pad.pop_front().unwrap_or_default();
        }
        let input = *x;
        self.st.process(input.as_flattened(), x.as_flattened_mut());
    }
}

/// An effect with its memory.
pub(crate) enum Fx {
    Eq(Box<eq::Eq>),
    Compressor(Box<dynamics::Compressor>),
    Gate(Box<dynamics::Gate>),
    Limiter(Box<dynamics::Limiter>),
    Reverb(Box<space::Reverb>),
    Delay(Box<space::Delay>),
    Pitch(Box<Pitch>),
}
impl Fx {
    fn new(kind: &str, rate: u32) -> Option<Self> {
        Some(match kind {
            "eq" => Fx::Eq(Box::new(eq::Eq::new(rate))),
            "compressor" => Fx::Compressor(Box::new(dynamics::Compressor::new(rate))),
            "gate" => Fx::Gate(Box::new(dynamics::Gate::new(rate))),
            "limiter" => Fx::Limiter(Box::new(dynamics::Limiter::new(rate))),
            "reverb" => Fx::Reverb(Box::new(space::Reverb::new(rate))),
            "delay" => Fx::Delay(Box::new(space::Delay::new(rate))),
            "pitch" => Fx::Pitch(Box::new(Pitch::new(rate))),
            _ => return None,
        })
    }
    fn latency(&self) -> usize {
        match self {
            Fx::Limiter(l) => l.delay(),
            Fx::Pitch(p) => p.latency,
            _ => 0,
        }
    }
    fn reset(&mut self) {
        match self {
            Fx::Eq(e) => e.reset(),
            Fx::Compressor(e) => e.reset(),
            Fx::Gate(e) => e.reset(),
            Fx::Limiter(e) => e.reset(),
            Fx::Reverb(e) => e.reset(),
            Fx::Delay(e) => e.reset(),
            Fx::Pitch(e) => e.reset(),
        }
    }
    /// Remembers sound for a long time.
    fn has_tail(&self) -> bool {
        matches!(self, Fx::Reverb(_) | Fx::Delay(_))
    }
    /// Settings that mean "do nothing".
    fn idle(&self, p: &Params) -> bool {
        matches!(self, Fx::Pitch(_)) && p.float("semitones") == (0.0, 0.0)
    }
    fn process(&mut self, x: &mut Block, key: Option<&Block>, p: &Params) {
        match self {
            Fx::Eq(e) => e.process(x, p),
            Fx::Compressor(e) => e.process(x, key, p),
            Fx::Gate(e) => e.process(x, p),
            Fx::Limiter(e) => e.process(x, p),
            Fx::Reverb(e) => e.process(x, p),
            Fx::Delay(e) => e.process(x, p),
            Fx::Pitch(e) => e.process(x, p),
        }
    }
    fn reduction(&self) -> Option<f32> {
        match self {
            Fx::Compressor(e) => Some(e.shown),
            Fx::Gate(e) => Some(e.shown),
            Fx::Limiter(e) => Some(e.shown),
            _ => None,
        }
    }
}

/// An effect in its place in a chain. It knows how to switch on and off without a click and without changing the timing:
/// effects with latency keep delaying the sound while they are off.
struct Slot {
    id: EffectId,
    fx: Fx,
    def: &'static EffectDef,
    /// Share of the processed sound.
    wet: Smooth,
    /// Frames the effect still needs before it can be heard, after being switched on.
    warm: usize,
    dry: std::collections::VecDeque<Frame>,
}
impl Slot {
    fn new(e: &Effect, rate: u32) -> Option<Self> {
        let fx = Fx::new(&e.kind, rate)?;
        let dry = vec![[0.0; 2]; fx.latency()].into();
        Some(Self { id: e.id, fx, def: e.def()?, wet: Smooth::default(), warm: 0, dry })
    }
    fn reset(&mut self) {
        self.fx.reset();
        self.wet = Smooth::default();
        self.warm = 0;
        self.dry.iter_mut().for_each(|f| *f = [0.0; 2]);
    }
    fn process(&mut self, x: &mut Block, key: Option<&Block>, p: &Params, decay: f32) {
        let on = p.effect.enabled && !self.fx.idle(p);
        if on && self.wet.is_init() && self.wet.value() == 0.0 && self.warm == 0 {
            self.fx.reset();
            self.warm = self.fx.latency() + Q;
        }
        let goal = if on && self.warm <= Q { 1.0 } else { 0.0 };
        self.warm = if on { self.warm.saturating_sub(Q) } else { 0 };
        let (a, b) = self.wet.next((goal, goal), decay);
        let input = *x;
        if on || a > 0.0 {
            self.fx.process(x, key, p);
        }
        let delayed = if self.dry.is_empty() {
            input
        } else {
            self.dry.extend(input);
            let mut d = SILENCE;
            for f in &mut d {
                *f = self.dry.pop_front().unwrap_or_default();
            }
            d
        };
        if (a, b) == (1.0, 1.0) {
            return;
        }
        for (i, f) in x.iter_mut().enumerate() {
            let k = lerp(a, b, i as f32 / Q as f32);
            for c in 0..2 {
                f[c] = delayed[i][c] + (f[c] - delayed[i][c]) * k;
            }
        }
    }
}

/// Seconds of silence after which a chain can be skipped: more than the longest echo.
const SLEEP: f32 = 2.5;

/// Effects in series.
pub(crate) struct Chain {
    slots: Vec<Slot>,
    rate: u32,
    decay: f32,
    silent: usize,
}
impl Chain {
    pub fn new(rate: u32) -> Self {
        Self { slots: vec![], rate, decay: block_decay(rate, 0.005), silent: 0 }
    }
    /// Follow the document: keep the memory of effects that are still there.
    pub fn sync(&mut self, effects: &[Effect]) {
        if self.slots.len() == effects.len()
            && self.slots.iter().zip(effects).all(|(s, e)| s.id == e.id && s.def.id == e.kind)
        {
            return;
        }
        let mut old = std::mem::take(&mut self.slots);
        for e in effects {
            match old.iter().position(|s| s.id == e.id && s.def.id == e.kind) {
                Some(i) => self.slots.push(old.swap_remove(i)),
                None => self.slots.extend(Slot::new(e, self.rate)),
            }
        }
    }
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
    pub fn latency(&self) -> i64 {
        self.slots.iter().map(|s| s.fx.latency() as i64).sum()
    }
    pub fn reset(&mut self) {
        for s in &mut self.slots {
            s.reset();
        }
        self.silent = 0;
    }
    /// Process the block whose first frame is at `pos`. What comes out belongs to `pos - latency()`.
    /// Reverbs and delays hear nothing before `tails_from`.
    pub fn process(
        &mut self,
        x: &mut Block,
        pos: i64,
        tails_from: i64,
        effects: &[Effect],
        time: &dyn Fn(i64) -> (Time, Time),
        keys: &mut dyn Keys,
    ) {
        if self.slots.is_empty() {
            return;
        }
        if x.iter().all(|f| *f == [0.0; 2]) {
            if self.silent as f32 > SLEEP * self.rate as f32 {
                return;
            }
        } else {
            self.silent = 0;
        }
        let mut pos = pos;
        for s in &mut self.slots {
            let Some(effect) = effects.iter().find(|e| e.id == s.id) else { continue };
            let p = Params { effect, def: s.def, t: time(pos) };
            let key = match &s.fx {
                Fx::Compressor(_) => effect.track("sidechain").and_then(|t| keys.key(t, pos)),
                _ => None,
            };
            if s.fx.has_tail() && pos < tails_from {
                for f in x.iter_mut().take((tails_from - pos) as usize) {
                    *f = [0.0; 2];
                }
            }
            s.process(x, key.as_ref(), &p, self.decay);
            pos -= s.fx.latency() as i64;
        }
        if x.iter().all(|f| f[0].abs() < 1e-7 && f[1].abs() < 1e-7) {
            self.silent += Q;
        } else {
            self.silent = 0;
        }
    }
    pub fn report(&self, out: &mut HashMap<EffectId, f32>) {
        for s in &self.slots {
            if let Some(r) = s.fx.reduction() {
                let m = out.entry(s.id).or_insert(0.0);
                *m = m.max(r * s.wet.value());
            }
        }
    }
}

fn params<'a>(effect: &'a Effect, kind: &str, t: Time) -> Option<Params<'a>> {
    let def = effect.def().filter(|d| d.id == kind)?;
    Some(Params { effect, def, t: (t, t) })
}
/// Gain in dB of an `eq` effect at each frequency, for a project at 48 kHz. Flat for any other effect.
pub fn eq_response(effect: &Effect, t: Time, freqs: &[f32]) -> Vec<f32> {
    eq_response_at(effect, t, freqs, 48_000)
}
/// Like [`eq_response`] at another sample rate. Only the last octave changes noticeably.
pub fn eq_response_at(effect: &Effect, t: Time, freqs: &[f32], rate: u32) -> Vec<f32> {
    params(effect, "eq", t).map_or_else(|| vec![0.0; freqs.len()], |p| eq::response(&p, freqs, rate.max(1)))
}
/// Output level in dB of a `compressor` effect for each input level in dB, make-up gain included.
pub fn compressor_curve(effect: &Effect, t: Time, input_db: &[f32]) -> Vec<f32> {
    let Some(p) = params(effect, "compressor", t) else { return input_db.to_vec() };
    let f = |id| p.float(id).0;
    let (thr, ratio, knee, makeup) = (f("threshold"), f("ratio"), f("knee"), f("makeup"));
    input_db.iter().map(|x| x - dynamics::reduction(*x, thr, ratio, knee) + makeup).collect()
}
