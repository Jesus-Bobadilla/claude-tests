//! Catalogue of effects. The interface builds its panels from it, and the engines implement each `id`.
//!
//! Visible names live in the translation file: `fx.<id>` and `fx.<id>.<param>`.
use crate::{anim::Animated, ids::*, time::Time};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf, sync::OnceLock};

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum ParamValue {
    Float(Animated<f32>),
    /// Linear-light or wheel offsets depending on the parameter, see [`ParamKind`].
    Color(Animated<[f32; 4]>),
    Bool(bool),
    Choice(u32),
    /// Control points in 0..=1, sorted by x. Monotone cubic interpolation.
    Curve(Vec<[f32; 2]>),
    File(Option<PathBuf>),
    Track(Option<TrackId>),
}

#[derive(Clone, Debug)]
pub enum ParamKind {
    Float {
        min: f32,
        max: f32,
        default: f32,
        unit: &'static str,
        log: bool,
    },
    /// sRGB colour picker. Stored as sRGB 0..=1 with straight alpha.
    Color {
        default: [f32; 4],
    },
    /// Colour wheel: r, g, b offsets in -1..=1 and a = brightness offset in -1..=1. Neutral is all 0.
    Wheel,
    Bool {
        default: bool,
    },
    Choice {
        options: &'static [&'static str],
        default: u32,
    },
    Curve,
    File {
        extensions: &'static [&'static str],
    },
    /// Another track, used as side-chain.
    Track,
}

#[derive(Clone, Debug)]
pub struct ParamDef {
    pub id: &'static str,
    pub kind: ParamKind,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Category {
    Basic,
    Color,
    Filter,
    Composite,
    Audio,
}

#[derive(Clone, Debug)]
pub struct EffectDef {
    pub id: &'static str,
    pub category: Category,
    pub params: Vec<ParamDef>,
    /// Runs in canvas space, after the clip was placed, so it can spill outside of the clip (shadows, glow).
    pub after_transform: bool,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Effect {
    pub id: EffectId,
    /// Catalogue id.
    pub kind: String,
    pub enabled: bool,
    pub params: BTreeMap<String, ParamValue>,
}

impl ParamDef {
    pub fn default_value(&self) -> ParamValue {
        match &self.kind {
            ParamKind::Float { default, .. } => ParamValue::Float((*default).into()),
            ParamKind::Color { default } => ParamValue::Color((*default).into()),
            ParamKind::Wheel => ParamValue::Color([0.0; 4].into()),
            ParamKind::Bool { default } => ParamValue::Bool(*default),
            ParamKind::Choice { default, .. } => ParamValue::Choice(*default),
            ParamKind::Curve => ParamValue::Curve(vec![[0.0, 0.0], [1.0, 1.0]]),
            ParamKind::File { .. } => ParamValue::File(None),
            ParamKind::Track => ParamValue::Track(None),
        }
    }
}

impl Effect {
    pub fn new(kind: &str) -> Option<Self> {
        let d = def(kind)?;
        let params = d.params.iter().map(|p| (p.id.to_string(), p.default_value())).collect();
        Some(Self { id: EffectId::new(), kind: kind.into(), enabled: true, params })
    }
    pub fn def(&self) -> Option<&'static EffectDef> {
        def(&self.kind)
    }
    fn value(&self, p: &str) -> Option<ParamValue> {
        self.params
            .get(p)
            .cloned()
            .or_else(|| Some(self.def()?.params.iter().find(|d| d.id == p)?.default_value()))
    }
    /// Value at `t`, falling back to the catalogue default. Unknown parameters give 0.
    pub fn float(&self, p: &str, t: Time) -> f32 {
        match self.params.get(p) {
            Some(ParamValue::Float(a)) => a.at(t),
            _ => match self.value(p) {
                Some(ParamValue::Float(a)) => a.base,
                _ => 0.0,
            },
        }
    }
    pub fn color(&self, p: &str, t: Time) -> [f32; 4] {
        match self.value(p) {
            Some(ParamValue::Color(a)) => a.at(t),
            _ => [0.0; 4],
        }
    }
    pub fn bool(&self, p: &str) -> bool {
        matches!(self.value(p), Some(ParamValue::Bool(true)))
    }
    pub fn choice(&self, p: &str) -> u32 {
        match self.value(p) {
            Some(ParamValue::Choice(c)) => c,
            _ => 0,
        }
    }
    pub fn curve(&self, p: &str) -> Vec<[f32; 2]> {
        match self.value(p) {
            Some(ParamValue::Curve(c)) => c,
            _ => vec![[0.0, 0.0], [1.0, 1.0]],
        }
    }
    pub fn file(&self, p: &str) -> Option<PathBuf> {
        match self.value(p) {
            Some(ParamValue::File(f)) => f,
            _ => None,
        }
    }
    pub fn track(&self, p: &str) -> Option<TrackId> {
        match self.value(p) {
            Some(ParamValue::Track(f)) => f,
            _ => None,
        }
    }
    pub fn set(&mut self, p: &str, v: ParamValue) {
        self.params.insert(p.into(), v);
    }
    /// Builder used by tests and demos.
    pub fn with(mut self, p: &str, v: f32) -> Self {
        self.set(p, ParamValue::Float(v.into()));
        self
    }
    pub fn shift_keys(&mut self, d: Time) {
        for v in self.params.values_mut() {
            match v {
                ParamValue::Float(a) => a.shift(d),
                ParamValue::Color(a) => a.shift(d),
                _ => {}
            }
        }
    }
    pub fn stretch_keys(&mut self, k: f64) {
        for v in self.params.values_mut() {
            match v {
                ParamValue::Float(a) => a.stretch(k),
                ParamValue::Color(a) => a.stretch(k),
                _ => {}
            }
        }
    }
}

pub fn def(id: &str) -> Option<&'static EffectDef> {
    registry().iter().find(|d| d.id == id)
}
pub fn video_effects() -> impl Iterator<Item = &'static EffectDef> {
    registry().iter().filter(|d| d.category != Category::Audio)
}
pub fn audio_effects() -> impl Iterator<Item = &'static EffectDef> {
    registry().iter().filter(|d| d.category == Category::Audio)
}

fn f(id: &'static str, min: f32, max: f32, default: f32, unit: &'static str) -> ParamDef {
    ParamDef { id, kind: ParamKind::Float { min, max, default, unit, log: false } }
}
fn fl(id: &'static str, min: f32, max: f32, default: f32, unit: &'static str) -> ParamDef {
    ParamDef { id, kind: ParamKind::Float { min, max, default, unit, log: true } }
}
fn p(id: &'static str, kind: ParamKind) -> ParamDef {
    ParamDef { id, kind }
}
fn col(id: &'static str, default: [f32; 4]) -> ParamDef {
    p(id, ParamKind::Color { default })
}

pub fn registry() -> &'static [EffectDef] {
    static R: OnceLock<Vec<EffectDef>> = OnceLock::new();
    R.get_or_init(|| {
        use Category::*;
        let e = |id, category, params| EffectDef { id, category, params, after_transform: false };
        let after = |id, category, params| EffectDef { id, category, params, after_transform: true };
        vec![
            // Distances are in pixels of the sequence, whatever the preview resolution is.
            e(
                "basic",
                Basic,
                vec![
                    f("exposure", -5.0, 5.0, 0.0, "EV"),
                    f("contrast", -1.0, 1.0, 0.0, ""),
                    f("saturation", 0.0, 2.0, 1.0, ""),
                    f("vibrance", -1.0, 1.0, 0.0, ""),
                    f("temperature", -1.0, 1.0, 0.0, ""),
                    f("tint", -1.0, 1.0, 0.0, ""),
                    f("highlights", -1.0, 1.0, 0.0, ""),
                    f("shadows", -1.0, 1.0, 0.0, ""),
                    f("whites", -1.0, 1.0, 0.0, ""),
                    f("blacks", -1.0, 1.0, 0.0, ""),
                ],
            ),
            e(
                "curves",
                Color,
                vec![
                    p("master", ParamKind::Curve),
                    p("red", ParamKind::Curve),
                    p("green", ParamKind::Curve),
                    p("blue", ParamKind::Curve),
                ],
            ),
            e(
                "wheels",
                Color,
                vec![
                    p("shadows", ParamKind::Wheel),
                    p("midtones", ParamKind::Wheel),
                    p("highlights", ParamKind::Wheel),
                ],
            ),
            e("hsl", Color, {
                let mut v = Vec::new();
                for (h, s, l) in [
                    ("red_h", "red_s", "red_l"),
                    ("orange_h", "orange_s", "orange_l"),
                    ("yellow_h", "yellow_s", "yellow_l"),
                    ("green_h", "green_s", "green_l"),
                    ("cyan_h", "cyan_s", "cyan_l"),
                    ("blue_h", "blue_s", "blue_l"),
                    ("purple_h", "purple_s", "purple_l"),
                    ("magenta_h", "magenta_s", "magenta_l"),
                ] {
                    v.extend([f(h, -1.0, 1.0, 0.0, ""), f(s, -1.0, 1.0, 0.0, ""), f(l, -1.0, 1.0, 0.0, "")]);
                }
                v
            }),
            e(
                "lut",
                Color,
                vec![p("file", ParamKind::File { extensions: &["cube"] }), f("intensity", 0.0, 1.0, 1.0, "")],
            ),
            e("black_white", Color, vec![f("amount", 0.0, 1.0, 1.0, "")]),
            e(
                "duotone",
                Color,
                vec![
                    col("dark", [0.1, 0.05, 0.3, 1.0]),
                    col("light", [1.0, 0.85, 0.6, 1.0]),
                    f("amount", 0.0, 1.0, 1.0, ""),
                ],
            ),
            e("invert", Color, vec![f("amount", 0.0, 1.0, 1.0, "")]),
            e("blur", Filter, vec![fl("radius", 0.0, 200.0, 12.0, "px")]),
            e("sharpen", Filter, vec![f("amount", 0.0, 3.0, 0.6, ""), f("radius", 0.5, 10.0, 1.5, "px")]),
            e(
                "vignette",
                Filter,
                vec![
                    f("amount", -1.0, 1.0, 0.5, ""),
                    f("size", 0.0, 1.5, 0.75, ""),
                    f("softness", 0.01, 1.0, 0.5, ""),
                ],
            ),
            e("grain", Filter, vec![f("amount", 0.0, 1.0, 0.2, ""), f("size", 1.0, 8.0, 1.5, "px")]),
            after(
                "glow",
                Filter,
                vec![
                    f("threshold", 0.0, 2.0, 0.8, ""),
                    f("intensity", 0.0, 3.0, 0.7, ""),
                    fl("radius", 1.0, 200.0, 30.0, "px"),
                ],
            ),
            e("pixelate", Filter, vec![fl("size", 1.0, 200.0, 16.0, "px")]),
            e("chromatic", Filter, vec![f("amount", 0.0, 50.0, 6.0, "px")]),
            e(
                "mirror",
                Filter,
                vec![
                    p("horizontal", ParamKind::Bool { default: true }),
                    p("vertical", ParamKind::Bool { default: false }),
                ],
            ),
            e(
                "chroma_key",
                Composite,
                vec![
                    col("color", [0.0, 0.85, 0.2, 1.0]),
                    f("tolerance", 0.0, 1.0, 0.3, ""),
                    f("softness", 0.0, 1.0, 0.15, ""),
                    f("spill", 0.0, 1.0, 0.7, ""),
                ],
            ),
            e(
                "round_corners",
                Composite,
                vec![
                    f("radius", 0.0, 0.5, 0.08, ""),
                    f("border", 0.0, 60.0, 0.0, "px"),
                    col("color", [1.0, 1.0, 1.0, 1.0]),
                ],
            ),
            after(
                "drop_shadow",
                Composite,
                vec![
                    col("color", [0.0, 0.0, 0.0, 0.7]),
                    f("distance", 0.0, 200.0, 16.0, "px"),
                    f("angle", 0.0, 360.0, 90.0, "°"),
                    fl("blur", 0.0, 200.0, 24.0, "px"),
                ],
            ),
            // Audio. Levels in dB, times in ms, frequencies in Hz.
            e(
                "eq",
                Audio,
                vec![
                    fl("low_cut", 10.0, 1000.0, 10.0, "Hz"),
                    fl("low_freq", 20.0, 1000.0, 100.0, "Hz"),
                    f("low_gain", -24.0, 24.0, 0.0, "dB"),
                    fl("mid1_freq", 50.0, 5000.0, 400.0, "Hz"),
                    f("mid1_gain", -24.0, 24.0, 0.0, "dB"),
                    fl("mid1_q", 0.1, 10.0, 1.0, ""),
                    fl("mid2_freq", 200.0, 16000.0, 2500.0, "Hz"),
                    f("mid2_gain", -24.0, 24.0, 0.0, "dB"),
                    fl("mid2_q", 0.1, 10.0, 1.0, ""),
                    fl("high_freq", 1000.0, 20000.0, 8000.0, "Hz"),
                    f("high_gain", -24.0, 24.0, 0.0, "dB"),
                    fl("high_cut", 1000.0, 22000.0, 22000.0, "Hz"),
                ],
            ),
            e(
                "compressor",
                Audio,
                vec![
                    f("threshold", -60.0, 0.0, -18.0, "dB"),
                    fl("ratio", 1.0, 20.0, 3.0, ":1"),
                    fl("attack", 0.1, 200.0, 10.0, "ms"),
                    fl("release", 5.0, 2000.0, 120.0, "ms"),
                    f("knee", 0.0, 24.0, 6.0, "dB"),
                    f("makeup", 0.0, 24.0, 0.0, "dB"),
                    p("sidechain", ParamKind::Track),
                ],
            ),
            e(
                "gate",
                Audio,
                vec![
                    f("threshold", -90.0, 0.0, -45.0, "dB"),
                    fl("attack", 0.1, 100.0, 2.0, "ms"),
                    fl("hold", 0.0, 1000.0, 60.0, "ms"),
                    fl("release", 5.0, 2000.0, 150.0, "ms"),
                    f("range", -90.0, 0.0, -60.0, "dB"),
                ],
            ),
            e(
                "limiter",
                Audio,
                vec![
                    f("ceiling", -24.0, 0.0, -1.0, "dB"),
                    f("gain", 0.0, 24.0, 0.0, "dB"),
                    fl("release", 5.0, 1000.0, 80.0, "ms"),
                ],
            ),
            e(
                "reverb",
                Audio,
                vec![
                    f("size", 0.0, 1.0, 0.6, ""),
                    f("damping", 0.0, 1.0, 0.4, ""),
                    f("predelay", 0.0, 200.0, 15.0, "ms"),
                    f("width", 0.0, 1.0, 1.0, ""),
                    f("mix", 0.0, 1.0, 0.25, ""),
                ],
            ),
            e(
                "delay",
                Audio,
                vec![
                    fl("time", 1.0, 2000.0, 350.0, "ms"),
                    f("feedback", 0.0, 0.95, 0.35, ""),
                    f("tone", 0.0, 1.0, 0.5, ""),
                    p("ping_pong", ParamKind::Bool { default: false }),
                    f("mix", 0.0, 1.0, 0.25, ""),
                ],
            ),
            e("pitch", Audio, vec![f("semitones", -24.0, 24.0, 0.0, "st")]),
        ]
    })
}
