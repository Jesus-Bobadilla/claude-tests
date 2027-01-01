//! What the left panel offers besides the user's files: titles, transitions, effects and elements.
use crate::{i18n::t, theme::icon};
use glam::{Vec2, Vec3};
use ve_core::*;

/// Something being dragged from the left panel, or clicked there.
#[derive(Clone, PartialEq, Debug)]
pub enum Item {
    /// Files of the project, in order.
    Media(Vec<MediaId>),
    /// Index in [`texts`].
    Text(usize),
    Transition(TransitionKind),
    /// Catalogue id.
    Effect(&'static str),
    Element(Element),
}

/// Generated clips.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Element {
    Solid,
    Gradient,
    Adjustment,
    Scene,
}
impl Element {
    /// In the order shown.
    pub const ALL: [Element; 4] = [Element::Solid, Element::Gradient, Element::Adjustment, Element::Scene];
    /// Visible name.
    pub fn name(self) -> &'static str {
        t(match self {
            Element::Solid => "element.solid",
            Element::Gradient => "element.gradient",
            Element::Adjustment => "element.adjustment",
            Element::Scene => "element.scene",
        })
    }
    /// What it is for.
    pub fn hint(self) -> &'static str {
        t(match self {
            Element::Solid => "element.solid.hint",
            Element::Gradient => "element.gradient.hint",
            Element::Adjustment => "element.adjustment.hint",
            Element::Scene => "element.scene.hint",
        })
    }
}

/// A title ready to use.
pub struct TextPreset {
    /// Visible name.
    pub name: &'static str,
    /// Group in the panel.
    pub group: &'static str,
    /// Measured for a canvas whose short side is 1080.
    pub style: TextSource,
    /// Offset from the centre, as a fraction of the canvas.
    pub offset: Vec2,
}

/// The titles offered.
pub fn texts() -> Vec<TextPreset> {
    let ms = Time::from_millis;
    let base = TextSource::default;
    let soft = [0.0, 0.0, 0.0, 0.55];
    let (titles, lower, subs) = (t("texts.titles"), t("texts.lower"), t("texts.subtitles"));
    let p = |name, group, offset, style| TextPreset { name: t(name), group, style, offset };
    vec![
        p(
            "text.title",
            titles,
            Vec2::ZERO,
            TextSource {
                text: t("text.sample.title").into(),
                size: 150.0,
                weight: 800,
                shadow_color: soft,
                shadow_blur: 18.0,
                animation: TextAnimation::Fade,
                animate_out: true,
                ..base()
            },
        ),
        p(
            "text.plain",
            titles,
            Vec2::ZERO,
            TextSource { text: t("text.sample.plain").into(), size: 84.0, weight: 500, ..base() },
        ),
        p(
            "text.impact",
            titles,
            Vec2::ZERO,
            TextSource {
                text: t("text.sample.impact").into(),
                size: 190.0,
                weight: 900,
                color: [1.0, 0.86, 0.2, 1.0],
                outline_width: 10.0,
                animation: TextAnimation::Pop,
                animation_time: ms(350),
                ..base()
            },
        ),
        p(
            "text.elegant",
            titles,
            Vec2::ZERO,
            TextSource {
                text: t("text.sample.elegant").into(),
                size: 88.0,
                weight: 300,
                letter_spacing: 18.0,
                animation: TextAnimation::LetterRise,
                animation_time: ms(900),
                animate_out: true,
                ..base()
            },
        ),
        p(
            "text.typewriter",
            titles,
            Vec2::ZERO,
            TextSource {
                text: t("text.sample.typewriter").into(),
                size: 76.0,
                weight: 500,
                font: "DejaVu Sans Mono".into(),
                animation: TextAnimation::Typewriter,
                animation_time: ms(1800),
                ..base()
            },
        ),
        p(
            "text.boxed",
            titles,
            Vec2::ZERO,
            TextSource {
                text: t("text.sample.boxed").into(),
                size: 92.0,
                weight: 700,
                color: [0.08, 0.08, 0.1, 1.0],
                box_color: [1.0; 4],
                box_padding: 34.0,
                box_radius: 20.0,
                animation: TextAnimation::SlideUp,
                ..base()
            },
        ),
        p(
            "text.lower",
            lower,
            Vec2::new(-0.27, 0.33),
            TextSource {
                text: t("text.sample.lower").into(),
                size: 52.0,
                weight: 700,
                align: TextAlign::Left,
                box_color: [0.05, 0.06, 0.08, 0.82],
                box_padding: 26.0,
                box_radius: 10.0,
                animation: TextAnimation::SlideLeft,
                animate_out: true,
                ..base()
            },
        ),
        p(
            "text.lower_accent",
            lower,
            Vec2::new(-0.27, 0.33),
            TextSource {
                text: t("text.sample.lower").into(),
                size: 48.0,
                weight: 700,
                align: TextAlign::Left,
                color: [0.14, 0.05, 0.03, 1.0],
                box_color: [1.0, 0.51, 0.37, 1.0],
                box_padding: 24.0,
                box_radius: 6.0,
                animation: TextAnimation::SlideLeft,
                animate_out: true,
                ..base()
            },
        ),
        p(
            "text.subtitle",
            subs,
            Vec2::new(0.0, 0.38),
            TextSource {
                text: t("text.sample.subtitle").into(),
                size: 54.0,
                weight: 600,
                outline_width: 5.0,
                shadow_color: soft,
                ..base()
            },
        ),
        p(
            "text.subtitle_box",
            subs,
            Vec2::new(0.0, 0.38),
            TextSource {
                text: t("text.sample.subtitle").into(),
                size: 50.0,
                weight: 600,
                box_color: [0.0, 0.0, 0.0, 0.7],
                box_padding: 16.0,
                box_radius: 8.0,
                ..base()
            },
        ),
        p(
            "text.subtitle_social",
            subs,
            Vec2::new(0.0, 0.25),
            TextSource {
                text: t("text.sample.social").into(),
                size: 92.0,
                weight: 900,
                color: [1.0, 1.0, 1.0, 1.0],
                outline_width: 9.0,
                animation: TextAnimation::WordByWord,
                animation_time: ms(900),
                ..base()
            },
        ),
    ]
}

/// Clip for a generated item. Scenes are added to the project. `None` for what is not a clip.
pub fn clip_for(p: &mut Project, item: &Item, start: Time) -> Option<Clip> {
    let s = p.seq().settings.clone();
    let canvas = Vec2::new(s.width as f32, s.height as f32);
    let dur = |v: f64| Time::from_secs(v).snap_to_frame(s.fps);
    Some(match item {
        Item::Text(i) => {
            let mut x = texts().into_iter().nth(*i)?;
            let k = canvas.min_element() / 1080.0;
            let y = &mut x.style;
            for v in [
                &mut y.size,
                &mut y.letter_spacing,
                &mut y.outline_width,
                &mut y.shadow_blur,
                &mut y.box_padding,
                &mut y.box_radius,
            ] {
                *v *= k;
            }
            y.shadow_offset *= k;
            let name = x.style.text.lines().next().unwrap_or_default().to_owned();
            let mut c = Clip::new(name, Source::Text(x.style), start, dur(4.0));
            c.transform.position = (x.offset * canvas).into();
            c
        }
        Item::Element(Element::Solid) => {
            Clip::new(Element::Solid.name(), Source::Solid([0.93, 0.33, 0.27, 1.0]), start, dur(5.0))
        }
        Item::Element(Element::Gradient) => Clip::new(
            Element::Gradient.name(),
            Source::Gradient { from: [0.36, 0.22, 0.85, 1.0], to: [0.98, 0.45, 0.5, 1.0], angle: 45.0 },
            start,
            dur(5.0),
        ),
        Item::Element(Element::Adjustment) => {
            Clip::new(Element::Adjustment.name(), Source::Adjustment, start, dur(5.0))
        }
        Item::Element(Element::Scene) => {
            let mut sc = Scene3D::new(format!("{} {}", t("element.scene"), p.scenes.len() + 1));
            let m = Material { base_color: [1.0, 0.51, 0.37, 1.0].into(), ..Default::default() };
            sc.add(
                Node::new(t("element.scene.cube"), NodeKind::Shape { shape: Shape::Cube, material: m })
                    .at(Vec3::new(0.0, 0.1, 0.0))
                    .rotated(Vec3::new(0.0, 32.0, 0.0)),
            );
            let c = Clip::new(sc.name.clone(), Source::Scene(sc.id), start, sc.duration);
            p.scenes.push(sc);
            c
        }
        Item::Media(_) | Item::Transition(_) | Item::Effect(_) => return None,
    })
}

/// Visible name of a transition.
pub fn transition_name(k: TransitionKind) -> &'static str {
    t(&format!("transition.{k:?}"))
}
/// Visible name of an effect.
pub fn effect_name(id: &str) -> &'static str {
    t(&format!("fx.{id}"))
}
/// Visible name of a parameter of an effect.
pub fn param_name(effect: &str, param: &str) -> &'static str {
    t(&format!("fx.{effect}.{param}"))
}

/// Icon of an effect.
pub fn effect_icon(id: &str) -> &'static str {
    match id {
        "basic" => icon::SUN,
        "curves" => icon::CHART_LINE_UP,
        "wheels" => icon::CIRCLES_THREE,
        "hsl" => icon::RAINBOW,
        "lut" => icon::FILM_SLATE,
        "black_white" => icon::CIRCLE_HALF,
        "duotone" => icon::CIRCLES_THREE_PLUS,
        "invert" => icon::YIN_YANG,
        "blur" => icon::DROP,
        "sharpen" => icon::DIAMOND,
        "vignette" => icon::APERTURE,
        "grain" => icon::DOTS_NINE,
        "glow" => icon::SPARKLE,
        "pixelate" => icon::GRID_NINE,
        "chromatic" => icon::INTERSECT,
        "mirror" => icon::FLIP_HORIZONTAL,
        "chroma_key" => icon::PERSON_SIMPLE,
        "round_corners" => icon::CORNERS_OUT,
        "drop_shadow" => icon::COPY_SIMPLE,
        "eq" => icon::EQUALIZER,
        "compressor" => icon::ARROWS_IN_LINE_VERTICAL,
        "gate" => icon::DOOR,
        "limiter" => icon::ALIGN_TOP,
        "reverb" => icon::BROADCAST,
        "delay" => icon::REPEAT,
        "pitch" => icon::MUSIC_NOTE,
        _ => icon::MAGIC_WAND,
    }
}
