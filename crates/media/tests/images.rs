//! Still pictures.
mod common;
use common::*;
use ve_core::{
    MediaKind, VideoFrame,
    frame::{Pixels, Transfer},
};
use ve_media::*;

fn rgba(f: &VideoFrame, x: usize, y: usize) -> [u8; 4] {
    match &f.pixels {
        Pixels::Rgba8(p) => p.data[y * p.stride + x * 4..][..4].try_into().unwrap(),
        Pixels::Rgba16(p) => std::array::from_fn(|c| p.data[y * p.stride + x * 8 + c * 2 + 1]),
        _ => panic!("images are RGBA"),
    }
}
fn close(a: [u8; 4], b: [u8; 4], e: i32) -> bool {
    a.iter().zip(b).all(|(a, b)| (*a as i32 - b as i32).abs() <= e)
}

#[test]
fn saving_and_loading() {
    let d = tempfile::tempdir().unwrap();
    // Left half opaque orange, right half at half alpha.
    let px: Vec<u8> =
        (0..64 * 32).flat_map(|i| [200, 100, 50, if i % 64 < 32 { 255 } else { 128 }]).collect();
    let (png, jpg) = (d.path().join("a.png"), d.path().join("a.JPG"));
    save_image(&png, 64, 32, &px).unwrap();
    save_image(&jpg, 64, 32, &px).unwrap();
    let f = load_image(&png).unwrap();
    assert!(matches!(&f.pixels, Pixels::Rgba8(p) if p.data == px) && f.transfer == Transfer::Srgb);
    let f = load_image(&jpg).unwrap();
    assert!(
        close(rgba(&f, 8, 16), [200, 100, 50, 255], 3) && close(rgba(&f, 56, 16), [100, 50, 25, 255], 3),
        "{:?}",
        rgba(&f, 56, 16)
    );
    assert_eq!((probe(&png).unwrap().1.has_alpha, probe(&jpg).unwrap().1.has_alpha), (true, false));
    // Mistakes create nothing.
    for (name, n) in [("b.png", 10), ("b.bmp", px.len()), ("no/folder/b.png", px.len())] {
        assert!(save_image(&d.path().join(name), 64, 32, &px[..n]).is_err(), "{name}");
    }
    std::fs::create_dir(d.path().join("c.png")).unwrap();
    assert!(save_image(&d.path().join("c.png"), 64, 32, &px).is_err());
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 3);
}

#[test]
fn every_format_and_orientation() {
    let Some(d) = Files::new() else { return };
    // Red, green / blue, white.
    let (w, h) = (80usize, 40usize);
    let corner = |x: usize, y: usize| match (x < w / 2, y < h / 2) {
        (true, true) => [255, 0, 0, 255],
        (false, true) => [0, 255, 0, 255],
        (true, false) => [0, 0, 255, 255],
        _ => [255, 255, 255, 255],
    };
    let px: Vec<u8> = (0..w * h).flat_map(|i| corner(i % w, i / w)).collect();
    let src = d.path("s.png");
    save_image(&src, w as u32, h as u32, &px).unwrap();
    for (name, options) in [
        ("a.jpg", "-q:v 1 -pix_fmt yuvj444p"),
        ("a.webp", "-lossless 1"),
        ("a.tiff", ""),
        ("a.bmp", "-pix_fmt bgr24"),
        ("a.gif", "-frames:v 1"),
        ("b.png", "-pix_fmt rgba64be"),
    ] {
        if name == "a.webp" && !d.can_encode("libwebp") {
            continue;
        }
        let p = d.make(name, &format!("-i {} {options}", src.display()));
        let (kind, i) = probe(&p).unwrap();
        assert_eq!((kind, i.width, i.height, i.duration.0), (MediaKind::Image, 80, 40, 0), "{name}");
        let f = load_image(&p).unwrap();
        assert_eq!(matches!(f.pixels, Pixels::Rgba16(_)), name == "b.png", "{name}");
        for (x, y) in [(10, 10), (70, 10), (10, 30), (70, 30)] {
            assert!(close(rgba(&f, x, y), corner(x, y), 8), "{name}: {:?}", rgba(&f, x, y));
        }
    }
    // Phones write how the camera was held. Exif 6: turn clockwise to see it.
    let jpg = std::fs::read(d.path("a.jpg")).unwrap();
    let exif = |v: u8| {
        [
            &[0xff, 0xd8, 0xff, 0xe1, 0, 34][..],
            b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0",
            &[v, 0, 0, 0, 0, 0, 0],
            &jpg[2..],
        ]
        .concat()
    };
    // Corner that ends at the top left, by orientation.
    for (v, first) in [
        (1, [255, 0, 0, 255]),
        (2, [0, 255, 0, 255]),
        (3, [255, 255, 255, 255]),
        (6, [0, 0, 255, 255]),
        (8, [0, 255, 0, 255]),
    ] {
        let p = d.path("o.jpg");
        std::fs::write(&p, exif(v)).unwrap();
        let (f, i) = (load_image(&p).unwrap(), probe(&p).unwrap().1);
        assert_eq!(
            ((f.width, f.height), (i.width, i.height)),
            if v > 4 { ((40, 80), (40, 80)) } else { ((80, 40), (80, 40)) },
            "{v}"
        );
        assert!(close(rgba(&f, 5, 5), first, 8), "{v}: {:?}", rgba(&f, 5, 5));
    }
    // A name that lies is not a problem; an animated GIF is a video.
    std::fs::copy(d.path("a.tiff"), d.path("lie.jpg")).unwrap();
    assert_eq!(load_image(&d.path("lie.jpg")).unwrap().width, 80);
    let g = d.make("anim.gif", "-f lavfi -i testsrc=s=64x64:r=10:d=1");
    assert_eq!(probe(&g).unwrap().0, MediaKind::Video);
    std::fs::write(d.path("cut.jpg"), &jpg[..30]).unwrap();
    assert!(format!("{:#}", load_image(&d.path("cut.jpg")).unwrap_err()).contains("la imagen «cut.jpg»"));
}

#[test]
fn wide_colour_photos_become_srgb() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("p3.png");
    let mut out = vec![];
    let mut e = image::codecs::png::PngEncoder::new(&mut out);
    image::ImageEncoder::set_icc_profile(&mut e, moxcms::ColorProfile::new_display_p3().encode().unwrap())
        .unwrap();
    image::ImageEncoder::write_image(
        e,
        &[200u8, 100, 50, 255].repeat(16),
        4,
        4,
        image::ExtendedColorType::Rgba8,
    )
    .unwrap();
    std::fs::write(&p, out).unwrap();
    // Value worked out by hand with the matrices of both spaces.
    let got = rgba(&load_image(&p).unwrap(), 1, 1);
    assert!(close(got, expected([200.0, 100.0, 50.0]), 1), "{got:?} {:?}", expected([200.0, 100.0, 50.0]));
}
/// Display P3 to sRGB.
fn expected(c: [f64; 3]) -> [u8; 4] {
    let l = c.map(|v| {
        let v = v / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055f64).powf(2.4) }
    });
    let m = [[1.2249, -0.2247, 0.0], [-0.0420, 1.0419, 0.0], [-0.0197, -0.0786, 1.0979]];
    let o = m.map(|r: [f64; 3]| {
        let v = (r[0] * l[0] + r[1] * l[1] + r[2] * l[2]).clamp(0.0, 1.0);
        ((if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }) * 255.0).round() as u8
    });
    [o[0], o[1], o[2], 255]
}

#[test]
fn thumbnails() {
    let Some(d) = Files::new() else { return };
    let c = MediaCache::at(d.path("cache"));
    let v = d.counter("v.mp4", "320x180", "30", 90, "-c:v libx264 -bf 2 -g 30");
    for i in [0u32, 44, 89, 7] {
        let t = c.thumbnail(&v, ve_core::Time::from_frame(i as i64, ve_core::FrameRate::FPS_30), 90).unwrap();
        assert_eq!((t.width, t.height, t.rgba.len()), (160, 90, 160 * 90 * 4));
        let n: u32 = (0..8).map(|b| ((t.rgba[(45 * 160 + 10 + b * 20) * 4] > 120) as u32) << b).sum();
        assert_eq!(n, i);
        // Levels 40 and 200 of video are 28 and 214 on screen.
        assert!((t.rgba[(45 * 160 + 150) * 4] as i32 - 28).abs() < 4, "{}", t.rgba[(45 * 160 + 150) * 4]);
        // The second time it comes from disk.
        assert_eq!(
            c.thumbnail(&v, ve_core::Time::from_frame(i as i64, ve_core::FrameRate::FPS_30), 90).unwrap(),
            t
        );
    }
    assert_eq!(std::fs::read_dir(d.path("cache")).unwrap().count(), 4);
    save_image(&d.path("i.png"), 100, 50, &[10, 200, 30, 255].repeat(5000)).unwrap();
    let t = c.thumbnail(&d.path("i.png"), ve_core::Time::ZERO, 25).unwrap();
    assert!((t.width, t.height) == (50, 25) && t.rgba[..4] == [10, 200, 30, 255]);
    let a = d.make("a.wav", "-f lavfi -i sine=d=1");
    assert!(
        format!("{:#}", c.thumbnail(&a, ve_core::Time::ZERO, 90).unwrap_err()).contains("no tiene imagen")
    );
}
