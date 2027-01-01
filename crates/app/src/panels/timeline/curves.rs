//! Keyframes of the selected clip, under the tracks.
use crate::{
    app::App,
    i18n::t,
    library, theme,
    widgets::keyframes::{self, Keys, Lane},
};
use egui::Ui;
use ve_core::*;

/// Visits every value of a clip that can be animated, always in the same order.
pub fn visit(c: &mut Clip, f: &mut dyn FnMut(String, &mut dyn Keys)) {
    let Clip { transform: x, effects, masks, audio, speed, .. } = c;
    f(t("prop.position").into(), &mut x.position);
    f(t("prop.scale").into(), &mut x.scale);
    f(t("prop.rotation").into(), &mut x.rotation);
    f(t("prop.crop").into(), &mut x.crop);
    f(t("prop.opacity").into(), &mut x.opacity);
    f(t("prop.speed").into(), speed);
    for e in effects {
        for (k, v) in &mut e.params {
            let name = format!("{} · {}", library::effect_name(&e.kind), library::param_name(&e.kind, k));
            match v {
                ParamValue::Float(a) => f(name, a),
                ParamValue::Color(a) => f(name, a),
                _ => {}
            }
        }
    }
    for m in masks {
        for (n, a) in [
            ("mask.center", &mut m.center as &mut dyn Keys),
            ("mask.size", &mut m.size),
            ("mask.rotation", &mut m.rotation),
            ("mask.feather", &mut m.feather),
        ] {
            f(format!("{} · {}", t("group.masks"), t(n)), a);
        }
    }
    f(t("prop.volume").into(), &mut audio.volume_db);
    f(t("prop.pan").into(), &mut audio.pan);
}

pub(super) fn show(app: &mut App, ui: &mut Ui) {
    let p = app.editor.snapshot();
    // The sound of a selected video may be the one that is animated.
    let clips: Vec<&Clip> = app.sel.clips.iter().filter_map(|c| p.seq().clip(*c)).collect();
    let animated = |c: &Clip| {
        let mut c = c.clone();
        let mut n = false;
        visit(&mut c, &mut |_, k| n |= !k.list().is_empty());
        n
    };
    let Some(clip) = clips.iter().copied().find(|c| animated(c)).or(clips.first().copied()) else {
        ui.centered_and_justified(|ui| {
            ui.label(egui::RichText::new(t("keys.select")).color(theme::TEXT_FAINT))
        });
        return;
    };
    if app.timeline.keys_of != Some(clip.id) {
        app.timeline.keys_of = Some(clip.id);
        app.timeline.keys = Default::default();
    }
    let (mut lanes, mut which, mut i) = (vec![], vec![], 0);
    visit(&mut clip.clone(), &mut |name, k| {
        if !k.list().is_empty() {
            lanes.push(Lane::new(name, k));
            which.push(i);
        }
        i += 1;
    });
    let fps = app.fps();
    let out =
        keyframes::editor(ui, &mut app.timeline.keys, &lanes, clip.duration, clip.local(app.playhead), fps);
    if let Some(t) = out.seek {
        let to = clip.start + t;
        app.seek(to);
    }
    if !out.edits.is_empty() {
        let id = clip.id;
        app.edit_merged("undo.keys", "keys", |p| {
            let Some(c) = p.seq_mut().clip_mut(id) else { return };
            for (lane, e) in &out.edits {
                let mut i = 0;
                visit(c, &mut |_, k| {
                    if which.get(*lane) == Some(&i) {
                        k.edit(e);
                    }
                    i += 1;
                });
            }
        });
    }
}
