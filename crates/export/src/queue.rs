//! Exports waiting their turn in the background, one at a time.
use crate::{Cancelled, ExportSettings, Progress, Report, export};
use parking_lot::{Condvar, Mutex};
use std::{sync::Arc, thread::JoinHandle};
use ve_core::Project;
use ve_gpu::Gpu;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct JobId(u64);
#[derive(Clone, Debug)]
pub enum JobState {
    Waiting,
    Running(Option<Progress>),
    Done(Report),
    Failed(String),
    Cancelled,
}
impl JobState {
    pub fn is_over(&self) -> bool {
        matches!(self, Self::Done(_) | Self::Failed(_) | Self::Cancelled)
    }
}
#[derive(Clone, Debug)]
pub struct JobView {
    pub id: JobId,
    pub settings: ExportSettings,
    pub state: JobState,
}

struct Job {
    view: JobView,
    project: Arc<Project>,
    cancel: bool,
}
#[derive(Default)]
struct State {
    jobs: Vec<Job>,
    next: u64,
    closed: bool,
}
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    notify: Box<dyn Fn() + Send + Sync>,
}

/// The project is copied when a job is added, so editing can go on meanwhile.
pub struct ExportQueue {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl ExportQueue {
    /// `notify` is called from the worker every time something changes.
    pub fn new(gpu: Gpu, notify: impl Fn() + Send + Sync + 'static) -> Self {
        let shared =
            Arc::new(Shared { state: Mutex::default(), wake: Condvar::new(), notify: Box::new(notify) });
        let s = shared.clone();
        let thread = std::thread::Builder::new()
            .name("exportar".into())
            .spawn(move || run(&s, &gpu))
            .inspect_err(|e| log::error!("no se pudo crear el hilo de exportar: {e}"))
            .ok();
        Self { shared, thread }
    }
    pub fn add(&self, project: Arc<Project>, settings: ExportSettings) -> JobId {
        let mut s = self.shared.state.lock();
        s.next += 1;
        let id = JobId(s.next);
        s.jobs.push(Job { view: JobView { id, settings, state: JobState::Waiting }, project, cancel: false });
        self.shared.wake.notify_all();
        id
    }
    pub fn cancel(&self, id: JobId) {
        let mut s = self.shared.state.lock();
        if let Some(j) = s.jobs.iter_mut().find(|j| j.view.id == id) {
            j.cancel = true;
            if matches!(j.view.state, JobState::Waiting) {
                j.view.state = JobState::Cancelled;
            }
        }
        drop(s);
        (self.shared.notify)();
    }
    /// Take finished jobs off the list.
    pub fn clear_finished(&self) {
        self.shared.state.lock().jobs.retain(|j| !j.view.state.is_over());
    }
    pub fn jobs(&self) -> Vec<JobView> {
        self.shared.state.lock().jobs.iter().map(|j| j.view.clone()).collect()
    }
    pub fn is_busy(&self) -> bool {
        self.shared.state.lock().jobs.iter().any(|j| !j.view.state.is_over())
    }
}
impl Drop for ExportQueue {
    fn drop(&mut self) {
        {
            let mut s = self.shared.state.lock();
            s.closed = true;
            for j in &mut s.jobs {
                j.cancel = true;
            }
        }
        self.shared.wake.notify_all();
        // Waits, so a cancelled export has time to delete its file.
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(s: &Shared, gpu: &Gpu) {
    loop {
        let (id, project, settings) = {
            let mut st = s.state.lock();
            loop {
                if st.closed {
                    return;
                }
                if let Some(j) = st.jobs.iter_mut().find(|j| matches!(j.view.state, JobState::Waiting)) {
                    j.view.state = JobState::Running(None);
                    break (j.view.id, j.project.clone(), j.view.settings.clone());
                }
                s.wake.wait(&mut st);
            }
        };
        let set = |state: JobState| -> bool {
            let mut st = s.state.lock();
            let go = st.jobs.iter_mut().find(|j| j.view.id == id).is_some_and(|j| {
                j.view.state = state;
                !j.cancel
            });
            drop(st);
            (s.notify)();
            go
        };
        // A mistake in one export must not stop those that wait.
        let work = || export(gpu, &project, &settings, &mut |p| set(JobState::Running(Some(p))));
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
            .unwrap_or_else(|_| Err(anyhow::anyhow!("fallo interno al exportar")));
        set(match r {
            Ok(r) => JobState::Done(r),
            Err(e) if e.is::<Cancelled>() => JobState::Cancelled,
            Err(e) => JobState::Failed(format!("{e:#}")),
        });
    }
}
