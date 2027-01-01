//! The mixing desk: clips, tracks, buses and master.
//!
//! Every stage is a [`Node`] that writes its sound on a tape addressed by absolute position. Stages ask each other for the
//! positions they need, and whoever is asked works until it has them. Stages with look-ahead simply ask for later
//! positions, so everything stays aligned to the sample: tracks with different latencies, sends, side-chains and the
//! final output, which is never late with respect to the picture.
use crate::{Meter, MeterSnapshot, dsp::*, fx::*, voice::*};
use ve_core::*;

/// Longest jump of a stage that is caught up by working through it. Longer ones start the stage again.
const MAX_GAP: i64 = 16384;
/// Frames of the fade after a jump.
const FADE: usize = 192;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum NodeId {
    Track(TrackId),
    Bus(BusId),
    Master,
}

/// One strip of the desk.
struct Node {
    id: NodeId,
    /// After effects, before the fader: what side-chains hear.
    pre: Tape,
    /// After fader, pan and mute.
    post: Tape,
    /// Not there while the strip itself is working, which is how loops of side-chains are noticed.
    body: Option<Box<Body>>,
}
struct Body {
    voices: Vec<Voice>,
    chain: Chain,
    /// Next block the chain will take.
    next: i64,
    fader: Smooth,
    pan: Smooth,
    /// Level of each strip that feeds this one.
    inputs: Vec<(NodeId, Smooth)>,
    /// Counts blocks, to know which voices are in use.
    clock: i64,
}

/// Mixes a sequence of a project into interleaved stereo.
///
/// Behaviour worth knowing:
/// - 0 dB and centred pan leave samples untouched. Pan is an equal power balance with 0 dB in the centre and +3 dB at the
///   sides. -96 dB or less is silence.
/// - Mute wins over solo. With any solo active only soloed tracks are heard, plus whatever goes through a soloed bus.
///   Soloed tracks are still heard through their sends.
/// - A muted or not soloed track still drives side-chains (its key signal is taken before the fader). This allows
///   ducking with a guide track that is not heard.
/// - If two side-chains depend on each other, one of them hears its key late by a block or a few. Nothing else changes.
/// - The position given to [`Mixer::mix`] is the one of the sound obtained. Look-ahead is taken from the sources in advance.
/// - Effects of a clip end with the clip. Tails of reverbs and delays that must go on belong in the track.
pub struct Mixer {
    rate: u32,
    decay: f32,
    nodes: Vec<Node>,
    seq: Option<SequenceId>,
    /// Sequences this mixer is inside of.
    path: Vec<SequenceId>,
    /// Jumps are cut without a fade. Used when somebody else takes care of the joints.
    pub(crate) hard: bool,
    /// Nobody will ask for the meters.
    quiet: bool,
    repeat: Option<(i64, i64)>,
    /// First position of the current run, previous settling included.
    origin: i64,
    /// Next frame to deliver. `None` after a reset.
    next: Option<i64>,
    /// Block being delivered and its position.
    block: Block,
    at: i64,
    last: Frame,
    /// Frame held when a jump happened and how many frames ago.
    fade: Option<(Frame, usize)>,
    latency: usize,
    starved: u64,
    meters: MeterSnapshot,
    levels: Vec<Level>,
}

#[derive(Clone, Copy, Default)]
struct Level {
    peak: [f32; 2],
    sum: [f64; 2],
    n: u32,
}
impl Level {
    fn add(&mut self, b: &[Frame]) {
        for f in b {
            for c in 0..2 {
                self.peak[c] = self.peak[c].max(f[c].abs());
                self.sum[c] += (f[c] * f[c]) as f64;
            }
        }
        self.n += b.len() as u32;
    }
    fn meter(&self) -> Meter {
        Meter { peak: self.peak, rms: self.sum.map(|s| (s / self.n.max(1) as f64).sqrt() as f32) }
    }
}

/// Everything a strip can reach while it works.
struct Env<'a> {
    m: &'a mut Mixer,
    project: &'a Project,
    seq: &'a Sequence,
    src: &'a mut dyn AudioSource,
    /// Tape position minus timeline position, while a clip is rendered.
    shift: i64,
    /// Strip being computed.
    working: NodeId,
}

impl Keys for Env<'_> {
    fn key(&mut self, track: TrackId, pos: i64) -> Option<Block> {
        // Its own sound is what a compressor hears without a side-chain.
        if self.working == NodeId::Track(track) {
            return None;
        }
        let pos = pos + self.shift;
        let i = self.m.nodes.iter().position(|n| n.id == NodeId::Track(track))?;
        let shift = std::mem::take(&mut self.shift);
        self.ensure(i, pos);
        self.shift = shift;
        let end = self.m.nodes[i].pre.end();
        Some(self.m.nodes[i].pre.read(pos.min(end - QI)))
    }
}
impl Host for Env<'_> {
    fn read_media(&mut self, media: MediaId, start: i64, out: &mut [Frame]) {
        let out = out.as_flattened_mut();
        if !self.src.read(media, start, self.m.rate, out) {
            self.m.starved += 1;
            out.fill(0.0);
        }
        for v in out {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
    }
    fn read_sequence(&mut self, mixer: &mut Mixer, seq: SequenceId, start: i64, out: &mut [Frame]) {
        mixer.mix(self.project, seq, start, out.as_flattened_mut(), &mut *self.src);
        self.m.starved += std::mem::take(&mut mixer.starved);
    }
}

impl Env<'_> {
    /// Make strip `i` work until it has the block at `pos`. A strip that is already working is left alone.
    fn ensure(&mut self, i: usize, pos: i64) {
        let node = &mut self.m.nodes[i];
        let Some(body) = node.body.as_mut() else { return };
        if pos - node.pre.end() > MAX_GAP {
            let start = pos - if body.chain.is_empty() { 0 } else { PREROLL };
            node.restart(start);
        }
        while self.m.nodes[i].pre.end() < pos + QI {
            let Some(mut body) = self.m.nodes[i].body.take() else { return };
            let before = std::mem::replace(&mut self.working, self.m.nodes[i].id);
            let x = self.step(i, &mut body);
            self.working = before;
            self.m.nodes[i].post.push(&x);
            self.m.nodes[i].body = Some(body);
        }
    }

    /// Times of both ends of the block at a tape position.
    fn time(rate: u32, repeat: Option<(i64, i64)>, pos: i64) -> (Time, Time) {
        let p = unroll(repeat, pos);
        (Time::from_samples(p, rate), Time::from_samples(p + QI, rate))
    }

    /// Produce one more block of a strip.
    fn step(&mut self, i: usize, body: &mut Body) -> Block {
        let (id, out) = (self.m.nodes[i].id, self.m.nodes[i].pre.end());
        let (rate, repeat, decay, seq) = (self.m.rate, self.m.repeat, self.m.decay, self.seq);
        let strip = match id {
            NodeId::Track(t) => seq.audio.iter().find(|x| x.id == t).map(|t| &t.mix),
            NodeId::Bus(b) => seq.bus(b).map(|b| &b.mix),
            NodeId::Master => None,
        };
        let (effects, volume, pan) = strip.map_or((&seq.master.effects, &seq.master.volume_db, None), |m| {
            (&m.effects, &m.volume_db, Some(&m.pan))
        });
        let time = |p: i64| Self::time(rate, repeat, p);
        let need = out + body.chain.latency();
        // After losing latency the same sound goes in again; after gaining it, the loop below catches up.
        body.next = body.next.min(need);
        let mut x = loop {
            let pos = body.next;
            let mut x = match id {
                NodeId::Track(t) => self.clips(t, body, pos),
                _ => self.inputs(id, body, pos),
            };
            body.chain.process(&mut x, pos, i64::MIN, effects, &time, self);
            body.next += QI;
            if pos >= need {
                break x;
            }
        };
        self.m.nodes[i].pre.push(&x);
        let (t0, t1) = time(out);
        let level = |t: Time| db_to_gain(volume.at(t));
        let v = body.fader.next((level(t0), level(t1)), decay);
        let p = pan.map_or((0.0, 0.0), |p| body.pan.next((p.at(t0), p.at(t1)), decay));
        apply_gain(&mut x, pan_gains(p.0).map(|g| g * v.0), pan_gains(p.1).map(|g| g * v.1));
        x
    }

    /// Sum of the clips of a track.
    fn clips(&mut self, track: TrackId, body: &mut Body, pos: i64) -> Block {
        let mut out = SILENCE;
        let Some(track) = self.seq.audio.iter().find(|t| t.id == track) else { return out };
        let rate = self.m.rate;
        body.clock += 1;
        let mut i = 0;
        while i < Q {
            // A block can straddle the end of the loop.
            let s = unroll(self.m.repeat, pos + i as i64);
            let mut n = Q - i;
            if let Some((_, b)) = self.m.repeat
                && s < b
            {
                n = n.min((b - s) as usize);
            }
            let (a, b) = (s, s + n as i64);
            self.shift = pos + i as i64 - s;
            let (ta, tb) = (Time::from_samples(a, rate), Time::from_samples(b, rate));
            // The clip before the current one may still be sounding in a crossfade.
            let first = track.clips.partition_point(|c| c.start <= ta).saturating_sub(2);
            for (k, c) in track.clips.iter().enumerate().skip(first).take_while(|(_, c)| c.start < tb) {
                let Some(env) = Envelope::new(&track.clips, k, rate).filter(|e| e.from < b && e.to > a)
                else {
                    continue;
                };
                let j = match body.voices.iter().position(|v| v.clip == c.id) {
                    Some(j) => {
                        if !body.voices[j].matches(c) {
                            let Some(v) = Voice::new(c, rate, self.m) else { continue };
                            body.voices[j] = v;
                        }
                        j
                    }
                    None => {
                        let Some(v) = Voice::new(c, rate, self.m) else { continue };
                        body.voices.push(v);
                        body.voices.len() - 1
                    }
                };
                let voice = &mut body.voices[j];
                voice.used = body.clock;
                let (mut p, end) = (a.max(env.from), b.min(env.to));
                while p < end {
                    let g = p.div_euclid(QI) * QI;
                    let block = voice.block(c, &env, g, self);
                    let stop = end.min(g + QI);
                    for q in p..stop {
                        let (o, f) = (&mut out[i + (q - a) as usize], block[(q - g) as usize]);
                        o[0] += f[0];
                        o[1] += f[1];
                    }
                    p = stop;
                }
            }
            self.shift = 0;
            i += n;
        }
        body.voices.retain(|v| body.clock - v.used < 2);
        out
    }

    /// Sum of the strips that feed a bus or the master.
    fn inputs(&mut self, id: NodeId, body: &mut Body, pos: i64) -> Block {
        let mut out = SILENCE;
        let (t0, t1) = Self::time(self.m.rate, self.m.repeat, pos);
        let decay = self.m.decay;
        let solo = self.seq.audio.iter().any(|t| t.solo) || self.seq.buses.iter().any(|b| b.solo);
        let starting = body.inputs.is_empty();
        let sources = self.seq.audio.iter().map(|t| NodeId::Track(t.id)).chain(
            (id == NodeId::Master)
                .then(|| self.seq.buses.iter().map(|b| NodeId::Bus(b.id)))
                .into_iter()
                .flatten(),
        );
        for (i, from) in sources.enumerate() {
            let want = match from {
                NodeId::Track(t) => self
                    .seq
                    .audio
                    .iter()
                    .find(|x| x.id == t)
                    .map_or((0.0, 0.0), |t| edge(self.seq, t, id, solo, (t0, t1))),
                NodeId::Bus(b) if self.seq.bus(b).is_some_and(|b| b.muted) => (0.0, 0.0),
                _ => (1.0, 1.0),
            };
            let j = body.inputs.iter().position(|x| x.0 == from).unwrap_or_else(|| {
                body.inputs.push((from, if starting { Smooth::default() } else { Smooth::at(0.0) }));
                body.inputs.len() - 1
            });
            let (a, b) = body.inputs[j].1.next(want, decay);
            // Strips nobody listens to do not work at all.
            if (a, b) == (0.0, 0.0) {
                continue;
            }
            self.ensure(i, pos);
            let mut x = self.m.nodes[i].post.read(pos);
            apply_gain(&mut x, [a; 2], [b; 2]);
            for (o, f) in out.iter_mut().zip(x) {
                o[0] += f[0];
                o[1] += f[1];
            }
        }
        let count = self.seq.audio.len() + if id == NodeId::Master { self.seq.buses.len() } else { 0 };
        if body.inputs.len() > count {
            body.inputs.retain(|x| match x.0 {
                NodeId::Track(t) => self.seq.audio.iter().any(|y| y.id == t),
                NodeId::Bus(b) => self.seq.bus(b).is_some(),
                NodeId::Master => false,
            });
        }
        out
    }
}

/// Level with which a track enters a bus or the master at two instants.
fn edge(seq: &Sequence, t: &Track, to: NodeId, solo: bool, (t0, t1): (Time, Time)) -> (f32, f32) {
    let output = t.mix.output.filter(|b| seq.bus(*b).is_some());
    let (direct, bus) = match to {
        NodeId::Bus(b) => (output == Some(b), seq.bus(b)),
        _ => (output.is_none(), None),
    };
    if t.muted || solo && !t.solo && !bus.is_some_and(|b| b.solo) {
        return (0.0, 0.0);
    }
    let mut g = if direct { (1.0, 1.0) } else { (0.0, 0.0) };
    if let Some(b) = bus {
        for s in t.mix.sends.iter().filter(|s| s.bus == b.id) {
            g.0 += db_to_gain(s.level_db.at(t0));
            g.1 += db_to_gain(s.level_db.at(t1));
        }
    }
    g
}

/// Tape position to timeline position when a range repeats.
fn unroll(repeat: Option<(i64, i64)>, p: i64) -> i64 {
    match repeat {
        Some((a, b)) if p >= b => a + (p - b) % (b - a),
        _ => p,
    }
}

impl Node {
    fn new(id: NodeId, rate: u32, origin: i64) -> Self {
        let body = Body {
            voices: vec![],
            chain: Chain::new(rate),
            next: origin,
            fader: Smooth::default(),
            pan: Smooth::default(),
            inputs: vec![],
            clock: 0,
        };
        let mut n = Self { id, pre: Tape::default(), post: Tape::default(), body: Some(Box::new(body)) };
        n.restart(origin);
        n
    }
    /// Forget the past and go on from `at`.
    fn restart(&mut self, at: i64) {
        self.pre.restart(at);
        self.post.restart(at);
        if let Some(b) = &mut self.body {
            b.voices.clear();
            b.chain.reset();
            b.next = at;
            b.fader = Smooth::default();
            b.pan = Smooth::default();
            b.inputs.clear();
        }
    }
}

impl Mixer {
    /// `rate`: samples per second of everything that comes out, whatever the rate of the sequence is.
    pub fn new(rate: u32) -> Self {
        let rate = rate.clamp(8_000, 768_000);
        Self {
            rate,
            decay: block_decay(rate, 0.012),
            nodes: vec![],
            seq: None,
            path: vec![],
            hard: false,
            quiet: false,
            repeat: None,
            origin: 0,
            next: None,
            block: SILENCE,
            at: 0,
            last: [0.0; 2],
            fade: None,
            latency: 0,
            starved: 0,
            meters: MeterSnapshot::default(),
            levels: vec![],
        }
    }
    /// For a sequence used as a clip of the one being mixed.
    pub(crate) fn nested(&self) -> Self {
        let mut m = Self::new(self.rate);
        m.path = self.path.iter().copied().chain(self.seq).collect();
        m.hard = true;
        m.quiet = true;
        m
    }
    /// Samples per second this mixer works at.
    pub fn rate(&self) -> u32 {
        self.rate
    }
    /// Forget everything. The next [`Mixer::mix`] starts clean, without a fade.
    pub fn reset(&mut self) {
        self.next = None;
        self.fade = None;
        self.last = [0.0; 2];
    }
    /// Levels of the last call to [`Mixer::mix`], without any ballistics.
    pub fn meters(&self) -> &MeterSnapshot {
        &self.meters
    }
    /// Samples of look-ahead of the slowest path, as of the last call to [`Mixer::mix`]. They are already compensated: this
    /// only tells how far in advance sources are read.
    pub fn latency(&self) -> usize {
        self.latency
    }
    /// Times a source had no data and silence was used instead, since the beginning.
    pub fn starved(&self) -> u64 {
        self.starved
    }
    /// Repeat `[from, to)` without gaps. Positions given to [`Mixer::mix`] keep growing: `to + n` sounds like `from + n`, with
    /// tails of effects going over the joint.
    pub fn set_loop(&mut self, range: Option<(i64, i64)>) {
        let range = range.filter(|(a, b)| b > a);
        if range != self.repeat {
            self.repeat = range;
            self.next = None;
        }
    }

    /// Write the sound that starts at sample `start` of the sequence, in interleaved stereo.
    ///
    /// Calls must be consecutive. Any other position is a jump: the state starts again and the sound comes in with a 4 ms
    /// fade, which [`Mixer::reset`] avoids.
    pub fn mix(
        &mut self,
        project: &Project,
        seq: SequenceId,
        start: i64,
        out: &mut [f32],
        src: &mut dyn AudioSource,
    ) {
        let Some(s) = project.sequence(seq).filter(|s| !self.path.contains(&s.id)) else {
            out.fill(0.0);
            self.meters = MeterSnapshot::default();
            return;
        };
        let (frames, odd) = out.as_chunks_mut::<2>();
        odd.fill(0.0);
        let jump = self.next != Some(start) || self.seq != Some(seq);
        if jump {
            if self.next.is_some() && !self.hard {
                self.fade = Some((self.last, 0));
            }
            self.seq = Some(seq);
            self.next = Some(start);
            let grid = start.div_euclid(QI) * QI;
            // Without effects there is nothing to settle.
            let effects = s
                .audio
                .iter()
                .map(|t| &t.mix)
                .chain(s.buses.iter().map(|b| &b.mix))
                .any(|m| !m.effects.is_empty())
                || !s.master.effects.is_empty();
            self.origin = grid - if effects { PREROLL } else { 0 };
            self.at = grid - QI;
            for n in &mut self.nodes {
                n.restart(self.origin);
            }
        }
        self.sync(s, jump);
        self.levels.clear();
        self.levels.resize(self.nodes.len(), Level::default());
        let mut pos = start;
        for f in frames.iter_mut() {
            if pos >= self.at + QI {
                self.render(project, s, src);
            }
            *f = self.block[(pos - self.at) as usize];
            pos += 1;
            if let Some((held, n)) = &mut self.fade {
                let k = (*n as f32 + 1.0) / FADE as f32;
                for c in 0..2 {
                    f[c] = lerp(held[c], f[c], k);
                }
                *n += 1;
                if *n >= FADE {
                    self.fade = None;
                }
            }
            self.last = *f;
        }
        self.next = Some(pos);
        if !self.quiet {
            self.measure(s);
        }
    }

    /// Follow changes of tracks, buses and effects, keeping the memory of what is still there.
    fn sync(&mut self, s: &Sequence, jump: bool) {
        let ids = || {
            s.audio
                .iter()
                .map(|t| NodeId::Track(t.id))
                .chain(s.buses.iter().map(|b| NodeId::Bus(b.id)))
                .chain([NodeId::Master])
        };
        if !self.nodes.iter().map(|n| n.id).eq(ids()) {
            let mut old = std::mem::take(&mut self.nodes);
            for id in ids() {
                self.nodes.push(match old.iter().position(|n| n.id == id) {
                    Some(i) => old.swap_remove(i),
                    None => Node::new(id, self.rate, if jump { self.origin } else { self.at + QI }),
                });
            }
        }
        let chains = s
            .audio
            .iter()
            .map(|t| &t.mix.effects)
            .chain(s.buses.iter().map(|b| &b.mix.effects))
            .chain([&s.master.effects]);
        for (n, e) in self.nodes.iter_mut().zip(chains) {
            if let Some(b) = &mut n.body {
                b.chain.sync(e);
            }
        }
        let lat = |n: &Node| n.body.as_ref().map_or(0, |b| b.chain.latency()) as usize;
        let (tracks, rest) = self.nodes.split_at(s.audio.len());
        let bus = |id: BusId| rest.iter().find(|n| n.id == NodeId::Bus(id)).map_or(0, lat);
        let worst = tracks
            .iter()
            .zip(&s.audio)
            .map(|(n, t)| {
                lat(n)
                    + t.mix
                        .output
                        .iter()
                        .copied()
                        .chain(t.mix.sends.iter().map(|s| s.bus))
                        .map(bus)
                        .max()
                        .unwrap_or(0)
            })
            .max()
            .unwrap_or(0);
        let total = worst + rest.last().map_or(0, lat);
        // Adding or removing look-ahead while playing moves what each stage has in its hands.
        if !jump && !self.hard && total != self.latency {
            self.fade = Some((self.last, 0));
        }
        self.latency = total;
    }

    /// Compute the next block of the output.
    fn render(&mut self, project: &Project, seq: &Sequence, src: &mut dyn AudioSource) {
        self.at += QI;
        let (at, master) = (self.at, self.nodes.len() - 1);
        Env { m: self, project, seq, src, shift: 0, working: NodeId::Master }.ensure(master, at);
        self.block = self.nodes[master].post.read(at);
        let quiet = self.quiet;
        for (n, l) in self.nodes.iter_mut().zip(&mut self.levels) {
            if !quiet {
                l.add(&n.post.read(at));
            }
            n.pre.trim(at);
            n.post.trim(at);
        }
    }

    fn measure(&mut self, s: &Sequence) {
        let solo = s.audio.iter().any(|t| t.solo) || s.buses.iter().any(|b| b.solo);
        let t0 = (Time::ZERO, Time::ZERO);
        let heard = |t: &Track| {
            !t.muted && !solo
                || edge(s, t, NodeId::Master, solo, t0).0 > 0.0
                || s.buses.iter().any(|b| edge(s, t, NodeId::Bus(b.id), solo, t0).0 > 0.0)
        };
        let MeterSnapshot { tracks, buses, master, reduction } = &mut self.meters;
        tracks.clear();
        buses.clear();
        reduction.clear();
        for (n, l) in self.nodes.iter().zip(&self.levels) {
            match n.id {
                NodeId::Track(id) => {
                    tracks.insert(
                        id,
                        if s.audio.iter().any(|t| t.id == id && heard(t)) {
                            l.meter()
                        } else {
                            Meter::default()
                        },
                    );
                }
                NodeId::Bus(id) => {
                    buses.insert(
                        id,
                        if s.bus(id).is_some_and(|b| !b.muted) { l.meter() } else { Meter::default() },
                    );
                }
                NodeId::Master => *master = l.meter(),
            }
            if let Some(b) = &n.body {
                b.chain.report(reduction);
                for v in &b.voices {
                    v.chain.report(reduction);
                }
            }
        }
    }
}
