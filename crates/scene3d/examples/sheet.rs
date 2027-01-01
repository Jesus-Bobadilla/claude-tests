//! Pictures to judge by eye: `cargo run -p ve-scene3d --example sheet -- <folder> [name]`.
use std::time::Instant;
use ve_core::{glam::Vec3, *};
use ve_gpu::{Gpu, GpuImage, PaintedMaps};
use ve_scene3d::*;

struct NoAssets;
impl SceneAssets for NoAssets {
    fn painted(&mut self, _: TextureId) -> Option<PaintedMaps> {
        None
    }
    fn video(&mut self, _: MediaId, _: Time) -> Option<GpuImage> {
        None
    }
}

fn mat(c: [f32; 3], metallic: f32, roughness: f32) -> Material {
    Material {
        base_color: [c[0], c[1], c[2], 1.0].into(),
        metallic: metallic.into(),
        roughness: roughness.into(),
        ..Default::default()
    }
}
fn shape(s: Shape, m: Material) -> Node {
    Node::new("", NodeKind::Shape { shape: s, material: m })
}
fn empty(cam: Vec3, look: Vec3, fov: f32) -> Scene3D {
    let mut s = Scene3D::new("x");
    s.nodes.clear();
    let target = s.add(Node::new("", NodeKind::Empty).at(look));
    let c = s.add(
        Node::new(
            "",
            NodeKind::Camera(Camera { fov: fov.into(), look_at: Some(target), ..Default::default() }),
        )
        .at(cam),
    );
    s.camera = Some(c);
    s
}
fn light(s: &mut Scene3D, l: Light, at: Vec3, rot: Vec3) {
    s.add(Node::new("", NodeKind::Light(l)).at(at).rotated(rot));
}

fn spheres() -> Scene3D {
    let mut s = empty(Vec3::new(0.0, 1.9, 9.0), Vec3::new(0.0, 1.5, 0.0), 32.0);
    s.environment.background = Some([0.16, 0.17, 0.19]);
    for (row, (c, m)) in [([0.85, 0.12, 0.08], 0.0), ([1.0, 0.78, 0.34], 1.0), ([0.95, 0.95, 0.96], 1.0)]
        .into_iter()
        .enumerate()
    {
        for i in 0..7 {
            s.add(shape(Shape::Sphere, mat(c, m, i as f32 / 6.0)).at(Vec3::new(
                i as f32 * 1.12 - 3.36,
                2.64 - row as f32 * 1.12,
                0.0,
            )));
        }
    }
    light(
        &mut s,
        Light { intensity: 0.8.into(), ..Default::default() },
        Vec3::ZERO,
        Vec3::new(-50.0, 35.0, 0.0),
    );
    s.add(
        shape(Shape::Plane, mat([0.45, 0.46, 0.48], 0.0, 0.35))
            .at(Vec3::new(0.0, -0.12, 0.0))
            .scaled(Vec3::splat(30.0)),
    );
    s
}
fn shapes() -> Scene3D {
    let mut s = empty(Vec3::new(0.4, 2.7, 6.6), Vec3::new(0.1, 0.42, 0.0), 30.0);
    s.environment.background = Some([0.78, 0.79, 0.81]);
    let list = [
        (Shape::Cube, mat([0.95, 0.35, 0.12], 0.0, 0.3)),
        (Shape::Sphere, mat([0.1, 0.45, 0.85], 0.0, 0.12)),
        (Shape::Cylinder, mat([0.98, 0.78, 0.15], 0.0, 0.5)),
        (Shape::Cone, mat([0.2, 0.7, 0.4], 0.0, 0.35)),
        (Shape::Torus, mat([1.0, 0.72, 0.62], 1.0, 0.22)),
        (Shape::Cube, mat([0.9, 0.9, 0.92], 1.0, 0.42)),
    ];
    for (i, (k, m)) in list.into_iter().enumerate() {
        let p = Vec3::new((i % 3) as f32 * 1.6 - 1.6, 0.5, if i < 3 { -0.9 } else { 0.8 });
        let (p, r) = if i == 4 {
            (p, Vec3::new(62.0, 20.0, 0.0))
        } else {
            (p, Vec3::new(0.0, 25.0 * i as f32 + 25.0, 0.0))
        };
        s.add(shape(k, m).at(p).rotated(r));
    }
    s.add(shape(Shape::Plane, mat([0.66, 0.67, 0.69], 0.0, 0.55)).scaled(Vec3::splat(60.0)));
    light(
        &mut s,
        Light { intensity: 1.1.into(), ..Default::default() },
        Vec3::ZERO,
        Vec3::new(-44.0, 52.0, 0.0),
    );
    s
}
fn title() -> Scene3D {
    let mut s = empty(Vec3::new(-1.6, 1.25, 7.2), Vec3::new(0.0, 0.5, 0.0), 35.0);
    let text = |t: &str, d| Shape::Text { text: t.into(), depth: d };
    s.add(
        shape(text("MONTAJE", 0.35), mat([1.0, 0.76, 0.33], 1.0, 0.24))
            .at(Vec3::new(0.0, 0.5, 0.0))
            .rotated(Vec3::new(0.0, -8.0, 0.0)),
    );
    s.add(
        shape(text("títulos 3D", 0.14), mat([0.96, 0.96, 0.97], 0.0, 0.35))
            .at(Vec3::new(-0.35, 0.165, 2.3))
            .rotated(Vec3::new(0.0, -8.0, 0.0))
            .scaled(Vec3::splat(0.33)),
    );
    s.add(Node::new("", NodeKind::ShadowCatcher { opacity: 0.75.into() }).scaled(Vec3::splat(14.0)));
    light(
        &mut s,
        Light { intensity: 1.1.into(), ..Default::default() },
        Vec3::ZERO,
        Vec3::new(-42.0, -38.0, 0.0),
    );
    s
}
fn spot() -> Scene3D {
    let mut s = empty(Vec3::new(2.6, 1.9, 5.4), Vec3::new(0.0, 0.6, 0.0), 36.0);
    s.environment.background = Some([0.015, 0.016, 0.02]);
    s.environment.intensity = 0.14.into();
    s.add(shape(Shape::Plane, mat([0.5, 0.49, 0.5], 0.0, 0.3)).scaled(Vec3::splat(20.0)));
    s.add(shape(Shape::Sphere, mat([0.9, 0.9, 0.92], 1.0, 0.18)).at(Vec3::new(-0.9, 0.5, 0.2)));
    s.add(
        shape(Shape::Cube, mat([0.8, 0.15, 0.1], 0.0, 0.35))
            .at(Vec3::new(0.35, 0.5, -0.5))
            .rotated(Vec3::new(0.0, 32.0, 0.0)),
    );
    s.add(shape(Shape::Torus, mat([0.15, 0.5, 0.9], 0.0, 0.25)).at(Vec3::new(1.0, 0.15, 0.9)));
    let mut glow = mat([0.0; 3], 0.0, 0.5);
    (glow.emissive, glow.emissive_strength) = ([0.35, 0.75, 1.0].into(), 2.0.into());
    s.add(shape(Shape::Cylinder, glow).at(Vec3::new(-2.0, 0.7, -1.3)).scaled(Vec3::new(0.06, 1.4, 0.06)));
    light(
        &mut s,
        Light {
            kind: LightKind::Spot,
            intensity: 34.0.into(),
            angle: 42.0,
            softness: 0.4,
            color: [1.0, 0.93, 0.82].into(),
            ..Default::default()
        },
        Vec3::new(-1.6, 3.6, 2.4),
        Vec3::new(-53.0, -34.0, 0.0),
    );
    light(
        &mut s,
        Light {
            kind: LightKind::Point,
            intensity: 3.0.into(),
            color: [0.4, 0.75, 1.0].into(),
            ..Default::default()
        },
        Vec3::new(-1.9, 1.1, -1.1),
        Vec3::ZERO,
    );
    s
}
fn glass() -> Scene3D {
    let mut s = shapes();
    s.environment.visible = true;
    for (i, n) in s.nodes.iter_mut().enumerate() {
        if let NodeKind::Shape { material, shape } = &mut n.kind
            && *shape != Shape::Plane
            && i % 2 == 0
        {
            material.base_color.base[3] = 0.35;
            material.double_sided = true;
            material.roughness = 0.08.into();
        }
    }
    s
}

/// Something like a sunset photo: sky, hills and ground.
fn photo(g: &Gpu, w: u32, h: u32) -> GpuImage {
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            let hill =
                0.35 - 0.05 * (u * 7.0).sin() - 0.03 * (u * 17.0 + 1.0).sin() - 0.01 * (u * 53.0).sin();
            let c = if v < hill {
                let k = v / 0.38;
                let sun = (-((u - 0.75).powi(2) * 9.0 + (v - 0.28).powi(2) * 30.0) * 3.0).exp();
                [0.36 + 0.5 * k + 0.3 * sun, 0.5 + 0.22 * k + 0.25 * sun, 0.72 - 0.05 * k + 0.1 * sun]
            } else if v < 0.4 {
                [0.24, 0.27, 0.25]
            } else {
                let k = (v - 0.4) / 0.6;
                let n = (((x * 7919) ^ (y * 104_729)) % 97) as f32 / 97.0 * 0.02;
                [0.50 + 0.14 * k + n, 0.46 + 0.13 * k + n, 0.41 + 0.11 * k + n]
            };
            px.extend(c.map(|c| (c.clamp(0.0, 1.0) * 255.0) as u8));
            px.push(255);
        }
    }
    g.upload_rgba8(w, h, &px, true, false, "photo")
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::path::PathBuf::from(args.first().map_or(".", |s| s));
    let only = args.get(1);
    let (w, h) = (1280, 720);
    let g = Gpu::headless()?;
    let t0 = Instant::now();
    let mut r = SceneRenderer::new(&g);
    println!("new: {:?}", t0.elapsed());
    let project = Project::default();
    let back = photo(&g, w, h);
    // How bright the studio leaves a white matte ball, without tone mapping.
    let mut ball = empty(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, 14.0);
    ball.environment.tonemap = false;
    ball.add(shape(Shape::Sphere, mat([1.0; 3], 0.0, 1.0)));
    let px = {
        let p = r.render(&SceneView::new(&project, &ball, Time::ZERO, (64, 64)), &mut NoAssets);
        g.read_f32(&p)?
    };
    for (n, x, y) in
        [("top", 32, 12), ("middle", 32, 32), ("bottom", 32, 51), ("left", 12, 32), ("right", 51, 32)]
    {
        println!("studio {n}: {:?}", &px[y * 64 + x][..3]);
    }
    let list = [
        ("spheres", spheres(), false, false),
        ("shapes", shapes(), false, false),
        ("title", title(), true, false),
        ("spot", spot(), false, false),
        ("glass", glass(), false, false),
        ("editor", spot(), false, true),
    ];
    for (name, scene, over, editor) in &list {
        if only.is_some_and(|o| o != name) {
            continue;
        }
        let mut v = SceneView::new(&project, scene, Time::ZERO, (w, h));
        if *over {
            v.backdrop = Some(&back);
        }
        if *editor {
            v.camera = Some(
                OrbitCamera {
                    target: Vec3::new(0.0, 0.5, 0.0),
                    distance: 9.0,
                    yaw: 35.0,
                    pitch: 22.0,
                    fov: 40.0,
                }
                .to_view(),
            );
            v.editor = Some(EditorOverlay {
                grid: true,
                selected: scene
                    .nodes
                    .iter()
                    .find(|n| matches!(n.kind, NodeKind::Shape { shape: Shape::Cube, .. }))
                    .map(|n| n.id),
                show_helpers: true,
            });
        }
        r.render(&v, &mut NoAssets);
        let t = Instant::now();
        let px = {
            let p = r.render(&v, &mut NoAssets);
            g.read_rgba8(&p)?
        };
        println!("{name}: {:?}", t.elapsed());
        image::save_buffer(dir.join(format!("{name}.png")), &px, w, h, image::ColorType::Rgba8)?;
    }
    Ok(())
}
