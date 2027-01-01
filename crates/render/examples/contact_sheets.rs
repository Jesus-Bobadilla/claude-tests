//! Draws every effect, transition, text animation and blend mode on PNG sheets, to be looked at.
//! `cargo run -p ve-render --example contact_sheets -- <folder> [effects|transitions|text|blend|speed]`
#[path = "../tests/common/mod.rs"]
mod common;
use common::*;
use image::RgbaImage;
use std::path::Path;
use ve_core::{glam::Vec2, *};
use ve_render::RenderOptions;

const W: u32 = 384;
const H: u32 = 216;

struct Sheet {
    cells: Vec<(String, RgbaImage)>,
    columns: u32,
}
impl Sheet {
    fn new(columns: u32) -> Self {
        Self { cells: vec![], columns }
    }
    fn add(&mut self, r: &mut Rig, label: impl Into<String>, t: f64) {
        let px: Vec<u8> = r.rgba(t).concat();
        for w in r.c.take_warnings() {
            println!("warning: {w}");
        }
        self.cells.push((label.into(), RgbaImage::from_raw(r.size.0, r.size.1, px).unwrap()));
    }
    /// Labels are written with the compositor itself.
    fn save(self, dir: &Path, name: &str) {
        let (cw, ch) = (W + 8, H + 30);
        let rows = (self.cells.len() as u32).div_ceil(self.columns);
        let mut out = RgbaImage::from_pixel(cw * self.columns, ch * rows, image::Rgba([40, 40, 46, 255]));
        let mut r = Rig::new(W, 24);
        r.project.seq_mut().settings.background = [40.0 / 255.0, 40.0 / 255.0, 46.0 / 255.0];
        for (i, (label, img)) in self.cells.into_iter().enumerate() {
            let (x, y) = ((i as u32 % self.columns * cw + 4) as i64, (i as u32 / self.columns * ch) as i64);
            r.clear();
            r.put(
                0,
                clip(Source::Text(TextSource { text: label, size: 16.0, weight: 500, ..Default::default() })),
            );
            let l = RgbaImage::from_raw(W, 24, r.rgba(0.0).concat()).unwrap();
            image::imageops::replace(&mut out, &l, x, y + 2);
            image::imageops::replace(&mut out, &img, x, y + 26);
        }
        out.save(dir.join(name)).unwrap();
    }
}

fn effects(dir: &Path) {
    let mut r = Rig::new(W, H);
    let photo_id = r.media(rgba_frame(W * 2, H * 2, |x, y| photo(x, y, W * 2, H * 2)));
    let green = r.media(rgba_frame(W, H, |x, y| green_screen(x, y, W, H)));
    let cube = dir.join("teal.cube");
    let lut: String = (0..17 * 17 * 17)
        .map(|i| {
            let c = [i % 17, i / 17 % 17, i / 289].map(|v| v as f32 / 16.0);
            let y = 0.3 * c[0] + 0.6 * c[1] + 0.1 * c[2];
            format!("{} {} {}\n", c[0] * 0.8 + 0.25 * y * y, c[1] * 0.9 + 0.05, c[2] * 0.7 + 0.22 * (1.0 - y))
        })
        .collect();
    std::fs::write(&cube, format!("LUT_3D_SIZE 17\n{lut}")).unwrap();
    let b = |p: &str, v: f32| vec![fx("basic").with(p, v)];
    let set = |k: &str, p: &str, v: ParamValue| {
        let mut e = fx(k);
        e.set(p, v);
        e
    };
    let mut list: Vec<(String, Vec<Effect>)> = vec![("original".into(), vec![])];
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
        for v in [-1.0, 1.0] {
            list.push((format!("{p} {v}"), b(p, v)));
        }
    }
    for v in [0.0, 2.0] {
        list.push((format!("saturation {v}"), b("saturation", v)));
    }
    list.push((
        "curves S".into(),
        vec![set(
            "curves",
            "master",
            ParamValue::Curve(vec![[0.0, 0.0], [0.25, 0.12], [0.75, 0.9], [1.0, 1.0]]),
        )],
    ));
    list.push((
        "curves red up".into(),
        vec![set("curves", "red", ParamValue::Curve(vec![[0.0, 0.0], [0.5, 0.65], [1.0, 1.0]]))],
    ));
    let mut w = set("wheels", "shadows", ParamValue::Color([-0.3, 0.0, 0.4, 0.0].into()));
    w.set("highlights", ParamValue::Color([0.3, 0.1, -0.3, 0.0].into()));
    list.push(("wheels teal/orange".into(), vec![w]));
    list.push((
        "wheels mid +0.5".into(),
        vec![set("wheels", "midtones", ParamValue::Color([0.0, 0.0, 0.0, 0.5].into()))],
    ));
    list.push((
        "hsl green->yellow, blue dark".into(),
        vec![fx("hsl").with("green_h", -1.0).with("blue_l", -1.0)],
    ));
    list.push((
        "hsl orange sat 1, blue sat -1".into(),
        vec![fx("hsl").with("orange_s", 1.0).with("blue_s", -1.0)],
    ));
    list.push(("lut".into(), vec![set("lut", "file", ParamValue::File(Some(cube)))]));
    for k in [
        "black_white",
        "duotone",
        "invert",
        "blur",
        "sharpen",
        "vignette",
        "grain",
        "glow",
        "pixelate",
        "chromatic",
        "mirror",
    ] {
        list.push((k.into(), vec![fx(k)]));
    }
    list.push(("blur 100".into(), vec![fx("blur").with("radius", 100.0)]));
    list.push(("sharpen 3".into(), vec![fx("sharpen").with("amount", 3.0)]));
    list.push(("vignette -0.5".into(), vec![fx("vignette").with("amount", -0.5)]));
    list.push(("grain 1, size 3".into(), vec![fx("grain").with("amount", 1.0).with("size", 3.0)]));
    list.push((
        "glow strong".into(),
        vec![fx("glow").with("threshold", 0.6).with("intensity", 2.0).with("radius", 60.0)],
    ));
    let mut s = Sheet::new(6);
    for (label, fxs) in list {
        r.clear();
        let mut c = clip(Source::Media(photo_id));
        c.effects = fxs;
        r.put(0, c);
        s.add(&mut r, label, 1.0);
    }
    // Things that need something behind.
    let boxed = |fxs: Vec<Effect>, media| {
        let mut c = clip(Source::Media(media));
        c.effects = fxs;
        c.transform.scale = Vec2::splat(0.7).into();
        c.transform.rotation = 8.0.into();
        c
    };
    for (label, fxs) in [
        ("round_corners", vec![fx("round_corners")]),
        ("round + border", vec![fx("round_corners").with("radius", 0.2).with("border", 8.0)]),
        ("drop_shadow", vec![fx("drop_shadow")]),
        ("shadow + round", vec![fx("drop_shadow").with("blur", 40.0), fx("round_corners")]),
        ("glow 0.7 scale", vec![fx("glow").with("threshold", 0.5)]),
    ] {
        r.clear();
        r.put(
            0,
            clip(Source::Gradient { from: [0.9, 0.9, 0.85, 1.0], to: [0.5, 0.6, 0.7, 1.0], angle: 45.0 }),
        );
        r.put(1, boxed(fxs, photo_id));
        s.add(&mut r, label, 1.0);
    }
    for (label, fxs) in [
        ("green screen", vec![]),
        ("key default (no green picked)", vec![fx("chroma_key")]),
        ("key on magenta", vec![fx("chroma_key")]),
        ("key, spill 0", vec![fx("chroma_key").with("spill", 0.0)]),
        ("key, spill 1, soft .4", vec![fx("chroma_key").with("spill", 1.0).with("softness", 0.4)]),
    ] {
        r.clear();
        let back =
            if label.contains("magenta") { solid([200, 60, 160]) } else { clip(Source::Media(photo_id)) };
        r.put(0, back);
        let mut c = clip(Source::Media(green));
        c.effects = fxs;
        r.put(1, c);
        s.add(&mut r, label, 1.0);
    }
    s.save(dir, "effects.png");
}

fn transitions(dir: &Path) {
    let mut r = Rig::new(W, H);
    let a = r.media(rgba_frame(W, H, |x, y| photo(x, y, W, H)));
    let b = r.media(rgba_frame(W, H, |x, y| {
        let p = photo(W - 1 - x, y, W, H);
        [p[1], p[2] / 2, p[0], 255]
    }));
    let mut s = Sheet::new(7);
    for kind in TransitionKind::ALL {
        r.clear();
        let mut x = Clip::new("a", Source::Media(a), Time::ZERO, secs(2.0));
        x.effects = vec![];
        r.put(0, x);
        let mut y = Clip::new("b", Source::Media(b), secs(2.0), secs(2.0));
        y.transition_in = Some(Transition { kind, duration: secs(1.0) });
        r.put(0, y);
        for p in [0.1, 0.3, 0.5, 0.7, 0.9] {
            s.add(&mut r, format!("{kind:?} {p}"), 2.0 + p);
        }
        // From nothing, a small picture over another.
        r.clear();
        r.put(
            0,
            clip(Source::Gradient { from: [0.9, 0.9, 0.8, 1.0], to: [0.3, 0.6, 0.6, 1.0], angle: 90.0 }),
        );
        let mut y = Clip::new("b", Source::Media(b), secs(2.0), secs(2.0));
        y.transform.scale = Vec2::splat(0.6).into();
        y.transition_in = Some(Transition { kind, duration: secs(1.0) });
        y.transition_out = Some(Transition { kind, duration: secs(1.0) });
        r.put(1, y);
        s.add(&mut r, format!("{kind:?} in 0.4"), 2.4);
        s.add(&mut r, format!("{kind:?} out 0.4"), 3.4);
    }
    s.save(dir, "transitions.png");
}

fn texts(dir: &Path) {
    let mut r = Rig::new(W, H);
    r.size = (W, H);
    let base = TextSource { size: 44.0, ..Default::default() };
    let mut s = Sheet::new(6);
    let mut show = |label: &str, t: TextSource, at: f64, f: &dyn Fn(&mut Clip)| {
        r.clear();
        r.put(
            0,
            clip(Source::Gradient { from: [0.15, 0.3, 0.5, 1.0], to: [0.75, 0.45, 0.4, 1.0], angle: 20.0 }),
        );
        let mut c = clip(Source::Text(t));
        f(&mut c);
        r.put(1, c);
        s.add(&mut r, label, at);
    };
    let t = |s: &str| TextSource { text: s.into(), ..base.clone() };
    let no = |_: &mut Clip| {};
    show("default", t("¡Hola, Niño!"), 1.0, &no);
    for w in [400, 500, 900] {
        show(&format!("weight {w}"), TextSource { weight: w, ..t("Hamburgefonts") }, 1.0, &no);
    }
    show("italic", TextSource { italic: true, weight: 400, ..t("Cursiva") }, 1.0, &no);
    show("bold italic", TextSource { italic: true, ..t("Cursiva") }, 1.0, &no);
    show(
        "wrap left",
        TextSource {
            align: TextAlign::Left,
            size: 24.0,
            max_width: 220.0,
            ..t("Un texto largo que tiene que partirse en varias líneas")
        },
        1.0,
        &no,
    );
    show(
        "wrap center",
        TextSource {
            size: 24.0,
            max_width: 220.0,
            ..t("Un texto largo que tiene que partirse en varias líneas")
        },
        1.0,
        &no,
    );
    show(
        "wrap right",
        TextSource {
            align: TextAlign::Right,
            size: 24.0,
            max_width: 220.0,
            ..t("Un texto largo que tiene que partirse en varias líneas")
        },
        1.0,
        &no,
    );
    show("outline", TextSource { outline_width: 4.0, ..t("Contorno") }, 1.0, &no);
    show(
        "shadow",
        TextSource { shadow_color: [0.0, 0.0, 0.0, 0.9], shadow_offset: Vec2::new(4.0, 6.0), ..t("Sombra") },
        1.0,
        &no,
    );
    show(
        "box",
        TextSource { box_color: [1.0, 0.85, 0.1, 1.0], color: [0.1, 0.1, 0.1, 1.0], ..t("Caja") },
        1.0,
        &no,
    );
    show(
        "box, shadow, outline",
        TextSource {
            box_color: [0.1, 0.1, 0.1, 0.6],
            outline_width: 2.0,
            outline_color: [1.0, 0.2, 0.3, 1.0],
            shadow_color: [1.0, 0.2, 0.3, 1.0],
            shadow_offset: Vec2::ZERO,
            shadow_blur: 24.0,
            ..t("Neón")
        },
        1.0,
        &no,
    );
    show("spacing 12", TextSource { letter_spacing: 12.0, ..t("AIRE") }, 1.0, &no);
    show("line height 0.9", TextSource { line_height: 0.9, ..t("Dos\nlíneas") }, 1.0, &no);
    show("emoji", t("Hola 👋🎬❤️"), 1.0, &no);
    show("scripts", TextSource { size: 30.0, ..t("Привет مرحبا\n日本語 Ελλάδα") }, 1.0, &no);
    show("other font", TextSource { font: "DejaVu Serif".into(), ..t("Serif Ágil") }, 1.0, &no);
    show("missing font", TextSource { font: "Nope".into(), ..t("Ausente") }, 1.0, &no);
    show("scaled x3", TextSource { size: 20.0, ..t("Nítido") }, 1.0, &|c| {
        c.transform.scale = Vec2::splat(3.0).into()
    });
    show("rotated", TextSource { outline_width: 2.0, ..t("Girado") }, 1.0, &|c| {
        c.transform.rotation = (-15.0).into()
    });
    show("blurred", t("Borroso"), 1.0, &|c| c.effects = vec![fx("blur")]);
    show("drop_shadow fx", t("Efecto"), 1.0, &|c| {
        c.effects = vec![fx("drop_shadow").with("distance", 8.0).with("blur", 6.0)]
    });
    show("glow fx", t("Brillo"), 1.0, &|c| c.effects = vec![fx("glow")]);
    for a in &TextAnimation::ALL[1..] {
        for p in [0.15, 0.4, 0.7] {
            let t = TextSource {
                animation: *a,
                animation_time: secs(1.0),
                animate_out: true,
                size: 32.0,
                box_color: [0.0, 0.0, 0.0, 0.4],
                box_padding: 10.0,
                ..t("Uno dos tres\ncuatro")
            };
            show(&format!("{a:?} {p}"), t.clone(), p, &no);
            if p == 0.4 {
                show(&format!("{a:?} out"), t, 10.0 - p, &no);
            }
        }
    }
    s.save(dir, "text.png");
}

fn blends(dir: &Path) {
    let mut r = Rig::new(W, H);
    let a = r.media(rgba_frame(W, H, |x, y| photo(x, y, W, H)));
    let mut s = Sheet::new(4);
    for b in BlendMode::ALL {
        r.clear();
        r.put(0, clip(Source::Media(a)));
        let mut c =
            clip(Source::Gradient { from: [0.0, 0.0, 0.0, 1.0], to: [1.0, 0.75, 0.4, 1.0], angle: 0.0 });
        c.transform.scale = Vec2::new(0.9, 0.55).into();
        c.transform.rotation = 5.0.into();
        c.blend = b;
        r.put(1, c);
        s.add(&mut r, format!("{b:?}"), 0.0);
    }
    // Masks, adjustment, crop and nesting share this sheet.
    let m = |shape, invert, feather: f32| Mask {
        shape,
        center: Vec2::splat(0.5).into(),
        size: Vec2::new(0.4, 0.7).into(),
        rotation: 20.0.into(),
        feather: feather.into(),
        invert,
    };
    for (label, masks) in [
        ("rect mask", vec![m(MaskShape::Rect, false, 0.0)]),
        ("ellipse feather .2", vec![m(MaskShape::Ellipse, false, 0.2)]),
        ("ellipse inverted", vec![m(MaskShape::Ellipse, true, 0.1)]),
        (
            "star",
            vec![m(
                MaskShape::Polygon(
                    (0..10)
                        .map(|i| {
                            Vec2::splat(0.5)
                                + Vec2::from_angle(i as f32 * 0.628 - 1.571)
                                    * Vec2::new(0.28, 0.5)
                                    * if i % 2 == 0 { 0.95 } else { 0.4 }
                        })
                        .collect(),
                ),
                false,
                0.0,
            )],
        ),
    ] {
        r.clear();
        r.put(0, solid([230, 230, 230]));
        let mut c = clip(Source::Media(a));
        c.masks = masks;
        r.put(1, c);
        s.add(&mut r, label, 0.0);
    }
    r.clear();
    r.put(0, clip(Source::Media(a)));
    let mut c = clip(Source::Adjustment);
    c.effects = vec![fx("blur").with("radius", 30.0), fx("black_white")];
    c.masks = vec![m(MaskShape::Ellipse, false, 0.05)];
    r.put(1, c);
    s.add(&mut r, "adjustment blur+bw in ellipse", 0.0);
    r.clear();
    r.put(0, solid([230, 230, 230]));
    let mut c = clip(Source::Media(a));
    c.transform.crop = [0.3, 0.0, 0.25, 0.1].into();
    c.transform.rotation = 15.0.into();
    c.effects = vec![fx("round_corners").with("radius", 0.5).with("border", 6.0), fx("drop_shadow")];
    r.put(1, c);
    s.add(&mut r, "crop + round + border + shadow", 0.0);
    s.save(dir, "blend.png");
}

fn speed() {
    let mut r = Rig::new(1920, 1080);
    let id = r.media(rgba_frame(1920, 1080, |x, y| photo(x, y, 1920, 1080)));
    let time = |r: &mut Rig, label: &str| {
        for _ in 0..2 {
            let p = r.picture(1.0);
            gpu().read_raw(&p, 8).unwrap();
        }
        let t = std::time::Instant::now();
        for _ in 0..3 {
            let p = r.picture(1.0);
            gpu().read_raw(&p, 8).unwrap();
        }
        println!("{label:32} {:7.1} ms", t.elapsed().as_secs_f64() * 1000.0 / 3.0);
    };
    r.put(0, solid([10, 20, 30]));
    time(&mut r, "solid (and reading it back)");
    for (label, e) in [
        ("plain 1:1 clip", vec![]),
        ("basic", vec![fx("basic").with("exposure", 1.0).with("contrast", 0.5)]),
        ("basic+vignette+grain", vec![fx("basic").with("exposure", 1.0), fx("vignette"), fx("grain")]),
        ("blur 12", vec![fx("blur")]),
        ("blur 200", vec![fx("blur").with("radius", 200.0)]),
        ("glow", vec![fx("glow")]),
        ("drop_shadow at 0.5", vec![fx("drop_shadow")]),
    ] {
        r.clear();
        let mut c = clip(Source::Media(id));
        if label.contains("0.5") {
            c.transform.scale = Vec2::splat(0.5).into();
        }
        c.effects = e;
        r.put(0, c);
        time(&mut r, label);
    }
    r.clear();
    r.put(0, clip(Source::Media(id)));
    r.put(1, clip(Source::Text(TextSource { shadow_color: [0.0, 0.0, 0.0, 1.0], ..Default::default() })));
    time(&mut r, "clip + static text with shadow");
    let small: Vec<u8> = pixels(&r.picture_with(0.0, &RenderOptions::new((480, 270)))).concat();
    let t = std::time::Instant::now();
    for _ in 0..10 {
        std::hint::black_box(ve_render::Scopes::compute(&small, 480, 270));
    }
    println!("{:32} {:7.1} ms", "scopes of 480x270", t.elapsed().as_secs_f64() * 100.0);
}

fn main() {
    let dir = std::env::args().nth(1).expect("folder");
    let what = std::env::args().nth(2).unwrap_or_default();
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir).unwrap();
    let all = what.is_empty();
    if all || what == "effects" {
        effects(dir);
    }
    if all || what == "transitions" {
        transitions(dir);
    }
    if all || what == "text" {
        texts(dir);
    }
    if all || what == "blend" {
        blends(dir);
    }
    if all || what == "speed" {
        speed();
    }
}
