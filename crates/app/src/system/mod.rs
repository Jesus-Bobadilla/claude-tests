//! What the system asks of the program outside its window: open a file from the file manager, or quit.
//!
//! On a Mac neither comes as an event of the window. They are left here and [`crate::App`] takes them in its next frame.
#[cfg(target_os = "macos")]
pub mod macos;

use parking_lot::Mutex;
use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
};

/// The path with its accents in one piece. A Mac gives «ñ» as «n» and «~», and a name kept like that is not the same one in
/// another computer, nor found when searching for it.
pub fn composed(p: PathBuf) -> PathBuf {
    #[cfg(target_os = "macos")]
    return macos::composed(p);
    #[cfg(not(target_os = "macos"))]
    p
}

/// What the system has asked for and the window has not seen yet.
#[derive(Default)]
pub struct Requests(Mutex<State>);

#[derive(Default)]
struct State {
    files: Vec<PathBuf>,
    quit: bool,
    unsaved: bool,
    window: Option<egui::Context>,
}

impl Requests {
    /// The ones of this process, which the system fills.
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<Requests>> = OnceLock::new();
        SHARED.get_or_init(Arc::default).clone()
    }
    /// The window that will answer. Before there is one, what is asked waits.
    pub fn attach(&self, ctx: &egui::Context) {
        self.0.lock().window = Some(ctx.clone());
    }
    /// Whether quitting now would lose something.
    pub fn set_unsaved(&self, unsaved: bool) {
        self.0.lock().unsaved = unsaved;
    }
    /// The system wants these files opened.
    pub fn open(&self, files: Vec<PathBuf>) {
        self.0.lock().files.extend(files);
        self.wake();
    }
    /// The system wants to quit. When something would be lost the answer is no, and the window asks the user.
    pub fn may_quit(&self) -> bool {
        let unsaved = {
            let mut s = self.0.lock();
            s.quit |= s.unsaved;
            s.unsaved
        };
        if unsaved {
            self.wake();
        }
        !unsaved
    }
    /// Takes the files to open and whether to quit.
    pub fn take(&self) -> (Vec<PathBuf>, bool) {
        let mut s = self.0.lock();
        (std::mem::take(&mut s.files), std::mem::take(&mut s.quit))
    }
    fn wake(&self) {
        // Out of the lock: waking can run code of the window.
        let window = self.0.lock().window.clone();
        if let Some(w) = window {
            w.request_repaint();
        }
    }
}
