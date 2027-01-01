//! Numbers read from real pictures.
mod common;
use common::*;
use ve_core::{
    glam::{Vec2, Vec3},
    *,
};
use ve_gpu::srgb_to_linear;
use ve_scene3d::*;

const UP: Vec3 = Vec3::new(-90.0, 0.0, 0.0);
fn near(a: [f32; 4], b: [f32; 4], e: f32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= e)
}

#[test]
fn unlit_colours_come_out_exactly_and_edges_are_premultiplied() {
    let (mut r, p) = (SceneRenderer::new(gpu()), Project::default());
    for c in [[1.0, 1.0, 1.0], [0.2, 128.0 / 255.0, 0.8], [3.0 / 255.0, 250.0 / 255.0, 77.0 / 255.0]] {
        let mut s = dark(Vec3::new(0.3, 0.8, 3.0), Vec3::ZERO);
        s.add(shape(Shape::Sphere, unlit([c[0], c[1], c[2], 1.0])).scaled(Vec3::splat(1.5)));
        // A light must not change anything.
        s.add(sun(3.0, UP));
        let v = SceneView::new(&p, &s, Time::ZERO, (200, 200));
        let img = r.render(&v, &mut Assets::default());
        let bytes = gpu().read_rgba8(&img).unwrap();
        let at = 4 * (100 * 200 + 100);
        assert_eq!(
            &bytes[at..at + 4],
            &[(c[0] * 255.0 + 0.5) as u8, (c[1] * 255.0 + 0.5) as u8, (c[2] * 255.0 + 0.5) as u8, 255]
        );
        let (lin, mut edges) = (c.map(srgb_to_linear), 0);
        for q in gpu().read_f32(&img).unwrap() {
            if q[3] == 0.0 {
                assert_eq!(q, [0.0; 4]);
                continue;
            }
            if q[3] < 1.0 {
                edges += 1;
            }
            for k in 0..3 {
                assert!((q[k] - lin[k] * q[3]).abs() < 2e-3, "{q:?}");
            }
        }
        assert!(edges > 100, "no antialiasing");
    }
}

#[test]
fn lights_have_the_documented_brightness() {
    let (mut r, p) = (SceneRenderer::new(gpu()), Project::default());
    let mut look = |l: Node| {
        let mut s = dark(Vec3::new(0.0, 3.0, 0.01), Vec3::ZERO);
        s.add(shape(Shape::Plane, matte()).scaled(Vec3::splat(4.0)));
        s.add(l);
        shoot(&mut r, &SceneView::new(&p, &s, Time::ZERO, (64, 64)), &mut Assets::default()).at(32.0, 32.0)[0]
    };
    let lamp = |kind, k: f32, y: f32| {
        Node::new("l", NodeKind::Light(Light { kind, intensity: k.into(), ..Default::default() }))
            .at(Vec3::new(0.0, y, 0.0))
            .rotated(UP)
    };
    for (l, want) in [
        (sun(1.0, UP), 1.0),
        (sun(1.0, Vec3::new(-30.0, 0.0, 0.0)), 0.5),
        (sun(0.3, UP), 0.3),
        (lamp(LightKind::Point, 1.0, 1.0), 1.0),
        (lamp(LightKind::Point, 1.0, 2.0), 0.25),
        (lamp(LightKind::Spot, 2.0, 2.0), 0.5),
    ] {
        let got = look(l);
        assert!((got / want - 1.0).abs() < 0.05, "{got} instead of {want}");
    }
    // Exposure is in stops.
    let mut s = dark(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO);
    s.environment.exposure = 2.0.into();
    s.add(shape(
        Shape::Screen,
        Material { base_color: [0.5, 0.5, 0.5, 1.0].into(), unlit: true, ..Default::default() },
    ));
    let got = shoot(&mut r, &SceneView::new(&p, &s, Time::ZERO, (32, 32)), &mut Assets::default())
        .at(16.0, 16.0)[0];
    assert!((got - 4.0 * srgb_to_linear(0.5)).abs() < 2e-3);
}

/// Surrounded by even white light, a white object disappears.
#[test]
fn white_furnace() {
    let dir = tempfile::tempdir().unwrap();
    let hdr = dir.path().join("w.hdr");
    image::Rgb32FImage::from_pixel(64, 32, image::Rgb([1.0; 3])).save(&hdr).unwrap();
    let (mut r, p) = (SceneRenderer::new(gpu()), Project::default());
    for metallic in [0.0, 1.0] {
        for rough in [0.0, 0.3, 0.6, 1.0] {
            let mut s = dark(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO);
            s.environment.intensity = 1.0.into();
            s.environment.hdri = Some(hdr.clone());
            s.add(shape(
                Shape::Sphere,
                Material {
                    base_color: [1.0; 4].into(),
                    metallic: metallic.into(),
                    roughness: rough.into(),
                    ..Default::default()
                },
            ));
            let x = shoot(&mut r, &SceneView::new(&p, &s, Time::ZERO, (96, 96)), &mut Assets::default());
            for (a, b) in [(48.0, 48.0), (48.0, 30.0), (30.0, 48.0), (57.0, 57.0)] {
                let c = x.at(a, b);
                assert!((c[1] - 1.0).abs() < 0.03, "metal {metallic} rough {rough}: {c:?}");
            }
        }
    }
    // The same light seen directly.
    let mut s = dark(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO);
    (s.environment.intensity, s.environment.hdri, s.environment.visible) = (1.0.into(), Some(hdr), true);
    let x = shoot(&mut r, &SceneView::new(&p, &s, Time::ZERO, (16, 16)), &mut Assets::default());
    assert!(x.px.iter().all(|c| near(*c, [1.0; 4], 2e-3)));
}

/// The centre of a panorama is towards -Z, +X is to its right, and it turns with `rotation`.
#[test]
fn panorama_orientation() {
    let dir = tempfile::tempdir().unwrap();
    let hdr = dir.path().join("p.hdr");
    // Red in the middle, green at three quarters, blue on top.
    image::Rgb32FImage::from_fn(256, 128, |x, y| {
        image::Rgb(if y < 20 {
            [0.0, 0.0, 1.0]
        } else if (108..148).contains(&x) {
            [1.0, 0.0, 0.0]
        } else if (172..212).contains(&x) {
            [0.0, 1.0, 0.0]
        } else {
            [0.0; 3]
        })
    })
    .save(&hdr)
    .unwrap();
    let (mut r, p) = (SceneRenderer::new(gpu()), Project::default());
    let mut look = |dir: Vec3, rotation: f32| {
        let mut s = dark(Vec3::ZERO, dir);
        s.environment = Environment {
            hdri: Some(hdr.clone()),
            visible: true,
            rotation,
            tonemap: false,
            ..Default::default()
        };
        let a =
            shoot(&mut r, &SceneView::new(&p, &s, Time::ZERO, (16, 16)), &mut Assets::default()).at(8.0, 8.0);
        // A mirror facing the camera shows what is behind the camera.
        let mut s = dark(-dir * 3.0, Vec3::ZERO);
        s.environment =
            Environment { hdri: Some(hdr.clone()), rotation, tonemap: false, ..Default::default() };
        s.add(shape(
            Shape::Sphere,
            Material {
                base_color: [1.0; 4].into(),
                metallic: 1.0.into(),
                roughness: 0.0.into(),
                ..Default::default()
            },
        ));
        let b = shoot(&mut r, &SceneView::new(&p, &s, Time::ZERO, (65, 65)), &mut Assets::default())
            .at(32.0, 32.0);
        (a, b)
    };
    let (red, green) = ([1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0]);
    assert!(near(look(-Vec3::Z, 0.0).0, red, 0.02) && near(look(Vec3::X, 0.0).0, green, 0.02));
    assert!(near(look(Vec3::Z, 0.0).1, red, 0.05) && near(look(-Vec3::X, 0.0).1, green, 0.05));
    // Turning 90° around Y takes -Z to -X.
    assert!(near(look(-Vec3::X, 90.0).0, red, 0.02) && near(look(-Vec3::Z, 90.0).0, green, 0.02));
}

#[test]
fn shadows_fall_where_they_should() {
    let (mut r, p) = (SceneRenderer::new(gpu()), Project::default());
    let mut s = dark(Vec3::new(0.0, 7.0, 4.0), Vec3::ZERO);
    let catcher =
        s.add(Node::new("suelo", NodeKind::ShadowCatcher { opacity: 0.6.into() }).scaled(Vec3::splat(6.0)));
    s.add(sun(1.0, Vec3::new(-45.0, 90.0, 0.0)));
    let empty = shoot(&mut r, &SceneView::new(&p, &s, Time::ZERO, (320, 240)), &mut Assets::default());
    assert!(empty.px.iter().all(|c| *c == [0.0; 4]), "a catcher with nothing over it must not be seen");
    let cube =
        s.add(shape(Shape::Cube, unlit([1.0; 4])).at(Vec3::new(0.6, 1.2, 0.0)).scaled(Vec3::splat(0.5)));
    // The light goes to -X and down at 45°, so the shadow moves 1.2 m to the left.
    let v = SceneView::new(&p, &s, Time::ZERO, (320, 240));
    let x = shoot(&mut r, &v, &mut Assets::default());
    let at = |q: Vec3| {
        let p = world_to_pixel(&v, q).unwrap();
        x.at(p.x, p.y)
    };
    let inside = at(Vec3::new(-0.6, 0.0, 0.0));
    assert!(near(inside, [0.0, 0.0, 0.0, 0.6], 0.01), "{inside:?}");
    // At 45° the cube is seen 1.41 times longer from the light: from -1.1 to -0.1, and 0.5 wide.
    for (q, dark) in [
        (Vec3::new(-0.95, 0.0, 0.0), true),
        (Vec3::new(-0.25, 0.0, 0.0), true),
        (Vec3::new(-0.6, 0.0, 0.18), true),
        (Vec3::new(-1.25, 0.0, 0.0), false),
        (Vec3::new(0.05, 0.0, 0.0), false),
        (Vec3::new(-0.6, 0.0, 0.33), false),
        (Vec3::new(0.0, 0.0, 1.5), false),
    ] {
        let a = at(q)[3];
        assert!(if dark { a > 0.55 } else { a < 0.02 }, "{q}: {a}");
    }
    // Soft: some pixels are in between.
    assert!(x.px.iter().filter(|c| c[3] > 0.1 && c[3] < 0.5).count() > 60);
    // A spot straight above puts it right below, and hiding the caster takes it away.
    s.nodes.retain(|n| !matches!(n.kind, NodeKind::Light(_)));
    s.add(
        Node::new(
            "foco",
            NodeKind::Light(Light { kind: LightKind::Spot, angle: 60.0, ..Default::default() }),
        )
        .at(Vec3::new(0.6, 3.0, 0.0))
        .rotated(UP),
    );
    let v = SceneView::new(&p, &s, Time::ZERO, (320, 240));
    let x = shoot(&mut r, &v, &mut Assets::default());
    let at = |q: Vec3| {
        let p = world_to_pixel(&v, q).unwrap();
        x.at(p.x, p.y)[3]
    };
    // Projected from 3 m: half side 0.25 · 3 / (3 - 1.45) = 0.48. The camera sees the floor left and right of the cube.
    assert!(
        at(Vec3::new(0.2, 0.0, 0.0)) > 0.57 && at(Vec3::new(1.0, 0.0, 0.0)) > 0.57,
        "{} {}",
        at(Vec3::new(0.2, 0.0, 0.0)),
        at(Vec3::new(1.0, 0.0, 0.0))
    );
    assert!(at(Vec3::new(0.0, 0.0, 0.0)) < 0.03 && at(Vec3::new(1.2, 0.0, 0.0)) < 0.03);
    // No shadow at all if the light throws none, not even where things touch.
    s.node_mut(cube).unwrap().position = Vec3::new(0.6, 0.25, 0.0).into();
    let lamp = s.nodes.last().unwrap().id;
    for shadows in [true, false] {
        if let NodeKind::Light(l) = &mut s.node_mut(lamp).unwrap().kind {
            l.shadows = shadows;
        }
        let x = shoot(&mut r, &SceneView::new(&p, &s, Time::ZERO, (320, 240)), &mut Assets::default());
        assert_eq!(x.px.iter().any(|c| c[3] > 0.0 && c[0] == 0.0), shadows);
    }
    s.node_mut(cube).unwrap().visible = false;
    let x = shoot(&mut r, &SceneView::new(&p, &s, Time::ZERO, (320, 240)), &mut Assets::default());
    assert!(x.px.iter().all(|c| c[3] == 0.0));
    assert!(s.node(catcher).is_some());
}

/// No stripes on lit surfaces and no light leaking under things, at several scales.
#[test]
fn shadow_maps_have_no_acne() {
    let (mut r, p) = (SceneRenderer::new(gpu()), Project::default());
    for k in [0.02f32, 1.0, 50.0] {
        for kind in [LightKind::Directional, LightKind::Spot, LightKind::Point] {
            // A 5 cm bulb next to a 2 cm cube leaves no full shadow to measure.
            if k < 0.1 && kind != LightKind::Directional {
                continue;
            }
            let mut s = dark(Vec3::new(0.0, 4.0, 5.0) * k, Vec3::ZERO);
            s.add(shape(Shape::Plane, matte()).scaled(Vec3::splat(8.0 * k)));
            s.add(shape(Shape::Cube, matte()).at(Vec3::new(0.0, 0.5, 0.0) * k).scaled(Vec3::splat(k)));
            // A wall, tilted, that also receives.
            s.add(
                shape(Shape::Cube, matte())
                    .at(Vec3::new(-2.0, 1.0, -1.5) * k)
                    .rotated(Vec3::new(0.0, 30.0, 12.0))
                    .scaled(Vec3::new(2.0, 2.0, 0.1) * k),
            );
            let (at, rot) = (Vec3::new(2.5, 4.0, 2.5) * k, Vec3::new(-48.0, 45.0, 0.0));
            let energy = if kind == LightKind::Directional { 1.0 } else { 20.0 * k * k };
            let l = |shadows| {
                Node::new(
                    "l",
                    NodeKind::Light(Light {
                        kind,
                        intensity: energy.into(),
                        angle: 90.0,
                        shadows,
                        ..Default::default()
                    }),
                )
                .at(at)
                .rotated(rot)
            };
            let id = s.add(l(true));
            let cam = s.camera.unwrap();
            if let NodeKind::Camera(c) = &mut s.node_mut(cam).unwrap().kind {
                (c.near, c.far) = (0.05 * k, 100.0 * k);
            }
            let v = SceneView::new(&p, &s, Time::ZERO, (240, 180));
            let with = shoot(&mut r, &v, &mut Assets::default());
            let to_light = if kind == LightKind::Directional { None } else { Some(at) };
            let mut plain = s.clone();
            plain.node_mut(id).unwrap().kind = l(false).kind;
            let without =
                shoot(&mut r, &SceneView::new(&p, &plain, Time::ZERO, (240, 180)), &mut Assets::default());
            let dir = plain.world_matrix(id, Time::ZERO).z_axis.truncate();
            let (mut bad, mut lit, mut leaks, mut dark_px) = (0, 0, 0, 0);
            for y in (4..176).step_by(2) {
                for x in (4..236).step_by(2) {
                    let q = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    // Ask a ray instead of the shadow map, and leave the soft borders out.
                    let Some(h) = r.pick(&v, q) else { continue };
                    // Pixels with two surfaces are shaded once for each, at their centre, where the far one may be hidden.
                    if [Vec2::X, Vec2::NEG_X, Vec2::Y, Vec2::NEG_Y]
                        .iter()
                        .any(|o| r.pick(&v, q + o).is_none_or(|g| (g.normal - h.normal).length() > 0.01))
                    {
                        continue;
                    }
                    let blocked = |o: Vec2| {
                        let p = h.position
                            + h.normal.any_orthonormal_vector() * o.x * k
                            + h.normal.cross(h.normal.any_orthonormal_vector()) * o.y * k
                            + h.normal * 2e-3 * k;
                        hits(
                            &mut r,
                            &s,
                            &p_empty(),
                            p,
                            to_light.map_or(dir, |l| (l - p).normalize()),
                            to_light.map_or(f32::MAX, |l| l.distance(p)),
                        )
                    };
                    let c = 0.0919;
                    let around: Vec<bool> = [
                        (0.0, 0.0),
                        (0.13, 0.0),
                        (-0.13, 0.0),
                        (0.0, 0.13),
                        (0.0, -0.13),
                        (c, c),
                        (-c, c),
                        (c, -c),
                        (-c, -c),
                    ]
                    .map(|(a, b)| Vec2::new(a, b))
                    .map(blocked)
                    .to_vec();
                    let (a, b) = (with.at(q.x, q.y)[0], without.at(q.x, q.y)[0]);
                    if b < 0.05 {
                        continue;
                    }
                    if around.iter().all(|x| !x) {
                        lit += 1;
                        if a < b * 0.97 {
                            bad += 1;
                        }
                    }
                    if around.iter().all(|x| *x) {
                        dark_px += 1;
                        if a > b * 0.03 {
                            leaks += 1;
                        }
                    }
                }
            }
            assert!(lit > 500 && dark_px > 50, "{k} {kind:?}: {lit} {dark_px}");
            assert!(bad as f32 <= lit as f32 * 0.001, "{k} {kind:?}: {bad} of {lit} lit points are dark");
            assert!(leaks as f32 <= dark_px as f32 * 0.02, "{k} {kind:?}: {leaks} of {dark_px} points leak");
        }
    }
}
fn p_empty() -> Project {
    Project::default()
}
/// Is there anything between a point and the light?
fn hits(r: &mut SceneRenderer, s: &Scene3D, p: &Project, from: Vec3, dir: Vec3, limit: f32) -> bool {
    let mut v = SceneView::new(p, s, Time::ZERO, (3, 3));
    v.camera = Some(ViewCamera {
        cam_to_world: glam::camera::rh::view::look_to_mat4(from, dir, dir.any_orthonormal_vector()).inverse(),
        fov: 5.0,
        near: 1e-4,
        far: 1e5,
    });
    r.pick(&v, Vec2::splat(1.5)).is_some_and(|h| h.distance < limit)
}
use ve_core::glam;

#[test]
fn background_backdrop_and_transparency() {
    let (mut r, p) = (SceneRenderer::new(gpu()), Project::default());
    let mut s = dark(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO);
    let v = |s: &Scene3D, r: &mut SceneRenderer, b: Option<&ve_gpu::GpuImage>| {
        let mut v = SceneView::new(&p, s, Time::ZERO, (64, 32));
        v.backdrop = b;
        shoot(r, &v, &mut Assets::default())
    };
    assert!(v(&s, &mut r, None).px.iter().all(|c| *c == [0.0; 4]));
    let photo = gpu().upload_rgba8(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255], true, false, "b");
    let x = v(&s, &mut r, Some(&photo));
    assert!(
        near(x.at(2.0, 10.0), [1.0, 0.0, 0.0, 1.0], 1e-3)
            && near(x.at(62.0, 10.0), [0.0, 0.0, 1.0, 1.0], 1e-3)
    );
    // See-through things mix in linear light and leave their own alpha.
    let id = s.add(shape(Shape::Screen, unlit([1.0, 1.0, 1.0, 0.25])).scaled(Vec3::splat(9.0)));
    assert!(near(v(&s, &mut r, None).at(30.0, 15.0), [0.25; 4], 2e-3));
    assert!(near(v(&s, &mut r, Some(&photo)).at(2.0, 10.0), [1.0, 0.25, 0.25, 1.0], 2e-3));
    // From back to front whatever the order in the list: a far opaque red one is covered by the near glass.
    s.add(
        shape(Shape::Screen, unlit([1.0, 0.0, 0.0, 0.5]))
            .at(Vec3::new(0.0, 0.0, -1.0))
            .scaled(Vec3::splat(9.0)),
    );
    assert!(near(
        v(&s, &mut r, None).at(30.0, 15.0),
        [0.25 + 0.75 * 0.5, 0.25, 0.25, 0.25 + 0.75 * 0.5],
        3e-3
    ));
    s.remove(id);
    s.environment.background = Some([0.2, 0.4, 0.6]);
    s.environment.tonemap = true;
    s.nodes.truncate(2);
    assert!(near(
        v(&s, &mut r, Some(&photo)).at(1.0, 1.0),
        [srgb_to_linear(0.2), srgb_to_linear(0.4), srgb_to_linear(0.6), 1.0],
        1e-3
    ));
}

#[test]
fn video_and_painted_textures() {
    let (mut r, mut p) = (SceneRenderer::new(gpu()), Project::default());
    let movie = media(&mut p, std::path::Path::new("x.mp4"), MediaKind::Video);
    let src = gpu().upload_rgba8(4, 4, &[10, 200, 90, 255].repeat(16), true, false, "v");
    // As video arrives: a working picture.
    let frame = gpu().target(4, 4, "v");
    let pipe = gpu().fullscreen_pipeline(
        "c",
        "@fragment fn f(i: VsOut) -> @location(0) vec4f { return textureSampleLevel(tex, smp, i.uv, 0.); }",
        "f",
        ve_gpu::WORK_FORMAT,
        None,
    );
    let mut e = gpu().device.create_command_encoder(&Default::default());
    gpu().fullscreen(&mut e, &pipe, &src.view, &frame.view, Default::default());
    gpu().queue.submit([e.finish()]);
    let mut a = Assets { video: Some(frame), ..Default::default() };
    let mut s = dark(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO);
    let m = Material {
        base_texture: Some(TextureRef::Video { media: movie, offset: Time::from_secs(2.0) }),
        ..unlit([1.0; 4])
    };
    let id = s.add(shape(Shape::Screen, m));
    let img = r.render(&SceneView::new(&p, &s, Time::from_secs(1.5), (64, 64)), &mut a);
    assert_eq!(&gpu().read_rgba8(&img).unwrap()[4 * (32 * 64 + 32)..][..4], &[10, 200, 90, 255]);
    assert!(a.asked.iter().all(|t| *t == Time::from_secs(3.5)) && !a.asked.is_empty());
    // Painting wins, ignores the base colour, and lets the background through where it is clear.
    let paint = gpu().upload_rgba8(
        64,
        1,
        &[[50, 60, 70, 255].repeat(32), [0u8; 4].repeat(32)].concat(),
        true,
        false,
        "p",
    );
    a.painted = Some(ve_gpu::PaintedMaps {
        base_color: Some(paint),
        metal_rough: None,
        normal: None,
        emissive: None,
    });
    s.node_mut(id).unwrap().kind = NodeKind::Shape {
        shape: Shape::Screen,
        material: Material { painted: Some(TextureId::new()), ..unlit([0.1, 0.2, 0.3, 1.0]) },
    };
    let img = r.render(&SceneView::new(&p, &s, Time::ZERO, (64, 64)), &mut a);
    let px = gpu().read_rgba8(&img).unwrap();
    assert_eq!(&px[4 * (32 * 64 + 12)..][..4], &[50, 60, 70, 255]);
    assert_eq!(px[4 * (32 * 64 + 52) + 3], 0);
}

#[test]
fn editor_overlay_marks_the_selection() {
    let (mut r, p) = (SceneRenderer::new(gpu()), Project::default());
    let mut s = dark(Vec3::new(0.0, 1.0, 4.0), Vec3::ZERO);
    let id = s.add(shape(Shape::Cube, unlit([0.0, 0.0, 1.0, 1.0])));
    let lamp = s.add(sun(1.0, UP).at(Vec3::new(-1.0, 0.8, 0.0)));
    let mut v = SceneView::new(&p, &s, Time::ZERO, (200, 200));
    let plain = shoot(&mut r, &v, &mut Assets::default());
    v.editor = Some(EditorOverlay { grid: true, selected: Some(id), show_helpers: true });
    let x = shoot(&mut r, &v, &mut Assets::default());
    // The outline is just outside of the cube, which keeps its colour.
    let orange = |c: [f32; 4]| c[0] > 0.5 && c[1] < 0.5 && c[2] < 0.3;
    assert_eq!(x.at(100.0, 100.0), plain.at(100.0, 100.0));
    let border = (0..200).filter(|i| orange(x.at(*i as f32, 100.0))).collect::<Vec<_>>();
    assert!(!border.is_empty() && border.iter().all(|i| plain.at(*i as f32, 100.0)[3] < 1.0), "{border:?}");
    assert!(x.px.iter().zip(&plain.px).filter(|(a, b)| a[3] > 0.02 && b[3] == 0.0).count() > 400, "no grid");
    // The light can be picked by its icon.
    let q = world_to_pixel(&v, Vec3::new(-1.0, 0.8, 0.0)).unwrap();
    assert_eq!(r.pick(&v, q).unwrap().node, lamp);
    assert_eq!(r.pick(&v, Vec2::new(100.0, 100.0)).unwrap().node, id);
}

/// Red in a normal map leans towards +u and green towards the top of the picture, on every kind of shape.
#[test]
fn normal_maps_lean_the_right_way() {
    let dir = tempfile::tempdir().unwrap();
    let (mut r, mut p) = (SceneRenderer::new(gpu()), Project::default());
    let mut map = |name: &str, c: [u8; 3]| {
        let f = dir.path().join(name);
        image::RgbImage::from_pixel(8, 8, image::Rgb(c)).save(&f).unwrap();
        media(&mut p, &f, MediaKind::Image)
    };
    // 45° to +u, and 45° to the top.
    let (u, v) = (map("u.png", [218, 128, 218]), map("v.png", [128, 218, 218]));
    for (k, scale) in [
        (Shape::Screen, Vec3::ONE),
        (Shape::Screen, Vec3::new(-1.0, 1.0, 1.0)),
        (Shape::Cube, Vec3::ONE),
        (Shape::Sphere, Vec3::ONE),
    ] {
        for (tex, across) in [(u, true), (v, false)] {
            let mut s = dark(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO);
            s.add(
                shape(k.clone(), Material { normal_texture: Some(TextureRef::Image(tex)), ..matte() })
                    .scaled(scale),
            );
            // Shines exactly along the leaned normal: from the right, or from above.
            let side = if across { scale.x } else { 1.0 };
            s.add(sun(
                1.0,
                if across { Vec3::new(0.0, 45.0 * side, 0.0) } else { Vec3::new(-45.0, 0.0, 0.0) },
            ));
            let got = shoot(&mut r, &SceneView::new(&p, &s, Time::ZERO, (65, 65)), &mut Assets::default())
                .at(32.0, 32.0)[0];
            assert!((got - 1.0).abs() < 0.06, "{k:?} {scale} across {across}: {got}");
        }
    }
}

/// The preview and the export must look the same.
#[test]
fn looks_the_same_at_any_size() {
    let (mut r, p) = (SceneRenderer::new(gpu()), Project::default());
    let mut s = dark(Vec3::new(1.0, 1.6, 4.0), Vec3::new(0.0, 0.4, 0.0));
    s.environment.intensity = 1.0.into();
    s.add(
        shape(Shape::Cube, Material { base_color: [0.8, 0.4, 0.2, 1.0].into(), ..Default::default() })
            .at(Vec3::new(-0.7, 0.5, 0.0)),
    );
    s.add(shape(Shape::Sphere, Material { metallic: 1.0.into(), ..matte() }).at(Vec3::new(0.6, 0.5, 0.2)));
    s.add(Node::new("suelo", NodeKind::ShadowCatcher { opacity: 0.8.into() }).scaled(Vec3::splat(8.0)));
    s.add(sun(1.0, Vec3::new(-50.0, 35.0, 0.0)));
    let (w, h) = (240usize, 136usize);
    let small =
        shoot(&mut r, &SceneView::new(&p, &s, Time::ZERO, (w as u32, h as u32)), &mut Assets::default());
    let big = shoot(
        &mut r,
        &SceneView::new(&p, &s, Time::ZERO, (w as u32 * 4, h as u32 * 4)),
        &mut Assets::default(),
    );
    let (mut sum, mut far) = (0.0, 0);
    for y in 0..h {
        for x in 0..w {
            for c in 0..4 {
                let m: f32 =
                    (0..16).map(|i| big.px[(y * 4 + i / 4) * w * 4 + x * 4 + i % 4][c]).sum::<f32>() / 16.0;
                let d = (m - small.px[y * w + x][c]).abs();
                sum += d;
                if d > 0.08 {
                    far += 1;
                }
            }
        }
    }
    let n = (w * h * 4) as f32;
    assert!(sum / n < 0.004 && far as f32 / n < 0.01, "{} {}", sum / n, far as f32 / n);
}

/// Odd values from a project never stop the program.
#[test]
fn strange_scenes_are_survived() {
    let (mut r, p) = (SceneRenderer::new(gpu()), Project::default());
    let mut s = dark(Vec3::ZERO, Vec3::ZERO);
    for v in [Vec3::ZERO, Vec3::splat(f32::NAN), Vec3::splat(1e30), Vec3::new(1.0, 0.0, 1.0)] {
        s.add(shape(Shape::Cube, matte()).scaled(v));
        s.add(shape(Shape::Torus, matte()).at(v));
    }
    for text in ["", " \n ", "😀\u{0}", "مرحبا"] {
        for depth in [0.0, -1.0, f32::NAN] {
            s.add(shape(Shape::Text { text: text.into(), depth }, matte()));
        }
    }
    for _ in 0..12 {
        s.add(sun(1.0, UP));
        s.add(Node::new("p", NodeKind::Light(Light { kind: LightKind::Point, ..Default::default() })));
    }
    s.environment.hdri = Some("/no/existe.hdr".into());
    s.environment.visible = true;
    let other = s.nodes.last().unwrap().id;
    let mut v = SceneView::new(&p, &s, Time::from_secs(-3.0), (0, 0));
    v.editor = Some(EditorOverlay { grid: true, selected: Some(other), show_helpers: true });
    for size in [(0, 0), (1, 1), (7, 300)] {
        v.size = size;
        r.render(&v, &mut Assets::default());
        r.pick(&v, Vec2::ZERO);
        r.pick(&v, Vec2::splat(f32::NAN));
    }
    let mut none = s.clone();
    none.nodes.clear();
    r.render(&SceneView::new(&p, &none, Time::ZERO, (8, 8)), &mut Assets::default());
}
