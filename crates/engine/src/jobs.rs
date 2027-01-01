//! Work that must not stop the interface: analysing files, thumbnails, waveforms, proxies.
use crate::{EngineEvent, Thumb};
pub type Waker = Arc<dyn Fn() + Send + Sync>;
use crossbeam_channel::{Receiver, Sender, unbounded};
use parking_lot::{Condvar, Mutex};
use std::marker::Send;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use ve_core::*;
use ve_media::Waveform;

#[derive(Clone, PartialEq, Eq, Hash)]
struct ThumbKey {
    media: MediaId,
    t: i64,
    height: u32,
}
enum Job {
    Import(PathBuf),
    Wave(MediaId, PathBuf),
    Proxy(MediaId, PathBuf, PathBuf),
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    /// Last asked first: what is on screen now matters more than what was.
    thumbs: Vec<(ThumbKey, PathBuf)>,
    closed: bool,
}
struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
    thumbs: Mutex<HashMap<ThumbKey, Option<Arc<Thumb>>>>,
    waves: Mutex<HashMap<MediaId, Option<Arc<Waveform>>>>,
    stop: AtomicBool,
    cancelled: Mutex<HashSet<MediaId>>,
    waker: Mutex<Option<Waker>>,
}

pub struct Jobs {
    shared: Arc<Shared>,
    events: Receiver<EngineEvent>,
    tx: Sender<EngineEvent>,
    asked: HashSet<ThumbKey>,
}

const MAX_THUMBS: usize = 4000;

impl Jobs {
    pub fn new() -> Self {
        let (tx, events) = unbounded();
        let shared = Arc::new(Shared {
            queue: Mutex::default(),
            wake: Condvar::new(),
            thumbs: Mutex::default(),
            waves: Mutex::default(),
            stop: AtomicBool::new(false),
            cancelled: Mutex::default(),
            waker: Mutex::default(),
        });
        let n = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 4));
        for i in 0..n {
            let (s, tx) = (shared.clone(), tx.clone());
            // The first worker never takes proxies, so the rest keeps flowing while one is being made.
            let r = std::thread::Builder::new()
                .name(format!("trabajos-{i}"))
                .spawn(move || work(&s, &tx, n == 1 || i > 0));
            if let Err(e) = r {
                log::error!("no se pudo crear un hilo: {e}");
            }
        }
        Self { shared, events, tx, asked: HashSet::new() }
    }
    /// Everything of the old project is dropped, also what its threads are still doing: numbers of media repeat between projects.
    pub fn reset(&mut self) {
        let w = self.shared.waker.lock().take();
        *self = Self::new();
        *self.shared.waker.lock() = w;
    }
    fn push(&self, j: Job) {
        self.shared.queue.lock().jobs.push_back(j);
        self.shared.wake.notify_all();
    }
    pub fn import(&self, paths: Vec<PathBuf>) {
        for p in paths {
            self.push(Job::Import(p));
        }
    }
    pub fn proxy(&self, media: MediaId, input: PathBuf, output: PathBuf) {
        self.shared.cancelled.lock().remove(&media);
        self.push(Job::Proxy(media, input, output));
    }
    pub fn cancel_proxy(&self, media: MediaId) {
        self.shared.cancelled.lock().insert(media);
    }
    pub fn set_waker(&self, w: Waker) {
        *self.shared.waker.lock() = Some(w);
    }
    pub fn poll(&self) -> Vec<EngineEvent> {
        self.events.try_iter().collect()
    }
    pub fn send(&self, e: EngineEvent) {
        let _ = self.tx.send(e);
    }
    pub fn thumbnail(&mut self, item: &MediaItem, t: Time, height: u32) -> Option<Arc<Thumb>> {
        // Half a second of precision is enough for strips, and keeps the cache small.
        let step = Time::from_millis(500).0;
        let key = ThumbKey {
            media: item.id,
            t: if item.info.duration.0 > 0 { t.0.div_euclid(step) * step } else { 0 },
            height,
        };
        if let Some(r) = self.shared.thumbs.lock().get(&key) {
            return r.clone();
        }
        if self.asked.insert(key.clone()) {
            let mut q = self.shared.queue.lock();
            if q.thumbs.len() > 200 {
                for (k, _) in q.thumbs.drain(..100) {
                    self.asked.remove(&k);
                }
            }
            q.thumbs.push((key, item.path.clone()));
            drop(q);
            self.shared.wake.notify_one();
        }
        if self.asked.len() > MAX_THUMBS {
            self.asked.clear();
            self.shared.thumbs.lock().clear();
        }
        None
    }
    pub fn waveform(&mut self, item: &MediaItem) -> Option<Arc<Waveform>> {
        let mut w = self.shared.waves.lock();
        if let Some(r) = w.get(&item.id) {
            return r.clone();
        }
        w.insert(item.id, None);
        drop(w);
        self.push(Job::Wave(item.id, item.path.clone()));
        None
    }
    /// The file behind a media item changed (relinked).
    pub fn forget(&mut self, id: MediaId) {
        self.shared.waves.lock().remove(&id);
        self.shared.thumbs.lock().retain(|k, _| k.media != id);
        self.asked.retain(|k| k.media != id);
    }
}
impl Drop for Jobs {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.queue.lock().closed = true;
        self.shared.wake.notify_all();
    }
}

fn work(s: &Shared, tx: &Sender<EngineEvent>, proxies: bool) {
    loop {
        enum Next {
            Thumb(ThumbKey, PathBuf),
            Job(Job),
        }
        let next = {
            let mut q = s.queue.lock();
            loop {
                if q.closed {
                    return;
                }
                let i = q.jobs.iter().position(|j| proxies || !matches!(j, Job::Proxy(..)));
                // Imports first, then pictures, then the slow things.
                if let Some(i) = i
                    && matches!(q.jobs[i], Job::Import(_))
                    && let Some(j) = q.jobs.remove(i)
                {
                    break Next::Job(j);
                }
                if let Some((k, p)) = q.thumbs.pop() {
                    break Next::Thumb(k, p);
                }
                if let Some(j) = i.and_then(|i| q.jobs.remove(i)) {
                    break Next::Job(j);
                }
                s.wake.wait(&mut q);
            }
        };
        match next {
            Next::Thumb(k, path) => {
                let t = ve_media::thumbnail(&path, Time(k.t), k.height)
                    .inspect_err(|e| log::warn!("miniatura de {}: {e:#}", path.display()))
                    .ok();
                s.thumbs.lock().insert(k, t.map(Arc::new));
            }
            Next::Job(Job::Import(path)) => {
                let _ = tx.send(match ve_media::import(&path) {
                    Ok(m) => EngineEvent::Imported(m),
                    Err(e) => EngineEvent::ImportFailed { path, error: format!("{e:#}") },
                });
            }
            Next::Job(Job::Wave(id, path)) => {
                let w = ve_media::waveform(&path)
                    .inspect_err(|e| log::warn!("forma de onda de {}: {e:#}", path.display()))
                    .unwrap_or_default();
                s.waves.lock().insert(id, Some(Arc::new(w)));
            }
            Next::Job(Job::Proxy(media, input, output)) => {
                let go = || !s.stop.load(Ordering::Relaxed) && !s.cancelled.lock().contains(&media);
                // Cancelled while it was waiting: nothing to begin.
                if !go() {
                    s.cancelled.lock().remove(&media);
                    let _ = tx.send(EngineEvent::ProxyEnded { media });
                    continue;
                }
                let mut progress = |progress: f32| {
                    let on = go();
                    if on {
                        let _ = tx.send(EngineEvent::ProxyProgress { media, progress });
                    }
                    on
                };
                match ve_media::make_proxy(&input, &output, &mut progress) {
                    Ok(true) => {
                        let _ = tx.send(EngineEvent::ProxyReady { media, path: output });
                    }
                    Ok(false) => {
                        s.cancelled.lock().remove(&media);
                        let _ = tx.send(EngineEvent::ProxyEnded { media });
                    }
                    Err(e) => {
                        let _ = tx.send(EngineEvent::Warning(format!(
                            "No se pudo crear la copia ligera de {}: {e:#}",
                            input.display()
                        )));
                        let _ = tx.send(EngineEvent::ProxyEnded { media });
                    }
                }
            }
        }
        let w = s.waker.lock().clone();
        if let Some(w) = w {
            w();
        }
    }
}
