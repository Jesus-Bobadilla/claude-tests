//! Colour correction: choose a clip, give it a ready-made look or change its light and colour by hand.
mod auto;
pub mod grade;
pub mod looks;
mod panel;
mod scopes;
mod strip;
mod viewer;

use crate::{
    app::App,
    i18n::t,
    picker::Picker,
    theme::{self, GAP, icon},
    widgets,
};
use egui::{Align2, Frame, Margin, Panel, TextureHandle, TextureOptions, Ui, vec2};
use std::sync::Arc;
use ve_core::*;
use ve_engine::{RenderOptions, Scopes};
use ve_gpu::GpuImage;
pub(crate) use viewer::{play_button, scrub};

/// A picture of the engine as an egui texture.
#[derive(Default)]
struct Screen(Option<(wgpu::Texture, egui::TextureId)>);
impl Screen {
    fn id(&mut self, rs: &eframe::egui_wgpu::RenderState, img: &GpuImage) -> egui::TextureId {
        if let Some((t, id)) = &self.0
            && *t == img.texture
        {
            return *id;
        }
        let (mut r, f) = (rs.renderer.write(), wgpu::FilterMode::Linear);
        let id = match self.0.take() {
            Some((_, id)) => {
                r.update_egui_texture_from_wgpu_texture(&rs.device, &img.view, f, id);
                id
            }
            None => r.register_native_texture(&rs.device, &img.view, f),
        };
        self.0 = Some((img.texture.clone(), id));
        id
    }
}

/// A version of the project made from the current one, kept while the result is the same.
#[derive(Default)]
struct Version {
    made: Option<(u64, Vec<ClipId>)>,
    project: Option<Arc<Project>>,
}
impl Version {
    fn get(&mut self, app: &Editor, ids: &[ClipId], f: impl FnOnce(&mut Sequence)) -> Arc<Project> {
        let key = (app.revision(), ids.to_vec());
        if let Some(p) = &self.project
            && self.made.as_ref() == Some(&key)
        {
            return p.clone();
        }
        let mut new = app.project().clone();
        f(new.seq_mut());
        self.made = Some(key);
        // Moving a slider changes the project but not its version without colour: the same pointer saves drawing it again.
        match &self.project {
            Some(old) if **old == new => old.clone(),
            _ => {
                let p = Arc::new(new);
                self.project = Some(p.clone());
                p
            }
        }
    }
}

/// State of the tab.
pub struct State {
    /// Before and after side by side, and where they meet (0..=1).
    compare: bool,
    split: f32,
    before: Version,
    before_screen: Screen,
    bare: Version,
    painter: Option<looks::Painter>,
    /// Frame and corrections of the last order to the painter, and the clip they are from.
    asked: Option<(wgpu::Texture, Vec<Effect>)>,
    pictured: Option<ClipId>,
    number: u64,
    pictures: Vec<TextureHandle>,
    /// What was measured in the frame without grade.
    measured: Option<(u64, Arc<Scopes>, auto::Fix)>,
    /// Grade copied.
    clipboard: Option<Vec<Effect>>,
    fine: bool,
    curve: usize,
    hue: usize,
    scopes: scopes::State,
    picker: Picker,
    /// Clips waiting for the file that is being chosen.
    lut_for: Vec<ClipId>,
    /// Clip the strip was moved to.
    strip_at: Option<ClipId>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            compare: false,
            split: 0.5,
            before: Version::default(),
            before_screen: Screen::default(),
            bare: Version::default(),
            painter: None,
            asked: None,
            pictured: None,
            number: 0,
            pictures: vec![],
            measured: None,
            clipboard: None,
            fine: false,
            curve: 0,
            hue: 0,
            scopes: Default::default(),
            picker: Picker::default(),
            lut_for: vec![],
            strip_at: None,
        }
    }
}

/// Clips whose colour is being changed.
struct Target {
    /// The one on screen, whose values are shown.
    main: Clip,
    /// All of them, `main` included.
    ids: Vec<ClipId>,
    /// Time inside of `main`.
    at: Time,
}
/// Whether the tab can work with a clip.
fn fits(c: &Clip) -> bool {
    grade::is_picture(c) || c.source == Source::Adjustment
}

/// What to edit: the selected clip that is on screen, or else the picture on screen, or else what is selected.
fn choose(p: &Project, selected: &[ClipId], now: Time) -> Option<(ClipId, Vec<ClipId>)> {
    let s = p.seq();
    let sel: Vec<&Clip> = selected.iter().filter_map(|i| s.clip(*i)).filter(|c| fits(c)).collect();
    let middle = glam::Vec2::new(s.settings.width as f32, s.settings.height as f32) * 0.5;
    let seen = || {
        let all: Vec<&Clip> = s
            .video
            .iter()
            .rev()
            .filter(|t| !t.muted)
            .filter_map(|t| t.clip_at(now))
            .filter(|c| c.enabled && grade::is_picture(c))
            .collect();
        // A logo in a corner or 3D letters are over the video, but they are not what people see first.
        let clear = |c: &Clip| matches!(c.source, Source::Scene(i) if p.scene(i).is_some_and(|s| !s.environment.visible && s.environment.background.is_none()));
        let wide = || all.iter().filter(|c| crate::geometry::clip_quad(p, s, c, now).contains(middle));
        wide().find(|c| !clear(c)).or_else(|| wide().next()).or(all.first()).copied()
    };
    let main = sel.iter().find(|c| c.contains(now)).copied().or_else(seen).or(sel.first().copied())?;
    let ids = if sel.iter().any(|c| c.id == main.id) {
        std::iter::once(main.id).chain(sel.iter().map(|c| c.id).filter(|i| *i != main.id)).collect()
    } else {
        vec![main.id]
    };
    Some((main.id, ids))
}
impl Target {
    fn find(app: &App) -> Option<Self> {
        let p = app.editor.project();
        let (main, ids) = choose(p, &app.sel.clips, app.playhead)?;
        let main = p.seq().clip(main)?.clone();
        let at = main.local(app.playhead).clamp(Time::ZERO, main.duration);
        Some(Self { main, ids, at })
    }
    /// Changes each clip, in one step while `key` is the same and the button is down.
    fn edit(&self, app: &mut App, label: &str, key: &str, f: impl Fn(&mut Clip, Time)) {
        let now = app.playhead;
        app.edit_merged(label, key, |p| {
            for id in &self.ids {
                if let Some(c) = p.seq_mut().clip_mut(*id) {
                    let t = c.local(now).clamp(Time::ZERO, c.duration);
                    f(c, t);
                }
            }
        });
    }
}

/// Draws the tab.
pub fn show(app: &mut App, ui: &mut Ui) {
    app.sync();
    panel::take_lut(app);
    let full = ui.available_rect_before_wrap();
    let g = GAP as i8;
    let card = |m: Margin| Frame::new().outer_margin(m).fill(theme::PANEL).corner_radius(10);
    if !app.editor.project().seq().clips().any(fits) {
        egui::CentralPanel::no_frame()
            .frame(card(Margin { left: g, right: g, top: 0, bottom: g }))
            .show(ui, |ui| empty(app, ui));
        return;
    }
    let target = Target::find(app);
    if let Some(t) = &target {
        refresh(app, ui.ctx(), t);
    }
    let size = super::remembered(
        app,
        ui,
        "color panel",
        "color panel",
        false,
        (full.width() * 0.24).clamp(340.0, 384.0),
    );
    Panel::right("color panel")
        .resizable(true)
        .show_separator_line(false)
        .default_size(size)
        .size_range(330.0..=480.0)
        .frame(card(Margin { left: g / 2, right: g, top: 0, bottom: g }))
        .show(ui, |ui| panel::show(app, ui, target.as_ref()));
    Panel::bottom("color strip")
        .exact_size(strip::HEIGHT + GAP * 1.5)
        .resizable(false)
        .show_separator_line(false)
        .frame(card(Margin { left: g, right: g / 2, top: g / 2, bottom: g }))
        .show(ui, |ui| strip::show(app, ui, target.as_ref()));
    egui::CentralPanel::no_frame()
        .frame(card(Margin { left: g, right: g / 2, top: 0, bottom: g / 2 }))
        .show(ui, |ui| viewer::show(app, ui, target.as_ref()));
}

/// Nothing to colour yet.
fn empty(app: &mut App, ui: &mut Ui) {
    let c = ui.max_rect().center() - vec2(0.0, 40.0);
    let p = ui.painter();
    p.text(c - vec2(0.0, 36.0), Align2::CENTER_CENTER, icon::PALETTE, theme::regular(48.0), theme::ACCENT);
    p.text(
        c + vec2(0.0, 18.0),
        Align2::CENTER_CENTER,
        t("color.empty.title"),
        theme::semibold(20.0),
        theme::TEXT,
    );
    p.text(
        c + vec2(0.0, 46.0),
        Align2::CENTER_CENTER,
        t("color.empty.hint"),
        theme::regular(13.5),
        theme::TEXT_DIM,
    );
    if button_at(ui, c + vec2(0.0, 92.0), t("color.empty.go")) {
        app.workspace = super::Workspace::Edit;
    }
}
/// Main button centred on a point.
pub(crate) fn button_at(ui: &mut Ui, c: egui::Pos2, text: &str) -> bool {
    let r = egui::Rect::from_center_size(c, vec2(200.0, 38.0));
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(r)
            .layout(egui::Layout::centered_and_justified(egui::Direction::LeftToRight)),
        |ui| widgets::primary(ui, text).clicked(),
    )
    .inner
}

/// Keeps the small pictures of the looks up to date with the frame and the corrections.
fn refresh(app: &mut App, ctx: &egui::Context, t: &Target) {
    let s = &mut app.color;
    if let Some(a) = s.painter.as_mut().and_then(|p| p.poll()) {
        for (i, img) in a.pictures.into_iter().enumerate() {
            match s.pictures.get_mut(i) {
                Some(x) => x.set(img, TextureOptions::LINEAR),
                None => s.pictures.push(ctx.load_texture("look", img, TextureOptions::LINEAR)),
            }
        }
        s.measured = Some((a.number, a.scopes, a.auto));
        s.pictured = Some(a.clip);
    }
    // While playing they would change all the time and take power from the video.
    if app.engine.is_playing() || !t.main.contains(app.playhead) {
        return;
    }
    let p = app.editor.project();
    let (w, h) = (p.seq().settings.width.max(1), p.seq().settings.height.max(1));
    let k = (256.0 / w as f32).min(192.0 / h as f32);
    let even = |v: u32| ((v as f32 * k * 0.5).round() as u32 * 2).max(2);
    let mut opts = RenderOptions::new((even(w), even(h)));
    if t.main.source == Source::Adjustment {
        opts.up_to_track = p.seq().track_of(t.main.id).map(|k| k.id);
    } else {
        opts.solo_clip = Some(t.main.id);
    }
    let bare = s.bare.get(&app.editor, &[t.main.id], |q| {
        if let Some(c) = q.clip_mut(t.main.id) {
            // Only its picture, filling everything, as it comes out of the camera.
            c.effects.retain(|e| !grade::is_grade(e) && e.def().is_some_and(|d| !d.after_transform));
            c.masks.clear();
            c.transform = Transform2D { fit: FitMode::Fill, ..Default::default() };
            c.blend = BlendMode::Normal;
        }
    });
    let Some(base) = app.engine.picture("color looks", &bare, &opts) else { return };
    if app.engine.picture_pending("color looks") {
        ctx.request_repaint_after_secs(0.05);
        return;
    }
    let own: Vec<Effect> = t
        .main
        .effects
        .iter()
        .filter(|e| grade::is_grade(e) && grade::mark(e).is_none())
        .map(|e| grade::frozen(e, t.at))
        .collect();
    let same_frame = s.asked.as_ref().is_some_and(|a| a.0 == base.texture);
    if same_frame && s.asked.as_ref().is_some_and(|a| a.1 == own) {
        return;
    }
    let gpu = app.engine.gpu().clone();
    let painter = s.painter.get_or_insert_with(|| {
        let ctx = ctx.clone();
        looks::Painter::new(gpu, move || ctx.request_repaint())
    });
    // Its answer repaints the window, and then the new order is given.
    if !painter.is_free() {
        return;
    }
    if !same_frame {
        s.number += 1;
    }
    s.asked = Some((base.texture.clone(), own.clone()));
    painter.ask(looks::Order { base, clip: t.main.id, number: s.number, own, canvas: (w, h) });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn add(p: &mut Project, track: usize, source: Source, from: f64, len: f64) -> ClipId {
        let id = p.seq().video[track].id;
        p.seq_mut()
            .place(
                id,
                Clip::new("c", source, Time::from_secs(from), Time::from_secs(len)),
                ops::PlaceMode::Overwrite,
            )
            .unwrap()
    }
    #[test]
    fn what_is_edited_is_what_is_seen() {
        let mut p = Project::default();
        let (a, b) = (
            add(&mut p, 0, Source::Scene(SceneId(1)), 0.0, 4.0),
            add(&mut p, 0, Source::Scene(SceneId(1)), 4.0, 4.0),
        );
        let text = add(&mut p, 1, Source::Text(TextSource::default()), 0.0, 8.0);
        let at = Time::from_secs;
        assert_eq!(choose(&p, &[], at(1.0)), Some((a, vec![a])));
        assert_eq!(choose(&p, &[text], at(5.0)), Some((b, vec![b])), "a title is not a picture");
        assert_eq!(choose(&p, &[a], at(5.0)), Some((b, vec![b])), "the selected one is not on screen");
        assert_eq!(choose(&p, &[a, b], at(5.0)), Some((b, vec![b, a])));
        assert_eq!(choose(&p, &[a], at(50.0)), Some((a, vec![a])));
        assert_eq!(choose(&p, &[], at(50.0)), None);
        assert_eq!(choose(&Project::default(), &[a], Time::ZERO), None);
    }
    #[test]
    fn a_small_picture_over_the_video_is_not_chosen_alone() {
        let mut p = Project::default();
        let video = add(&mut p, 0, Source::Scene(SceneId(1)), 0.0, 4.0);
        let logo = add(&mut p, 1, Source::Scene(SceneId(1)), 0.0, 4.0);
        let c = p.seq_mut().clip_mut(logo).unwrap();
        (c.transform.scale, c.transform.position) =
            (glam::Vec2::splat(0.2).into(), glam::Vec2::new(700.0, -350.0).into());
        assert_eq!(choose(&p, &[], Time::ZERO).unwrap().0, video);
        assert_eq!(choose(&p, &[logo], Time::ZERO).unwrap().0, logo);
    }
    #[test]
    fn versions_are_only_made_again_when_they_differ() {
        let mut p = Project::default();
        let a = add(&mut p, 0, Source::Scene(SceneId(1)), 0.0, 4.0);
        let mut e = Editor::new(p);
        let mut v = Version::default();
        let mut get = |e: &Editor| {
            v.get(e, &[a], |s| {
                if let Some(c) = s.clip_mut(a) {
                    c.effects.clear();
                }
            })
        };
        let one = get(&e);
        e.edit("x", |p| p.seq_mut().clip_mut(a).unwrap().effects.extend(Effect::new("basic")));
        assert!(Arc::ptr_eq(&one, &get(&e)));
        e.edit("x", |p| p.seq_mut().clip_mut(a).unwrap().duration = Time::from_secs(1.0));
        assert!(!Arc::ptr_eq(&one, &get(&e)));
    }
}
