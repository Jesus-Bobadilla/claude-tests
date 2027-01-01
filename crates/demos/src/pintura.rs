//! Textures of demo 2, painted with the same brushes, layers and undo steps the texture editor uses.
//! Each stage adds something to the one before, so the video can show the object while it is painted.
use crate::tres_d::Painted;
use anyhow::Result;
use std::path::Path;
use ve_core::{
    TextureId, TextureItem,
    glam::{Vec2, vec2},
};
use ve_paint::*;

const SIZE: u32 = 1024;
const TEAL: [f32; 4] = [0.07, 0.42, 0.47, 1.0];
const CREAM: [f32; 4] = [0.96, 0.89, 0.74, 1.0];

/// Smooth stroke through `n` points of a curve.
fn stroke(d: &mut PaintDoc, b: &Brush, n: usize, f: impl Fn(f32) -> (Vec2, f32)) -> Result<()> {
    d.begin_stroke(b)?;
    for i in 0..=n {
        let (uv, pressure) = f(i as f32 / n as f32);
        d.stroke_to(StrokePoint { uv, pressure });
    }
    d.end_stroke();
    Ok(())
}
fn circle(c: Vec2, r: f32, turns: f32) -> impl Fn(f32) -> (Vec2, f32) {
    move |t| (c + Vec2::from_angle(t * turns * std::f32::consts::TAU) * r, 1.0)
}

pub fn paint(dir: &Path) -> Result<Painted> {
    std::fs::create_dir_all(dir)?;
    let mut d = PaintDoc::new(SIZE);
    let mut stages = vec![];
    let mut keep = |d: &mut PaintDoc, name: &str| -> Result<()> {
        let path = dir.join(format!("pintura_{}.{EXTENSION}", stages.len() + 1));
        d.save(&path)?;
        // Shown flat in the video, next to the objects.
        d.export_png(ExportMap::Channel(Channel::Color), &path.with_extension("png"))?;
        stages.push(TextureItem { id: TextureId::new(), name: name.into(), size: SIZE, path });
        Ok(())
    };
    d.set_height_scale(0.045)?;

    // 1. Wooden base: a fill and two patterns.
    d.add_fill_layer(PaintMaterial {
        color: Some([0.50, 0.29, 0.16, 1.0]),
        roughness: Some(0.72),
        metallic: Some(0.0),
        height: Some(0.5),
        emission: None,
    });
    let wood = Noise {
        kind: NoiseKind::Ridges,
        scale: 5,
        octaves: 5,
        detail: 0.55,
        contrast: 1.7,
        balance: -0.1,
        seed: 7,
        low: PaintMaterial { color: Some([0.33, 0.17, 0.09, 1.0]), height: Some(0.40), ..Default::default() },
        high: PaintMaterial {
            color: Some([0.66, 0.41, 0.23, 1.0]),
            height: Some(0.56),
            ..Default::default()
        },
    };
    let l = d.add_noise_layer(wood, None)?;
    d.set_opacity(l, 0.8)?;
    keep(&mut d, "1 Base de madera")?;

    // 2. Broad brush strokes of teal, with the grain still showing.
    let l = d.add_paint_layer();
    d.rename_layer(l, "Esmalte")?;
    let broad = Brush {
        size: 150.0,
        hardness: 0.75,
        flow: 0.9,
        opacity: 0.94,
        jitter: 0.03,
        pressure_size: true,
        material: PaintMaterial {
            color: Some(TEAL),
            roughness: Some(0.28),
            height: Some(0.53),
            ..Default::default()
        },
        ..Default::default()
    };
    for i in 0..6 {
        let y = 0.11 + i as f32 * 0.156;
        stroke(&mut d, &broad, 60, |t| {
            let x = if i % 2 == 0 { t } else { 1.0 - t };
            (vec2(0.06 + x * 0.88, y + (t * 9.0 + i as f32).sin() * 0.008), 0.85 + 0.15 * (t * 5.0).cos())
        })?;
    }
    keep(&mut d, "2 Brochazos")?;

    // 3. Ornaments in cream with four-way symmetry.
    let l = d.add_paint_layer();
    d.rename_layer(l, "Adornos")?;
    let cream =
        PaintMaterial { color: Some(CREAM), roughness: Some(0.4), height: Some(0.6), ..Default::default() };
    let fine = Brush {
        size: 24.0,
        hardness: 0.85,
        pressure_size: true,
        symmetry: Symmetry::Both,
        material: cream,
        ..Default::default()
    };
    // Spirals in the corners and petals in the middle.
    stroke(&mut d, &fine, 160, |t| {
        let a = t * 2.3 * std::f32::consts::TAU;
        (vec2(0.25, 0.25) + Vec2::from_angle(a) * (0.012 + 0.10 * t), 0.4 + 0.6 * t)
    })?;
    for k in 0..3 {
        let a = (k as f32 * 45.0).to_radians();
        stroke(&mut d, &Brush { size: 42.0, ..fine.clone() }, 40, |t| {
            (
                vec2(0.5, 0.5)
                    + Vec2::from_angle(a) * (0.10 + 0.16 * t)
                    + Vec2::from_angle(a + 1.57) * 0.03 * (t * std::f32::consts::PI).sin(),
                (t * std::f32::consts::PI).sin().max(0.15),
            )
        })?;
    }
    for i in 0..9 {
        let x = 0.1 + i as f32 * 0.1;
        stroke(&mut d, &Brush { size: 20.0, symmetry: Symmetry::Y, ..fine.clone() }, 1, |_| {
            (vec2(x, 0.065), 1.0)
        })?;
    }
    keep(&mut d, "3 Adornos con simetría")?;

    // 4. Gold: metal and relief.
    let l = d.add_paint_layer();
    d.rename_layer(l, "Oro")?;
    let gold = PaintMaterial {
        color: Some([1.0, 0.78, 0.34, 1.0]),
        roughness: Some(0.2),
        metallic: Some(1.0),
        height: Some(0.86),
        emission: None,
    };
    let g = Brush { size: 30.0, hardness: 0.55, material: gold, ..Default::default() };
    stroke(&mut d, &Brush { size: 26.0, ..g.clone() }, 200, circle(vec2(0.5, 0.5), 0.30, 1.0))?;
    stroke(&mut d, &Brush { size: 18.0, ..g.clone() }, 120, circle(vec2(0.5, 0.5), 0.085, 1.0))?;
    let edge = Brush { size: 62.0, hardness: 0.8, shape: BrushShape::Square, ..g.clone() };
    stroke(&mut d, &Brush { symmetry: Symmetry::Y, ..edge.clone() }, 80, |t| (vec2(t, 0.018), 1.0))?;
    stroke(&mut d, &Brush { symmetry: Symmetry::X, ..edge }, 80, |t| (vec2(0.018, t), 1.0))?;
    for (x, y) in [(0.085, 0.13), (0.085, 0.87), (0.915, 0.13), (0.915, 0.87)] {
        stroke(&mut d, &Brush { size: 46.0, ..g.clone() }, 1, |_| (vec2(x, y), 1.0))?;
    }
    keep(&mut d, "4 Oro en relieve")?;

    // 5. Light of its own.
    let l = d.add_paint_layer();
    d.rename_layer(l, "Luz")?;
    let light = PaintMaterial {
        color: Some([0.2, 0.95, 1.0, 1.0]),
        emission: Some([0.15, 0.9, 1.0]),
        roughness: Some(0.3),
        ..Default::default()
    };
    let n = Brush { size: 15.0, hardness: 0.6, material: light, ..Default::default() };
    stroke(&mut d, &n, 260, |t| {
        let a = t * std::f32::consts::TAU;
        (vec2(0.5, 0.5) + Vec2::from_angle(a) * (0.385 + 0.022 * (a * 12.0).sin()), 1.0)
    })?;
    stroke(&mut d, &Brush { size: 64.0, hardness: 0.3, ..n }, 1, |_| (vec2(0.5, 0.5), 1.0))?;
    keep(&mut d, "5 Detalles que brillan")?;

    d.export_png(ExportMap::Normal, &dir.join("pintura_final_normal.png"))?;
    Ok(Painted { stages })
}
