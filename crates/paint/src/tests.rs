use crate::{blend::*, composite::MapKind, doc::State, layer::*, stroke::*, tiles::*, *};
use glam::{Vec2, Vec3, Vec4, vec2, vec3};
use proptest::prelude::*;
use std::sync::Arc;

const S: u32 = 256;
const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];

fn brush(size: f32, hardness: f32, m: PaintMaterial) -> Brush {
    Brush { size, hardness, material: m, ..Brush::default() }
}
fn line(d: &mut PaintDoc, b: &Brush, pts: &[Vec2]) {
    d.begin_stroke(b).unwrap();
    for p in pts {
        d.stroke_to(StrokePoint::new(*p));
    }
    d.end_stroke();
}
/// Value in the active layer, premultiplied.
fn px(d: &PaintDoc, ch: Channel, x: u32, y: u32) -> Vec4 {
    d.layer(d.active_layer().unwrap()).unwrap().planes[ch as usize]
        .as_ref()
        .map_or(Vec4::ZERO, |p| p.get(x, y))
}
fn alpha(d: &PaintDoc, x: u32, y: u32) -> f32 {
    px(d, Channel::Color, x, y).w
}
fn near(a: f32, b: f32, tol: f32) {
    assert!((a - b).abs() <= tol, "{a} != {b}");
}
fn clear() -> PaintMaterial {
    PaintMaterial::color([0.0; 4])
}

// ---- Meshes

type Mesh = (Vec<Vec3>, Vec<Vec3>, Vec<Vec2>, Vec<u32>);
/// Faces +X -X +Y -Y +Z -Z. With `atlas` each one has its own island in a 3×2 grid with margins; without, all share the whole texture.
pub fn cube(size: Vec3, atlas: bool) -> Mesh {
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
        let up = n.cross(u);
        let i = m.0.len() as u32;
        for (a, b) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            m.0.push((n * 0.5 + u * (a - 0.5) + up * (b - 0.5)) * size);
            m.1.push(n);
            let uv = vec2(a, 1.0 - b);
            m.2.push(if atlas { (vec2((f % 3) as f32, (f / 3) as f32) + 0.1 + uv * 0.8) / 3.0 } else { uv });
        }
        m.3.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
    }
    m
}
fn index_of(m: &Mesh, size: u32) -> MeshIndex {
    MeshIndex::new(size, &m.0, &m.1, &m.2, &m.3).unwrap()
}
fn texel_of(uv: Vec2) -> (u32, u32) {
    let p = uv * S as f32;
    (p.x as u32, p.y as u32)
}

// ---- Brush

#[test]
fn dab_profile_follows_hardness() {
    for h in [0.0, 0.5, 1.0] {
        let mut d = PaintDoc::new(S);
        // Centre on the middle of texel (128, 128).
        line(&mut d, &brush(100.0, h, PaintMaterial::color(RED)), &[Vec2::splat(128.5 / 256.0)]);
        for r in 0..60u32 {
            let want = if h == 1.0 {
                if r < 50 {
                    1.0
                } else if r == 50 {
                    0.5
                } else {
                    0.0
                }
            } else {
                let t = ((r as f32 - h * 50.0) / (50.5 - h * 50.0)).clamp(0.0, 1.0);
                1.0 - t * t * (3.0 - 2.0 * t)
            };
            for (x, y) in [(128 + r, 128), (128 - r, 128), (128, 128 + r)] {
                near(alpha(&d, x, y), want, 2e-5);
            }
        }
    }
    // Small brushes still cover about their area.
    for s in [1.0f32, 2.0, 3.0] {
        let mut d = PaintDoc::new(S);
        line(&mut d, &brush(s, 1.0, PaintMaterial::color(RED)), &[Vec2::splat(100.5 / 256.0)]);
        let sum: f32 =
            (90..110).flat_map(|y| (90..110).map(move |x| (x, y))).map(|(x, y)| alpha(&d, x, y)).sum();
        near(sum, std::f32::consts::PI * s * s / 4.0, 0.35 * s);
    }
}

#[test]
fn opacity_caps_a_stroke_and_flow_adds_up() {
    let mut d = PaintDoc::new(S);
    let b = Brush { opacity: 0.4, flow: 0.5, ..brush(40.0, 1.0, PaintMaterial::color(RED)) };
    line(&mut d, &b, &[vec2(0.2, 0.5), vec2(0.8, 0.5), vec2(0.2, 0.5), vec2(0.8, 0.5)]);
    near(alpha(&d, 128, 128), 0.4, 1e-3);
    line(&mut d, &b, &[vec2(0.2, 0.5), vec2(0.8, 0.5), vec2(0.2, 0.5)]);
    near(alpha(&d, 128, 128), 0.64, 2e-3);
    // Separate dabs of one stroke: 1 - (1 - flow)^n.
    let mut d = PaintDoc::new(S);
    d.begin_stroke(&Brush { flow: 0.3, ..brush(40.0, 1.0, PaintMaterial::color(RED)) }).unwrap();
    for n in 1..5 {
        d.stroke_to(StrokePoint::new(Vec2::splat(0.5)));
        d.lift();
        near(alpha(&d, 128, 128), 1.0 - 0.7f32.powi(n), 2e-5);
    }
}

#[test]
fn lines_have_no_beads_and_curves_are_round() {
    let mut d = PaintDoc::new(S);
    line(
        &mut d,
        &Brush { flow: 0.1, spacing: 0.05, ..brush(40.0, 0.3, PaintMaterial::color(RED)) },
        &[vec2(0.1, 0.5), vec2(0.35, 0.5), vec2(0.9, 0.5)],
    );
    for y in [128, 138, 144] {
        let v: Vec<f32> = (70..190).map(|x| alpha(&d, x, y)).collect();
        let (lo, hi) = v.iter().fold((9f32, 0f32), |(a, b), v| (a.min(*v), b.max(*v)));
        assert!(hi > 0.0 && hi - lo < 0.006, "{lo} {hi}");
    }
    // A circle given by 12 points: the path stays close to it, not to the polygon (which is 3.4% inside).
    let mut d = PaintDoc::new(S);
    let pts: Vec<Vec2> = (0..=14)
        .map(|i| Vec2::splat(0.5) + Vec2::from_angle(i as f32 * std::f32::consts::TAU / 12.0) * 0.35)
        .collect();
    line(&mut d, &brush(4.0, 1.0, PaintMaterial::color(RED)), &pts);
    for y in 0..S {
        for x in 0..S {
            if alpha(&d, x, y) > 0.5 {
                let a = (vec2(x as f32, y as f32) + 0.5 - 128.0).to_angle().rem_euclid(std::f32::consts::TAU);
                let r = (vec2(x as f32, y as f32) + 0.5 - 128.0).length();
                // The first segment has no direction to start from.
                if a > 0.6 {
                    assert!((r - 89.6).abs() < 2.0 + 0.02 * 89.6, "{x} {y} {r}");
                }
            }
        }
    }
}

#[test]
fn erasing_and_repainting_leaves_no_fringe() {
    let mut d = PaintDoc::new(S);
    d.set_background(clear()).unwrap();
    let soft = brush(120.0, 0.0, PaintMaterial::color([0.9, 0.6, 0.2, 1.0]));
    line(&mut d, &soft, &[Vec2::splat(0.5)]);
    line(&mut d, &Brush { tool: Tool::Erase, opacity: 0.5, ..soft.clone() }, &[vec2(0.5, 0.4)]);
    line(&mut d, &soft, &[vec2(0.6, 0.5)]);
    let img = d.composite_rgba(Channel::Color);
    for p in img.pixels().filter(|p| p.0[3] > 0) {
        for (c, w) in [(0, 230), (1, 153), (2, 51)] {
            assert!(p.0[c].abs_diff(w) <= if p.0[3] < 4 { 4 } else { 1 }, "{p:?}");
        }
    }
    assert!(img.pixels().any(|p| p.0[3] > 0 && p.0[3] < 30));
    // The transparent texels next to the paint have its colour too.
    let edge =
        (1..255).find(|x| img.get_pixel(*x, 128).0[3] == 0 && img.get_pixel(x + 1, 128).0[3] > 0).unwrap();
    assert_eq!(&img.get_pixel(edge, 128).0[..3], &img.get_pixel(edge + 1, 128).0[..3]);
    // Erasing everything gives back an empty layer.
    line(
        &mut d,
        &Brush { tool: Tool::Erase, ..brush(600.0, 1.0, PaintMaterial::default()) },
        &[Vec2::splat(0.5)],
    );
    assert_eq!(d.layer(d.active_layer().unwrap()).unwrap().channels(), Channels::NONE);
}

#[test]
fn symmetry_mirrors() {
    for (s, fx, fy) in [(Symmetry::X, true, false), (Symmetry::Y, false, true), (Symmetry::Both, true, true)]
    {
        let mut d = PaintDoc::new(S);
        let stamp =
            Stamp::from_image(&image::DynamicImage::ImageLuma8(image::GrayImage::from_fn(16, 16, |x, y| {
                image::Luma([if x < 8 && y < 4 { 255 } else { 60 }])
            })));
        line(
            &mut d,
            &Brush {
                symmetry: s,
                flow: 0.5,
                angle: 20.0,
                shape: BrushShape::Stamp(Arc::new(stamp)),
                ..brush(50.0, 0.5, PaintMaterial::color(RED))
            },
            &[vec2(0.2, 0.3), vec2(0.4, 0.45)],
        );
        let mut painted = 0;
        for y in 0..S {
            for x in 0..S {
                let a = alpha(&d, x, y);
                painted += (a > 0.1) as u32;
                if fx {
                    near(a, alpha(&d, S - 1 - x, y), 1e-3);
                }
                if fy {
                    near(a, alpha(&d, x, S - 1 - y), 1e-3);
                }
            }
        }
        assert!(painted > 3000);
    }
}

#[test]
fn wrapped_strokes_cross_the_border() {
    let mut d = PaintDoc::new(S);
    line(&mut d, &Brush { wrap: true, ..brush(40.0, 1.0, PaintMaterial::color(RED)) }, &[vec2(0.0, 0.0)]);
    for (x, y) in [(2, 2), (253, 2), (2, 253), (253, 253)] {
        near(alpha(&d, x, y), 1.0, 0.0);
    }
}

#[test]
fn clone_smudge_and_blur() {
    let mut d = PaintDoc::new(S);
    line(
        &mut d,
        &brush(
            30.0,
            1.0,
            PaintMaterial { roughness: Some(0.2), ..PaintMaterial::color([0.2, 0.7, 0.3, 1.0]) },
        ),
        &[vec2(0.25, 0.25)],
    );
    line(
        &mut d,
        &Brush { tool: Tool::Clone { source: vec2(0.25, 0.25) }, ..brush(80.0, 1.0, clear()) },
        &[vec2(0.75, 0.625)],
    );
    for dy in -20i32..20 {
        for dx in -20i32..20 {
            for ch in [Channel::Color, Channel::Roughness] {
                assert_eq!(
                    px(&d, ch, (192 + dx) as u32, (160 + dy) as u32),
                    px(&d, ch, (64 + dx) as u32, (64 + dy) as u32)
                );
            }
        }
    }
    // Black | white border: blur makes it a ramp and keeps the mean; smudge drags white over black.
    let mut d = PaintDoc::new(S);
    d.fill_layer(&PaintMaterial::color([0.0, 0.0, 0.0, 1.0])).unwrap();
    d.gradient(&Gradient {
        kind: GradientKind::Linear,
        from: vec2(0.0, 0.0),
        to: vec2(1.0, 0.0),
        stops: vec![(0.5, PaintMaterial::color([0.0, 0.0, 0.0, 1.0])), (0.5, PaintMaterial::color([1.0; 4]))],
    })
    .unwrap();
    assert_eq!((px(&d, Channel::Color, 127, 9).x, px(&d, Channel::Color, 128, 9).x), (0.0, 1.0));
    line(&mut d, &Brush { tool: Tool::Blur, ..brush(100.0, 1.0, clear()) }, &[vec2(0.5, 0.5)]);
    let row: Vec<Vec4> = (80..176).map(|x| px(&d, Channel::Color, x, 128)).collect();
    assert!(row.windows(2).all(|w| w[1].x >= w[0].x - 1e-4) && row.iter().all(|v| v.w == 1.0));
    near(row[47].x, 0.5, 0.06);
    near(row.iter().map(|v| v.x).sum::<f32>(), 48.0, 0.01);
    assert!(d.undo());
    let d0 = d.state.clone();
    line(
        &mut d,
        &Brush { tool: Tool::Smudge, opacity: 0.9, ..brush(40.0, 0.5, clear()) },
        &[vec2(0.6, 0.5), vec2(0.4, 0.5)],
    );
    assert!(px(&d, Channel::Color, 118, 128).x > 0.5, "{}", px(&d, Channel::Color, 118, 128));
    assert!(px(&d, Channel::Color, 118, 60).x == 0.0);
    // It lets go little by little, sooner with less opacity: texels where a third of the white is left, 128 of black ahead.
    let drag = |opacity| {
        let mut d = PaintDoc::new(S);
        d.state = d0.clone();
        line(
            &mut d,
            &Brush { tool: Tool::Smudge, opacity, ..brush(40.0, 0.5, clear()) },
            &[vec2(0.6, 0.5), vec2(0.1, 0.5)],
        );
        (30..128).filter(|x| px(&d, Channel::Color, *x, 128).x > 0.37).count()
    };
    let v = [0.1, 0.5, 0.8, 1.0].map(drag);
    assert!(v[0] < 15 && (15..60).contains(&v[1]) && v[1] + 15 < v[2] && v[3] == 98, "{v:?}");
}

// ---- Compositing

#[test]
fn blend_modes_match_their_formulas() {
    // Worked out by hand for b = 0.25, s = 0.8 and b = 0.6, s = 0.3.
    let want = [
        (BlendMode::Normal, 0.8, 0.3),
        (BlendMode::Multiply, 0.2, 0.18),
        (BlendMode::Screen, 0.85, 0.72),
        (BlendMode::Overlay, 0.4, 0.44),
        (BlendMode::SoftLight, 0.25 + 0.6 * (0.5 - 0.25), 0.6 - 0.4 * 0.6 * 0.4),
        (BlendMode::Add, 1.0, 0.9),
        (BlendMode::Subtract, 0.0, 0.3),
        (BlendMode::Darken, 0.25, 0.3),
        (BlendMode::Lighten, 0.8, 0.6),
        (BlendMode::Difference, 0.55, 0.3),
        (BlendMode::ColorDodge, 1.0, 0.6 / 0.7),
        (BlendMode::ColorBurn, 1.0 - 0.75 / 0.8, 0.0),
    ];
    assert_eq!(want.len(), BlendMode::ALL.len());
    for (m, a, b) in want {
        for (below, above, w) in [(0.25, 0.8, a), (0.6, 0.3, b)] {
            near(blend_channel(m, below, above), w, 1e-6);
            let mut d = PaintDoc::new(S);
            d.fill_layer(&PaintMaterial::color([below, below, below, 1.0])).unwrap();
            let id = d.add_fill_layer(PaintMaterial {
                metallic: Some(1.0),
                ..PaintMaterial::color([above, 1.0, 0.0, 1.0])
            });
            d.set_blend(id, m).unwrap();
            d.set_opacity(id, 0.5).unwrap();
            let p = d.composite_rgba(Channel::Color).get_pixel(7, 200).0;
            near(p[0] as f32 / 255.0, (below + w) / 2.0, 0.5 / 255.0 + 1e-4);
            near(p[1] as f32 / 255.0, (below + blend_channel(m, below, 1.0)) / 2.0, 0.5 / 255.0 + 1e-4);
        }
        // Nothing below: any mode shows the layer as it is. Nothing above: no change.
        let (b, s) = (Vec4::new(0.1, 0.2, 0.3, 0.5), Vec4::new(0.2, 0.1, 0.0, 0.4));
        assert!(over(m, Vec4::ZERO, s).abs_diff_eq(s, 1e-6) && over(m, b, Vec4::ZERO).abs_diff_eq(b, 1e-6));
        assert!(over(m, b, s).w - 0.7 < 1e-6 && atop(m, b, s).w == 0.5);
    }
}

#[test]
fn clipping_follows_the_layer_below() {
    let mut d = PaintDoc::new(S);
    d.set_background(clear()).unwrap();
    line(&mut d, &brush(100.0, 0.0, PaintMaterial::color([0.0, 0.0, 1.0, 1.0])), &[Vec2::splat(0.5)]);
    let base = d.composite_rgba(Channel::Color);
    let top = d.add_fill_layer(PaintMaterial { metallic: Some(1.0), ..PaintMaterial::color(RED) });
    d.set_clip(top, true).unwrap();
    let (c, m) = (d.composite_rgba(Channel::Color), d.composite_rgba(Channel::Metallic));
    for (x, y) in [(128, 128), (150, 128), (165, 140), (10, 10)] {
        let (c, b) = (c.get_pixel(x, y).0, base.get_pixel(x, y).0);
        assert_eq!(c[3], b[3]);
        if c[3] > 0 {
            assert_eq!(&c[..3], &[255, 0, 0]);
        }
        // The base has no metal, but it says where the clipped layer shows.
        assert!(m.get_pixel(x, y).0[0].abs_diff(b[3]) <= 1);
    }
    let before = d.composite_rgba(Channel::Color);
    d.merge_down(top).unwrap();
    assert_eq!(d.layers().len(), 1);
    assert!(
        before
            .pixels()
            .zip(d.composite_rgba(Channel::Color).pixels())
            .all(|(a, b)| a.0[3] == 0 || a.0.iter().zip(b.0).all(|(a, b)| a.abs_diff(b) <= 1))
    );
    assert!(
        m.pixels()
            .zip(d.composite_rgba(Channel::Metallic).pixels())
            .all(|(a, b)| a.0[0].abs_diff(b.0[0]) <= 1)
    );
}

#[test]
fn merging_keeps_the_picture() {
    let mut d = PaintDoc::new(S);
    d.set_background(clear()).unwrap();
    line(
        &mut d,
        &brush(100.0, 0.2, PaintMaterial { height: Some(0.8), ..PaintMaterial::color(RED) }),
        &[vec2(0.3, 0.5), vec2(0.6, 0.5)],
    );
    let low = d.active_layer().unwrap();
    d.set_opacity(low, 0.7).unwrap();
    let top = d
        .add_noise_layer(
            Noise {
                low: clear(),
                high: PaintMaterial { roughness: Some(0.1), ..PaintMaterial::color([0.1, 0.9, 0.4, 0.8]) },
                ..Noise::default()
            },
            None,
        )
        .unwrap();
    d.set_opacity(top, 0.6).unwrap();
    let before = [Channel::Color, Channel::Roughness, Channel::Height].map(|c| d.composite_rgba(c));
    d.merge_down(top).unwrap();
    assert_eq!(d.layers().map(|l| l.id).collect::<Vec<_>>(), [low]);
    for (a, c) in before.iter().zip([Channel::Color, Channel::Roughness, Channel::Height]) {
        for (a, b) in a.pixels().zip(d.composite_rgba(c).pixels()) {
            if a.0[3] > 8 {
                assert!(a.0.iter().zip(b.0).all(|(a, b)| a.abs_diff(b) <= 2), "{a:?} {b:?}");
            }
        }
    }
}

#[test]
fn relief_points_the_right_way() {
    let mut d = PaintDoc::new(S);
    line(
        &mut d,
        &brush(120.0, 0.0, PaintMaterial { height: Some(1.0), ..PaintMaterial::default() }),
        &[Vec2::splat(0.5)],
    );
    d.set_height_scale(0.1).unwrap();
    let n = d.composite_normal();
    let at = |x, y| n.get_pixel(x, y).0;
    assert!(at(98, 128)[0] < 110 && at(158, 128)[0] > 145, "left {:?} right {:?}", at(98, 128), at(158, 128));
    // Top of the bump: up is +Y, green above the middle.
    assert!(at(128, 98)[1] > 145 && at(128, 158)[1] < 110);
    assert_eq!((at(5, 5), at(128, 128)[2]), ([128, 128, 255, 255], 255));
    // Slope against the profile: 1 - smoothstep has slope 1.5/r in the middle, height 0.5 over the surface.
    let slope = 0.5 * 1.5 / 60.5 * 0.1 * 256.0;
    let v = at(128 - 30, 128).map(|v| v as f32 / 127.5 - 1.0);
    near(-v[0] / v[2], slope, 0.01);
    // A bump on the border: its other half only counts if the texture repeats.
    let mut d = PaintDoc::new(S);
    line(
        &mut d,
        &Brush {
            wrap: true,
            ..brush(120.0, 0.0, PaintMaterial { height: Some(1.0), ..PaintMaterial::default() })
        },
        &[vec2(0.0, 0.5)],
    );
    near(d.composite_normal().get_pixel(0, 128).0[0] as f32, 128.0, 1.0);
    near(d.composite_normal().get_pixel(255, 128).0[0] as f32, 127.0, 1.0);
    d.set_wraps(false).unwrap();
    assert!(d.composite_normal().get_pixel(3, 128).0[0] > 128);
}

// ---- 3D

#[test]
fn strokes_cross_uv_seams() {
    let m = index_of(&cube(Vec3::ONE, true), S);
    for (hard, flow) in [(0.0, 1.0), (1.0, 1.0), (0.5, 0.3)] {
        let mut d = PaintDoc::new(S);
        d.begin_stroke(&Brush { flow, ..brush(0.0, hard, PaintMaterial::color(RED)) }).unwrap();
        // On +Z, along the edge with +X, just on it.
        for y in [-0.2, 0.2] {
            let h = m.nearest(vec3(0.5, y, 0.5), Vec3::ZERO, 0.1).unwrap();
            d.stroke_to_3d(&m, HitPoint { normal: Vec3::Z, ..h }, 0.25, 1.0).unwrap();
        }
        d.end_stroke();
        let mut seen = 0;
        for i in 0..24 {
            let t = (i as f32 + 0.5) / 24.0 * 0.3;
            let a = m.nearest(vec3(0.5 - t, 0.0, 0.5), Vec3::Z, 0.01).unwrap();
            let b = m.nearest(vec3(0.5, 0.0, 0.5 - t), Vec3::X, 0.01).unwrap();
            assert!(a.normal == Vec3::Z && b.normal == Vec3::X && a.uv.distance(b.uv) > 0.05);
            let read = |h: &HitPoint| {
                // Bilinear, as the 3D view will see it.
                let p = h.uv * S as f32 - 0.5;
                let (x, y, f) = (p.x as u32, p.y as u32, p - p.floor());
                let g = |x, y| alpha(&d, x, y);
                (g(x, y) * (1.0 - f.x) + g(x + 1, y) * f.x) * (1.0 - f.y)
                    + (g(x, y + 1) * (1.0 - f.x) + g(x + 1, y + 1) * f.x) * f.y
            };
            // One texel is 1/68 of the side: with a hard brush the border may fall differently.
            near(read(&a), read(&b), if hard == 1.0 && (t - 0.25).abs() < 0.03 { 1.0 } else { 0.03 });
            seen += (read(&a) > 0.3) as u32;
        }
        assert!(seen >= 8, "{seen}");
    }
}

#[test]
fn stroke_follows_the_surface_around_a_corner() {
    let m = index_of(&cube(Vec3::ONE, true), S);
    let mut d = PaintDoc::new(S);
    d.begin_stroke(&brush(0.0, 1.0, PaintMaterial::color(RED))).unwrap();
    // One point on each face: the straight path goes through the inside of the cube.
    for p in [vec3(0.0, 0.0, 0.5), vec3(0.5, 0.0, 0.0)] {
        let h = m.nearest(p, Vec3::ZERO, 0.01).unwrap();
        d.stroke_to_3d(&m, h, 0.1, 1.0).unwrap();
    }
    d.end_stroke();
    for t in 0..10 {
        let t = t as f32 / 20.0;
        for p in [vec3(t, 0.0, 0.5), vec3(0.5, 0.0, t)] {
            let (x, y) = texel_of(m.nearest(p, Vec3::ZERO, 0.01).unwrap().uv);
            assert!(alpha(&d, x, y) > 0.95, "{p}");
        }
    }
}

#[test]
fn thin_walls_do_not_bleed() {
    let m = index_of(&cube(vec3(1.0, 1.0, 0.01), true), S);
    let mut d = PaintDoc::new(S);
    d.begin_stroke(&brush(0.0, 0.5, PaintMaterial::color(RED))).unwrap();
    let front = m.raycast(vec3(0.1, 0.1, 5.0), Vec3::NEG_Z).unwrap();
    assert_eq!(front.normal, Vec3::Z);
    d.stroke_to_3d(&m, front, 0.2, 1.0).unwrap();
    d.end_stroke();
    let back = m.raycast(vec3(0.1, 0.1, -5.0), Vec3::Z).unwrap();
    assert_eq!(back.normal, Vec3::NEG_Z);
    let ((x, y), (a, b)) = (texel_of(front.uv), texel_of(back.uv));
    assert!(alpha(&d, x, y) > 0.99);
    for j in -10i32..10 {
        for i in -10i32..10 {
            assert_eq!(alpha(&d, (a as i32 + i) as u32, (b as i32 + j) as u32), 0.0);
        }
    }
}

#[test]
fn shared_uvs_receive_paint_from_every_face() {
    let m = index_of(&cube(Vec3::ONE, false), S);
    for dir in [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z] {
        let mut d = PaintDoc::new(S);
        let h = m.raycast(dir * 3.0 + vec3(0.11, 0.12, 0.13) * (Vec3::ONE - dir.abs()), -dir).unwrap();
        d.begin_stroke(&Brush { flow: 0.5, ..brush(0.0, 1.0, PaintMaterial::color(RED)) }).unwrap();
        d.stroke_to_3d(&m, h, 0.1, 1.0).unwrap();
        d.end_stroke();
        let (x, y) = texel_of(h.uv);
        near(alpha(&d, x, y), 0.5, 1e-4);
        let n: u32 = (0..S * S).map(|i| (alpha(&d, i % S, i / S) > 0.25) as u32).sum();
        near(n as f32, std::f32::consts::PI * 25.6 * 25.6, 60.0);
    }
}

#[test]
fn padding_surrounds_islands() {
    let c = cube(Vec3::ONE, true);
    let m = index_of(&c, S);
    let mut d = PaintDoc::new(S);
    let h = m.raycast(Vec3::Z * 3.0, Vec3::NEG_Z).unwrap();
    d.fill_island(&m, h.triangle, &PaintMaterial::color(RED)).unwrap();
    // Face +Z: column 1, row 1 of the grid. Its texels and 8 more around.
    let (lo, hi) = ((vec2(1.0, 1.0) + 0.1) / 3.0 * 256.0, (vec2(1.0, 1.0) + 0.9) / 3.0 * 256.0);
    for y in 0..S {
        for x in 0..S {
            let p = vec2(x as f32, y as f32) + 0.5;
            let out = (lo - p).max(p - hi).max_element();
            if out < PADDING as f32 - 0.5 {
                assert_eq!(alpha(&d, x, y), 1.0, "{x} {y}");
            } else if out > PADDING as f32 + 0.5 {
                assert_eq!(alpha(&d, x, y), 0.0, "{x} {y}");
            }
        }
    }
    // Third mip level inside the face: still pure red, no background comes in.
    d.composite_rgba(Channel::Color);
    let l3 = &d.cache.maps[MapKind::Color as usize].as_ref().unwrap().levels[3];
    let (a, b) = ((lo / 8.0).floor().as_uvec2(), (hi / 8.0).floor().as_uvec2());
    for y in a.y..=b.y {
        for x in a.x..=b.x {
            assert_eq!(l3[(y * 32 + x) as usize], [255, 0, 0, 255]);
        }
    }
    assert_eq!(m.uv_lines().len(), 6 * 5);
    assert_eq!(uv_lines(&c.2, &c.3), m.uv_lines());
}

#[test]
fn bad_meshes_are_refused_or_survive() {
    let (p, n, uv, i) = cube(Vec3::ONE, true);
    assert!(MeshIndex::new(S, &p, &n, &[], &i).is_err());
    assert!(MeshIndex::new(S, &p, &n, &uv, &[0, 1, 99]).is_err());
    assert!(MeshIndex::new(S, &p, &n, &vec![Vec2::NAN; uv.len()], &i).is_err());
    let m = MeshIndex::new(S, &p, &[], &uv.iter().map(|u| *u * 0.001 + 3.2).collect::<Vec<_>>(), &i).unwrap();
    assert!(m.surface_at(vec2(0.2003, 0.2003)).is_some());
    let mut d = PaintDoc::new(512);
    d.begin_stroke(&Brush::default()).unwrap();
    let h = m.hit(0, Vec2::splat(0.3)).unwrap();
    assert!(d.stroke_to_3d(&m, h, 1.0, 1.0).is_err());
    assert!(d.is_painting() && !d.end_stroke());
}

// ---- Fills and layers

#[test]
fn bucket_stops_at_lines() {
    let mut d = PaintDoc::new(S);
    line(
        &mut d,
        &brush(6.0, 1.0, PaintMaterial::color([0.0, 0.0, 0.0, 1.0])),
        &(0..=40).map(|i| Vec2::splat(0.5) + Vec2::from_angle(i as f32 * 0.16) * 0.3).collect::<Vec<_>>(),
    );
    d.add_paint_layer();
    d.fill(Vec2::splat(0.5), 0.1, &PaintMaterial::color(RED)).unwrap();
    let img = d.composite_rgba(Channel::Color);
    assert_eq!((img.get_pixel(128, 128).0, img.get_pixel(5, 5).0), ([255, 0, 0, 255], [255; 4]));
    // From the centre to the line: no pale halo in between.
    for x in 128..200 {
        let p = img.get_pixel(x, 128).0;
        assert!(p[1] < 90 && p[2] < 90, "{x} {p:?}");
    }
    d.fill(vec2(7.0, 0.0), 0.1, &PaintMaterial::color(RED)).unwrap();
}

#[test]
fn gradients_and_pick() {
    let mut d = PaintDoc::new(S);
    let (a, b) = (
        PaintMaterial { roughness: Some(0.0), ..PaintMaterial::color([1.0, 0.0, 0.0, 1.0]) },
        PaintMaterial { roughness: Some(1.0), ..PaintMaterial::color([0.0, 0.0, 1.0, 1.0]) },
    );
    d.gradient(&Gradient::new(GradientKind::Linear, vec2(0.25, 0.0), vec2(0.75, 0.0), a, b)).unwrap();
    for (u, t) in [(0.1, 0.0), (0.5, 0.5), (0.625, 0.75), (0.9, 1.0)] {
        let p = d.pick(vec2(u, 0.3));
        near(p.roughness.unwrap(), t, 0.005);
        near(p.color.unwrap()[2], t, 0.005);
        assert!(p.metallic.is_none());
    }
    d.gradient(&Gradient::new(
        GradientKind::Radial,
        vec2(0.5, 0.5),
        vec2(0.5, 0.75),
        PaintMaterial { metallic: Some(1.0), ..Default::default() },
        PaintMaterial::default(),
    ))
    .unwrap();
    near(d.pick(vec2(0.5, 0.625)).metallic.unwrap(), 0.5, 0.01);
    near(d.pick(vec2(0.95, 0.5)).metallic.unwrap(), 0.0, 0.0);
}

#[test]
fn images_land_where_told() {
    let img = image::RgbaImage::from_fn(64, 32, |x, y| image::Rgba([(x * 4) as u8, (y * 8) as u8, 77, 255]));
    let mut d = PaintDoc::new(S);
    d.set_background(clear()).unwrap();
    let id = d.add_image_layer("foto", img.clone(), Channel::Color);
    assert_eq!(
        d.layer(id).map(|l| match &l.kind {
            LayerKind::Image(i) => i.placement.size,
            _ => Vec2::ZERO,
        }),
        Some(vec2(1.0, 0.5))
    );
    d.set_placement(id, Placement { center: vec2(0.5, 0.25), size: vec2(0.25, 0.125), rotation: 0.0 })
        .unwrap();
    let out = d.composite_rgba(Channel::Color);
    for (x, y, p) in img.enumerate_pixels() {
        assert_eq!(out.get_pixel(96 + x, 48 + y), p);
    }
    assert_eq!(out.get_pixel(95 - 1, 60).0[3], 0);
    d.set_placement(id, Placement { center: vec2(0.5, 0.25), size: vec2(0.25, 0.125), rotation: 180.0 })
        .unwrap();
    let out = d.composite_rgba(Channel::Color);
    for (x, y) in [(5, 5), (40, 20)] {
        assert!(
            out.get_pixel(159 - x, 79 - y)
                .0
                .iter()
                .zip(img.get_pixel(x, y).0)
                .all(|(a, b)| a.abs_diff(b) <= 1)
        );
    }
    assert!(d.begin_stroke(&Brush::default()).is_err());
    d.rasterize_layer(id).unwrap();
    assert_eq!(d.composite_rgba(Channel::Color), out);
    d.begin_stroke(&Brush::default()).unwrap();
}

#[test]
fn noise_tiles_and_can_follow_the_surface() {
    for kind in NoiseKind::ALL.into_iter().filter(|k| *k != NoiseKind::Grain) {
        let f = Noise { kind, scale: 4, octaves: 2, contrast: 1.0, ..Noise::default() }.field(S, None);
        let (mut edge, mut inner, mut lo, mut hi) = (0f32, 0f32, 1f32, 0f32);
        for i in 0..S {
            edge = edge.max((f.get(0, i).x - f.get(255, i).x).abs());
            inner = inner.max((f.get(100, i).x - f.get(101, i).x).abs());
            lo = lo.min(f.get(i, i).x);
            hi = hi.max(f.get(i, i).x);
        }
        assert!(edge <= inner * 1.5 + 0.01 && hi - lo > 0.3, "{kind:?} {edge} {inner} {lo} {hi}");
    }
    let m = index_of(&cube(Vec3::ONE, true), S);
    let mut d = PaintDoc::new(S);
    let id = d.add_noise_layer(Noise { scale: 3, octaves: 1, ..Noise::default() }, Some(&m)).unwrap();
    for y in -4..5 {
        let y = y as f32 * 0.1;
        let v = |p: Vec3, n: Vec3| {
            d.layer(id)
                .unwrap()
                .field
                .as_ref()
                .map(|f| {
                    let (a, b) = texel_of(m.nearest(p, n, 0.01).unwrap().uv);
                    f.get(a, b).x
                })
                .unwrap()
        };
        near(v(vec3(0.499, y, 0.5), Vec3::Z), v(vec3(0.5, y, 0.499), Vec3::X), 0.08);
    }
    assert!(d.set_noise(id, Noise { scale: 9, ..Noise::default() }, None).is_err());
    d.set_noise(
        id,
        Noise { scale: 3, octaves: 1, high: PaintMaterial::color(RED), ..Noise::default() },
        None,
    )
    .unwrap();
}

#[test]
fn history_groups_slides_and_has_a_limit() {
    let mut d = PaintDoc::new(S);
    let id = d.add_fill_layer(PaintMaterial::color(RED));
    for i in 0..10 {
        d.set_opacity(id, i as f32 / 10.0).unwrap();
    }
    assert_eq!(d.undo_label(), Some("Opacidad"));
    assert!(d.undo());
    assert_eq!(d.layer(id).unwrap().opacity, 1.0);
    assert!(d.redo() && !d.can_redo());
    assert_eq!(d.layer(id).unwrap().opacity, 0.9);
    d.set_opacity(id, 0.2).unwrap();
    d.finish_edit();
    d.set_opacity(id, 0.1).unwrap();
    d.undo();
    assert_eq!(d.layer(id).unwrap().opacity, 0.2);
    let mut d = PaintDoc::new(512);
    d.set_undo_memory(5 << 20);
    for i in 0..40 {
        line(&mut d, &brush(30.0, 1.0, PaintMaterial::color(RED)), &[vec2(0.01 * i as f32, 0.3)]);
    }
    assert!(d.undo_memory() <= 5 << 20);
    assert!((1..40).contains(&std::iter::from_fn(|| d.undo().then_some(())).count()));
}

#[test]
fn cancel_and_dirty_flags() {
    let dir = tempfile::tempdir().unwrap();
    let mut d = PaintDoc::new(S);
    assert!(!d.is_dirty());
    let blank = d.composite_rgba(Channel::Color);
    d.begin_stroke(&Brush::default()).unwrap();
    d.stroke_to(StrokePoint::new(Vec2::splat(0.5)));
    assert!(d.composite_rgba(Channel::Color) != blank && d.is_dirty());
    d.cancel_stroke();
    assert!(d.composite_rgba(Channel::Color) == blank && !d.is_dirty() && !d.can_undo());
    line(&mut d, &Brush::default(), &[Vec2::splat(0.5)]);
    d.save(&dir.path().join("sub/a.pintura")).unwrap();
    assert!(!d.is_dirty());
    line(&mut d, &Brush::default(), &[Vec2::splat(0.1)]);
    assert!(d.is_dirty() && d.undo() && !d.is_dirty() && d.undo() && d.is_dirty());
}

// ---- Random operations

#[derive(Clone, Debug)]
enum Op {
    Stroke(u8, Vec<(f32, f32)>, f32, f32, f32, u8),
    Solid(f32, f32),
    Add(u8),
    Remove(u8),
    Duplicate(u8),
    Move(u8, u8),
    Opacity(u8, f32),
    Blend(u8, u8),
    Visible(u8),
    Clip(u8),
    Lock(u8),
    Merge(u8),
    Active(u8),
    Fill(f32, f32),
    Gradient(f32),
    Background(f32),
    Wrap,
    Height(f32),
    Undo,
    Redo,
}
fn op() -> impl Strategy<Value = Op> {
    let u = || -0.1f32..1.1;
    let n = any::<u8>;
    prop_oneof![
        8 => (n(), prop::collection::vec((u(), u()), 1..4), 2f32..120.0, 0f32..1.0, 0.1f32..1.0, n()).prop_map(|(t, p, s, h, f, c)| Op::Stroke(t, p, s, h, f, c)),
        2 => (u(), u()).prop_map(|(a, b)| Op::Solid(a, b)),
        2 => n().prop_map(Op::Add), 1 => n().prop_map(Op::Remove), 1 => n().prop_map(Op::Duplicate), 1 => (n(), n()).prop_map(|(a, b)| Op::Move(a, b)),
        1 => (n(), 0f32..1.0).prop_map(|(a, b)| Op::Opacity(a, b)), 1 => (n(), n()).prop_map(|(a, b)| Op::Blend(a, b)), 1 => n().prop_map(Op::Visible), 2 => n().prop_map(Op::Clip), 1 => n().prop_map(Op::Lock),
        1 => n().prop_map(Op::Merge), 1 => n().prop_map(Op::Active), 1 => (0f32..1.0, 0f32..1.0).prop_map(|(a, b)| Op::Fill(a, b)), 1 => (0f32..1.0).prop_map(Op::Gradient), 1 => (0f32..1.0).prop_map(Op::Background),
        1 => Just(Op::Wrap), 1 => (0f32..0.1).prop_map(Op::Height), 3 => Just(Op::Undo), 2 => Just(Op::Redo),
    ]
}
fn material(c: u8) -> PaintMaterial {
    let v = |k: u32| (c as u32 * k % 101) as f32 / 100.0;
    PaintMaterial {
        color: (c & 1 == 0).then(|| [v(3), v(7), v(11), 0.3 + 0.7 * v(13)]),
        roughness: (c & 2 == 0).then(|| v(5)),
        metallic: (c & 12 == 0).then(|| v(17)),
        height: (c & 16 == 0).then(|| v(19)),
        emission: (c & 96 == 0).then(|| [v(23), v(29), v(31)]),
    }
}
fn run(d: &mut PaintDoc, m: &MeshIndex, op: &Op) {
    let id = |d: &PaintDoc, i: u8| d.layers().map(|l| l.id).nth(i as usize % d.layers().len().max(1));
    // Operations that make no sense now answer with an error, which is fine here.
    let _ = match op {
        Op::Stroke(t, p, size, h, f, c) => {
            let tool = match t % 8 {
                0..=3 => Tool::Paint,
                4 => Tool::Erase,
                5 => Tool::Smudge,
                6 => Tool::Clone { source: vec2(0.3, 0.4) },
                _ => Tool::Blur,
            };
            let b = Brush {
                tool,
                size: *size,
                hardness: *h,
                flow: *f,
                opacity: 0.8,
                spacing: 0.2,
                jitter: (t % 3) as f32 * 0.1,
                symmetry: [Symmetry::None, Symmetry::X][(t / 8 % 2) as usize],
                wrap: t & 32 > 0,
                material: material(*c),
                ..Brush::default()
            };
            d.begin_stroke(&b).map(|_| {
                for p in p {
                    d.stroke_to(StrokePoint { uv: vec2(p.0, p.1), pressure: 0.7 });
                }
                d.end_stroke();
            })
        }
        Op::Solid(a, b) => d.begin_stroke(&Brush { material: material(128), ..Brush::default() }).map(|_| {
            for h in [m.surface_at(vec2(*a, *b)), m.surface_at(vec2(*b, *a))].into_iter().flatten() {
                d.stroke_to_3d(m, h, 0.2, 1.0).unwrap();
            }
            d.end_stroke();
        }),
        Op::Add(k) => {
            match k % 3 {
                0 => d.add_paint_layer(),
                1 => d.add_fill_layer(material(*k)),
                _ => d
                    .add_noise_layer(Noise { octaves: 1, high: material(*k), ..Noise::default() }, None)
                    .unwrap(),
            };
            Ok(())
        }
        Op::Remove(i) => id(d, *i).map_or(Ok(()), |i| d.remove_layer(i)),
        Op::Duplicate(i) => id(d, *i).map_or(Ok(()), |i| d.duplicate_layer(i).map(|_| ())),
        Op::Move(i, to) => {
            let n = d.layers().len().max(1);
            id(d, *i).map_or(Ok(()), |i| d.move_layer(i, *to as usize % n))
        }
        Op::Opacity(i, v) => id(d, *i).map_or(Ok(()), |i| d.set_opacity(i, *v)),
        Op::Blend(i, b) => id(d, *i).map_or(Ok(()), |i| d.set_blend(i, BlendMode::ALL[*b as usize % 12])),
        Op::Visible(i) => id(d, *i).map_or(Ok(()), |i| {
            let v = d.layer(i).unwrap().visible;
            d.set_visible(i, !v)
        }),
        Op::Clip(i) => id(d, *i).map_or(Ok(()), |i| {
            let v = d.layer(i).unwrap().clip;
            d.set_clip(i, !v)
        }),
        Op::Lock(i) => id(d, *i).map_or(Ok(()), |i| {
            let v = d.layer(i).unwrap().lock_alpha;
            d.set_lock_alpha(i, !v)
        }),
        Op::Merge(i) => id(d, *i).map_or(Ok(()), |i| d.merge_down(i)),
        Op::Active(i) => {
            if let Some(i) = id(d, *i) {
                d.set_active_layer(i);
            }
            Ok(())
        }
        Op::Fill(a, b) => d.fill(vec2(*a, *b), 0.2, &material((a * 255.0) as u8)),
        Op::Gradient(a) => d.gradient(&Gradient::new(
            GradientKind::Radial,
            vec2(*a, 0.5),
            vec2(0.5, 1.0),
            material(128),
            clear(),
        )),
        Op::Background(a) => {
            d.set_background(PaintMaterial::color([1.0, *a, 0.0, if *a > 0.5 { 1.0 } else { *a }]))
        }
        Op::Wrap => {
            let w = d.wraps();
            d.set_wraps(!w)
        }
        Op::Height(h) => d.set_height_scale(*h),
        Op::Undo => {
            d.undo();
            Ok(())
        }
        Op::Redo => {
            d.redo();
            Ok(())
        }
    };
}
fn pixels(s: &State) -> Vec<(Layer, Vec<Vec<u16>>)> {
    s.layers
        .iter()
        .map(|l| {
            let mut c = (**l).clone();
            let t = l
                .planes
                .iter()
                .chain([&l.field])
                .map(|p| {
                    p.iter()
                        .flat_map(|p| {
                            p.tiles
                                .iter()
                                .flat_map(|t| t.as_ref().map_or(vec![0; TILE_LEN * p.comps], |t| t.to_vec()))
                        })
                        .collect()
                })
                .collect();
            c.planes = Default::default();
            c.field = None;
            (c, t)
        })
        .collect()
}
fn same(a: &State, b: &State) {
    let (a, b) = (pixels(a), pixels(b));
    assert_eq!(a.len(), b.len());
    for ((la, pa), (lb, pb)) in a.iter().zip(&b) {
        assert!(
            la.same_settings(lb) && la.id == lb.id && la.name == lb.name && la.lock_alpha == lb.lock_alpha
        );
        assert!(pa == pb, "pixels of {}", la.name);
    }
}
const KINDS: [MapKind; 4] = [MapKind::Color, MapKind::MetalRough, MapKind::Normal, MapKind::Emission];
fn same_maps(d: &mut PaintDoc) {
    let mut fresh = PaintDoc::from_state(d.size(), d.state.clone());
    fresh.cache.update(&fresh.state, KINDS.into_iter());
    d.cache.update(&d.state, KINDS.into_iter());
    for k in 0..4 {
        let (a, b) = (d.cache.maps[k].as_ref().unwrap(), fresh.cache.maps[k].as_ref().unwrap());
        for (l, (a, b)) in a.levels.iter().zip(&b.levels).enumerate() {
            if let Some(i) = a.iter().zip(b).position(|(a, b)| a != b) {
                let w = d.size() as usize >> l;
                panic!("map {k} level {l} at {},{}: {:?} instead of {:?}", i % w, i / w, a[i], b[i]);
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, max_shrink_iters: 60, failure_persistence: None, ..ProptestConfig::default() })]
    #[test]
    fn random_edits_undo_save_and_composite(ops in prop::collection::vec(op(), 4..14)) {
        let m = index_of(&cube(Vec3::ONE, true), 512);
        let mut d = PaintDoc::new(512);
        let first = d.state.clone();
        for o in &ops { run(&mut d, &m, o); same_maps(&mut d); }
        // From the newest state to the beginning, keeping each one, and the same way again.
        while d.redo() {}
        let mut states = vec![d.state.clone()];
        while d.undo() { states.push(d.state.clone()); }
        same(&d.state, &first);
        same_maps(&mut d);
        for s in states.iter().rev().skip(1) { prop_assert!(d.redo()); same(&d.state, s); }
        prop_assert!(!d.redo());
        same_maps(&mut d);
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("t.pintura");
        d.save(&f).unwrap();
        let mut e = PaintDoc::load(&f).unwrap();
        same(&d.state, &e.state);
        prop_assert!(e.state.background == d.state.background && e.state.wrap == d.state.wrap && e.state.height_scale == d.state.height_scale && e.state.active == d.state.active);
        e.cache.update(&e.state, KINDS.into_iter());
        d.cache.update(&d.state, KINDS.into_iter());
        for k in 0..4 { prop_assert!(e.cache.maps[k].as_ref().unwrap().levels == d.cache.maps[k].as_ref().unwrap().levels); }
    }
}

#[test]
fn files_keep_images_and_surface_noise_and_resist_damage() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("t.pintura");
    let m = index_of(&cube(Vec3::ONE, true), S);
    let mut d = PaintDoc::new(S);
    line(&mut d, &brush(50.0, 0.1, material(128)), &[vec2(0.2, 0.2), vec2(0.5, 0.9)]);
    d.add_noise_layer(Noise::default(), Some(&m)).unwrap();
    let id = d.add_image_layer(
        "ñandú",
        image::RgbaImage::from_fn(50, 70, |x, y| image::Rgba([x as u8, y as u8, 9, 200])),
        Channel::Roughness,
    );
    d.set_placement(id, Placement { center: vec2(0.4, 0.4), size: vec2(0.5, 0.7), rotation: 33.0 }).unwrap();
    d.save(&f).unwrap();
    same(&d.state, &PaintDoc::load(&f).unwrap().state);
    let good = std::fs::read(&f).unwrap();
    assert!(!dir.path().join("t.pintura.tmp").exists());
    let bad = dir.path().join("bad.pintura");
    for cut in [0, 10, 20, 30, good.len() / 2, good.len() - 1] {
        std::fs::write(&bad, &good[..cut]).unwrap();
        assert!(PaintDoc::load(&bad).is_err());
    }
    let mut caught = 0;
    for i in 0..60 {
        let mut b = good.clone();
        let at = i * good.len() / 60;
        b[at] ^= 0x55;
        std::fs::write(&bad, &b).unwrap();
        caught += PaintDoc::load(&bad).is_err() as u32;
    }
    assert!(caught >= 58, "{caught}");
    let mut b = good.clone();
    b[16] = 99;
    std::fs::write(&bad, &b).unwrap();
    assert!(format!("{:#}", PaintDoc::load(&bad).err().unwrap()).contains("más nueva"));
}

// ---- GPU

fn read_level(g: &ve_gpu::Gpu, t: &ve_gpu::GpuImage, l: u32) -> Vec<u8> {
    let w = t.width() >> l;
    let c = g.texture(w, w, t.texture.format(), 1, "level");
    let mut e = g.device.create_command_encoder(&Default::default());
    e.copy_texture_to_texture(
        wgpu::TexelCopyTextureInfo { mip_level: l, ..t.texture.as_image_copy() },
        c.texture.as_image_copy(),
        c.texture.size(),
    );
    g.queue.submit([e.finish()]);
    g.read_raw(&c, 4).unwrap()
}
#[test]
fn uploaded_maps_match_memory() {
    let g = ve_gpu::Gpu::headless().unwrap();
    let mut d = PaintDoc::new(512);
    let none = d.maps(&g);
    assert!(
        none.base_color.is_none()
            && none.metal_rough.is_none()
            && none.normal.is_none()
            && none.emissive.is_none()
    );
    let check = |d: &PaintDoc, m: &PaintedMaps| {
        for (k, t) in [&m.base_color, &m.metal_rough, &m.normal, &m.emissive].into_iter().enumerate() {
            let Some(t) = t else { continue };
            for (l, v) in d.cache.maps[k].as_ref().unwrap().levels.iter().enumerate() {
                assert!(read_level(&g, t, l as u32) == v.as_flattened(), "map {k} level {l}");
            }
        }
    };
    line(
        &mut d,
        &brush(60.0, 0.3, PaintMaterial::color([0.2, 0.5, 0.9, 1.0])),
        &[vec2(0.1, 0.1), vec2(0.6, 0.45)],
    );
    let a = d.maps(&g);
    assert!(a.base_color.is_some() && a.metal_rough.is_none() && a.normal.is_none());
    assert_eq!(a.base_color.as_ref().unwrap().texture.format(), wgpu::TextureFormat::Rgba8UnormSrgb);
    check(&d, &a);
    // In the middle of a stroke, partial updates on the same textures.
    d.begin_stroke(&brush(
        40.0,
        0.3,
        PaintMaterial {
            color: Some(RED),
            roughness: Some(0.1),
            metallic: None,
            height: Some(0.9),
            emission: Some([0.0, 1.0, 0.0]),
        },
    ))
    .unwrap();
    for p in [vec2(0.3, 0.9), vec2(0.5, 0.5), vec2(0.99, 0.4)] {
        d.stroke_to(StrokePoint::new(p));
        let m = d.maps(&g);
        check(&d, &m);
        assert_eq!(m.base_color.unwrap().texture, a.base_color.as_ref().unwrap().texture);
    }
    d.end_stroke();
    let b = d.maps(&g);
    assert!(b.metal_rough.is_some() && b.normal.is_some() && b.emissive.is_some());
    check(&d, &b);
    // Metal that nobody painted has the value of the background.
    assert!(
        read_level(&g, b.metal_rough.as_ref().unwrap(), 0)
            .chunks(4)
            .all(|p| p[0] == 255 && p[2] == 0 && p[3] == 255)
    );
    d.undo();
    let c = d.maps(&g);
    assert!(c.metal_rough.is_none() && c.normal.is_none());
    check(&d, &c);
}

#[test]
fn whole_layer_opacity_of_apply() {
    // `apply` with no mask respects the opacity and the transparency lock.
    let mut d = PaintDoc::new(S);
    line(&mut d, &brush(100.0, 0.0, PaintMaterial::color([0.0, 0.0, 1.0, 1.0])), &[Vec2::splat(0.5)]);
    let id = d.active_layer().unwrap();
    d.set_lock_alpha(id, true).unwrap();
    let before = d.state.layers[0].clone();
    let mut l = (*before).clone();
    let mut all = DirtyTiles::new(S);
    all.add_all();
    apply(&mut l, &before, S, Channels::ALL, &all, None, 0.5, false, |_, _, _| Vec4::new(1.0, 0.0, 0.0, 1.0));
    for x in [128, 150, 170, 3] {
        let (a, b) =
            (before.planes[0].as_ref().unwrap().get(x, 128), l.planes[0].as_ref().unwrap().get(x, 128));
        assert!(b.abs_diff_eq(Vec4::new(a.w * 0.5, 0.0, a.w * 0.5, a.w), 2e-5));
    }
    assert!(l.planes[1].is_none());
}

#[test]
#[ignore = "timing of a dense model, run it optimised"]
fn dense_model_timing() {
    let n = 500u32;
    let (mut p, mut uv, mut i) = (vec![], vec![], vec![]);
    for y in 0..=n {
        for x in 0..=n {
            let u = vec2(x as f32, y as f32) / n as f32;
            uv.push(u);
            let (s, c) = (u.x * std::f32::consts::TAU).sin_cos();
            let (r, h) = (u.y * std::f32::consts::PI).sin_cos();
            p.push(vec3(-c * r, h, s * r));
        }
    }
    for y in 0..n {
        for x in 0..n {
            let a = y * (n + 1) + x;
            i.extend([a, a + n + 1, a + 1, a + 1, a + n + 1, a + n + 2]);
        }
    }
    let t = std::time::Instant::now();
    let m = MeshIndex::new(2048, &p, &p, &uv, &i).unwrap();
    println!("index of {} triangles: {:?}", m.triangle_count(), t.elapsed());
    let mut d = PaintDoc::new(2048);
    d.begin_stroke(&Brush::default()).unwrap();
    let t = std::time::Instant::now();
    for k in 0..30 {
        d.stroke_to_3d(&m, m.surface_at(vec2(0.2 + k as f32 * 0.015, 0.45)).unwrap(), 0.15, 1.0).unwrap();
    }
    println!("stroke, each event: {:?}", t.elapsed() / 30);
    d.end_stroke();
    let t = std::time::Instant::now();
    d.fill_island(&m, 7, &PaintMaterial::color(RED)).unwrap();
    println!("island: {:?}", t.elapsed());
}
