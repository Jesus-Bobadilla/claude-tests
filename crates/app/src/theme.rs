//! Colours, fonts and the look of the basic controls. One accent colour; everything else is quiet.
use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle,
};
use std::sync::Arc;
use ve_core::{Clip, MediaKind, Project, Source, TrackKind};

/// Solid variant, for states that are switched on.
pub use egui_phosphor::fill as icon_fill;
/// Icon font. Use the names from <https://phosphoricons.com>.
pub use egui_phosphor::regular as icon;

/// Behind the panels.
pub const BG: Color32 = Color32::from_rgb(0x0D, 0x0F, 0x13);
/// Panels.
pub const PANEL: Color32 = Color32::from_rgb(0x17, 0x1A, 0x20);
/// Controls and cards.
pub const RAISED: Color32 = Color32::from_rgb(0x22, 0x26, 0x2F);
/// Controls under the pointer, floating windows.
pub const RAISED_2: Color32 = Color32::from_rgb(0x2D, 0x32, 0x3D);
/// Fields and wells.
pub const SUNKEN: Color32 = Color32::from_rgb(0x10, 0x12, 0x17);
/// Separators.
pub const BORDER: Color32 = Color32::from_rgb(0x2B, 0x30, 0x3A);
/// Main text.
pub const TEXT: Color32 = Color32::from_rgb(0xE9, 0xEB, 0xEF);
/// Secondary text.
pub const TEXT_DIM: Color32 = Color32::from_rgb(0xA3, 0xAA, 0xB8);
/// Hints and disabled marks.
pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x74, 0x7B, 0x8A);
/// The accent: selection, playhead, main action.
pub const ACCENT: Color32 = Color32::from_rgb(0xFF, 0x82, 0x5E);
/// Accent mixed with the panel, for backgrounds of things switched on.
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(0x4A, 0x2E, 0x28);
/// Text over the accent.
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x24, 0x0E, 0x07);
/// Keyframes.
pub const KEY: Color32 = Color32::from_rgb(0xFF, 0xC8, 0x57);
/// Good news.
pub const OK: Color32 = Color32::from_rgb(0x5C, 0xC8, 0x8B);
/// Bad news.
pub const DANGER: Color32 = Color32::from_rgb(0xF2, 0x6D, 0x6D);
/// Guides when something snaps.
pub const GUIDE: Color32 = Color32::from_rgb(0x58, 0xC7, 0xF3);

/// Kinds of clip, each with its colour everywhere in the program.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Video,
    Image,
    Audio,
    Text,
    Shape,
    Scene,
    Sequence,
    Adjustment,
}
impl Kind {
    /// Colour of blocks and badges.
    pub const fn color(self) -> Color32 {
        match self {
            Kind::Video => Color32::from_rgb(0x3E, 0x6A, 0xAE),
            Kind::Image => Color32::from_rgb(0x2B, 0x83, 0x8C),
            Kind::Audio => Color32::from_rgb(0x2F, 0x7D, 0x56),
            Kind::Text => Color32::from_rgb(0x7D, 0x55, 0xB5),
            Kind::Shape => Color32::from_rgb(0xA2, 0x4B, 0x78),
            Kind::Scene => Color32::from_rgb(0xA8, 0x75, 0x23),
            Kind::Sequence => Color32::from_rgb(0x54, 0x60, 0xA6),
            Kind::Adjustment => Color32::from_rgb(0x5C, 0x66, 0x77),
        }
    }
    /// Its icon.
    pub const fn icon(self) -> &'static str {
        match self {
            Kind::Video => icon::FILM_STRIP,
            Kind::Image => icon::IMAGE,
            Kind::Audio => icon::MUSIC_NOTES,
            Kind::Text => icon::TEXT_T,
            Kind::Shape => icon::PALETTE,
            Kind::Scene => icon::CUBE,
            Kind::Sequence => icon::STACK,
            Kind::Adjustment => icon::SLIDERS_HORIZONTAL,
        }
    }
    /// Kind of a clip on a track.
    pub fn of(p: &Project, c: &Clip, track: TrackKind) -> Kind {
        if track == TrackKind::Audio {
            return Kind::Audio;
        }
        match &c.source {
            Source::Media(m) => p.media(*m).map_or(Kind::Video, |m| Kind::of_media(m.kind)),
            Source::Text(_) => Kind::Text,
            Source::Solid(_) | Source::Gradient { .. } => Kind::Shape,
            Source::Scene(_) => Kind::Scene,
            Source::Sequence(_) => Kind::Sequence,
            Source::Adjustment => Kind::Adjustment,
        }
    }
    /// Kind of an imported file.
    pub const fn of_media(k: MediaKind) -> Kind {
        match k {
            MediaKind::Video => Kind::Video,
            MediaKind::Audio => Kind::Audio,
            MediaKind::Image => Kind::Image,
            MediaKind::Model => Kind::Scene,
        }
    }
}

/// Inter with normal weight.
pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
/// Inter medium.
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}
/// Inter semibold.
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}
/// Inter bold.
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
/// Solid icons.
pub fn filled(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons-fill".into()))
}

/// Mix two opaque colours.
pub fn mix(a: Color32, b: Color32, k: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * k).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}
/// sRGB floats to a colour for the interface.
pub fn rgba(c: [f32; 4]) -> Color32 {
    let b = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    Color32::from_rgba_unmultiplied(b[0], b[1], b[2], b[3])
}
/// Opaque sRGB floats to a colour for the interface.
pub fn rgb(c: [f32; 3]) -> Color32 {
    rgba([c[0], c[1], c[2], 1.0])
}

fn fonts() -> FontDefinitions {
    let mut f = FontDefinitions::default();
    for (n, d) in [
        ("inter", include_bytes!("../assets/fonts/Inter-Regular.otf").as_slice()),
        ("inter-medium", include_bytes!("../assets/fonts/Inter-Medium.otf").as_slice()),
        ("inter-semibold", include_bytes!("../assets/fonts/Inter-SemiBold.otf").as_slice()),
        ("inter-bold", include_bytes!("../assets/fonts/Inter-Bold.otf").as_slice()),
    ] {
        f.font_data.insert(n.into(), Arc::new(FontData::from_static(d)));
    }
    f.font_data.insert("phosphor".into(), Arc::new(egui_phosphor::Variant::Regular.font_data()));
    f.font_data.insert("phosphor-fill".into(), Arc::new(egui_phosphor::Variant::Fill.font_data()));
    let fallback = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let family = |main: &str, icons: &str| {
        [main.to_owned(), icons.to_owned()].into_iter().chain(fallback.iter().cloned()).collect::<Vec<_>>()
    };
    f.families.insert(FontFamily::Proportional, family("inter", "phosphor"));
    for (n, m) in [("medium", "inter-medium"), ("semibold", "inter-semibold"), ("bold", "inter-bold")] {
        f.families.insert(FontFamily::Name(n.into()), family(m, "phosphor"));
    }
    f.families.insert(FontFamily::Name("icons-fill".into()), vec!["phosphor-fill".into(), "inter".into()]);
    f
}

/// Applies fonts and style to a context.
pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.options_mut(|o| {
        o.theme_preference = egui::ThemePreference::Dark;
        // The same keys zoom the timeline.
        o.zoom_with_keyboard = false;
        o.quit_shortcuts.clear();
    });
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, regular(11.5)),
            (TextStyle::Body, regular(13.5)),
            (TextStyle::Button, medium(13.5)),
            (TextStyle::Heading, semibold(18.0)),
            (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 7.0);
        s.spacing.button_padding = egui::vec2(11.0, 6.0);
        s.spacing.interact_size = egui::vec2(36.0, 28.0);
        s.spacing.menu_margin = Margin::same(6);
        s.spacing.window_margin = Margin::same(18);
        s.spacing.slider_rail_height = 4.0;
        s.spacing.icon_width = 18.0;
        s.spacing.icon_width_inner = 10.0;
        s.spacing.combo_width = 60.0;
        s.spacing.combo_height = 340.0;
        s.spacing.tooltip_width = 340.0;
        s.spacing.scroll =
            egui::style::ScrollStyle { bar_width: 8.0, ..egui::style::ScrollStyle::floating() };
        s.interaction.tooltip_delay = 0.45;
        s.interaction.selectable_labels = false;
        s.interaction.resize_grab_radius_side = 4.0;
        s.animation_time = 0.1;
        let v = &mut s.visuals;
        *v = egui::Visuals::dark();
        v.override_text_color = None;
        v.weak_text_color = Some(TEXT_FAINT);
        v.panel_fill = PANEL;
        v.window_fill = mix(PANEL, RAISED, 0.5);
        v.window_stroke = Stroke::new(1.0, BORDER);
        v.window_corner_radius = CornerRadius::same(14);
        v.menu_corner_radius = CornerRadius::same(10);
        v.window_shadow =
            Shadow { offset: [0, 12], blur: 40, spread: 0, color: Color32::from_black_alpha(150) };
        v.popup_shadow =
            Shadow { offset: [0, 6], blur: 22, spread: 0, color: Color32::from_black_alpha(130) };
        v.extreme_bg_color = SUNKEN;
        v.text_edit_bg_color = Some(SUNKEN);
        v.faint_bg_color = mix(PANEL, RAISED, 0.4);
        v.hyperlink_color = ACCENT;
        v.warn_fg_color = KEY;
        v.error_fg_color = DANGER;
        v.selection.bg_fill = ACCENT_SOFT;
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.slider_trailing_fill = true;
        v.handle_shape = egui::style::HandleShape::Circle;
        v.indent_has_left_vline = false;
        v.button_frame = true;
        let r = CornerRadius::same(7);
        let w = &mut v.widgets;
        w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
        w.noninteractive.corner_radius = r;
        for (x, fill, text, line) in [
            (&mut w.inactive, RAISED, TEXT, Color32::TRANSPARENT),
            (&mut w.hovered, RAISED_2, Color32::WHITE, Color32::TRANSPARENT),
            (&mut w.active, mix(RAISED_2, ACCENT, 0.25), Color32::WHITE, Color32::TRANSPARENT),
            (&mut w.open, RAISED_2, Color32::WHITE, Color32::TRANSPARENT),
        ] {
            x.bg_fill = fill;
            x.weak_bg_fill = fill;
            x.bg_stroke = Stroke::new(1.0, line);
            x.fg_stroke = Stroke::new(1.0, text);
            x.corner_radius = r;
            x.expansion = 0.0;
        }
    });
}

/// Frame of a panel: a rounded card over the background.
pub fn card() -> egui::Frame {
    egui::Frame::new().fill(PANEL).corner_radius(10).inner_margin(0)
}
/// Space between panels.
pub const GAP: f32 = 6.0;
