//! System dialogs to choose files, without freezing the window while they are open.
use crossbeam_channel::{Receiver, Sender};
use std::path::{Path, PathBuf};

/// What the answer is for.
#[derive(Clone, PartialEq, Debug)]
pub enum Purpose {
    /// Add files to the project.
    Import,
    /// Open a project.
    OpenProject,
    /// Save the project with a name. After saving, go on with what was waiting.
    SaveProject,
    /// Look for missing files in a folder.
    SearchMissing,
    /// New file for one media item.
    Relink(ve_core::MediaId),
    /// File for a parameter of an effect of the selected clips.
    EffectFile {
        effect: ve_core::EffectId,
        param: String,
    },
    /// For tabs with their own [`Picker`]: existing files, a folder, or a new file.
    File,
    Folder,
    SaveFile,
    /// Asked by the texture tab.
    Texture(crate::workspaces::texture::Pick),
}

/// How the dialog looks.
#[derive(Clone, Default, Debug)]
pub struct Request {
    pub title: String,
    pub filters: Vec<(String, Vec<String>)>,
    pub file_name: Option<String>,
    pub folder: Option<PathBuf>,
}

/// Dialogs that are open and their answers.
pub struct Picker {
    tx: Sender<(Purpose, Vec<PathBuf>)>,
    rx: Receiver<(Purpose, Vec<PathBuf>)>,
    open: usize,
}
impl Default for Picker {
    fn default() -> Self {
        let (tx, rx) = crossbeam_channel::unbounded();
        Self { tx, rx, open: 0 }
    }
}

#[derive(Clone, Copy)]
enum Mode {
    Files,
    Save,
    Folder,
}

fn ask(r: Request, mode: Mode) -> Vec<PathBuf> {
    let mut d = rfd::FileDialog::new().set_title(r.title);
    for (n, e) in &r.filters {
        d = d.add_filter(n, e);
    }
    if let Some(n) = r.file_name {
        d = d.set_file_name(n);
    }
    if let Some(f) = r.folder {
        d = d.set_directory(f);
    }
    match mode {
        Mode::Files => d.pick_files().unwrap_or_default(),
        Mode::Save => d.save_file().into_iter().collect(),
        Mode::Folder => d.pick_folder().into_iter().collect(),
    }
}

/// Runs something that takes the keyboard until it ends. The keys that opened it are released there, so for the window they
/// would stay down, and the next time they would count as held and do nothing.
fn in_this_thread(ctx: &egui::Context, work: impl FnOnce()) {
    work();
    ctx.input_mut(|i| i.keys_down.clear());
}

impl Picker {
    /// Opens a dialog. The answer comes later from [`Picker::poll`]; empty when cancelled.
    pub fn open(&mut self, ctx: &egui::Context, purpose: Purpose, r: Request) {
        if self.open > 0 {
            return;
        }
        self.open += 1;
        let mode = match &purpose {
            Purpose::Texture(k) if k.is_folder() => Mode::Folder,
            Purpose::SaveProject | Purpose::SaveFile => Mode::Save,
            Purpose::SearchMissing | Purpose::Folder => Mode::Folder,
            _ => Mode::Files,
        };
        let (tx, c, ctx) = (self.tx.clone(), ctx.clone(), ctx.clone());
        let work = move || {
            let _ = tx.send((purpose, ask(r, mode)));
            ctx.request_repaint();
        };
        // macOS only allows dialogs in the main thread, where they have their own event loop.
        if cfg!(target_os = "macos") {
            in_this_thread(&c, work);
            return;
        }
        if let Err(e) = std::thread::Builder::new().name("dialog".into()).spawn(work) {
            log::error!("{e}");
            self.open -= 1;
        }
    }
    /// Answers that arrived.
    pub fn poll(&mut self) -> Vec<(Purpose, Vec<PathBuf>)> {
        let whole = |v: Vec<PathBuf>| v.into_iter().map(crate::system::composed).collect();
        let v: Vec<_> = self.rx.try_iter().map(|(purpose, v)| (purpose, whole(v))).collect();
        self.open = self.open.saturating_sub(v.len());
        v
    }
}

/// Extensions offered when importing.
pub const MEDIA_EXTENSIONS: &[(&str, &[&str])] = &[
    (
        "video",
        &[
            "mp4", "mov", "mkv", "webm", "avi", "m4v", "mts", "m2ts", "ts", "mpg", "mpeg", "wmv", "flv",
            "mxf", "gif", "ogv", "3gp",
        ],
    ),
    ("audio", &["mp3", "wav", "flac", "aac", "m4a", "ogg", "opus", "aif", "aiff", "wma"]),
    ("image", &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "tga", "exr", "hdr", "avif", "heic"]),
    ("model", &["glb", "gltf", "obj", "fbx"]),
];

/// Whether the path is one of our projects.
pub fn is_project(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ve_core::io::EXTENSION))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcuts::{Command, Keymap};
    #[test]
    fn a_shortcut_works_again_after_its_dialog() {
        let ctx = egui::Context::default();
        let press = || egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::I,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }],
            ..Default::default()
        };
        for time in 1..=3 {
            let mut got = vec![];
            let mut out = ctx.run_ui(press(), |ui| {
                got = Keymap::default().take(ui.ctx(), |_| true);
                // The key goes up while the dialog is open: the window never knows.
                in_this_thread(ui.ctx(), || {});
            });
            out.textures_delta.clear();
            assert_eq!(got, [Command::Import], "time {time}");
        }
    }
}
