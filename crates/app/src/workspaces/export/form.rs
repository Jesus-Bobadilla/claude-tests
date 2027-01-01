//! What the user has chosen, and the settings that come out of it.
use super::place;
use crate::i18n::{number, t};
use std::path::{Path, PathBuf};
use ve_core::*;
use ve_export::{ExportSettings, Format, Preset, Quality, presets, size_for};

/// Loudness of the platforms, in LUFS.
const LOUD: f64 = -14.0;

/// Choices. What is `None` comes from the preset, the project or the computer.
#[derive(Clone, Default, Debug)]
pub(super) struct Form {
    pub preset: usize,
    pub name: Option<String>,
    pub folder: Option<PathBuf>,
    /// Only the marked part.
    pub part: bool,
    format: Option<Format>,
    pub short_side: Option<Option<u32>>,
    pub fps: Option<FrameRate>,
    pub quality: Option<Quality>,
    pub loudness: Option<bool>,
    pub transparent: Option<bool>,
    pub hardware: bool,
}
impl Form {
    /// Another preset, without the fine changes made to the one before.
    pub fn choose(&mut self, i: usize) {
        *self = Self {
            preset: i,
            name: self.name.take(),
            folder: self.folder.take(),
            part: self.part,
            ..Self::default()
        };
    }
    /// A format by hand. What only made sense for the other one is forgotten.
    pub fn set_format(&mut self, f: Format) {
        self.format = Some(f);
        self.fps = None;
        self.transparent = None;
    }
    /// Whether something differs from the preset.
    pub fn is_changed(&self) -> bool {
        self.format.is_some()
            || self.short_side.is_some()
            || self.fps.is_some()
            || self.quality.is_some()
            || self.loudness.is_some()
            || self.transparent.is_some()
            || self.hardware
    }
    /// Name of the file as written by the user, or the one of the project.
    pub fn name(&self, p: &Project) -> String {
        self.name.clone().unwrap_or_else(|| p.name.clone())
    }
    fn preset(&self) -> Option<Preset> {
        let mut v = presets();
        if self.preset < v.len() { Some(v.swap_remove(self.preset)) } else { None }
    }
    /// Everything the exporter needs for the open sequence.
    pub fn settings(
        &self,
        p: &Project,
        range: (Option<Time>, Option<Time>),
        folder: &Path,
    ) -> ExportSettings {
        let s = p.seq();
        let mut e = ExportSettings::new(p, s.id, PathBuf::new());
        let pre = self.preset();
        if let Some(x) = &pre {
            (e.format, e.quality, e.loudness) = (x.format, x.quality, x.loudness);
        }
        if let Some(f) = self.format {
            e.format = f;
        }
        if let Some(q) = self.quality {
            e.quality = q;
        }
        if let Some(on) = self.loudness {
            e.loudness = on.then_some(LOUD);
        }
        if !e.format.has_audio() {
            e.loudness = None;
        }
        e.size = size_for(&s.settings, self.short_side.unwrap_or(pre.and_then(|x| x.short_side)));
        // A GIF at full speed weighs ten times more and looks the same.
        e.fps = self.fps.unwrap_or_else(|| {
            if e.format == Format::Gif { slower(s.settings.fps, 15) } else { s.settings.fps }
        });
        e.transparent = e.format.has_alpha() && self.transparent.unwrap_or(e.format == Format::ProRes4444);
        e.hardware = self.hardware;
        e.range = marked(s, range).filter(|_| self.part);
        let name = place::clean(&self.name(p));
        e.path = folder.join(format!("{name}.{}", e.format.extension()));
        if e.format == Format::PngSequence {
            e.path = place::in_folder(&e.path);
        }
        e
    }
}
fn slower(r: FrameRate, max: u32) -> FrameRate {
    if r.as_f64() > max as f64 { FrameRate { num: max, den: 1 } } else { r }
}

/// The marked part of a sequence, when there is one.
pub(super) fn marked(s: &Sequence, r: (Option<Time>, Option<Time>)) -> Option<(Time, Time)> {
    if r.0.is_none() && r.1.is_none() {
        return None;
    }
    let end = s.duration();
    let (a, b) = (r.0.unwrap_or(Time::ZERO), r.1.unwrap_or(end).min(end));
    (b > a).then_some((a, b))
}
/// Sizes offered: the one of the project and smaller ones.
pub(super) fn sizes(s: &SequenceSettings) -> Vec<Option<u32>> {
    std::iter::once(None)
        .chain([2160, 1440, 1080, 720, 480, 360].into_iter().filter(|x| *x < s.width.min(s.height)).map(Some))
        .collect()
}
/// Frames per second offered.
pub(super) fn rates(own: FrameRate, f: Format) -> Vec<FrameRate> {
    let usual: &[u32] = if f == Format::Gif { &[10, 15, 20, 25] } else { &[24, 25, 30, 50, 60] };
    let mut v: Vec<FrameRate> = usual.iter().map(|n| FrameRate { num: *n, den: 1 }).chain([own]).collect();
    v.sort_by(|a, b| a.as_f64().total_cmp(&b.as_f64()));
    v.dedup();
    v
}

/// `8 s`, `1 min 13 s`, `1 h 5 min`.
pub(super) fn length(d: Time) -> String {
    let s = d.secs().max(0.0);
    if s < 10.0 {
        return format!("{} s", number(s, 1));
    }
    let s = s.round() as u64;
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, 0) => format!("{m} min"),
        (0, m, s) => format!("{m} min {s} s"),
        (h, m, _) => format!("{h} h {m} min"),
    }
}
/// What is left, said as a person would.
pub(super) fn remaining(d: std::time::Duration) -> String {
    let s = d.as_secs();
    let put = |k: &str, n: u64| t(k).replace("{n}", &n.to_string());
    match s {
        0..5 => t("export.left.little").into(),
        5..55 => put("export.left.seconds", s.div_ceil(5) * 5),
        55..90 => t("export.left.minute").into(),
        90..3600 => put("export.left.minutes", (s + 30) / 60),
        _ => t("export.left.hours")
            .replace("{h}", &(s / 3600).to_string())
            .replace("{m}", &(s / 60 % 60).to_string()),
    }
}
/// `12,4 MB`.
pub(super) fn weight(bytes: u64) -> String {
    let b = bytes as f64;
    if b < 1e6 {
        format!("{} KB", number((b / 1e3).max(1.0), 0))
    } else if b < 1e9 {
        format!("{} MB", number(b / 1e6, 1))
    } else {
        format!("{} GB", number(b / 1e9, 2))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn project(w: u32, h: u32) -> Project {
        let mut p =
            Project::new("Mi viaje: día 1/2", SequenceSettings { width: w, height: h, ..Default::default() });
        let id = p.seq().video[0].id;
        p.seq_mut()
            .place(
                id,
                Clip::new("c", Source::Solid([1.0; 4]), Time::ZERO, Time::from_secs(10.0)),
                ops::PlaceMode::Overwrite,
            )
            .unwrap();
        p
    }
    fn index(id: &str) -> usize {
        presets().iter().position(|p| p.id == id).unwrap()
    }
    const NONE: (Option<Time>, Option<Time>) = (None, None);

    #[test]
    fn the_first_choice_is_ready_to_use() {
        let e = Form::default().settings(&project(1920, 1080), NONE, Path::new("/v"));
        assert_eq!(
            (e.path.as_path(), e.size, e.format, e.loudness, e.range),
            (Path::new("/v/Mi viaje- día 1-2.mp4"), (1920, 1080), Format::H264, Some(-14.0), None)
        );
    }
    #[test]
    fn presets_follow_the_shape_of_the_project() {
        let mut f = Form::default();
        f.choose(index("messages"));
        assert_eq!(f.settings(&project(1080, 1920), NONE, Path::new("")).size, (720, 1280));
        f.choose(index("gif"));
        let e = f.settings(&project(1920, 1080), NONE, Path::new(""));
        assert_eq!(
            (e.size, e.fps, e.transparent, e.loudness),
            ((640, 360), FrameRate { num: 15, den: 1 }, false, None)
        );
        f.choose(index("alpha"));
        assert!(f.settings(&project(1920, 1080), NONE, Path::new("")).transparent);
    }
    #[test]
    fn another_preset_forgets_the_fine_changes_but_not_the_name() {
        let mut f = Form { name: Some("hola".into()), quality: Some(Quality::Light), ..Default::default() };
        f.set_format(Format::PngSequence);
        assert!(f.is_changed());
        assert_eq!(f.settings(&project(640, 360), NONE, Path::new("/v")).path, Path::new("/v/hola/hola.png"));
        f.choose(index("sound"));
        let e = f.settings(&project(640, 360), NONE, Path::new("/v"));
        assert_eq!(
            (f.is_changed(), e.path.as_path(), e.quality),
            (false, Path::new("/v/hola.mp3"), Quality::High)
        );
    }
    #[test]
    fn the_marked_part_stays_inside_of_the_video() {
        let p = project(640, 360);
        let s = Time::from_secs;
        assert_eq!(marked(p.seq(), (Some(s(4.0)), None)), Some((s(4.0), s(10.0))));
        assert_eq!(marked(p.seq(), (Some(s(4.0)), Some(s(50.0)))), Some((s(4.0), s(10.0))));
        assert_eq!(marked(p.seq(), (Some(s(40.0)), None)), None);
        let f = Form { part: true, ..Default::default() };
        assert_eq!(f.settings(&p, (None, Some(s(2.0))), Path::new("")).range, Some((Time::ZERO, s(2.0))));
        assert_eq!(f.settings(&p, NONE, Path::new("")).range, None);
    }
    #[test]
    fn times_and_sizes_in_words() {
        let l = |s| length(Time::from_secs(s));
        assert_eq!([l(2.5), l(59.6), l(73.1), l(3900.0)], ["2,5 s", "1 min", "1 min 13 s", "1 h 5 min"]);
        assert_eq!([weight(400), weight(12_400_000), weight(3_210_000_000)], ["1 KB", "12,4 MB", "3,21 GB"]);
        let r = |s| remaining(std::time::Duration::from_secs(s));
        assert!(r(22).contains("25") && r(150).contains('3') && r(3700).contains("1 h 1 min"));
        assert!(
            rates(FrameRate::FPS_29_97, Format::H264).contains(&FrameRate::FPS_29_97)
                && rates(FrameRate::FPS_30, Format::H264).len() == 5
        );
        assert_eq!(sizes(&SequenceSettings::default()), [None, Some(720), Some(480), Some(360)]);
    }
}
