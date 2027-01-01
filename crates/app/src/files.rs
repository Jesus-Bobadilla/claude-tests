//! Projects on disk: new, open, save, copies for recovery.
use crate::{
    app::{App, new_project},
    dialogs::{After, Dialog},
    i18n::{t, tf},
    picker::{Purpose, Request},
    workspaces,
};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError, channel},
};
use ve_core::*;

/// Where the project lives.
#[derive(Default)]
pub struct Files {
    /// `None` until it is saved for the first time.
    pub path: Option<PathBuf>,
    /// What to do once the project is saved.
    pub after_save: Option<After>,
    /// Versions of the project and of its paint in the last recovery copy, and when it was made.
    saved_copy: ((u64, u64), f64),
    writing: Option<std::thread::JoinHandle<()>>,
    /// Copy this work was recovered from. It stays until there is something newer on disk.
    recovered: Option<Recovery>,
    /// Missing files found by a search in a thread.
    search: Option<Receiver<Vec<(MediaId, PathBuf)>>>,
}
impl Files {
    /// Whether missing files are being looked for.
    pub fn is_searching(&self) -> bool {
        self.search.is_some()
    }
}

/// Copy left by a session that did not end well.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Recovery {
    /// The copy.
    pub copy: PathBuf,
    /// The project it comes from, if it had been saved.
    pub original: Option<PathBuf>,
    /// Its name.
    pub name: String,
    /// Process that wrote it.
    pub pid: u32,
    /// Seconds since 1970.
    pub when: u64,
}

fn folder(config: &Path) -> PathBuf {
    config.join("recuperacion")
}
fn mine(config: &Path) -> (PathBuf, PathBuf) {
    let (d, n) = (folder(config), std::process::id());
    (d.join(format!("{n}.{}", io::EXTENSION)), d.join(format!("{n}.json")))
}

fn alive(pid: u32) -> bool {
    pid != std::process::id()
        && std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
}

/// Newest copy of a session that is no longer running.
pub fn find_recovery(config: &Path) -> Option<Recovery> {
    std::fs::read_dir(folder(config))
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| serde_json::from_str::<Recovery>(&std::fs::read_to_string(e.path()).ok()?).ok())
        .filter(|r| r.copy.exists() && !alive(r.pid))
        .max_by_key(|r| r.when)
}
/// Where textures live until the project has a file.
fn loose_textures(config: &Path) -> PathBuf {
    config.join("texturas").join(std::process::id().to_string())
}
/// Removes a copy that is not needed any more.
pub fn discard(r: &Recovery) {
    for f in [r.copy.clone(), r.copy.with_extension("json")] {
        if let Err(e) = std::fs::remove_file(&f)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            log::warn!("{}: {e}", f.display());
        }
    }
}
/// Extension of the copies that could not be read.
const DAMAGED: &str = "danado";
/// Keeps a copy that cannot be read, where it is not offered again. Somebody may be able to save something from it.
fn set_aside(r: &Recovery) -> PathBuf {
    let to = r.copy.with_extension(format!("{}.{}.{DAMAGED}", r.when, io::EXTENSION));
    if let Err(e) = std::fs::rename(&r.copy, &to) {
        log::warn!("{}: {e}", r.copy.display());
        return r.copy.clone();
    }
    discard(r);
    to
}
/// Removes the loose textures of closed sessions, unless there is some copy that may need them.
pub fn sweep(config: &Path) {
    let list = |d: PathBuf| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path());
    if list(folder(config)).any(|p| p.extension().is_some_and(|x| x == "json" || x == DAMAGED)) {
        return;
    }
    for d in list(config.join("texturas")) {
        let Some(pid) = d.file_name().and_then(|n| n.to_str()?.parse::<u32>().ok()) else { continue };
        if pid != std::process::id()
            && !alive(pid)
            && let Err(e) = std::fs::remove_dir_all(&d)
        {
            log::warn!("{}: {e}", d.display());
        }
    }
}
/// The file a project is saved in: the system dialog lets people write a name without our extension.
fn project_file(path: &Path) -> PathBuf {
    if path.extension().is_some_and(|e| e == io::EXTENSION) {
        return path.into();
    }
    let mut s = path.as_os_str().to_owned();
    s.push(".");
    s.push(io::EXTENSION);
    s.into()
}
/// Whether a file is one of those the project is made of: writing a video there would destroy it.
pub fn is_own_media(p: &Project, path: &Path) -> bool {
    let real = |x: &Path| x.canonicalize().or_else(|_| std::path::absolute(x)).unwrap_or_else(|_| x.into());
    let path = real(path);
    p.media
        .iter()
        .map(|m| &m.path)
        .chain(p.textures.iter().map(|x| &x.path))
        .chain(p.scenes.iter().filter_map(|s| s.environment.hdri.as_ref()))
        .any(|x| real(x) == path)
}

impl App {
    /// Does something that closes the project, asking first when there are changes.
    pub fn guard(&mut self, ctx: &egui::Context, a: After) {
        if self.is_dirty() {
            self.dialog = Some(Dialog::Unsaved(a));
        } else {
            self.proceed(ctx, a);
        }
    }
    /// Whether closing now would lose work, of the project or of its painted textures.
    pub fn is_dirty(&self) -> bool {
        self.editor.is_dirty() || workspaces::texture::unsaved(self)
    }
    /// Closes the program, asking first when something would be lost.
    pub fn ask_quit(&mut self, ctx: &egui::Context) {
        if workspaces::export::is_busy(self) {
            self.dialog = Some(Dialog::Exporting);
        } else {
            self.guard(ctx, After::Quit);
        }
    }
    /// Removes the recovery copies of this document, because it is saved or not wanted.
    pub fn forget_copies(&mut self) {
        // One that is being written now would appear after this.
        if let Some(w) = self.files.writing.take()
            && w.join().is_err()
        {
            log::error!("the recovery copy failed");
        }
        if let Some(r) = self.files.recovered.take() {
            discard(&r);
        }
        let (a, b) = mine(&self.config);
        let _ = (std::fs::remove_file(a), std::fs::remove_file(b));
        // The videos in the queue read the project as it was. What stays is removed in another session.
        if !workspaces::export::is_busy(self) {
            let _ = std::fs::remove_dir_all(loose_textures(&self.config));
        }
    }
    /// Does it without asking.
    pub fn proceed(&mut self, ctx: &egui::Context, a: After) {
        match a {
            After::Quit => self.quit(ctx),
            After::New => {
                self.replace_project(new_project());
                self.forget_copies();
                self.files = Files::default();
            }
            After::Open(Some(p)) => self.open_path(ctx, &p),
            After::Open(None) => self.picker.open(
                ctx,
                Purpose::OpenProject,
                Request {
                    title: t("picker.open").into(),
                    filters: vec![(t("picker.project").into(), vec![io::EXTENSION.into()])],
                    folder: self.files.path.as_ref().and_then(|p| p.parent()).map(Into::into),
                    ..Default::default()
                },
            ),
        }
    }
    /// Opens a project file.
    pub fn open_path(&mut self, _ctx: &egui::Context, path: &Path) {
        match io::load(path) {
            Ok(p) => {
                self.replace_project(p);
                self.forget_copies();
                self.files = Files { path: Some(path.into()), ..Default::default() };
                workspaces::scene3d::restore_pictures(self);
                self.remember(path);
                self.check_missing();
            }
            Err(e) => {
                self.settings.recent.retain(|r| r != path);
                self.toasts.error(tf(
                    "toast.open_failed",
                    &[
                        ("name", &path.file_name().unwrap_or_default().to_string_lossy()),
                        ("error", &format!("{e:#}")),
                    ],
                ));
            }
        }
    }
    fn check_missing(&mut self) {
        if !io::missing_media(self.editor.project()).is_empty() {
            self.dialog = Some(Dialog::Missing);
        }
    }
    fn remember(&mut self, path: &Path) {
        self.settings.remember(path);
        self.save_settings();
    }
    /// Writes the preferences.
    pub fn save_settings(&mut self) {
        if let Err(e) = self.settings.save(&self.config) {
            self.toasts.error(tf("toast.settings_failed", &[("error", &format!("{e:#}"))]));
        }
    }

    /// Saves, asking for a name the first time.
    pub fn save(&mut self, ctx: &egui::Context) {
        match self.files.path.clone() {
            Some(p) => self.save_to(ctx, &p),
            None => self.ask_save(ctx),
        }
    }
    /// Asks where to save.
    pub fn ask_save(&mut self, ctx: &egui::Context) {
        let name: String = self
            .editor
            .project()
            .name
            .chars()
            .map(|c| if "/\\:*?\"<>|".contains(c) { '-' } else { c })
            .collect();
        self.picker.open(
            ctx,
            Purpose::SaveProject,
            Request {
                title: t("picker.save").into(),
                filters: vec![(t("picker.project").into(), vec![io::EXTENSION.into()])],
                file_name: Some(format!("{name}.{}", io::EXTENSION)),
                folder: self.files.path.as_ref().and_then(|p| p.parent()).map(Into::into),
            },
        );
    }
    /// File for a new painted texture: next to the project, or in a temporary place until it is saved.
    pub fn new_texture_path(&self, id: TextureId) -> PathBuf {
        self.files
            .path
            .as_ref()
            .map_or_else(|| loose_textures(&self.config), |p| io::assets_dir(p))
            .join(format!("textura_{}.{}", id.0, ve_paint::EXTENSION))
    }
    /// Puts every painted texture in the folder of the project and writes the ones that changed. Saving with another name
    /// copies them, so the first project keeps its own.
    fn save_textures(&mut self, project: &Path) -> anyhow::Result<()> {
        let dir = io::assets_dir(&std::path::absolute(project)?);
        let list: Vec<(TextureId, PathBuf)> = self
            .editor
            .project()
            .textures
            .iter()
            .filter(|x| !x.path.starts_with(&dir))
            .map(|x| (x.id, x.path.clone()))
            .collect();
        let mut moved = vec![];
        for (id, from) in list {
            let to = dir.join(format!("textura_{}.{}", id.0, ve_paint::EXTENSION));
            // The same file with another name, as through a link, is in its place: a copy over itself would empty it.
            let same = || from.canonicalize().ok() == to.canonicalize().ok();
            if from.exists() && !same() {
                std::fs::create_dir_all(&dir)?;
                std::fs::copy(&from, &to)?;
            }
            moved.push((id, to));
        }
        if !moved.is_empty() {
            self.editor.amend(|p| {
                for x in &mut p.textures {
                    if let Some((_, to)) = moved.iter().find(|m| m.0 == x.id) {
                        x.path = to.clone();
                    }
                }
            });
        }
        self.sync();
        self.engine.save_textures()
    }
    /// Saves in a file.
    pub fn save_to(&mut self, ctx: &egui::Context, path: &Path) {
        let path = project_file(path);
        if self.editor.project().name == t("project.untitled")
            && let Some(n) = path.file_stem()
        {
            let n = n.to_string_lossy().into_owned();
            self.editor.amend(|p| p.name = n.clone());
        }
        match workspaces::texture::before_save(self)
            .and_then(|_| self.save_textures(&path))
            .and_then(|_| io::save(self.editor.project(), &path))
        {
            Ok(()) => {
                self.editor.mark_saved();
                self.files.path = Some(path.clone());
                self.remember(&path);
                self.forget_copies();
                self.toasts.success(t("toast.saved"));
                if let Some(a) = self.files.after_save.take() {
                    self.proceed(ctx, a);
                }
            }
            Err(e) => {
                self.files.after_save = None;
                self.toasts.error(tf("toast.save_failed", &[("error", &format!("{e:#}"))]));
            }
        }
    }

    /// Answer of a system dialog.
    pub fn on_picked(&mut self, ctx: &egui::Context, purpose: Purpose, paths: Vec<PathBuf>) {
        let Some(first) = paths.first().cloned() else {
            if purpose == Purpose::SaveProject {
                self.files.after_save = None;
            }
            return;
        };
        match purpose {
            Purpose::Import => self.take_files(ctx, paths, None),
            Purpose::OpenProject => self.open_path(ctx, &first),
            Purpose::SaveProject => {
                let file = project_file(&first);
                // The system only asked about the name as it was written.
                if file != first && file.exists() && self.files.path.as_ref() != Some(&file) {
                    self.dialog = Some(Dialog::Overwrite(file));
                } else {
                    self.save_to(ctx, &file);
                }
            }
            Purpose::SearchMissing => self.relink_in(ctx, first),
            Purpose::Relink(id) => self.relink(&[(id, first)]),
            Purpose::Texture(k) => workspaces::texture::on_picked(self, ctx, k, paths),
            Purpose::File | Purpose::Folder | Purpose::SaveFile => {}
            Purpose::EffectFile { effect, param } => {
                let ids = self.sel.clips.clone();
                self.edit("undo.effect", |p| {
                    for id in &ids {
                        let Some(c) = p.seq_mut().clip_mut(*id) else { continue };
                        for e in c.effects.iter_mut().filter(|e| e.id == effect) {
                            e.set(&param, ParamValue::File(Some(first.clone())));
                        }
                    }
                });
            }
        }
    }
    /// Looks for missing files in a folder and everything inside, in another thread. The answer comes in [`App::take_search`].
    pub fn relink_in(&mut self, ctx: &egui::Context, dir: PathBuf) {
        if self.files.is_searching() {
            return;
        }
        let (p, (tx, rx), ctx) = (self.editor.snapshot(), channel(), ctx.clone());
        let work = move || {
            let _ = tx.send(io::find_missing(&p, &dir));
            ctx.request_repaint();
        };
        match std::thread::Builder::new().name("buscar".into()).spawn(work) {
            Ok(_) => self.files.search = Some(rx),
            Err(e) => self.toasts.error(e.to_string()),
        }
    }
    /// Uses what the search found, when it ends.
    pub fn take_search(&mut self) {
        let found = match self.files.search.as_ref().map(|r| r.try_recv()) {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(Ok(f)) => f,
            Some(Err(TryRecvError::Disconnected)) => vec![],
        };
        self.files.search = None;
        if found.is_empty() {
            self.toasts.error(t("toast.relink_none"));
            return;
        }
        // One of them may have been chosen by hand meanwhile.
        let lost = io::missing_media(self.editor.project());
        let found: Vec<_> = found.into_iter().filter(|f| lost.contains(&f.0)).collect();
        self.relink(&found);
        self.toasts.success(tf("toast.relinked", &[("n", &found.len().to_string())]));
        if matches!(self.dialog, Some(Dialog::Missing)) && lost.len() == found.len() {
            self.dialog = None;
        }
    }
    /// Files that are now somewhere else. Their light copies were of the old ones.
    fn relink(&mut self, found: &[(MediaId, PathBuf)]) {
        for (id, _) in found {
            self.engine.cancel_proxy(*id);
            self.proxies.remove(id);
        }
        self.editor.amend(|p| {
            for (id, path) in found {
                if let Some(m) = p.media_mut(*id) {
                    m.path = path.clone();
                    m.proxy = None;
                }
            }
        });
        self.sync();
        for (id, _) in found {
            self.engine.reload_media(*id);
            self.pictures.forget(*id);
        }
    }

    /// Writes the recovery copy every minute, in another thread: the project and what is painted and not saved.
    pub fn autosave(&mut self, ctx: &egui::Context) {
        const EVERY: f64 = 60.0;
        if !self.settings.autosave || !self.is_dirty() {
            return;
        }
        // Nothing to copy while a picture is being changed somewhere else.
        let Some(paint) = workspaces::texture::version(self) else { return };
        let (now, version) = (ctx.input(|i| i.time), (self.editor.revision(), paint));
        if version == self.files.saved_copy.0 {
            return;
        }
        let wait = self.files.saved_copy.1 + EVERY - now;
        if wait > 0.0 {
            ctx.request_repaint_after_secs(wait as f32 + 0.1);
            return;
        }
        if self.files.writing.as_ref().is_some_and(|w| !w.is_finished()) {
            return;
        }
        self.files.saved_copy = (version, now);
        self.write_copy();
    }
    /// Starts writing the recovery copy.
    pub(crate) fn write_copy(&mut self) {
        let (copy, info) = mine(&self.config);
        let mut p = self.editor.project().clone();
        let mut docs = vec![];
        for (id, d) in workspaces::texture::unsaved_copies(self) {
            // With a name of its own: the file of the project, if there is one, is as it was saved.
            let to = loose_textures(&self.config).join(format!("copia_{}.{}", id.0, ve_paint::EXTENSION));
            if let Some(x) = p.textures.iter_mut().find(|x| x.id == id) {
                x.path = to.clone();
                docs.push((to, d));
            }
        }
        let when =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let r = Recovery {
            copy: copy.clone(),
            original: self.files.path.clone(),
            name: p.name.clone(),
            pid: std::process::id(),
            when,
        };
        let old = self.files.recovered.clone().filter(|o| o.copy != copy);
        let mut write = move || -> anyhow::Result<()> {
            for (to, d) in &mut docs {
                d.save(to)?;
            }
            io::save(&p, &copy)?;
            std::fs::write(&info, serde_json::to_string(&r)?)?;
            if let Some(o) = &old {
                discard(o);
            }
            Ok(())
        };
        let work = move || {
            if let Err(e) = write() {
                log::error!("recovery copy: {e:#}");
            }
        };
        self.files.writing = std::thread::Builder::new().name("autosave".into()).spawn(work).ok();
    }
    /// Opens what a broken session left. It stays unsaved until the user saves it.
    pub fn recover(&mut self, r: &Recovery) {
        match io::load(&r.copy) {
            Ok(p) => {
                self.replace_project(p);
                self.files =
                    Files { path: r.original.clone(), recovered: Some(r.clone()), ..Default::default() };
                // Touch it so that it counts as not saved.
                self.editor.amend(|_| ());
                self.toasts.success(t("toast.recovered"));
                workspaces::scene3d::restore_pictures(self);
                self.check_missing();
            }
            Err(e) => {
                let kept = set_aside(r);
                self.toasts.error(tf(
                    "toast.recover_failed",
                    &[("name", &r.name), ("error", &format!("{e:#}")), ("path", &kept.display().to_string())],
                ));
            }
        }
    }
}
