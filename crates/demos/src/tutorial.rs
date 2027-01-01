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
    let total = INTRO + PARTS.iter().map(|p| p.len).sum::<f64>() + END;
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
            (0.57, "Te lo enseño en poco más de un minuto."),
        ],
    )?;

    // 2 to 9. The lesson
    let mut t = INTRO;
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
    k.sound(1, "audio/musica_tutorial.m4a", Time::ZERO, Some(secs(total)), |c| {
        c.audio.fade_in = secs(0.5);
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
        s.audio[1].mix.volume_db = (-4.0).into();
        s.master.effects.push(fx("limiter", &[("ceiling", -1.0)]));
    });
    Ok(k.ed)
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
