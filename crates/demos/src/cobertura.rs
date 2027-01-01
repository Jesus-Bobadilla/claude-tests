//! The three films must show everything the program can do. This looks at the saved projects and says what is missing.
use std::{collections::BTreeSet, path::Path};
use ve_app::workspaces::scene3d::looks::{Ambient, Look};
use ve_core::*;

fn put<T: std::fmt::Debug>(all: &mut BTreeSet<String>, what: &str, x: T) {
    let x = format!("{x:?}");
    let name = x.trim_matches('"').split(['(', ' ', '{']).next().unwrap_or_default();
    all.insert(format!("{what}: {name}"));
}
fn effects_of(all: &mut BTreeSet<String>, list: &[Effect]) {
    for e in list.iter().filter(|e| e.enabled) {
        all.insert(format!("effect: {}", e.kind));
        if e.params.values().any(|v| matches!(v, ParamValue::Track(Some(_)))) {
            put(all, "sound", "Sidechain");
        }
    }
}

/// What a project uses.
fn used(p: &Project) -> BTreeSet<String> {
    let mut all = BTreeSet::new();
    for s in &p.sequences {
        effects_of(&mut all, &s.master.effects);
        for b in &s.buses {
            put(&mut all, "sound", "Bus");
            effects_of(&mut all, &b.mix.effects);
        }
        for t in s.tracks() {
            effects_of(&mut all, &t.mix.effects);
            if t.mix.volume_db.is_animated() {
                put(&mut all, "sound", "Automation");
            }
            for c in &t.clips {
                effects_of(&mut all, &c.effects);
                put(&mut all, "source", &c.source);
                put(&mut all, "blend", c.blend);
                put(&mut all, "fit", c.transform.fit);
                if t.kind == TrackKind::Video {
                    for x in [c.transition_in, c.transition_out].into_iter().flatten() {
                        put(&mut all, "transition", x.kind);
                    }
                }
                c.masks.iter().for_each(|m| put(&mut all, "mask", &m.shape));
                if let Source::Text(t) = &c.source {
                    put(&mut all, "text", t.animation);
                }
                match &c.speed {
                    s if s.is_animated() => put(&mut all, "speed", "Ramp"),
                    s => {
                        let v = s.at(Time::ZERO);
                        let kind = if v == 0.0 {
                            "Freeze"
                        } else if v < 0.0 {
                            "Backwards"
                        } else if v < 1.0 {
                            "Slow"
                        } else {
                            "Fast"
                        };
                        if v != 1.0 {
                            put(&mut all, "speed", kind)
                        }
                    }
                }
            }
        }
    }
    for s in &p.scenes {
        if let Some(a) = Ambient::of(&s.environment) {
            put(&mut all, "sky", a);
        }
        for n in &s.nodes {
            if n.position.is_animated() || n.rotation.is_animated() || n.scale.is_animated() {
                put(&mut all, "3d", "Keys");
            }
            let mut materials = vec![];
            match &n.kind {
                NodeKind::Shape { shape, material } => {
                    put(&mut all, "shape", shape);
                    materials.push(material);
                }
                NodeKind::Light(l) => put(&mut all, "light", l.kind),
                NodeKind::Model(m) => {
                    put(&mut all, "3d", "Model");
                    if m.animation.is_some() {
                        put(&mut all, "3d", "Skeleton");
                    }
                    materials.extend(m.materials.values());
                }
                _ => {}
            }
            for m in materials {
                if let Some(l) = Look::ALL.iter().find(|l| l.name() == m.name) {
                    put(&mut all, "look", l);
                }
                if let Some(t) = &m.base_texture {
                    put(&mut all, "texture", t);
                }
            }
        }
    }
    all
}

#[test]
fn the_films_show_everything() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/proyectos");
    let mut seen = BTreeSet::new();
    for n in ["viaje", "tres_d", "tutorial"] {
        seen.extend(used(&io::load(&dir.join(format!("{n}.montaje"))).unwrap()));
    }
    let mut want = BTreeSet::new();
    effects::registry().iter().for_each(|e| {
        want.insert(format!("effect: {}", e.id));
    });
    TransitionKind::ALL.iter().for_each(|x| put(&mut want, "transition", x));
    BlendMode::ALL.iter().for_each(|x| put(&mut want, "blend", x));
    TextAnimation::ALL.iter().for_each(|x| put(&mut want, "text", x));
    Look::ALL.iter().for_each(|x| put(&mut want, "look", x));
    Ambient::ALL.iter().for_each(|x| put(&mut want, "sky", x));
    for (what, names) in [
        ("source", "Media Text Solid Gradient Scene Sequence Adjustment"),
        ("mask", "Rect Ellipse Polygon"),
        ("fit", "Fit Fill Original"),
        ("speed", "Ramp Freeze Backwards Slow Fast"),
        ("sound", "Bus Automation Sidechain"),
        ("shape", "Cube Sphere Plane Screen Cylinder Cone Torus Text"),
        ("light", "Directional Point Spot"),
        ("texture", "Image Video"),
        ("3d", "Keys Model Skeleton"),
    ] {
        names.split(' ').for_each(|n| put(&mut want, what, n));
    }
    let missing: Vec<_> = want.difference(&seen).collect();
    assert!(missing.is_empty(), "not in any film: {missing:#?}");
}
