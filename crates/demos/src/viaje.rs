//! Demo 1: a travel film. Cuts to music, photos, colour, masks, collage, speed changes, titles and the mixer.
use crate::{catalogo, kit::*};
use anyhow::Result;
use std::path::Path;
use ve_core::{glam::vec2, *};

const CAP_Y: f32 = 410.0;

pub fn build(media: &Path) -> Result<Editor> {
    let mut k = Kit::new("Un viaje", media, SequenceSettings::default(), 84.0);
    let cap = |k: &mut Kit, t: &str, a: f64, b: f64| {
        k.text(6, caption(t), a, b, |c| c.transform.position = vec2(0.0, CAP_Y).into())
    };

    // Opening
    k.marker(0.0, "Apertura");
    k.photo(0, "fotos/campo.jpg", 0.0, 2.0, |c| {
        ken_burns(c, (1.0, vec2(0.0, 0.0)), (1.16, vec2(-60.0, 30.0)));
        enter(c, TransitionKind::FadeBlack, 0.8);
        c.effects.push(fx(
            "basic",
            &[
                ("exposure", -0.35),
                ("highlights", -0.35),
                ("contrast", 0.12),
                ("temperature", 0.12),
                ("vibrance", 0.25),
            ],
        ));
        c.effects.push(fx("glow", &[("threshold", 0.75), ("intensity", 0.45), ("radius", 70.0)]));
    })?;
    let title = TextSource {
        text: "UN VIAJE".into(),
        weight: 900,
        size: 210.0,
        letter_spacing: 14.0,
        shadow_color: [0.0, 0.0, 0.0, 0.55],
        shadow_offset: vec2(0.0, 8.0),
        shadow_blur: 30.0,
        animation: TextAnimation::LetterRise,
        animation_time: secs(1.2),
        animate_out: false,
        ..Default::default()
    };
    k.text(4, title, 0.35, 1.85, |c| {
        c.transform.position = vec2(0.0, -40.0).into();
        leave(c, TransitionKind::Blur, 0.5)
    })?;
    let sub = TextSource {
        text: "fotos, video, música y color en una sola línea de tiempo".into(),
        weight: 500,
        size: 46.0,
        shadow_color: [0.0, 0.0, 0.0, 0.6],
        shadow_blur: 14.0,
        animation: TextAnimation::WordByWord,
        animation_time: secs(1.4),
        ..Default::default()
    };
    k.text(5, sub, 0.75, 1.85, |c| {
        c.transform.position = vec2(0.0, 100.0).into();
        leave(c, TransitionKind::Dissolve, 0.4)
    })?;

    // Photos that move
    k.marker(2.0, "Fotos con movimiento");
    k.photo(0, "fotos/lago.jpg", 2.0, 4.0, |c| {
        ken_burns(c, (1.25, vec2(170.0, 30.0)), (1.08, vec2(-60.0, -10.0)));
        enter(c, TransitionKind::Dissolve, 1.0);
        c.effects.push(fx("basic", &[("contrast", 0.1), ("vibrance", 0.3), ("highlights", -0.2)]));
    })?;
    cap(&mut k, "Fotos con movimiento: posición y escala animadas", 2.3, 3.8)?;
    k.photo(0, "fotos/bosque.jpg", 4.0, 5.0, |c| {
        ken_burns(c, (1.02, vec2(0.0, 0.0)), (1.14, vec2(20.0, 20.0)));
        enter(c, TransitionKind::WipeLeft, 0.7);
        c.effects.push(fx("glow", &[("threshold", 0.6), ("intensity", 0.8), ("radius", 90.0)]));
    })?;
    k.photo(0, "fotos/helecho.jpg", 5.0, 6.0, |c| {
        ken_burns(c, (1.2, vec2(60.0, 0.0)), (1.05, vec2(0.0, 0.0)));
        enter(c, TransitionKind::Circle, 0.7);
        c.effects.push(fx("basic", &[("exposure", 0.35), ("saturation", 1.2), ("shadows", 0.2)]));
    })?;
    k.photo(0, "fotos/mariquita.jpg", 6.0, 7.0, |c| {
        ken_burns(c, (1.05, vec2(0.0, 0.0)), (1.3, vec2(-110.0, -120.0)));
        enter(c, TransitionKind::Dissolve, 0.4);
        let mut b = Effect::new("blur").unwrap_or_else(|| fx("blur", &[]));
        b.set("radius", ParamValue::Float(keys(Interp::EaseOut, &[(0.0, 70.0), (1.3, 0.0)])));
        c.effects.push(b);
    })?;
    cap(&mut k, "Transiciones y enfoque animado", 4.3, 6.8)?;
    for (i, p) in ["margaritas", "cafe", "vespa", "libro"].iter().enumerate() {
        let a = 7.0 + i as f64 * 0.25;
        k.photo(0, &format!("fotos/{p}.jpg"), a, a + 0.25, |c| {
            ken_burns(c, (1.25, vec2(0.0, 0.0)), (1.1, vec2(0.0, 0.0)));
            c.transform.rotation =
                keys(Interp::EaseOut, &[(0.0, if i % 2 == 0 { -2.0 } else { 2.0 }), (0.6, 0.0)]);
            c.effects.push(fx("basic", &[("contrast", 0.15), ("vibrance", 0.3)]));
        })?;
    }

    // Colour: before and after with an animated mask
    k.marker(8.0, "Color");
    let (a, d) = (k.bar(8.0), k.bar(10.0) - k.bar(8.0));
    let _ = a;
    let move_ = |c: &mut Clip| ken_burns(c, (1.06, vec2(0.0, 0.0)), (1.14, vec2(-30.0, 0.0)));
    k.photo(0, "fotos/molinos.jpg", 8.0, 10.0, |c| {
        move_(c);
        c.effects.push(fx(
            "basic",
            &[
                ("exposure", -0.15),
                ("contrast", 0.25),
                ("saturation", 1.25),
                ("temperature", 0.16),
                ("shadows", 0.25),
                ("highlights", -0.6),
            ],
        ));
        let mut curves = fx("curves", &[]);
        curves.set("master", ParamValue::Curve(vec![[0.0, 0.03], [0.25, 0.2], [0.75, 0.82], [1.0, 0.98]]));
        curves.set("blue", ParamValue::Curve(vec![[0.0, 0.08], [0.5, 0.48], [1.0, 0.93]]));
        c.effects.push(curves);
        let mut w = fx("wheels", &[]);
        w.set("shadows", ParamValue::Color([-0.03, 0.01, 0.07, 0.0].into()));
        w.set("highlights", ParamValue::Color([0.05, 0.02, -0.03, 0.0].into()));
        c.effects.push(w);
    })?;
    let secs_ = d.secs();
    let edge = [(0.0, 1.0f32), (0.9, 1.0), (secs_ * 0.55, 0.25), (secs_ * 0.8, 0.6), (secs_, 0.0)];
    k.photo(1, "fotos/molinos.jpg", 8.0, 10.0, |c| {
        move_(c);
        // The left part of the frame shows the original photo; its border moves.
        let m = Mask {
            shape: MaskShape::Rect,
            center: keys(Interp::Smooth, &edge.map(|(t, x)| (t, vec2(x / 2.0, 0.5)))),
            size: keys(Interp::Smooth, &edge.map(|(t, x)| (t, vec2(x, 2.0)))),
            rotation: 0.0.into(),
            feather: 0.0.into(),
            invert: false,
        };
        c.masks.push(m);
    })?;
    cap(&mut k, "Corrección de color: original a la izquierda, resultado a la derecha", 8.15, 9.9)?;

    // Four looks of one picture
    let names = ["LUT", "Duotono", "Blanco y negro", "Tono por color"];
    for i in 0..4 {
        k.photo(i, "fotos/puente.jpg", 10.0, 12.0, |c| {
            ken_burns(c, (1.05, vec2(0.0, 0.0)), (1.15, vec2(0.0, 20.0)));
            enter(c, TransitionKind::SlideLeft, 0.35 + i as f64 * 0.2);
            c.masks.push(Mask {
                shape: MaskShape::Rect,
                center: vec2(0.125 + 0.25 * i as f32, 0.5).into(),
                size: vec2(0.2475, 2.0).into(),
                rotation: 0.0.into(),
                feather: 0.0.into(),
                invert: false,
            });
            c.effects.push(match i {
                0 => {
                    let mut e = fx("lut", &[("intensity", 1.0)]);
                    e.set("file", ParamValue::File(Some(media.join("luts/atardecer.cube"))));
                    e
                }
                1 => {
                    let mut e = fx("duotone", &[("amount", 1.0)]);
                    e.set("dark", ParamValue::Color([0.10, 0.04, 0.32, 1.0].into()));
                    e.set("light", ParamValue::Color([1.0, 0.72, 0.55, 1.0].into()));
                    e
                }
                2 => fx("black_white", &[("amount", 1.0)]),
                _ => fx(
                    "hsl",
                    &[
                        ("yellow_h", -0.9),
                        ("green_h", -0.9),
                        ("yellow_s", 0.5),
                        ("green_s", 0.4),
                        ("blue_s", 0.5),
                        ("cyan_s", 0.4),
                    ],
                ),
            });
            if i == 2 {
                c.effects.push(fx("basic", &[("contrast", 0.35)]));
            }
        })?;
        let t = TextSource { size: 34.0, ..caption(names[i]) };
        k.text(4 + i, t, 10.35 + 0.08 * i as f64, 11.9, |c| {
            c.transform.position = vec2(-720.0 + 480.0 * i as f32, 440.0).into()
        })?;
    }

    // Collage, built apart as a compound clip
    k.marker(12.0, "Collage");
    k.photo(0, "fotos/mar.jpg", 12.0, 16.0, |c| {
        ken_burns(c, (1.15, vec2(0.0, 0.0)), (1.3, vec2(0.0, 30.0)));
        enter(c, TransitionKind::Dissolve, 0.6);
        c.effects.push(fx("blur", &[("radius", 45.0)]));
        c.effects.push(fx("basic", &[("exposure", -0.6)]));
    })?;
    let mut parts = vec![];
    for (i, (p, x, y, r)) in [
        ("barco", -560.0, -265.0, -4.0),
        ("faro", 10.0, -285.0, 2.5),
        ("playa", 560.0, -250.0, 4.0),
        ("piedras", -300.0, 125.0, 3.0),
        ("fuji", 320.0, 140.0, -3.0),
    ]
    .into_iter()
    .enumerate()
    {
        let start = 12.0 + 0.5 * i as f64;
        parts.push(k.photo(1 + i, &format!("fotos/{p}.jpg"), start, 16.0, |c| {
            let from = vec2(x * 2.2, if y < 0.0 { -1100.0 } else { 1100.0 });
            let d = c.duration.secs();
            c.transform.fit = FitMode::Fit;
            c.transform.position =
                keys(Interp::EaseOut, &[(0.0, from), (0.75, vec2(x, y)), (d, vec2(x * 0.96, y * 0.96))]);
            c.transform.rotation = keys(Interp::EaseOut, &[(0.0, r * 5.0), (0.75, r), (d, r * 0.5)]);
            c.transform.scale = vec2(0.42, 0.42).into();
            let mut b = fx("round_corners", &[("radius", 0.05), ("border", 26.0)]);
            b.set("color", ParamValue::Color([0.97, 0.96, 0.93, 1.0].into()));
            c.effects.push(b);
            c.effects.push(fx("drop_shadow", &[("distance", 22.0), ("blur", 46.0)]));
        })?);
    }
    k.ed.edit("Crear clip compuesto", |p| p.make_compound(&parts, "Collage"));
    cap(&mut k, "Varias fotos en capas, agrupadas en un clip compuesto", 12.4, 15.8)?;

    // Real footage: ramp, backwards, freeze
    k.marker(16.0, "Velocidad");
    let rabbit = k.media("video/conejo.mp4")?;
    let bars = |k: &Kit, n: f64| (k.bar(16.0 + n) - k.bar(16.0)).secs();
    let ramp = bars(&k, 1.5);
    let len = k.ed.project().media(rabbit).map_or(Time::ZERO, |m| m.info.duration);
    k.put(0, "Conejo: rampa", Source::Media(rabbit), 16.0, 17.5, |c| {
        enter(c, TransitionKind::Zoom, 0.5);
        c.transform.fit = FitMode::Fill;
        c.speed = keys(Interp::Smooth, &[(0.0, 2.2), (ramp * 0.35, 2.2), (ramp * 0.55, 0.3), (ramp, 0.3)]);
    })?;
    let at = k.ed.project().seq().video[0].clips.last().map_or(Time::ZERO, |c| c.source_time(c.end()));
    k.put(0, "Conejo: reversa", Source::Media(rabbit), 17.5, 18.1, |c| {
        c.transform.fit = FitMode::Fill;
        c.source_in = at;
        c.speed = (-1.6).into();
        c.effects.push(fx("chromatic", &[("amount", 8.0)]));
    })?;
    let at2 = k.ed.project().seq().video[0]
        .clips
        .last()
        .map_or(Time::ZERO, |c| c.source_time(c.end()).max(Time::ZERO));
    k.put(0, "Conejo: congelado", Source::Media(rabbit), 18.1, 19.0, |c| {
        c.transform.fit = FitMode::Fill;
        c.source_in = at2.min(len);
        c.speed = 0.0.into();
        ken_burns(c, (1.0, vec2(0.0, 0.0)), (1.18, vec2(60.0, 0.0)));
        c.effects.push(fx("black_white", &[("amount", 1.0)]));
        c.effects.push(fx("basic", &[("contrast", 0.2)]));
    })?;
    k.text(6, caption("Rampa de velocidad"), 16.3, 17.4, |c| c.transform.position = vec2(0.0, CAP_Y).into())?;
    k.text(6, caption("Reversa"), 17.5, 18.05, |c| c.transform.position = vec2(0.0, CAP_Y).into())?;
    k.text(6, caption("Cuadro congelado"), 18.15, 18.95, |c| c.transform.position = vec2(0.0, CAP_Y).into())?;

    // Night
    k.marker(19.0, "Noche");
    k.photo(0, "fotos/puente_noche.jpg", 19.0, 20.0, |c| {
        ken_burns(c, (1.3, vec2(-150.0, -40.0)), (1.1, vec2(0.0, 0.0)));
        enter(c, TransitionKind::PushLeft, 0.5);
        c.effects.push(fx("glow", &[("threshold", 0.45), ("intensity", 1.1), ("radius", 60.0)]));
    })?;
    k.photo(0, "fotos/estrellas.jpg", 20.0, 21.75, |c| {
        let d = c.duration.secs();
        c.transform.scale = vec2(1.35, 1.35).into();
        c.transform.rotation = keys(Interp::Linear, &[(0.0, -4.0), (d, 5.0)]);
        enter(c, TransitionKind::Dissolve, 0.8);
        c.effects.push(fx("basic", &[("exposure", 0.5), ("vibrance", 0.4)]));
    })?;
    // Blend modes: the trails are added once more, turned.
    k.photo(1, "fotos/estrellas.jpg", 20.5, 21.75, |c| {
        let d = c.duration.secs();
        c.blend = BlendMode::Screen;
        c.transform.scale = vec2(1.5, 1.5).into();
        c.transform.rotation = keys(Interp::Linear, &[(0.0, 8.0), (d, 26.0)]);
        c.transform.opacity = keys(Interp::Smooth, &[(0.0, 0.0), (1.2, 0.75)]);
    })?;
    cap(&mut k, "Modos de fusión: la misma foto sumada y girando", 20.4, 21.65)?;

    // Everything there is, side by side
    catalogo::transitions(&mut k, 7, 21.75, 24.75)?;
    catalogo::filters(&mut k, 7, 24.75, 27.75)?;
    catalogo::blends(&mut k, 7, 27.75, 30.75)?;
    catalogo::texts_and_masks(&mut k, 7, 30.75, 33.75)?;

    // Ending
    k.marker(33.75, "Cierre");
    k.photo(0, "fotos/arbol.jpg", 33.75, 37.6, |c| {
        ken_burns(c, (1.0, vec2(0.0, 0.0)), (1.2, vec2(-120.0, 20.0)));
        enter(c, TransitionKind::Dissolve, 1.0);
        leave(c, TransitionKind::FadeBlack, 1.6);
    })?;
    let end = TextSource {
        text: "Hecho con Montaje".into(),
        weight: 800,
        size: 120.0,
        shadow_color: [0.0, 0.0, 0.0, 0.5],
        shadow_blur: 24.0,
        animation: TextAnimation::Pop,
        animation_time: secs(0.7),
        ..Default::default()
    };
    k.text(4, end, 34.1, 37.5, |c| {
        c.transform.position = vec2(-340.0, -170.0).into();
        leave(c, TransitionKind::Dissolve, 0.8)
    })?;
    let credits = TextSource {
        text: "Fotos (CC BY-SA): sigisagi, Gregor, Jacob, William Beckwith, Aabhas Lall, marxpresso,\nRahul Pandit, kcpru, amaral, Hajime Mizuno · Ryan Stone (CC0)\nVideo: Big Buck Bunny © Blender Foundation (CC BY 3.0) · Música: original".into(),
        weight: 500, size: 27.0, line_height: 1.5, align: TextAlign::Left, box_color: [0.05, 0.04, 0.06, 0.55], box_padding: 22.0, box_radius: 14.0, shadow_color: [0.0, 0.0, 0.0, 0.7], shadow_blur: 8.0, animation: TextAnimation::Fade, animation_time: secs(0.8), ..Default::default()
    };
    k.text(5, credits, 34.6, 37.5, |c| {
        c.transform.position = vec2(-300.0, 20.0).into();
        leave(c, TransitionKind::Dissolve, 0.8)
    })?;

    // One look for the whole film
    k.put(8, "Ajuste: acabado", Source::Adjustment, 0.0, 37.6, |c| {
        c.effects.push(fx("vignette", &[("amount", 0.32), ("size", 0.85), ("softness", 0.7)]));
        c.effects.push(fx("grain", &[("amount", 0.07), ("size", 1.4)]));
    })?;

    // Sound
    // The music is shorter than the film: its loudest part is heard twice, joined on the beat.
    let (join, back) = (k.bar(20.0), k.bar(8.0));
    k.sound(0, "audio/musica_viaje.m4a", Time::ZERO, Some(join), |c| c.audio.fade_in = secs(0.4))?;
    k.sound(0, "audio/musica_viaje.m4a", join, Some(k.bar(37.6) - join), |c| {
        c.source_in = back;
        enter(c, TransitionKind::Dissolve, 0.12);
        c.audio.fade_out = secs(2.5);
    })?;
    let (sea, sea_end) = (k.bar(11.8), k.bar(16.2));
    k.sound(1, "audio/olas.m4a", sea, Some(sea_end - sea), |c| {
        c.audio.fade_in = secs(1.5);
        c.audio.fade_out = secs(1.5);
        c.audio.volume_db = (-9.0).into();
    })?;
    for b in [4.0, 5.0, 10.0, 16.0, 19.0, 21.75, 24.75, 27.75, 30.75] {
        let t = k.bar(b) - secs(0.35);
        k.sound(2, "audio/barrido.m4a", t, None, |c| {
            c.audio.volume_db = (-14.0).into();
            c.audio.pan = keys(Interp::Linear, &[(0.0, -0.7), (1.0, 0.7)]);
        })?;
    }
    k.ed.edit("Mezcla", |p| {
        let s = p.seq_mut();
        let rev = s.add_bus("Ambiente");
        for (i, n) in ["Música", "Mar", "Efectos"].iter().enumerate() {
            s.audio[i].name = (*n).into();
        }
        s.audio[0]
            .mix
            .effects
            .push(fx("eq", &[("low_cut", 35.0), ("low_gain", 1.5), ("mid1_gain", -1.5), ("high_gain", 2.5)]));
        s.audio[0].mix.volume_db = 8.0.into();
        s.audio[2].mix.sends.push(ve_core::Send { bus: rev, level_db: (-4.0).into() });
        if let Some(b) = s.bus_mut(rev) {
            b.mix.effects.push(fx("reverb", &[("size", 0.8), ("mix", 1.0)]));
        }
        s.master.effects.push(fx(
            "compressor",
            &[("threshold", -16.0), ("ratio", 2.0), ("attack", 25.0), ("release", 200.0), ("makeup", 1.5)],
        ));
        s.master.effects.push(fx("limiter", &[("ceiling", -1.0)]));
    });
    Ok(k.ed)
}
