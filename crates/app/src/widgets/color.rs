//! Colour fields.
use super::param::{AnimEdit, RowOut, key_buttons};
use egui::Ui;
use ve_core::{Animated, Time, anim::Animatable};

fn bytes(c: [f32; 4]) -> [u8; 4] {
    c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// Swatch that opens a colour picker. sRGB with straight alpha.
pub fn swatch(ui: &mut Ui, c: &mut [f32; 4]) -> bool {
    let mut b = bytes(*c);
    let r = ui
        .scope(|ui| {
            ui.spacing_mut().interact_size = egui::vec2(54.0, 24.0);
            ui.color_edit_button_srgba_unmultiplied(&mut b)
        })
        .inner;
    super::name_of_field(ui, &r, egui::Role::ColorWell);
    r.changed().then(|| *c = b.map(|v| v as f32 / 255.0)).is_some()
}
/// The same without transparency.
pub fn swatch3(ui: &mut Ui, c: &mut [f32; 3]) -> bool {
    let mut b = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    let r = ui
        .scope(|ui| {
            ui.spacing_mut().interact_size = egui::vec2(54.0, 24.0);
            ui.color_edit_button_srgb(&mut b)
        })
        .inner;
    super::name_of_field(ui, &r, egui::Role::ColorWell);
    r.changed().then(|| *c = b.map(|v| v as f32 / 255.0)).is_some()
}
/// Name and swatch for an animated colour of 3 or 4 channels. Returns one edit per channel that changed.
pub fn row<T: Animatable>(
    ui: &mut Ui,
    label: &str,
    a: &Animated<T>,
    t: Time,
) -> (Vec<AnimEdit>, Option<Time>) {
    super::field(ui, label, |ui| {
        let v = a.at(t);
        let mut c: [f32; 4] = std::array::from_fn(|i| if i < T::CHANNELS { v.channel(i) } else { 1.0 });
        let changed = if T::CHANNELS > 3 {
            swatch(ui, &mut c)
        } else {
            let mut x = [c[0], c[1], c[2]];
            let r = swatch3(ui, &mut x);
            c[..3].copy_from_slice(&x);
            r
        };
        let mut out = if changed {
            (0..T::CHANNELS).map(|i| AnimEdit::Set { channel: i, value: c[i] }).collect()
        } else {
            vec![]
        };
        let k: RowOut = ui
            .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(46.0, 24.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        if !a.is_animated() {
                            ui.add_space(26.0);
                        }
                        key_buttons(ui, a, t)
                    },
                )
                .inner
            })
            .inner;
        out.extend(k.edit);
        (out, k.seek)
    })
}
