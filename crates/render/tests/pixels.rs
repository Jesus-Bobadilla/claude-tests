//! Numbers of real pixels, drawn with whatever GPU there is.
mod common;
use common::*;
use std::sync::Arc;
use ve_core::{
    frame::{ColorMatrix, Pixels, Plane, Transfer},
    glam::Vec2,
    *,
};
use ve_gpu::{GpuImage, linear_to_srgb, srgb_to_linear};
use ve_render::*;

fn near(a: [u8; 4], b: [u8; 4], tol: u8) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= tol)
}
#[track_caller]
fn assert_near(a: [u8; 4], b: [u8; 4], tol: u8) {
    assert!(near(a, b, tol), "{a:?} should be {b:?} ± {tol}");
}
fn max_diff(a: &[[u8; 4]], b: &[[u8; 4]]) -> u8 {
    a.iter().flatten().zip(b.iter().flatten()).map(|(x, y)| x.abs_diff(*y)).max().unwrap()
}
fn mean(p: &[[u8; 4]]) -> [f32; 4] {
    std::array::from_fn(|i| p.iter().map(|c| c[i] as f32).sum::<f32>() / p.len() as f32)
}
/// Rig with one photo filling the canvas and the given effects.
fn graded(w: u32, h: u32, effects: Vec<Effect>) -> Rig {
    let mut r = Rig::new(w, h);
    let m = r.media(rgba_frame(w, h, |x, y| photo(x, y, w, h)));
    let mut c = clip(Source::Media(m));
    c.effects = effects;
    r.put(0, c);
    r
}
/// Result of an effect on a flat colour.
fn on_color(c: [u8; 3], e: Effect) -> [u8; 4] {
    let mut r = Rig::new(8, 8);
    let mut c = solid(c);
    c.effects = vec![e];
    r.put(0, c);
    r.rgba(1.0)[27]
}

// ---- Frames

fn yuv_frame(rgb: [f64; 3], bits: u32, matrix: ColorMatrix, full: bool) -> Arc<VideoFrame> {
    let (kr, kb) = match matrix {
        ColorMatrix::Bt601 => (0.299, 0.114),
        ColorMatrix::Bt709 => (0.2126, 0.0722),
        ColorMatrix::Bt2020 => (0.2627, 0.0593),
    };
    let y = kr * rgb[0] + (1.0 - kr - kb) * rgb[1] + kb * rgb[2];
    let (cb, cr) = ((rgb[2] - y) / (2.0 * (1.0 - kb)), (rgb[0] - y) / (2.0 * (1.0 - kr)));
    let (top, unit) = (((1u32 << bits) - 1) as f64, (1u32 << (bits - 8)) as f64);
    let code = if full {
        [y * top, cb * top + 128.0 * unit, cr * top + 128.0 * unit]
    } else {
        [(16.0 + 219.0 * y) * unit, (128.0 + 224.0 * cb) * unit, (128.0 + 224.0 * cr) * unit]
    };
    let plane = |v: f64, w: u32, h: u32| {
        let v = v.round().clamp(0.0, top) as u16;
        // A stride with padding, as decoders give.
        let texel = if bits == 8 { 1 } else { 2 };
        let stride = (w as usize * texel).next_multiple_of(32);
        let data = (0..stride * h as usize)
            .map(|i| if bits == 8 { v as u8 } else { v.to_le_bytes()[i % 2] })
            .collect();
        Plane { data, stride, width: w, height: h }
    };
    let planes = [plane(code[0], 16, 8), plane(code[1], 8, 4), plane(code[2], 8, 4)];
    Arc::new(VideoFrame {
        width: 16,
        height: 8,
        pixels: Pixels::Yuv { planes, bits, matrix, full_range: full },
        transfer: Transfer::Bt709,
        quarter_turns: 0,
        pts: Time::ZERO,
        pixel_aspect: 1.0,
    })
}

#[test]
fn yuv_of_known_colours() {
    let mut up = FrameUploader::new(gpu());
    for matrix in [ColorMatrix::Bt601, ColorMatrix::Bt709] {
        for full in [false, true] {
            for bits in [8, 10, 12] {
                for rgb in [
                    [255, 255, 255],
                    [0, 0, 0],
                    [128, 128, 128],
                    [255, 0, 0],
                    [0, 255, 0],
                    [0, 0, 255],
                    [200, 120, 40],
                ] {
                    let f = yuv_frame(rgb.map(|v| v as f64 / 255.0), bits, matrix, full);
                    let p = pixels(&up.upload(&f));
                    // 8 bit codes are rounded: up to 2 levels in RGB.
                    for q in [p[0], p[70], p[127]] {
                        assert_near(q, [rgb[0], rgb[1], rgb[2], 255], if bits == 8 { 2 } else { 1 });
                    }
                }
            }
        }
    }
    assert!(up.take_warnings().is_empty());
}
#[test]
fn known_bytes_of_a_video() {
    // Red in limited BT.709 is the textbook triple 63, 102, 240.
    let mut f = (*yuv_frame([0.0; 3], 8, ColorMatrix::Bt709, false)).clone();
    if let Pixels::Yuv { planes, .. } = &mut f.pixels {
        for (p, v) in planes.iter_mut().zip([63, 102, 240]) {
            p.data.fill(v);
        }
    }
    assert_near(pixels(&FrameUploader::new(gpu()).upload(&Arc::new(f)))[5], [255, 0, 0, 255], 2);
}
#[test]
fn hdr_frames_are_sane() {
    // 203 nits of grey is the white of an SDR picture (about 0.58 in PQ); it gets a bit under 1 to leave room above.
    let mut up = FrameUploader::new(gpu());
    let mut last = 0;
    for v in [0.2, 0.4, 0.58, 0.75, 1.0] {
        let mut f = (*yuv_frame([v; 3], 10, ColorMatrix::Bt2020, false)).clone();
        f.transfer = Transfer::Pq;
        let p = pixels(&up.upload(&Arc::new(f)))[9];
        assert!(p[0] >= last && p[0].abs_diff(p[1]) <= 1 && p[1].abs_diff(p[2]) <= 1, "{v} {p:?}");
        if v == 0.58 {
            assert!((220..255).contains(&p[0]), "{p:?}");
        }
        last = p[0];
    }
    assert!(last >= 254);
}
#[test]
fn turned_frames_and_wide_pixels() {
    // Red top left, green top right, blue bottom left, white bottom right.
    let base = |x: u32, y: u32| match (x < 2, y < 1) {
        (true, true) => [255, 0, 0, 255],
        (false, true) => [0, 255, 0, 255],
        (true, false) => [0, 0, 255, 255],
        _ => [255; 4],
    };
    let (r, g, b, w) = ([255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [255; 4]);
    for (turns, size, corners) in [
        (0, (4, 2), [r, g, b, w]),
        (1, (2, 4), [b, r, w, g]),
        (2, (4, 2), [w, b, g, r]),
        (3, (2, 4), [g, w, r, b]),
    ] {
        let mut f = (*rgba_frame(4, 2, base)).clone();
        f.quarter_turns = turns;
        let img = FrameUploader::new(gpu()).upload(&Arc::new(f));
        assert_eq!(img.size(), size);
        let p = pixels(&img);
        let (w, h) = (size.0 as usize, size.1 as usize);
        assert_eq!([p[0], p[w - 1], p[(h - 1) * w], p[h * w - 1]], corners, "{turns} turns");
    }
    let mut f = (*rgba_frame(4, 2, base)).clone();
    f.pixel_aspect = 2.0;
    assert_eq!(FrameUploader::new(gpu()).upload(&Arc::new(f)).size(), (8, 2));
}
#[test]
fn sixteen_bit_and_transparent_pictures() {
    let data: Vec<u8> = (0..8 * 8u32)
        .flat_map(|i| [(i * 900) as u16, 30000, 65535 - (i * 700) as u16, if i == 0 { 0 } else { 40000 }])
        .flat_map(u16::to_le_bytes)
        .collect();
    let f = VideoFrame {
        width: 8,
        height: 8,
        pixels: Pixels::Rgba16(Plane { data: data.clone(), stride: 64, width: 8, height: 8 }),
        transfer: Transfer::Srgb,
        quarter_turns: 0,
        pts: Time::ZERO,
        pixel_aspect: 1.0,
    };
    let img = FrameUploader::new(gpu()).upload(&Arc::new(f));
    let out = gpu().read_rgba16(&img).unwrap();
    assert_eq!(out[..4], [0; 4]);
    for (i, (a, b)) in out.iter().zip(data.as_chunks::<2>().0).enumerate().skip(4) {
        let b = u16::from_le_bytes([b[0], b[1]]);
        assert!(a.abs_diff(b) < 80, "{i}: {a} {b}");
    }
}
#[test]
fn broken_frames_give_a_warning() {
    let mut f = (*rgba_frame(8, 8, |_, _| [9; 4])).clone();
    if let Pixels::Rgba8(p) = &mut f.pixels {
        p.data.truncate(20);
    }
    let mut r = Rig::new(16, 16);
    let m = r.media(Arc::new(f));
    r.put(0, clip(Source::Media(m)));
    assert_near(r.rgba(0.0)[40], [0, 0, 0, 255], 0);
    assert_eq!(r.c.take_warnings().len(), 1);
    r.rgba(0.0);
    assert!(r.c.take_warnings().is_empty());
}
#[test]
fn uploads_are_cached_and_survive_many_frames() {
    let mut up = FrameUploader::new(gpu());
    let first = rgba_frame(64, 64, |_, _| [10, 20, 30, 255]);
    let a = up.upload(&first);
    assert_eq!(a.texture, up.upload(&first).texture);
    // A hundred frames that come and go: textures are reused and every picture is right.
    let mut seen: Vec<wgpu::Texture> = vec![];
    for i in 0..100u8 {
        up.next_picture();
        let f = rgba_frame(64, 64, |_, _| [i, 255 - i, 7, 255]);
        let t = up.upload(&f);
        assert_near(pixels(&t)[100], [i, 255 - i, 7, 255], 1);
        if !seen.contains(&t.texture) {
            seen.push(t.texture.clone());
        }
    }
    assert!(seen.len() < 8, "{} textures", seen.len());
}

// ---- Placing

#[test]
fn untouched_clip_is_identical() {
    for (w, h) in [(160, 90), (161, 91)] {
        let mut r = graded(w, h, vec![]);
        let want: Vec<[u8; 4]> = (0..h).flat_map(|y| (0..w).map(move |x| photo(x, y, w, h))).collect();
        assert!(max_diff(&r.rgba(0.0), &want) <= 1);
    }
}
#[test]
fn corners_land_where_clip_quad_says() {
    let mut r = Rig::new(320, 180);
    let m = r.media(rgba_frame(100, 100, |_, _| [255; 4]));
    let mut c = clip(Source::Media(m));
    c.transform.fit = FitMode::Original;
    c.transform.position = Vec2::new(20.0, -10.0).into();
    c.transform.scale = Vec2::new(1.2, 0.6).into();
    c.transform.rotation = 30.0.into();
    c.transform.anchor = Vec2::new(0.25, 0.5);
    c.transform.crop = [0.1, 0.0, 0.0, 0.2].into();
    let id = r.put(0, c);
    for k in [1, 2] {
        r.size = (320 * k, 180 * k);
        let p = r.rgba(0.0);
        let s = r.project.seq();
        let q = clip_quad(&r.project, s, s.clip(id).unwrap(), Time::ZERO);
        assert_eq!(q.size, Vec2::splat(100.0));
        assert_eq!(q.pivot, Vec2::new(180.0, 80.0));
        assert!((q.from_fraction(Vec2::new(0.25, 0.5)) - q.pivot).length() < 1e-3);
        let at = |v: Vec2| {
            let v = v * k as f32;
            p[(v.y as usize) * 320 * k as usize + v.x as usize][0]
        };
        for (i, c) in q.corners.into_iter().enumerate() {
            let inward = (q.center - c).normalize();
            assert!(at(c + inward * 3.0) > 250, "corner {i} inside");
            assert!(at(c - inward * 2.0) < 5, "corner {i} outside");
            assert!(q.contains(c + inward) && !q.contains(c - inward));
        }
        // Area under the quad, antialiased border included.
        let area: f32 = p.iter().map(|c| srgb_to_linear(c[0] as f32 / 255.0)).sum::<f32>() / (k * k) as f32;
        let want = 100.0 * 1.2 * 0.9 * 100.0 * 0.6 * 0.8;
        assert!((area - want).abs() < want * 0.01, "{area} {want}");
    }
}
#[test]
fn fit_modes() {
    for (mode, want) in [
        (FitMode::Fit, [50.0, 50.0]),
        (FitMode::Fill, [100.0, 100.0]),
        (FitMode::Stretch, [100.0, 50.0]),
        (FitMode::Original, [20.0, 20.0]),
    ] {
        let mut r = Rig::new(100, 50);
        let m = r.media(rgba_frame(20, 20, |_, _| [255; 4]));
        let mut c = clip(Source::Media(m));
        c.transform.fit = mode;
        let id = r.put(0, c);
        let s = r.project.seq();
        assert_eq!(
            clip_quad(&r.project, s, s.clip(id).unwrap(), Time::ZERO).size.to_array(),
            want,
            "{mode:?}"
        );
        let lit = r.rgba(0.0).iter().filter(|p| p[0] > 200).count() as f32;
        assert_eq!(lit, want[0] * want[1].min(50.0), "{mode:?}");
    }
}
#[test]
fn proxies_do_not_change_the_size() {
    let mut r = Rig::new(100, 50);
    let m = r.media(rgba_frame(10, 10, |_, _| [255; 4]));
    let i = &mut r.project.media_mut(m).unwrap().info;
    (i.width, i.height) = (40, 40);
    let mut c = clip(Source::Media(m));
    c.transform.fit = FitMode::Original;
    r.put(0, c);
    assert_eq!(r.rgba(0.0).iter().filter(|p| p[0] > 200).count(), 1600);
}
#[test]
fn premultiplied_edges_have_no_dark_fringe() {
    // Orange disc whose transparent pixels are black, enlarged and turned over the same orange: it must disappear.
    let mut r = Rig::new(120, 120);
    let orange = [250, 140, 20];
    let m = r.media(rgba_frame(24, 24, |x, y| {
        if (x as f32 - 11.5).hypot(y as f32 - 11.5) < 9.0 { [250, 140, 20, 255] } else { [0, 0, 0, 0] }
    }));
    r.put(0, solid(orange));
    let mut c = clip(Source::Media(m));
    c.transform.rotation = 23.0.into();
    c.effects = vec![fx("blur").with("radius", 1.0)];
    r.put(1, c);
    for p in r.rgba(0.0) {
        assert_near(p, [250, 140, 20, 255], 1);
    }
}
#[test]
fn small_pictures_are_averaged() {
    // One pixel checkerboard reduced 6 to 1: flat 50 % light, no moiré.
    let mut r = Rig::new(100, 100);
    let m = r.media(rgba_frame(600, 600, |x, y| if (x + y) % 2 == 0 { [255; 4] } else { [0, 0, 0, 255] }));
    let mut c = clip(Source::Media(m));
    r.put(0, c.clone());
    for p in r.rgba(0.0) {
        assert_near(p, [188, 188, 188, 255], 2);
    }
    r.clear();
    c.transform.rotation = 20.0.into();
    c.transform.scale = Vec2::splat(0.47).into();
    r.put(0, c);
    let p = r.rgba(0.0);
    for y in 40..60 {
        for x in 40..60 {
            assert_near(p[y * 100 + x], [188, 188, 188, 255], 6);
        }
    }
}
#[test]
fn half_size_preview_matches_the_export() {
    let (w, h) = (640, 360);
    let mut r = graded(
        w,
        h,
        vec![
            fx("blur").with("radius", 20.0),
            fx("basic").with("exposure", 0.5).with("contrast", 0.3),
            fx("vignette"),
            fx("round_corners").with("border", 12.0),
        ],
    );
    let c = &mut r.project.seq_mut().video[0].clips[0];
    c.transform.scale = Vec2::splat(0.8).into();
    c.transform.rotation = 7.0.into();
    c.effects.push(fx("drop_shadow").with("blur", 40.0));
    r.project.seq_mut().settings.background = [0.8, 0.8, 0.8];
    let mut t = clip(Source::Text(TextSource {
        shadow_color: [0.0, 0.0, 0.0, 1.0],
        outline_width: 4.0,
        ..Default::default()
    }));
    t.transform.position = Vec2::new(10.0, 60.0).into();
    r.put(1, t);
    let big = r.linear(0.0);
    r.size = (w / 2, h / 2);
    let small = r.linear(0.0);
    let mut sum = 0.0;
    for y in 0..(h / 2) as usize {
        for x in 0..(w / 2) as usize {
            for i in 0..3 {
                let a = [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .iter()
                    .map(|(u, v)| big[(y * 2 + v) * w as usize + x * 2 + u][i])
                    .sum::<f32>()
                    / 4.0;
                let b = small[y * (w / 2) as usize + x][i];
                // The edges of letters, placed on sixteenths of a pixel of each size and with curves made of
                // segments by the font library, are what differs most.
                assert!((a - b).abs() < 0.18, "{x},{y}: {a} {b}");
                sum += (linear_to_srgb(a) - linear_to_srgb(b)).abs();
            }
        }
    }
    let mean = sum / (w * h / 4 * 3) as f32;
    assert!(mean < 0.004, "mean difference {mean}");
}
#[test]
fn speed_and_source_time() {
    /// Brightness tells the time asked for.
    struct Clock;
    impl FrameSource for Clock {
        fn frame(&mut self, _: MediaId, t: Time) -> Option<Arc<VideoFrame>> {
            let v = (t.secs() * 10.0).round() as u8;
            Some(rgba_frame(4, 4, |_, _| [v, v, v, 255]))
        }
    }
    let mut r = Rig::new(4, 4);
    let m = r.media(rgba_frame(4, 4, |_, _| [0; 4]));
    let mut c = Clip::new("c", Source::Media(m), secs(1.0), secs(5.0));
    (c.source_in, c.speed) = (secs(3.0), 2.0.into());
    r.put(0, c);
    let p =
        r.c.render(&r.project, r.project.active, secs(3.0), &RenderOptions::new((4, 4)), &mut Clock, &mut ());
    assert_near(pixels(&p)[0], [70, 70, 70, 255], 1);
}
#[test]
fn missing_frames_are_reported() {
    let mut r = Rig::new(8, 8);
    let m = r.media(rgba_frame(4, 4, |_, _| [255; 4]));
    r.put(0, solid([10, 200, 30]));
    r.put(1, clip(Source::Media(m)));
    r.rgba(0.0);
    assert!(!r.c.is_incomplete());
    r.stills.0.clear();
    assert_near(r.rgba(0.0)[0], [10, 200, 30, 255], 1);
    assert!(r.c.is_incomplete());
}

// ---- Joining

#[test]
fn blend_formulas() {
    let (b, s) = ([180u8, 90, 40], [60u8, 200, 128]);
    let f = |m: BlendMode, b: f32, s: f32| match m {
        BlendMode::Normal => s,
        BlendMode::Multiply => b * s,
        BlendMode::Screen => b + s - b * s,
        BlendMode::Overlay => {
            if b <= 0.5 {
                2.0 * b * s
            } else {
                1.0 - 2.0 * (1.0 - b) * (1.0 - s)
            }
        }
        BlendMode::SoftLight => {
            if s <= 0.5 {
                b - (1.0 - 2.0 * s) * b * (1.0 - b)
            } else {
                b + (2.0 * s - 1.0)
                    * (if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() } - b)
            }
        }
        BlendMode::Add => b + s,
        BlendMode::Subtract => b - s,
        BlendMode::Darken => b.min(s),
        BlendMode::Lighten => b.max(s),
        BlendMode::Difference => (b - s).abs(),
        BlendMode::ColorDodge => (b / (1.0 - s)).min(1.0),
        BlendMode::ColorBurn => 1.0 - ((1.0 - b) / s).min(1.0),
    };
    for m in BlendMode::ALL {
        for opacity in [1.0f32, 0.4] {
            let mut r = Rig::new(8, 8);
            r.put(0, solid(b));
            let mut c = solid(s);
            c.blend = m;
            c.transform.opacity = opacity.into();
            r.put(1, c);
            let want: [u8; 3] = std::array::from_fn(|i| {
                let (b, s) = (b[i] as f32 / 255.0, s[i] as f32 / 255.0);
                // The result is mixed in linear light, like everything else.
                let l = srgb_to_linear(b) * (1.0 - opacity)
                    + srgb_to_linear(f(m, b, s).clamp(0.0, 2.0)) * opacity;
                (linear_to_srgb(l.min(1.0)) * 255.0).round() as u8
            });
            assert_near(r.rgba(0.0)[9], [want[0], want[1], want[2], 255], 1);
        }
    }
}
#[test]
fn transparent_output_and_backgrounds() {
    let mut r = Rig::new(16, 16);
    r.project.seq_mut().settings.background = [1.0, 0.5, 0.0];
    let mut c = solid([0, 0, 255]);
    c.transform.scale = Vec2::splat(0.5).into();
    c.transform.opacity = 0.5.into();
    r.put(0, c);
    assert_near(r.rgba(0.0)[0], [255, 128, 0, 255], 1);
    let o = RenderOptions { transparent: true, ..RenderOptions::new((16, 16)) };
    let p = pixels(&r.picture_with(0.0, &o));
    assert_eq!(p[0], [0; 4]);
    assert_near(p[8 * 16 + 8], [0, 0, 255, 128], 1);
    // Blending with nothing gives the picture itself.
    r.project.seq_mut().video[0].clips[0].blend = BlendMode::Multiply;
    assert_near(pixels(&r.picture_with(0.0, &o))[8 * 16 + 8], [0, 0, 255, 128], 1);
}
#[test]
fn track_order_hidden_tracks_and_options() {
    let mut r = Rig::new(8, 8);
    r.put(0, solid([255, 0, 0]));
    let green = r.put(1, solid([0, 255, 0]));
    r.put(2, solid([0, 0, 255]));
    let at = |r: &mut Rig, o: &RenderOptions| pixels(&r.picture_with(0.0, o))[0];
    let mut o = RenderOptions::new((8, 8));
    assert_eq!(at(&mut r, &o), [0, 0, 255, 255]);
    o.up_to_track = Some(r.project.seq().video[2].id);
    assert_eq!(at(&mut r, &o), [0, 255, 0, 255]);
    o.up_to_track = Some(r.project.seq().video[0].id);
    assert_eq!(at(&mut r, &o), [0, 0, 0, 255]);
    o.up_to_track = None;
    r.project.seq_mut().video[2].muted = true;
    assert_eq!(at(&mut r, &o), [0, 255, 0, 255]);
    r.project.seq_mut().video[1].clips[0].enabled = false;
    assert_eq!(at(&mut r, &o), [255, 0, 0, 255]);
    o.solo_clip = Some(green);
    assert_eq!(at(&mut r, &o), [0, 255, 0, 255]);
}
#[test]
fn gradients() {
    let mut r = Rig::new(101, 51);
    r.put(0, clip(Source::Gradient { from: [0.0, 0.0, 0.0, 1.0], to: [1.0, 1.0, 1.0, 1.0], angle: 0.0 }));
    let p = r.rgba(0.0);
    assert!(p[0][0] <= 2 && p[100][0] >= 253);
    assert_near(p[25 * 101 + 50], [128, 128, 128, 255], 1);
    r.project.seq_mut().video[0].clips[0].source =
        Source::Gradient { from: [1.0, 0.0, 0.0, 1.0], to: [1.0, 0.0, 0.0, 0.0], angle: 90.0 };
    let p =
        pixels(&r.picture_with(0.0, &RenderOptions { transparent: true, ..RenderOptions::new((101, 51)) }));
    assert_near(p[25 * 101 + 3], [255, 0, 0, 128], 1);
    assert!(p[3][3] > 250 && p[50 * 101 + 3][3] < 4);
}

// ---- Effects

#[test]
fn neutral_effects_change_nothing() {
    let want = graded(96, 54, vec![]).rgba(1.0);
    for d in ve_core::effects::video_effects() {
        let mut e = fx(d.id);
        for p in ["amount", "radius", "border", "intensity", "distance"] {
            if e.params.contains_key(p) {
                e = e.with(p, 0.0);
            }
        }
        match d.id {
            "pixelate" => e = e.with("size", 1.0),
            "mirror" => e.set("horizontal", ParamValue::Bool(false)),
            "drop_shadow" => e.set("color", ParamValue::Color([0.0; 4].into())),
            // No green in the picture is close enough to this one.
            "chroma_key" => {
                e.set("color", ParamValue::Color([0.0, 1.0, 0.0, 1.0].into()));
                e = e.with("tolerance", 0.0).with("softness", 0.0).with("spill", 0.0);
            }
            _ => {}
        }
        let got = graded(96, 54, vec![e.clone()]).rgba(1.0);
        assert!(max_diff(&got, &want) <= if d.id == "chroma_key" { 1 } else { 0 }, "{}", d.id);
        e = fx(d.id);
        e.enabled = false;
        assert_eq!(graded(96, 54, vec![e]).rgba(1.0), want, "{} disabled", d.id);
    }
    // Nearly neutral is nearly nothing: no jump when a slider leaves its centre.
    for p in [
        "exposure",
        "contrast",
        "vibrance",
        "temperature",
        "tint",
        "highlights",
        "shadows",
        "whites",
        "blacks",
    ] {
        for v in [-0.004, 0.004] {
            let d = max_diff(&graded(96, 54, vec![fx("basic").with(p, v)]).rgba(1.0), &want);
            assert!(d <= 2, "{p} {v}: {d}");
        }
    }
    let tiny = [
        fx("blur").with("radius", 0.1),
        fx("sharpen").with("amount", 0.01),
        fx("vignette").with("amount", 0.004),
        fx("grain").with("amount", 0.004),
        fx("chromatic").with("amount", 0.001),
        fx("hsl").with("green_s", 0.005),
        fx("duotone").with("amount", 0.004),
        fx("invert").with("amount", 0.004),
    ];
    for e in tiny {
        let d = max_diff(&graded(96, 54, vec![e.clone()]).rgba(1.0), &want);
        assert!(d <= 4, "{}: {d}", e.kind);
    }
}
#[test]
fn basic_moves_the_right_way() {
    let g = |v: u8, p: &str, k: f32| on_color([v; 3], fx("basic").with(p, k));
    // One stop is twice the light.
    let want = (linear_to_srgb(2.0 * srgb_to_linear(100.0 / 255.0)) * 255.0).round() as u8;
    assert_near(g(100, "exposure", 1.0), [want, want, want, 255], 1);
    assert!(
        g(60, "contrast", 0.5)[0] < 50
            && g(200, "contrast", 0.5)[0] > 210
            && g(128, "contrast", 1.0)[0].abs_diff(128) <= 1
    );
    assert!(g(60, "contrast", -0.5)[0] > 70 && g(200, "contrast", -0.5)[0] < 190);
    // Each tone slider works in its place and leaves the ends alone.
    assert!(
        g(60, "shadows", 1.0)[0] > 85
            && g(60, "shadows", -1.0)[0] < 40
            && g(230, "shadows", 1.0)[0].abs_diff(230) <= 2
            && g(0, "shadows", 1.0)[0] == 0
    );
    assert!(
        g(200, "highlights", -1.0)[0] < 175
            && g(200, "highlights", 1.0)[0] > 212
            && g(30, "highlights", -1.0)[0].abs_diff(30) <= 2
            && g(255, "highlights", -1.0)[0] >= 254
    );
    assert!(
        g(255, "whites", -1.0)[0] < 210 && g(200, "whites", 1.0)[0] > 215 && g(20, "whites", 1.0)[0] <= 22
    );
    assert!(g(0, "blacks", 1.0)[0] > 30 && g(30, "blacks", -1.0)[0] < 10 && g(240, "blacks", 1.0)[0] <= 242);
    // Every one of them keeps the order of the greys.
    for (p, k) in [
        ("shadows", 1.0),
        ("shadows", -1.0),
        ("highlights", 1.0),
        ("highlights", -1.0),
        ("whites", -1.0),
        ("blacks", 1.0),
        ("contrast", 1.0),
    ] {
        let mut r = Rig::new(256, 4);
        let m = r.media(rgba_frame(256, 4, |x, _| [x as u8, x as u8, x as u8, 255]));
        let mut c = clip(Source::Media(m));
        c.effects = vec![fx("basic").with(p, k)];
        r.put(0, c);
        let q = r.rgba(0.0);
        assert!(q[..256].windows(2).all(|w| w[1][0] >= w[0][0]), "{p} {k}");
    }
    let (r, gr) = ([200, 80, 60], |c: [u8; 4]| c[0].abs_diff(c[1]).max(c[1].abs_diff(c[2])));
    assert!(gr(on_color(r, fx("basic").with("saturation", 0.0))) <= 1);
    let base = gr([200, 80, 60, 255]);
    assert!(gr(on_color(r, fx("basic").with("saturation", 1.5))) > base + 30);
    // Vibrance prefers dull colours.
    let gain = |c: [u8; 3]| {
        let o = on_color(c, fx("basic").with("vibrance", 0.8));
        gr(o) as f32 / gr([c[0], c[1], c[2], 255]) as f32
    };
    assert!(gain([140, 120, 110]) > 1.4 && gain([230, 30, 20]) < 1.15);
    let w = on_color([128; 3], fx("basic").with("temperature", 0.5));
    assert!(w[0] > 135 && w[2] < 115, "{w:?}");
    let w = on_color([128; 3], fx("basic").with("tint", 1.0));
    assert!(w[1] < 126 && w[0] > 130 && w[2] > 130, "{w:?}");
}
#[test]
fn curves_wheels_hsl() {
    let curve = |p: &str, pts: Vec<[f32; 2]>| {
        let mut e = fx("curves");
        e.set(p, ParamValue::Curve(pts));
        e
    };
    let got = on_color([128, 128, 128], curve("master", vec![[0.0, 0.0], [128.0 / 255.0, 0.75], [1.0, 1.0]]));
    assert_near(got, [191, 191, 191, 255], 1);
    assert_near(on_color([128, 50, 200], curve("red", vec![[0.0, 1.0], [1.0, 0.0]])), [127, 50, 200, 255], 1);
    // Master goes first: white becomes mid grey, and then the green curve is read at mid grey.
    let mut e = curve("master", vec![[0.0, 0.0], [1.0, 0.5]]);
    e.set("green", ParamValue::Curve(vec![[0.0, 0.0], [0.5, 0.2], [1.0, 1.0]]));
    assert_near(on_color([255; 3], e), [128, 51, 128, 255], 1);

    let wheel = |p: &str, c: [f32; 4]| {
        let mut e = fx("wheels");
        e.set(p, ParamValue::Color(c.into()));
        e
    };
    let lift = wheel("shadows", [0.5, 0.0, 0.0, 0.0]);
    assert!(on_color([0; 3], lift.clone())[0] >= 30 && on_color([255; 3], lift)[0] == 255);
    let gamma = wheel("midtones", [0.0, 0.0, 0.0, 0.5]);
    assert!(
        on_color([0; 3], gamma.clone())[0] == 0
            && on_color([255; 3], gamma.clone())[0] == 255
            && on_color([128; 3], gamma)[0] > 150
    );
    let gain = wheel("highlights", [0.0, 0.0, -0.4, 0.0]);
    assert!(on_color([0; 3], gain.clone())[2] == 0);
    assert_near(on_color([255; 3], gain), [255, 255, 204, 255], 1);

    // Only the chosen hue changes.
    let e = fx("hsl").with("red_s", -1.0).with("blue_h", 1.0).with("green_l", -1.0);
    let red = on_color([220, 40, 40], e.clone());
    assert!(red[0].abs_diff(red[1]) <= 1 && red[1].abs_diff(red[2]) <= 1, "{red:?}");
    let blue = on_color([40, 40, 220], e.clone());
    assert!(blue[0] > 100 && blue[2] > 200, "towards purple: {blue:?}");
    assert!(on_color([40, 220, 40], e.clone())[1] < 150);
    assert_near(on_color([220, 220, 40], e.clone()), [220, 220, 40, 255], 1);
    assert_near(on_color([128; 3], e), [128, 128, 128, 255], 0);
}
#[test]
fn luts() {
    let d = tempfile::tempdir().unwrap();
    let write = |n: &str, s: String| {
        let p = d.path().join(n);
        std::fs::write(&p, s).unwrap();
        let mut e = fx("lut");
        e.set("file", ParamValue::File(Some(p)));
        e
    };
    let grid = |n: usize, f: &dyn Fn([f32; 3]) -> [f32; 3]| {
        (0..n.pow(3))
            .map(|i| {
                let c = f([i % n, i / n % n, i / n / n].map(|v| v as f32 / (n - 1) as f32));
                format!("{} {} {}\n", c[0], c[1], c[2])
            })
            .collect::<String>()
    };
    let c = [200, 90, 30];
    let id = write("id.cube", format!("LUT_3D_SIZE 5\n{}", grid(5, &|c| c)));
    assert!(max_diff(&graded(96, 54, vec![id.clone()]).rgba(0.0), &graded(96, 54, vec![]).rgba(0.0)) <= 1);
    // Swapping channels is linear, so the interpolation must be exact.
    let swap = write("swap.cube", format!("LUT_3D_SIZE 3\n{}", grid(3, &|c| [c[2], c[0], c[1]])));
    assert_near(on_color(c, swap.clone()), [30, 200, 90, 255], 1);
    assert_near(on_color(c, swap.with("intensity", 0.5)), [115, 145, 60, 255], 1);
    let wide = write("domain.cube", format!("LUT_3D_SIZE 2\nDOMAIN_MAX 2 2 2\n{}", grid(2, &|c| c)));
    assert_near(on_color(c, wide), [100, 45, 15, 255], 1);
    let one = write("one.cube", "LUT_1D_SIZE 3\n1 0 0\n.5 .5 .5\n0 1 1\n".into());
    assert_near(on_color(c, one), [55, 90, 30, 255], 1);
    // Bad ones: a warning, once, and the picture as it was.
    let bad = write("bad.cube", "LUT_3D_SIZE 9\n0 0 0\n".into());
    let mut r = graded(32, 18, vec![bad]);
    let plain = graded(32, 18, vec![]).rgba(0.0);
    assert_eq!(r.rgba(0.0), plain);
    assert_eq!(r.rgba(1.0), plain);
    let w = r.c.take_warnings();
    assert!(w.len() == 1 && w[0].contains("bad.cube"), "{w:?}");
    let mut e = fx("lut");
    e.set("file", ParamValue::File(Some(d.path().join("none.cube"))));
    r.project.seq_mut().video[0].clips[0].effects = vec![e];
    assert_eq!(r.rgba(0.0), plain);
    assert_eq!(r.c.take_warnings().len(), 1);
}
#[test]
fn simple_colour_effects() {
    let y = (0.2126 * srgb_to_linear(200.0 / 255.0)
        + 0.7152 * srgb_to_linear(90.0 / 255.0)
        + 0.0722 * srgb_to_linear(30.0 / 255.0))
    .min(1.0);
    let g = (linear_to_srgb(y) * 255.0).round() as u8;
    assert_near(on_color([200, 90, 30], fx("black_white")), [g, g, g, 255], 1);
    assert_near(on_color([200, 90, 30], fx("invert")), [55, 165, 225, 255], 1);
    assert_near(on_color([0; 3], fx("duotone")), [26, 13, 77, 255], 1);
    assert_near(on_color([255; 3], fx("duotone")), [255, 217, 153, 255], 1);
}
#[test]
fn keys_animate_effects() {
    let mut e = fx("basic");
    e.set(
        "exposure",
        ParamValue::Float(Animated::from(0.0).with_key(secs(0.0), 0.0, Interp::Linear).with_key(
            secs(2.0),
            -2.0,
            Interp::Linear,
        )),
    );
    let mut r = Rig::new(8, 8);
    let mut c = Clip::new("c", solid([200; 3]).source, secs(5.0), secs(4.0));
    c.effects = vec![e];
    r.put(0, c);
    for (t, ev) in [(5.0, 0.0f32), (6.0, -1.0), (7.5, -2.0)] {
        let v = (linear_to_srgb(srgb_to_linear(200.0 / 255.0) * ev.exp2()) * 255.0).round() as u8;
        assert_near(r.rgba(t)[0], [v, v, v, 255], 1);
    }
}
#[test]
fn blur_is_a_gaussian_and_keeps_light() {
    for (radius, n) in [(6.0f32, 128usize), (40.0, 256), (200.0, 1024)] {
        // A bright column on black, one dimension is enough to measure it.
        let mut r = Rig::new(n as u32, 16);
        let c0 = n as u32 / 2;
        let m = r.media(rgba_frame(
            n as u32,
            16,
            |x, _| if x.abs_diff(c0) < 4 { [255; 4] } else { [0, 0, 0, 255] },
        ));
        let mut c = clip(Source::Media(m));
        c.effects = vec![fx("blur").with("radius", radius)];
        r.put(0, c);
        let row: Vec<f32> = r.linear(0.0)[8 * n..9 * n].iter().map(|p| p[0]).collect();
        let sum: f32 = row.iter().sum();
        assert!((sum - 7.0).abs() < 0.15, "{radius}: light {sum}");
        let m = row.iter().enumerate().map(|(i, v)| i as f32 * v).sum::<f32>() / sum;
        let s = (row.iter().enumerate().map(|(i, v)| (i as f32 - m).powi(2) * v).sum::<f32>() / sum).sqrt();
        assert!((m - c0 as f32).abs() < 0.3, "{radius}: centre {m}");
        assert!((s - radius * 0.5).abs() < radius * 0.04 + 0.4, "{radius}: sigma {s}");
    }
}
#[test]
fn blur_does_not_darken_the_border() {
    let mut r = Rig::new(64, 64);
    let mut c = solid([200, 100, 50]);
    c.effects = vec![fx("blur").with("radius", 60.0)];
    r.put(0, c);
    for p in r.rgba(0.0) {
        assert_near(p, [200, 100, 50, 255], 1);
    }
}
#[test]
fn sharpen_vignette_grain_pixelate() {
    // An edge gets steeper on both sides and far from it nothing changes.
    let mut r = Rig::new(64, 16);
    let m =
        r.media(rgba_frame(64, 16, |x, _| if x < 32 { [100, 100, 100, 255] } else { [160, 160, 160, 255] }));
    let mut c = clip(Source::Media(m));
    c.effects = vec![fx("sharpen").with("amount", 1.0)];
    r.put(0, c);
    let p = r.rgba(0.0);
    assert!(
        p[8 * 64 + 31][0] < 90
            && p[8 * 64 + 32][0] > 170
            && p[8 * 64 + 5][0].abs_diff(100) <= 1
            && p[8 * 64 + 60][0].abs_diff(160) <= 1
    );

    let v = |amount: f32| {
        let mut r = Rig::new(64, 36);
        let mut c = solid([128; 3]);
        c.effects = vec![fx("vignette").with("amount", amount)];
        r.put(0, c);
        let p = r.rgba(0.0);
        (p[18 * 64 + 32][0], p[0][0])
    };
    assert!(v(0.5).0 == 128 && v(0.5).1 < 110 && v(1.0).1 < 60 && v(-0.5).0 == 128 && v(-0.5).1 > 160);

    let g = |t: f64| {
        let mut r = Rig::new(128, 128);
        let mut c = solid([128; 3]);
        c.effects = vec![fx("grain").with("amount", 0.5)];
        r.put(0, c);
        r.rgba(t)
    };
    let (a, b) = (g(1.0), g(1.0 + 1.0 / 30.0));
    assert_eq!(a, g(1.0));
    assert!(max_diff(&a, &b) > 20);
    let dev = (a.iter().map(|p| (p[0] as f32 - 128.0).powi(2)).sum::<f32>() / a.len() as f32).sqrt();
    assert!((mean(&a)[0] - 128.0).abs() < 1.0 && dev > 5.0 && dev < 25.0, "{} {dev}", mean(&a)[0]);

    // Blocks are flat and have the average of what they cover.
    let mut r = Rig::new(64, 64);
    let m = r.media(rgba_frame(64, 64, |x, _| {
        let v = if x / 2 % 2 == 0 { 255 } else { 0 };
        [v, v, v, 255]
    }));
    let mut c = clip(Source::Media(m));
    c.effects = vec![fx("pixelate").with("size", 16.0)];
    r.put(0, c);
    for p in r.rgba(0.0) {
        assert_near(p, [188, 188, 188, 255], 2);
    }
}
#[test]
fn chromatic_and_mirror() {
    let mut r = Rig::new(200, 20);
    let m =
        r.media(rgba_frame(200, 20, |x, _| if (149..151).contains(&x) { [255; 4] } else { [0, 0, 0, 255] }));
    let mut c = clip(Source::Media(m));
    c.effects = vec![fx("chromatic").with("amount", 20.0)];
    r.put(0, c);
    let p = r.linear(0.0);
    let at = |i: usize| {
        let row = &p[10 * 200..11 * 200];
        row.iter().enumerate().map(|(x, v)| (x as f32 + 0.5) * v[i]).sum::<f32>()
            / row.iter().map(|v| v[i]).sum::<f32>()
    };
    // At half of the way to the border the shift is half: 10 px more, scaled by the growth itself.
    assert!(
        at(0) > 159.0 && at(0) < 164.0 && (at(1) - 150.0).abs() < 0.1 && at(2) > 139.0 && at(2) < 142.5,
        "{} {} {}",
        at(0),
        at(1),
        at(2)
    );
    r.project.seq_mut().video[0].clips[0].effects = vec![fx("mirror")];
    let p = r.rgba(0.0);
    assert!(p[49][0] == 255 && p[50][0] == 255 && p[149][0] == 0);
}
#[test]
fn chroma_key_on_uneven_green() {
    let (w, h) = (192, 108);
    let mut r = Rig::new(w, h);
    let m = r.media(rgba_frame(w, h, |x, y| green_screen(x, y, w, h)));
    let mut c = clip(Source::Media(m));
    c.effects = vec![fx("chroma_key")];
    r.put(0, c);
    let p = pixels(&r.picture_with(0.0, &RenderOptions { transparent: true, ..RenderOptions::new((w, h)) }));
    let at = |u: f32, v: f32| p[(v * h as f32) as usize * w as usize + (u * w as f32) as usize];
    for (u, v) in [(0.02, 0.02), (0.98, 0.02), (0.02, 0.98), (0.3, 0.3), (0.95, 0.9), (0.4, 0.1)] {
        assert!(at(u, v)[3] < 8, "screen at {u},{v}: {:?}", at(u, v));
    }
    assert_near(at(0.5, 0.4), [219, 188, 140, 255], 3);
    assert_near(at(0.45, 0.9), [63, 76, 140, 255], 3);
    assert_near(at(0.5, 0.9), [242, 242, 242, 255], 1);
    // No visible pixel is still clearly green.
    let green = p.iter().filter(|c| c[3] > 128 && c[1] as i32 > c[0].max(c[2]) as i32 + 40).count();
    assert!(green < 6, "{green} green pixels");
}
#[test]
fn round_corners_border() {
    let mut r = Rig::new(100, 60);
    let mut c = solid([0, 0, 255]);
    let mut e = fx("round_corners").with("radius", 0.5).with("border", 6.0);
    e.set("color", ParamValue::Color([1.0, 0.0, 0.0, 1.0].into()));
    c.effects = vec![e];
    r.put(0, c);
    let p = r.rgba(0.0);
    let at = |x: usize, y: usize| p[y * 100 + x];
    assert_eq!(
        (at(1, 1), at(50, 2), at(50, 30), at(2, 30)),
        ([0, 0, 0, 255], [255, 0, 0, 255], [0, 0, 255, 255], [255, 0, 0, 255])
    );
    // Half a turn on each side: area of a stadium.
    let lit: f32 = r.linear(0.0).iter().map(|p| p[0] + p[2]).sum();
    let want = 40.0 * 60.0 + std::f32::consts::PI * 900.0;
    assert!((lit - want).abs() < 12.0, "{lit} {want}");
}
#[test]
fn glow_and_shadow_go_out_of_the_clip() {
    let small = |e: Effect, bg: [f32; 3], transparent: bool| {
        let mut r = Rig::new(200, 200);
        r.project.seq_mut().settings.background = bg;
        let mut c = solid([255, 255, 255]);
        c.transform.scale = Vec2::splat(0.3).into();
        c.effects = vec![e];
        r.put(0, c);
        pixels(&r.picture_with(0.0, &RenderOptions { transparent, ..RenderOptions::new((200, 200)) }))
    };
    let at = |p: &[[u8; 4]], x: usize, y: usize| p[y * 200 + x];
    let sh = |blur: f32| fx("drop_shadow").with("distance", 20.0).with("blur", blur);
    let p = small(sh(0.0), [1.0; 3], false);
    // 70 % black, straight down: 255 × enc(0.3).
    let v = (linear_to_srgb(0.3) * 255.0).round() as u8;
    assert_near(at(&p, 100, 140), [v, v, v, 255], 1);
    assert!(at(&p, 100, 155) == [255; 4] && at(&p, 65, 100) == [255; 4] && at(&p, 100, 100) == [255; 4]);
    let p = small(sh(0.0).with("angle", 0.0), [1.0; 3], false);
    assert!(at(&p, 140, 100)[0] < 200 && at(&p, 100, 140)[0] == 255);
    let p = small(sh(30.0), [0.0; 3], true);
    let a = at(&p, 100, 150);
    assert!(a[3] > 60 && a[3] < 130 && a[0] == 0, "half of the shadow at its border: {a:?}");
    let p = small(fx("glow").with("intensity", 1.0), [0.0; 3], true);
    let g = at(&p, 100, 136);
    assert!(g[3] > 30 && at(&p, 100, 190)[3] == 0 && at(&p, 100, 100) == [255; 4], "{g:?}");
    // A threshold above the picture turns it off.
    assert_eq!(at(&small(fx("glow").with("threshold", 1.5), [0.0; 3], true), 100, 136), [0; 4]);
}
#[test]
fn shadow_of_something_outside_the_canvas() {
    let mut r = Rig::new(100, 100);
    r.project.seq_mut().settings.background = [1.0; 3];
    let mut c = solid([255; 3]);
    c.transform.position = Vec2::new(-100.0, 0.0).into();
    c.effects = vec![fx("drop_shadow").with("distance", 30.0).with("angle", 0.0).with("blur", 0.0)];
    r.put(0, c);
    let p = r.rgba(0.0);
    assert!(p[50 * 100 + 15][0] < 180 && p[50 * 100 + 40][0] == 255, "{:?}", p[50 * 100 + 15]);
}
#[test]
fn effects_stack_in_order() {
    let run = |a: Effect, b: Effect| {
        let mut r = Rig::new(8, 8);
        let mut c = solid([200, 50, 50]);
        c.effects = vec![a, b];
        r.put(0, c);
        r.rgba(0.0)[0]
    };
    let (e, i) = (fx("basic").with("exposure", -2.0), fx("invert"));
    let (x, y) = (run(e.clone(), i.clone()), run(i, e));
    assert!(x[1] > 200 && y[1] < 130, "{x:?} {y:?}");
    // Long stacks, more than a pass can hold, with a filter in the middle.
    let mut r = Rig::new(16, 16);
    let mut c = solid([200, 50, 50]);
    c.effects = (0..40).map(|i| if i % 7 == 3 { fx("blur") } else { fx("invert") }).collect();
    let inversions = c.effects.iter().filter(|e| e.kind == "invert").count();
    r.put(0, c);
    assert_near(
        r.rgba(0.0)[40],
        if inversions % 2 == 0 { [200, 50, 50, 255] } else { [55, 205, 205, 255] },
        1,
    );
}

// ---- Masks, adjustment, nesting

fn mask(shape: MaskShape, size: Vec2) -> Mask {
    Mask {
        shape,
        center: Vec2::splat(0.5).into(),
        size: size.into(),
        rotation: 0.0.into(),
        feather: 0.0.into(),
        invert: false,
    }
}
#[test]
fn masks() {
    let lit = |masks: Vec<Mask>, k: f32| {
        let mut r = Rig::new(200, 100);
        let mut c = solid([255; 3]);
        c.masks = masks;
        c.transform.scale = Vec2::splat(k).into();
        r.put(0, c);
        let p = r.linear(0.0);
        (p.iter().map(|p| p[0]).sum::<f32>(), p)
    };
    let rect = mask(MaskShape::Rect, Vec2::new(0.5, 0.4));
    assert!((lit(vec![rect.clone()], 1.0).0 - 4000.0).abs() < 5.0);
    assert!((lit(vec![rect.clone()], 0.5).0 - 1000.0).abs() < 10.0);
    assert!((lit(vec![Mask { invert: true, ..rect.clone() }], 1.0).0 - 16000.0).abs() < 5.0);
    let turned = lit(vec![Mask { rotation: 90.0.into(), ..rect.clone() }], 1.0);
    assert!(
        (turned.0 - 40.0 * 100.0).abs() < 60.0
            && turned.1[50 * 200 + 85][0] > 0.9
            && turned.1[50 * 200 + 60][0] < 0.1
    );
    let e = lit(vec![mask(MaskShape::Ellipse, Vec2::new(0.4, 0.4))], 1.0).0;
    assert!((e - std::f32::consts::PI * 40.0 * 20.0).abs() < 25.0, "{e}");
    let tri = mask(
        MaskShape::Polygon(vec![Vec2::new(0.1, 0.1), Vec2::new(0.9, 0.1), Vec2::new(0.1, 0.9)]),
        Vec2::ONE,
    );
    let t = lit(vec![tri.clone()], 1.0).0;
    assert!((t - 0.5 * 160.0 * 80.0).abs() < 30.0, "{t}");
    let moved = lit(vec![Mask { center: Vec2::new(0.55, 0.5).into(), ..tri }], 1.0).1;
    assert!(moved[50 * 200 + 24][0] < 0.01 && moved[50 * 200 + 36][0] > 0.99);
    // Two apart add up; the same twice is the same.
    let (l, r) = (
        Mask { center: Vec2::new(0.25, 0.5).into(), size: Vec2::splat(0.2).into(), ..rect.clone() },
        Mask { center: Vec2::new(0.75, 0.5).into(), size: Vec2::splat(0.2).into(), ..rect.clone() },
    );
    assert!(
        (lit(vec![l.clone(), r], 1.0).0 - 1600.0).abs() < 5.0
            && (lit(vec![l.clone(), l], 1.0).0 - 800.0).abs() < 5.0
    );
    // Soft border: half at the edge, as wide as asked.
    let f = lit(vec![Mask { feather: 0.2.into(), ..rect.clone() }], 1.0).1;
    let v = |x: usize| f[50 * 200 + x][0];
    assert!(
        (v(49) + v(50) - 1.0).abs() < 0.05 && v(39) < 0.01 && v(61) > 0.99 && v(45) > 0.05 && v(45) < 0.4
    );
    assert_eq!(lit(vec![mask(MaskShape::Polygon(vec![Vec2::ZERO]), Vec2::ONE)], 1.0).0, 0.0);
}
#[test]
fn adjustment_changes_what_is_below() {
    let mut r = Rig::new(100, 100);
    r.put(0, solid([200, 50, 50]));
    let mut c = clip(Source::Adjustment);
    c.effects = vec![fx("invert")];
    c.transform.crop = [0.0, 0.0, 0.5, 0.0].into();
    r.put(1, c);
    r.put(2, {
        let mut c = solid([0, 255, 0]);
        c.transform.scale = Vec2::splat(0.2).into();
        c
    });
    let p = r.rgba(0.0);
    assert_near(p[10 * 100 + 10], [55, 205, 205, 255], 1);
    assert_near(p[10 * 100 + 90], [200, 50, 50, 255], 1);
    assert_near(p[50 * 100 + 50], [0, 255, 0, 255], 0);
    // Half opacity is half of each in linear light.
    r.project.seq_mut().video[1].clips[0].transform.opacity = 0.5.into();
    let m = |a: u8, b: u8| {
        (linear_to_srgb((srgb_to_linear(a as f32 / 255.0) + srgb_to_linear(b as f32 / 255.0)) * 0.5) * 255.0)
            .round() as u8
    };
    assert_near(r.rgba(0.0)[10 * 100 + 10], [m(200, 55), m(50, 205), m(50, 205), 255], 1);
    // Blur with a mask: only inside, and it sees what is around.
    r.clear();
    let m = r.media(rgba_frame(100, 100, |x, _| if x < 50 { [0, 0, 0, 255] } else { [255; 4] }));
    r.put(0, clip(Source::Media(m)));
    let mut c = clip(Source::Adjustment);
    c.effects = vec![fx("blur").with("radius", 20.0)];
    c.masks = vec![mask(MaskShape::Rect, Vec2::new(1.0, 0.5))];
    r.put(1, c);
    let p = r.linear(0.0);
    assert!(
        p[10 * 100 + 45][0] == 0.0
            && p[50 * 100 + 45][0] > 0.2
            && p[50 * 100 + 45][0] < 0.45
            && p[50 * 100 + 10][0] < 0.01
    );
}
#[test]
fn nested_sequences() {
    let mut r = Rig::new(200, 100);
    let mut inner = Sequence::new(
        "in",
        SequenceSettings { width: 50, height: 50, background: [1.0, 1.0, 0.0], ..Default::default() },
    );
    let mut c = solid([255, 0, 0]);
    c.transform.scale = Vec2::splat(0.5).into();
    c.start = secs(1.0);
    inner.video[0].clips.push(c);
    let id = inner.id;
    r.project.sequences.push(inner);
    r.put(0, solid([0, 0, 255]));
    let mut n = clip(Source::Sequence(id));
    n.source_in = secs(0.5);
    r.put(1, n);
    assert_near(r.rgba(0.0)[50 * 200 + 100], [0, 0, 255, 255], 0);
    let p = r.rgba(1.0);
    // 50×50 fits as 100×100, and the red square is half of it. Around it there is nothing, not its background.
    assert_eq!(p.iter().filter(|c| **c == [255, 0, 0, 255]).count(), 50 * 50);
    assert_eq!(p[10 * 200 + 100], [0, 0, 255, 255]);
    // A loop is ignored instead of hanging.
    let outer = r.project.active;
    r.project.sequence_mut(id).unwrap().video[1].clips.push(clip(Source::Sequence(outer)));
    assert_eq!(r.rgba(1.0)[50 * 200 + 100], [255, 0, 0, 255]);
    let need = Compositor::needed_frames(&r.project, outer, secs(1.0));
    assert!(need.is_empty());
}
/// Pushed out by the next clip, a compound one is still there, although its inner timeline is over.
#[test]
fn a_compound_clip_stays_on_its_last_frame_while_it_leaves() {
    let mut r = Rig::new(100, 50);
    let mut inner = Sequence::new("in", SequenceSettings { width: 100, height: 50, ..Default::default() });
    for (at, c) in [(0.0, [0, 255, 0]), (1.0, [255, 0, 0])] {
        let mut c = solid(c);
        (c.start, c.duration) = (secs(at), secs(1.0));
        inner.video[0].clips.push(c);
    }
    let mut a = clip(Source::Sequence(inner.id));
    a.duration = secs(2.0);
    a.source_len = Some(secs(2.0));
    r.project.sequences.push(inner);
    let mut b = solid([0, 0, 255]);
    b.start = secs(2.0);
    b.transition_in = Some(Transition { kind: TransitionKind::WipeLeft, duration: secs(1.0) });
    r.put(0, a);
    r.put(0, b);
    for t in [1.6, 1.99, 2.01, 2.3] {
        let p = r.rgba(t);
        let seen = p.iter().filter(|c| **c == [255, 0, 0, 255] || **c == [0, 0, 255, 255]).count();
        assert!(seen > 98 * 50, "{t}: {seen}");
        assert!(p.iter().any(|c| *c == [255, 0, 0, 255]), "{t}");
    }
}
#[test]
fn scenes_are_asked_with_their_size_and_time() {
    struct Red(Vec<((u32, u32), Time)>);
    impl SceneSource for Red {
        fn scene(&mut self, _: &Project, _: SceneId, t: Time, size: (u32, u32)) -> Option<GpuImage> {
            self.0.push((size, t));
            let px: Vec<u8> = (0..size.0 * size.1)
                .flat_map(|i| if i % size.0 < size.0 / 2 { [255, 0, 0, 255] } else { [0; 4] })
                .collect();
            let t = gpu().upload_rgba8(size.0, size.1, &px, true, false, "scene");
            Some(t)
        }
    }
    let mut r = Rig::new(100, 50);
    r.put(0, solid([0, 255, 0]));
    let mut c = clip(Source::Scene(SceneId::new()));
    c.transform.scale = Vec2::splat(0.5).into();
    c.source_in = secs(2.0);
    r.put(1, c);
    let mut s = Red(vec![]);
    let p = pixels(&r.c.render(
        &r.project,
        r.project.active,
        secs(1.0),
        &RenderOptions::new((200, 100)),
        &mut r.stills,
        &mut s,
    ));
    assert_eq!(s.0, [((100, 50), secs(3.0))]);
    assert_eq!(
        (p[50 * 200 + 60], p[50 * 200 + 140], p[0]),
        ([255, 0, 0, 255], [0, 255, 0, 255], [0, 255, 0, 255])
    );
    r.rgba(0.0);
    assert!(r.c.is_incomplete());
}

// ---- Transitions

#[test]
fn transitions_begin_and_end_clean() {
    let (w, h) = (80, 60);
    let mk = |kind, both: bool, out: bool| {
        let mut r = Rig::new(w, h);
        let a = r.media(rgba_frame(w, h, |x, y| photo(x, y, w, h)));
        let b = r.media(rgba_frame(w, h, |x, y| {
            let p = photo(w - 1 - x, y, w, h);
            [p[2], p[0], p[1], 255]
        }));
        let tr = Some(Transition { kind, duration: secs(2.0) });
        let (mut x, mut y) = (
            Clip::new("a", Source::Media(a), secs(0.0), secs(4.0)),
            Clip::new("b", Source::Media(b), secs(4.0), secs(4.0)),
        );
        if out {
            x.transition_out = tr;
            r.put(0, x);
        } else {
            y.transition_in = tr;
            if both {
                r.put(0, x);
            }
            r.put(0, y);
        }
        r
    };
    let plain = |second: bool| {
        let mut r = mk(TransitionKind::Dissolve, true, false);
        r.rgba(if second { 7.0 } else { 1.0 })
    };
    let (a, b) = (plain(false), plain(true));
    let black = vec![[0, 0, 0, 255]; a.len()];
    for kind in TransitionKind::ALL {
        let mut r = mk(kind, true, false);
        // Progress 0 is exactly the first picture, and just before the end it is almost the second.
        assert!(max_diff(&r.rgba(4.0), &a) <= 1, "{kind:?} at 0");
        let d: f32 = r
            .rgba(5.9999)
            .iter()
            .flatten()
            .zip(b.iter().flatten())
            .map(|(x, y)| x.abs_diff(*y) as f32)
            .sum::<f32>()
            / (a.len() * 4) as f32;
        assert!(d < 1.0, "{kind:?} at 1: {d}");
        let m = r.rgba(5.0);
        assert!(m.iter().all(|p| p[3] == 255), "{kind:?} lets the background through");
        assert!(max_diff(&m, &a) > 20 && max_diff(&m, &b) > 20, "{kind:?} at 0.5");
        // From nothing and to nothing.
        let mut r = mk(kind, false, false);
        assert!(max_diff(&r.rgba(4.0), &black) <= 1, "{kind:?} from nothing");
        assert!(
            mean(&r.rgba(5.9999)).iter().zip(mean(&b)).all(|(x, y)| (x - y).abs() < 1.0),
            "{kind:?} from nothing, end"
        );
        let mut r = mk(kind, false, true);
        assert!(max_diff(&r.rgba(2.0), &a) <= 1, "{kind:?} to nothing");
        let end = mean(&r.rgba(3.9999));
        assert!(end[0] < 1.5 && end[1] < 1.5, "{kind:?} to nothing, end: {end:?}");
    }
}
#[test]
fn transitions_in_the_middle() {
    let at = |kind, x: usize, y: usize| {
        let mut r = Rig::new(100, 100);
        r.put(0, Clip::new("a", solid([255, 0, 0]).source, secs(0.0), secs(4.0)));
        let mut b = Clip::new("b", solid([0, 0, 255]).source, secs(4.0), secs(4.0));
        b.transition_in = Some(Transition { kind, duration: secs(2.0) });
        r.put(0, b);
        r.rgba(5.0)[y * 100 + x]
    };
    use TransitionKind::*;
    let (a, b) = ([255, 0, 0, 255], [0, 0, 255, 255]);
    let half = (linear_to_srgb(0.5) * 255.0).round() as u8;
    assert_near(at(Dissolve, 50, 50), [half, 0, half, 255], 1);
    assert_near(at(FadeBlack, 50, 50), [0, 0, 0, 255], 1);
    assert_near(at(FadeWhite, 50, 50), [255; 4], 1);
    for (k, first, second) in [
        (WipeLeft, (25, 50), (75, 50)),
        (WipeRight, (75, 50), (25, 50)),
        (WipeUp, (50, 25), (50, 75)),
        (WipeDown, (50, 75), (50, 25)),
        (SlideLeft, (25, 50), (75, 50)),
        (SlideRight, (75, 50), (25, 50)),
        (PushLeft, (25, 50), (75, 50)),
        (PushUp, (50, 25), (50, 75)),
        (Circle, (3, 3), (50, 50)),
    ] {
        assert_near(at(k, first.0, first.1), a, 1);
        assert_near(at(k, second.0, second.1), b, 1);
    }
    assert_near(at(Blur, 50, 50), [half, 0, half, 255], 2);
}
#[test]
fn transitions_keep_each_blend_mode() {
    let mut r = Rig::new(8, 8);
    r.put(0, solid([128; 3]));
    let mut a = Clip::new("a", solid([255, 0, 0]).source, secs(0.0), secs(4.0));
    a.blend = BlendMode::Multiply;
    let mut b = Clip::new("b", solid([0, 0, 255]).source, secs(4.0), secs(4.0));
    b.transition_in = Some(Transition { kind: TransitionKind::WipeLeft, duration: secs(2.0) });
    r.put(1, a);
    r.put(1, b);
    let p = r.rgba(5.0);
    assert_near(p[1], [128, 0, 0, 255], 1);
    assert_near(p[6], [0, 0, 255, 255], 1);
}

// ---- Text

fn ink(p: &[[u8; 4]], w: usize) -> Option<[usize; 4]> {
    let on = p.iter().enumerate().filter(|(_, c)| c[0] > 100).map(|(i, _)| (i % w, i / w));
    on.fold(None, |b: Option<[usize; 4]>, (x, y)| {
        Some(b.map_or([x, y, x, y], |b| [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)]))
    })
}
fn text(t: TextSource) -> Clip {
    clip(Source::Text(t))
}
#[test]
fn text_is_centred_tight_and_sharp() {
    let mut r = Rig::new(640, 360);
    let id = r.put(0, text(TextSource { text: "HOH".into(), size: 120.0, ..Default::default() }));
    let s = r.project.seq();
    let q = clip_quad(&r.project, s, s.clip(id).unwrap(), Time::ZERO);
    for k in [1usize, 2] {
        r.size = (640 * k as u32, 360 * k as u32);
        let p = r.rgba(0.0);
        let b = ink(&p, 640 * k).unwrap().map(|v| v as f32 / k as f32);
        // Side bearings are a few pixels; the quad hugs the letters.
        assert!((b[0] - q.corners[0].x).abs() < 14.0 && (b[2] - q.corners[2].x).abs() < 14.0, "{b:?} {q:?}");
        assert!(((b[0] + b[2]) * 0.5 - 320.0).abs() < 1.5 && b[1] > q.corners[0].y && b[3] < q.corners[2].y);
        // Height of capitals in Inter: 0.727 em.
        assert!((b[3] - b[1] - 0.727 * 120.0).abs() < 4.0, "{b:?}");
        // Sharp: few pixels that are neither ink nor background.
        let grey = p.iter().filter(|c| c[0] > 30 && c[0] < 225).count() as f32;
        let full = p.iter().filter(|c| c[0] > 225).count() as f32;
        assert!(grey / full < 0.08 / k as f32 + 0.01, "{k}: {}", grey / full);
    }
    // Enlarging the clip draws the letters again, it does not stretch them.
    r.size = (640, 360);
    r.clear();
    let mut c = text(TextSource { text: "HOH".into(), size: 30.0, ..Default::default() });
    c.transform.scale = Vec2::splat(4.0).into();
    r.put(0, c);
    let p = r.rgba(0.0);
    let (grey, full) = (
        p.iter().filter(|c| c[0] > 30 && c[0] < 225).count() as f32,
        p.iter().filter(|c| c[0] > 225).count() as f32,
    );
    assert!(grey / full < 0.09, "{}", grey / full);
}
#[test]
fn text_moves_by_fractions_of_a_pixel() {
    let centre = |d: Vec2| {
        let mut r = Rig::new(120, 80);
        let mut c = text(TextSource { text: "R".into(), size: 40.0, ..Default::default() });
        c.transform.position = d.into();
        r.put(0, c);
        let p = r.linear(0.0);
        let (mut s, mut m) = (0.0, Vec2::ZERO);
        for (i, v) in p.iter().enumerate() {
            s += v[0];
            m += Vec2::new((i % 120) as f32, (i / 120) as f32) * v[0];
        }
        m / s
    };
    let o = centre(Vec2::ZERO);
    for k in 1..8 {
        for axis in [Vec2::X, Vec2::Y] {
            let d = axis * k as f32 * 0.13;
            let got = centre(d) - o;
            // Letters are placed on sixteenths of a pixel: each of the two can be half of that off.
            assert!((got - d).abs().max_element() < 0.07, "{d} moved {got}");
        }
    }
}
#[test]
fn text_styles() {
    let base = TextSource { text: "HIH".into(), size: 80.0, ..Default::default() };
    let draw = |t: TextSource| {
        let mut r = Rig::new(400, 200);
        r.put(0, text(t));
        let p = r.rgba(0.0);
        (ink(&p, 400), p)
    };
    let plain = draw(base.clone()).0.unwrap();
    let o = draw(TextSource { outline_width: 6.0, outline_color: [1.0, 0.0, 0.0, 1.0], ..base.clone() });
    let b = o.0.unwrap();
    for (i, s) in [(0, -6i32), (1, -6), (2, 6), (3, 6)] {
        assert!((b[i] as i32 - plain[i] as i32 - s).abs() <= 1, "{b:?} {plain:?}");
    }
    assert_eq!(o.1[100 * 400 + b[0] + 2], [255, 0, 0, 255]);
    let boxed = draw(TextSource {
        box_color: [0.0, 1.0, 0.0, 1.0],
        box_padding: 20.0,
        box_radius: 0.0,
        ..base.clone()
    });
    let green: Vec<usize> =
        boxed.1.iter().enumerate().filter(|(_, c)| c[1] > 250).map(|(i, _)| i / 400).collect();
    assert!(
        (green[0] as i32 - 32).abs() <= 1 && (*green.last().unwrap() as i32 - 167).abs() <= 1,
        "96 + 2×20 pixels tall"
    );
    let sh = draw(TextSource {
        color: [0.0, 0.0, 0.0, 1.0],
        shadow_color: [1.0; 4],
        shadow_offset: Vec2::new(30.0, 0.0),
        shadow_blur: 0.0,
        text: "I".into(),
        ..base.clone()
    })
    .0
    .unwrap();
    let i = draw(TextSource { text: "I".into(), ..base.clone() }).0.unwrap();
    assert!((sh[0] as i32 - i[0] as i32 - 30).abs() <= 1 && sh[1].abs_diff(i[1]) <= 1);
    let left =
        draw(TextSource { text: "HHHH\nH".into(), align: TextAlign::Left, size: 40.0, ..base.clone() }).1;
    let right =
        draw(TextSource { text: "HHHH\nH".into(), align: TextAlign::Right, size: 40.0, ..base.clone() }).1;
    let low = |p: &[[u8; 4]]| ink(&p[105 * 400..], 400).unwrap();
    assert!(low(&left)[2] < 190 && low(&right)[0] > 210);
    let heart = draw(TextSource { text: "❤️".into(), ..base });
    assert!(
        heart.1.iter().any(|c| c[0] > 180 && c[1] < 90 && c[2] < 90),
        "red heart, needs a colour emoji font"
    );
}
#[test]
fn text_animations() {
    for a in TextAnimation::ALL {
        let t = TextSource {
            text: "Uno dos tres".into(),
            size: 40.0,
            animation: a,
            animation_time: secs(1.0),
            animate_out: true,
            ..Default::default()
        };
        let mut r = Rig::new(400, 120);
        r.put(0, text(t.clone()));
        let light = |r: &mut Rig, at: f64| r.linear(at).iter().map(|p| p[0]).sum::<f32>();
        let full = light(&mut r, 5.0);
        r.project.seq_mut().video[0].clips[0].source =
            Source::Text(TextSource { animation: TextAnimation::None, ..t });
        assert_eq!(light(&mut r, 5.0), full, "{a:?} ends as plain text");
        r.project.seq_mut().video[0].clips[0].source = Source::Text(TextSource {
            text: "Uno dos tres".into(),
            size: 40.0,
            animation: a,
            animation_time: secs(1.0),
            animate_out: true,
            ..Default::default()
        });
        if a == TextAnimation::None {
            continue;
        }
        assert_eq!(light(&mut r, 0.0), 0.0, "{a:?} begins with nothing");
        let (x, y) = (light(&mut r, 0.3), light(&mut r, 0.8));
        assert!(x > 0.0 && x < full * 0.95 && y > x, "{a:?}: {x} {y} {full}");
        assert!((light(&mut r, 9.7) - x).abs() < full * 0.01, "{a:?} leaves as it came");
    }
    // Word by word: at half of the time the first word is complete and the last has not begun.
    let mut r = Rig::new(400, 120);
    r.put(
        0,
        text(TextSource {
            text: "HHH HHH HHH".into(),
            size: 40.0,
            animation: TextAnimation::WordByWord,
            animation_time: secs(1.0),
            ..Default::default()
        }),
    );
    let (half, whole) = (r.rgba(0.4), r.rgba(2.0));
    let (h, w) = (ink(&half, 400).unwrap(), ink(&whole, 400).unwrap());
    assert!(h[0] == w[0] && h[2] < 260 && w[2] > 280, "{h:?} {w:?}");
}
#[test]
fn extreme_values_do_not_break_it() {
    let mut r = Rig::new(64, 36);
    let nan = f32::NAN;
    let mut odd = vec![];
    for s in [Vec2::ZERO, Vec2::splat(nan), Vec2::splat(1e9), Vec2::splat(-500.0), Vec2::new(0.0, 1.0)] {
        for src in [
            solid([255; 3]).source,
            Source::Text(TextSource { shadow_color: [1.0; 4], outline_width: 3.0, ..Default::default() }),
        ] {
            let mut c = clip(src);
            c.transform.scale = s.into();
            c.effects = vec![fx("blur"), fx("glow"), fx("drop_shadow"), fx("round_corners")];
            c.masks = vec![mask(MaskShape::Ellipse, Vec2::ZERO)];
            odd.push(c);
        }
    }
    let mut c = text(TextSource { size: 3000.0, text: "GRANDE".into(), ..Default::default() });
    c.transform.scale = Vec2::splat(20.0).into();
    odd.push(c);
    for c in odd {
        r.clear();
        r.put(0, c);
        let p = r.picture(0.0);
        gpu().read_f32(&p).unwrap();
    }
    for (w, h) in [(1, 1), (3, 200)] {
        r.size = (w, h);
        r.rgba(0.0);
    }
}
