//! Frame exact reading of video files.
use crate::{
    av::{self, Codec, Frame, Input, Packet, Step, Stream},
    errors::quoted,
    picture::{self, Converter, Look},
};
use anyhow::{Context, Result, bail};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::Arc,
};
use ve_core::{FrameRate, Time, VideoFrame};

/// How to open a video.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ReaderOptions {
    /// Decode with VideoToolbox (macOS) or VAAPI (Linux). Whenever that is not possible software is used instead.
    pub hardware: bool,
}

/// Frames kept by a reader used on its own.
const KEEP_BYTES: usize = 256 << 20;

/// Rate of a track. Usual rates measured with small errors (phones, millisecond containers) become exact.
pub(crate) fn frame_rate(s: Stream) -> FrameRate {
    let ok =
        |r: av::AVRational| r.num > 0 && r.den > 0 && (0.01..1000.0).contains(&(r.num as f64 / r.den as f64));
    let (avg, base) = (s.0.avg_frame_rate, s.0.r_frame_rate);
    let r = if ok(avg) {
        avg
    } else if ok(base) {
        base
    } else {
        return FrameRate::default();
    };
    let v = r.num as f64 / r.den as f64;
    let usual = [
        FrameRate::FPS_23_976,
        FrameRate::FPS_24,
        FrameRate::FPS_25,
        FrameRate::FPS_29_97,
        FrameRate::FPS_30,
        FrameRate { num: 48, den: 1 },
        FrameRate { num: 50, den: 1 },
        FrameRate::FPS_59_94,
        FrameRate::FPS_60,
        FrameRate { num: 120_000, den: 1001 },
        FrameRate { num: 120, den: 1 },
    ];
    let near = usual
        .into_iter()
        .min_by(|a, b| (a.as_f64() - v).abs().total_cmp(&(b.as_f64() - v).abs()))
        .unwrap_or_default();
    if (near.as_f64() - v).abs() / v < 0.0007 {
        return near;
    }
    if r.num < 1_000_000 {
        FrameRate { num: r.num as u32, den: r.den as u32 }
    } else {
        FrameRate::from_f64(v)
    }
}

enum Walk {
    Done(Option<Arc<VideoFrame>>),
    /// A picture that was left out is needed.
    Gap,
}
struct Decoded {
    frame: Frame,
    pts: Time,
}

/// Reads the frames of a video at any instant.
pub struct VideoReader {
    path: PathBuf,
    input: Input,
    stream: usize,
    codec: Codec,
    converter: Converter,
    look: Look,
    time_base: av::AVRational,
    /// Grid used to undo the rounding of containers that only store milliseconds.
    grid: Option<FrameRate>,
    frame_duration: Time,
    threads: usize,
    hardware: bool,
    /// Instant of the first frame in the clock of the file.
    origin: Time,
    packet: Packet,
    /// `packet` was refused and has to be offered again.
    pending: bool,
    finished: bool,
    last_dts: i64,
    last_pts: Option<Time>,
    /// Pictures before this instant are only decoded if others are built on them.
    hurry: Time,
    /// Instant of the last picture left out for that reason since the last jump.
    skipped: Option<Time>,
    /// Frame after the last one of `held`. A frame is only handed over once its successor is known.
    next: Option<Decoded>,
    /// Consecutive frames already converted.
    held: VecDeque<Arc<VideoFrame>>,
    held_bytes: usize,
    budget: usize,
}

/// Called after each decoded frame with it (unless it was skipped) and the instant when the following one starts.
/// Returning false stops the search.
pub(crate) type Sink<'a> = &'a mut dyn FnMut(Option<(&Arc<VideoFrame>, Time)>) -> bool;

impl VideoReader {
    /// Opens the main video track and decodes its first frame.
    pub fn open(path: &Path, options: ReaderOptions) -> Result<Self> {
        Self::open_with(path, options.hardware, 0, KEEP_BYTES)
    }

    /// `threads` of the decoder (0: as many as cores) and bytes of decoded frames to keep.
    pub(crate) fn open_with(path: &Path, hardware: bool, threads: usize, budget: usize) -> Result<Self> {
        let open = |hardware| Self::start(path, hardware, threads, budget);
        let r = if hardware {
            open(true).or_else(|e| {
                log::info!("{}: sin decodificación por hardware ({e:#})", path.display());
                open(false)
            })
        } else {
            open(false)
        };
        r.with_context(|| format!("no se pudo abrir el video {}", quoted(path)))
    }

    fn start(path: &Path, hardware: bool, threads: usize, budget: usize) -> Result<Self> {
        let mut input = Input::open(path, false)?;
        let stream = input.video().context("el archivo no contiene video")?;
        input.select(&[stream]);
        let s = input.stream(stream).context("el archivo no contiene video")?;
        let codec = Codec::decoder(s, threads, hardware)?;
        let (time_base, rate) = (s.0.time_base, frame_rate(s));
        let mut r = Self {
            path: path.into(),
            stream,
            codec,
            converter: Converter::default(),
            look: Look { quarter_turns: s.quarter_turns(), pixel_aspect: s.pixel_aspect() },
            time_base,
            grid: None,
            frame_duration: rate.frame_duration(),
            threads,
            hardware,
            origin: Time::ZERO,
            packet: Packet::new()?,
            pending: false,
            finished: false,
            last_dts: i64::MIN,
            last_pts: None,
            hurry: Time::ZERO,
            skipped: None,
            next: None,
            held: VecDeque::new(),
            held_bytes: 0,
            budget,
            input,
        };
        let first = r.decode()?.context("el video no tiene ningún cuadro que se pueda leer")?;
        // Set after the first frame, whose own time is the origin and must not be moved.
        r.grid = (time_base.num as i64 * 10_000 > time_base.den as i64).then_some(rate);
        r.origin = first.pts;
        r.last_pts = Some(Time::ZERO);
        r.next = Some(Decoded { pts: Time::ZERO, ..first });
        Ok(r)
    }

    /// Instant of the first frame in the clock of the file, which the sound shares.
    pub(crate) fn origin(&self) -> Time {
        self.origin
    }
    /// True while the graphics card is decoding.
    pub fn uses_hardware(&self) -> bool {
        self.hardware
    }
    /// Instant being decoded.
    pub(crate) fn position(&self) -> Time {
        self.held.back().map(|f| f.pts).or(self.next.as_ref().map(|n| n.pts)).unwrap_or_default()
    }

    /// Frame on screen at `t`: the last one that starts at or before it. Times outside the video give its first or last frame.
    pub fn frame_at(&mut self, t: Time) -> Result<Arc<VideoFrame>> {
        let size = self.held.back().map_or(8 << 20, |f| picture::bytes(f)).max(1);
        let keep = self.frame_duration * (self.budget / size).min(100_000) as i64;
        self.search(t, keep, &mut |_| true)?.context("no se pudo leer el cuadro")
    }

    /// Same, converting also the frames up to `keep` before `t` found on the way, and giving each one to `sink`.
    /// `None` when `sink` asked to stop.
    pub(crate) fn search(&mut self, t: Time, keep: Time, sink: Sink) -> Result<Option<Arc<VideoFrame>>> {
        match self.try_search(t, keep, sink) {
            Err(e) if self.hardware => {
                log::info!("{}: se pasa a decodificar por software ({e:#})", self.path.display());
                *self = Self::start(&self.path, false, self.threads, self.budget)?;
                self.try_search(t, keep, sink)
            }
            r => r,
        }
        .with_context(|| format!("error al leer {}", quoted(&self.path)))
    }

    fn try_search(&mut self, t: Time, keep: Time, sink: Sink) -> Result<Option<Arc<VideoFrame>>> {
        let t = t.max(Time::ZERO);
        if let Some(f) = self.find(t) {
            return Ok(Some(f));
        }
        // Half of the frames of a usual video are not needed by any other. On the way to a distant one they are not decoded.
        // The margin is for the frame wanted itself, which starts before `t`.
        let margin = (self.frame_duration * 4).max(Time::from_millis(100));
        self.hurry = t - keep - margin;
        let r = self.walk(t, keep, sink);
        self.hurry = Time::ZERO;
        match r? {
            Walk::Done(f) => Ok(f),
            // A frame lasted longer than the margin, so something left out was needed after all.
            Walk::Gap => {
                self.reset();
                match self.walk(t, keep, sink)? {
                    Walk::Done(f) => Ok(f),
                    Walk::Gap => bail!("los cuadros no están en orden"),
                }
            }
        }
    }

    fn walk(&mut self, t: Time, keep: Time, sink: Sink) -> Result<Walk> {
        if self.must_jump(t) && !self.jump(t, sink)? {
            return Ok(Walk::Done(None));
        }
        loop {
            if let Some(f) = self.find(t) {
                return Ok(Walk::Done(Some(f)));
            }
            let Some(n) = self.next.take() else {
                // The end: nothing newer exists. Empty only if the file cannot be read any more.
                return self
                    .held
                    .back()
                    .cloned()
                    .map(|f| Walk::Done(Some(f)))
                    .context("no queda ningún cuadro que se pueda leer");
            };
            self.next = self.decode()?;
            let end = self.next.as_ref().map_or(Time::MAX, |n| n.pts);
            let go = if end <= t - keep {
                self.forget();
                sink(None)
            } else if self.skipped.is_some_and(|s| s > n.pts) {
                return Ok(Walk::Gap);
            } else {
                let downloaded =
                    if self.codec.is_hardware(&n.frame) { Some(Codec::download(&n.frame)?) } else { None };
                let f = Arc::new(self.converter.convert(
                    downloaded.as_ref().unwrap_or(&n.frame),
                    self.look,
                    n.pts,
                )?);
                self.held_bytes += picture::bytes(&f);
                self.held.push_back(f.clone());
                while self.held_bytes > self.budget && self.held.len() > 1 {
                    if let Some(old) = self.held.pop_front() {
                        self.held_bytes -= picture::bytes(&old);
                    }
                }
                sink(Some((&f, end)))
            };
            if !go && self.find(t).is_none() {
                return Ok(Walk::Done(None));
            }
        }
    }

    /// Instant when a frame just given by `search` is replaced by the next one.
    pub(crate) fn end_of(&self, f: &VideoFrame) -> Time {
        self.held
            .iter()
            .map(|x| x.pts)
            .chain(self.next.as_ref().map(|n| n.pts))
            .find(|p| *p > f.pts)
            .unwrap_or(Time::MAX)
    }

    /// Frames one after another as they come out of the decoder, for whoever wants them all.
    pub(crate) fn next_raw(&mut self) -> Result<Option<(Frame, Time)>> {
        let n = match self.next.take() {
            Some(n) => Some(n),
            None => self.decode()?,
        };
        Ok(match n {
            Some(n) if self.codec.is_hardware(&n.frame) => Some((Codec::download(&n.frame)?, n.pts)),
            n => n.map(|n| (n.frame, n.pts)),
        })
    }
    pub(crate) fn look(&self) -> Look {
        self.look
    }
    pub(crate) fn time_base(&self) -> av::AVRational {
        self.time_base
    }

    fn forget(&mut self) {
        self.held.clear();
        self.held_bytes = 0;
    }

    fn find(&self, t: Time) -> Option<Arc<VideoFrame>> {
        let i = self.held.partition_point(|f| f.pts <= t);
        let known = i < self.held.len() || self.next.as_ref().map_or(self.finished, |n| n.pts > t);
        if i > 0 && known { self.held.get(i - 1).cloned() } else { None }
    }

    /// Whether going to `t` by decoding forward is impossible or a waste.
    fn must_jump(&self, t: Time) -> bool {
        let Some(first) = self.held.front().map(|f| f.pts).or(self.next.as_ref().map(|n| n.pts)) else {
            return true;
        };
        if t < first {
            return true;
        }
        let ahead = t - self.position();
        if self.finished && self.next.is_none() || ahead <= self.frame_duration * 8 {
            return false;
        }
        match self.input.key_before(self.stream, self.file_time(t)) {
            // Key frames between here and there make the jump cheaper.
            Some(key) => key > self.last_dts,
            None => ahead > Time::from_secs(3.0),
        }
    }
    fn file_time(&self, t: Time) -> i64 {
        av::from_time(Time(t.0 + 1) + self.origin, self.time_base)
    }

    /// Leaves in `next` a frame that starts at or before `t`. False when `sink` asked to stop.
    fn jump(&mut self, t: Time, sink: Sink) -> Result<bool> {
        let mut back = Time::ZERO;
        loop {
            let target = t - back;
            if target <= Time::ZERO {
                break;
            }
            if self.input.seek(self.stream, self.file_time(target)).is_ok() {
                self.reset();
                self.next = self.decode()?;
                if self.next.as_ref().is_some_and(|n| n.pts <= t) {
                    return Ok(true);
                }
            }
            if !sink(None) {
                self.reset();
                return Ok(false);
            }
            // Containers index by decoding time, and damaged or leading frames are not shown: the picture wanted
            // may belong to an earlier group.
            back = (back * 2).max(Time::from_secs(1.0));
        }
        if self.input.seek(self.stream, self.file_time(Time::ZERO)).is_ok() {
            self.reset();
            self.next = self.decode()?;
            if self.next.as_ref().is_some_and(|n| n.pts == Time::ZERO) {
                return Ok(true);
            }
        }
        *self = Self::start(&self.path, self.hardware, self.threads, self.budget)?;
        Ok(true)
    }

    fn reset(&mut self) {
        self.codec.flush();
        self.forget();
        self.next = None;
        (self.pending, self.finished, self.last_dts, self.last_pts) = (false, false, i64::MIN, None);
        self.skipped = None;
    }

    /// Next frame in showing order; `None` at the end.
    fn decode(&mut self) -> Result<Option<Decoded>> {
        let mut errors = 0;
        let mut frame = Frame::new()?;
        loop {
            match self.codec.receive_frame(&mut frame) {
                Ok(Step::Ready) => {
                    let pts = match frame.time() {
                        Some(ts) => self.snap(av::to_time(ts, self.time_base) - self.origin),
                        None => self.last_pts.map_or(Time::ZERO, |p| p + self.frame_duration),
                    };
                    // A frame that starts before the previous one can never be seen.
                    if self.last_pts.is_some_and(|p| pts <= p) {
                        continue;
                    }
                    self.last_pts = Some(pts);
                    return Ok(Some(Decoded { frame, pts }));
                }
                // All packets have been given and the frames held back for reordering are out.
                Ok(Step::End) => {
                    self.finished = true;
                    return Ok(None);
                }
                Ok(Step::NeedsInput) => {}
                Err(e) if self.hardware || errors > 100 => return Err(e.into()),
                Err(e) => {
                    errors += 1;
                    log::debug!("cuadro dañado: {e}");
                    continue;
                }
            }
            if !self.pending {
                loop {
                    if !self.input.read(&mut self.packet)? {
                        self.codec.send_packet(None)?;
                        break;
                    }
                    if self.packet.stream_index as usize == self.stream {
                        self.pending = true;
                        break;
                    }
                }
            }
            if self.pending {
                if let Some(d) = self.packet.dts().or(self.packet.pts()) {
                    self.last_dts = d;
                }
                let at = self.packet.pts().map(|p| av::to_time(p, self.time_base) - self.origin);
                let hurry = at.filter(|t| *t < self.hurry);
                self.codec.only_needed(hurry.is_some());
                self.skipped = self.skipped.max(hurry);
                match self.codec.send_packet(Some(&self.packet)) {
                    Ok(taken) => self.pending = !taken,
                    Err(e) if self.hardware || errors > 100 => return Err(e.into()),
                    Err(e) => {
                        errors += 1;
                        self.pending = false;
                        log::debug!("paquete dañado: {e}");
                    }
                }
            }
        }
    }

    /// Exact position of a frame whose time was rounded by the container.
    fn snap(&self, t: Time) -> Time {
        let Some(rate) = self.grid else { return t };
        let exact = t.snap_to_frame(rate);
        let unit = av::to_time(1, self.time_base);
        if (exact - t).abs() <= Time(unit.0 + unit.0 / 20) { exact } else { t }
    }
}
