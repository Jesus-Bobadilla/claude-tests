//! Paints a cube and a sphere with layers, strokes, noise and all the channels, writes the maps and a small render of each
//! model, and measures how long a piece of stroke takes: `cargo run -p ve-paint --example muestra -- folder [size]`
use anyhow::{Context, Result};
use glam::{Vec2, Vec3, vec2, vec3};
use std::{f32::consts::TAU, path::Path, sync::Arc, time::Instant};
use ve_paint::*;

type Mesh = (Vec<Vec3>, Vec<Vec3>, Vec<Vec2>, Vec<u32>);

/// Six islands in a 3×2 grid.
fn cube() -> Mesh {
    let mut m: Mesh = Default::default();
    for (f, (n, u)) in [
        (Vec3::X, Vec3::NEG_Z),
        (Vec3::NEG_X, Vec3::Z),
        (Vec3::Y, Vec3::X),
        (Vec3::NEG_Y, Vec3::X),
        (Vec3::Z, Vec3::X),
        (Vec3::NEG_Z, Vec3::NEG_X),
    ]
    .into_iter()
    .enumerate()
    {
        let (up, i) = (n.cross(u), m.0.len() as u32);
        for (a, b) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            m.0.push(n * 0.5 + u * (a - 0.5) + up * (b - 0.5));
            m.1.push(n);
            m.2.push(
                (vec2((f % 3) as f32, (f / 3) as f32) + 0.03 + vec2(a, 1.0 - b) * 0.94) / vec2(3.0, 2.0),
            );
        }
        m.3.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
    }
    m
}
fn sphere(nu: u32, nv: u32) -> Mesh {
    let mut m: Mesh = Default::default();
    for j in 0..=nv {
        for i in 0..=nu {
            let uv = vec2(i as f32 / nu as f32, j as f32 / nv as f32);
            let (s, c) = (uv.x * TAU).sin_cos();
            let (r, y) = (uv.y * TAU / 2.0).sin_cos();
            let p = vec3(-c * r, y, s * r);
            m.0.push(p * 0.5);
            m.1.push(p);
            m.2.push(uv);
        }
    }
    for j in 0..nv {
        for i in 0..nu {
            let a = j * (nu + 1) + i;
            let b = a + nu + 1;
            m.3.extend([a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    m
}

/// Ray traced picture with the painted maps: one light, a bit of shine, no shadows.
fn render(doc: &mut PaintDoc, mesh: &Mesh, index: &MeshIndex, eye: Vec3, path: &Path) -> Result<()> {
    let (color, rough, metal, normal, glow) = (
        doc.composite_rgba(Channel::Color),
        doc.composite_rgba(Channel::Roughness),
        doc.composite_rgba(Channel::Metallic),
        doc.composite_normal(),
        doc.composite_rgba(Channel::Emission),
    );
    let size = doc.size();
    let (f, side) = (-eye.normalize(), 520);
    let (r, light) = (f.cross(Vec3::Y).normalize(), vec3(0.5, 0.8, 0.9).normalize());
    let u = r.cross(f);
    let shade = |x: f32, y: f32| -> Vec3 {
        let p = (vec2(x, y) / side as f32 - 0.5) * 0.62;
        let d = (f + r * p.x - u * p.y).normalize();
        let Some(h) = index.raycast(eye, d) else { return Vec3::splat(0.03) };
        let get = |img: &image::RgbaImage| {
            let q = h.uv * size as f32 - 0.5;
            let (i, t) = (q.floor().as_ivec2(), q - q.floor());
            let g = |a: i32, b: i32| {
                let p = img
                    .get_pixel(
                        (i.x + a).rem_euclid(size as i32) as u32,
                        (i.y + b).rem_euclid(size as i32) as u32,
                    )
                    .0;
                vec3(p[0] as f32, p[1] as f32, p[2] as f32) / 255.0
            };
            g(0, 0).lerp(g(1, 0), t.x).lerp(g(0, 1).lerp(g(1, 1), t.x), t.y)
        };
        let lin = |v: Vec3| v.to_array().map(ve_gpu::srgb_to_linear).into();
        let i = h.triangle as usize * 3;
        let [a, b, c] = [0, 1, 2].map(|k| mesh.3[i + k] as usize);
        let (e1, e2, d1, d2) =
            (mesh.0[b] - mesh.0[a], mesh.0[c] - mesh.0[a], mesh.2[b] - mesh.2[a], mesh.2[c] - mesh.2[a]);
        let det = d1.perp_dot(d2);
        let t = ((e1 * d2.y - e2 * d1.y) / det).normalize_or_zero();
        // v goes down in textures and +Y goes up.
        let bt = -((e2 * d1.x - e1 * d2.x) / det).normalize_or_zero();
        let m = get(&normal) * 2.0 - 1.0;
        let n = (t * m.x + bt * m.y + h.normal * m.z).normalize();
        let (base, ro, me): (Vec3, f32, f32) = (lin(get(&color)), get(&rough).x, get(&metal).x);
        let half = (light - d).normalize();
        let power = 2.0 / (ro * ro * ro * ro + 1e-3);
        let spec = (power + 2.0) / 8.0 * n.dot(half).max(0.0).powf(power) * n.dot(light).max(0.0);
        let sky = 0.25 + 0.2 * (d - n * 2.0 * d.dot(n)).y;
        base * (1.0 - me) * (n.dot(light).max(0.0) * 1.1 + 0.25)
            + Vec3::splat(0.04).lerp(base, me) * (spec.min(8.0) + sky * 1.5)
            + Vec3::from_array(lin(get(&glow)).into())
    };
    let img = image::RgbImage::from_fn(side, side, |x, y| {
        let c: Vec3 = [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)]
            .into_iter()
            .map(|(a, b)| shade(x as f32 + a, y as f32 + b).min(Vec3::ONE))
            .sum::<Vec3>()
            / 4.0;
        image::Rgb(c.to_array().map(|v| (ve_gpu::linear_to_srgb(v) * 255.0 + 0.5) as u8))
    });
    Ok(img.save(path)?)
}

fn stroke(
    doc: &mut PaintDoc,
    index: &MeshIndex,
    brush: &Brush,
    radius: f32,
    points: impl Iterator<Item = Vec3>,
) -> Result<()> {
    doc.begin_stroke(brush)?;
    // From outside towards the centre, as the pointer of a camera that turns around.
    for p in points {
        if let Some(h) = index.raycast(p.normalize() * 3.0, -p) {
            doc.stroke_to_3d(index, h, radius, 1.0)?;
        }
    }
    doc.end_stroke();
    Ok(())
}
fn c(r: u8, g: u8, b: u8) -> [f32; 4] {
    [r, g, b, 255].map(|v| v as f32 / 255.0)
}

fn paint(name: &str, mesh: &Mesh, out: &Path, size: u32) -> Result<()> {
    let t = Instant::now();
    let index = MeshIndex::new(size, &mesh.0, &mesh.1, &mesh.2, &mesh.3)?;
    println!("{name}: index of {} triangles in {:?}", index.triangle_count(), t.elapsed());
    let mut doc = PaintDoc::new(size);
    let first = doc.active_layer().context("no layer")?;
    // Painted metal, rusty where the noise says.
    doc.fill_layer(&PaintMaterial {
        roughness: Some(0.35),
        metallic: Some(0.0),
        ..PaintMaterial::color(c(48, 104, 140))
    })?;
    doc.rename_layer(first, "Pintura azul")?;
    let rust = Noise {
        scale: 5,
        octaves: 6,
        contrast: 7.0,
        balance: -0.25,
        seed: 4,
        low: PaintMaterial::default(),
        high: PaintMaterial {
            roughness: Some(0.9),
            metallic: Some(0.0),
            height: Some(0.42),
            ..PaintMaterial::color(c(122, 62, 30))
        },
        ..Noise::default()
    };
    doc.add_noise_layer(rust, Some(&index))?;
    let speckle = doc.add_noise_layer(
        Noise {
            kind: NoiseKind::Cells,
            scale: 40,
            octaves: 2,
            contrast: 2.0,
            low: PaintMaterial::color(c(60, 30, 16)),
            high: PaintMaterial::color(c(220, 130, 60)),
            ..Noise::default()
        },
        Some(&index),
    )?;
    doc.set_clip(speckle, true)?;
    doc.set_blend(speckle, BlendMode::SoftLight)?;
    doc.set_opacity(speckle, 0.8)?;
    // A gold band in relief that goes around the model and crosses the seams.
    doc.add_paint_layer();
    let gold = Brush {
        hardness: 0.8,
        material: PaintMaterial {
            roughness: Some(0.25),
            metallic: Some(1.0),
            height: Some(0.8),
            ..PaintMaterial::color(c(235, 180, 70))
        },
        ..Brush::default()
    };
    stroke(
        &mut doc,
        &index,
        &gold,
        0.045,
        (0..=48).map(|i| {
            let a = i as f32 * TAU / 48.0;
            vec3(a.sin(), 0.28 + 0.12 * (a * 3.0).sin(), a.cos())
        }),
    )?;
    // Soft translucent strokes, mirrored.
    doc.add_paint_layer();
    let soft = Brush {
        hardness: 0.0,
        opacity: 0.6,
        flow: 0.4,
        symmetry: Symmetry::X,
        material: PaintMaterial::color(c(240, 240, 230)),
        ..Brush::default()
    };
    stroke(
        &mut doc,
        &index,
        &soft,
        0.1,
        (0..20).map(|i| vec3(0.15 + i as f32 * 0.06, -0.55 + 0.2 * (i as f32 * 0.7).sin(), 1.0)),
    )?;
    // Glowing stars with a stamp.
    doc.add_paint_layer();
    let star =
        Stamp::from_image(&image::DynamicImage::ImageLuma8(image::GrayImage::from_fn(256, 256, |x, y| {
            let p = vec2(x as f32, y as f32) / 127.5 - 1.0;
            let edge = 0.62 + 0.3 * ((p.x.atan2(-p.y)) * 5.0).cos();
            image::Luma([((edge - p.length()) * 127.5 + 0.5).clamp(0.0, 1.0).mul_add(255.0, 0.0) as u8])
        })));
    let star = Brush {
        shape: BrushShape::Stamp(Arc::new(star)),
        material: PaintMaterial { emission: Some([0.2, 1.0, 0.5]), ..PaintMaterial::color(c(40, 200, 110)) },
        ..Brush::default()
    };
    for p in [vec3(0.0, -0.1, 1.0), vec3(1.0, -0.05, 0.3), vec3(0.2, 1.0, 0.25)] {
        stroke(&mut doc, &index, &star, 0.13, std::iter::once(p))?;
    }
    // Carved lines and a bite with the eraser, on the flat canvas.
    doc.set_active_layer(first);
    let groove = Brush {
        size: size as f32 / 100.0,
        hardness: 0.5,
        material: PaintMaterial { height: Some(0.1), ..PaintMaterial::color(c(20, 30, 40)) },
        ..Brush::default()
    };
    doc.begin_stroke(&groove)?;
    for i in 0..=40 {
        let a = i as f32 * 0.25;
        doc.stroke_to(StrokePoint::new(vec2(0.5, 0.75) + Vec2::from_angle(a) * (0.02 + a * 0.012)));
    }
    doc.end_stroke();

    let p = |s: &str| out.join(format!("{name}_{s}.png"));
    for ch in Channel::ALL {
        doc.export_png(ExportMap::Channel(ch), &p(&format!("{ch:?}").to_lowercase()))?;
    }
    doc.export_png(ExportMap::Normal, &p("normal"))?;
    doc.export_png(ExportMap::MetalRough, &p("metalrough"))?;
    render(&mut doc, mesh, &index, vec3(1.1, 0.8, 1.5), &p("view1"))?;
    render(&mut doc, mesh, &index, vec3(-1.3, 0.5, -1.2), &p("view2"))?;
    let (f, t) = (out.join(format!("{name}.{EXTENSION}")), Instant::now());
    doc.save(&f)?;
    let saved = t.elapsed();
    PaintDoc::load(&f)?;
    println!(
        "  {} layers, file of {} KB, saved in {saved:?}, loaded in {:?}",
        doc.layers().len(),
        std::fs::metadata(&f)?.len() / 1024,
        t.elapsed() - saved
    );

    // How long one pointer event takes: 100 texels brush, 30 texels further each time.
    let gpu = ve_gpu::Gpu::headless()?;
    let t = Instant::now();
    doc.maps(&gpu);
    println!("  first upload {:?}", t.elapsed());
    let t = Instant::now();
    doc.set_opacity(first, 0.9)?;
    doc.maps(&gpu);
    println!("  opacity of a whole layer {:?}", t.elapsed());
    for (what, material) in [
        ("colour", PaintMaterial::color(c(200, 30, 30))),
        (
            "5 channels",
            PaintMaterial {
                color: Some(c(200, 30, 30)),
                roughness: Some(0.1),
                metallic: Some(1.0),
                height: Some(0.9),
                emission: Some([0.1; 3]),
            },
        ),
    ] {
        for flat in [true, false] {
            doc.begin_stroke(&Brush { size: 100.0, material, ..Brush::default() })?;
            let (mut paint, mut maps) = (0.0, 0.0);
            let n = 30;
            for i in 0..=n {
                let t = Instant::now();
                let p = vec2(0.1, 0.4) + vec2(i as f32 * 30.0 / size as f32, 0.0);
                if flat {
                    doc.stroke_to(StrokePoint::new(p));
                } else if let Some(h) = index.surface_at(p) {
                    doc.stroke_to_3d(
                        &index,
                        h,
                        if name == "cube" { 150.0 } else { 160.0 } / size as f32,
                        1.0,
                    )?;
                }
                let a = t.elapsed().as_secs_f64();
                doc.maps(&gpu);
                if i > 0 {
                    paint += a;
                    maps += t.elapsed().as_secs_f64() - a;
                }
            }
            println!(
                "  {what}, {}: stroke {:.2} ms, composite and upload {:.2} ms",
                if flat { "flat" } else { "on the model" },
                paint * 1e3 / n as f64,
                maps * 1e3 / n as f64
            );
            doc.cancel_stroke();
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut a = std::env::args().skip(1);
    let out = a.next().context("usage: muestra folder [size]")?;
    let size = a.next().and_then(|s| s.parse().ok()).unwrap_or(1024);
    let out = Path::new(&out);
    std::fs::create_dir_all(out)?;
    paint("cube", &cube(), out, size)?;
    paint("sphere", &sphere(64, 32), out, size)
}
