//! Demo 3: the program used from start to end, recorded with `demos/grabar/tutorial.py` and edited with itself.
//! Spoken steps, subtitles, zooms, ducked music and the recording playing on a 3D screen.
use crate::kit::*;
use anyhow::{Context, Result};
use std::path::Path;
use ve_core::{
    glam::{Vec2, Vec3, vec2, vec3},
    *,
};

/// A part of the lesson: recording, when the voice starts after it, what is said, and where to look:
/// `(fraction of the part, point of the recording in pixels, zoom)`.
struct Part {
    n: usize,
    len: f64,
    voice: f64,
    lines: &'static [(f64, &'static str)],
    look: &'static [(f64, [f32; 2], f32)],
}

const PARTS: &[Part] = &[
    Part {
        n: 2,
        len: 7.4,
        voice: 0.5,
        lines: &[
            (0.0, "Arrastra tus videos, tus fotos o tu música,"),
            (0.56, "y suéltalos en la línea de tiempo."),
        ],
        look: &[
            (0.0, [960.0, 540.0], FULL),
            (0.12, [960.0, 540.0], FULL),
            (0.3, [640.0, 620.0], 1.2),
            (1.0, [700.0, 640.0], 1.2),
        ],
    },
    Part {
        n: 3,
        len: 8.0,
        voice: 0.5,
        lines: &[
            (0.0, "Para cortar, pulsa la tecla S."),
            (0.5, "Para quitar un trozo, selecciónalo y bórralo."),
        ],
        look: &[
            (0.0, [700.0, 640.0], 1.2),
            (0.12, [560.0, 760.0], 1.45),
            (0.66, [560.0, 760.0], 1.45),
            (0.8, [900.0, 540.0], FULL),
            (1.0, [960.0, 540.0], FULL),
        ],
    },
    Part {
        n: 4,
        len: 7.2,
        voice: 0.6,
        lines: &[(0.0, "Añade un título con un clic,"), (0.45, "y escribe directamente sobre la imagen.")],
        look: &[
            (0.0, [960.0, 540.0], FULL),
            (0.2, [540.0, 380.0], 1.3),
            (0.42, [640.0, 340.0], 1.3),
            (0.55, [920.0, 340.0], 1.45),
            (1.0, [920.0, 340.0], 1.45),
        ],
    },
    Part {
        n: 5,
        len: 9.6,
        voice: 0.6,
        lines: &[
            (0.0, "En Color, ajusta la exposición, el contraste o la saturación."),
            (0.66, "El resultado se ve al instante."),
        ],
        look: &[
            (0.0, [960.0, 540.0], FULL),
            (0.14, [960.0, 540.0], FULL),
            (0.26, [1300.0, 600.0], 1.35),
            (0.6, [1300.0, 680.0], 1.35),
            (0.74, [800.0, 500.0], 1.1),
            (1.0, [800.0, 500.0], 1.1),
        ],
    },
    Part {
        n: 6,
        len: 9.4,
        voice: 1.2,
        lines: &[
            (0.0, "En Audio tienes un mezclador completo."),
            (0.47, "Fíjate: la música baja sola cuando hablo."),
        ],
        look: &[
            (0.0, [960.0, 540.0], FULL),
            (0.1, [960.0, 540.0], FULL),
            (0.22, [560.0, 420.0], 1.5),
            (1.0, [560.0, 430.0], 1.5),
        ],
    },
    Part {
        n: 7,
        len: 9.6,
        voice: 0.6,
        lines: &[(0.0, "En 3D, importa un modelo, ilumínalo,"), (0.58, "y anímalo encima de tu video.")],
        look: &[
            (0.0, [960.0, 540.0], FULL),
            (0.68, [960.0, 540.0], FULL),
            (0.82, [900.0, 540.0], 1.3),
            (1.0, [900.0, 540.0], 1.3),
        ],
    },
    Part {
        n: 8,
        len: 9.0,
        voice: 0.6,
        lines: &[(0.0, "En Texturas, pinta por capas,"), (0.5, "directamente sobre el modelo.")],
        look: &[
            (0.0, [960.0, 540.0], FULL),
            (0.2, [960.0, 540.0], FULL),
            (0.34, [780.0, 540.0], 1.15),
            (1.0, [780.0, 540.0], 1.15),
        ],
    },
    Part {
        n: 9,
        len: 10.2,
        voice: 0.6,
        lines: &[
            (0.0, "Y cuando termines, pulsa Exportar."),
            (0.36, "Este video se ha montado con el propio editor."),
            (0.79, "¡Gracias por verlo!"),
        ],
        look: &[(0.0, [960.0, 540.0], FULL), (1.0, [960.0, 540.0], FULL)],
    },
];
/// Size of the recording when it is seen whole, with room for the subtitles under it.
const FULL: f32 = 0.88;
const INTRO: f64 = 9.4;
const END: f64 = 6.4;

/// Where the picture goes so that `at` is as centred as possible without leaving the screen empty.
fn aim(at: [f32; 2], zoom: f32) -> Vec2 {
    let free = (vec2(960.0, 540.0) * (zoom - 1.0)).max(Vec2::ZERO);
    let p = ((vec2(960.0, 540.0) - Vec2::from_array(at)) * zoom).clamp(-free, free);
    if zoom < 1.0 { vec2(0.0, -34.0) } else { p }
}
fn subtitle(t: &str) -> TextSource {
    TextSource {
        text: t.into(),
        size: 38.0,
        weight: 600,
        box_color: [0.04, 0.05, 0.08, 0.86],
        box_padding: 16.0,
        box_radius: 14.0,
        animation: TextAnimation::Fade,
        animation_time: secs(0.2),
        animate_out: true,
        ..Default::default()
    }
}
fn length(k: &Kit, m: MediaId) -> f64 {
    k.ed.project().media(m).map_or(0.0, |m| m.info.duration.secs())
}

pub fn build(media: &Path) -> Result<Editor> {
    // One bar per second: this video follows the voice, not the music.
    let mut k = Kit::new("Tutorial", media, SequenceSettings::default(), 240.0);
    let total = INTRO + PARTS.iter().map(|p| p.len).sum::<f64>() + sounds_length(&mut k)? + END;
    k.put(
        0,
        "Fondo",
        Source::Gradient { from: [0.07, 0.08, 0.14, 1.0], to: [0.30, 0.13, 0.17, 1.0], angle: 35.0 },
        0.0,
        total,
        |c| {
            enter(c, TransitionKind::FadeBlack, 0.6);
            leave(c, TransitionKind::FadeBlack, 1.2);
        },
    )?;

    // 1. The program on a screen of a 3D scene
    k.marker(0.0, "Hola");
    let first =
        k.media("video/tutorial/1.mp4").context("graba primero las partes con demos/grabar/tutorial.py")?;
    {
        let d = INTRO + 0.4;
        let mut s = Scene3D::new("Pantalla");
        s.duration = secs(d);
        let mut aim = Node::new("Objetivo", NodeKind::Empty);
        aim.position = keys(
            Interp::Smooth,
            &[(0.0, vec3(-1.5, 0.05, 0.0)), (d - 2.4, vec3(-1.35, 0.0, 0.0)), (d - 0.3, vec3(0.0, 0.0, 0.0))],
        );
        let aim = s.add(aim);
        if let Some(c) = s.camera.and_then(|c| s.node_mut(c)) {
            // At the end the screen is as big as in the first part.
            let near = 0.5 / (32f32.to_radians() * 0.5).tan() / FULL * 2.0;
            c.position = keys(
                Interp::Smooth,
                &[
                    (0.0, vec3(-3.6, 0.9, 5.4)),
                    (d - 2.4, vec3(-2.5, 0.45, 5.6)),
                    (d - 0.3, vec3(0.0, 0.0, near)),
                ],
            );
            c.kind = NodeKind::Camera(Camera { fov: 32.0.into(), look_at: Some(aim), ..Default::default() });
        }
        let m = Material {
            base_color: [1.0; 4].into(),
            base_texture: Some(TextureRef::Video { media: first, offset: Time::ZERO }),
            unlit: true,
            ..Default::default()
        };
        s.add(
            Node::new("Pantalla", NodeKind::Shape { shape: Shape::Screen, material: m })
                .scaled(Vec3::splat(2.0)),
        );
        let black = Material {
            base_color: [0.05, 0.05, 0.06, 1.0].into(),
            metallic: 0.7.into(),
            roughness: 0.3.into(),
            ..Default::default()
        };
        s.add(
            Node::new("Marco", NodeKind::Shape { shape: Shape::Cube, material: black })
                .at(vec3(0.0, 0.0, -0.05))
                .scaled(vec3(3.62, 2.06, 0.07)),
        );
        s.environment.tonemap = false;
        let id = s.id;
        k.ed.edit("Nueva escena", |p| p.scenes.push(s));
        k.put(1, "Pantalla 3D", Source::Scene(id), 0.0, INTRO, |c| {
            enter(c, TransitionKind::Dissolve, 0.8);
        })?;
    }
    let big = TextSource {
        text: "Montaje".into(),
        weight: 800,
        size: 170.0,
        align: TextAlign::Left,
        shadow_color: [0.0, 0.0, 0.0, 0.5],
        shadow_blur: 30.0,
        animation: TextAnimation::LetterRise,
        animation_time: secs(0.9),
        ..Default::default()
    };
    k.text(3, big, 0.7, INTRO - 2.3, |c| {
        c.transform.position = vec2(-540.0, -90.0).into();
        leave(c, TransitionKind::Blur, 0.5)
    })?;
    let small = TextSource {
        text: "Editor de video libre,\nhecho en Rust".into(),
        weight: 500,
        size: 50.0,
        align: TextAlign::Left,
        line_height: 1.3,
        color: [1.0, 0.72, 0.6, 1.0],
        animation: TextAnimation::SlideUp,
        animation_time: secs(0.6),
        ..Default::default()
    };
    k.text(4, small, 1.5, INTRO - 2.3, |c| {
        c.transform.position = vec2(-610.0, 90.0).into();
        leave(c, TransitionKind::Blur, 0.5)
    })?;
    voice(
        &mut k,
        1,
        0.8,
        &[
            (0.0, "Hola. Esto es Montaje, un editor de video escrito en Rust."),
            (0.57, "Te lo enseño en dos minutos."),
        ],
    )?;

    // 2 to 9. The lesson
    let (mut t, mut quiet) = (INTRO, (0.0, 0.0));
    for p in PARTS {
        let rel = format!("video/tutorial/{}.mp4", p.n);
        let m = k.media(&rel)?;
        k.marker(t, p.lines[0].1);
        let speed = length(&k, m) / p.len;
        k.put(1, &format!("Parte {}", p.n), Source::Media(m), t, t + p.len, |c| {
            c.speed = speed.into();
            c.transform.scale = keys(
                Interp::Smooth,
                &p.look.iter().map(|(f, _, z)| (f * p.len, Vec2::splat(*z))).collect::<Vec<_>>(),
            );
            c.transform.position = keys(
                Interp::Smooth,
                &p.look.iter().map(|(f, at, z)| (f * p.len, aim(*at, *z))).collect::<Vec<_>>(),
            );
            c.effects.push(fx("round_corners", &[("radius", 0.012)]));
            c.effects.push(fx("drop_shadow", &[("distance", 14.0), ("blur", 40.0)]));
            if p.n > 3 {
                enter(c, TransitionKind::Dissolve, 0.35);
            }
            if p.n == 9 {
                leave(c, TransitionKind::Zoom, 0.6);
            }
        })?;
        voice(&mut k, p.n, t + p.voice, p.lines)?;
        t += p.len;
        if p.n == 6 {
            let from = t;
            t = sounds(&mut k, t)?;
            quiet = (from, t);
        }
    }

    // Ending
    k.marker(t, "Cierre");
    let end = TextSource {
        text: "Montaje".into(),
        weight: 800,
        size: 190.0,
        animation: TextAnimation::Pop,
        animation_time: secs(0.6),
        shadow_color: [0.0, 0.0, 0.0, 0.5],
        shadow_blur: 30.0,
        ..Default::default()
    };
    k.text(3, end, t + 0.1, total, |c| {
        c.transform.position = vec2(0.0, -130.0).into();
        leave(c, TransitionKind::Dissolve, 1.0)
    })?;
    let line = TextSource {
        text: "Video · Foto · Color · Audio · 3D · Texturas".into(),
        weight: 600,
        size: 52.0,
        color: [1.0, 0.72, 0.6, 1.0],
        animation: TextAnimation::SlideUp,
        animation_time: secs(0.6),
        ..Default::default()
    };
    k.text(4, line, t + 0.6, total, |c| {
        c.transform.position = vec2(0.0, 40.0).into();
        leave(c, TransitionKind::Dissolve, 1.0)
    })?;
    let credits = TextSource {
        text: "Fotos (CC BY-SA): William Beckwith, kcpru, Gregor, sigisagi · Video: Big Buck Bunny © Blender Foundation (CC BY 3.0)\nZorro: PixelMannen (CC0), tomkranis, AsoboStudio y scurest (CC BY 4.0) · Música: original · Voz: SVOX Pico".into(),
        weight: 500, size: 27.0, line_height: 1.5, color: [1.0, 1.0, 1.0, 0.75], animation: TextAnimation::Fade, animation_time: secs(0.8), ..Default::default()
    };
    k.text(5, credits, t + 1.1, total, |c| {
        c.transform.position = vec2(0.0, 250.0).into();
        leave(c, TransitionKind::Dissolve, 1.0)
    })?;

    // Sound
    // The music is shorter than the lesson: eight of its bars are heard twice, joined on the beat.
    let bar = 240.0 / 88.0;
    k.sound(1, "audio/musica_tutorial.m4a", Time::ZERO, Some(secs(20.0 * bar)), |c| {
        c.audio.fade_in = secs(0.5)
    })?;
    k.sound(1, "audio/musica_tutorial.m4a", secs(20.0 * bar), Some(secs(total - 20.0 * bar)), |c| {
        c.source_in = secs(12.0 * bar);
        enter(c, TransitionKind::Dissolve, 0.1);
        c.audio.fade_out = secs(3.0);
    })?;
    k.ed.edit("Mezcla", |p| {
        let s = p.seq_mut();
        for (i, n) in ["Voz", "Música"].iter().enumerate() {
            s.audio[i].name = (*n).into();
        }
        let guide = s.audio[0].id;
        s.audio[0].mix.effects.push(fx("eq", &[("low_cut", 90.0), ("mid1_gain", -1.0), ("high_gain", 2.5)]));
        s.audio[0].mix.effects.push(fx(
            "compressor",
            &[("threshold", -20.0), ("ratio", 3.0), ("attack", 8.0), ("release", 120.0), ("makeup", 4.0)],
        ));
        // The music steps aside while someone speaks.
        let mut duck = fx(
            "compressor",
            &[("threshold", -34.0), ("ratio", 5.0), ("attack", 60.0), ("release", 650.0), ("knee", 8.0)],
        );
        duck.set("sidechain", ParamValue::Track(Some(guide)));
        s.audio[1].mix.effects.push(duck);
        // And almost leaves while the effects are heard.
        let (a, b) = quiet;
        s.audio[1].mix.volume_db =
            keys(Interp::Smooth, &[(a - 0.5, -4.0), (a + 0.5, -20.0), (b - 0.5, -20.0), (b + 0.8, -4.0)]);
        s.master.effects.push(fx("limiter", &[("ceiling", -1.0)]));
    });
    Ok(k.ed)
}

/// What is said about each effect of sound: recording, effect, subtitle.
const SOUNDS: &[(&str, &str, &str)] = &[
    ("efectos", "", "Cada sonido puede llevar efectos."),
    ("eq", "eq", "Ecualizador: puedo sonar como un teléfono."),
    ("compressor", "compressor", "Compresor: lo suave y lo fuerte, igualados."),
    ("gate", "gate", "Con ruido de fondo… y ahora, con la puerta de ruido."),
    ("reverb", "reverb", "Reverberación: una iglesia."),
    ("delay", "delay", "Eco: una montaña."),
    ("pitch_grave", "pitch", "Cambio de tono: más grave,"),
    ("pitch_agudo", "pitch", "o más agudo."),
    ("limiter", "limiter", "Y el limitador, para que nada sature."),
];
/// Silence between two of them.
const REST: f64 = 0.25;
fn sounds_length(k: &mut Kit) -> Result<f64> {
    let mut d = 0.7;
    for (file, ..) in SOUNDS {
        let m = k.media(&format!("audio/voz/{file}.m4a"))?;
        d += length(k, m) + REST;
    }
    Ok(d)
}
/// A card with the name of each effect, and the voice passing through them one by one. Returns when it ends.
fn sounds(k: &mut Kit, from: f64) -> Result<f64> {
    let to = from + sounds_length(k)?;
    k.marker(from, "Efectos de sonido");
    let title = TextSource {
        text: "Efectos de sonido".into(),
        weight: 800,
        size: 92.0,
        animation: TextAnimation::WordByWord,
        animation_time: secs(0.5),
        ..Default::default()
    };
    k.text(3, title, from + 0.1, to, |c| {
        c.transform.position = vec2(0.0, -330.0).into();
        leave(c, TransitionKind::Dissolve, 0.3)
    })?;
    let card = |id: &str, on: bool| TextSource {
        text: ve_app::i18n::t(&format!("fx.{id}")).into(),
        weight: 700,
        size: 46.0,
        color: if on { [0.1, 0.06, 0.06, 1.0] } else { [1.0, 1.0, 1.0, 0.75] },
        box_color: if on { [1.0, 0.56, 0.42, 1.0] } else { [0.12, 0.13, 0.19, 0.9] },
        box_padding: 30.0,
        box_radius: 20.0,
        animation: if on { TextAnimation::None } else { TextAnimation::Fade },
        animation_time: secs(0.4),
        ..Default::default()
    };
    let place = |i: usize| {
        let (line, here) = if i < 4 { (0, 4.0) } else { (1, 3.0) };
        let x = (i - line * 4) as f32 - (here - 1.0) / 2.0;
        vec2(x * 440.0, -60.0 + line as f32 * 190.0)
    };
    let all: Vec<&str> = effects::audio_effects().map(|e| e.id).collect();
    for (i, id) in all.iter().enumerate() {
        k.text(8 + i, card(id, false), from + 0.3 + 0.06 * i as f64, to, |c| {
            c.transform.position = place(i).into();
            leave(c, TransitionKind::Dissolve, 0.3)
        })?;
    }
    let mut t = from + 0.7;
    for (file, id, line) in SOUNDS {
        let rel = format!("audio/voz/{file}.m4a");
        let m = k.media(&rel)?;
        let len = length(k, m);
        k.sound(0, &rel, secs(t), None, |c| {
            let e = match *id {
                "eq" => fx(
                    id,
                    &[("low_cut", 500.0), ("high_cut", 3000.0), ("mid2_freq", 1600.0), ("mid2_gain", 9.0)],
                ),
                "compressor" => fx(
                    id,
                    &[
                        ("threshold", -32.0),
                        ("ratio", 8.0),
                        ("attack", 2.0),
                        ("release", 80.0),
                        ("makeup", 10.0),
                    ],
                ),
                "gate" => {
                    let mut e = fx(id, &[("hold", 120.0), ("release", 90.0)]);
                    // Open for the first sentence, so that the noise is heard.
                    e.set(
                        "threshold",
                        ParamValue::Float(keys(Interp::Hold, &[(0.0, -90.0), (len * 0.42, -15.0)])),
                    );
                    e
                }
                "reverb" => fx(id, &[("size", 0.9), ("mix", 0.5), ("damping", 0.25)]),
                "delay" => fx(id, &[("time", 330.0), ("feedback", 0.5), ("mix", 0.5)]),
                "pitch" => fx(id, &[("semitones", if file.ends_with("grave") { -5.0 } else { 6.0 })]),
                "limiter" => fx(id, &[("ceiling", -6.0), ("gain", 6.0)]),
                _ => return,
            };
            c.effects.push(e);
        })?;
        k.text(6, subtitle(line), t, t + len + REST * 0.5, |c| {
            c.transform.position = vec2(0.0, 489.0).into()
        })?;
        if let Some(i) = all.iter().position(|a| a == id) {
            k.text(16, card(id, true), t, t + len + REST, |c| {
                c.transform.position = place(i).into();
                c.transform.scale = keys(
                    Interp::EaseOut,
                    &[(0.0, Vec2::ONE), (0.2, Vec2::splat(1.14)), (len, Vec2::splat(1.14))],
                );
            })?;
        }
        t += len + REST;
    }
    Ok(to)
}

/// Narration `n` from `at`, with its subtitles at fractions of its length.
fn voice(k: &mut Kit, n: usize, at: f64, lines: &[(f64, &str)]) -> Result<()> {
    let rel = format!("audio/voz/{n}.m4a");
    let m = k.media(&rel)?;
    let len = length(k, m);
    k.sound(0, &rel, secs(at), None, |_| {})?;
    for (i, (f, t)) in lines.iter().enumerate() {
        let end = lines.get(i + 1).map_or(len + 0.3, |x| x.0 * len);
        k.text(6, subtitle(t), at + f * len, at + end, |c| c.transform.position = vec2(0.0, 489.0).into())?;
    }
    Ok(())
}
