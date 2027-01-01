//! Background decoding for many files at once, with a cache of limited size.
//!
//! Each place where a file is being played is a *lane*: a position that moves and a few frames wanted ahead of it. Two
//! clips of the same file make two lanes, each with its own open reader, so they do not fight over one. Asking far from
//! every lane starts a new one and, when there are too many, drops the oldest and stops its decoding half way: that is
//! what keeps scrubbing responsive.
use crate::{picture, still, video::VideoReader};
use anyhow::{Result, anyhow};
use parking_lot::{Condvar, Mutex};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::Arc,
    thread::JoinHandle,
    time::{Duration, Instant},
};
use ve_core::{
    FrameSource, MediaId, MediaItem, MediaKind, Time, VideoFrame,
    frame::{Pixels, Plane},
};

/// Places of one file that are attended at once.
const LANES: usize = 4;
/// Readers of one file, and of all of them.
const READERS_PER_FILE: usize = 4;
const READERS: usize = 16;
/// Time in one place after which it is worth preparing to play from there.
const REST: Duration = Duration::from_millis(250);
/// Largest side of a picture that every graphics card takes.
const LARGEST_IMAGE: u32 = 8192;

/// Settings of a [`FrameServer`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FrameServerOptions {
    /// Memory for decoded frames. At least the newest frame is always kept.
    pub cache_bytes: usize,
    /// Files decoded at the same time.
    pub workers: usize,
    /// Try the graphics card first.
    pub hardware: bool,
}
impl Default for FrameServerOptions {
    fn default() -> Self {
        Self { cache_bytes: 768 << 20, workers: cores().clamp(2, 6), hardware: false }
    }
}
fn cores() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get())
}

/// Answer that never waits.
#[derive(Clone, Debug)]
pub enum FrameResult {
    /// The frame shown at that instant.
    Exact(Arc<VideoFrame>),
    /// The right one is on its way; this is the closest already decoded.
    Stale(Arc<VideoFrame>),
    /// On its way, and there is nothing to show meanwhile.
    Pending,
    /// There is no picture and there will not be: unknown media, without image, or a file that failed.
    Nothing,
}
impl FrameResult {
    /// Best picture available.
    pub fn frame(self) -> Option<Arc<VideoFrame>> {
        match self {
            Self::Exact(f) | Self::Stale(f) => Some(f),
            _ => None,
        }
    }
    /// Whether asking again soon will give something better.
    pub fn is_pending(&self) -> bool {
        matches!(self, Self::Stale(_) | Self::Pending)
    }
}

type FileId = u64;

struct Media {
    file: FileId,
    /// What was shown before switching between proxy and original, to have something while the new file opens.
    before: Option<FileId>,
    /// The file itself, when `file` is its proxy.
    original: Option<PathBuf>,
}
struct Entry {
    frame: Arc<VideoFrame>,
    end: Time,
    used: u64,
}
struct Lane {
    id: u64,
    t: Time,
    /// Speed and direction of playback. 0 when still.
    rate: f64,
    asked: u64,
    at: Instant,
    busy: bool,
    /// A caller is blocked on it: it cannot be moved or dropped.
    waited: bool,
}
struct Idle {
    reader: Box<VideoReader>,
    used: u64,
}
struct File {
    path: PathBuf,
    image: bool,
    frames: BTreeMap<Time, Entry>,
    lanes: Vec<Lane>,
    idle: Vec<Idle>,
    /// Readers in use by a worker.
    busy: usize,
    failed: Option<String>,
}
struct Waiter {
    id: u64,
    file: FileId,
    t: Time,
    got: Option<Arc<VideoFrame>>,
}

#[derive(Default)]
struct State {
    media: HashMap<MediaId, Media>,
    files: HashMap<FileId, File>,
    waiters: Vec<Waiter>,
    errors: Vec<(MediaId, String)>,
    bytes: usize,
    clock: u64,
    stop: bool,
}
struct Shared {
    state: Mutex<State>,
    work: Condvar,
    done: Condvar,
    options: FrameServerOptions,
}

/// Something for a worker to do.
struct Job {
    file: FileId,
    lane: u64,
    path: PathBuf,
    image: bool,
    t: Time,
    keep: Time,
    reader: Option<Box<VideoReader>>,
}

impl File {
    fn at(&self, t: Time) -> Option<(Time, &Entry)> {
        self.frames.range(..=t).next_back().filter(|(_, e)| e.end > t).map(|(p, e)| (*p, e))
    }
    fn nearest(&self, t: Time) -> Option<Arc<VideoFrame>> {
        let (a, b) = (self.frames.range(..=t).next_back(), self.frames.range(t..).next());
        let near = match (a, b) {
            (Some(a), Some(b)) => {
                if t - *a.0 <= *b.0 - t {
                    a
                } else {
                    b
                }
            }
            (a, b) => a.or(b)?,
        };
        Some(near.1.frame.clone())
    }
    /// Size and length of a typical frame of this file.
    fn typical(&self) -> (usize, Time) {
        let Some(e) = self.frames.values().next_back() else { return (8 << 20, Time::from_millis(40)) };
        let length = self
            .frames
            .iter()
            .take(3)
            .filter(|(_, e)| e.end < Time::MAX)
            .map(|(p, e)| e.end - *p)
            .min()
            .unwrap_or(Time::from_millis(40));
        (picture::bytes(&e.frame).max(1), length.max(Time::from_millis(1)))
    }
}

impl State {
    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    fn file_for(&mut self, path: &Path, image: bool) -> FileId {
        if let Some((id, _)) = self.files.iter().find(|(_, f)| f.path == path) {
            return *id;
        }
        let id = self.tick();
        self.files.insert(
            id,
            File {
                path: path.into(),
                image,
                frames: BTreeMap::new(),
                lanes: vec![],
                idle: vec![],
                busy: 0,
                failed: None,
            },
        );
        id
    }

    fn forget_unused(&mut self) -> Vec<File> {
        let gone: Vec<_> = self
            .files
            .keys()
            .copied()
            .filter(|id| !self.media.values().any(|m| m.file == *id || m.before == Some(*id)))
            .collect();
        let files: Vec<_> = gone.iter().filter_map(|id| self.files.remove(id)).collect();
        for f in &files {
            self.bytes -= f.frames.values().map(|e| picture::bytes(&e.frame)).sum::<usize>();
        }
        files
    }

    /// Moves the nearest lane to `t`, or starts one.
    fn ask(&mut self, file: FileId, t: Time, rate: Option<f64>, waited: bool) -> Option<u64> {
        let (clock, id) = (self.tick(), self.tick());
        let f = self.files.get_mut(&file)?;
        let reach = Time::from_millis(250).scale(rate.unwrap_or(1.0).abs().clamp(1.0, 16.0));
        let near = f
            .lanes
            .iter_mut()
            .filter(|l| !l.waited && (l.t - t).abs() <= reach)
            .min_by_key(|l| (l.t - t).abs());
        if let Some(l) = near {
            let guess = if t < l.t {
                -1.0
            } else if t > l.t {
                1.0
            } else {
                l.rate
            };
            (l.rate, l.t, l.asked, l.at, l.waited) =
                (rate.unwrap_or(guess), t, clock, Instant::now(), waited);
            return Some(l.id);
        }
        if f.lanes.len() >= LANES
            && let Some(i) =
                (0..f.lanes.len()).filter(|i| !f.lanes[*i].waited).min_by_key(|i| f.lanes[*i].asked)
        {
            f.lanes.swap_remove(i);
        }
        f.lanes.push(Lane {
            id,
            t,
            rate: rate.unwrap_or(1.0),
            asked: clock,
            at: Instant::now(),
            busy: false,
            waited,
        });
        Some(id)
    }

    /// The most urgent thing that can be done now.
    fn next_job(&mut self, options: &FrameServerOptions) -> Option<Job> {
        let clock = self.tick();
        let recent = |l: &Lane| l.waited || l.at.elapsed() < Duration::from_secs(1);
        let lanes = self.files.values().flat_map(|f| &f.lanes).filter(|l| recent(l)).count().max(1);
        let share = options.cache_bytes / (lanes * 3);
        let mut best: Option<((u8, u64), FileId, usize, Time, Time)> = None;
        for (id, f) in &mut self.files {
            if f.failed.is_some() {
                continue;
            }
            if f.idle.is_empty() && f.busy >= if f.image { 1 } else { READERS_PER_FILE } {
                continue;
            }
            let (size, length) = f.typical();
            let fits = (share / size).max(1);
            let newest = f.lanes.iter().map(|l| l.asked).max().unwrap_or(0);
            for (n, l) in f.lanes.iter().enumerate() {
                if l.busy || best.as_ref().is_some_and(|b| b.0 >= (if l.waited { 3 } else { 2 }, l.asked)) {
                    continue;
                }
                // Frames wanted beyond the current one. Backwards a whole group is decoded at a time, so start earlier.
                let ahead = match l.rate {
                    r if r > 0.0 => ((0.4 * r / length.secs()) as usize).clamp(4, 32).min(fits),
                    r if r < 0.0 => (fits / 2).min(60),
                    // Still: enough to begin to play without a stop, but only after resting there. Before, the next jump
                    // would have to share the processor.
                    _ if l.asked == newest && l.at.elapsed() >= REST => 10.min(fits),
                    _ => 2.min(fits),
                };
                let (mut t, mut missing) = (l.t, None);
                for i in 0..=if recent(l) { ahead } else { 0 } {
                    let Some((start, e)) = f.frames.range_mut(..=t).next_back().filter(|(_, e)| e.end > t)
                    else {
                        missing = Some((i, t));
                        break;
                    };
                    // Frames in use are the last to be thrown away.
                    e.used = clock;
                    if l.rate >= 0.0 {
                        t = e.end;
                        if t >= Time::MAX {
                            break;
                        }
                    } else {
                        t = Time(start.0 - 1);
                        if t < Time::ZERO {
                            break;
                        }
                    }
                }
                let Some((i, t)) = missing else { continue };
                let urgency = match i {
                    0 if l.waited => 3,
                    0 => 2,
                    _ => 1,
                };
                // Frames met on the way that will be useful: everything that fits going backwards, a few when still.
                let keep = if l.rate < 0.0 {
                    fits
                } else if l.rate == 0.0 {
                    6.min(fits)
                } else {
                    0
                };
                if best.as_ref().is_none_or(|b| b.0 < (urgency, l.asked)) {
                    best = Some(((urgency, l.asked), *id, n, t, length * keep as i64));
                }
            }
        }
        let (_, file, n, t, keep) = best?;
        let f = self.files.get_mut(&file)?;
        let lane = f.lanes[n].id;
        // The reader that is just behind, or one that nobody else is using, or a new one, or the least used.
        let two = Time::from_secs(2.0);
        let close = |r: &Idle| {
            let p = r.reader.position();
            (p <= t && t - p < two).then(|| t - p)
        };
        let claimed = |r: &Idle| {
            f.lanes.iter().any(|l| l.id != lane && recent(l) && (l.t - r.reader.position()).abs() < two)
        };
        let pick = (0..f.idle.len())
            .filter(|i| close(&f.idle[*i]).is_some())
            .min_by_key(|i| close(&f.idle[*i]))
            .or_else(|| (0..f.idle.len()).find(|i| !claimed(&f.idle[*i])))
            .or_else(|| {
                if f.idle.len() + f.busy < READERS_PER_FILE {
                    None
                } else {
                    (0..f.idle.len()).min_by_key(|i| f.idle[*i].used)
                }
            });
        let reader = pick.map(|i| f.idle.swap_remove(i).reader);
        f.busy += 1;
        f.lanes[n].busy = true;
        Some(Job { file, lane, path: f.path.clone(), image: f.image, t, keep, reader })
    }

    fn insert(&mut self, file: FileId, frame: &Arc<VideoFrame>, end: Time, limit: usize) {
        for w in &mut self.waiters {
            if w.file == file && frame.pts <= w.t && w.t < end {
                w.got = Some(frame.clone());
            }
        }
        let used = self.tick();
        let Some(f) = self.files.get_mut(&file) else { return };
        self.bytes += picture::bytes(frame);
        if let Some(old) = f.frames.insert(frame.pts, Entry { frame: frame.clone(), end, used }) {
            self.bytes -= picture::bytes(&old.frame);
        }
        while self.bytes > limit {
            let oldest =
                self.files.iter().flat_map(|(id, f)| f.frames.iter().map(|(p, e)| (e.used, *id, *p))).min();
            let Some((_, id, p)) = oldest.filter(|o| o.0 != used) else { break };
            if let Some(e) = self.files.get_mut(&id).and_then(|f| f.frames.remove(&p)) {
                self.bytes -= picture::bytes(&e.frame);
            }
        }
    }

    /// Marks a file as unreadable, or goes back to the original if it was a proxy.
    fn fail(&mut self, file: FileId, error: String) {
        let users: Vec<MediaId> =
            self.media.iter().filter(|(_, m)| m.file == file).map(|(id, _)| *id).collect();
        let Some(f) = self.files.get_mut(&file) else { return };
        if f.failed.is_some() {
            return;
        }
        f.failed = Some(error.clone());
        for id in users {
            let original = self.media.get_mut(&id).and_then(|m| m.original.take());
            match original {
                Some(p) => {
                    log::warn!("el proxy no se puede leer, se usa el original: {error}");
                    let o = self.file_for(&p, false);
                    if let Some(m) = self.media.get_mut(&id) {
                        m.file = o;
                    }
                }
                None => self.errors.push((id, error.clone())),
            }
        }
    }
}

/// Decodes the pictures of a whole project in the background. Every method can be called from any thread.
pub struct FrameServer {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

impl FrameServer {
    /// Starts the decoding threads, which sleep until something is asked for.
    pub fn new(options: FrameServerOptions) -> Self {
        let shared =
            Arc::new(Shared { state: Mutex::default(), work: Condvar::new(), done: Condvar::new(), options });
        let threads = (0..options.workers.max(1))
            .filter_map(|i| {
                let s = shared.clone();
                std::thread::Builder::new()
                    .name(format!("decodificador {i}"))
                    .spawn(move || work(&s))
                    .map_err(|e| log::error!("no se pudo crear un hilo: {e}"))
                    .ok()
            })
            .collect();
        Self { shared, threads }
    }

    /// Media that can be asked for. Cheap when nothing changed. With `use_proxies`, light copies are read when they exist.
    pub fn set_media(&self, items: &[MediaItem], use_proxies: bool) {
        // The disk is looked at before taking the lock.
        let wanted: Vec<_> = items
            .iter()
            .filter(|m| matches!(m.kind, MediaKind::Video | MediaKind::Image))
            .map(|m| {
                (m, m.proxy.as_ref().filter(|p| use_proxies && m.kind == MediaKind::Video && p.exists()))
            })
            .collect();
        let mut s = self.shared.state.lock();
        let mut old = std::mem::take(&mut s.media);
        for (m, proxy) in wanted {
            let before = old.remove(&m.id);
            let image = m.kind == MediaKind::Image;
            let mut file = s.file_for(proxy.unwrap_or(&m.path), image);
            let mut original = proxy.map(|_| m.path.clone());
            if original.is_some() && s.files.get(&file).is_some_and(|f| f.failed.is_some()) {
                file = s.file_for(&m.path, image);
                original = None;
            }
            let before = before.and_then(|b| if b.file == file { b.before } else { Some(b.file) });
            s.media.insert(m.id, Media { file, before, original });
        }
        let gone = s.forget_unused();
        drop(s);
        // Closing files may take a while.
        drop(gone);
        self.shared.done.notify_all();
    }

    /// Announces that the frame at `t` is going to be needed, without waiting. `rate` is the speed of playback: 1 normal,
    /// negative backwards, 0 still; frames are prepared in that direction.
    pub fn request(&self, media: MediaId, t: Time, rate: f64) {
        let t = t.max(Time::ZERO);
        let mut s = self.shared.state.lock();
        let Some(file) = s.media.get(&media).map(|m| m.file) else { return };
        s.ask(file, t, Some(rate), false);
        drop(s);
        self.shared.work.notify_one();
    }

    /// What can be shown right now for `t`.
    pub fn try_frame(&self, media: MediaId, t: Time) -> FrameResult {
        let t = t.max(Time::ZERO);
        let mut s = self.shared.state.lock();
        let clock = s.tick();
        let Some((file, before)) = s.media.get(&media).map(|m| (m.file, m.before)) else {
            return FrameResult::Nothing;
        };
        let Some(f) = s.files.get_mut(&file) else { return FrameResult::Nothing };
        if let Some((_, e)) = f.frames.range_mut(..=t).next_back().filter(|(_, e)| e.end > t) {
            e.used = clock;
            let frame = e.frame.clone();
            if let Some(m) = s.media.get_mut(&media) {
                m.before = None;
            }
            return FrameResult::Exact(frame);
        }
        if f.failed.is_some() {
            return FrameResult::Nothing;
        }
        match f.nearest(t).or_else(|| s.files.get(&before?)?.nearest(t)) {
            Some(f) => FrameResult::Stale(f),
            None => FrameResult::Pending,
        }
    }

    /// The answer for `t` will not change for now. Keeps the request alive.
    pub fn is_coming(&self, media: MediaId, t: Time, rate: f64) -> bool {
        let pending = self.try_frame(media, t).is_pending();
        if pending {
            self.request(media, t, rate);
        }
        pending
    }

    /// Waits for the exact frame. The following ones are prepared meanwhile, in the direction of the last calls.
    pub fn frame_blocking(&self, media: MediaId, t: Time) -> Result<Arc<VideoFrame>> {
        let t = t.max(Time::ZERO);
        let mut s = self.shared.state.lock();
        loop {
            let file =
                s.media.get(&media).map(|m| m.file).ok_or_else(|| anyhow!("este medio no tiene imagen"))?;
            let f = s.files.get(&file).ok_or_else(|| anyhow!("este medio no tiene imagen"))?;
            if let Some(e) = &f.failed {
                return Err(anyhow!("{e}"));
            }
            let ready = f.at(t).map(|(_, e)| e.frame.clone());
            if let Some(frame) = ready {
                s.ask(file, t, None, false);
                drop(s);
                self.shared.work.notify_one();
                return Ok(frame);
            }
            let lane = s.ask(file, t, None, true);
            let id = s.tick();
            s.waiters.push(Waiter { id, file, t, got: None });
            self.shared.work.notify_one();
            let got = loop {
                self.shared.done.wait(&mut s);
                let got = s.waiters.iter().find(|w| w.id == id).and_then(|w| w.got.clone());
                // The list of media may change, or the file fail, while waiting.
                let alive = s.media.get(&media).is_some_and(|m| m.file == file)
                    && s.files.get(&file).is_some_and(|f| f.failed.is_none());
                if got.is_some() || !alive || s.stop {
                    break got;
                }
            };
            s.waiters.retain(|w| w.id != id);
            if let Some(l) =
                s.files.get_mut(&file).and_then(|f| f.lanes.iter_mut().find(|l| Some(l.id) == lane))
            {
                l.waited = false;
            }
            if let Some(f) = got {
                return Ok(f);
            }
        }
    }

    /// Problems found since the last call. Each file is reported once and is not tried again until it leaves the list or
    /// [`FrameServer::reload`] is called.
    pub fn take_errors(&self) -> Vec<(MediaId, String)> {
        std::mem::take(&mut self.shared.state.lock().errors)
    }

    /// Forgets what is known of a file, because it changed or is available again.
    pub fn reload(&self, media: MediaId) {
        let mut s = self.shared.state.lock();
        let Some(id) = s.media.get(&media).map(|m| m.file) else { return };
        let Some(f) = s.files.remove(&id) else { return };
        s.bytes -= f.frames.values().map(|e| picture::bytes(&e.frame)).sum::<usize>();
        let new = s.file_for(&f.path, f.image);
        for m in s.media.values_mut() {
            if m.file == id {
                m.file = new;
            }
        }
        drop(s);
        drop(f);
        self.shared.done.notify_all();
    }

    /// Memory taken by the frames kept.
    pub fn cached_bytes(&self) -> usize {
        self.shared.state.lock().bytes
    }
}
impl Drop for FrameServer {
    fn drop(&mut self) {
        self.shared.state.lock().stop = true;
        self.shared.work.notify_all();
        self.shared.done.notify_all();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

fn work(shared: &Shared) {
    let options = &shared.options;
    loop {
        let job = {
            let mut s = shared.state.lock();
            loop {
                if s.stop {
                    return;
                }
                if let Some(j) = s.next_job(options) {
                    break j;
                }
                // Someone who has just stopped may be about to play: look again when the rest is over.
                let stopped = |l: &Lane| l.rate == 0.0 && l.at.elapsed() < REST;
                if s.files.values().flat_map(|f| &f.lanes).any(stopped) {
                    shared.work.wait_for(&mut s, REST);
                } else {
                    shared.work.wait(&mut s);
                }
            }
        };
        // There may be more to do for the others.
        shared.work.notify_one();
        let (file, lane) = (job.file, job.lane);
        let result = if job.image {
            image(&job.path).map(|f| {
                shared.state.lock().insert(file, &Arc::new(f), Time::MAX, options.cache_bytes);
                None
            })
        } else {
            decode(shared, job).map(Some)
        };
        let mut s = shared.state.lock();
        let mut closed = vec![];
        if let Some(f) = s.files.get_mut(&file) {
            f.busy -= 1;
            if let Some(l) = f.lanes.iter_mut().find(|l| l.id == lane) {
                l.busy = false;
            }
        }
        match result {
            Ok(Some(reader)) => {
                let used = s.tick();
                match s.files.get_mut(&file) {
                    Some(f) => f.idle.push(Idle { reader, used }),
                    None => closed.push(reader),
                }
                while s.files.values().map(|f| f.idle.len() + f.busy).sum::<usize>() > READERS {
                    let oldest = s
                        .files
                        .iter()
                        .flat_map(|(id, f)| f.idle.iter().enumerate().map(|(i, r)| (r.used, *id, i)))
                        .min();
                    let Some((_, id, i)) = oldest else { break };
                    if let Some(f) = s.files.get_mut(&id) {
                        closed.push(f.idle.swap_remove(i).reader);
                    }
                }
            }
            Ok(None) => {}
            Err(e) => s.fail(file, format!("{e:#}")),
        }
        drop(s);
        drop(closed);
        shared.done.notify_all();
        shared.work.notify_one();
    }
}

/// Decodes until the frame wanted, storing what is found on the way. Gives the reader back.
fn decode(shared: &Shared, job: Job) -> Result<Box<VideoReader>> {
    let Job { file, lane, path, t, keep, reader, .. } = job;
    let options = &shared.options;
    // Only what is needed to go on: the frames live in the cache of the server.
    let open = || VideoReader::open_with(&path, options.hardware, cores().clamp(2, 8), 1).map(Box::new);
    let used = reader.is_some();
    let mut reader = match reader {
        Some(r) => r,
        None => open()?,
    };
    let mut wanted = |got: Option<(&Arc<VideoFrame>, Time)>| {
        let mut s = shared.state.lock();
        if let Some((f, end)) = got {
            s.insert(file, f, end, options.cache_bytes);
        }
        let go = !s.stop && s.files.get(&file).is_some_and(|f| f.lanes.iter().any(|l| l.id == lane));
        drop(s);
        if got.is_some() {
            shared.done.notify_all();
        }
        go
    };
    let found = match reader.search(t, keep, &mut wanted) {
        // It may be the fault of the state of that reader: a new one decides.
        Err(e) if used => {
            log::debug!("se reabre el archivo: {e:#}");
            reader = open()?;
            reader.search(t, keep, &mut wanted)?
        }
        r => r?,
    };
    // The reader may have had it already, and then `wanted` was never called.
    if let Some(f) = found {
        let end = reader.end_of(&f);
        shared.state.lock().insert(file, &f, end, options.cache_bytes);
    }
    Ok(reader)
}

fn image(path: &Path) -> Result<VideoFrame> {
    let f = still::load_image(path)?;
    let side = f.width.max(f.height);
    if side <= LARGEST_IMAGE {
        return Ok(f);
    }
    let (width, height, data) = picture::small(
        &f,
        (f.height as u64 * LARGEST_IMAGE as u64 / side as u64).max(1) as u32,
        &mut Default::default(),
    )?;
    Ok(VideoFrame {
        width,
        height,
        pixels: Pixels::Rgba8(Plane { data, stride: width as usize * 4, width, height }),
        ..f
    })
}

/// Pictures for export: waits for each exact frame. A file that fails gives nothing and its error is in the server.
pub struct BlockingFrames(pub Arc<FrameServer>);
impl FrameSource for BlockingFrames {
    fn frame(&mut self, media: MediaId, t: Time) -> Option<Arc<VideoFrame>> {
        self.0.frame_blocking(media, t).ok()
    }
}

/// Pictures for the preview: gives the best one available and orders what is missing.
pub struct RealtimeFrames {
    /// Where they come from.
    pub server: Arc<FrameServer>,
    /// Speed of playback, see [`FrameServer::request`].
    pub rate: f64,
    /// Set when some frame given was not the right one yet. The owner clears it before each picture.
    pub pending: bool,
    /// Which ones were not.
    pub missing: Vec<(MediaId, Time)>,
    /// How old is the oldest of the ones given in their place.
    pub behind: Time,
}
impl RealtimeFrames {
    /// Nothing pending yet.
    pub fn new(server: Arc<FrameServer>, rate: f64) -> Self {
        Self { server, rate, pending: false, missing: vec![], behind: Time::ZERO }
    }
}
impl FrameSource for RealtimeFrames {
    fn frame(&mut self, media: MediaId, t: Time) -> Option<Arc<VideoFrame>> {
        self.server.request(media, t, self.rate);
        let r = self.server.try_frame(media, t);
        if r.is_pending() {
            self.pending = true;
            self.missing.push((media, t));
        }
        let pending = r.is_pending();
        let f = r.frame();
        if let Some(f) = f.as_ref().filter(|_| pending) {
            self.behind = self.behind.max((t - f.pts).abs());
        }
        f
    }
}
