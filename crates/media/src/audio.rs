//! Sample exact reading of sound.
//!
//! Every chunk of decoded sound is a pure function of the file: the decoder is always started the same way for it, some
//! time before. So a sample has the same value whatever was read earlier, and neighbouring chunks join without a click.
use crate::{
    av::{self, AVChannel, AVSampleFormat, Codec, Frame, Input, Packet, Step},
    errors::quoted,
    probe::BARE,
    video::VideoReader,
};
use anyhow::{Context, Result};
use parking_lot::Mutex;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
};
use ve_core::{AudioSource, MediaId, MediaItem, MediaKind, Time, time::TICKS_PER_SECOND};

/// Stereo samples of a chunk.
const CHUNK: i64 = 1 << 16;
/// Chunks each open file remembers (half a megabyte each).
const KEPT_CHUNKS: usize = 12;
/// Files open at once.
const KEPT_READERS: usize = 32;
/// Bare streams up to this size are kept compressed in memory, which makes them exact to jump in.
const BARE_LIMIT: u64 = 400 << 20;

/// Sound decoded for one stretch: where it starts and its stereo samples.
type Block = (i64, Vec<f32>);

/// A decoder running forward from some point.
struct Run {
    codec: Codec,
    /// Packets that end before this are not decoded, so that decoding always begins at the same one.
    from: i64,
    /// Where the next block should start.
    next: Option<i64>,
    /// Block that went past the end of the chunk being filled.
    rest: Option<Block>,
    /// Next packet, when they are in memory.
    at: usize,
    ended: bool,
}

/// Reads the sound of a file at any position and rate.
pub struct AudioReader {
    path: PathBuf,
    input: Input,
    stream: usize,
    time_base: av::AVRational,
    rate: u32,
    /// Instant zero of the media in the clock of the file: the first video frame, or the first sample without video.
    origin: Time,
    /// Packets of a bare stream.
    packets: Option<Vec<Packet>>,
    /// Blocks start at `anchor + n * size`. Used when the clock of the container is too coarse to tell samples apart.
    grid: Option<(i64, i64)>,
    /// The clock tells samples apart.
    exact: bool,
    preroll: i64,
    /// Position of the first sample.
    first: i64,
    /// Position after the last sample, once it has been seen.
    end: Option<i64>,
    /// Kept only for coarse clocks without a grid, where joining separate runs would leave tiny jumps.
    run: Option<Run>,
    chunks: VecDeque<(i64, Arc<Vec<f32>>)>,
    kernels: Vec<Arc<Kernel>>,
}

impl AudioReader {
    /// Opens the main sound track of a file.
    pub fn open(path: &Path) -> Result<Self> {
        Self::start(path).with_context(|| format!("no se pudo abrir el sonido de {}", quoted(path)))
    }

    fn start(path: &Path) -> Result<Self> {
        let mut input = Input::open(path, false)?;
        let stream = input.audio().context("el archivo no tiene sonido")?;
        let video = input.video().is_some();
        input.select(&[stream]);
        let s = input.stream(stream).context("el archivo no tiene sonido")?;
        let (time_base, preroll) = (s.0.time_base, s.seek_preroll());
        let bare = input.format_name().split(',').any(|n| BARE.contains(&n))
            && std::fs::metadata(path).is_ok_and(|m| m.len() <= BARE_LIMIT);
        let packets = if bare {
            let (mut all, mut p) = (vec![], Packet::new()?);
            while input.read(&mut p)? {
                if p.stream_index as usize == stream {
                    all.push(p.share()?);
                }
            }
            Some(all)
        } else {
            None
        };
        // The picture sets the zero, so both stay aligned. If it cannot be read the sound goes alone.
        let origin =
            if video { VideoReader::open_with(path, false, 1, 0).ok().map(|v| v.origin()) } else { None };
        let mut r = Self {
            path: path.into(),
            input,
            stream,
            time_base,
            rate: 0,
            origin: Time::ZERO,
            packets,
            grid: None,
            exact: true,
            preroll: 0,
            first: 0,
            end: None,
            run: None,
            chunks: VecDeque::new(),
            kernels: vec![],
        };
        // The first blocks tell what the headers leave out or get wrong.
        let mut run = r.begin(i64::MIN)?;
        let (mut frame, mut blocks) = (Frame::new()?, vec![]);
        while blocks.len() < 4 && r.pull(&mut run, &mut frame)? {
            if r.rate == 0 {
                r.rate = frame.sample_rate.max(0) as u32;
            }
            blocks.push((frame.time(), frame.nb_samples as i64));
        }
        anyhow::ensure!(r.rate > 0 && !blocks.is_empty(), "no hay sonido que se pueda leer");
        let start = blocks[0].0.map_or(Time::ZERO, |t| av::to_time(t, time_base));
        r.origin = origin.unwrap_or(start);
        r.first = r.samples(start);
        let (num, den) = (time_base.num as i64, time_base.den as i64);
        r.exact = (r.rate as i64 * num) % den == 0 || den / num.max(1) > r.rate as i64 * 50;
        if !r.exact && blocks.len() == 4 && blocks[1].1 == blocks[2].1 {
            r.grid = Some((r.first + blocks[0].1, blocks[1].1));
        }
        // Codecs need to hear a little before to sound right. MP3 borrows data from up to ten frames back.
        r.preroll = preroll
            .max(r.rate as i64 / if bare { 3 } else { 10 })
            .max(4 * blocks.iter().map(|b| b.1).max().unwrap_or(0));
        r.rewind()?;
        Ok(r)
    }

    /// Samples per second of the file.
    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    /// Nearest sample to an instant of the file's clock.
    fn samples(&self, t: Time) -> i64 {
        ((t - self.origin).0 as i128 * self.rate as i128 + TICKS_PER_SECOND as i128 / 2)
            .div_euclid(TICKS_PER_SECOND as i128) as i64
    }

    fn rewind(&mut self) -> Result<()> {
        if self.packets.is_none() {
            self.input = Input::open(&self.path, false)?;
            self.input.select(&[self.stream]);
        }
        Ok(())
    }

    /// Starts a decoder that begins at the packet containing `from`.
    fn begin(&mut self, from: i64) -> Result<Run> {
        let s = self.input.stream(self.stream).context("el archivo no tiene sonido")?;
        let codec = Codec::decoder(s, 1, false)?;
        Ok(Run { codec, from, next: None, rest: None, at: 0, ended: false })
    }

    /// Next decoded frame; false at the end. Damaged packets are skipped: their place stays silent.
    fn pull(&mut self, run: &mut Run, frame: &mut Frame) -> Result<bool> {
        let mut errors = 0;
        let mut p = Packet::new()?;
        loop {
            match run.codec.receive_frame(frame) {
                Ok(Step::Ready) => return Ok(true),
                Ok(Step::End) => return Ok(false),
                Ok(Step::NeedsInput) => {}
                Err(e) if errors > 1000 => return Err(e.into()),
                Err(_) => {
                    errors += 1;
                    continue;
                }
            }
            if run.ended {
                return Ok(false);
            }
            let given = loop {
                let found = match &self.packets {
                    Some(all) => {
                        run.at += 1;
                        match all.get(run.at - 1) {
                            Some(x) => {
                                p = x.share()?;
                                true
                            }
                            None => false,
                        }
                    }
                    None => self.input.read(&mut p)?,
                };
                if !found {
                    break false;
                }
                if p.stream_index as usize != self.stream {
                    continue;
                }
                if run.from == i64::MIN {
                    break true;
                }
                let end = p.pts().map(|t| self.samples(av::to_time(t + p.duration.max(1), self.time_base)));
                if end.is_none_or(|e| e > run.from) {
                    break true;
                }
            };
            if given {
                if let Err(e) = run.codec.send_packet(Some(&p)) {
                    errors += 1;
                    log::debug!("sonido dañado: {e}");
                }
            } else {
                run.ended = true;
                run.codec.send_packet(None)?;
            }
        }
    }

    /// Next block of stereo samples with its position.
    fn block(&mut self, run: &mut Run, frame: &mut Frame) -> Result<Option<Block>> {
        if let Some(b) = run.rest.take() {
            return Ok(Some(b));
        }
        let told = loop {
            if !self.pull(run, frame)? {
                return Ok(None);
            }
            let told = frame.time().map(|t| self.samples(av::to_time(t, self.time_base)));
            // After a jump some containers take a few packets to say where they are. Those cannot be placed.
            if told.is_some() || run.next.is_some() || run.from == i64::MIN {
                break told;
            }
        };
        let n = frame.nb_samples as i64;
        let at = match (told, run.next) {
            (Some(t), _) if self.exact => t,
            (Some(t), next) => {
                let slack = (self.rate as i64 * self.time_base.num as i64 * 11 / 10)
                    / self.time_base.den.max(1) as i64
                    + 1;
                let near = |x: i64| (x - t).abs() <= slack;
                let on_grid =
                    self.grid.map(|(a, s)| a + (t - a + s / 2).div_euclid(s) * s).filter(|x| near(*x));
                on_grid.or(next.filter(|x| near(*x))).unwrap_or(t)
            }
            (None, next) => next.unwrap_or(self.first),
        };
        run.next = Some(at + n);
        Ok(Some((at, stereo(frame))))
    }

    /// Samples `k * CHUNK ..` of the file. Shorter, or empty, at the end.
    fn chunk(&mut self, k: i64) -> Result<Arc<Vec<f32>>> {
        if let Some(i) = self.chunks.iter().position(|c| c.0 == k) {
            if let Some(c) = self.chunks.remove(i) {
                self.chunks.push_front(c);
            }
            return Ok(self.chunks[0].1.clone());
        }
        let (from, to) = (k * CHUNK, (k + 1) * CHUNK);
        let outside = to <= self.first || self.end.is_some_and(|e| from >= e);
        if outside {
            return Ok(Arc::default());
        }
        let data = Arc::new(self.decode(from, to)?);
        self.chunks.push_front((k, data.clone()));
        self.chunks.truncate(KEPT_CHUNKS);
        Ok(data)
    }

    fn decode(&mut self, from: i64, to: i64) -> Result<Vec<f32>> {
        let mut frame = Frame::new()?;
        let mut back = self.preroll;
        loop {
            let (mut run, whole) = match self.run.take().filter(|r| {
                r.next == Some(from)
                    || r.rest.as_ref().is_some_and(|b| b.0 <= from && from <= b.0 + b.1.len() as i64 / 2)
            }) {
                Some(r) => (r, true),
                None => {
                    let begin = from - back;
                    let whole = begin <= self.first + self.preroll;
                    let mut run = self.begin(if whole { i64::MIN } else { begin })?;
                    if let Some(all) = &self.packets {
                        if !whole {
                            run.at = all.partition_point(|p| {
                                p.pts().is_some_and(|t| {
                                    self.samples(av::to_time(t + p.duration.max(1), self.time_base)) <= begin
                                })
                            });
                        }
                    } else if whole
                        || self
                            .input
                            .seek(
                                self.stream,
                                av::from_time(
                                    Time::from_samples(begin, self.rate) + self.origin,
                                    self.time_base,
                                ),
                            )
                            .is_err()
                    {
                        self.rewind()?;
                    }
                    (run, whole)
                }
            };
            let mut out = vec![0.0; (to - from) as usize * 2];
            let (mut late, mut first) = (false, true);
            loop {
                let Some((at, data)) = self.block(&mut run, &mut frame)? else {
                    if first && !whole {
                        late = true;
                        break;
                    }
                    let e = run.next.unwrap_or(self.first).max(self.first);
                    self.end = Some(e);
                    out.truncate((e - from).clamp(0, to - from) as usize * 2);
                    break;
                };
                // The jump fell too far ahead: there is sound missing at the beginning.
                if first && !whole && at > from {
                    late = true;
                    break;
                }
                first = false;
                let end = at + data.len() as i64 / 2;
                let (a, b) = (at.max(from), end.min(to));
                if a < b {
                    out[(a - from) as usize * 2..(b - from) as usize * 2]
                        .copy_from_slice(&data[(a - at) as usize * 2..(b - at) as usize * 2]);
                }
                if end >= to {
                    if end > to {
                        run.rest = Some((at, data));
                    }
                    break;
                }
            }
            if late {
                back *= 4;
                continue;
            }
            if !self.exact && self.grid.is_none() && self.end.is_none() {
                self.run = Some(run);
            }
            return Ok(out);
        }
    }

    /// Fills `out` (interleaved stereo) with the samples from `start` on, both counted at `rate` Hz. What is outside the
    /// file is silence.
    pub fn read(&mut self, start: i64, rate: u32, out: &mut [f32]) -> Result<()> {
        out.fill(0.0);
        if rate == self.rate {
            return self.copy(start, out);
        }
        anyhow::ensure!(rate > 0, "la frecuencia de muestreo no es válida");
        let kernel = match self.kernels.iter().find(|k| k.rates == (self.rate, rate)) {
            Some(k) => k.clone(),
            None => {
                let k = Arc::new(Kernel::new(self.rate, rate));
                self.kernels.push(k.clone());
                k
            }
        };
        let n = out.len() as i64 / 2;
        if n == 0 {
            return Ok(());
        }
        let (a, b) = (kernel.place(start).0 - kernel.half + 1, kernel.place(start + n - 1).0 + kernel.half);
        let mut source = vec![0.0; (b - a + 1) as usize * 2];
        self.copy(a, &mut source)?;
        for (i, o) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let (base, phase) = kernel.place(start + i as i64);
            let at = (base - kernel.half + 1 - a) as usize * 2;
            let taps = kernel.half as usize * 2;
            [o[0], o[1]] = dot(&kernel.taps[phase * taps..][..taps], &source[at..][..taps * 2]);
        }
        Ok(())
    }

    /// Native samples from `start` on. `out` must be silent.
    fn copy(&mut self, start: i64, out: &mut [f32]) -> Result<()> {
        let end = start + out.len() as i64 / 2;
        let mut at = start.max(self.first);
        while at < end {
            let k = at.div_euclid(CHUNK);
            let (base, next) = (k * CHUNK, ((k + 1) * CHUNK).min(end));
            let c = self.chunk(k)?;
            let (a, b) = ((at - base) as usize * 2, ((next - base) as usize * 2).min(c.len()));
            if a < b {
                out[(at - start) as usize * 2..][..b - a].copy_from_slice(&c[a..b]);
            }
            at = next;
        }
        Ok(())
    }

    /// Walks the whole file from instant zero, giving it in pieces of stereo samples. Nothing is remembered.
    pub(crate) fn each(&mut self, f: &mut dyn FnMut(&[f32])) -> Result<()> {
        for k in 0.. {
            if self.end.is_some_and(|e| k * CHUNK >= e) {
                break;
            }
            let c = self.decode(k * CHUNK, (k + 1) * CHUNK)?;
            f(&c);
            if c.len() < CHUNK as usize * 2 {
                break;
            }
        }
        Ok(())
    }
}

/// Left and right of each channel of a layout. Surround sound is folded like televisions do, without lowering the level.
fn weights(ch: &[AVChannel]) -> Vec<[f32; 2]> {
    const H: f32 = std::f32::consts::FRAC_1_SQRT_2;
    match ch.len() {
        1 => vec![[1.0, 1.0]],
        2 => vec![[1.0, 0.0], [0.0, 1.0]],
        _ => ch
            .iter()
            .map(|c| match *c {
                AVChannel::FRONT_LEFT => [1.0, 0.0],
                AVChannel::FRONT_RIGHT => [0.0, 1.0],
                AVChannel::FRONT_CENTER => [H, H],
                AVChannel::BACK_CENTER
                | AVChannel::TOP_CENTER
                | AVChannel::TOP_BACK_CENTER
                | AVChannel::TOP_FRONT_CENTER => [0.5, 0.5],
                AVChannel::LOW_FREQUENCY | AVChannel::LOW_FREQUENCY_2 => [0.0, 0.0],
                AVChannel::BACK_LEFT
                | AVChannel::SIDE_LEFT
                | AVChannel::FRONT_LEFT_OF_CENTER
                | AVChannel::TOP_FRONT_LEFT
                | AVChannel::TOP_BACK_LEFT
                | AVChannel::TOP_SIDE_LEFT
                | AVChannel::WIDE_LEFT => [H, 0.0],
                AVChannel::BACK_RIGHT
                | AVChannel::SIDE_RIGHT
                | AVChannel::FRONT_RIGHT_OF_CENTER
                | AVChannel::TOP_FRONT_RIGHT
                | AVChannel::TOP_BACK_RIGHT
                | AVChannel::TOP_SIDE_RIGHT
                | AVChannel::WIDE_RIGHT => [0.0, H],
                _ => [0.0, 0.0],
            })
            .collect(),
    }
}

fn stereo(f: &Frame) -> Vec<f32> {
    let w = weights(&f.channels());
    let mut out = vec![0.0; f.nb_samples.max(0) as usize * 2];
    // Planar formats repeat the packed ones five numbers later, except 64 bit integers.
    let (base, planar) = match AVSampleFormat(f.format) {
        AVSampleFormat::S64 => (10, false),
        AVSampleFormat::S64P => (10, true),
        x if x.0 >= 5 => (x.0 - 5, true),
        x => (x.0, false),
    };
    for (c, w) in w.iter().enumerate() {
        let (data, skip, step) =
            if planar { (f.sound_plane(c), 0, 1) } else { (f.sound_plane(0), c, w_len(f)) };
        match base {
            0 => add(&mut out, *w, data, skip, step, |b: [u8; 1]| (b[0] as f32 - 128.0) / 128.0),
            1 => add(&mut out, *w, data, skip, step, |b| i16::from_ne_bytes(b) as f32 / 32768.0),
            2 => {
                add(&mut out, *w, data, skip, step, |b| (i32::from_ne_bytes(b) as f64 / 2147483648.0) as f32)
            }
            3 => add(&mut out, *w, data, skip, step, f32::from_ne_bytes),
            4 => add(&mut out, *w, data, skip, step, |b| f64::from_ne_bytes(b) as f32),
            10 => add(&mut out, *w, data, skip, step, |b| {
                (i64::from_ne_bytes(b) as f64 / 9223372036854775808.0) as f32
            }),
            _ => {}
        }
    }
    out
}
fn w_len(f: &Frame) -> usize {
    f.ch_layout.nb_channels.max(1) as usize
}
fn add<const N: usize>(
    out: &mut [f32],
    w: [f32; 2],
    data: &[u8],
    skip: usize,
    step: usize,
    get: impl Fn([u8; N]) -> f32,
) {
    let samples = data.as_chunks::<N>().0;
    for (o, s) in out.as_chunks_mut::<2>().0.iter_mut().zip(samples.iter().skip(skip).step_by(step)) {
        let v = get(*s);
        // Broken files may hold NaN, which would spread through the whole mix.
        let v = if v.is_finite() { v } else { 0.0 };
        o[0] += v * w[0];
        o[1] += v * w[1];
    }
}

/// Windowed sinc for an exact ratio of rates. Each output sample depends only on its own position, so there is no state.
struct Kernel {
    rates: (u32, u32),
    up: i64,
    down: i64,
    half: i64,
    taps: Vec<f32>,
}
impl Kernel {
    fn new(from: u32, to: u32) -> Self {
        let gcd = |mut a: u32, mut b: u32| {
            while b > 0 {
                (a, b) = (b, a % b);
            }
            a.max(1)
        };
        let g = gcd(from, to);
        let (up, down) = ((to / g) as i64, (from / g) as i64);
        // Cut just below the lower of both limits. When lowering the rate the filter has to be longer.
        let ratio = (to as f64 / from as f64).min(1.0);
        let (cut, half) = (0.955 * ratio, (64.0 / ratio).ceil() as i64);
        let bessel = |x: f64| {
            let (mut s, mut t) = (1.0, 1.0);
            for k in 1..40 {
                t *= (x / 2.0 / k as f64).powi(2);
                s += t;
            }
            s
        };
        let edge = bessel(9.0);
        let mut taps = Vec::with_capacity((up * half * 2) as usize);
        for p in 0..up {
            let row: Vec<f64> = (-half + 1..=half)
                .map(|i| {
                    let x = i as f64 - p as f64 / up as f64;
                    let y = std::f64::consts::PI * x * cut;
                    let sinc = if y.abs() < 1e-9 { 1.0 } else { y.sin() / y };
                    let w = (1.0 - (x / half as f64).powi(2)).max(0.0).sqrt();
                    sinc * bessel(9.0 * w) / edge
                })
                .collect();
            let sum: f64 = row.iter().sum();
            taps.extend(row.iter().map(|v| (v / sum) as f32));
        }
        Self { rates: (from, to), up, down, half, taps }
    }
    /// Source sample before an output one, and which row of taps it needs.
    fn place(&self, n: i64) -> (i64, usize) {
        ((n * self.down).div_euclid(self.up), (n * self.down).rem_euclid(self.up) as usize)
    }
}

/// Filters both channels. Eight sums at once, so that the compiler can use wide registers.
fn dot(taps: &[f32], stereo: &[f32]) -> [f32; 2] {
    let (mut l, mut r) = ([0.0f32; 4], [0.0f32; 4]);
    for (t, s) in taps.as_chunks::<4>().0.iter().zip(stereo.as_chunks::<8>().0) {
        for i in 0..4 {
            l[i] += t[i] * s[i * 2];
            r[i] += t[i] * s[i * 2 + 1];
        }
    }
    let done = taps.len() / 4 * 4;
    for (i, t) in taps.iter().enumerate().skip(done) {
        l[0] += t * stereo[i * 2];
        r[0] += t * stereo[i * 2 + 1];
    }
    [l.iter().sum(), r.iter().sum()]
}

#[derive(Default)]
struct Shared {
    media: Mutex<Arc<HashMap<MediaId, PathBuf>>>,
    failed: Mutex<HashSet<PathBuf>>,
    errors: Mutex<Vec<(MediaId, String)>>,
}

/// Sound of all the media of a project. Reading decodes on the spot, so it belongs in a mixing thread.
///
/// A clone shares the list of media but has its own open files: one for playback, another for export, one to control both.
#[derive(Default)]
pub struct AudioServer {
    shared: Arc<Shared>,
    readers: HashMap<PathBuf, (AudioReader, u64)>,
    clock: u64,
}
impl Clone for AudioServer {
    fn clone(&self) -> Self {
        Self { shared: self.shared.clone(), ..Self::default() }
    }
}

impl AudioServer {
    /// A server with no files yet.
    pub fn new() -> Self {
        Self::default()
    }
    /// Files that can be asked for. Never waits for a reading in progress.
    pub fn set_media(&self, items: &[MediaItem]) {
        let map: HashMap<_, _> = items
            .iter()
            .filter(|m| m.info.has_audio && matches!(m.kind, MediaKind::Video | MediaKind::Audio))
            .map(|m| (m.id, m.path.clone()))
            .collect();
        // A file that left the list and came back deserves another try.
        self.shared.failed.lock().retain(|p| map.values().any(|x| x == p));
        *self.shared.media.lock() = Arc::new(map);
    }
    /// Problems found since the last call. Each file is reported once.
    pub fn take_errors(&self) -> Vec<(MediaId, String)> {
        std::mem::take(&mut self.shared.errors.lock())
    }

    fn try_read(&mut self, path: &Path, start: i64, rate: u32, out: &mut [f32]) -> Result<()> {
        self.clock += 1;
        if !self.readers.contains_key(path) {
            let r = AudioReader::open(path)?;
            if self.readers.len() >= KEPT_READERS
                && let Some(old) = self.readers.iter().min_by_key(|(_, r)| r.1).map(|(p, _)| p.clone())
            {
                self.readers.remove(&old);
            }
            self.readers.insert(path.into(), (r, 0));
        }
        let Some((r, used)) = self.readers.get_mut(path) else { return Ok(()) };
        *used = self.clock;
        r.read(start, rate, out)
    }
}
impl AudioSource for AudioServer {
    fn read(&mut self, media: MediaId, start: i64, rate: u32, out: &mut [f32]) -> bool {
        out.fill(0.0);
        let list = self.shared.media.lock().clone();
        let Some(path) = list.get(&media) else { return false };
        if self.shared.failed.lock().contains(path) {
            return false;
        }
        match self.try_read(path, start, rate, out) {
            Ok(()) => true,
            Err(e) => {
                out.fill(0.0);
                self.readers.remove(path);
                if self.shared.failed.lock().insert(path.clone()) {
                    self.shared.errors.lock().push((media, format!("{e:#}")));
                }
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resampling_keeps_tones_and_removes_what_does_not_fit() {
        for (from, to, hz, want) in [
            (44_100, 48_000, 1_000.0, 1.0),
            (44_100, 48_000, 18_000.0, 1.0),
            (48_000, 44_100, 23_500.0, 0.0),
            (8_000, 48_000, 3_000.0, 1.0),
            (96_000, 48_000, 10_000.0, 1.0),
            (96_000, 48_000, 30_000.0, 0.0),
        ] {
            let k = Kernel::new(from, to);
            let tone = |n: i64, r: u32| (std::f64::consts::TAU * hz * n as f64 / r as f64).sin() as f32;
            let mut worst = 0.0f32;
            for n in 5000..5400 {
                let (base, phase) = k.place(n);
                let taps = k.half as usize * 2;
                let src: Vec<f32> =
                    (base - k.half + 1..=base + k.half).flat_map(|i| [tone(i, from), 0.5]).collect();
                let [l, r] = dot(&k.taps[phase * taps..][..taps], &src);
                worst = worst.max((l - want * tone(n, to)).abs());
                assert!((r - 0.5).abs() < 1e-5);
            }
            assert!(worst < 2e-3, "{from} -> {to}, {hz} Hz: {worst}");
        }
    }
}
