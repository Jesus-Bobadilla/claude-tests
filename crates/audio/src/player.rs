//! Real time playback.
//!
//! Three parties take part: the interface, which only changes [`Control`]; a worker thread, which mixes ahead of time into
//! a queue; and the callback of the sound card ([`Feeder`]), which only copies from the queue and writes down when each
//! sample will be heard. The callback never locks, allocates or reads files.
//!
//! Frames are numbered from the start of the program. The position is worked out backwards: which frame is being heard
//! now, and which instant of the sequence that frame came from. Gaps in the queue delay the frames after them, so picture
//! and sound can not drift apart.
use crate::{Meter, MeterSnapshot, Mixer, device, dsp::*};
use parking_lot::{Condvar, Mutex};
use rtrb::{Consumer, Producer, RingBuffer};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use ve_core::*;

const TICKS: f64 = time::TICKS_PER_SECOND as f64;
/// Seconds mixed in advance.
const AHEAD: f64 = 0.085;
/// Size of the queue in seconds. Larger than what is used, so that after a seek the new sound fits behind the old one.
const QUEUE: f64 = 0.3;
/// Seconds the internal clock plays in advance, like the buffer of a sound card.
const CLOCK_AHEAD: f64 = 0.01;
/// How long the first samples may be waited for after a seek.
const PATIENCE: f64 = 0.3;
/// Seconds without playing after which the device is released.
const IDLE: f64 = 3.0;
const MS: u64 = 1_000_000;

/// What the callback and the other threads share. Only atomics.
pub(crate) struct Shared {
    /// Samples per second of the current output.
    rate: AtomicU32,
    /// Frames taken out of the queue, skipped ones included.
    taken: AtomicU64,
    /// Frames before this one must not be heard any more.
    flush: AtomicU64,
    underruns: AtomicU64,
    /// Running out of frames now would be a fault.
    expecting: AtomicBool,
    /// The device has failed.
    pub lost: AtomicBool,
    /// Time of the last callback.
    alive: AtomicU64,
    /// Odd while the two values below change.
    version: AtomicU64,
    /// Time in ns at which frame 0 would have been heard, as the bits of an `f64`.
    zero: AtomicU64,
    /// Frames handed to the device.
    given: AtomicU64,
    /// Frames before `edge` follow `old` instead of `zero`: they were handed over before the last gap.
    edge: AtomicU64,
    old: AtomicU64,
}
impl Shared {
    fn new() -> Self {
        let n = || AtomicU64::new(0);
        Self {
            rate: AtomicU32::new(48_000),
            taken: n(),
            flush: n(),
            underruns: n(),
            expecting: false.into(),
            lost: false.into(),
            alive: n(),
            version: n(),
            zero: n(),
            given: n(),
            edge: n(),
            old: n(),
        }
    }
    fn ns_per_frame(&self) -> f64 {
        1e9 / self.rate.load(SeqCst) as f64
    }
    /// Number, with fraction, of the frame being heard.
    fn heard(&self, now: u64) -> f64 {
        loop {
            let v = self.version.load(SeqCst);
            let time = |a: &AtomicU64| (now as f64 - f64::from_bits(a.load(SeqCst))) / self.ns_per_frame();
            let (new, old) = (time(&self.zero), time(&self.old));
            let (given, edge) = (self.given.load(SeqCst) as f64, self.edge.load(SeqCst) as f64);
            if v.is_multiple_of(2) && v == self.version.load(SeqCst) {
                return if new < edge { old.min(edge) } else { new }.clamp(0.0, given);
            }
            std::hint::spin_loop();
        }
    }
}

/// The part that runs inside the callback.
pub(crate) struct Feeder {
    queue: Consumer<Frame>,
    shared: Arc<Shared>,
    taken: u64,
    zero: f64,
    edge: u64,
    old: f64,
    ns: f64,
    /// Fade in and out around gaps and jumps.
    gain: f32,
    step: f32,
    last: Frame,
    running: bool,
    started: bool,
}
impl Feeder {
    fn new(queue: Consumer<Frame>, shared: Arc<Shared>, taken: u64, rate: u32) -> Self {
        Self {
            queue,
            shared,
            taken,
            zero: 0.0,
            edge: taken,
            old: 0.0,
            ns: 1e9 / rate as f64,
            gain: 0.0,
            step: 1.0 / (0.004 * rate as f32),
            last: [0.0; 2],
            running: false,
            started: false,
        }
    }
    /// Frames from `edge` on will be heard later than expected. Those before keep their time.
    fn mark_gap(&mut self, edge: u64) {
        if edge != self.edge {
            self.edge = edge;
            self.old = self.zero;
        }
    }
    /// Produce `n` frames. The first one will be heard at `at` (ns).
    pub fn fill(&mut self, now: u64, at: f64, n: usize, mut put: impl FnMut(usize, Frame)) {
        // Times given by devices jitter. Follow them slowly, and jump only when they are really somewhere else.
        let zero = at - self.taken as f64 * self.ns;
        let off = zero - self.zero;
        if !self.started || off.abs() > 30e6 {
            self.zero = zero;
            self.started = true;
        } else {
            self.zero += off * 0.05;
        }
        let flush = self.shared.flush.load(SeqCst);
        let mut i = 0;
        while i < n {
            let leaving = self.taken < flush;
            if leaving && self.gain <= 0.0 {
                let skip = ((flush - self.taken) as usize).min(self.queue.slots());
                if let Ok(c) = self.queue.read_chunk(skip) {
                    c.commit_all();
                }
                // What is not in the queue can not come any more.
                self.mark_gap(flush);
                self.zero -= (flush - self.taken) as f64 * self.ns;
                self.taken = flush;
                continue;
            }
            let mut run = (n - i).min(self.queue.slots());
            if leaving {
                run = run.min((flush - self.taken) as usize);
            }
            let Ok(chunk) = self.queue.read_chunk(run) else { break };
            if run == 0 {
                if leaving {
                    self.gain = 0.0;
                    continue;
                }
                // Nothing to play: let the last value die away.
                if self.running && self.shared.expecting.load(SeqCst) {
                    self.shared.underruns.fetch_add(1, SeqCst);
                }
                self.running = false;
                self.gain = 0.0;
                for j in i..n {
                    self.last = self.last.map(|v| flush_small(v * 0.97));
                    put(j, self.last);
                }
                self.mark_gap(self.taken);
                self.zero += (n - i) as f64 * self.ns;
                break;
            }
            self.running = true;
            let (a, b) = chunk.as_slices();
            let mut used = 0;
            for f in a.iter().chain(b) {
                self.gain =
                    if leaving { self.gain - self.step } else { self.gain + self.step }.clamp(0.0, 1.0);
                self.last = [f[0] * self.gain, f[1] * self.gain];
                put(i + used, self.last);
                used += 1;
                if leaving && self.gain <= 0.0 {
                    break;
                }
            }
            chunk.commit(used);
            self.taken += used as u64;
            i += used;
            if leaving && self.taken == flush {
                self.gain = 0.0;
            }
        }
        let s = &self.shared;
        s.taken.store(self.taken, SeqCst);
        s.version.fetch_add(1, SeqCst);
        s.zero.store(self.zero.to_bits(), SeqCst);
        s.given.store(self.taken, SeqCst);
        s.edge.store(self.edge, SeqCst);
        s.old.store(self.old.to_bits(), SeqCst);
        s.version.fetch_add(1, SeqCst);
        s.alive.store(now, SeqCst);
    }
}
fn flush_small(v: f32) -> f32 {
    if v.abs() < 1e-7 { 0.0 } else { v }
}

/// Where a run of frames came from.
struct Segment {
    frame: u64,
    len: u64,
    /// Ticks at the first frame, before wrapping around the loop.
    at: f64,
    /// Ticks per frame.
    step: f64,
    repeat: Option<(Time, Time)>,
}
impl Segment {
    fn time(&self, frame: f64) -> Time {
        let t = self.at + self.step * (frame - self.frame as f64).clamp(0.0, self.len as f64);
        match self.repeat {
            Some((a, b)) if self.step > 0.0 && t >= b.0 as f64 => {
                Time(a.0 + ((t - b.0 as f64) % (b - a).0 as f64) as i64)
            }
            _ => Time(t.max(0.0) as i64),
        }
    }
}

/// What the interface wants and what the worker answers.
struct Control {
    project: Option<Arc<Project>>,
    playing: bool,
    rate: f64,
    repeat: Option<(Time, Time)>,
    /// Position while nothing is being heard yet, or while paused.
    from: Time,
    /// Grows with every order that makes the queued sound useless.
    epoch: u64,
    segments: VecDeque<Segment>,
    /// Levels and the frame at which they are over.
    meters: VecDeque<(u64, MeterSnapshot)>,
    shown: MeterSnapshot,
    /// Last frame reported, so that the position never goes back.
    heard: f64,
    /// Number of the frame after the last one and where it stops.
    end: Option<(u64, Time)>,
    info: String,
    retry: bool,
    quit: bool,
}
impl Control {
    fn order(&mut self, from: Time, playing: bool) {
        self.from = from.max(Time::ZERO);
        self.playing = playing;
        self.epoch += 1;
        self.segments.clear();
        self.meters.clear();
        self.shown = MeterSnapshot::default();
        self.end = None;
    }
    /// Position at `now`. Also notices the end of the sequence.
    fn position(&mut self, sh: &Shared, now: u64) -> Time {
        if !self.playing {
            return self.from;
        }
        self.heard = sh.heard(now).max(self.heard);
        if let Some((frame, t)) = self.end
            && self.heard >= frame as f64
        {
            self.order(t, false);
            return self.from;
        }
        while self.segments.len() > 1 && self.heard >= self.segments[1].frame as f64 {
            self.segments.pop_front();
        }
        match self.segments.front() {
            Some(s) if self.heard >= s.frame as f64 => s.time(self.heard),
            _ => self.from,
        }
    }
}

struct Link {
    control: Mutex<Control>,
    wake: Condvar,
    shared: Arc<Shared>,
    base: Instant,
}
impl Link {
    fn now(&self) -> u64 {
        self.base.elapsed().as_nanos() as u64
    }
}

/// Plays the active sequence of a project. All methods return at once and may be called from the interface.
///
/// Without a sound device everything works the same with an internal clock: position, meters, loops and the end of the
/// sequence. The device is tried again on the next [`Player::play`].
pub struct Player {
    link: Arc<Link>,
    thread: Option<JoinHandle<()>>,
}

impl Player {
    /// Opens the default output device and starts the mixing thread, which owns `source`.
    pub fn new(source: Box<dyn AudioSource>) -> Self {
        let link = link();
        let l = link.clone();
        let thread = std::thread::Builder::new().name("mixer".into()).spawn(move || {
            let mut w = Worker::new(l, source);
            w.open(true);
            w.run();
        });
        if let Err(e) = &thread {
            log::error!("cannot start the mixing thread: {e}");
        }
        Self { link, thread: thread.ok() }
    }
    fn control<R>(&self, f: impl FnOnce(&mut Control, Time) -> R) -> R {
        let mut c = self.link.control.lock();
        let pos = c.position(&self.link.shared, self.link.now());
        let r = f(&mut c, pos);
        drop(c);
        self.link.wake.notify_all();
        r
    }
    /// Use this document from now on. Changes are heard after what is already queued, in less than 0.1 s.
    pub fn set_project(&self, project: Arc<Project>) {
        self.control(|c, _| c.project = Some(project));
    }
    /// Start at `from`. Going forward from the end stops immediately.
    pub fn play(&self, from: Time) {
        self.control(|c, _| {
            c.order(from, true);
            c.retry = true;
        });
    }
    /// Stop where the sound is now.
    pub fn pause(&self) {
        self.control(|c, pos| {
            if c.playing {
                c.order(pos, false)
            }
        });
    }
    /// Jump, playing or not.
    pub fn seek(&self, t: Time) {
        self.control(|c, _| {
            let p = c.playing;
            c.order(t, p)
        });
    }
    /// Speed, -8..=8. Between half and double speed, in both directions, it sounds like a tape; otherwise it is silent.
    pub fn set_rate(&self, rate: f64) {
        let rate = if rate.is_finite() { rate.clamp(-8.0, 8.0) } else { 1.0 };
        self.control(|c, pos| {
            if rate != c.rate {
                let p = c.playing;
                c.order(pos, p);
                c.rate = rate;
            }
        });
    }
    /// Repeat a range. Playing from after its end ignores it.
    pub fn set_loop(&self, range: Option<(Time, Time)>) {
        let range = range.filter(|(a, b)| b.0 - a.0 > time::TICKS_PER_SECOND / 1000 && a.0 >= 0);
        self.control(|c, pos| {
            if range != c.repeat {
                let p = c.playing;
                c.order(pos, p);
                c.repeat = range;
            }
        });
    }
    /// Instant of the sequence being heard right now. Moves smoothly and never goes back by itself. After [`Player::play`] or
    /// [`Player::seek`] it is the requested one until its sound comes out.
    pub fn position(&self) -> Time {
        self.link.control.lock().position(&self.link.shared, self.link.now())
    }
    /// False after a pause or once the end of the sequence has been heard.
    pub fn is_playing(&self) -> bool {
        let mut c = self.link.control.lock();
        c.position(&self.link.shared, self.link.now());
        c.playing
    }
    /// Levels of what is being heard: the highest since the previous call. Zero while paused.
    pub fn meters(&self) -> MeterSnapshot {
        let mut c = self.link.control.lock();
        c.position(&self.link.shared, self.link.now());
        meters(&mut c)
    }
    /// Name, rate and channels of the output, in Spanish.
    pub fn output_info(&self) -> String {
        self.link.control.lock().info.clone()
    }
    /// Times the sound has been interrupted because mixing was not fast enough.
    pub fn underruns(&self) -> u64 {
        self.link.shared.underruns.load(SeqCst)
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.link.control.lock().quit = true;
        self.link.wake.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn link() -> Arc<Link> {
    let control = Control {
        project: None,
        playing: false,
        rate: 1.0,
        repeat: None,
        from: Time::ZERO,
        epoch: 0,
        segments: VecDeque::new(),
        meters: VecDeque::new(),
        shown: MeterSnapshot::default(),
        heard: 0.0,
        end: None,
        info: "Abriendo la salida de audio…".into(),
        retry: false,
        quit: false,
    };
    Arc::new(Link {
        control: Mutex::new(control),
        wake: Condvar::new(),
        shared: Arc::new(Shared::new()),
        base: Instant::now(),
    })
}

fn meters(c: &mut Control) -> MeterSnapshot {
    if !c.playing {
        return MeterSnapshot::default();
    }
    let mut fresh: Option<MeterSnapshot> = None;
    while c.meters.front().is_some_and(|m| m.0 as f64 <= c.heard) {
        let Some((_, m)) = c.meters.pop_front() else { break };
        fresh = Some(match fresh {
            None => m,
            Some(mut a) => {
                let add = |a: &mut Meter, b: &Meter| {
                    for i in 0..2 {
                        a.peak[i] = a.peak[i].max(b.peak[i]);
                        a.rms[i] = a.rms[i].max(b.rms[i]);
                    }
                };
                add(&mut a.master, &m.master);
                for (k, v) in &m.tracks {
                    add(a.tracks.entry(*k).or_default(), v);
                }
                for (k, v) in &m.buses {
                    add(a.buses.entry(*k).or_default(), v);
                }
                for (k, v) in &m.reduction {
                    let r = a.reduction.entry(*k).or_default();
                    *r = r.max(*v);
                }
                a
            }
        });
    }
    if let Some(m) = fresh {
        c.shown = m;
    }
    c.shown.clone()
}

enum Sink {
    /// The stream and whether it is running.
    Device(Box<dyn device::Output>, bool),
    /// No device: this thread takes the frames out at the right time. `due` is when the next one sounds, in ns.
    Clock { feeder: Feeder, due: f64 },
    #[cfg(test)]
    Manual,
}

/// Progress of the current order.
struct Run {
    /// Next sample of the sequence, before wrapping around the loop.
    pos: f64,
    /// Ticks between the instant asked for and the sample it starts at.
    bias: f64,
    rate: f64,
    repeat: Option<(Time, Time)>,
    /// When it began, in ns.
    since: u64,
    silent_start: bool,
    over: bool,
}

pub(crate) struct Worker {
    link: Arc<Link>,
    source: Box<dyn AudioSource>,
    mixer: Mixer,
    queue: Producer<Frame>,
    sink: Sink,
    /// Frames put in the queue since the beginning.
    pushed: u64,
    epoch: u64,
    run: Option<Run>,
    window: Window,
    /// Last moment with something to do.
    busy: u64,
}

impl Worker {
    fn new(link: Arc<Link>, source: Box<dyn AudioSource>) -> Self {
        let (queue, feeder) = Self::ring(&link, 48_000, 0);
        let mut mixer = Mixer::new(48_000);
        mixer.hard = true;
        Self {
            link,
            source,
            mixer,
            queue,
            sink: Sink::Clock { feeder, due: 0.0 },
            pushed: 0,
            epoch: 0,
            run: None,
            window: Window::new(512, 0),
            busy: 0,
        }
    }
    fn ring(link: &Link, rate: u32, taken: u64) -> (Producer<Frame>, Feeder) {
        let (p, c) = RingBuffer::new((rate as f64 * QUEUE) as usize);
        (p, Feeder::new(c, link.shared.clone(), taken, rate))
    }
    /// Connect to the sound card, or to the internal clock when that fails or `device` is false.
    fn open(&mut self, device: bool) {
        let mut queue = None;
        let sh = self.link.shared.clone();
        let (link, pushed) = (self.link.clone(), self.pushed);
        let opened = if device {
            device::open(link.base, &sh, &mut |rate| {
                let (p, f) = Self::ring(&link, rate, pushed);
                queue = Some(p);
                f
            })
        } else {
            Err(anyhow::anyhow!("no responde"))
        };
        let (rate, info) = match (opened, queue) {
            (Ok(o), Some(q)) => {
                self.queue = q;
                self.sink = Sink::Device(o.stream, true);
                (o.rate, o.info)
            }
            (r, _) => {
                if let Err(e) = r {
                    log::warn!("no sound device, using the internal clock: {e:#}");
                }
                let (q, feeder) = Self::ring(&self.link, 48_000, self.pushed);
                self.queue = q;
                self.sink = Sink::Clock { feeder, due: self.link.now() as f64 };
                (48_000, "Sin dispositivo de audio: reloj interno".to_string())
            }
        };
        self.set_rate(rate);
        sh.lost.store(false, SeqCst);
        sh.alive.store(self.link.now(), SeqCst);
        self.link.control.lock().info = info;
    }
    fn set_rate(&mut self, rate: u32) {
        self.link.shared.rate.store(rate, SeqCst);
        self.link.shared.flush.store(self.pushed, SeqCst);
        self.mixer = Mixer::new(rate);
        self.mixer.hard = true;
    }

    fn run(&mut self) {
        loop {
            let wait = self.step(self.link.now());
            let mut c = self.link.control.lock();
            if c.quit {
                return;
            }
            if c.epoch == self.epoch {
                self.link.wake.wait_for(&mut c, wait);
            }
            if c.quit {
                return;
            }
        }
    }

    /// One round: obey orders, move the clock and keep the queue full. Returns how long there is nothing to do.
    fn step(&mut self, now: u64) -> Duration {
        self.check_device(now);
        let link = self.link.clone();
        let sh = &link.shared;
        let (playing, project) = {
            let mut c = link.control.lock();
            c.position(sh, now);
            if c.epoch != self.epoch {
                self.obey(&mut c, now);
            }
            (c.playing, c.project.clone())
        };
        if playing {
            self.busy = now;
        }
        self.tick(now);
        if let Some(project) = project.filter(|_| playing) {
            let rate = self.mixer.rate() as f64;
            loop {
                let start = sh.taken.load(SeqCst).max(sh.flush.load(SeqCst));
                if self.pushed.saturating_sub(start) as f64 >= AHEAD * rate || !self.produce(&project, now) {
                    break;
                }
            }
        }
        sh.expecting.store(playing && self.run.as_ref().is_some_and(|r| !r.over && !r.silent_start), SeqCst);
        if playing || sh.taken.load(SeqCst) < self.pushed {
            return Duration::from_millis(4);
        }
        if let Sink::Device(s, on) = &mut self.sink
            && *on
            && (now - self.busy) as f64 > IDLE * 1e9
        {
            s.pause();
            *on = false;
        }
        Duration::from_millis(500)
    }

    /// Start, jump or stop, as the interface wants. What was queued will fade out.
    fn obey(&mut self, c: &mut Control, now: u64) {
        self.epoch = c.epoch;
        self.link.shared.flush.store(self.pushed, SeqCst);
        self.link.shared.expecting.store(false, SeqCst);
        c.heard = c.heard.max(self.link.shared.heard(now));
        if !c.playing {
            self.run = None;
            return;
        }
        let rate = self.mixer.rate();
        let samples = |t: Time| t.to_samples(rate);
        let pos = samples(c.from);
        // Backwards, the end of the range is part of it: otherwise it would jump away at once.
        let repeat = c
            .repeat
            .filter(|(_, b)| if c.rate < 0.0 { c.from <= *b } else { c.from < *b })
            .filter(|(a, b)| samples(*b) > samples(*a));
        self.mixer.reset();
        self.mixer.set_loop(repeat.filter(|_| c.rate > 0.0).map(|(a, b)| (samples(a), samples(b))));
        self.window = if c.rate < 0.0 { Window::new(4096, 128) } else { Window::new(512, 0) };
        self.run = Some(Run {
            pos: pos as f64,
            bias: (c.from - Time::from_samples(pos, rate)).0 as f64,
            rate: c.rate,
            repeat,
            since: now,
            silent_start: true,
            over: false,
        });
        if let Sink::Device(s, on) = &mut self.sink
            && !*on
        {
            s.play();
            *on = true;
            self.link.shared.alive.store(now, SeqCst);
        }
        if let Sink::Clock { due, .. } = &mut self.sink
            && *due < now as f64
        {
            *due = now as f64;
        }
    }

    /// Change to the clock when the device fails, and back to a device when asked to play.
    fn check_device(&mut self, now: u64) {
        let sh = self.link.shared.clone();
        let (playing, retry) = {
            let mut c = self.link.control.lock();
            (c.playing, std::mem::take(&mut c.retry))
        };
        let (change, device) = match &self.sink {
            // A device that reports an error may only need to be opened again. One that does not even answer is left alone.
            Sink::Device(_, on) => {
                let dead = *on && playing && now.saturating_sub(sh.alive.load(SeqCst)) > 1000 * MS;
                (dead || sh.lost.load(SeqCst), !dead)
            }
            Sink::Clock { .. } => (retry, true),
            #[cfg(test)]
            Sink::Manual => (false, false),
        };
        if !change {
            return;
        }
        {
            let mut c = self.link.control.lock();
            let pos = c.position(&sh, now);
            let playing = c.playing;
            c.order(pos, playing);
        }
        self.open(device);
    }

    /// Without a device, play the frames whose time has come.
    fn tick(&mut self, now: u64) {
        let ns = self.link.shared.ns_per_frame();
        if let Sink::Clock { feeder, due } = &mut self.sink {
            let until = now as f64 + CLOCK_AHEAD * 1e9;
            // After a long stop (a suspended computer) time does not have to be made up for.
            if until - *due > 0.5e9 {
                *due = now as f64;
            }
            let n = ((until - *due) / ns).max(0.0) as usize;
            if n > 0 {
                feeder.fill(now, *due, n, |_, _| ());
                *due += n as f64 * ns;
            }
        }
    }

    /// Mix a little more. Returns false when nothing else can be done now.
    fn produce(&mut self, project: &Project, now: u64) -> bool {
        let Some(run) = self.run.as_mut().filter(|r| !r.over) else { return false };
        let rate = self.mixer.rate();
        let mut n = (rate as usize / 94).max(64);
        if self.queue.slots() < n {
            return false;
        }
        let seq = project.seq();
        let sample = |t: Time| t.to_samples(rate) as f64;
        let speed = run.rate;
        let end = seq.duration();
        // Never mix over the end, nor over the start going backwards.
        let left = if speed > 0.0 && run.repeat.is_none() {
            (sample(end) - run.pos) / speed
        } else if speed < 0.0 {
            let mut left = (run.pos - run.repeat.map_or(0.0, |r| sample(r.0))) / -speed;
            if let Some((a, b)) = run.repeat
                && left <= 0.0
            {
                run.pos += sample(b) - sample(a);
                self.window.clear();
                left = (sample(b) - sample(a)) / -speed;
            }
            left
        } else {
            f64::MAX
        };
        if left <= 0.0 {
            run.over = true;
            let mut c = self.link.control.lock();
            if c.epoch == self.epoch {
                c.end = Some((self.pushed, if speed > 0.0 { end.max(Time::ZERO) } else { Time::ZERO }));
            }
            return false;
        }
        n = (left.ceil().min(n as f64) as usize).max(1);
        let mut buf = vec![[0.0f32; 2]; n];
        let starved = self.mixer.starved();
        let audible = (0.5..=2.0).contains(&speed.abs());
        let Self { mixer, source, window, .. } = self;
        let mut mix = |at: i64, out: &mut [Frame]| {
            mixer.mix(project, seq.id, at, out.as_flattened_mut(), &mut **source)
        };
        if speed == 1.0 {
            mix(run.pos as i64, &mut buf);
        } else if audible {
            let last = run.pos + speed * n as f64;
            let reach = sinc_reach(speed.abs());
            let lo = run.pos.min(last).floor() as i64 - reach;
            let x = window.fetch(lo, run.pos.max(last).ceil() as i64 + reach + 1, &mut mix);
            for (i, f) in buf.iter_mut().enumerate() {
                *f = sinc(x, run.pos + speed * i as f64 - lo as f64, speed.abs());
            }
        }
        // Right after a jump the files may still be opening. It is better to wait a little than to lose the beginning.
        if run.silent_start && self.mixer.starved() > starved && (now - run.since) as f64 <= PATIENCE * 1e9 {
            self.mixer.reset();
            self.window.clear();
            return false;
        }
        run.silent_start = false;
        let meters = if audible { self.mixer.meters().clone() } else { MeterSnapshot::default() };
        {
            let mut c = self.link.control.lock();
            if c.epoch != self.epoch {
                return false;
            }
            let per = TICKS / rate as f64;
            c.segments.push_back(Segment {
                frame: self.pushed,
                len: n as u64,
                at: run.pos * per + run.bias,
                step: speed * per,
                repeat: run.repeat,
            });
            c.meters.push_back((self.pushed + n as u64, meters));
            if c.meters.len() > 400 {
                c.meters.pop_front();
            }
        }
        run.pos += speed * n as f64;
        if self.queue.push_entire_slice(&buf).is_err() {
            log::error!("the sound queue is full");
        }
        self.pushed += n as u64;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const R: f64 = 48_000.0;
    /// Left: number of the sample of the file, scaled. Right: 1, so that fades can be undone.
    struct Ruler {
        ready_after: usize,
    }
    const SCALE: f32 = 4_194_304.0;
    impl AudioSource for Ruler {
        fn read(&mut self, _: MediaId, start: i64, _: u32, out: &mut [f32]) -> bool {
            if self.ready_after > 0 {
                self.ready_after -= 1;
                return false;
            }
            for (i, f) in out.chunks_mut(2).enumerate() {
                f.copy_from_slice(&[(start + i as i64) as f32 / SCALE, 1.0]);
            }
            true
        }
    }
    fn project(secs: f64) -> Arc<Project> {
        let mut p = Project::default();
        p.sequences[0].audio[0].clips.push(Clip::new(
            "c",
            Source::Media(MediaId::new()),
            Time::ZERO,
            Time::from_secs(secs),
        ));
        Arc::new(p)
    }

    /// A sound card made of numbers: it asks for a buffer at regular times and remembers when each frame is heard.
    struct Card {
        worker: Worker,
        feeder: Feeder,
        now: u64,
        next: u64,
        buffer: usize,
        latency: u64,
        jitter: bool,
        heard: Vec<(u64, Frame)>,
        stalled: bool,
        at: Vec<(u64, Time)>,
        turn: u64,
    }
    impl Card {
        fn new(p: Arc<Project>, ready_after: usize) -> Self {
            let mut worker = Worker::new(link(), Box::new(Ruler { ready_after }));
            let (q, feeder) = Worker::ring(&worker.link, 48_000, 0);
            (worker.queue, worker.sink) = (q, Sink::Manual);
            worker.link.control.lock().project = Some(p);
            Self {
                worker,
                feeder,
                now: 0,
                next: 0,
                buffer: 480,
                latency: 25 * MS,
                jitter: false,
                heard: vec![],
                stalled: false,
                at: vec![],
                turn: 0,
            }
        }
        fn order(&mut self, f: impl FnOnce(&mut Control, Time)) {
            let mut c = self.worker.link.control.lock();
            let pos = c.position(&self.worker.link.shared, self.now);
            f(&mut c, pos);
        }
        fn position(&self) -> Time {
            self.worker.link.control.lock().position(&self.worker.link.shared, self.now)
        }
        /// Let time go by in steps of 1 ms.
        fn go(&mut self, ms: u64) {
            for _ in 0..ms {
                if !self.stalled && self.turn.is_multiple_of(3) {
                    self.worker.step(self.now);
                }
                self.turn += 1;
                if self.now >= self.next {
                    let noise =
                        if self.jitter { (self.next / MS * 7919 % 13) as f64 * 1e5 - 6e5 } else { 0.0 };
                    let (at, heard) = (self.next + self.latency, &mut self.heard);
                    self.feeder.fill(self.now, at as f64 + noise, self.buffer, |i, f| {
                        heard.push((at + (i as f64 * 1e9 / R) as u64, f))
                    });
                    self.next += (self.buffer as f64 * 1e9 / R) as u64;
                }
                self.at.push((self.now, self.position()));
                self.now += MS;
            }
        }
        /// Instant of the file that is coming out of the speakers at `t`, and its level.
        fn truth(&self, t: u64) -> Option<(f64, f32)> {
            let i = self.heard.partition_point(|h| h.0 < t);
            let f = self.heard.get(i)?.1;
            (f[1] > 0.02).then(|| ((f[0] / f[1]) as f64 * SCALE as f64 / R, f[1]))
        }
        /// Largest difference in ms between position and sound while it is heard in full.
        fn error(&self, from_ms: u64) -> f64 {
            let mut n = 0;
            let worst = self
                .at
                .iter()
                .filter(|a| a.0 >= from_ms * MS)
                .filter_map(|(t, p)| {
                    self.truth(*t).filter(|x| x.1 > 0.999).map(|x| {
                        n += 1;
                        (p.secs() - x.0).abs() * 1000.0
                    })
                })
                .fold(0.0, f64::max);
            assert!(n > 50, "nothing was heard");
            worst
        }
    }

    #[test]
    fn position_is_the_sound_being_heard() {
        for (buffer, latency, jitter) in [(480, 25, false), (128, 3, true), (2048, 60, true)] {
            let mut c = Card::new(project(10.0), 0);
            (c.buffer, c.latency, c.jitter) = (buffer, latency * MS, jitter);
            c.order(|c, _| c.order(Time::from_secs(1.0), true));
            c.go(2000);
            // The ruler itself has a resolution of 0.02 ms.
            assert!(c.error(0) < if jitter { 0.9 } else { 0.05 }, "{}", c.error(0));
            let steps: Vec<f64> = c.at.windows(2).map(|w| (w[1].1 - w[0].1).secs() * 1000.0).collect();
            assert!(steps.iter().all(|d| *d >= 0.0), "went back");
            assert!(
                steps[500..].iter().all(|d| (*d - 1.0).abs() < if jitter { 0.15 } else { 0.001 }),
                "not smooth"
            );
            assert!(c.position() > Time::from_secs(2.8));
            assert_eq!(c.worker.link.shared.underruns.load(SeqCst), 0);
        }
    }
    #[test]
    fn pause_and_seek_answer_fast_and_without_clicks() {
        let mut c = Card::new(project(60.0), 0);
        c.latency = 5 * MS;
        c.order(|c, _| c.order(Time::ZERO, true));
        c.go(500);
        let t = c.now;
        c.order(|c, _| c.order(Time::from_secs(30.0), true));
        assert_eq!(c.position(), Time::from_secs(30.0));
        c.go(300);
        let first = (0..).map(|i| t + i * MS / 10).find(|t| c.truth(*t).is_some_and(|x| x.0 > 29.0)).unwrap();
        assert!(first - t < 30 * MS, "{} ms", (first - t) / MS);
        assert!(c.error(600) < 0.1);
        // The ruler is at most 0.35 here; the right channel shows the fades.
        for w in c.heard.windows(2) {
            assert!((w[1].1[1] - w[0].1[1]).abs() < 0.01);
        }
        let t = c.now;
        let p = c.position();
        c.order(|c, pos| c.order(pos, false));
        c.go(300);
        assert_eq!(c.position(), p);
        assert!(c.heard.iter().filter(|h| h.0 > t + 30 * MS).all(|h| h.1[1] < 0.02));
        // And goes on from the same place.
        c.order(|c, pos| c.order(pos, true));
        c.go(300);
        assert!(c.error(1100) < 0.05 && c.position() > p);
    }
    #[test]
    fn a_hole_in_the_queue_does_not_cause_drift() {
        let mut c = Card::new(project(60.0), 0);
        c.order(|c, _| c.order(Time::ZERO, true));
        c.go(500);
        c.stalled = true;
        c.go(400);
        c.stalled = false;
        c.go(1000);
        assert_eq!(c.worker.link.shared.underruns.load(SeqCst), 1);
        assert!(c.error(0) < 0.1, "{}", c.error(0));
        assert!(c.at.windows(2).all(|w| w[1].1 >= w[0].1));
        // Nothing was lost: about 0.3 s of waiting and the rest of sound.
        assert!((1.45..1.65).contains(&c.position().secs()), "{}", c.position().secs());
    }
    #[test]
    fn loops_without_gaps_in_both_directions() {
        for rate in [1.0, -1.0, 1.5] {
            let mut c = Card::new(project(10.0), 0);
            let (a, b) = (Time::from_secs(1.0), Time::from_secs(1.3));
            c.order(|c, _| {
                c.repeat = Some((a, b));
                c.rate = rate;
                c.order(Time::from_secs(1.2), true)
            });
            c.go(2000);
            let heard: Vec<f64> = (200..1900)
                .filter_map(|t| c.truth(t * MS))
                .map(|x| {
                    assert!(x.1 > 0.99, "a gap");
                    x.0
                })
                .collect();
            assert!(heard.len() == 1700 && heard.iter().all(|t| (0.999..=1.301).contains(t)));
            let turns = heard.windows(2).filter(|w| (w[1] - w[0]).abs() > 0.1).count();
            assert!((turns as f64 - 1.7 * rate.abs() / 0.3).abs() < 1.0, "{rate}: {turns}");
            // Around the joint both may be at different sides of it.
            let bad = c
                .at
                .iter()
                .filter(|(t, p)| *t > 200 * MS && c.truth(*t).is_some_and(|x| (x.0 - p.secs()).abs() > 1e-3))
                .count();
            assert!(bad <= 2 * turns, "{rate}: {bad}");
        }
    }
    #[test]
    fn other_speeds() {
        for rate in [0.5, 2.0, -0.75] {
            let mut c = Card::new(project(20.0), 0);
            c.order(|c, _| {
                c.rate = rate;
                c.order(Time::from_secs(10.0), true)
            });
            c.go(1500);
            assert!(c.error(100) < 0.1, "{rate}: {}", c.error(100));
            let run = (c.position().secs() - 10.0) / rate;
            assert!((1.4..1.5).contains(&run), "{rate}: {run}");
        }
        // Too fast to be heard, but it moves.
        for rate in [8.0, -4.0, 0.25] {
            let mut c = Card::new(project(50.0), 0);
            c.order(|c, _| {
                c.rate = rate;
                c.order(Time::from_secs(20.0), true)
            });
            c.go(1000);
            assert!((0..900).all(|t| c.truth(t * MS).is_none()));
            assert!(((c.position().secs() - 20.0) / rate - 0.96).abs() < 0.04);
        }
    }
    #[test]
    fn stops_at_both_ends() {
        let mut c = Card::new(project(1.0), 0);
        c.order(|c, _| c.order(Time::from_secs(0.5), true));
        c.go(450);
        assert!(c.worker.link.control.lock().playing);
        c.go(200);
        assert!(!c.worker.link.control.lock().playing && c.position() == Time::from_secs(1.0));
        assert!(
            c.heard
                .iter()
                .map(|h| h.1)
                .filter(|f| f[1] > 0.5)
                .map(|f| f[0] / f[1] * SCALE)
                .fold(0.0, f32::max)
                >= 47_998.0
        );
        c.order(|c, _| {
            c.rate = -1.0;
            c.order(Time::from_secs(0.3), true)
        });
        c.go(500);
        assert!(!c.worker.link.control.lock().playing && c.position() == Time::ZERO);
        assert_eq!(c.worker.link.shared.underruns.load(SeqCst), 0);
    }
    #[test]
    fn waits_for_files_that_are_still_opening() {
        let mut c = Card::new(project(10.0), 20);
        c.order(|c, _| c.order(Time::from_secs(2.0), true));
        c.go(600);
        let first = c.heard.iter().map(|h| h.1).find(|f| f[1] > 0.02).unwrap();
        assert!(((first[0] / first[1]) as f64 * SCALE as f64 - 96_000.0).abs() < 20.0);
        assert!(c.error(0) < 0.05 && c.worker.link.shared.underruns.load(SeqCst) == 0);
    }
    #[test]
    fn samples_reach_devices_of_any_shape() {
        let l = link();
        let run = |channels: usize| {
            let (mut q, mut f) = Worker::ring(&l, 48_000, 0);
            q.push_entire_slice(&[[0.5, -0.25]; 600]).unwrap();
            let mut out = vec![7i16; 500 * channels];
            crate::device::write(&mut f, 0, 0.0, &mut out, channels);
            out[499 * channels..].to_vec()
        };
        assert_eq!(run(1), [4096]);
        assert_eq!(run(2), [16384, -8192]);
        assert_eq!(run(6), [16384, -8192, 0, 0, 0, 0]);
    }

    /// Too quiet to be heard, because the next test may find a real sound card.
    struct Whisper;
    impl AudioSource for Whisper {
        fn read(&mut self, _: MediaId, _: i64, _: u32, out: &mut [f32]) -> bool {
            out.fill(1e-4);
            true
        }
    }
    /// The real thing. Without a sound card it runs on the internal clock.
    #[test]
    fn real_player() {
        let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
        let p = Player::new(Box::new(Whisper));
        p.set_project(project(3.0));
        wait(300);
        println!("{}", p.output_info());
        let t = Instant::now();
        p.play(Time::from_secs(1.0));
        assert!(p.is_playing() && p.position() == Time::from_secs(1.0));
        let mut last = Time::ZERO;
        while t.elapsed() < Duration::from_millis(700) {
            let x = p.position();
            assert!(x >= last);
            last = x;
            wait(5);
        }
        let lag = t.elapsed().as_secs_f64() - (p.position().secs() - 1.0);
        println!("starts {:.1} ms after the order", lag * 1000.0);
        assert!((0.0..0.15).contains(&lag), "{lag}");
        assert!(p.meters().master.peak[1] > 0.99e-4);
        p.pause();
        let x = p.position();
        wait(60);
        assert!(p.position() == x && !p.is_playing() && p.meters().master.peak[1] == 0.0);
        p.set_loop(Some((Time::from_secs(0.5), Time::from_secs(0.7))));
        p.play(Time::from_secs(0.5));
        for _ in 0..60 {
            wait(10);
            let x = p.position().secs();
            assert!((0.5..0.7001).contains(&x), "{x}");
        }
        p.set_loop(None);
        p.set_rate(2.0);
        p.seek(Time::from_secs(2.0));
        wait(700);
        assert!(!p.is_playing() && p.position() == Time::from_secs(3.0));
        assert!(p.underruns() <= 1, "{}", p.underruns());
    }
}
