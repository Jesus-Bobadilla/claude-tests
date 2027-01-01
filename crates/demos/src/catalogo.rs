//! Grids where every transition, filter, blend mode, text animation and mask is seen working, with its name. They go over
//! the lists of the program, so something new appears alone.
use crate::kit::*;
use anyhow::{Context, Result};
use ve_app::{
    i18n::t,
    workspaces::scene3d::looks::{Ambient, Look, write_picture},
};
use ve_core::{
    glam::{Vec2, Vec3, vec2, vec3},
    ops::PlaceMode,
    *,
};

/// A small picture of a grid: its name and its tracks, from the bottom.
struct Tile {
    name: String,
    rows: Vec<Vec<Clip>>,
}

fn clip(name: &str, source: Source, from: f64, to: f64, f: impl FnOnce(&mut Clip)) -> Clip {
    let fps = FrameRate::FPS_30;
    let (a, b) = (secs(from).snap_to_frame(fps), secs(to).snap_to_frame(fps));
    let mut c = Clip::new(name, source, a, b - a);
    c.transform.fit = FitMode::Fill;
    f(&mut c);
    c
}
fn sequence(k: &mut Kit, name: &str, size: (u32, u32), rows: Vec<Vec<Clip>>) -> Result<SequenceId> {
    let mut s = Sequence::new(
        name,
        SequenceSettings { width: size.0, height: size.1, ..SequenceSettings::default() },
    );
    while s.video.len() < rows.len() {
        s.add_track(TrackKind::Video);
    }
    for (i, clips) in rows.into_iter().enumerate() {
        let track = s.video[i].id;
        for c in clips {
            s.place(track, c, PlaceMode::Overwrite).with_context(|| name.to_string())?;
        }
    }
    let id = s.id;
    k.ed.edit("Nueva secuencia", |p| p.sequences.push(s));
    Ok(id)
}

/// Puts the tiles in rows of `columns`, each one a compound clip, all of them inside another one.
fn grid(k: &mut Kit, title: &str, tiles: Vec<Tile>, columns: usize, at: (usize, f64, f64)) -> Result<()> {
    let (row, from, to) = at;
    let d = (k.bar(to) - k.bar(from)).secs();
    let lines = tiles.len().div_ceil(columns);
    let (dx, dy) = (1800.0 / columns as f32, 920.0 / lines as f32);
    let w = (dx - 28.0).min((dy - 62.0) * 16.0 / 9.0);
    let h = w * 9.0 / 16.0;
    let total = tiles.len();
    let mut rows = vec![vec![clip(
        "Fondo",
        Source::Gradient { from: [0.07, 0.08, 0.13, 1.0], to: [0.19, 0.12, 0.2, 1.0], angle: 35.0 },
        0.0,
        d,
        |_| {},
    )]];
    let (mut pictures, mut names) = (vec![], vec![]);
    for (i, tile) in tiles.into_iter().enumerate() {
        let (c, l) = (i % columns, i / columns);
        // The last line may have less: it goes in the middle.
        let here = if l + 1 == lines { total - l * columns } else { columns };
        let x = (c as f32 - (here as f32 - 1.0) / 2.0) * dx;
        let y = (l as f32 - (lines as f32 - 1.0) / 2.0) * dy + 22.0;
        let id = sequence(k, &tile.name, (640, 360), tile.rows)?;
        let wait = 0.03 * i as f64;
        pictures.push(vec![clip(&tile.name, Source::Sequence(id), 0.0, d, |c| {
            c.transform.fit = FitMode::Fit;
            c.transform.position = vec2(x, y - 14.0).into();
            let full = Vec2::splat(w / 1920.0);
            c.transform.scale = keys(Interp::EaseOut, &[(wait, full * 0.6), (wait + 0.35, full), (d, full)]);
            c.transform.opacity = keys(Interp::EaseOut, &[(wait, 0.0), (wait + 0.25, 1.0)]);
            c.effects.push(fx("round_corners", &[("radius", 0.05)]));
        })]);
        let label = TextSource {
            text: tile.name.clone(),
            size: 27.0,
            weight: 600,
            animation: TextAnimation::Fade,
            animation_time: secs(0.3),
            ..Default::default()
        };
        names.push(vec![clip(&tile.name, Source::Text(label), 0.1 + wait, d, |c| {
            c.transform.fit = FitMode::Original;
            c.transform.position = vec2(x, y + h / 2.0 + 10.0).into();
        })]);
    }
    rows.extend(pictures);
    rows.extend(names);
    let head = TextSource {
        text: title.into(),
        size: 44.0,
        weight: 800,
        color: [1.0, 0.72, 0.6, 1.0],
        animation: TextAnimation::SlideUp,
        animation_time: secs(0.4),
        ..Default::default()
    };
    rows.push(vec![clip(title, Source::Text(head), 0.05, d, |c| {
        c.transform.fit = FitMode::Original;
        c.transform.position = vec2(0.0, -492.0).into();
    })]);
    let id = sequence(k, title, (1920, 1080), rows)?;
    k.marker(from, title);
    k.put(row, title, Source::Sequence(id), from, to, |c| enter(c, TransitionKind::PushUp, 0.45))?;
    Ok(())
}

fn photo(k: &mut Kit, name: &str) -> Result<Source> {
    Ok(Source::Media(k.media(&format!("fotos/{name}.jpg"))?))
}

/// The same two photos, one after the other, with every transition.
pub fn transitions(k: &mut Kit, row: usize, from: f64, to: f64) -> Result<()> {
    let d = (k.bar(to) - k.bar(from)).secs();
    let (a, b) = (photo(k, "campo")?, photo(k, "montana")?);
    let tiles = TransitionKind::ALL
        .iter()
        .map(|kind| {
            let step = d / 4.0;
            let clips = (0..4)
                .map(|i| {
                    let s = if i % 2 == 0 { a.clone() } else { b.clone() };
                    clip(if i % 2 == 0 { "A" } else { "B" }, s, step * i as f64, step * (i + 1) as f64, |c| {
                        if i > 0 {
                            enter(c, *kind, 1.3);
                        }
                    })
                })
                .collect();
            Tile { name: t(&format!("transition.{kind:?}")).into(), rows: vec![clips] }
        })
        .collect();
    grid(k, "Todas las transiciones", tiles, 5, (row, from, to))
}

/// Settings that make a filter easy to recognise.
fn strong(k: &Kit, id: &str) -> Effect {
    match id {
        "basic" => {
            fx(id, &[("exposure", 0.3), ("contrast", 0.3), ("saturation", 1.5), ("temperature", 0.35)])
        }
        "curves" => {
            let mut e = fx(id, &[]);
            e.set("master", ParamValue::Curve(vec![[0.0, 0.0], [0.25, 0.1], [0.75, 0.9], [1.0, 1.0]]));
            e.set("blue", ParamValue::Curve(vec![[0.0, 0.25], [1.0, 0.75]]));
            e
        }
        "wheels" => {
            let mut e = fx(id, &[]);
            e.set("shadows", ParamValue::Color([-0.08, 0.02, 0.16, 0.0].into()));
            e.set("highlights", ParamValue::Color([0.16, 0.04, -0.1, 0.0].into()));
            e
        }
        "hsl" => fx(id, &[("green_h", 0.9), ("yellow_h", 0.9), ("green_s", 0.5), ("red_h", 0.6)]),
        "lut" => {
            let mut e = fx(id, &[("intensity", 1.0)]);
            e.set("file", ParamValue::File(Some(k.media_dir.join("luts/atardecer.cube"))));
            e
        }
        "blur" => fx(id, &[("radius", 14.0)]),
        "sharpen" => fx(id, &[("amount", 3.0), ("radius", 2.5)]),
        "vignette" => fx(id, &[("amount", 0.95), ("size", 0.6)]),
        "grain" => fx(id, &[("amount", 0.7), ("size", 2.0)]),
        "glow" => fx(id, &[("threshold", 0.45), ("intensity", 1.6), ("radius", 26.0)]),
        "pixelate" => fx(id, &[("size", 20.0)]),
        "chromatic" => fx(id, &[("amount", 26.0)]),
        "round_corners" => fx(id, &[("radius", 0.2), ("border", 10.0)]),
        "drop_shadow" => fx(id, &[("distance", 24.0), ("blur", 26.0), ("angle", 60.0)]),
        _ => fx(id, &[]),
    }
}

/// Every effect of the picture, over the same photo: first as it was, then with it.
pub fn filters(k: &mut Kit, row: usize, from: f64, to: f64) -> Result<()> {
    let d = (k.bar(to) - k.bar(from)).secs();
    let (flowers, lake) = (photo(k, "margaritas")?, photo(k, "montana")?);
    let green = Source::Media(k.media("video/zorro_verde.mp4")?);
    let mut tiles = vec![Tile {
        name: "Original".into(),
        rows: vec![vec![clip("Foto", flowers.clone(), 0.0, d, |_| {})]],
    }];
    for (i, def) in effects::video_effects().enumerate() {
        let e = strong(k, def.id);
        let when = 0.9 + 0.07 * i as f64;
        let (under, over) = match def.id {
            "chroma_key" => (Some(lake.clone()), green.clone()),
            "round_corners" | "drop_shadow" => {
                (Some(Source::Solid([0.86, 0.83, 0.78, 1.0])), flowers.clone())
            }
            _ => (None, flowers.clone()),
        };
        let small = |c: &mut Clip| {
            if matches!(def.id, "round_corners" | "drop_shadow") {
                c.transform.scale = vec2(0.72, 0.72).into();
            }
        };
        let mut rows = vec![];
        if let Some(u) = under {
            rows.push(vec![clip("Debajo", u, 0.0, d, |_| {})]);
        }
        let first = clip("Antes", over.clone(), 0.0, when, small);
        let then = clip("Después", over, when, d, |c| {
            small(c);
            c.source_in = if def.id == "chroma_key" { secs(when) } else { Time::ZERO };
            enter(c, TransitionKind::WipeRight, 0.6);
            c.effects.push(e);
        });
        rows.push(vec![first, then]);
        tiles.push(Tile { name: t(&format!("fx.{}", def.id)).into(), rows });
    }
    grid(k, "Todos los efectos de imagen", tiles, 5, (row, from, to))
}

/// A colour gradient that appears over a photo with every blend mode.
pub fn blends(k: &mut Kit, row: usize, from: f64, to: f64) -> Result<()> {
    let d = (k.bar(to) - k.bar(from)).secs();
    let base = photo(k, "molinos")?;
    let over = Source::Gradient { from: [1.0, 0.35, 0.2, 1.0], to: [0.15, 0.3, 0.95, 1.0], angle: 0.0 };
    let tiles = BlendMode::ALL
        .iter()
        .map(|b| Tile {
            name: t(&format!("blend.{b:?}")).into(),
            rows: vec![
                vec![clip("Foto", base.clone(), 0.0, d, |_| {})],
                vec![clip("Colores", over.clone(), 0.0, d, |c| {
                    c.blend = *b;
                    let most = if *b == BlendMode::Normal { 0.6 } else { 1.0 };
                    c.transform.opacity = keys(Interp::Smooth, &[(0.8, 0.0), (1.8, most)]);
                })],
            ],
        })
        .collect();
    grid(k, "Todos los modos de mezcla: colores sobre una foto", tiles, 4, (row, from, to))
}

/// Every way a text can come in, and the three shapes of the masks.
pub fn texts_and_masks(k: &mut Kit, row: usize, from: f64, to: f64) -> Result<()> {
    let d = (k.bar(to) - k.bar(from)).secs();
    let mut tiles = vec![];
    for (i, a) in TextAnimation::ALL.iter().filter(|a| **a != TextAnimation::None).enumerate() {
        let hue = i as f32 * 0.14;
        let back = Source::Gradient {
            from: [0.16 + hue * 0.5, 0.13, 0.34 - hue * 0.2, 1.0],
            to: [0.5, 0.2 + hue * 0.2, 0.25, 1.0],
            angle: 30.0,
        };
        let src = TextSource {
            text: "Un día de sol".into(),
            size: 74.0,
            weight: 800,
            animation: *a,
            animation_time: secs(0.9),
            animate_out: true,
            ..Default::default()
        };
        let step = d / 3.0;
        let texts = (0..3)
            .map(|n| {
                let at = step * n as f64;
                clip("Texto", Source::Text(src.clone()), at + 0.15, at + step, |c| {
                    c.transform.fit = FitMode::Original
                })
            })
            .collect();
        tiles.push(Tile {
            name: format!("Texto: {}", t(&format!("anim.{a:?}"))),
            rows: vec![vec![clip("Fondo", back, 0.0, d, |_| {})], texts],
        });
    }
    let star = (0..10)
        .map(|i| {
            let (r, a) = (if i % 2 == 0 { 0.46 } else { 0.19 }, i as f32 * std::f32::consts::PI / 5.0);
            vec2(0.5 + r * a.sin() * 9.0 / 16.0, 0.52 - r * a.cos())
        })
        .collect();
    let base = Mask {
        shape: MaskShape::Rect,
        center: vec2(0.5, 0.5).into(),
        size: vec2(0.6, 0.66).into(),
        rotation: 0.0.into(),
        feather: 0.0.into(),
        invert: false,
    };
    let turn = keys(Interp::Linear, &[(0.0, 0.0f32), (d, 70.0)]);
    let round = vec2(0.42, 0.75);
    for (name, m) in [
        (
            "Máscara: rectángulo",
            Mask { rotation: turn.clone(), size: vec2(0.45, 0.6).into(), ..base.clone() },
        ),
        ("Máscara: elipse", Mask { shape: MaskShape::Ellipse, size: round.into(), ..base.clone() }),
        ("Máscara: forma libre", Mask { shape: MaskShape::Polygon(star), rotation: turn, ..base.clone() }),
        (
            "Máscara: borde suave",
            Mask { shape: MaskShape::Ellipse, size: round.into(), feather: 0.25.into(), ..base.clone() },
        ),
        (
            "Máscara: al revés",
            Mask {
                shape: MaskShape::Ellipse,
                size: keys(Interp::Smooth, &[(0.5, round * 0.3), (d - 0.5, round * 1.1)]),
                invert: true,
                ..base
            },
        ),
    ] {
        let (a, b) = (photo(k, "vespa")?, Source::Solid([0.12, 0.2, 0.3, 1.0]));
        tiles.push(Tile {
            name: name.into(),
            rows: vec![
                vec![clip("Debajo", b, 0.0, d, |_| {})],
                vec![clip("Foto", a, 0.0, d, |c| c.masks.push(m))],
            ],
        });
    }
    grid(k, "Todas las animaciones de texto y las máscaras", tiles, 4, (row, from, to))
}

/// The ready-made materials on turning balls, under each of the skies.
pub fn materials(k: &mut Kit, row: usize, from: f64, to: f64) -> Result<()> {
    let pictures = k.media_dir.join("texturas");
    for l in Look::ALL {
        if let Some(name) = l.picture() {
            write_picture(&pictures, name)?;
        }
    }
    k.marker(from, "Materiales y cielos");
    const FOV: f32 = 34.0;
    const FAR: f32 = 9.0;
    // Pixels of the picture for one metre at the balls.
    let scale = 540.0 / ((FOV / 2.0).to_radians().tan() * FAR);
    let place = |i: usize| ((i % 6) as f32 * 1.42 - 3.55, 1.05 - (i / 6) as f32 * 2.1);
    let step = (to - from) / Ambient::ALL.len() as f64;
    for (n, sky) in Ambient::ALL.into_iter().enumerate() {
        let (a, b) = (from + step * n as f64, from + step * (n + 1) as f64);
        let d = (k.bar(b) - k.bar(a)).secs();
        let mut s = Scene3D::new(format!("Materiales: {}", sky.name()));
        s.duration = secs(d);
        if let Some(c) = s.camera.and_then(|c| s.node_mut(c)) {
            c.position = vec3(0.0, 0.0, FAR).into();
            c.rotation = Vec3::ZERO.into();
            c.kind = NodeKind::Camera(Camera { fov: FOV.into(), ..Default::default() });
        }
        let panorama = sky.file().map(|f| write_picture(&pictures, f)).transpose()?;
        sky.apply(&mut s, panorama);
        s.environment.visible = sky != Ambient::Studio;
        s.environment.background = Some([0.2, 0.21, 0.25]);
        for (i, l) in Look::ALL.into_iter().enumerate() {
            let picture = l.picture().map(|p| k.media(&format!("texturas/{p}"))).transpose()?;
            let (x, y) = place(i);
            let mut ball =
                Node::new(l.name(), NodeKind::Shape { shape: Shape::Sphere, material: l.material(picture) })
                    .at(vec3(x, y, 0.0))
                    .scaled(Vec3::splat(1.16));
            let start = n as f32 * 90.0;
            ball.rotation =
                keys(Interp::Linear, &[(0.0, vec3(12.0, start, 0.0)), (d, vec3(12.0, start + 90.0, 0.0))]);
            s.add(ball);
        }
        let (id, name) = (s.id, s.name.clone());
        k.ed.edit("Nueva escena", |p| p.scenes.push(s));
        k.put(row, &name, Source::Scene(id), a, b, |c| enter(c, TransitionKind::Dissolve, 0.4))?;
        k.text(
            row + 6,
            caption(&format!("12 materiales listos, con el ambiente «{}»", sky.name())),
            a + 0.03,
            b,
            |c| c.transform.position = vec2(0.0, 470.0).into(),
        )?;
    }
    for (i, l) in Look::ALL.into_iter().enumerate() {
        let (x, y) = place(i);
        let t = TextSource {
            text: l.name().into(),
            size: 34.0,
            weight: 700,
            shadow_color: [0.0, 0.0, 0.0, 0.8],
            shadow_blur: 10.0,
            animation: TextAnimation::Fade,
            animation_time: secs(0.3),
            ..Default::default()
        };
        k.text(row + 8 + i, t, from + 0.08, to, |c| {
            c.transform.position = vec2(x * scale, -(y - 0.82) * scale).into();
            leave(c, TransitionKind::Dissolve, 0.3);
        })?;
    }
    Ok(())
}
