//! The big tabs. Each one is a function that draws under the top bar.
pub mod audio;
pub mod color;
pub mod edit;
pub mod export;
pub mod scene3d;
pub mod texture;

use crate::{
    app::App,
    i18n::t,
    shortcuts::{Command, Group},
    theme::icon,
};
use egui::Ui;

/// Size for a panel: the one the user gave it, also in another session, or `usual`. Call it just before the panel, with
/// its id. Sizes belong to windows of about the same size as this one.
pub(crate) fn remembered(
    app: &mut App,
    ui: &Ui,
    id: impl egui::AsIdSalt,
    name: &str,
    tall: bool,
    usual: f32,
) -> f32 {
    let full = ui.ctx().content_rect().size();
    let key = format!("{name} {}x{}", (full.x / 260.0) as u32, (full.y / 160.0) as u32);
    if let Some(now) = egui::PanelState::load(ui, ui.scope_id().with_salt(egui::IdSalt::new(id))) {
        let v = if tall { now.size().y } else { now.size().x };
        if app.settings.panels.get(&key).map_or((v - usual).abs() > 2.0, |x| *x != v) {
            app.settings.panels.insert(key, v);
        }
        return usual;
    }
    app.settings.panels.get(&key).copied().filter(|v| v.is_finite()).unwrap_or(usual)
}

/// A big tab.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Workspace {
    #[default]
    Edit,
    Color,
    Audio,
    Scene3d,
    Texture,
    Export,
}
impl Workspace {
    /// The ones in the middle of the top bar. Export has its own button.
    pub const TABS: &'static [Workspace] =
        &[Workspace::Edit, Workspace::Color, Workspace::Audio, Workspace::Scene3d, Workspace::Texture];
    /// Visible name.
    pub fn name(self) -> &'static str {
        t(match self {
            Self::Edit => "ws.edit",
            Self::Color => "ws.color",
            Self::Audio => "ws.audio",
            Self::Scene3d => "ws.scene3d",
            Self::Texture => "ws.texture",
            Self::Export => "ws.export",
        })
    }
    /// What it is for.
    pub fn hint(self) -> &'static str {
        t(match self {
            Self::Edit => "ws.edit.hint",
            Self::Color => "ws.color.hint",
            Self::Audio => "ws.audio.hint",
            Self::Scene3d => "ws.scene3d.hint",
            Self::Texture => "ws.texture.hint",
            Self::Export => "ws.export.hint",
        })
    }
    /// Its icon.
    pub fn icon(self) -> &'static str {
        match self {
            Self::Edit => icon::SCISSORS,
            Self::Color => icon::PALETTE,
            Self::Audio => icon::WAVEFORM,
            Self::Scene3d => icon::CUBE,
            Self::Texture => icon::PAINT_BRUSH,
            Self::Export => icon::EXPORT,
        }
    }
}

/// Whether a command makes sense while a tab is open. The keys of the others stay in the input, so the tab can use them:
/// otherwise they would change a timeline that is not in sight.
pub fn allows(ws: Workspace, c: Command) -> bool {
    let always = c.group() == Group::File || matches!(c, Command::Undo | Command::Redo);
    match ws {
        Workspace::Edit | Workspace::Audio => true,
        Workspace::Texture | Workspace::Export => always,
        Workspace::Color | Workspace::Scene3d => always || c.group() == Group::Play,
    }
}

/// Lets the open tab take its own keys, before the common ones.
pub fn keys(app: &mut App, ctx: &egui::Context) {
    if app.workspace == Workspace::Scene3d {
        scene3d::keys(app, ctx);
    }
}

/// Draws the tab that is open.
pub fn show(app: &mut App, ui: &mut Ui) {
    match app.workspace {
        Workspace::Edit => edit::show(app, ui),
        Workspace::Color => color::show(app, ui),
        Workspace::Audio => audio::show(app, ui),
        Workspace::Scene3d => scene3d::show(app, ui),
        Workspace::Texture => texture::show(app, ui),
        Workspace::Export => export::show(app, ui),
    }
}
