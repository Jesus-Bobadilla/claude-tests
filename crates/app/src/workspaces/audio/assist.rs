//! Helpers that do in one click what would need several controls: lowering the music when somebody speaks, and leaving the
//! volume of the whole video, or of one clip, where it should be.
use super::{
    desk::{self, Channel, Owner, TOP, is_duck},
    presets,
};
use crate::{
    app::App,
    i18n::{number, t, tf},
    theme::{self, icon},
    widgets,
};
use egui::{Align2, Color32, Rect, RichText, Sense, Ui, pos2, vec2};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    mpsc,
};
use ve_audio::Loudness;
use ve_core::*;

/// Level from which the voice lowers the music.
pub const DUCK_FROM: f32 = -38.0;
/// How much the music goes down: less, normal, more.
const RATIOS: [f32; 3] = [1.5, 2.2, 5.0];
/// Loudness for a clip alone.
const CLIP_TARGET: f64 = -16.0;
/// Highest peak left, in dB.
const CEILING: f32 = -1.0;
/// Where the video will be seen and the loudness used there.
const TARGETS: [(f64, &str); 3] = [(-14.0, "internet"), (-16.0, "podcast"), (-23.0, "tv")];

/// State of the helpers.
#[derive(Default)]
pub struct State {
    voice: Option<TrackId>,
    music: Option<TrackId>,
    /// Index in [`RATIOS`].
    amount: Option<usize>,
    target: usize,
    /// Last measure and the project it belongs to.
    measured: Option<(Loudness, Arc<Project>)>,
    /// Revision that was compared, and whether the sound is still the same.
    fresh: Option<(u64, bool)>,
    job: Option<Job>,
}
impl State {
    /// Clips being measured.
    pub fn busy_with_clips(&self) -> bool {
        self.job.as_ref().is_some_and(|j| j.clips)
    }
    fn stop(&mut self) {
        if let Some(j) = self.job.take() {
            j.cancel.store(true, Relaxed);
        }
    }
}
impl Drop for State {
    fn drop(&mut self) {
        self.stop();
    }
}

enum Done {
    Mix(Loudness),
    Clips(Vec<(ClipId, Loudness)>),
}
struct Job {
    rx: mpsc::Receiver<Result<Done, String>>,
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicU32>,
    project: Arc<Project>,
    clips: bool,
}

/// Measures in another thread: the whole active sequence, or each of these clips alone.
fn start(app: &mut App, ctx: &egui::Context, clips: Vec<ClipId>) {
    app.audio.assist.stop();
    let project = app.editor.snapshot();
    let (tx, rx) = mpsc::channel();
    let (cancel, progress) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(0)));
    let job = Job {
        rx,
        cancel: cancel.clone(),
        progress: progress.clone(),
        project: project.clone(),
        clips: !clips.is_empty(),
    };
    let ctx = ctx.clone();
    let work = move || {
        let mut src = ve_media::AudioServer::new();
        src.set_media(&project.media);
        let n = clips.len().max(1) as f32;
        let mut part = 0.0;
        let mut measure = |p: &Project, end: Time| {
            let r = ve_audio::analyze(p, p.active, (Time::ZERO, end), &mut src, &mut |k| {
                let now = ((part + k) / n * 200.0) as u32;
                if progress.swap(now, Relaxed) != now {
                    ctx.request_repaint();
                }
                !cancel.load(Relaxed)
            });
            part += 1.0;
            r.map_err(|e| format!("{e:#}"))
        };
        let r = if clips.is_empty() {
            measure(&project, project.seq().duration()).map(Done::Mix)
        } else {
            clips
                .iter()
                .filter_map(|id| alone(&project, *id).map(|(p, end)| measure(&p, end).map(|l| (*id, l))))
                .collect::<Result<Vec<_>, _>>()
                .map(Done::Clips)
        };
        // A file that cannot be read sounds like silence, and the result would be wrong.
        let r = match src.take_errors().first() {
            Some((_, e)) => Err(e.clone()),
            None => r,
        };
        let _ = tx.send(r);
        ctx.request_repaint();
    };
    match std::thread::Builder::new().name("loudness".into()).spawn(work) {
        Ok(_) => app.audio.assist.job = Some(job),
        Err(e) => app.toasts.error(tf("audio.level.failed", &[("error", &e.to_string())])),
    }
}

/// A project where only one clip sounds, from the beginning and without changes of volume by hand.
fn alone(p: &Project, id: ClipId) -> Option<(Project, Time)> {
    let mut c = p.seq().clip(id)?.clone();
    c.start = Time::ZERO;
    (c.transition_in, c.transition_out, c.enabled) = (None, None, true);
    c.audio.pan = 0.0.into();
    if !c.audio.volume_db.is_animated() {
        c.audio.volume_db = 0.0.into();
    }
    let end = c.duration;
    let mut p = p.clone();
    let s = p.seq_mut();
    (s.video, s.buses, s.master) = (vec![], vec![], Master::default());
    let mut tr = Track::new(TrackKind::Audio, "");
    tr.clips.push(c);
    s.audio = vec![tr];
    Some((p, end))
}
/// dB that leave a clip with the right loudness without going over the limit.
fn clip_gain(l: &Loudness) -> f32 {
    ve_audio::gain_to_target(l, CLIP_TARGET).min(CEILING - l.true_peak_db as f32)
}

/// Asks for the right volume for these clips.
pub fn normalize(app: &mut App, ctx: &egui::Context, clips: Vec<ClipId>) {
    if !clips.is_empty() {
        start(app, ctx, clips);
    }
}

/// Takes what the thread has finished. Call it in every frame.
pub fn tick(app: &mut App) {
    let Some(j) = &app.audio.assist.job else { return };
    let r = match j.rx.try_recv() {
        Ok(r) => r,
        Err(mpsc::TryRecvError::Empty) => return,
        Err(_) => Err(String::new()),
    };
    let project = j.project.clone();
    app.audio.assist.job = None;
    match r {
        Ok(Done::Mix(l)) => {
            app.audio.assist.measured = Some((l, project));
            app.audio.assist.fresh = None;
        }
        Ok(Done::Clips(v)) => {
            let good: Vec<_> = v
                .iter()
                .filter(|x| x.1.integrated_lufs.is_finite())
                .map(|(id, l)| (*id, clip_gain(l)))
                .collect();
            if good.is_empty() {
                app.toasts.info(t("audio.normalize.silent"));
                return;
            }
            app.edit("audio.undo.normalize", |p| {
                for (id, g) in &good {
                    if let Some(c) = p.seq_mut().clip_mut(*id) {
                        let v = &mut c.audio.volume_db;
                        if v.is_animated() {
                            desk::shift_db(v, *g, TOP);
                        } else {
                            *v = g.clamp(-60.0, TOP).into();
                        }
                    }
                }
            });
            app.toasts.success(tf(
                if good.len() == 1 { "audio.normalize.done" } else { "audio.normalize.done_many" },
                &[("n", &good.len().to_string())],
            ));
        }
        Err(e) => app.toasts.error(tf("audio.level.failed", &[("error", &e)])),
    }
}

/// Lowers or raises the final mix so that it has a loudness. Raising over the limit is done by a limiter, never by clipping.
fn fix_level(m: &mut Master, l: &Loudness, target: f64) {
    let gain = ve_audio::gain_to_target(l, target).clamp(-24.0, 24.0);
    let fader = m
        .volume_db
        .keys
        .iter()
        .map(|k| k.value)
        .fold(if m.volume_db.is_animated() { f32::MIN } else { m.volume_db.base }, f32::max);
    if gain <= 0.0 || (l.true_peak_db as f32 + gain <= CEILING && fader + gain <= TOP) {
        desk::shift_db(&mut m.volume_db, gain, TOP);
        return;
    }
    if m.effects.last().is_none_or(|e| e.kind != "limiter" || !e.enabled) {
        m.effects.extend(Effect::new("limiter").map(|e| e.with("gain", 0.0)));
    }
    let Some(e) = m.effects.last_mut() else { return };
    // The fader comes after the limiter.
    e.set("ceiling", ParamValue::Float((CEILING - fader.max(0.0)).clamp(-24.0, 0.0).into()));
    let had = e.float("gain", Time::ZERO);
    e.set("gain", ParamValue::Float((had + gain).clamp(0.0, 24.0).into()));
}

/// What the numbers mean.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Verdict {
    Silent,
    VeryQuiet,
    Quiet,
    Good,
    Loud,
    VeryLoud,
}
fn verdict(l: &Loudness, target: f64) -> Verdict {
    let d = l.integrated_lufs - target;
    if !l.integrated_lufs.is_finite() {
        Verdict::Silent
    } else if d < -5.0 {
        Verdict::VeryQuiet
    } else if d < -1.5 {
        Verdict::Quiet
    } else if d <= 1.5 {
        Verdict::Good
    } else if d <= 5.0 {
        Verdict::Loud
    } else {
        Verdict::VeryLoud
    }
}
impl Verdict {
    fn key(self) -> &'static str {
        match self {
            Self::Silent => "silent",
            Self::VeryQuiet => "very_quiet",
            Self::Quiet => "quiet",
            Self::Good => "good",
            Self::Loud => "loud",
            Self::VeryLoud => "very_loud",
        }
    }
}

/// Music track, effect and voice track of the ducking there is.
fn find_duck(s: &Sequence) -> Option<(TrackId, EffectId, TrackId)> {
    s.audio.iter().find_map(|tr| {
        tr.mix.effects.iter().find(|e| is_duck(e)).and_then(|e| Some((tr.id, e.id, e.track("sidechain")?)))
    })
}
/// Puts it, in place of the one there was.
fn set_duck(s: &mut Sequence, voice: TrackId, music: TrackId, amount: usize) {
    clear_duck(s);
    if let Some(v) = desk::effects_mut(s, Owner::Channel(Channel::Track(music))) {
        v.extend(presets::duck(voice, RATIOS[amount.min(2)]));
    }
}
fn clear_duck(s: &mut Sequence) {
    for tr in &mut s.audio {
        tr.mix.effects.retain(|e| !is_duck(e));
    }
}
/// Which tracks look like the voice and the music, by their names and by what they have.
fn guess(s: &Sequence) -> (Option<TrackId>, Option<TrackId>) {
    let full: Vec<&Track> = s.audio.iter().filter(|t| !t.clips.is_empty()).collect();
    let named = |tr: &&&Track, words: &[&str]| {
        let has = |n: &str| {
            let n = n.to_lowercase();
            words.iter().any(|w| n.contains(w))
        };
        has(&tr.name) || tr.clips.iter().all(|c| has(&c.name))
    };
    let longest = |tr: &&&Track| tr.clips.iter().map(|c| c.duration).max();
    let voice = full
        .iter()
        .find(|t| named(t, &["voz", "voces", "voice", "narra", "locu", "habla", "micro", "entrevista"]))
        .map(|t| t.id);
    let music = full
        .iter()
        .find(|t| Some(t.id) != voice && named(t, &["músic", "music", "canci", "song", "fondo", "banda"]))
        .or(full
            .iter()
            .filter(|t| Some(t.id) != voice && t.clips.iter().all(|c| c.link.is_none()))
            .max_by_key(longest))
        .or(full.iter().filter(|t| Some(t.id) != voice).max_by_key(longest))
        .map(|t| t.id);
    let voice = voice.or(full
        .iter()
        .find(|t| Some(t.id) != music && t.clips.iter().any(|c| c.link.is_some()))
        .or(full.iter().find(|t| Some(t.id) != music))
        .map(|t| t.id));
    (voice, music)
}

fn card(ui: &mut Ui, ic: &str, title: &str, hint: &str, body: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(theme::mix(theme::PANEL, theme::RAISED, 0.55))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(12, 11))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal_top(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                ui.painter().rect_filled(r, 9.0, theme::ACCENT_SOFT);
                ui.painter().text(r.center(), Align2::CENTER_CENTER, ic, theme::regular(18.0), theme::ACCENT);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add(egui::Label::new(RichText::new(title).font(theme::semibold(13.5))).wrap());
                    ui.add(egui::Label::new(RichText::new(hint).size(12.0).color(theme::TEXT_DIM)).wrap());
                });
            });
            body(ui);
        });
}
fn wide(ui: &mut Ui, text: &str, main: bool) -> egui::Response {
    let (c, f) = if main { (theme::ON_ACCENT, theme::ACCENT) } else { (theme::TEXT, theme::RAISED_2) };
    ui.add_sized(
        vec2(ui.available_width(), 32.0),
        egui::Button::new(RichText::new(text).font(theme::semibold(13.0)).color(c)).fill(f).corner_radius(8),
    )
}
fn note(ui: &mut Ui, ic: &str, text: &str, c: Color32) {
    ui.add(egui::Label::new(RichText::new(format!("{ic}  {text}")).size(12.5).color(c)).wrap());
}

/// The cards.
pub fn show(app: &mut App, ui: &mut Ui) {
    duck_card(app, ui);
    ui.add_space(8.0);
    level_card(app, ui);
}

fn duck_card(app: &mut App, ui: &mut Ui) {
    let p = app.editor.snapshot();
    let s = p.seq();
    card(ui, icon::CHATS_CIRCLE, t("audio.duck.title"), t("audio.duck.hint"), |ui| {
        let full: Vec<&Track> = s.audio.iter().filter(|t| !t.clips.is_empty()).collect();
        let now = find_duck(s);
        if full.len() < 2 && now.is_none() {
            note(ui, icon::INFO, t("audio.duck.needs_two"), theme::TEXT_FAINT);
            return;
        }
        let (v, m) = guess(s);
        let st = &app.audio.assist;
        let ok = |id: Option<TrackId>| id.filter(|i| s.audio.iter().any(|t| t.id == *i));
        let (voice, music) =
            now.map_or((ok(st.voice).or(v), ok(st.music).or(m)), |(m, _, v)| (Some(v), Some(m)));
        let of = |e: &Effect| {
            let r = e.float("ratio", Time::ZERO);
            (0..3).min_by(|a, b| (RATIOS[*a] - r).abs().total_cmp(&(RATIOS[*b] - r).abs())).unwrap_or(1)
        };
        let amount = now
            .and_then(|(m, e, _)| s.track(m)?.mix.effects.iter().find(|x| x.id == e))
            .map(of)
            .or(st.amount)
            .unwrap_or(1);
        let names: Vec<&str> = s.audio.iter().map(|t| t.name.as_str()).collect();
        let at = |id: Option<TrackId>| {
            id.and_then(|i| s.audio.iter().position(|t| t.id == i)).unwrap_or(usize::MAX)
        };
        let (mut nv, mut nm, mut na) = (voice, music, amount);
        if let Some(i) = widgets::field(ui, t("audio.duck.voice"), |ui| {
            widgets::combo(ui, "duck voice", at(voice), &names)
        }) {
            nv = Some(s.audio[i].id);
            if nv == nm {
                nm = voice;
            }
        }
        if let Some(i) = widgets::field(ui, t("audio.duck.music"), |ui| {
            widgets::combo(ui, "duck music", at(music), &names)
        }) {
            nm = Some(s.audio[i].id);
            if nv == nm {
                nv = music;
            }
        }
        if let Some(a) = widgets::segmented(
            ui,
            amount,
            &[
                (0, t("audio.duck.less"), t("audio.duck.less.tip")),
                (1, t("audio.duck.normal"), t("audio.duck.normal.tip")),
                (2, t("audio.duck.more"), t("audio.duck.more.tip")),
            ],
        ) {
            na = a;
        }
        let changed = (nv, nm, na) != (voice, music, amount);
        if changed {
            let st = &mut app.audio.assist;
            (st.voice, st.music, st.amount) = (nv, nm, Some(na));
        }
        let ready = nv.zip(nm).filter(|(a, b)| a != b);
        if now.is_some() {
            if changed && let Some((v, m)) = ready {
                app.edit("audio.undo.duck", |p| set_duck(p.seq_mut(), v, m, na));
            }
            let down = now.and_then(|(_, e, _)| app.audio.meters.reduction.get(&e).copied()).unwrap_or(0.0);
            let on = now
                .and_then(|(m, e, _)| s.track(m)?.mix.effects.iter().find(|x| x.id == e))
                .is_some_and(|e| e.enabled);
            if !on {
                note(ui, icon::WARNING_CIRCLE, t("audio.duck.off"), theme::KEY);
            } else if down > 0.5 {
                note(
                    ui,
                    icon::TREND_DOWN,
                    &tf("audio.duck.working", &[("n", &number(down as f64, 0))]),
                    theme::OK,
                );
            } else {
                note(ui, icon::CHECK_CIRCLE, t("audio.duck.on"), theme::OK);
            }
            if wide(ui, t("audio.duck.remove"), false).clicked() {
                app.edit("audio.undo.duck", |p| clear_duck(p.seq_mut()));
            }
        } else if ui.add_enabled_ui(ready.is_some(), |ui| wide(ui, t("audio.duck.do"), true)).inner.clicked()
            && let Some((v, m)) = ready
        {
            app.edit("audio.undo.duck", |p| set_duck(p.seq_mut(), v, m, na));
            app.toasts.success(t("audio.duck.done"));
        }
    });
}

fn level_card(app: &mut App, ui: &mut Ui) {
    let p = app.editor.snapshot();
    let rev = app.editor.revision();
    let st = &mut app.audio.assist;
    if let Some((_, old)) = &st.measured
        && st.fresh.is_none_or(|f| f.0 != rev)
    {
        let (a, b) = (old.seq(), p.seq());
        st.fresh =
            Some((rev, a.id == b.id && a.audio == b.audio && a.buses == b.buses && a.master == b.master));
    }
    let same = st.measured.is_some() && st.fresh.is_some_and(|f| f.1);
    card(ui, icon::GAUGE, t("audio.level.title"), t("audio.level.hint"), |ui| {
        if p.seq().audio.iter().all(|t| t.clips.is_empty()) {
            note(ui, icon::INFO, t("audio.level.empty"), theme::TEXT_FAINT);
            return;
        }
        let names =
            TARGETS.map(|x| (t(&format!("audio.level.{}", x.1)), t(&format!("audio.level.{}.tip", x.1))));
        if let Some(i) = widgets::segmented(
            ui,
            app.audio.assist.target,
            &[(0, names[0].0, names[0].1), (1, names[1].0, names[1].1), (2, names[2].0, names[2].1)],
        ) {
            app.audio.assist.target = i;
        }
        let target = TARGETS[app.audio.assist.target].0;
        let ctx = ui.ctx().clone();
        if let Some(j) = app.audio.assist.job.as_ref().filter(|j| !j.clips) {
            let k = j.progress.load(Relaxed) as f32 / 200.0;
            progress(ui, k, t("audio.level.working"));
            if wide(ui, t("audio.level.cancel"), false).clicked() {
                app.audio.assist.stop();
            }
            return;
        }
        let Some(l) = app.audio.assist.measured.as_ref().map(|m| m.0) else {
            if wide(ui, t("audio.level.measure"), true).clicked() {
                start(app, &ctx, vec![]);
            }
            return;
        };
        if !same {
            note(ui, icon::INFO, t("audio.level.changed"), theme::TEXT_DIM);
            if wide(ui, t("audio.level.again"), true).clicked() {
                start(app, &ctx, vec![]);
            }
            return;
        }
        let v = verdict(&l, target);
        gauge(ui, &l, target);
        let (ic, c) = match v {
            Verdict::Good => (icon::CHECK_CIRCLE, theme::OK),
            Verdict::VeryLoud => (icon::WARNING_CIRCLE, theme::DANGER),
            _ => (icon::INFO, theme::KEY),
        };
        note(ui, ic, t(&format!("audio.level.{}", v.key())), c);
        if l.true_peak_db > 0.0 {
            note(ui, icon::WARNING_CIRCLE, t("audio.level.clips"), theme::DANGER);
        }
        // Peaks over the limit need the fix even when the loudness is right.
        if v != Verdict::Silent
            && (v != Verdict::Good || l.true_peak_db > 0.0)
            && wide(ui, t("audio.level.fix"), true)
                .on_hover_text(tf(
                    "audio.level.fix.tip",
                    &[
                        ("n", &number(l.integrated_lufs, 1)),
                        ("target", &number(target, 0)),
                        ("peak", &number(l.true_peak_db, 1)),
                    ],
                ))
                .clicked()
        {
            app.edit("audio.undo.level", |p| {
                let m = &mut p.seq_mut().master;
                if v == Verdict::Good {
                    desk::shift_db(&mut m.volume_db, CEILING - l.true_peak_db as f32, TOP);
                } else {
                    fix_level(m, &l, target);
                }
            });
            start(app, &ctx, vec![]);
        }
    });
}
fn progress(ui: &mut Ui, k: f32, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    ui.painter().text(
        r.left_top(),
        Align2::LEFT_TOP,
        format!("{text}  {}%", number(k as f64 * 100.0, 0)),
        theme::regular(12.0),
        theme::TEXT_DIM,
    );
    let b = Rect::from_min_max(pos2(r.left(), r.bottom() - 6.0), r.max);
    ui.painter().rect_filled(b, 3.0, theme::BG);
    ui.painter().rect_filled(b.with_max_x(b.left() + b.width() * k.clamp(0.02, 1.0)), 3.0, theme::ACCENT);
}
/// From quiet to loud, with the good part marked and where this video is.
fn gauge(ui: &mut Ui, l: &Loudness, target: f64) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    let x = |v: f64| r.left() + 4.0 + ((v + 40.0) / 36.0).clamp(0.0, 1.0) as f32 * (r.width() - 8.0);
    let b = Rect::from_min_max(pos2(r.left(), r.top() + 11.0), pos2(r.right(), r.top() + 17.0));
    let p = ui.painter();
    p.rect_filled(b, 3.0, theme::BG);
    p.rect_filled(
        Rect::from_min_max(pos2(x(target - 1.5), b.top()), pos2(x(target + 1.5), b.bottom())),
        2.0,
        theme::OK,
    );
    let c = pos2(x(if l.integrated_lufs.is_finite() { l.integrated_lufs } else { -60.0 }), b.center().y);
    p.circle(c, 7.0, Color32::WHITE, egui::Stroke::new(3.0, theme::PANEL));
    for (at, a, k) in [
        (r.left(), Align2::LEFT_BOTTOM, "audio.level.scale.quiet"),
        (r.right(), Align2::RIGHT_BOTTOM, "audio.level.scale.loud"),
    ] {
        p.text(pos2(at, r.bottom()), a, t(k), theme::regular(10.5), theme::TEXT_FAINT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;
    /// Tones that only sound inside some seconds.
    struct Tones(Vec<(MediaId, f64, f64, std::ops::Range<f64>)>);
    impl AudioSource for Tones {
        fn read(&mut self, m: MediaId, start: i64, rate: u32, out: &mut [f32]) -> bool {
            let Some((_, hz, amp, on)) = self.0.iter().find(|x| x.0 == m) else { return false };
            for (i, f) in out.chunks_mut(2).enumerate() {
                let t = (start + i as i64) as f64 / rate as f64;
                f.fill(if on.contains(&t) { (amp * (TAU * hz * t).sin()) as f32 } else { 0.0 });
            }
            true
        }
    }
    fn project(tones: &[(&str, MediaId)]) -> Project {
        let mut p = Project::default();
        p.seq_mut().audio = tones
            .iter()
            .map(|(n, m)| {
                let mut t = Track::new(TrackKind::Audio, *n);
                t.clips.push(Clip::new("x", Source::Media(*m), Time::ZERO, Time::from_secs(6.0)));
                t
            })
            .collect();
        p
    }
    fn loud(p: &Project, src: &mut dyn AudioSource) -> Loudness {
        ve_audio::analyze(p, p.active, (Time::ZERO, p.seq().duration()), src, &mut |_| true).unwrap()
    }
    #[test]
    fn the_music_goes_down_only_while_somebody_speaks() {
        let (v, m) = (MediaId::new(), MediaId::new());
        let mut p = project(&[("Canción", m), ("Voz", v)]);
        let (voice, music) = guess(p.seq());
        assert_eq!((voice, music), (Some(p.seq().audio[1].id), Some(p.seq().audio[0].id)));
        let mut down = vec![];
        for a in 0..3 {
            set_duck(p.seq_mut(), voice.unwrap(), music.unwrap(), a);
            assert_eq!(p.seq().audio[0].mix.effects.len(), 1, "one at a time");
            let mut src = Tones(vec![(v, 200.0, 0.2, 2.0..4.0), (m, 1000.0, 0.3, 0.0..9.0)]);
            let mut mixer = ve_audio::Mixer::new(48_000);
            let mut out = vec![0.0; 48_000 * 2 * 6];
            for (i, b) in out.chunks_mut(2048).enumerate() {
                mixer.mix(&p, p.active, i as i64 * 1024, b, &mut src);
            }
            // Amplitude of the 1 kHz tone during half a second.
            let tone = |from: f64| {
                let n = (from * 48_000.0) as usize;
                let (mut a, mut b) = (0.0, 0.0);
                for i in n..n + 24_000 {
                    let w = TAU * 1000.0 * i as f64 / 48_000.0;
                    a += out[i * 2] as f64 * w.sin();
                    b += out[i * 2] as f64 * w.cos();
                }
                20.0 * ((a * a + b * b).sqrt() / 12_000.0 / 0.3).log10()
            };
            assert!(tone(1.0).abs() < 0.1, "before {}", tone(1.0));
            assert!(tone(5.5) > -3.0, "after {}", tone(5.5));
            down.push(-tone(3.0));
        }
        assert!(
            (5.0..11.0).contains(&down[0])
                && (10.0..16.0).contains(&down[1])
                && (16.0..24.0).contains(&down[2]),
            "{down:?}"
        );
        clear_duck(p.seq_mut());
        assert!(find_duck(p.seq()).is_none());
    }
    #[test]
    fn the_level_is_fixed_in_both_directions_without_clipping() {
        let m = MediaId::new();
        for (amp, target) in [(0.9, -14.0), (0.02, -14.0), (0.05, -23.0)] {
            let mut p = project(&[("A1", m)]);
            p.seq_mut().master.volume_db = 2.0.into();
            let mut src = Tones(vec![(m, 1000.0, amp, 0.0..9.0)]);
            let before = loud(&p, &mut src);
            fix_level(&mut p.seq_mut().master, &before, target);
            let after = loud(&p, &mut src);
            assert!((after.integrated_lufs - target).abs() < 0.6, "{amp} {target}: {before:?} {after:?}");
            assert_eq!(verdict(&after, target), Verdict::Good);
        }
        // Short loud hits over something quiet: the limiter holds them, and as it lowers the hits that the first measure
        // heard, it takes more than one go to arrive.
        let hit = MediaId::new();
        let mut p = project(&[("A1", m), ("A2", hit)]);
        let mut src = Tones(vec![(m, 1000.0, 0.03, 0.0..9.0), (hit, 300.0, 0.8, 2.0..2.05)]);
        let mut now = loud(&p, &mut src);
        for _ in 0..4 {
            fix_level(&mut p.seq_mut().master, &now, -14.0);
            let next = loud(&p, &mut src);
            assert!(
                next.true_peak_db < -0.7
                    && (next.integrated_lufs + 14.0).abs() < (now.integrated_lufs + 14.0).abs() + 0.2,
                "{now:?} {next:?}"
            );
            now = next;
        }
        assert_eq!(p.seq().master.effects.iter().filter(|e| e.kind == "limiter").count(), 1);
        assert_eq!(verdict(&now, -14.0), Verdict::Good, "{now:?}");
    }
    #[test]
    fn a_clip_is_measured_alone() {
        let (a, b) = (MediaId::new(), MediaId::new());
        let mut p = project(&[("A1", a), ("A2", b)]);
        let id = p.seq().audio[0].clips[0].id;
        p.seq_mut().audio[0].clips[0].audio.volume_db = (-20.0).into();
        p.seq_mut().audio[0].muted = true;
        let (q, end) = alone(&p, id).unwrap();
        let l = ve_audio::analyze(
            &q,
            q.active,
            (Time::ZERO, end),
            &mut Tones(vec![(a, 1000.0, 0.05, 0.0..9.0), (b, 500.0, 0.9, 0.0..9.0)]),
            &mut |_| true,
        )
        .unwrap();
        // A stereo tone of -26 dB peak.
        assert!((l.true_peak_db + 26.0).abs() < 0.2, "{l:?}");
        let g = clip_gain(&l);
        assert!((l.integrated_lufs + g as f64 - CLIP_TARGET).abs() < 0.1, "{g}");
        assert!(alone(&p, ClipId::new()).is_none());
    }
    #[test]
    fn words_for_the_loudness() {
        let l = |v| Loudness { integrated_lufs: v, true_peak_db: -3.0, range_lu: 3.0 };
        assert_eq!(
            [-60.0, -17.0, -14.5, -11.0, -5.0, f64::NEG_INFINITY].map(|v| verdict(&l(v), -14.0)),
            [
                Verdict::VeryQuiet,
                Verdict::Quiet,
                Verdict::Good,
                Verdict::Loud,
                Verdict::VeryLoud,
                Verdict::Silent
            ]
        );
        for v in [
            Verdict::VeryQuiet,
            Verdict::Quiet,
            Verdict::Good,
            Verdict::Loud,
            Verdict::VeryLoud,
            Verdict::Silent,
        ] {
            assert!(crate::i18n::has(&format!("audio.level.{}", v.key())));
        }
    }
}
