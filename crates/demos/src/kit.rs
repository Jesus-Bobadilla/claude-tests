//! Small vocabulary to write the demo projects. Everything goes through the same `Editor` and the same operations the
//! interface uses, so the projects it saves can be opened and edited in the program.
use anyhow::{Context, Result};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
use ve_core::{glam::Vec2, ops::PlaceMode, *};

pub struct Kit {
    pub ed: Editor,
    pub media_dir: PathBuf,
    ids: HashMap<String, MediaId>,
    bpm: f64,
}

/// Linear keys, easy to read: `[(seconds, value), ...]`.
pub fn keys<T: anim::Animatable>(interp: Interp, k: &[(f64, T)]) -> Animated<T> {
    k.iter().fold(Animated::from(k[0].1), |a, (t, v)| a.with_key(Time::from_secs(*t), *v, interp))
}
pub fn secs(s: f64) -> Time {
    Time::from_secs(s)
}
pub fn fx(kind: &str, p: &[(&str, f32)]) -> Effect {
    p.iter()
        .fold(Effect::new(kind).unwrap_or_else(|| panic!("unknown effect {kind}")), |e, (k, v)| e.with(k, *v))
}

impl Kit {
    pub fn new(name: &str, media_dir: &Path, settings: SequenceSettings, bpm: f64) -> Self {
        Self {
            ed: Editor::new(Project::new(name, settings)),
            media_dir: media_dir.into(),
            ids: HashMap::new(),
            bpm,
        }
    }
    /// Music position to time, on a frame boundary.
    pub fn bar(&self, bars: f64) -> Time {
        Time::from_secs(bars * 240.0 / self.bpm).snap_to_frame(self.ed.project().seq().settings.fps)
    }
    pub fn media(&mut self, rel: &str) -> Result<MediaId> {
        if let Some(id) = self.ids.get(rel) {
            return Ok(*id);
        }
        let item = ve_media::import(&self.media_dir.join(rel)).with_context(|| rel.to_string())?;
        let id = item.id;
        self.ed.edit("Importar", |p| p.media.push(item));
        self.ids.insert(rel.into(), id);
        Ok(id)
    }
    /// Put any source on video track `row` (0 is the bottom), from one bar to another.
    pub fn put(
        &mut self,
        row: usize,
        name: &str,
        source: Source,
        from: f64,
        to: f64,
        f: impl FnOnce(&mut Clip),
    ) -> Result<ClipId> {
        let (a, b) = (self.bar(from), self.bar(to));
        let mut c = Clip::new(name, source, a, b - a);
        if let Source::Media(m) = &c.source {
            c.source_len = self.ed.project().media(*m).map(|m| m.info.duration).filter(|d| d.0 > 0);
        }
        f(&mut c);
        self.ed
            .edit("Añadir clip", |p| {
                let s = p.seq_mut();
                while s.video.len() <= row {
                    s.add_track(TrackKind::Video);
                }
                let t = s.video[row].id;
                s.place(t, c, PlaceMode::Overwrite)
            })
            .map_err(Into::into)
    }
    pub fn photo(
        &mut self,
        row: usize,
        rel: &str,
        from: f64,
        to: f64,
        f: impl FnOnce(&mut Clip),
    ) -> Result<ClipId> {
        let id = self.media(rel)?;
        let name = Path::new(rel).file_stem().unwrap_or_default().to_string_lossy().into_owned();
        self.put(row, &name, Source::Media(id), from, to, |c| {
            c.transform.fit = FitMode::Fill;
            f(c)
        })
    }
    pub fn text(
        &mut self,
        row: usize,
        t: TextSource,
        from: f64,
        to: f64,
        f: impl FnOnce(&mut Clip),
    ) -> Result<ClipId> {
        let name = t.text.lines().next().unwrap_or("Texto").to_string();
        self.put(row, &name, Source::Text(t), from, to, f)
    }
    pub fn sound(
        &mut self,
        row: usize,
        rel: &str,
        at: Time,
        dur: Option<Time>,
        f: impl FnOnce(&mut Clip),
    ) -> Result<ClipId> {
        let id = self.media(rel)?;
        let len = self.ed.project().media(id).map_or(Time::ZERO, |m| m.info.duration);
        let fps = self.ed.project().seq().settings.fps;
        let mut c = Clip::new(
            rel.rsplit('/').next().unwrap_or(rel),
            Source::Media(id),
            at.snap_to_frame(fps),
            dur.unwrap_or(len).min(len).snap_to_frame(fps),
        );
        c.source_len = Some(len.max(c.duration));
        f(&mut c);
        self.ed
            .edit("Añadir sonido", |p| {
                let s = p.seq_mut();
                while s.audio.len() <= row {
                    s.add_track(TrackKind::Audio);
                }
                let t = s.audio[row].id;
                s.place(t, c, PlaceMode::Overwrite)
            })
            .map_err(Into::into)
    }
    pub fn marker(&mut self, bar: f64, name: &str) {
        let t = self.bar(bar);
        self.ed.edit("Marcador", |p| {
            p.seq_mut().markers.push(Marker {
                id: MarkerId::new(),
                t,
                name: name.into(),
                color: [1.0, 0.7, 0.3],
            })
        });
    }
}

/// Slow zoom and pan across a photo.
pub fn ken_burns(c: &mut Clip, from: (f32, Vec2), to: (f32, Vec2)) {
    let d = c.duration.secs();
    c.transform.scale = keys(Interp::Linear, &[(0.0, Vec2::splat(from.0)), (d, Vec2::splat(to.0))]);
    c.transform.position = keys(Interp::Linear, &[(0.0, from.1), (d, to.1)]);
}
pub fn enter(c: &mut Clip, kind: TransitionKind, s: f64) {
    c.transition_in = Some(Transition { kind, duration: secs(s) });
}
pub fn leave(c: &mut Clip, kind: TransitionKind, s: f64) {
    c.transition_out = Some(Transition { kind, duration: secs(s) });
}

/// Caption with a dark box, bottom left.
pub fn caption(t: &str) -> TextSource {
    TextSource {
        text: t.into(),
        size: 40.0,
        weight: 500,
        box_color: [0.05, 0.06, 0.09, 0.72],
        box_padding: 20.0,
        box_radius: 14.0,
        animation: TextAnimation::SlideUp,
        animation_time: secs(0.45),
        animate_out: true,
        ..Default::default()
    }
}
