//! What `montaje medir` plays: the goal of docs/PLAN.md. A whole 1080p film with colour, two videos over it, a title
//! and an animated 3D character.
use crate::kit::*;
use anyhow::{Context, Result};
use std::path::Path;
use ve_core::{
    glam::{Vec3, vec2, vec3},
    *,
};

pub fn build(media: &Path) -> Result<Editor> {
    let mut k = Kit::new("Prueba de velocidad", media, SequenceSettings::default(), 240.0);
    let film = k.media("../videos/viaje.mp4").context("crea antes demos/videos/viaje.mp4")?;
    let len = k.ed.project().media(film).map_or(0.0, |m| m.info.duration.secs()).floor();
    k.put(0, "Película con color", Source::Media(film), 0.0, len, |c| {
        c.effects.push(fx("basic", &[("contrast", 0.15), ("saturation", 1.2), ("temperature", 0.1)]));
        let mut curves = fx("curves", &[]);
        curves.set("master", ParamValue::Curve(vec![[0.0, 0.03], [0.25, 0.2], [0.75, 0.82], [1.0, 0.98]]));
        c.effects.push(curves);
    })?;
    for (row, rel, x) in [(1, "video/conejo.mp4", -600.0), (2, "video/tutorial/1.mp4", 600.0)] {
        let m = k.media(rel)?;
        let step = k.ed.project().media(m).map_or(1.0, |m| m.info.duration.secs());
        let mut t = 0.0;
        while t < len {
            k.put(row, rel, Source::Media(m), t, (t + step).min(len), |c| {
                c.transform.scale = vec2(0.3, 0.3).into();
                c.transform.position = vec2(x, -330.0).into();
            })?;
            t += step;
        }
    }
    let fox = k.media("modelos/zorro.glb")?;
    let mut s = Scene3D::new("Zorro");
    s.duration = secs(len);
    let mut aim = Node::new("Objetivo", NodeKind::Empty);
    aim.position = vec3(0.0, 0.5, 0.0).into();
    let aim = s.add(aim);
    if let Some(c) = s.camera.and_then(|c| s.node_mut(c)) {
        c.position = vec3(2.2, 1.2, 3.4).into();
        c.kind = NodeKind::Camera(Camera { look_at: Some(aim), ..Default::default() });
    }
    let walk = ModelAnimation { index: 1, speed: 1.0, offset: Time::ZERO, looped: true };
    let walk = ModelNode { media: fox, animation: Some(walk), materials: Default::default() };
    s.add(Node::new("Zorro", NodeKind::Model(walk)).scaled(Vec3::splat(0.012)));
    let floor = NodeKind::ShadowCatcher { opacity: 0.6.into() };
    s.add(Node::new("Suelo invisible", floor).scaled(Vec3::splat(8.0)));
    let id = s.id;
    k.ed.edit("Nueva escena", |p| p.scenes.push(s));
    k.put(3, "Zorro", Source::Scene(id), 0.0, len, |_| {})?;
    k.text(4, caption("Tres videos, color, un texto y 3D a la vez"), 0.0, len, |c| {
        c.transform.position = vec2(0.0, 430.0).into()
    })?;
    k.sound(0, "../videos/viaje.mp4", Time::ZERO, Some(secs(len)), |_| {})?;
    Ok(k.ed)
}
