//! Demo 2: 3D over photos and video. Titles, an animated character with shadow, video on a screen, painted
//! textures, chroma key and lights that follow the music.
use crate::kit::*;
use anyhow::Result;
use std::path::Path;
use ve_core::{
    glam::{Vec3, vec2, vec3},
    *,
};

/// Materials painted by [`crate::pintura`], from the first brush stroke to the finished one.
pub struct Painted {
    pub stages: Vec<TextureItem>,
}

fn mat(color: [f32; 3], metallic: f32, roughness: f32) -> Material {
    Material {
        base_color: [color[0], color[1], color[2], 1.0].into(),
        metallic: metallic.into(),
        roughness: roughness.into(),
        ..Default::default()
    }
}
fn shape(name: &str, shape: Shape, material: Material) -> Node {
    Node::new(name, NodeKind::Shape { shape, material })
}
fn light(name: &str, l: Light) -> Node {
    Node::new(name, NodeKind::Light(l))
}
fn k3(interp: Interp, k: &[(f64, [f32; 3])]) -> Animated<Vec3> {
    keys(interp, &k.iter().map(|(t, v)| (*t, Vec3::from_array(*v))).collect::<Vec<_>>())
}

/// Scene with its own camera looking at a point.
fn scene(name: &str, secs_: f64, cam: Animated<Vec3>, target: Animated<Vec3>, fov: f32) -> Scene3D {
    let mut s = Scene3D::new(name);
    s.duration = secs(secs_);
    let mut t = Node::new("Objetivo", NodeKind::Empty);
    t.position = target;
    let t = s.add(t);
    if let Some(c) = s.camera.and_then(|c| s.node_mut(c)) {
        c.position = cam;
        c.kind = NodeKind::Camera(Camera { fov: fov.into(), look_at: Some(t), ..Default::default() });
    }
    s
}
fn sun(s: &mut Scene3D, rot: [f32; 3], intensity: f32, color: [f32; 3]) {
    if let Some(n) = s.nodes.iter_mut().find(|n| n.name == "Sol") {
        n.rotation = Vec3::from_array(rot).into();
        if let NodeKind::Light(l) = &mut n.kind {
            l.intensity = intensity.into();
            l.color = color.into();
        }
    }
}
fn catcher(size: f32, opacity: f32) -> Node {
    Node::new("Suelo invisible", NodeKind::ShadowCatcher { opacity: opacity.into() })
        .scaled(vec3(size, 1.0, size))
}

pub fn build(media: &Path, painted: &Painted) -> Result<Editor> {
    let mut k = Kit::new("3D sobre video", media, SequenceSettings::default(), 118.0);
    let bar = 240.0 / 118.0;
    k.ed.edit("Texturas", |p| p.textures.extend(painted.stages.iter().cloned()));
    let add =
        |k: &mut Kit, s: Scene3D, row: usize, a: f64, b: f64, f: &dyn Fn(&mut Clip)| -> Result<ClipId> {
            let (id, name) = (s.id, s.name.clone());
            k.ed.edit("Nueva escena", |p| p.scenes.push(s));
            k.put(row, &name, Source::Scene(id), a, b, |c| f(c))
        };
    let cap = |k: &mut Kit, t: &str, a: f64, b: f64| {
        k.text(7, caption(t), a, b, |c| c.transform.position = vec2(0.0, 420.0).into())
    };

    // 1. Gold title over the lake
    k.marker(0.0, "Título 3D");
    k.photo(0, "fotos/lago.jpg", 0.0, 4.0, |c| {
        ken_burns(c, (1.02, vec2(0.0, 0.0)), (1.14, vec2(0.0, 20.0)));
        enter(c, TransitionKind::FadeBlack, 0.9);
        c.effects.push(fx("basic", &[("exposure", -0.35), ("contrast", 0.1)]));
    })?;
    {
        let d = 4.0 * bar;
        let mut s = scene(
            "Título 3D",
            d,
            k3(
                Interp::EaseOut,
                &[(0.0, [-3.6, 0.5, 6.0]), (d * 0.7, [0.5, 0.35, 7.3]), (d, [0.9, 0.3, 7.0])],
            ),
            vec3(0.0, 0.35, 0.0).into(),
            38.0,
        );
        sun(&mut s, [-38.0, 30.0, 0.0], 1.6, [1.0, 0.95, 0.86]);
        let mut t = shape(
            "MONTAJE",
            Shape::Text { text: "MONTAJE".into(), depth: 0.35 },
            mat([1.0, 0.74, 0.32], 1.0, 0.22),
        );
        t.position = vec3(0.0, 0.75, 0.0).into();
        t.rotation = k3(Interp::EaseOut, &[(0.0, [0.0, -75.0, 0.0]), (1.6, [0.0, 0.0, 0.0])]);
        s.add(t);
        let mut three =
            shape("3D", Shape::Text { text: "3D".into(), depth: 0.5 }, mat([0.92, 0.95, 1.0], 1.0, 0.08));
        three.position = k3(
            Interp::EaseOut,
            &[(0.0, [0.0, -3.0, 0.0]), (bar, [0.0, -3.0, 0.0]), (bar * 1.6, [0.0, -0.55, 0.3])],
        );
        three.rotation = k3(
            Interp::Smooth,
            &[(bar, [0.0, 360.0, 0.0]), (bar * 2.2, [0.0, 0.0, 0.0]), (d, [0.0, -12.0, 0.0])],
        );
        s.add(three);
        s.add(catcher(14.0, 0.55).at(vec3(0.0, -1.1, 0.0)));
        add(&mut k, s, 1, 0.0, 4.0, &|c| {
            enter(c, TransitionKind::Dissolve, 0.6);
            leave(c, TransitionKind::Dissolve, 0.3);
            c.effects.push(fx("glow", &[("threshold", 0.95), ("intensity", 0.5), ("radius", 40.0)]));
        })?;
    }

    // 2. The fox walks over a photo
    k.marker(4.0, "Personaje animado");
    let fox = k.media("modelos/zorro.glb")?;
    let fox_node = |anim: usize, speed: f32| {
        Node::new(
            "Zorro",
            NodeKind::Model(ModelNode {
                media: fox,
                animation: Some(ModelAnimation { index: anim, speed, offset: Time::ZERO, looped: true }),
                materials: Default::default(),
            }),
        )
        .scaled(Vec3::splat(0.01))
    };
    k.photo(0, "fotos/camino.jpg", 4.0, 8.0, |c| {
        enter(c, TransitionKind::PushLeft, 0.45);
        c.transform.scale = vec2(1.02, 1.02).into();
        c.effects.push(fx("basic", &[("contrast", 0.1), ("vibrance", 0.2)]));
    })?;
    {
        let d = 4.0 * bar;
        let mut s =
            scene("Zorro en el camino", d, vec3(0.0, 1.15, 5.2).into(), vec3(0.0, 0.95, 0.0).into(), 42.0);
        sun(&mut s, [-42.0, -40.0, 0.0], 1.5, [1.0, 0.96, 0.88]);
        let mut f = fox_node(1, 1.0);
        // Walks up to the camera and looks around.
        f.position = k3(Interp::Linear, &[(0.0, [-3.4, 0.0, -2.2]), (d * 0.62, [0.1, 0.0, 1.6])]);
        f.rotation = k3(
            Interp::Smooth,
            &[(0.0, [0.0, 43.0, 0.0]), (d * 0.5, [0.0, 43.0, 0.0]), (d * 0.66, [0.0, 20.0, 0.0])],
        );
        f.visible = true;
        s.add(f);
        s.add(catcher(16.0, 0.6));
        add(&mut k, s, 1, 4.0, 8.0, &|c| enter(c, TransitionKind::PushLeft, 0.45))?;
    }
    cap(&mut k, "Modelo animado sobre una foto, con su sombra en el suelo", 4.4, 7.8)?;

    // 3. Video playing on a screen, with lights that change with the beat
    k.marker(8.0, "Video como textura");
    let rabbit = k.media("video/conejo.mp4")?;
    let radio = k.media("modelos/radio.glb")?;
    {
        let d = 4.0 * bar;
        let mut s = scene(
            "Sala de cine",
            d,
            k3(Interp::Smooth, &[(0.0, [-3.2, 1.5, 4.2]), (d, [2.2, 1.0, 3.6])]),
            k3(Interp::Smooth, &[(0.0, [0.0, 0.75, 0.0]), (d, [0.1, 0.7, 0.0])]),
            42.0,
        );
        s.environment.background = Some([0.035, 0.035, 0.06]);
        s.environment.intensity = 0.6.into();
        sun(&mut s, [-60.0, 20.0, 0.0], 0.12, [0.7, 0.8, 1.0]);
        let screen = Material {
            base_color: [1.0; 4].into(),
            base_texture: Some(TextureRef::Video { media: rabbit, offset: Time::ZERO }),
            unlit: true,
            ..Default::default()
        };
        s.add(shape("Pantalla", Shape::Screen, screen).at(vec3(0.0, 0.95, 0.045)).scaled(Vec3::splat(1.5)));
        s.add(
            shape("Marco", Shape::Cube, mat([0.06, 0.06, 0.07], 0.6, 0.35))
                .at(vec3(0.0, 0.95, 0.0))
                .scaled(vec3(2.8, 1.62, 0.08)),
        );
        s.add(
            shape("Mueble", Shape::Cube, mat([0.42, 0.2, 0.1], 0.0, 0.45))
                .at(vec3(0.0, -0.05, 0.1))
                .scaled(vec3(3.6, 0.36, 0.9)),
        );
        s.add(
            shape("Suelo", Shape::Plane, mat([0.16, 0.16, 0.2], 0.0, 0.28))
                .at(vec3(0.0, -0.23, 0.0))
                .scaled(Vec3::splat(18.0)),
        );
        s.add(
            shape("Pared", Shape::Cube, mat([0.62, 0.6, 0.72], 0.0, 0.8))
                .at(vec3(0.0, 2.2, -0.9))
                .scaled(vec3(18.0, 5.0, 0.1)),
        );
        let mut r = Node::new(
            "Radio",
            NodeKind::Model(ModelNode { media: radio, animation: None, materials: Default::default() }),
        )
        .at(vec3(1.32, 0.34, 0.35))
        .scaled(Vec3::splat(20.0));
        let beat = bar / 4.0;
        r.scale = keys(
            Interp::EaseOut,
            &(0..16)
                .flat_map(|i| {
                    [(i as f64 * beat, Vec3::splat(21.5)), (i as f64 * beat + beat * 0.6, Vec3::splat(19.5))]
                })
                .collect::<Vec<_>>(),
        );
        r.rotation = vec3(0.0, -28.0, 0.0).into();
        s.add(r);
        for (i, (x, c)) in
            [(-2.3, [[1.0, 0.15, 0.45], [0.2, 0.4, 1.0]]), (2.3, [[0.1, 0.75, 1.0], [1.0, 0.45, 0.1]])]
                .into_iter()
                .enumerate()
        {
            let col = keys(
                Interp::Hold,
                &(0..8).map(|b| (b as f64 * beat * 2.0, c[(b + i) % 2])).collect::<Vec<_>>(),
            );
            s.add(
                light(
                    &format!("Foco {}", i + 1),
                    Light {
                        kind: LightKind::Spot,
                        color: col,
                        intensity: 34.0.into(),
                        angle: 64.0,
                        softness: 0.8,
                        shadows: true,
                    },
                )
                .at(vec3(x, 3.2, 2.4))
                .rotated(vec3(-52.0, -x * 17.0, 0.0)),
            );
        }
        add(&mut k, s, 1, 8.0, 12.0, &|c| {
            enter(c, TransitionKind::Dissolve, 0.35);
            c.effects.push(fx("glow", &[("threshold", 0.7), ("intensity", 0.6), ("radius", 45.0)]));
        })?;
    }
    cap(&mut k, "Un video dentro de la escena 3D y luces al ritmo", 8.3, 11.8)?;

    // 4. Texture editor: the same objects while they are painted
    k.marker(12.0, "Texturas pintadas");
    k.put(
        0,
        "Fondo",
        Source::Gradient { from: [0.10, 0.12, 0.22, 1.0], to: [0.32, 0.18, 0.36, 1.0], angle: 35.0 },
        12.0,
        16.0,
        |_| {},
    )?;
    let n = painted.stages.len().max(1);
    for (i, tex) in painted.stages.iter().enumerate() {
        let (a, b) = (12.0 + 4.0 * i as f64 / n as f64, 12.0 + 4.0 * (i + 1) as f64 / n as f64);
        let (t0, d) = ((a - 12.0) * bar, 4.0 * bar);
        let mut s = scene(
            &format!("Pintura {}", i + 1),
            d,
            vec3(0.0, 1.0, 5.4).into(),
            vec3(0.0, 0.15, 0.0).into(),
            36.0,
        );
        sun(&mut s, [-45.0, -35.0, 0.0], 1.3, [1.0, 0.97, 0.92]);
        let painted_mat = || Material {
            painted: Some(tex.id),
            base_color: [1.0; 4].into(),
            roughness: 0.55.into(),
            ..Default::default()
        };
        let spin =
            |from: f32| k3(Interp::Linear, &[(0.0, [18.0, from, 0.0]), (d, [18.0, from + 250.0, 0.0])]);
        let mut cube =
            shape("Cubo", Shape::Cube, painted_mat()).at(vec3(0.08, 0.25, 0.0)).scaled(Vec3::splat(1.1));
        cube.rotation = spin(-20.0);
        s.add(cube);
        let mut ball =
            shape("Esfera", Shape::Sphere, painted_mat()).at(vec3(1.8, 0.2, 0.0)).scaled(Vec3::splat(1.35));
        ball.rotation = spin(60.0);
        s.add(ball);
        s.add(catcher(14.0, 0.5).at(vec3(0.0, -0.75, 0.0)));
        add(&mut k, s, 1, a, b, &|c| {
            c.source_in = secs(t0);
            if i == 0 {
                enter(c, TransitionKind::SlideLeft, 0.4);
            }
        })?;
        // The flat texture itself, as it looks in the 2D canvas.
        let flat = ve_media::import(&tex.path.with_extension("png"))?;
        let flat_id = flat.id;
        k.ed.edit("Importar", |p| p.media.push(flat));
        k.put(2, &tex.name, Source::Media(flat_id), a, b, |c| {
            c.transform.position = vec2(-600.0, -20.0).into();
            c.transform.scale = vec2(0.52, 0.52).into();
            c.effects.push(fx("round_corners", &[("radius", 0.03), ("border", 6.0)]));
            c.effects.push(fx("drop_shadow", &[("distance", 14.0), ("blur", 40.0)]));
        })?;
    }
    cap(&mut k, "Textura pintada por capas: a la izquierda el lienzo, a la derecha los objetos", 12.3, 15.8)?;

    // 5. Chroma key. The green screen clip was exported by this same program, see `green_screen`.
    k.marker(16.0, "Pantalla verde");
    k.photo(0, "fotos/montana.jpg", 16.0, 20.0, |c| {
        ken_burns(c, (1.1, vec2(60.0, 0.0)), (1.1, vec2(-60.0, 0.0)));
        enter(c, TransitionKind::WipeLeft, 0.4);
    })?;
    let green = k.media("video/zorro_verde.mp4")?;
    let whole = (k.bar(20.0) - k.bar(16.0)).secs();
    k.put(1, "Zorro con croma", Source::Media(green), 16.0, 20.0, |c| {
        enter(c, TransitionKind::WipeLeft, 0.4);
        c.effects.push(fx("chroma_key", &[("tolerance", 0.32), ("softness", 0.12), ("spill", 0.8)]));
    })?;
    // The untouched clip on top, removed by a moving mask.
    k.put(2, "Original", Source::Media(green), 16.0, 20.0, |c| {
        enter(c, TransitionKind::WipeLeft, 0.4);
        let e = [
            (0.0, 1.0f32),
            (whole * 0.3, 1.0),
            (whole * 0.55, 0.45),
            (whole * 0.7, 0.45),
            (whole * 0.9, 0.0),
        ];
        c.masks.push(Mask {
            shape: MaskShape::Rect,
            center: keys(Interp::Smooth, &e.map(|(t, x)| (t, vec2(1.0 - x / 2.0, 0.5)))),
            size: keys(Interp::Smooth, &e.map(|(t, x)| (t, vec2(x, 2.0)))),
            rotation: 0.0.into(),
            feather: 0.0.into(),
            invert: false,
        });
    })?;
    cap(&mut k, "Pantalla verde: el fondo se quita con el efecto Croma", 16.3, 19.8)?;

    // 6. Product shots: bottle by day, lantern by night
    k.marker(20.0, "Materiales y luz");
    let (bottle, lamp) = (k.media("modelos/botella.glb")?, k.media("modelos/farol.glb")?);
    k.photo(0, "fotos/cafe.jpg", 20.0, 22.0, |c| {
        ken_burns(c, (1.5, vec2(-380.0, 0.0)), (1.6, vec2(-430.0, 0.0)));
        enter(c, TransitionKind::Zoom, 0.35);
        c.effects.push(fx("blur", &[("radius", 26.0)]));
    })?;
    {
        let d = 2.0 * bar;
        let mut s = scene(
            "Botella",
            d,
            k3(Interp::EaseOut, &[(0.0, [-1.3, 1.5, 4.3]), (d, [0.5, 1.35, 3.9])]),
            vec3(0.0, 0.85, 0.0).into(),
            40.0,
        );
        sun(&mut s, [-50.0, -50.0, 0.0], 1.4, [1.0, 0.93, 0.82]);
        let mut b = Node::new(
            "Botella",
            NodeKind::Model(ModelNode { media: bottle, animation: None, materials: Default::default() }),
        )
        .at(vec3(0.0, 1.04, 0.0))
        .scaled(Vec3::splat(8.0));
        b.rotation = k3(Interp::EaseOut, &[(0.0, [0.0, -200.0, 0.0]), (d, [0.0, 15.0, 0.0])]);
        s.add(b);
        s.add(catcher(8.0, 0.6));
        add(&mut k, s, 1, 20.0, 22.0, &|c| enter(c, TransitionKind::Zoom, 0.35))?;
    }
    k.photo(0, "fotos/estrellas.jpg", 22.0, 24.0, |c| {
        ken_burns(c, (1.1, vec2(0.0, -40.0)), (1.2, vec2(0.0, -60.0)));
        enter(c, TransitionKind::Dissolve, 0.5);
    })?;
    {
        let d = 2.0 * bar;
        let mut s = scene(
            "Farol",
            d,
            k3(Interp::Smooth, &[(0.0, [2.2, 0.7, 5.6]), (d, [-0.4, 0.5, 4.9])]),
            vec3(-0.35, 1.25, 0.0).into(),
            42.0,
        );
        s.environment.intensity = 0.22.into();
        sun(&mut s, [-35.0, -140.0, 0.0], 0.35, [0.5, 0.65, 1.0]);
        s.add(
            Node::new(
                "Farol",
                NodeKind::Model(ModelNode { media: lamp, animation: None, materials: Default::default() }),
            )
            .at(vec3(-0.6, 0.0, 0.0))
            .scaled(Vec3::splat(0.1)),
        );
        let flicker: Vec<_> =
            (0..40).map(|i| (i as f64 * 0.1, 2.2 + 0.5 * ((i * 7919 % 13) as f32 / 13.0))).collect();
        s.add(
            light(
                "Llama",
                Light {
                    kind: LightKind::Point,
                    color: [1.0, 0.62, 0.25].into(),
                    intensity: keys(Interp::Smooth, &flicker),
                    shadows: false,
                    ..Default::default()
                },
            )
            .at(vec3(0.36, 1.78, 0.25)),
        );
        add(&mut k, s, 1, 22.0, 24.0, &|c| {
            enter(c, TransitionKind::Dissolve, 0.5);
            c.effects.push(fx("glow", &[("threshold", 0.6), ("intensity", 1.0), ("radius", 60.0)]));
        })?;
    }
    cap(&mut k, "Materiales realistas, reflejos y luces", 20.3, 23.8)?;

    // The presets of the 3D tab
    crate::catalogo::materials(&mut k, 1, 24.0, 28.0)?;

    // 7. Finale
    k.marker(28.0, "Final");
    k.photo(0, "fotos/fuji.jpg", 28.0, 34.0, |c| {
        ken_burns(c, (1.0, vec2(0.0, 0.0)), (1.15, vec2(0.0, 30.0)));
        enter(c, TransitionKind::Circle, 0.5);
        leave(c, TransitionKind::FadeBlack, 1.3);
        c.effects.push(fx("basic", &[("exposure", -0.3)]));
    })?;
    {
        let d = 6.0 * bar;
        let mut s = scene(
            "Final",
            d,
            k3(Interp::Smooth, &[(0.0, [0.0, 2.4, 9.0]), (d * 0.5, [0.0, 1.3, 9.6]), (d, [0.0, 1.1, 9.9])]),
            vec3(0.0, 0.1, 0.0).into(),
            40.0,
        );
        sun(&mut s, [-35.0, 35.0, 0.0], 1.6, [1.0, 0.85, 0.7]);
        let mut t = shape(
            "Todo en capas",
            Shape::Text { text: "TODO EN CAPAS".into(), depth: 0.3 },
            mat([1.0, 0.95, 0.9], 0.2, 0.25),
        );
        t.scale = keys(
            Interp::EaseOut,
            &[(0.0, Vec3::splat(0.01)), (0.7, Vec3::splat(0.78)), (d, Vec3::splat(0.84))],
        );
        t.position = vec3(0.0, 0.35, 0.6).into();
        s.add(t);
        let ring = s.add({
            let mut n = Node::new("Órbita", NodeKind::Empty).at(vec3(0.0, 0.3, 0.0));
            n.rotation = k3(Interp::Linear, &[(0.0, [8.0, 0.0, 6.0]), (d, [8.0, 300.0, 6.0])]);
            n
        });
        let forms = [
            Shape::Sphere,
            Shape::Torus,
            Shape::Cube,
            Shape::Cone,
            Shape::Cylinder,
            Shape::Sphere,
            Shape::Torus,
            Shape::Cube,
        ];
        let colors = [
            [1.0, 0.35, 0.3],
            [1.0, 0.75, 0.25],
            [0.3, 0.85, 0.55],
            [0.3, 0.6, 1.0],
            [0.65, 0.45, 1.0],
            [0.95, 0.95, 1.0],
            [1.0, 0.5, 0.8],
            [0.3, 0.9, 0.9],
        ];
        for (i, (f, c)) in forms.into_iter().zip(colors).enumerate() {
            let a = i as f32 / 8.0 * std::f32::consts::TAU;
            let mut n = shape(
                &format!("Forma {}", i + 1),
                f,
                mat(c, if i % 2 == 0 { 1.0 } else { 0.0 }, 0.12 + 0.1 * (i % 4) as f32),
            )
            .at(vec3(a.cos() * 4.3, 0.0, a.sin() * 3.6))
            .scaled(Vec3::splat(0.62));
            n.rotation = k3(Interp::Linear, &[(0.0, [0.0, 0.0, 0.0]), (d, [360.0, 540.0, 0.0])]);
            n.parent = Some(ring);
            s.add(n);
        }
        add(&mut k, s, 1, 28.0, 34.0, &|c| {
            enter(c, TransitionKind::Dissolve, 0.3);
            leave(c, TransitionKind::Dissolve, 1.3);
            c.effects.push(fx("glow", &[("threshold", 0.95), ("intensity", 0.4), ("radius", 40.0)]));
        })?;
    }
    let credits = TextSource {
        text: "Modelos: Fox © PixelMannen, tomkranis, AsoboStudio, scurest (CC0 / CC BY 4.0) · Microsoft (CC0), glTF Sample Assets\nFotos (CC BY-SA): William Beckwith, sigisagi, Hajime Mizuno, amaral · Video: Big Buck Bunny © Blender Foundation (CC BY 3.0)".into(),
        weight: 500, size: 25.0, line_height: 1.5, shadow_color: [0.0, 0.0, 0.0, 0.8], shadow_blur: 8.0, animation: TextAnimation::Fade, animation_time: secs(0.8), ..Default::default()
    };
    k.text(7, credits, 30.0, 33.9, |c| {
        c.transform.position = vec2(0.0, 440.0).into();
        leave(c, TransitionKind::Dissolve, 1.0)
    })?;
    k.put(8, "Ajuste: viñeta", Source::Adjustment, 0.0, 34.0, |c| {
        c.effects.push(fx("vignette", &[("amount", 0.28), ("size", 0.9), ("softness", 0.7)]))
    })?;

    // Four bars more than the music has: they are heard twice, joined on the beat.
    let (join, back) = (k.bar(24.0), k.bar(20.0));
    k.sound(0, "audio/musica_3d.m4a", Time::ZERO, Some(join), |_| {})?;
    k.sound(0, "audio/musica_3d.m4a", join, Some(k.bar(34.0) - join), |c| {
        c.source_in = back;
        enter(c, TransitionKind::Dissolve, 0.1);
        c.audio.fade_out = secs(2.5);
    })?;
    for b in [4.0, 8.0, 16.0, 20.0, 24.0, 28.0] {
        let t = k.bar(b) - secs(0.4);
        k.sound(1, "audio/barrido.m4a", t, None, |c| c.audio.volume_db = (-10.0).into())?;
    }
    k.ed.edit("Mezcla", |p| {
        let s = p.seq_mut();
        s.audio[0].name = "Música".into();
        s.audio[1].name = "Efectos".into();
        s.audio[0].mix.effects.push(fx("eq", &[("low_gain", 2.0), ("high_gain", 2.0)]));
        // The music opens up when the second part begins.
        s.audio[0].mix.volume_db = keys(Interp::Smooth, &[(0.0, 1.0), (7.5 * bar, 1.0), (8.0 * bar, 3.0)]);
        s.audio[1].mix.effects.push(fx("delay", &[("time", 254.0), ("mix", 0.25), ("feedback", 0.3)]));
        s.master.effects.push(fx("limiter", &[("ceiling", -1.0), ("gain", 1.0)]));
    });
    Ok(k.ed)
}

/// The fox running in front of a flat green background. Exported to video and then used as if it came from a camera.
pub fn green_screen(media: &Path) -> Result<Editor> {
    let mut k = Kit::new("Pantalla verde", media, SequenceSettings::default(), 118.0);
    let fox = k.media("modelos/zorro.glb")?;
    let d = 4.05 * 240.0 / 118.0;
    k.put(0, "Verde", Source::Solid([0.06, 0.78, 0.22, 1.0]), 0.0, 4.05, |_| {})?;
    let mut s = scene("Zorro corriendo", d, vec3(0.0, 0.8, 4.0).into(), vec3(0.0, 0.42, 0.0).into(), 36.0);
    sun(&mut s, [-40.0, 30.0, 0.0], 1.5, [1.0, 0.97, 0.9]);
    let mut f = Node::new(
        "Zorro",
        NodeKind::Model(ModelNode {
            media: fox,
            animation: Some(ModelAnimation { index: 2, speed: 1.0, offset: Time::ZERO, looped: true }),
            materials: Default::default(),
        }),
    )
    .scaled(Vec3::splat(0.01));
    f.rotation = vec3(0.0, 90.0, 0.0).into();
    f.position =
        k3(Interp::Smooth, &[(0.0, [-0.5, -0.1, 0.0]), (d * 0.5, [0.45, -0.1, 0.0]), (d, [-0.2, -0.1, 0.0])]);
    s.add(f);
    let id = s.id;
    k.ed.edit("Nueva escena", |p| p.scenes.push(s));
    k.put(1, "Zorro corriendo", Source::Scene(id), 0.0, 4.05, |_| {})?;
    Ok(k.ed)
}
