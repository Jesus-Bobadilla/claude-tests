//! What each command does. Menus, buttons and keys all end here.
use crate::{
    app::{App, Row, Spot, Tool},
    dialogs::{After, Dialog},
    i18n::{t, tf},
    library::{self, Item},
    shortcuts::Command,
    workspaces::{self, Workspace},
};
use ve_core::{
    ops::{Edge, OpError, PlaceMode},
    *,
};

/// Trims keeping the transition and the fades of the clip, which the document drops when something is cut off.
pub fn trim_keeping(
    s: &mut Sequence,
    id: ClipId,
    edge: Edge,
    to: Time,
    ripple: bool,
) -> Result<Time, OpError> {
    let keep: Vec<_> = s
        .with_links(&[id])
        .into_iter()
        .filter_map(|i| s.clip(i))
        .map(|c| (c.id, c.transition_in, c.transition_out, c.audio.fade_in, c.audio.fade_out))
        .collect();
    let r = s.trim(id, edge, to, ripple)?;
    for (i, a, b, fi, fo) in keep {
        let Some(c) = s.clip_mut(i) else { continue };
        let d = c.duration;
        c.transition_in = a.map(|x| Transition { duration: x.duration.min(d), ..x });
        c.transition_out = b.map(|x| Transition { duration: x.duration.min(d), ..x });
        c.audio.fade_in = fi.min(d);
        c.audio.fade_out = fo.min(d - c.audio.fade_in);
    }
    Ok(r)
}

/// Moves the cut between two touching clips. Returns where it ended up.
pub fn roll(s: &mut Sequence, left: ClipId, right: ClipId, to: Time) -> Result<Time, OpError> {
    let cut = s.clip(right).ok_or(OpError::NotFound)?.start;
    if to > cut {
        let got = trim_keeping(s, right, Edge::Start, to, false)?;
        let end = trim_keeping(s, left, Edge::End, got, false)?;
        // The left one may run out of material before.
        if end < got {
            trim_keeping(s, right, Edge::Start, end, false)?;
        }
        Ok(end)
    } else {
        let got = trim_keeping(s, left, Edge::End, to, false)?;
        let start = trim_keeping(s, right, Edge::Start, got, false)?;
        if start > got {
            trim_keeping(s, left, Edge::End, start, false)?;
        }
        Ok(start)
    }
}

/// Takes clips out, closes their place and opens room for them at `at`. This is how clips are reordered.
///
/// Everything moves along, as when inserting, unless something else would be cut or is in the way, like music under several
/// clips. Then only the tracks of these clips move, and the ones linked to them.
pub fn move_inserting(s: &mut Sequence, ids: &[ClipId], at: Time, dtrack: i32) -> Result<(), OpError> {
    let all = s.with_links(ids);
    let main = ids.first().and_then(|i| s.track_of(*i)).map(|t| t.kind).ok_or(OpError::NotFound)?;
    let mut lifted: Vec<(TrackId, Clip)> = vec![];
    let mut set: Vec<TrackId> = vec![];
    for (k, list) in [(TrackKind::Video, &s.video), (TrackKind::Audio, &s.audio)] {
        for (i, track) in list.iter().enumerate() {
            for c in track.clips.iter().filter(|c| all.contains(&c.id)) {
                let row = if k == main && ids.contains(&c.id) { i as i32 + dtrack } else { i as i32 };
                let to = usize::try_from(row).ok().and_then(|r| list.get(r)).ok_or(OpError::NoRoom)?;
                if track.locked || to.locked {
                    return Err(OpError::Locked);
                }
                // Two that end up in the same place would erase each other.
                if lifted.iter().any(|(t, o)| *t == to.id && o.start < c.end() && c.start < o.end()) {
                    return Err(OpError::NoRoom);
                }
                set.extend([track.id, to.id]);
                lifted.push((to.id, c.clone()));
            }
        }
    }
    loop {
        let links: Vec<LinkId> = s
            .tracks()
            .filter(|t| set.contains(&t.id))
            .flat_map(|t| &t.clips)
            .filter_map(|c| c.link)
            .collect();
        let more: Vec<TrackId> = s
            .tracks()
            .filter(|t| {
                !t.locked
                    && !set.contains(&t.id)
                    && t.clips.iter().any(|c| c.link.is_some_and(|l| links.contains(&l)))
            })
            .map(|t| t.id)
            .collect();
        if more.is_empty() {
            break;
        }
        set.extend(more);
    }
    let (a, b) = (
        lifted.iter().map(|c| c.1.start).min().unwrap_or_default(),
        lifted.iter().map(|c| c.1.end()).max().unwrap_or_default(),
    );
    let span = b - a;
    for tr in s.tracks_mut() {
        tr.clips.retain(|c| !all.contains(&c.id));
    }
    let free = |t: &Track| t.clips.iter().all(|c| c.end() <= a || c.start >= b);
    let (every, shut) =
        (s.tracks().filter(|t| !t.locked).all(free), s.tracks().filter(|t| set.contains(&t.id)).all(free));
    // Where it goes once the old place is closed.
    let to = if at < b {
        at.min(a)
    } else if shut {
        at - span
    } else {
        at
    }
    .max(Time::ZERO);
    let closed = |t: Time| if t >= b { t - span } else { t };
    let cuts = s
        .tracks()
        .filter(|t| !t.locked && !set.contains(&t.id))
        .flat_map(|t| &t.clips)
        .any(|c| closed(c.start) < to && to < closed(c.start) + c.duration);
    if every && !cuts {
        s.close_gap(a, b);
        s.open_gap(to, span);
    } else {
        let mine = |t: &&mut Track| set.contains(&t.id);
        if shut {
            for c in s.tracks_mut().filter(mine).flat_map(|t| &mut t.clips) {
                c.start = closed(c.start);
            }
        }
        let under: Vec<ClipId> = s
            .tracks()
            .filter(|t| set.contains(&t.id))
            .flat_map(|t| &t.clips)
            .filter(|c| c.start < to && to < c.end())
            .map(|c| c.id)
            .collect();
        s.split(&under, to)?;
        for c in s.tracks_mut().filter(mine).flat_map(|t| &mut t.clips) {
            if c.start >= to {
                c.start += span;
            }
        }
    }
    for (track, mut c) in lifted {
        c.start += to - a;
        s.place(track, c, PlaceMode::Overwrite)?;
    }
    Ok(())
}

/// Puts values instead of curves, as they are at `t`.
fn flatten(c: &mut Clip, t: Time) {
    fn f<T: anim::Animatable>(a: &mut Animated<T>, t: Time) {
        *a = a.at(t).into();
    }
    let x = &mut c.transform;
    f(&mut x.position, t);
    f(&mut x.scale, t);
    f(&mut x.rotation, t);
    f(&mut x.crop, t);
    f(&mut x.opacity, t);
    for e in &mut c.effects {
        for v in e.params.values_mut() {
            match v {
                ParamValue::Float(a) => f(a, t),
                ParamValue::Color(a) => f(a, t),
                _ => {}
            }
        }
    }
    for m in &mut c.masks {
        f(&mut m.center, t);
        f(&mut m.size, t);
        f(&mut m.rotation, t);
        f(&mut m.feather, t);
    }
}

/// Shapes for changing the speed along a clip.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ramp {
    Accelerate,
    Brake,
    Hero,
}
impl Ramp {
    /// In the order shown.
    pub const ALL: [Ramp; 3] = [Ramp::Accelerate, Ramp::Brake, Ramp::Hero];
    /// Visible name.
    pub fn name(self) -> &'static str {
        t(match self {
            Ramp::Accelerate => "ramp.accelerate",
            Ramp::Brake => "ramp.brake",
            Ramp::Hero => "ramp.hero",
        })
    }
    /// Gives the clip this shape. It keeps its length and shows the same material.
    pub fn apply(self, c: &mut Clip) {
        let used = c.source_advance(c.duration).0.abs() as f64;
        if used == 0.0 {
            return;
        }
        let pts: &[(f64, f64)] = match self {
            Ramp::Accelerate => &[(0.15, 0.5), (0.85, 2.5)],
            Ramp::Brake => &[(0.15, 2.5), (0.85, 0.5)],
            Ramp::Hero => &[(0.3, 2.2), (0.45, 0.35), (0.6, 0.35), (0.75, 2.2)],
        };
        let shape = |k: f64| {
            let mut a = Animated::from(k);
            for (x, v) in pts {
                a.set_key(c.duration.scale(*x), v * k);
            }
            a
        };
        let mut trial = c.clone();
        trial.speed = shape(1.0);
        let k = used / trial.source_advance(c.duration).0.max(1) as f64;
        if c.source_advance(c.duration).0 < 0 {
            c.source_in = (c.source_in - Time(used as i64)).max(Time::ZERO);
        }
        c.speed = shape(k);
    }
}

impl App {
    /// Does a command.
    pub fn run(&mut self, ctx: &egui::Context, c: Command) {
        let fps = self.fps();
        let step = |n: i64| Time::from_frame(n, fps);
        match c {
            Command::PlayPause => self.toggle_play(),
            Command::Pause => self.pause(),
            Command::PlayForward | Command::PlayBack => {
                let dir = if c == Command::PlayForward { 1.0 } else { -1.0 };
                let now = self.engine.rate();
                // Each press doubles the speed, as in every editor.
                let r = if self.engine.is_playing() && now * dir > 0.0 {
                    (now * 2.0).clamp(-8.0, 8.0)
                } else {
                    dir
                };
                self.engine.set_rate(r);
                if !self.engine.is_playing() {
                    self.engine.play();
                }
            }
            Command::PrevFrame => self.step(-step(1)),
            Command::NextFrame => self.step(step(1)),
            Command::Back10 => self.step(-step(10)),
            Command::Forward10 => self.step(step(10)),
            Command::PrevCut | Command::NextCut => {
                self.pause();
                let to = self.editor.project().seq().next_cut(self.playhead, c == Command::NextCut);
                self.seek(to);
            }
            Command::GoStart => self.seek(Time::ZERO),
            Command::GoEnd => {
                let d = self.editor.project().seq().duration();
                self.seek(d);
            }
            Command::MarkIn => {
                let p = self.playhead;
                self.range.0 = Some(p);
                if self.range.1.is_some_and(|b| b <= p) {
                    self.range.1 = None;
                }
            }
            Command::MarkOut => {
                let p = self.playhead;
                self.range.1 = Some(p);
                if self.range.0.is_some_and(|a| a >= p) {
                    self.range.0 = None;
                }
            }
            Command::ClearRange => self.range = (None, None),
            Command::ToggleLoop => {
                self.settings.looping ^= true;
                self.save_settings();
            }

            Command::Undo | Command::Redo
                if self.workspace == Workspace::Texture
                    && workspaces::texture::history(self, c == Command::Redo) => {}
            Command::Undo => self.history(false),
            Command::Redo => self.history(true),
            Command::Copy => self.copy(ctx),
            Command::Cut => {
                self.copy(ctx);
                if !self.sel.clips.is_empty() {
                    self.delete(false);
                }
            }
            Command::Paste => self.paste(),
            Command::PasteAttributes => self.paste_attributes(),
            Command::Duplicate => self.duplicate(),
            Command::SelectAll => {
                let all: Vec<_> = self.editor.project().seq().clips().map(|c| c.id).collect();
                self.select(&all);
            }
            Command::Deselect => {
                self.sel = Default::default();
                self.tool = Tool::Select;
                self.viewer.editing_text = None;
            }
            Command::Delete => self.delete(false),
            Command::RippleDelete => self.delete(true),

            Command::SelectTool => self.tool = Tool::Select,
            Command::BladeTool => self.tool = Tool::Blade,
            Command::Split => self.split_at_playhead(),
            Command::AddMarker => self.toggle_marker(),
            Command::ToggleSnap => {
                self.settings.snapping ^= true;
                self.toasts.info(t(if self.settings.snapping { "toast.snap_on" } else { "toast.snap_off" }));
                self.save_settings();
            }
            Command::Link => self.toggle_link(),
            Command::Compound => self.compound(),
            Command::Freeze => self.freeze(),
            Command::Curves => self.timeline.curves ^= true,
            Command::ZoomIn => self.timeline.zoom_by(1.35, None),
            Command::ZoomOut => self.timeline.zoom_by(1.0 / 1.35, None),
            Command::ZoomFit => self.timeline.fit = true,

            Command::New => self.guard(ctx, After::New),
            Command::Open => self.guard(ctx, After::Open(None)),
            Command::Save => self.save(ctx),
            Command::SaveAs => self.ask_save(ctx),
            Command::Import => self.ask_import(ctx),
            Command::Help => self.dialog = Some(Dialog::Shortcuts),
        }
    }
    fn step(&mut self, d: Time) {
        self.pause();
        self.seek(self.playhead + d);
    }

    /// Cuts the selected clips under the playhead, or everything there when none of them is.
    pub fn split_at_playhead(&mut self) {
        let t = self.playhead;
        let s = self.editor.project().seq();
        let under: Vec<_> = self
            .sel
            .clips
            .iter()
            .copied()
            .filter(|c| s.clip(*c).is_some_and(|c| c.start < t && t < c.end()))
            .collect();
        let any = s.tracks().any(|k| !k.locked && k.clip_at(t).is_some_and(|c| c.start < t));
        if under.is_empty() && !any {
            self.toasts.info(t_("toast.nothing_to_split"));
            return;
        }
        let new = if under.is_empty() {
            Some(self.edit("undo.split", |p| p.seq_mut().split_all(t)))
        } else {
            self.op("undo.split", |s| s.split(&under, t))
        };
        // The right half stays selected: it is what people usually throw away or move next.
        if let Some(n) = new
            && !under.is_empty()
        {
            self.select(&n);
        }
    }
    /// Deletes what is selected: a transition, clips, or files of the project.
    pub fn delete(&mut self, ripple: bool) {
        if let Some((c, e)) = self.sel.transition.take() {
            self.edit("undo.remove_transition", |p| {
                if let Some(c) = p.seq_mut().clip_mut(c) {
                    match e {
                        Edge::Start => c.transition_in = None,
                        Edge::End => c.transition_out = None,
                    }
                }
            });
        } else if !self.sel.clips.is_empty() {
            let ids = std::mem::take(&mut self.sel.clips);
            match self.op("undo.delete", |s| s.delete(&ids, ripple)) {
                None => self.sel.clips = ids,
                Some(false) => self.toasts.info(t("toast.gap_stays")),
                Some(true) => {}
            }
        } else if !self.sel.media.is_empty() {
            let ids = self.sel.media.clone();
            self.ask_remove_media(ids);
        }
    }
    /// Removes files from the project, asking when they are used in a timeline.
    pub fn ask_remove_media(&mut self, ids: Vec<MediaId>) {
        let scenes = scenes_with(self.editor.project(), &ids);
        let used = self
            .editor
            .project()
            .sequences
            .iter()
            .flat_map(|s| s.clips())
            .filter(|c| matches!(c.source, Source::Media(m) if ids.contains(&m)))
            .count();
        if used + scenes > 0 {
            self.dialog = Some(Dialog::RemoveMedia { ids, used, scenes });
        } else {
            self.remove_media(&ids);
        }
    }
    /// Removes files from the project with the clips that use them.
    pub fn remove_media(&mut self, ids: &[MediaId]) {
        self.edit("undo.remove_media", |p| {
            for i in ids {
                p.remove_media(*i);
            }
        });
    }

    /// Copies the selected clips.
    pub fn copy(&mut self, ctx: &egui::Context) {
        if self.sel.clips.is_empty() {
            return;
        }
        self.clipboard = copied(self.editor.project().seq(), &self.sel.clips);
        // The window system only tells about "paste" when its clipboard has something.
        ctx.copy_text(tf("clipboard.clips", &[("n", &self.clipboard.len().to_string())]));
    }
    /// Pastes at the playhead. When something is there it uses free tracks, so nothing is lost.
    pub fn paste(&mut self) {
        if self.clipboard.is_empty() {
            return;
        }
        let p = self.editor.project();
        // What was copied may have been removed from the project since then.
        let there = |s: &Source| match s {
            Source::Media(m) => p.media(*m).is_some(),
            Source::Sequence(q) => p.sequence(*q).is_some(),
            Source::Scene(c) => p.scene(*c).is_some(),
            _ => true,
        };
        let clips: Vec<Copied> = self.clipboard.iter().filter(|c| there(&c.clip.source)).cloned().collect();
        if clips.is_empty() {
            self.toasts.error(t("toast.paste_gone"));
            return;
        }
        if clips.iter().any(|c| matches!(c.clip.source, Source::Sequence(q) if p.would_loop(p.seq().id, q))) {
            self.toasts.error(t("toast.loop"));
            return;
        }
        let at = self.playhead;
        if let Some(ids) = self.op("undo.paste", |s| paste_free(s, clips, at)) {
            self.select(&ids);
            let end = self.end_of(&ids);
            self.seek(end);
        }
    }
    fn end_of(&self, ids: &[ClipId]) -> Time {
        ids.iter()
            .filter_map(|i| self.editor.project().seq().clip(*i))
            .map(|c| c.end())
            .max()
            .unwrap_or(self.playhead)
    }
    /// Gives the look and sound of the copied clip to the selected ones.
    pub fn paste_attributes(&mut self) {
        let Some(from) = self.clipboard.first().map(|c| c.clip.clone()) else { return };
        let sound = self
            .clipboard
            .iter()
            .map(|c| &c.clip)
            .find(|c| c.audio != ClipAudio::default())
            .unwrap_or(&from)
            .audio
            .clone();
        let ids = self.sel.clips.clone();
        self.edit("undo.paste_attributes", |p| {
            for id in &ids {
                let s = p.seq_mut();
                let video = s.track_of(*id).is_some_and(|t| t.kind == TrackKind::Video);
                let Some(c) = s.clip_mut(*id) else { continue };
                if video {
                    c.transform = from.transform.clone();
                    c.blend = from.blend;
                    c.masks = from.masks.clone();
                    c.effects = from
                        .effects
                        .iter()
                        .cloned()
                        .map(|mut e| {
                            e.id = EffectId::new();
                            e
                        })
                        .collect();
                } else {
                    c.audio = sound.clone();
                }
            }
        });
    }
    /// Copies the selected clips right after themselves.
    pub fn duplicate(&mut self) {
        if self.sel.clips.is_empty() {
            return;
        }
        let clips = copied(self.editor.project().seq(), &self.sel.clips);
        let at = self.end_of(&self.sel.clips);
        if let Some(ids) = self.op("undo.duplicate", |s| paste_free(s, clips, at)) {
            self.select(&ids);
        }
    }

    /// Adds a marker at the playhead, or removes the one that is there.
    pub fn toggle_marker(&mut self) {
        let at = self.playhead;
        let name = tf("marker.name", &[("n", &(self.editor.project().seq().markers.len() + 1).to_string())]);
        self.edit("undo.marker", |p| {
            let m = &mut p.seq_mut().markers;
            if m.iter().any(|x| x.t == at) {
                m.retain(|x| x.t != at);
            } else {
                m.push(Marker { id: MarkerId::new(), t: at, name, color: [0.36, 0.78, 0.95] });
                m.sort_by_key(|x| x.t);
            }
        });
    }
    /// Joins the selected clips so that they move together, or separates them.
    pub fn toggle_link(&mut self) {
        let ids = self.sel.clips.clone();
        let s = self.editor.project().seq();
        let linked = ids.iter().filter_map(|i| s.clip(*i)).any(|c| c.link.is_some());
        if linked {
            self.edit("undo.unlink", |p| p.seq_mut().unlink(&ids));
        } else if ids.len() > 1 {
            self.edit("undo.link", |p| p.seq_mut().link(&ids));
        }
    }
    /// Separates picture and sound and leaves the sound selected.
    pub fn detach_audio(&mut self) {
        let ids = self.sel.clips.clone();
        self.edit("undo.detach", |p| p.seq_mut().unlink(&ids));
        let a = self.audio_selection();
        if !a.is_empty() {
            self.select(&a);
        }
    }
    /// Turns the selected clips into one that contains them.
    pub fn compound(&mut self) {
        if self.sel.clips.is_empty() {
            return;
        }
        let ids = self.sel.clips.clone();
        let name = tf("compound.name", &[("n", &self.editor.project().sequences.len().to_string())]);
        match self.edit("undo.compound", |p| p.make_compound(&ids, &name)) {
            Some(id) => {
                self.sync();
                self.select(&[id]);
            }
            None => self.toasts.error(OpError::Locked.to_string()),
        }
    }
    /// Changes the speed of the selected clips. 0 freezes, negative goes backwards.
    pub fn set_speed(&mut self, v: f64) {
        let ids = self.sel.clips.clone();
        self.op("undo.speed", |s| {
            let mut done: Vec<ClipId> = vec![];
            for i in &ids {
                if !done.contains(i) {
                    done.extend(s.with_links(&[*i]));
                    s.set_speed(*i, v)?;
                }
            }
            Ok(())
        });
    }
    /// Gives a speed shape to the selected clips. Picture and sound get the same.
    pub fn set_ramp(&mut self, r: Ramp) {
        let ids = self.sel.clips.clone();
        self.edit("undo.speed", |p| {
            for i in &ids {
                if let Some(c) = p.seq_mut().clip_mut(*i).filter(|c| !c.is_still()) {
                    r.apply(c);
                }
            }
        });
    }
    /// Plays the selected clips backwards, or forwards again.
    pub fn reverse(&mut self) {
        let s = self.editor.project().seq();
        let v = self.sel.clips.first().and_then(|c| s.clip(*c)).map_or(1.0, |c| c.speed.at(Time::ZERO));
        self.set_speed(if v == 0.0 { -1.0 } else { -v });
    }
    /// Holds the frame under the playhead for two seconds and then goes on.
    pub fn freeze(&mut self) {
        let t = self.playhead;
        let s = self.editor.project().seq();
        let hit = |c: &&Clip| {
            c.contains(t) && matches!(c.source, Source::Media(_) | Source::Sequence(_)) && !c.is_still()
        };
        let target = self
            .visual_selection()
            .into_iter()
            .filter_map(|i| s.clip(i))
            .find(hit)
            .or_else(|| s.video.iter().rev().filter_map(|k| k.clip_at(t)).find(hit))
            .cloned();
        let Some(c) = target else {
            self.toasts.info(t_("toast.nothing_to_freeze"));
            return;
        };
        let Some(track) = s.track_of(c.id).map(|t| t.id) else { return };
        let dur = Time::from_secs(2.0).snap_to_frame(self.fps());
        let id = self.op("undo.freeze", |s| {
            let mut f = c.clone();
            flatten(&mut f, c.local(t));
            f.id = ClipId::new();
            f.name = tf("freeze.name", &[("name", &c.name)]);
            f.link = None;
            (f.source_in, f.speed) = (c.source_time(t), 0.0.into());
            (f.start, f.duration) = (t, dur);
            (f.transition_in, f.transition_out) = (None, None);
            s.place(track, f, PlaceMode::Insert)
        });
        if let Some(id) = id {
            self.select(&[id]);
        }
    }

    /// Leaves something from the left panel in the timeline.
    pub fn place(&mut self, item: &Item, spot: Spot) {
        match item {
            Item::Effect(id) => self.add_effect(id),
            Item::Transition(k) => self.add_transition(*k, None),
            Item::Media(ids) => {
                self.place_files(ids, spot, false);
            }
            _ => {
                if let Some(n) = self.place_made(item, spot) {
                    self.select(&n);
                    // Titles that appear little by little would look like an empty box at their first frame.
                    let intro = n.first().and_then(|c| self.editor.project().seq().clip(*c)).and_then(|c| {
                        match &c.source {
                            Source::Text(x) if x.animation != TextAnimation::None => {
                                Some((c.start, c.start + x.animation_time))
                            }
                            _ => None,
                        }
                    });
                    if let Some((from, to)) = intro
                        && !self.engine.is_playing()
                        && self.playhead >= from
                        && self.playhead < to
                    {
                        self.seek(to);
                    }
                }
            }
        }
    }
    /// Same as clicking twice on it: at the playhead, where it fits.
    pub fn add(&mut self, item: &Item) {
        let spot = Spot { time: self.playhead, row: None, insert: false };
        // So that adding several files puts them one after the other. Not with music, which goes under everything.
        if let Item::Media(ids) = item {
            self.place_files(ids, spot, true);
        } else {
            self.place(item, spot);
        }
    }
    /// Places files one after the other, and the playhead after them if it has to `follow`. Those after a model that is
    /// still being read wait for it. Returns where the last one ends, if it was placed now.
    pub fn place_files(&mut self, ids: &[MediaId], spot: Spot, follow: bool) -> Option<Time> {
        let seq = self.editor.project().seq().id;
        // What was added before and is not there yet goes first.
        if follow && let Some(w) = self.placing.iter_mut().find(|w| w.follow && w.seq == seq) {
            w.ids.extend(ids);
            return None;
        }
        let mut w = Placing { ids: ids.iter().copied().collect(), spot, seq, follow, done: vec![] };
        if !self.place_line(&mut w) {
            self.placing.push(w);
            return None;
        }
        (!w.done.is_empty()).then(|| self.end_of(&w.done))
    }
    /// Places the files that were waiting for a model and can go now.
    pub fn place_waiting(&mut self) {
        for mut w in std::mem::take(&mut self.placing) {
            if !self.place_line(&mut w) {
                self.placing.push(w);
            }
        }
    }
    /// Places what it can from the beginning of a line. Returns whether there is nothing left to wait for.
    fn place_line(&mut self, w: &mut Placing) -> bool {
        let p = self.editor.project();
        // It waits while another timeline is open, and nothing can be done if its own is gone.
        if p.sequence(w.seq).is_none() {
            return true;
        }
        if p.seq().id != w.seq {
            return false;
        }
        let before = w.done.len();
        let mut wait = false;
        while let Some(id) = w.ids.front().copied() {
            let Some(kind) = self.editor.project().media(id).map(|m| m.kind) else {
                w.ids.pop_front();
                continue;
            };
            let new = if kind == MediaKind::Model {
                match workspaces::scene3d::scene_of_model(self, id) {
                    None => {
                        wait = true;
                        break;
                    }
                    Some(Ok(sc)) => self.place_clip(w.spot, false, |p, start| {
                        let c = Clip::new(
                            sc.name.clone(),
                            Source::Scene(sc.id),
                            start,
                            sc.duration.snap_to_frame(p.seq().settings.fps),
                        );
                        p.scenes.push(sc);
                        Some(c)
                    }),
                    Some(Err(e)) => {
                        self.toasts.error(e);
                        w.ids.pop_front();
                        continue;
                    }
                }
            } else {
                self.place_media(id, w.spot)
            };
            let Some(new) = new else { break };
            w.ids.pop_front();
            w.spot.time = self.end_of(&new);
            w.done.extend(new);
        }
        if w.done.len() > before {
            self.select(&w.done);
            if w.follow && !self.visual_selection().is_empty() {
                let e = self.end_of(&w.done);
                self.pause();
                self.seek(e);
            }
        }
        !wait
    }
    fn place_media(&mut self, id: MediaId, spot: Spot) -> Option<Vec<ClipId>> {
        let fresh = self.editor.project().seq().clips().next().is_none()
            && self.seq_settings() == SequenceSettings::default();
        let info = self.editor.project().media(id).map(|m| (m.kind, m.info.clone()))?;
        let mut adapted = None;
        let r = self.editor.edit(t("undo.place"), |p| {
            if fresh && info.0 == MediaKind::Video && info.1.width > 1 && info.1.height > 1 {
                let s = &mut p.seq_mut().settings;
                let new = SequenceSettings {
                    width: info.1.width & !1,
                    height: info.1.height & !1,
                    fps: FrameRate::from_f64(info.1.fps.as_f64().clamp(10.0, 120.0)),
                    ..s.clone()
                };
                if new != *s {
                    adapted = Some(tf(
                        "toast.adapted",
                        &[
                            ("w", &new.width.to_string()),
                            ("h", &new.height.to_string()),
                            ("fps", &crate::i18n::number(new.fps.as_f64(), 2)),
                        ],
                    ));
                    *s = new;
                }
            }
            let start = spot.time.snap_to_frame(p.seq().settings.fps);
            let (v, a) = p.clips_for(id, start);
            let s = p.seq_mut();
            let before = s.clone();
            let end = start + v.as_ref().or(a.as_ref()).map_or(Time::ZERO, |c| c.duration);
            let (vr, ar) = match spot.row {
                Some(Row::Video(i)) => (Some(i), None),
                Some(Row::Audio(i)) => (None, Some(i)),
                None => (None, None),
            };
            let vt = v.map(|c| (row_or_free(s, TrackKind::Video, vr, start, end, spot.insert), c));
            let at = a.map(|c| (row_or_free(s, TrackKind::Audio, ar, start, end, spot.insert), c));
            let r = s.place_pair(vt, at, if spot.insert { PlaceMode::Insert } else { PlaceMode::Overwrite });
            if r.is_err() {
                *s = before;
            }
            r
        });
        if let Some(s) = adapted {
            self.toasts.info(s);
        }
        match r {
            Ok(v) => Some(v),
            Err(e) => {
                self.toasts.error(e.to_string());
                None
            }
        }
    }
    fn place_made(&mut self, item: &Item, spot: Spot) -> Option<Vec<ClipId>> {
        let over = matches!(item, Item::Text(_) | Item::Element(library::Element::Adjustment));
        self.place_clip(spot, over, |p, start| library::clip_for(p, item, start))
    }
    /// Places a clip that `make` adds to the project, all in one step. With `over` it leaves the first track for the videos.
    fn place_clip(
        &mut self,
        spot: Spot,
        over: bool,
        make: impl FnOnce(&mut Project, Time) -> Option<Clip>,
    ) -> Option<Vec<ClipId>> {
        let start = spot.time.snap_to_frame(self.fps());
        let r = self.editor.edit(t("undo.place"), |p| {
            let before = p.clone();
            let c = make(p, start)?;
            let s = p.seq_mut();
            let end = c.end();
            let track = match spot.row {
                Some(Row::Video(i)) => row_or_free(s, TrackKind::Video, Some(i), start, end, spot.insert),
                _ => {
                    // Over everything that is there, otherwise it would not be seen.
                    let above = s
                        .video
                        .iter()
                        .rposition(|t| t.clips.iter().any(|c| c.start < end && c.end() > start))
                        .map_or(0, |i| i + 1);
                    let above = above.max(usize::from(over && s.video.len() > 1));
                    s.free_track(TrackKind::Video, start, end, above)
                }
            };
            let r = s.place(track, c, if spot.insert { PlaceMode::Insert } else { PlaceMode::Overwrite });
            if r.is_err() {
                *p = before;
            }
            Some(r)
        });
        match r? {
            Ok(id) => Some(vec![id]),
            Err(e) => {
                self.toasts.error(e.to_string());
                None
            }
        }
    }

    /// Adds an effect to the selected clips it can be used on.
    pub fn add_effect(&mut self, id: &str) {
        let Some(d) = effects::def(id) else { return };
        let ids = if d.category == effects::Category::Audio {
            self.audio_selection()
        } else {
            self.visual_selection()
        };
        if ids.is_empty() {
            self.toasts.info(t_(if d.category == effects::Category::Audio {
                "toast.select_audio"
            } else {
                "toast.select_video"
            }));
            return;
        }
        let mut first = None;
        self.edit("undo.add_effect", |p| {
            for i in &ids {
                if let (Some(c), Some(e)) = (p.seq_mut().clip_mut(*i), Effect::new(id)) {
                    first.get_or_insert(e.id);
                    c.effects.push(e);
                }
            }
        });
        self.inspector.reveal = first;
        self.toasts.success(tf("toast.effect_added", &[("name", library::effect_name(id))]));
    }
    /// Puts a transition at an edge of a clip, or where it makes most sense for the selection and the playhead.
    pub fn add_transition(&mut self, kind: TransitionKind, at: Option<(ClipId, Edge)>) {
        let s = self.editor.project().seq();
        let mut spots = vec![];
        if let Some(a) = at.or(self.sel.transition) {
            spots.push(a);
        } else {
            let sel = self.visual_selection();
            if sel.is_empty() {
                // The nearest cut of the picture, no further than 5 s.
                let ph = self.playhead;
                spots.extend(
                    s.video
                        .iter()
                        .filter(|t| !t.locked)
                        .flat_map(|t| &t.clips)
                        .flat_map(|c| [(c.id, Edge::Start, c.start), (c.id, Edge::End, c.end())])
                        .filter(|x| (x.2 - ph).abs() <= Time::from_secs(5.0))
                        .min_by_key(|x| (x.2 - ph).abs())
                        .map(|x| (x.0, x.1)),
                );
            } else {
                spots.extend(sel.into_iter().map(|c| (c, Edge::Start)));
            }
        }
        if spots.is_empty() {
            self.toasts.info(t_("toast.select_for_transition"));
            return;
        }
        let mut last = None;
        self.edit("undo.add_transition", |p| {
            for (c, e) in spots {
                last = set_transition(p.seq_mut(), c, e, Some(kind)).or(last);
            }
        });
        if let Some(l) = last {
            self.sel = Default::default();
            self.sel.transition = Some(l);
        } else {
            self.toasts.error(OpError::Locked.to_string());
        }
    }
}
/// Files going to the timeline one after the other, while some model among them is being read.
pub struct Placing {
    ids: std::collections::VecDeque<MediaId>,
    /// Where the next one goes.
    spot: Spot,
    /// Timeline they were left in.
    pub seq: SequenceId,
    /// The playhead goes after them.
    follow: bool,
    done: Vec<ClipId>,
}

/// `t`, for functions where `t` is a time.
fn t_(k: &str) -> &'static str {
    t(k)
}

/// Sets or replaces a transition. At the end of a clip that touches another one it belongs to the next clip, so that they mix.
/// Returns the clip and edge that got it.
pub fn set_transition(
    s: &mut Sequence,
    clip: ClipId,
    edge: Edge,
    kind: Option<TransitionKind>,
) -> Option<(ClipId, Edge)> {
    let track = s.track_of(clip).filter(|t| !t.locked)?;
    let i = track.clips.iter().position(|c| c.id == clip)?;
    let c = &track.clips[i];
    let next = track.clips.get(i + 1).filter(|n| n.start == c.end());
    let (id, edge, partner) = match (edge, next) {
        (Edge::End, Some(n)) => (n.id, Edge::Start, Some(c.duration)),
        (Edge::Start, _) => (
            clip,
            edge,
            i.checked_sub(1).map(|j| &track.clips[j]).filter(|p| p.end() == c.start).map(|p| p.duration),
        ),
        _ => (clip, edge, None),
    };
    let fps = s.settings.fps;
    let c = s.clip_mut(id)?;
    let old = if edge == Edge::Start { c.transition_in } else { c.transition_out };
    let duration = old
        .map_or(Time::from_secs(1.0), |t| t.duration)
        .min(c.duration.scale(0.5))
        .min(partner.unwrap_or(Time::MAX))
        .snap_to_frame(fps)
        .max(fps.frame_duration());
    let new = kind.map(|kind| Transition { kind, duration });
    if edge == Edge::Start {
        c.transition_in = new
    } else {
        c.transition_out = new
    }
    Some((id, edge))
}

/// Track of a row, creating it when it is one past the last. Without a row, the first one with room.
fn row_or_free(
    s: &mut Sequence,
    kind: TrackKind,
    row: Option<usize>,
    from: Time,
    to: Time,
    insert: bool,
) -> TrackId {
    let list = if kind == TrackKind::Video { &s.video } else { &s.audio };
    match row {
        Some(r) => match list.get(r) {
            Some(t) => t.id,
            None => s.add_track(kind),
        },
        None if insert => list.iter().find(|t| !t.locked).map(|t| t.id).unwrap_or_else(|| s.add_track(kind)),
        None => s.free_track(kind, from, to, 0),
    }
}

/// A clip in the clipboard. Its time starts at the first of the group.
#[derive(Clone, Debug)]
pub struct Copied {
    /// Kind of track it was on.
    pub kind: TrackKind,
    /// Which one of them, from the first.
    pub row: usize,
    pub clip: Clip,
}

/// Copies of some clips and of the ones linked to them.
fn copied(s: &Sequence, ids: &[ClipId]) -> Vec<Copied> {
    let place = |t: TrackId| {
        [(TrackKind::Video, &s.video), (TrackKind::Audio, &s.audio)]
            .into_iter()
            .find_map(|(k, l)| l.iter().position(|x| x.id == t).map(|i| (k, i)))
    };
    s.copy(ids)
        .into_iter()
        .filter_map(|(t, clip)| place(t).map(|(kind, row)| Copied { kind, row, clip }))
        .collect()
}

/// Pastes each clip on its track, or on the next one with room. Clips of different tracks never end up on the same one, and
/// what was over keeps being over.
fn paste_free(s: &mut Sequence, clips: Vec<Copied>, at: Time) -> Result<Vec<ClipId>, OpError> {
    let mut map: Vec<((TrackKind, usize), TrackId)> = vec![];
    for (kind, row) in clips.iter().map(|c| (c.kind, c.row)) {
        if map.iter().any(|m| m.0 == (kind, row)) {
            continue;
        }
        let group = || clips.iter().filter(|c| (c.kind, c.row) == (kind, row)).map(|c| &c.clip);
        let (a, b) = (
            group().map(|c| c.start + at).min().unwrap_or(at),
            group().map(|c| c.end() + at).max().unwrap_or(at),
        );
        let list = if kind == TrackKind::Video { &s.video } else { &s.audio };
        let taken = list.iter().rposition(|t| map.iter().any(|m| m.1 == t.id)).map_or(0, |i| i + 1);
        let first = row.min(list.len().saturating_sub(1)).max(taken);
        map.push(((kind, row), s.free_track(kind, a, b, first)));
    }
    // Pasted twice, the second group is not linked to the first one.
    let mut links: std::collections::HashMap<LinkId, LinkId> = Default::default();
    clips
        .into_iter()
        .map(|Copied { kind, row, mut clip }| {
            clip.start += at;
            clip.id = ClipId::new();
            clip.link = clip.link.map(|l| *links.entry(l).or_insert_with(LinkId::new));
            for e in &mut clip.effects {
                e.id = EffectId::new();
            }
            let to = map.iter().find(|m| m.0 == (kind, row)).map(|m| m.1).ok_or(OpError::NotFound)?;
            s.place(to, clip, PlaceMode::Overwrite)
        })
        .collect()
}

/// How many 3D scenes need some of these files: models, pictures, videos or panoramas.
fn scenes_with(p: &Project, ids: &[MediaId]) -> usize {
    let skies: Vec<_> = ids.iter().filter_map(|i| p.media(*i)).map(|m| &m.path).collect();
    let look = |m: &Material| {
        [&m.base_texture, &m.metal_rough_texture, &m.normal_texture, &m.emissive_texture]
            .into_iter()
            .flatten()
            .any(
                |r| matches!(r, TextureRef::Image(i) | TextureRef::Video { media: i, .. } if ids.contains(i)),
            )
    };
    let node = |n: &Node| match &n.kind {
        NodeKind::Model(m) => ids.contains(&m.media) || m.materials.values().any(look),
        NodeKind::Shape { material, .. } => look(material),
        _ => false,
    };
    p.scenes
        .iter()
        .filter(|s| {
            s.environment.hdri.as_ref().is_some_and(|h| skies.contains(&h)) || s.nodes.iter().any(node)
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn f(n: i64) -> Time {
        Time::from_frame(n, FrameRate::FPS_30)
    }
    fn clip(start: i64, len: i64, source: i64) -> Clip {
        let mut c = Clip::new("m", Source::Media(MediaId(1)), f(start), f(len));
        c.source_len = Some(f(source));
        c
    }
    fn starts(t: &Track) -> Vec<(i64, i64)> {
        t.clips
            .iter()
            .map(|c| (c.start.to_frame(FrameRate::FPS_30), c.duration.to_frame(FrameRate::FPS_30)))
            .collect()
    }
    fn seq(clips: &[(i64, i64, i64)]) -> (Sequence, Vec<ClipId>) {
        let mut s = Sequence::new("s", SequenceSettings::default());
        let v = s.video[0].id;
        let ids =
            clips.iter().map(|c| s.place(v, clip(c.0, c.1, c.2), PlaceMode::Overwrite).unwrap()).collect();
        (s, ids)
    }
    #[test]
    fn roll_moves_the_cut_until_the_material_ends() {
        let (mut s, ids) = seq(&[(0, 50, 60), (50, 50, 80)]);
        assert_eq!(roll(&mut s, ids[0], ids[1], f(90)).unwrap(), f(60));
        assert_eq!(starts(&s.video[0]), [(0, 60), (60, 40)]);
        assert_eq!(roll(&mut s, ids[0], ids[1], f(20)).unwrap(), f(50));
        assert_eq!(starts(&s.video[0]), [(0, 50), (50, 50)]);
    }
    #[test]
    fn reordering_closes_the_old_place() {
        let (mut s, ids) = seq(&[(0, 30, 30), (30, 20, 20), (50, 10, 10)]);
        move_inserting(&mut s, &[ids[0]], f(50), 0).unwrap();
        assert_eq!(s.video[0].clips.iter().map(|c| c.id).collect::<Vec<_>>(), [ids[1], ids[0], ids[2]]);
        assert_eq!(starts(&s.video[0]), [(0, 20), (20, 30), (50, 10)]);
        move_inserting(&mut s, &[ids[2]], f(0), 0).unwrap();
        assert_eq!(starts(&s.video[0]), [(0, 10), (10, 20), (30, 30)]);
        assert!(s.validate().is_ok());
    }
    /// A clip on some track, from the first one.
    fn put(s: &mut Sequence, kind: TrackKind, row: usize, at: i64, len: i64) -> ClipId {
        let t = if kind == TrackKind::Video { s.video[row].id } else { s.audio[row].id };
        s.place(t, clip(at, len, len), PlaceMode::Overwrite).unwrap()
    }
    #[test]
    fn music_under_several_clips_stays_when_they_are_reordered() {
        let (mut s, ids) = seq(&[(0, 50, 50), (50, 50, 50), (100, 50, 50)]);
        put(&mut s, TrackKind::Audio, 0, 0, 150);
        move_inserting(&mut s, &[ids[2]], f(0), 0).unwrap();
        assert_eq!(s.video[0].clips.iter().map(|c| c.id).collect::<Vec<_>>(), [ids[2], ids[0], ids[1]]);
        assert_eq!(
            (starts(&s.video[0]), starts(&s.audio[0])),
            (vec![(0, 50), (50, 50), (100, 50)], vec![(0, 150)])
        );
        assert!(s.validate().is_ok());
    }
    #[test]
    fn the_sound_of_the_other_clips_follows_them() {
        // The one that moves has no sound of its own, and the music does not let everything move.
        let (mut s, ids) = seq(&[(0, 50, 50), (50, 50, 50), (100, 50, 50)]);
        s.add_track(TrackKind::Audio);
        for i in 0..2 {
            let a = put(&mut s, TrackKind::Audio, 0, i as i64 * 50, 50);
            s.link(&[ids[i], a]);
        }
        put(&mut s, TrackKind::Audio, 1, 0, 150);
        move_inserting(&mut s, &[ids[2]], f(0), 0).unwrap();
        assert_eq!((starts(&s.audio[0]), starts(&s.audio[1])), (vec![(50, 50), (100, 50)], vec![(0, 150)]));
    }
    #[test]
    fn linked_clips_do_not_erase_each_other() {
        let (mut s, ids) = seq(&[(0, 50, 50)]);
        let over = put(&mut s, TrackKind::Video, 1, 10, 20);
        s.link(&[ids[0], over]);
        let before = s.clone();
        assert_eq!(move_inserting(&mut s, &[ids[0]], f(0), 1), Err(OpError::NoRoom));
        assert!(s == before);
    }
    #[test]
    fn pasted_clips_do_not_erase_each_other() {
        let (mut s, ids) = seq(&[(0, 50, 50), (100, 50, 50)]);
        let title = put(&mut s, TrackKind::Video, 1, 0, 50);
        let two = copied(&s, &[ids[0], title]);
        let new = paste_free(&mut s, two, f(100)).unwrap();
        let rows: Vec<_> = new
            .iter()
            .map(|i| s.video.iter().position(|t| t.clips.iter().any(|c| c.id == *i)).unwrap())
            .collect();
        assert_eq!(rows, [1, 2], "both are there and the title is still over the picture");
        assert_eq!(s.clips().count(), 5);
    }
    #[test]
    fn pasting_in_another_sequence_keeps_the_kind_and_the_links() {
        let (mut s, ids) = seq(&[(0, 50, 50)]);
        let sound = put(&mut s, TrackKind::Audio, 0, 0, 50);
        s.link(&[ids[0], sound]);
        let both = copied(&s, &[ids[0]]);
        let (mut o, _) = seq(&[]);
        paste_free(&mut o, both.clone(), f(0)).unwrap();
        paste_free(&mut o, both, f(50)).unwrap();
        assert_eq!(
            (starts(&o.video[0]), starts(&o.audio[0])),
            (vec![(0, 50), (50, 50)], vec![(0, 50), (50, 50)])
        );
        let l: Vec<_> = o.clips().map(|c| c.link).collect();
        assert!(l[0].is_some() && l[0] == l[2] && l[1] == l[3] && l[0] != l[1], "{l:?}");
    }
    #[test]
    fn ramps_show_the_same_material() {
        for r in Ramp::ALL {
            let mut c = clip(0, 90, 90);
            r.apply(&mut c);
            assert!((c.source_advance(c.duration) - f(90)).abs() < f(1), "{r:?}");
            assert!(c.speed.is_animated());
        }
    }
    #[test]
    fn transitions_at_a_cut_belong_to_the_next_clip() {
        let (mut s, ids) = seq(&[(0, 50, 50), (50, 20, 20)]);
        assert_eq!(
            set_transition(&mut s, ids[0], Edge::End, Some(TransitionKind::Dissolve)),
            Some((ids[1], Edge::Start))
        );
        assert_eq!(s.clip(ids[1]).unwrap().transition_in.unwrap().duration, f(10));
        assert_eq!(
            set_transition(&mut s, ids[1], Edge::End, Some(TransitionKind::FadeBlack)),
            Some((ids[1], Edge::End))
        );
    }
}
