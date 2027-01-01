//! State of the program and the frame around every workspace.
use crate::{
    dialogs::{self, Dialog},
    files::{self, Files},
    i18n::{t, tf},
    library::Item,
    panels,
    picker::{MEDIA_EXTENSIONS, Picker, Purpose, Request},
    pictures::Pictures,
    settings::{self, Settings},
    shortcuts::{Command, Keymap},
    system::{self, Requests},
    theme::{self, icon},
    toasts::Toasts,
    widgets,
    workspaces::{self, Workspace},
};
use egui::{Align, Color32, Layout, RichText, Sense, Stroke, StrokeKind, Ui, vec2};
use std::{collections::HashMap, path::PathBuf, sync::Arc};
use ve_core::{
    ops::{Edge, OpError},
    *,
};
use ve_engine::{Engine, EngineEvent};

/// What the pointer does in the timeline.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tool {
    /// Choose and move.
    #[default]
    Select,
    /// Cut where it is clicked.
    Blade,
}

/// What is selected. Clips that are linked are selected together.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Selection {
    /// The first one is the one that was clicked.
    pub clips: Vec<ClipId>,
    /// Transition at one edge of a clip.
    pub transition: Option<(ClipId, Edge)>,
    /// Items of the media panel.
    pub media: Vec<MediaId>,
}

/// Row of the timeline, counting from the middle outwards. One more than the last means a new track.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Row {
    Video(usize),
    Audio(usize),
}

/// Where to leave something in the timeline.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spot {
    pub time: Time,
    /// `None` looks for a free track.
    pub row: Option<Row>,
    /// Push what comes after instead of replacing what is under.
    pub insert: bool,
}

/// Everything the panels need. Passed to each of them as `&mut App`.
pub struct App {
    /// The document and its history. Change it with [`App::edit`] and [`App::edit_merged`].
    pub editor: Editor,
    pub engine: Engine,
    pub settings: Settings,
    pub keys: Keymap,
    pub sel: Selection,
    /// Position in the active sequence, always on a frame while paused. Move it with [`App::seek`].
    pub playhead: Time,
    /// Range for the loop and the export.
    pub range: (Option<Time>, Option<Time>),
    pub workspace: Workspace,
    pub tool: Tool,
    pub toasts: Toasts,
    pub dialog: Option<Dialog>,
    pub files: Files,
    pub picker: Picker,
    /// What the system asks for from outside the window.
    pub requests: Arc<Requests>,
    pub pictures: Pictures,
    pub media: panels::media::State,
    pub timeline: panels::timeline::State,
    pub viewer: panels::viewer::State,
    pub inspector: panels::inspector::State,
    pub texture: workspaces::texture::State,
    /// The 3D tab.
    pub scene3d: workspaces::scene3d::State,
    /// Color tab.
    pub color: workspaces::color::State,
    /// Audio tab.
    pub audio: workspaces::audio::State,
    /// Export tab and its queue.
    pub export: workspaces::export::State,
    /// Clips copied, with times relative to the first one.
    pub clipboard: Vec<crate::commands::Copied>,
    /// To draw the preview. `None` only in tests.
    pub render_state: Option<eframe::egui_wgpu::RenderState>,
    /// Folder of settings and recovery copies.
    pub config: PathBuf,
    /// Files being analysed: where to leave them when they are ready.
    pub importing: Vec<(PathBuf, Option<Spot>)>,
    /// Every file asked for, to list them in that order whichever is ready first.
    import_order: Vec<PathBuf>,
    /// Ready, waiting for the ones before them to be left in the timeline.
    landed: Vec<(PathBuf, MediaId, Spot)>,
    /// Files that wait for a model to be read to go to the timeline.
    pub placing: Vec<crate::commands::Placing>,
    /// Progress of the light copies being made.
    pub proxies: HashMap<MediaId, f32>,
    /// Fonts installed in the computer.
    pub fonts: Fonts,
    positions: HashMap<SequenceId, Time>,
    synced: Option<u64>,
    title: String,
    was_dirty_close: bool,
    /// It was playing in the last frame, and nobody has stopped it since.
    was_playing: bool,
}

/// Names of the fonts of the system, read in the background.
#[derive(Default)]
pub struct Fonts {
    list: Option<Vec<String>>,
    rx: Option<std::sync::mpsc::Receiver<Vec<String>>>,
}
impl Fonts {
    /// Starts reading the first time. Inter is always there.
    pub fn list(&mut self, ctx: &egui::Context) -> Vec<String> {
        if let Some(l) = &self.list {
            return l.clone();
        }
        if let Some(v) = self.rx.as_ref().and_then(|r| r.try_recv().ok()) {
            self.list = Some(v.clone());
            return v;
        }
        if self.rx.is_none() {
            let (tx, rx) = std::sync::mpsc::channel();
            self.rx = Some(rx);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let mut v = ve_render::font_families();
                v.sort_by_key(|s| s.to_lowercase());
                let _ = tx.send(v);
                ctx.request_repaint();
            });
        }
        vec!["Inter".into()]
    }
}

impl App {
    /// `render_state` is where the preview gets painted.
    pub fn new(
        gpu: ve_gpu::Gpu,
        render_state: Option<eframe::egui_wgpu::RenderState>,
    ) -> anyhow::Result<Self> {
        Self::with_config(gpu, render_state, settings::config_dir())
    }
    /// The same, with settings and recovery copies in another folder.
    pub fn with_config(
        gpu: ve_gpu::Gpu,
        render_state: Option<eframe::egui_wgpu::RenderState>,
        config: PathBuf,
    ) -> anyhow::Result<Self> {
        let settings = Settings::load(&config);
        let mut engine = Engine::new(gpu)?;
        engine.use_hardware(settings.chip_decoding);
        Ok(Self {
            editor: Editor::new(new_project()),
            engine,
            keys: settings.keymap(),
            settings,
            sel: Selection::default(),
            playhead: Time::ZERO,
            range: (None, None),
            workspace: Workspace::Edit,
            tool: Tool::Select,
            toasts: Toasts::default(),
            dialog: None,
            files: Files::default(),
            picker: Picker::default(),
            requests: Arc::default(),
            pictures: Pictures::default(),
            media: Default::default(),
            timeline: Default::default(),
            viewer: Default::default(),
            inspector: Default::default(),
            texture: Default::default(),
            scene3d: Default::default(),
            color: Default::default(),
            audio: Default::default(),
            export: Default::default(),
            clipboard: vec![],
            render_state,
            config,
            importing: vec![],
            import_order: vec![],
            landed: vec![],
            placing: vec![],
            proxies: HashMap::new(),
            fonts: Fonts::default(),
            positions: HashMap::new(),
            synced: None,
            title: String::new(),
            was_dirty_close: false,
            was_playing: false,
        })
    }
    /// Work of the first frame: files from the command line, or recovery after a crash.
    pub fn start(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        let c = ctx.clone();
        self.engine.set_waker(Arc::new(move || c.request_repaint()));
        self.requests.attach(ctx);
        let (projects, media): (Vec<_>, Vec<_>) = paths
            .into_iter()
            .map(|p| system::composed(std::path::absolute(&p).unwrap_or(p)))
            .partition(|p| crate::picker::is_project(p));
        if cfg!(debug_assertions) && std::env::var_os("MONTAJE_DEMO").is_some() {
            self.editor = Editor::new(crate::demo::project());
        }
        if let Some(p) = projects.first() {
            self.open_path(ctx, p);
        }
        self.import(media, None);
        files::sweep(&self.config);
        if self.settings.autosave
            && let Some(r) = files::find_recovery(&self.config)
        {
            self.dialog = Some(Dialog::Recover(r));
        }
    }

    /// A change the user can undo. `label` is the key of its name.
    pub fn edit<T>(&mut self, label: &str, f: impl FnOnce(&mut Project) -> T) -> T {
        self.editor.edit(t(label), f)
    }
    /// Changes with the same `key` become one step until the pointer is released.
    pub fn edit_merged<T>(&mut self, label: &str, key: &str, f: impl FnOnce(&mut Project) -> T) -> T {
        self.editor.edit_merged(t(label), key, f)
    }
    /// An operation on the active sequence. When it is refused nothing changes and the reason is shown.
    pub fn op<T>(&mut self, label: &str, f: impl FnOnce(&mut Sequence) -> Result<T, OpError>) -> Option<T> {
        let r = self.editor.edit(t(label), |p| {
            let before = p.seq().clone();
            let r = f(p.seq_mut());
            if r.is_err() {
                *p.seq_mut() = before;
            }
            r
        });
        match r {
            Ok(v) => Some(v),
            Err(e) => {
                self.toasts.error(e.to_string());
                None
            }
        }
    }

    /// Settings of the active sequence.
    pub fn seq_settings(&self) -> SequenceSettings {
        self.editor.project().seq().settings.clone()
    }
    /// Frames per second of the active sequence.
    pub fn fps(&self) -> FrameRate {
        self.editor.project().seq().settings.fps
    }

    /// Moves the playhead to a frame.
    pub fn seek(&mut self, to: Time) {
        let to = to.max(Time::ZERO).snap_to_frame(self.fps());
        self.playhead = to;
        self.engine.seek(self.shown());
        self.timeline.follow = true;
    }
    /// Instant of the picture on screen. Right at the end there is nothing to see, which looks like a mistake, so there it
    /// is the last frame.
    pub fn shown(&self) -> Time {
        let end = self.editor.project().seq().duration();
        if end > Time::ZERO && self.playhead == end.snap_to_frame(self.fps()) {
            (self.playhead - self.fps().frame_duration()).max(Time::ZERO)
        } else {
            self.playhead
        }
    }
    /// Starts or stops.
    pub fn toggle_play(&mut self) {
        if self.engine.is_playing() {
            self.pause();
            return;
        }
        let (a, b) = self.loop_range().unwrap_or((Time::ZERO, self.editor.project().seq().duration()));
        // At the end, play again from the beginning.
        if self.playhead >= b - self.fps().frame_duration() || (self.settings.looping && self.playhead < a) {
            self.seek(a);
        }
        self.engine.set_rate(1.0);
        self.engine.play();
    }
    /// Stops on a frame.
    pub fn pause(&mut self) {
        self.was_playing = false;
        if !self.engine.is_playing() {
            return;
        }
        self.engine.pause();
        self.engine.set_rate(1.0);
        let p = self.engine.position();
        self.seek(Time::from_frame(p.to_frame(self.fps()), self.fps()));
    }
    /// Range that repeats, when repeating is on.
    pub fn loop_range(&self) -> Option<(Time, Time)> {
        if !self.settings.looping {
            return None;
        }
        let (a, b) = (
            self.range.0.unwrap_or(Time::ZERO),
            self.range.1.unwrap_or(self.editor.project().seq().duration()),
        );
        (b > a).then_some((a, b))
    }

    /// Selects clips and everything linked to them.
    pub fn select(&mut self, ids: &[ClipId]) {
        let all = self.editor.project().seq().with_links(ids);
        self.sel.clips = ids.iter().copied().chain(all.into_iter().filter(|i| !ids.contains(i))).collect();
        self.sel.transition = None;
        self.sel.media.clear();
    }
    /// Selected clips that are on video tracks.
    pub fn visual_selection(&self) -> Vec<ClipId> {
        self.selection_on(TrackKind::Video)
    }
    /// Selected clips that are on audio tracks.
    pub fn audio_selection(&self) -> Vec<ClipId> {
        self.selection_on(TrackKind::Audio)
    }
    fn selection_on(&self, k: TrackKind) -> Vec<ClipId> {
        let s = self.editor.project().seq();
        self.sel.clips.iter().copied().filter(|c| s.track_of(*c).is_some_and(|t| t.kind == k)).collect()
    }
    /// Shows another timeline of the project.
    pub fn open_sequence(&mut self, id: SequenceId) {
        let old = self.editor.project().seq().id;
        if old == id || self.editor.project().sequence(id).is_none() {
            return;
        }
        self.pause();
        self.positions.insert(old, self.playhead);
        self.editor.amend(|p| p.active = id);
        self.sel = Selection::default();
        self.range = (None, None);
        self.timeline.opened = true;
        let to = self.positions.get(&id).copied().unwrap_or(Time::ZERO);
        self.sync();
        self.seek(to);
    }

    /// Undoes or redoes a step. The timeline in sight stays the same unless it no longer exists.
    pub fn history(&mut self, redo: bool) {
        let p = self.editor.project();
        let here = p.seq().id;
        let outer =
            p.sequences.iter().find(|s| s.clips().any(|c| c.source == Source::Sequence(here))).map(|s| s.id);
        let Some(what) = (if redo { self.editor.redo() } else { self.editor.undo() }) else { return };
        self.toasts.info(tf(if redo { "toast.redone" } else { "toast.undone" }, &[("what", &what)]));
        let p = self.editor.project();
        let to = [Some(here), outer]
            .into_iter()
            .flatten()
            .find(|i| p.sequence(*i).is_some())
            .unwrap_or(p.sequences[0].id);
        if p.active != to {
            self.editor.amend(|p| {
                if p.sequence(to).is_some() {
                    p.active = to
                }
            });
        }
        if to != here {
            self.pause();
            self.sel = Selection::default();
            self.range = (None, None);
            self.timeline.opened = true;
            self.playhead = self.positions.get(&to).copied().unwrap_or(Time::ZERO);
        }
        self.sync();
        self.engine.seek(self.shown());
    }

    /// Analyses files in the background. With a `spot` they are also placed there when ready.
    pub fn import(&mut self, paths: Vec<PathBuf>, spot: Option<Spot>) {
        let p = self.editor.project();
        let (known, new): (Vec<_>, Vec<_>) =
            paths.into_iter().partition(|x| p.media.iter().any(|m| m.path == *x));
        let known: Vec<_> =
            known.iter().filter_map(|x| p.media.iter().find(|m| m.path == *x)).map(|m| m.id).collect();
        if let Some(spot) = spot
            && !known.is_empty()
        {
            self.place(&Item::Media(known.clone()), spot);
        } else if !known.is_empty() && new.is_empty() {
            self.toasts.info(t("toast.already_imported"));
            self.sel.media = known;
        }
        if new.is_empty() {
            return;
        }
        self.import_order.extend(new.iter().cloned());
        self.importing.extend(new.iter().map(|p| (p.clone(), spot)));
        self.media.tab = panels::media::Tab::Media;
        self.engine.import(new);
    }
    /// Opens the dialog to choose files.
    pub fn ask_import(&mut self, ctx: &egui::Context) {
        let all: Vec<String> = MEDIA_EXTENSIONS.iter().flat_map(|e| e.1).map(|s| s.to_string()).collect();
        let filters = std::iter::once((t("picker.all_media").to_owned(), all))
            .chain(MEDIA_EXTENSIONS.iter().map(|(k, e)| {
                (t(&format!("picker.{k}")).to_owned(), e.iter().map(|s| s.to_string()).collect())
            }))
            .collect();
        self.picker.open(
            ctx,
            Purpose::Import,
            Request { title: t("picker.import").into(), filters, ..Default::default() },
        );
    }
    /// Files dropped together go one after the other, in their order and not in the order they get ready.
    fn land(&mut self) {
        loop {
            let rank = |p: &PathBuf| self.import_order.iter().rposition(|x| x == p);
            let Some(i) = (0..self.landed.len()).min_by_key(|i| rank(&self.landed[*i].0)) else { return };
            let (at, s) = (rank(&self.landed[i].0), self.landed[i].2);
            if self.importing.iter().any(|x| x.1 == Some(s) && rank(&x.0) < at) {
                return;
            }
            // The place of the next ones depends on a model that is being read.
            if !workspaces::scene3d::is_read(self, self.landed[i].1) {
                return;
            }
            let (_, id, _) = self.landed.remove(i);
            let end = self.place_files(&[id], s, false).unwrap_or(s.time);
            let next = Spot { time: end, ..s };
            for x in &mut self.importing {
                if x.1 == Some(s) {
                    x.1 = Some(next);
                }
            }
            for x in &mut self.landed {
                if x.2 == s {
                    x.2 = next;
                }
            }
        }
    }
    /// What the engine has to say.
    pub fn on_engine_event(&mut self, e: EngineEvent) {
        match e {
            EngineEvent::Imported(m) => {
                let (id, path) = (m.id, m.path.clone());
                let spot =
                    self.importing.iter().position(|x| x.0 == path).and_then(|i| self.importing.remove(i).1);
                if self.editor.project().media(id).is_some()
                    || self.editor.project().media.iter().any(|x| x.path == path)
                {
                    return;
                }
                // Part of the history of nothing: removing the file is its own action.
                let rank = |p: &PathBuf| self.import_order.iter().rposition(|x| x == p);
                let at = self.editor.project().media.iter().position(|x| rank(&x.path) > rank(&path));
                // Other steps of the history may have fewer files.
                self.editor.amend(|p| {
                    let n = p.media.len();
                    p.media.insert(at.unwrap_or(n).min(n), m.clone())
                });
                if let Some(s) = spot {
                    self.landed.push((path, id, s));
                }
                self.land();
            }
            EngineEvent::ImportFailed { path, error } => {
                self.importing.retain(|x| x.0 != path);
                self.land();
                log::warn!("{}: {error}", path.display());
                let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
                self.toasts.error(tf("toast.import_failed", &[("name", &name), ("error", &error)]));
            }
            EngineEvent::ProxyProgress { media, progress } => {
                self.proxies.insert(media, progress);
            }
            EngineEvent::ProxyEnded { media } => {
                self.proxies.remove(&media);
            }
            EngineEvent::ProxyReady { media, path } => {
                self.proxies.remove(&media);
                self.editor.amend(|p| {
                    if let Some(m) = p.media_mut(media) {
                        m.proxy = Some(path.clone())
                    }
                });
                let name = self.editor.project().media(media).map(|m| m.name.clone()).unwrap_or_default();
                self.toasts.success(tf("toast.proxy_ready", &[("name", &name)]));
            }
            // The engine may put the name before a reason that already has it.
            EngineEvent::Warning(s) => {
                let s = match s.split_once(": ") {
                    Some((n, why)) if why.contains(n) => why.to_owned(),
                    _ => s,
                };
                self.toasts.error(s)
            }
        }
    }

    /// Gives the last version of the project to the engine.
    pub fn sync(&mut self) {
        let rev = self.editor.revision();
        if self.synced == Some(rev) {
            return;
        }
        self.synced = Some(rev);
        self.engine.set_project(self.editor.snapshot());
        // The end may be somewhere else now.
        if !self.engine.is_playing() && self.shown() != self.engine.position() {
            self.engine.seek(self.shown());
        }
        let p = self.editor.project();
        let s = p.seq();
        self.sel.clips.retain(|c| s.clip(*c).is_some());
        self.sel.transition = self.sel.transition.filter(|(c, e)| {
            s.clip(*c).is_some_and(|c| match e {
                Edge::Start => c.transition_in.is_some(),
                Edge::End => c.transition_out.is_some(),
            })
        });
        self.sel.media.retain(|m| p.media(*m).is_some());
    }
    /// Forgets everything about the previous document.
    pub fn replace_project(&mut self, p: Project) {
        self.engine.reset();
        // The numbers of things start again in each session, so those of the old project could be others here.
        (self.texture, self.scene3d, self.color, self.audio) = Default::default();
        (self.viewer.editing_text, self.inspector.reveal) = (None, None);
        self.clipboard.clear();
        self.landed.clear();
        self.placing.clear();
        self.import_order.clear();
        self.was_playing = false;
        self.editor = Editor::new(p);
        self.sel = Selection::default();
        self.range = (None, None);
        self.positions.clear();
        self.importing.clear();
        self.proxies.clear();
        self.pictures.clear();
        self.synced = None;
        self.timeline.opened = true;
        self.sync();
        self.seek(Time::ZERO);
    }

    fn begin(&mut self, ctx: &egui::Context) {
        for e in self.engine.poll() {
            self.on_engine_event(e);
        }
        for (purpose, paths) in self.picker.poll() {
            self.on_picked(ctx, purpose, paths);
        }
        let (files, quit) = self.requests.take();
        self.take_files(ctx, files, None);
        if quit {
            self.ask_quit(ctx);
        }
        self.take_search();
        workspaces::scene3d::background(self, ctx);
        // Not in the middle of a gesture, which is a step of its own.
        if !ctx.input(|i| i.pointer.any_down()) {
            self.land();
            self.place_waiting();
        }
        self.sync();
        self.engine.set_loop(self.loop_range());
        if self.engine.is_playing() {
            // Whole frames, so that what is cut or marked while playing falls where it is seen.
            self.playhead = Time::from_frame(self.engine.position().to_frame(self.fps()), self.fps());
            self.timeline.follow = true;
            self.was_playing = true;
        } else if self.was_playing {
            // It stopped by itself, at the end or at the beginning.
            self.was_playing = false;
            self.engine.set_rate(1.0);
            self.seek(self.engine.position().min(self.editor.project().seq().duration()));
        }
        workspaces::texture::tick(self, ctx);
        workspaces::export::tick(self, ctx);
        // An open menu keeps its keys: Escape closes it instead of losing the selection.
        if self.dialog.is_none() && !ctx.text_edit_focused() && !egui::Popup::is_any_open(ctx) {
            workspaces::keys(self, ctx);
            let ws = self.workspace;
            for c in self.keys.clone().take(ctx, |c| workspaces::allows(ws, c)) {
                self.run(ctx, c);
            }
        }
        // Dropped somewhere else than the timeline, which takes its own first.
        self.autosave(ctx);
        if ctx.input(|i| i.viewport().close_requested())
            && !self.was_dirty_close
            && (self.is_dirty() || workspaces::export::is_busy(self))
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.ask_quit(ctx);
        }
    }
    /// Closes the window without asking again.
    pub fn quit(&mut self, ctx: &egui::Context) {
        self.was_dirty_close = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// The whole window.
    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.begin(&ctx);
        ui.painter().rect_filled(ui.max_rect(), 0.0, theme::BG);
        self.top_bar(ui);
        workspaces::show(self, ui);
        let dropped: Vec<PathBuf> = ctx
            .input_mut(|i| std::mem::take(&mut i.raw.dropped_files))
            .iter()
            .map(|f| f.path().to_path_buf())
            .collect();
        self.take_files(&ctx, dropped, None);
        self.drop_hint(ui);
        dialogs::show(self, &ctx);
        self.toasts.show(&ctx);
        if ctx.input(|i| i.pointer.any_released()) {
            self.editor.commit();
        }
        self.sync();
        self.schedule(&ctx);
    }
    /// Files dropped over the window or given by the system.
    pub fn take_files(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>, spot: Option<Spot>) {
        let (projects, media): (Vec<_>, Vec<_>) =
            paths.into_iter().map(system::composed).partition(|p| crate::picker::is_project(p));
        if let Some(p) = projects.into_iter().next() {
            self.guard(ctx, dialogs::After::Open(Some(p)));
        }
        if !media.is_empty() {
            self.import(media, spot);
        }
    }
    /// Paint again only when something is moving or on its way.
    fn schedule(&mut self, ctx: &egui::Context) {
        let busy = self.pictures.end_frame(ctx)
            | !self.importing.is_empty()
            | !self.proxies.is_empty()
            | !self.landed.is_empty()
            | self.placing.iter().any(|w| w.seq == self.editor.project().seq().id)
            | workspaces::scene3d::is_waiting(self);
        if self.engine.is_playing() {
            ctx.request_repaint();
        } else if self.engine.preview_pending() {
            ctx.request_repaint_after_secs(0.016);
        } else if busy {
            ctx.request_repaint_after_secs(0.12);
        }
        self.requests.set_unsaved(self.is_dirty() || workspaces::export::is_busy(self));
        let title = format!(
            "{}{} — {}",
            if self.is_dirty() { "• " } else { "" },
            self.editor.project().name,
            ve_core::APP_NAME
        );
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
    /// Veil while files hover over the window.
    fn drop_hint(&self, ui: &Ui) {
        if ui.input(|i| i.raw.hovered_files.is_empty()) {
            return;
        }
        let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop")));
        let r = ui.ctx().content_rect();
        p.rect_filled(r, 0.0, Color32::from_black_alpha(120));
        p.rect_stroke(r.shrink(10.0), 16.0, Stroke::new(3.0, theme::ACCENT), StrokeKind::Inside);
        p.text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            t("drop.release"),
            theme::semibold(26.0),
            theme::TEXT,
        );
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        egui::Panel::top("top")
            .exact_size(52.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 12, top: 6, bottom: 4 }))
            .show(ui, |ui| {
                let full = ui.max_rect();
                ui.horizontal_centered(|ui| {
                    self.app_menu(ui);
                    let [undo, redo] = if self.workspace == Workspace::Texture {
                        workspaces::texture::history_labels(self)
                    } else {
                        [self.editor.undo_label().map(Into::into), self.editor.redo_label().map(Into::into)]
                    };
                    let (undo, redo) = (
                        undo.map(|l| tf("top.undo", &[("what", &l)])),
                        redo.map(|l| tf("top.redo", &[("what", &l)])),
                    );
                    let k = self.keys.clone();
                    if widgets::icon_button_if(
                        ui,
                        undo.is_some(),
                        icon::ARROW_COUNTER_CLOCKWISE,
                        &format!(
                            "{}  ({})",
                            undo.as_deref().unwrap_or(Command::Undo.name()),
                            k.text(Command::Undo)
                        ),
                    )
                    .clicked()
                    {
                        self.run(ui.ctx(), Command::Undo);
                    }
                    if widgets::icon_button_if(
                        ui,
                        redo.is_some(),
                        icon::ARROW_CLOCKWISE,
                        &format!(
                            "{}  ({})",
                            redo.as_deref().unwrap_or(Command::Redo.name()),
                            k.text(Command::Redo)
                        ),
                    )
                    .clicked()
                    {
                        self.run(ui.ctx(), Command::Redo);
                    }
                    ui.add_space(6.0);
                    self.project_name(ui, full.width());
                    let left = ui.min_rect().right();
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        self.export_button(ui);
                        if widgets::icon_button(ui, icon::QUESTION, &k.tip(Command::Help)).clicked() {
                            self.run(ui.ctx(), Command::Help);
                        }
                        let right = ui.min_rect().left();
                        self.tabs(ui, full, left, right);
                    });
                });
            });
    }
    /// Main action of the program. While a video is written it shows how much is done.
    fn export_button(&mut self, ui: &mut Ui) {
        let done = workspaces::export::progress(self);
        let text = done.map_or_else(
            || t("ws.export").to_owned(),
            |d| tf("top.exporting", &[("n", &format!("{:.0}", d * 100.0))]),
        );
        let (ink, fill) =
            if done.is_some() { (theme::TEXT, theme::RAISED) } else { (theme::ON_ACCENT, theme::ACCENT) };
        let bar = ui.painter().add(egui::Shape::Noop);
        let r = ui
            .add(
                egui::Button::new(
                    RichText::new(format!("{}  {text}", icon::EXPORT)).color(ink).font(theme::semibold(13.5)),
                )
                .fill(if done.is_some() { Color32::TRANSPARENT } else { fill })
                .min_size(vec2(0.0, 32.0)),
            )
            .on_hover_text(t("top.export.tip"));
        if let Some(d) = done {
            let p = ui.painter();
            let whole = egui::Shape::rect_filled(r.rect, 8.0, fill);
            let part = egui::Shape::rect_filled(
                r.rect.with_max_x(r.rect.left() + r.rect.width() * d.clamp(0.0, 1.0)),
                8.0,
                theme::ACCENT.gamma_multiply(0.55),
            );
            p.set(bar, egui::Shape::Vec(vec![whole, part]));
        }
        if r.clicked() {
            self.workspace = Workspace::Export;
        }
    }
    fn tabs(&mut self, ui: &mut Ui, full: egui::Rect, left: f32, right: f32) {
        let list = Workspace::TABS;
        // Centred in the window while it fits.
        let w =
            if right - left > 560.0 { 96.0 } else { ((right - left - 20.0) / list.len() as f32).max(60.0) };
        let total = w * list.len() as f32;
        let x = (full.center().x - total * 0.5).clamp(left + 8.0, (right - total - 8.0).max(left + 8.0));
        let bar = egui::Rect::from_min_size(egui::pos2(x, full.center().y - 17.0), vec2(total, 34.0));
        ui.painter().rect_filled(bar, 10.0, theme::PANEL);
        for (i, ws) in list.iter().enumerate() {
            let r = egui::Rect::from_min_size(bar.min + vec2(w * i as f32, 0.0), vec2(w, bar.height()))
                .shrink(3.0);
            let on = self.workspace == *ws;
            let resp =
                ui.interact(r, ui.scope_id().with(("tab", i)), Sense::click()).on_hover_text(ws.hint());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, ws.name()));
            if on {
                ui.painter().rect_filled(r, 7.0, theme::RAISED_2);
            } else if resp.hovered() {
                ui.painter().rect_filled(r, 7.0, theme::RAISED);
            }
            let c = if on {
                Color32::WHITE
            } else if resp.hovered() {
                theme::TEXT
            } else {
                theme::TEXT_DIM
            };
            ui.painter().text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                format!("{}  {}", ws.icon(), ws.name()),
                if on { theme::semibold(13.5) } else { theme::medium(13.5) },
                c,
            );
            if resp.clicked() {
                self.workspace = *ws;
            }
        }
    }
    fn project_name(&mut self, ui: &mut Ui, width: f32) {
        let dirty = self.is_dirty();
        let id = ui.scope_id().with("project name");
        let editing = ui.data(|d| d.get_temp::<String>(id));
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 0.0);
            ui.vertical(|ui| {
                ui.add_space(4.0);
                let max = if width > 1400.0 { 220.0 } else { 120.0 };
                if let Some(mut s) = editing {
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut s)
                            .desired_width(max)
                            .font(theme::semibold(13.5))
                            .margin(egui::Margin::symmetric(4, 1)),
                    );
                    if r.lost_focus() {
                        ui.data_mut(|d| d.remove_temp::<String>(id));
                        let s = s.trim().to_owned();
                        if !s.is_empty() && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            self.edit("undo.rename", |p| p.name = s);
                        }
                    } else {
                        r.request_focus();
                        ui.data_mut(|d| d.insert_temp(id, s));
                    }
                } else {
                    ui.set_max_width(max);
                    let name = self.editor.project().name.clone();
                    if ui
                        .add(
                            egui::Label::new(RichText::new(&name).font(theme::semibold(13.5)))
                                .truncate()
                                .sense(Sense::click()),
                        )
                        .on_hover_text(t("top.rename.tip"))
                        .clicked()
                    {
                        ui.data_mut(|d| d.insert_temp(id, name));
                    }
                }
                let (txt, col) = if dirty {
                    (t("top.unsaved"), theme::KEY)
                } else if self.files.path.is_some() {
                    (t("top.saved"), theme::OK)
                } else {
                    (t("top.new"), theme::TEXT_FAINT)
                };
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(7.0, 12.0), Sense::hover());
                    ui.painter().circle_filled(r.center() + vec2(0.0, 0.5), 3.0, col);
                    let l = ui
                        .add(
                            egui::Label::new(RichText::new(txt).size(11.0).color(theme::TEXT_DIM))
                                .sense(Sense::click()),
                        )
                        .on_hover_text(self.keys.tip(Command::Save));
                    if l.clicked() && dirty {
                        self.run(&ui.ctx().clone(), Command::Save);
                    }
                });
            });
        });
    }
    fn app_menu(&mut self, ui: &mut Ui) {
        let b = egui::Button::new(RichText::new(icon::LIST).size(19.0))
            .min_size(vec2(36.0, 34.0))
            .fill(theme::PANEL);
        let (r, _) = egui::containers::menu::MenuButton::from_button(b).ui(ui, |ui| {
            ui.set_min_width(250.0);
            let ctx = ui.ctx().clone();
            for c in [Command::New, Command::Open] {
                if widgets::menu_item(
                    ui,
                    if c == Command::New { icon::FILE_PLUS } else { icon::FOLDER_OPEN },
                    c.name(),
                    &self.keys.short(c),
                )
                .clicked()
                {
                    self.run(&ctx, c);
                    ui.close();
                }
            }
            let recent = self.settings.recent.clone();
            ui.add_enabled_ui(!recent.is_empty(), |ui| {
                widgets::submenu(ui, icon::CLOCK_COUNTER_CLOCKWISE, t("menu.recent"), |ui| {
                    for p in &recent {
                        let name = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                        if widgets::menu_item(ui, icon::FILM_SLATE, &name, "")
                            .on_hover_text(p.display().to_string())
                            .clicked()
                        {
                            self.guard(&ctx, dialogs::After::Open(Some(p.clone())));
                            ui.close();
                        }
                    }
                })
            });
            ui.separator();
            for (i, c) in [
                (icon::FLOPPY_DISK, Command::Save),
                (icon::FLOPPY_DISK_BACK, Command::SaveAs),
                (icon::DOWNLOAD_SIMPLE, Command::Import),
            ] {
                if widgets::menu_item(ui, i, c.name(), &self.keys.short(c)).clicked() {
                    self.run(&ctx, c);
                    ui.close();
                }
            }
            ui.separator();
            if widgets::menu_item(ui, icon::GEAR_SIX, t("menu.settings"), "").clicked() {
                self.dialog = Some(Dialog::Settings(Default::default()));
                ui.close();
            }
            if widgets::menu_item(ui, icon::KEYBOARD, Command::Help.name(), &self.keys.short(Command::Help))
                .clicked()
            {
                self.run(&ctx, Command::Help);
                ui.close();
            }
            ui.separator();
            if widgets::menu_item(ui, icon::SIGN_OUT, t("menu.quit"), "").clicked() {
                self.ask_quit(&ctx);
                ui.close();
            }
        });
        r.on_hover_text(t("menu.tip"));
    }
}

/// Empty document with names in the user's language.
pub fn new_project() -> Project {
    Project::new(t("project.untitled"), SequenceSettings::default())
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.show(ui);
    }
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        theme::BG.to_normalized_gamma_f32()
    }
    fn on_exit(&mut self) {
        self.forget_copies();
        if let Err(e) = self.settings.save(&self.config) {
            log::error!("{e:#}");
        }
    }
}
