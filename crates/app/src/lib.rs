//! The desktop interface of Montaje: window, panels, timeline and everything the user touches.
//!
//! [`app::App`] holds the state. Each panel is a function `show(app, ui)`, so panels never own the document and can be
//! added without touching the others. Every change to the document goes through [`app::App::edit`] or
//! [`app::App::edit_merged`], which is what makes undo work everywhere.
pub mod app;
pub mod cli;
pub mod commands;
pub mod demo;
pub mod dialogs;
pub mod files;
pub mod geometry;
pub mod i18n;
pub mod library;
pub mod measure;
pub mod panels;
pub mod picker;
pub mod pictures;
pub mod settings;
pub mod shortcuts;
pub mod system;
pub mod theme;
pub mod toasts;
pub mod widgets;
pub mod workspaces;

pub use app::App;

#[cfg(test)]
mod tests;
