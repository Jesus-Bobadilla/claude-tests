//! Short messages in a corner. Errors say what to do next.
use crate::theme::{self, icon};
use egui::{Align2, Color32, RichText};

/// Tone of a message.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Info,
    Success,
    Error,
}

struct Toast {
    tone: Tone,
    text: String,
    until: f64,
}

/// Messages on screen.
#[derive(Default)]
pub struct Toasts {
    list: Vec<Toast>,
    queue: Vec<(Tone, String)>,
}

impl Toasts {
    /// Something that happened and may interest the user.
    pub fn info(&mut self, s: impl Into<String>) {
        self.queue.push((Tone::Info, s.into()));
    }
    /// Something the user asked for is done.
    pub fn success(&mut self, s: impl Into<String>) {
        self.queue.push((Tone::Success, s.into()));
    }
    /// Something failed. Say what to do about it.
    pub fn error(&mut self, s: impl Into<String>) {
        let s = s.into();
        log::warn!("{s}");
        self.queue.push((Tone::Error, s));
    }
    /// Texts on screen or about to be, newest last.
    pub fn texts(&self) -> Vec<&str> {
        self.list.iter().map(|t| t.text.as_str()).chain(self.queue.iter().map(|q| q.1.as_str())).collect()
    }

    /// Draws them over everything.
    pub fn show(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        for (tone, text) in self.queue.drain(..) {
            self.list.retain(|t| t.text != text);
            self.list.push(Toast { tone, text, until: now + if tone == Tone::Error { 8.0 } else { 3.5 } });
        }
        self.list.retain(|t| t.until > now);
        let drop = self.list.len().saturating_sub(4);
        self.list.drain(..drop);
        let Some(next) = self.list.iter().map(|t| t.until - now).reduce(f64::min) else { return };
        ctx.request_repaint_after_secs(next as f32 + 0.02);
        let mut gone = None;
        egui::Area::new(egui::Id::unique("toasts"))
            .anchor(Align2::CENTER_TOP, [0.0, 60.0])
            .order(egui::Order::Tooltip)
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    for (i, t) in self.list.iter().enumerate() {
                        let (ic, col) = match t.tone {
                            Tone::Info => (icon::INFO, theme::TEXT_DIM),
                            Tone::Success => (icon::CHECK_CIRCLE, theme::OK),
                            Tone::Error => (icon::WARNING_CIRCLE, theme::DANGER),
                        };
                        let r = egui::Frame::new()
                            .fill(theme::RAISED_2)
                            .corner_radius(10)
                            .inner_margin(egui::Margin::symmetric(14, 10))
                            .stroke((1.0, col.gamma_multiply(0.45)))
                            .shadow(egui::Shadow {
                                offset: [0, 4],
                                blur: 18,
                                spread: 0,
                                color: Color32::from_black_alpha(110),
                            })
                            .show(ui, |ui| {
                                ui.set_max_width(520.0);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(ic).size(18.0).color(col));
                                    ui.add(
                                        egui::Label::new(RichText::new(&t.text).color(theme::TEXT)).wrap(),
                                    );
                                });
                            })
                            .response;
                        if r.interact(egui::Sense::click()).clicked() {
                            gone = Some(i);
                        }
                        ui.add_space(6.0);
                    }
                });
            });
        if let Some(i) = gone {
            self.list.remove(i);
        }
    }
}
