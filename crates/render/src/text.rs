//! Text: layout with cosmic-text, letters rasterised once into an atlas, and drawn on the GPU so they can move one by one.
use crate::ctx::{Ctx, Pass, Pipe, Rows, Tex};
use cosmic_text::{
    Align, Attrs, Buffer, CacheKeyFlags, Family, FontSystem, Metrics, Shaping, Style, Weight, Wrap, fontdb,
};
use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
};
use swash::{
    scale::{Render, ScaleContext, Source, StrikeWith, image::Content},
    zeno::{Angle, Cap, Format, Join, Stroke, Transform, Vector},
};
use ve_core::{
    TextAlign, TextAnimation, TextSource, Time,
    glam::{Affine2, Vec2},
};
use ve_gpu::{linear_to_srgb, srgb_to_linear};

/// Family bundled with the program, and the one used when a font is missing.
pub const DEFAULT_FONT: &str = "Inter";
/// Fixed width fonts that come with Linux, macOS and Windows. Any of them stands in for another.
const FIXED_WIDTH: [&str; 7] = [
    "DejaVu Sans Mono",
    "Menlo",
    "Consolas",
    "Liberation Mono",
    "Noto Sans Mono",
    "Ubuntu Mono",
    "Courier New",
];
/// Longest side of a text picture. Bigger text is drawn at this size and enlarged.
const MAX_SIDE: f32 = 8192.0;

fn bundled() -> [&'static [u8]; 7] {
    [
        include_bytes!("../assets/fonts/Inter-Regular.otf"),
        include_bytes!("../assets/fonts/Inter-Medium.otf"),
        include_bytes!("../assets/fonts/Inter-SemiBold.otf"),
        include_bytes!("../assets/fonts/Inter-Bold.otf"),
        include_bytes!("../assets/fonts/Inter-Black.otf"),
        include_bytes!("../assets/fonts/Inter-Italic.otf"),
        include_bytes!("../assets/fonts/Inter-BoldItalic.otf"),
    ]
}

/// A letter in its place, in sequence pixels from the top left of the picture.
struct Glyph {
    font: fontdb::ID,
    weight: Weight,
    id: u16,
    size: f32,
    pos: Vec2,
    slant: bool,
    embolden: bool,
    /// Reading order.
    letter: u32,
    word: u32,
}
pub(crate) struct Layout {
    pub size: Vec2,
    glyphs: Vec<Glyph>,
    letters: u32,
    words: u32,
}

type LayoutKey = (String, String, u16, bool, u8, [u32; 5]);
struct Fonts {
    system: FontSystem,
    scaler: ScaleContext,
    layouts: HashMap<LayoutKey, (Arc<Layout>, u64)>,
    now: u64,
}

/// One set of fonts for the whole process: reading the system ones takes a while.
fn fonts() -> MutexGuard<'static, Fonts> {
    static F: OnceLock<Mutex<Fonts>> = OnceLock::new();
    F.get_or_init(|| {
        let mut system = FontSystem::new();
        let db = system.db_mut();
        // An installed Inter could be another version: text must be the same everywhere.
        let others: Vec<_> =
            db.faces().filter(|f| f.families.iter().any(|n| n.0 == DEFAULT_FONT)).map(|f| f.id).collect();
        for id in others {
            db.remove_face(id);
        }
        for f in bundled() {
            db.load_font_source(fontdb::Source::Binary(Arc::new(f)));
        }
        db.set_sans_serif_family(DEFAULT_FONT);
        Mutex::new(Fonts { system, scaler: ScaleContext::new(), layouts: HashMap::new(), now: 0 })
    })
    .lock()
    .unwrap_or_else(PoisonError::into_inner)
}

/// Families that can be used in [`TextSource::font`], sorted, the bundled one included. The first call reads the system fonts.
pub fn font_families() -> Vec<String> {
    let mut f = fonts();
    let names: BTreeSet<String> = f
        .system
        .db_mut()
        .faces()
        .filter_map(|x| x.families.first())
        .map(|n| n.0.clone())
        .filter(|n| !n.starts_with('.'))
        .collect();
    names.into_iter().collect()
}

/// Size of the picture of a text, in sequence pixels, for a canvas `canvas_width` wide.
pub(crate) fn text_size(t: &TextSource, canvas_width: f32) -> Vec2 {
    layout(t, canvas_width).size
}

pub(crate) fn layout(t: &TextSource, canvas_width: f32) -> Arc<Layout> {
    fonts().layout(t, canvas_width)
}

fn sane(v: f32, lo: f32, hi: f32, or: f32) -> f32 {
    if v.is_finite() { v.clamp(lo, hi) } else { or }
}

impl Fonts {
    fn layout(&mut self, t: &TextSource, canvas_width: f32) -> Arc<Layout> {
        let size = sane(t.size, 1.0, 4000.0, 96.0);
        let wrap = if t.max_width > 0.0 { t.max_width.max(size * 0.5) } else { canvas_width };
        let pad = if t.box_color[3] > 0.0 { sane(t.box_padding, 0.0, 4000.0, 0.0) } else { 0.0 };
        let (spacing, leading) =
            (sane(t.letter_spacing, -size, 1000.0, 0.0), sane(t.line_height, 0.1, 10.0, 1.2));
        let key = (
            t.text.clone(),
            t.font.clone(),
            t.weight,
            t.italic,
            t.align as u8,
            [size, wrap, pad, spacing, leading].map(f32::to_bits),
        );
        self.now += 1;
        let now = self.now;
        if let Some(e) = self.layouts.get_mut(&key) {
            e.1 = now;
            return e.0.clone();
        }
        if self.layouts.len() > 256 {
            self.layouts.retain(|_, e| e.1 + 128 > now);
        }
        let l = Arc::new(self.make_layout(t, size, wrap, pad, spacing, leading));
        self.layouts.insert(key, (l.clone(), now));
        l
    }

    fn make_layout(
        &mut self,
        t: &TextSource,
        size: f32,
        wrap: f32,
        pad: f32,
        spacing: f32,
        leading: f32,
    ) -> Layout {
        let fs = &mut self.system;
        let family = installed(fs, &t.font);
        let weight = Weight(t.weight.clamp(1, 1000));
        let style = if t.italic { Style::Italic } else { Style::Normal };
        let attrs = Attrs::new()
            .family(Family::Name(family))
            .weight(nearest_weight(fs, family, weight, style))
            .style(style)
            .letter_spacing(spacing / size);
        let mut b = Buffer::new(fs, Metrics::new(size, size * leading));
        b.set_wrap(Wrap::WordOrGlyph);
        b.set_size(Some(wrap), None);
        let emoji = fs
            .db_mut()
            .faces()
            .find(|f| f.post_script_name.contains("Emoji"))
            .and_then(|f| Some((f.families.first()?.0.clone(), f.weight)));
        // cosmic-text only takes a family when the weight is exactly the one it has.
        let emoji_attrs = match &emoji {
            Some((name, weight)) => {
                attrs.clone().family(Family::Name(name)).weight(*weight).style(Style::Normal)
            }
            None => attrs.clone(),
        };
        let spans = emoji_spans(&t.text)
            .into_iter()
            .map(|(s, e)| (s, if e { emoji_attrs.clone() } else { attrs.clone() }));
        b.set_rich_text(spans, &attrs, Shaping::Advanced, Some(Align::Left));
        b.shape_until_scroll(fs, false);

        struct Line {
            glyphs: Vec<(usize, usize, Glyph)>,
            left: f32,
            right: f32,
        }
        let mut lines: Vec<Line> = vec![];
        let mut height = 0.0f32;
        for run in b.layout_runs() {
            let starts: Vec<usize> = word_starts(run.text);
            let (mut left, mut right) = (f32::INFINITY, f32::NEG_INFINITY);
            let mut glyphs = vec![];
            for g in run.glyphs {
                let blank = run.text.get(g.start..g.end).is_some_and(|s| s.chars().all(char::is_whitespace));
                // Blanks at the ends must not move centred text, and the last letter has no spacing after it.
                if !blank {
                    left = left.min(g.x);
                    right = right.max(g.x + g.w - spacing);
                }
                let face = fs
                    .db_mut()
                    .face(g.font_id)
                    .map(|f| (f.style, f.weight.0, f.post_script_name.contains("Emoji")));
                let (style, have, emoji) = face.unwrap_or((Style::Normal, 400, false));
                glyphs.push((
                    run.line_i,
                    g.start,
                    Glyph {
                        font: g.font_id,
                        weight: g.font_weight,
                        id: g.glyph_id,
                        size: g.font_size,
                        pos: Vec2::new(
                            g.x + g.font_size * g.x_offset,
                            run.line_y + g.y - g.font_size * g.y_offset,
                        ),
                        slant: (t.italic && style == Style::Normal && !emoji)
                            || g.cache_key_flags.contains(CacheKeyFlags::FAKE_ITALIC),
                        embolden: weight.0 >= 600 && have <= 500 && !emoji && !variable_weight(fs, g.font_id),
                        letter: 0,
                        word: starts.partition_point(|s| *s <= g.start).saturating_sub(1) as u32,
                    },
                ));
            }
            if left > right {
                (left, right) = (0.0, 0.0);
            }
            height = height.max(run.line_top + run.line_height);
            lines.push(Line { glyphs, left, right });
        }
        let width = lines.iter().map(|l| l.right - l.left).fold(0.0, f32::max);
        // Number letters and words in reading order, whatever the direction of the script.
        let mut order: Vec<(usize, usize)> =
            lines.iter().flat_map(|l| l.glyphs.iter().map(|g| (g.0, g.1))).collect();
        order.sort_unstable();
        order.dedup();
        let mut words: Vec<(usize, u32)> =
            lines.iter().flat_map(|l| l.glyphs.iter().map(|g| (g.0, g.2.word))).collect();
        words.sort_unstable();
        words.dedup();
        let (letters, n_words) = (order.len() as u32, words.len() as u32);
        let mut glyphs = vec![];
        for l in lines {
            let slack = width - (l.right - l.left);
            let dx = pad - l.left
                + match t.align {
                    TextAlign::Left => 0.0,
                    TextAlign::Center => slack * 0.5,
                    TextAlign::Right => slack,
                };
            for (line, start, mut g) in l.glyphs {
                g.pos += Vec2::new(dx, pad);
                g.letter = order.binary_search(&(line, start)).unwrap_or(0) as u32;
                g.word = words.binary_search(&(line, g.word)).unwrap_or(0) as u32;
                glyphs.push(g);
            }
        }
        Layout {
            size: Vec2::new(width.max(1.0), height.max(1.0)) + 2.0 * pad,
            glyphs,
            letters,
            words: n_words,
        }
    }
}

/// Cut the text where it explicitly asks for emoji (U+FE0F): many text fonts also have a heart or a star, and would win.
fn emoji_spans(s: &str) -> Vec<(&str, bool)> {
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut out: Vec<(usize, bool)> = vec![];
    let mut on = false;
    for (i, (at, c)) in chars.iter().enumerate() {
        let joined = i > 0 && chars[i - 1].1 == '\u{200d}';
        let follows = matches!(c, '\u{fe0f}' | '\u{200d}' | '\u{20e3}' | '\u{1f3fb}'..='\u{1f3ff}');
        on = chars.get(i + 1).is_some_and(|n| n.1 == '\u{fe0f}') || (on && (joined || follows));
        if out.last().is_none_or(|l| l.1 != on) {
            out.push((*at, on));
        }
    }
    let ends = out.iter().skip(1).map(|o| o.0).chain([s.len()]).collect::<Vec<_>>();
    out.iter().zip(ends).map(|((a, e), b)| (&s[*a..b], *e)).collect()
}

fn word_starts(s: &str) -> Vec<usize> {
    let mut blank = true;
    s.char_indices()
        .filter(|(_, c)| {
            let w = c.is_whitespace();
            let first = blank && !w;
            blank = w;
            first
        })
        .map(|(i, _)| i)
        .collect()
}
/// The family itself, or what takes its place in this computer: a project can come from another one with other fonts.
fn installed<'a>(fs: &mut FontSystem, family: &'a str) -> &'a str {
    let db = fs.db_mut();
    let has = |name: &str| db.faces().any(|f| f.families.iter().any(|n| n.0 == name));
    if has(family) {
        return family;
    }
    let fixed = FIXED_WIDTH.contains(&family)
        || family.split(' ').any(|w| ["Mono", "Monaco", "Code", "Console", "Courier"].contains(&w));
    FIXED_WIDTH.into_iter().find(|f| fixed && has(f)).unwrap_or(DEFAULT_FONT)
}
/// The weight of this family that comes closest. Without an exact one, cosmic-text takes any other family of the system that has it.
fn nearest_weight(fs: &mut FontSystem, family: &str, weight: Weight, style: Style) -> Weight {
    let query = fontdb::Query { families: &[Family::Name(family)], weight, style, ..Default::default() };
    let Some((id, have)) = fs.db_mut().query(&query).and_then(|id| Some((id, fs.db_mut().face(id)?.weight)))
    else {
        return weight;
    };
    let axis = fs.get_font(id, have).and_then(|f| {
        let v = f.as_swash().variations().find_by_tag(swash::tag_from_bytes(b"wght"))?;
        Some((v.min_value(), v.max_value()))
    });
    match axis {
        Some((lo, hi)) if lo <= hi => Weight((weight.0 as f32).clamp(lo, hi) as u16),
        _ => have,
    }
}
fn variable_weight(fs: &mut FontSystem, id: fontdb::ID) -> bool {
    fs.get_font(id, Weight::NORMAL)
        .is_some_and(|f| f.as_swash().variations().find_by_tag(swash::tag_from_bytes(b"wght")).is_some())
}

/// A letter ready to draw.
#[derive(Clone, Copy)]
struct Quad {
    /// In pixels, from the top left of the picture.
    dst: [f32; 4],
    src: [f32; 4],
    color: bool,
    letter: u32,
    word: u32,
}
/// Letters of a layout at one size.
struct Raster {
    layout: Arc<Layout>,
    scale: f32,
    phase: Vec2,
    outline: f32,
    atlas: Tex,
    quads: Vec<Quad>,
    used: u64,
}

struct Cell {
    w: u32,
    h: u32,
    left: i32,
    top: i32,
    rgba: Vec<u8>,
    color: bool,
}

/// Fill in red, fill plus outline in green. Colour letters: premultiplied and encoded.
fn cell(f: &mut Fonts, g: &Glyph, px: f32, frac: Vec2, outline: f32) -> Option<Cell> {
    let font = f.system.get_font(g.font, g.weight)?;
    let font = font.as_swash();
    let mut b = f.scaler.builder(font).size(px).hint(false);
    if let Some(v) = font.variations().find_by_tag(swash::tag_from_bytes(b"wght")) {
        b = b.normalized_coords(font.variations().normalized_coords([(
            swash::tag_from_bytes(b"wght"),
            (g.weight.0 as f32).clamp(v.min_value(), v.max_value()),
        )]));
    }
    let mut scaler = b.build();
    let render = |stroke: bool, scaler: &mut swash::scale::Scaler| {
        let all = [Source::ColorOutline(0), Source::ColorBitmap(StrikeWith::BestFit), Source::Outline];
        let mut r = Render::new(if stroke { &all[2..] } else { &all });
        r.format(Format::Alpha).offset(Vector::new(frac.x, -frac.y));
        if g.slant {
            r.transform(Some(Transform::skew(Angle::from_degrees(12.0), Angle::from_degrees(0.0))));
        }
        if g.embolden {
            r.embolden(px / 30.0);
        }
        if stroke {
            r.style(Stroke {
                width: 2.0 * outline,
                join: Join::Round,
                start_cap: Cap::Round,
                end_cap: Cap::Round,
                ..Default::default()
            });
        }
        r.render(scaler, g.id)
    };
    let fill = render(false, &mut scaler)?;
    let p = fill.placement;
    if p.width == 0 || p.height == 0 {
        return None;
    }
    if fill.content == Content::Color {
        let rgba = fill
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|c| {
                let a = c[3] as f32 / 255.0;
                let e = |v: u8| (linear_to_srgb(srgb_to_linear(v as f32 / 255.0) * a) * 255.0).round() as u8;
                [e(c[0]), e(c[1]), e(c[2]), c[3]]
            })
            .collect();
        return Some(Cell { w: p.width, h: p.height, left: p.left, top: p.top, rgba, color: true });
    }
    let stroke = (outline > 0.0)
        .then(|| render(true, &mut scaler))
        .flatten()
        .filter(|s| s.content == Content::Mask && s.placement.width > 0);
    let q = stroke.as_ref().map_or(p, |s| s.placement);
    let (left, top) = (p.left.min(q.left), p.top.max(q.top));
    let w = (p.left + p.width as i32).max(q.left + q.width as i32) - left;
    let h = top - (p.top - p.height as i32).min(q.top - q.height as i32);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let mut put = |img: &swash::scale::image::Image, both: bool| {
        let p = img.placement;
        for (y, row) in img.data.chunks_exact(p.width as usize).enumerate() {
            let o = (((top - p.top) as usize + y) * w as usize + (p.left - left) as usize) * 4;
            for (d, v) in rgba[o..].as_chunks_mut::<4>().0.iter_mut().zip(row) {
                if both {
                    d[0] = *v;
                }
                d[1] = d[1].max(*v);
            }
        }
    };
    put(&fill, true);
    if let Some(s) = &stroke {
        put(s, false);
    }
    Some(Cell { w: w as u32, h: h as u32, left, top, rgba, color: false })
}

fn rasterise(ctx: &Ctx, layout: &Arc<Layout>, scale: f32, phase: Vec2, outline: f32) -> Option<Raster> {
    let mut f = fonts();
    let mut cells: Vec<Cell> = vec![];
    let mut seen: HashMap<(fontdb::ID, u16, u32, u8, u8), Option<usize>> = HashMap::new();
    let mut used: Vec<(usize, Vec2, &Glyph)> = vec![];
    for g in &layout.glyphs {
        let p = g.pos * scale + phase;
        // Sixteenths of a pixel are enough for even spacing.
        let q = (p * 16.0).round() / 16.0;
        let whole = q.floor();
        let frac = q - whole;
        let key = (g.font, g.id, g.size.to_bits(), (frac.x * 16.0) as u8, (frac.y * 16.0) as u8);
        let i = *seen.entry(key).or_insert_with(|| {
            cell(&mut f, g, g.size * scale, frac, outline * scale).map(|c| {
                cells.push(c);
                cells.len() - 1
            })
        });
        if let Some(i) = i {
            used.push((i, whole, g));
        }
    }
    drop(f);
    // Shelves, tallest first.
    let max = ctx.gpu.device.limits().max_texture_dimension_2d;
    let area: u64 = cells.iter().map(|c| (c.w + 1) as u64 * (c.h + 1) as u64).sum();
    let widest = cells.iter().map(|c| c.w + 1).max().unwrap_or(1);
    let width = ((area as f64 * 1.15).sqrt() as u32).max(widest).next_multiple_of(64).min(max);
    let mut order: Vec<usize> = (0..cells.len()).collect();
    order.sort_by_key(|i| std::cmp::Reverse(cells[*i].h));
    let mut at = vec![(0u32, 0u32); cells.len()];
    let (mut x, mut y, mut shelf) = (0, 0, 0);
    for i in order {
        let c = &cells[i];
        if x + c.w > width {
            (x, y, shelf) = (0, y + shelf, 0);
        }
        at[i] = (x, y);
        x += c.w + 1;
        shelf = shelf.max(c.h + 1);
    }
    let height = (y + shelf).max(1).next_multiple_of(64);
    if height > max || widest > max {
        return None;
    }
    let mut data = vec![0u8; width as usize * height as usize * 4];
    for (c, (x, y)) in cells.iter().zip(&at) {
        for (r, row) in c.rgba.chunks_exact(c.w as usize * 4).enumerate() {
            let o = ((*y as usize + r) * width as usize + *x as usize) * 4;
            data[o..o + row.len()].copy_from_slice(row);
        }
    }
    let atlas = Tex::foreign(ctx.gpu.texture(width, height, wgpu::TextureFormat::Rgba8Unorm, 1, "letters"));
    ctx.gpu.write(&atlas, 0, 0, width, height, width * 4, &data);
    let quads = used
        .into_iter()
        .map(|(i, p, g)| {
            let (c, (x, y)) = (&cells[i], at[i]);
            let (w, h) = (c.w as f32, c.h as f32);
            Quad {
                dst: [p.x + c.left as f32, p.y - c.top as f32, w, h],
                src: [x as f32, y as f32, w, h],
                color: c.color,
                letter: g.letter,
                word: g.word,
            }
        })
        .collect();
    Some(Raster { layout: layout.clone(), scale, phase, outline, atlas, quads, used: 0 })
}

/// A text already drawn.
#[derive(Clone)]
pub(crate) struct TextLayer {
    pub tex: Tex,
    /// Picture units to texels.
    pub texel_from_pic: Affine2,
    /// Part of the picture space covered by the texture, in picture units.
    pub region: [f32; 4],
}
struct Drawn {
    src: TextSource,
    canvas: f32,
    scale: f32,
    phase: Vec2,
    margin: f32,
    layer: TextLayer,
    used: u64,
}

/// Movement of a whole text while it enters or leaves.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Motion {
    /// Picture units.
    pub offset: Vec2,
    pub scale: f32,
    pub opacity: f32,
}
impl Motion {
    pub const NONE: Motion = Motion { offset: Vec2::ZERO, scale: 1.0, opacity: 1.0 };
}

fn ease_out(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}

/// 0 while the text has not entered, 1 once it is complete.
pub(crate) fn progress(t: &TextSource, local: Time, duration: Time) -> f32 {
    if t.animation == TextAnimation::None {
        return 1.0;
    }
    let most = if t.animate_out { Time(duration.0 / 2) } else { duration };
    let len = t.animation_time.min(most).0.max(1) as f64;
    let (a, b) = (local.0 as f64 / len, (duration - local).0 as f64 / len);
    (if t.animate_out { a.min(b) } else { a }).clamp(0.0, 1.0) as f32
}
/// Animations that move the text as one piece need no new drawing.
pub(crate) fn motion(t: &TextSource, p: f32) -> Motion {
    if p >= 1.0 {
        return Motion::NONE;
    }
    let (e, size) = (ease_out(p), t.size);
    let fade = (p * 2.0).min(1.0);
    match t.animation {
        TextAnimation::Fade => Motion { opacity: p * p * (3.0 - 2.0 * p), ..Motion::NONE },
        TextAnimation::SlideUp => {
            Motion { offset: Vec2::new(0.0, (1.0 - e) * size), opacity: fade, ..Motion::NONE }
        }
        TextAnimation::SlideLeft => {
            Motion { offset: Vec2::new((1.0 - e) * size * 2.0, 0.0), opacity: fade, ..Motion::NONE }
        }
        TextAnimation::Pop => {
            let x = p - 1.0;
            Motion {
                scale: 0.3 + 0.7 * (1.0 + 2.70158 * x * x * x + 1.70158 * x * x),
                opacity: (p * 4.0).min(1.0),
                ..Motion::NONE
            }
        }
        _ => Motion::NONE,
    }
}
/// Opacity and drop (in letter heights) of one letter.
fn letter_state(a: TextAnimation, p: f32, q: &Quad, l: &Layout) -> (f32, f32) {
    if p >= 1.0 {
        return (1.0, 0.0);
    }
    match a {
        TextAnimation::Typewriter => {
            (if (q.letter as f32) < (p * l.letters as f32).floor() { 1.0 } else { 0.0 }, 0.0)
        }
        TextAnimation::WordByWord => {
            let k = (p * (l.words as f32 + 0.5) - q.word as f32).clamp(0.0, 1.0);
            (k, (1.0 - ease_out(k)) * 0.2)
        }
        TextAnimation::LetterRise => {
            let first = 0.6 * q.letter as f32 / l.letters.max(2).saturating_sub(1) as f32;
            let k = ((p - first) / 0.4).clamp(0.0, 1.0);
            ((k * 1.6).min(1.0), (1.0 - ease_out(k)) * 0.7)
        }
        _ => (1.0, 0.0),
    }
}

/// Everything drawn recently. Static text is drawn once.
#[derive(Default)]
pub(crate) struct TextCache {
    rasters: Vec<Raster>,
    drawn: Vec<Drawn>,
    now: u64,
}

fn premultiplied(c: [f32; 4]) -> [f32; 4] {
    [srgb_to_linear(c[0]) * c[3], srgb_to_linear(c[1]) * c[3], srgb_to_linear(c[2]) * c[3], c[3]]
}

impl TextCache {
    /// How many pictures of texts are kept.
    #[cfg(test)]
    pub fn drawn_count(&self) -> usize {
        self.drawn.len()
    }
    /// Draw `t` with `scale` pixels per sequence pixel. `phase` (0..1 pixels) lines its texels up with the canvas, `margin`
    /// leaves room around for filters. `p` is the progress of the animation.
    pub fn draw(
        &mut self,
        ctx: &mut Ctx,
        blur: BlurFn,
        t: &TextSource,
        canvas: f32,
        scale: f32,
        phase: Vec2,
        margin: f32,
        p: f32,
    ) -> Option<TextLayer> {
        self.now += 1;
        let now = self.now;
        let by_letter = matches!(
            t.animation,
            TextAnimation::Typewriter | TextAnimation::WordByWord | TextAnimation::LetterRise
        );
        let moving = by_letter && p < 1.0;
        let mut key = t.clone();
        (key.animation, key.animate_out, key.animation_time) = (TextAnimation::None, false, Time::ZERO);
        if !moving
            && let Some(d) = self.drawn.iter_mut().find(|d| {
                d.scale == scale
                    && d.phase == phase
                    && d.margin == margin
                    && d.canvas == canvas
                    && d.src == key
            })
        {
            d.used = now;
            return Some(d.layer.clone());
        }
        let l = layout(t, canvas);
        let outline = sane(t.outline_width, 0.0, 500.0, 0.0);
        let shadow = t.shadow_color[3] > 0.0;
        let boxed = t.box_color[3] > 0.0;
        let sigma = sane(t.shadow_blur, 0.0, 1000.0, 0.0) * 0.5;
        let shift = if t.shadow_offset.is_finite() { t.shadow_offset } else { Vec2::ZERO };
        let around = outline
            + margin
            + t.size * 0.5
            + if shadow { shift.abs().max_element() + 3.0 * sigma } else { 0.0 };
        // Stay inside what a texture can hold.
        let wanted = scale;
        let mut scale = scale.min(MAX_SIDE / (l.size + 2.0 * around).max_element()).max(1e-3);
        let raster = loop {
            if let Some(i) = self.rasters.iter().position(|r| {
                Arc::ptr_eq(&r.layout, &l) && r.scale == scale && r.phase == phase && r.outline == outline
            }) {
                break i;
            }
            match rasterise(ctx, &l, scale, phase, outline) {
                Some(r) => {
                    self.rasters.push(r);
                    break self.rasters.len() - 1;
                }
                None if scale > 0.05 => scale *= 0.7,
                None => return None,
            }
        };
        self.rasters[raster].used = now;
        let r = &self.rasters[raster];
        let size = t.size * scale;
        let quads: Vec<(Quad, f32)> = r
            .quads
            .iter()
            .filter_map(|q| {
                let (k, drop) = letter_state(t.animation, if moving { p } else { 1.0 }, q, &l);
                let mut q = *q;
                q.dst[1] += drop * size;
                (k > 0.0).then_some((q, k))
            })
            .collect();

        // Area: always the one of the complete text, so that the texture keeps its size during the animation.
        let (mut lo, mut hi) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
        for q in &r.quads {
            lo = lo.min(Vec2::new(q.dst[0], q.dst[1]));
            hi = hi.max(Vec2::new(q.dst[0] + q.dst[2], q.dst[1] + q.dst[3]));
        }
        if by_letter {
            hi.y += 0.7 * size;
        }
        let blur_px = sigma * scale;
        if shadow && lo.x <= hi.x {
            let (s, m) = (shift * scale, 3.0 * blur_px + 1.0);
            (lo, hi) = (lo.min(lo + s - m), hi.max(hi + s + m));
        }
        (lo, hi) = (lo.min(phase), hi.max(l.size * scale + phase));
        let m = margin * scale + 1.0;
        (lo, hi) = ((lo - m).floor(), (hi + m).ceil());
        let (w, h) = ((hi.x - lo.x) as u32, (hi.y - lo.y) as u32);

        let mut rows: Rows = Vec::with_capacity(quads.len() * 3);
        for (q, k) in &quads {
            rows.extend([
                [q.dst[0] - lo.x, q.dst[1] - lo.y, q.dst[2], q.dst[3]],
                q.src,
                [*k, q.color as u8 as f32, 0.0, 0.0],
            ]);
        }
        let atlas = r.atlas.clone();
        let size_row = [w as f32, h as f32, 0.0, 0.0];
        let letters = |ctx: &mut Ctx, dst: &Tex| {
            if rows.is_empty() {
                return;
            }
            for (fill, color) in [(0.0, t.outline_color), (1.0, t.color)] {
                if fill == 0.0 && outline <= 0.0 {
                    continue;
                }
                // Emoji keep their own colours and follow only the opacity.
                let u = [size_row, premultiplied(color), [0.0; 4], [fill, t.color[3], 0.0, 0.0]];
                ctx.pass(Pass {
                    clear: None,
                    storage: &rows,
                    vertices: 4,
                    instances: quads.len() as u32,
                    ..Pass::full(Pipe::Glyphs, &dst.view, &u, [Some(&atlas.view), None, None, None])
                });
            }
        };
        let soft = (shadow && !rows.is_empty()).then(|| {
            let alone = ctx.target(w, h);
            ctx.clear(&alone.view, wgpu::Color::TRANSPARENT);
            letters(ctx, &alone);
            blur(ctx, &alone, blur_px)
        });
        let tex = ctx.target(w, h);
        ctx.clear(&tex.view, wgpu::Color::TRANSPARENT);
        if boxed {
            let (half, k) = (l.size * 0.5 * scale, if moving { (p * 5.0).min(1.0) } else { 1.0 });
            let c = half + phase - lo;
            let u = [
                size_row,
                premultiplied(t.box_color).map(|v| v * k),
                [c.x, c.y, half.x, half.y],
                [(t.box_radius.max(0.0) * scale).min(half.min_element()), 0.0, 0.0, 0.0],
            ];
            ctx.pass(Pass { clear: None, ..Pass::full(Pipe::Box, &tex.view, &u, [None; 4]) });
        }
        if let Some((b, k)) = soft {
            let u = [[k, shift.x * scale, shift.y * scale, 1.0], premultiplied(t.shadow_color)];
            ctx.pass(Pass {
                clear: None,
                ..Pass::full(Pipe::ShadowOnly, &tex.view, &u, [None, Some(&b.view), None, None])
            });
        }
        letters(ctx, &tex);

        let (a, b) = ((lo - phase) / scale, (hi - phase) / scale);
        let layer = TextLayer {
            tex,
            texel_from_pic: Affine2::from_scale_angle_translation(Vec2::splat(scale), 0.0, phase - lo),
            region: [a.x, a.y, b.x, b.y],
        };
        if !moving {
            self.drawn.push(Drawn {
                src: key,
                canvas,
                scale: wanted,
                phase,
                margin,
                layer: layer.clone(),
                used: now,
            });
        }
        Some(layer)
    }
    /// Forget what was not used lately.
    pub fn trim(&mut self) {
        // Lately, and not too many: a text that changes size with every frame leaves one behind each time.
        let old = self.now.saturating_sub(64);
        self.rasters.sort_by_key(|r| std::cmp::Reverse(r.used));
        self.drawn.sort_by_key(|d| std::cmp::Reverse(d.used));
        let (r, d) = (
            self.rasters.iter().take(32).take_while(|r| r.used >= old).count(),
            self.drawn.iter().take(48).take_while(|d| d.used >= old).count(),
        );
        self.rasters.truncate(r.max(8));
        self.drawn.truncate(d.max(16));
    }
}

/// Blur of a texture by a sigma in pixels: a small picture and how many pixels each of its texels covers.
pub(crate) type BlurFn = fn(&mut Ctx, &Tex, f32) -> (Tex, f32);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn emoji_presentation() {
        assert_eq!(
            emoji_spans("a\u{2764}\u{fe0f}b"),
            vec![("a", false), ("\u{2764}\u{fe0f}", true), ("b", false)]
        );
        assert_eq!(emoji_spans("1\u{fe0f}\u{20e3}"), vec![("1\u{fe0f}\u{20e3}", true)]);
        assert_eq!(
            emoji_spans("\u{2764}\u{fe0f}\u{200d}\u{1f525} x"),
            vec![("\u{2764}\u{fe0f}\u{200d}\u{1f525}", true), (" x", false)]
        );
        assert!(emoji_spans("").is_empty());
    }
    #[test]
    fn layout_measures() {
        let t = TextSource { text: "Hola mundo".into(), size: 100.0, ..Default::default() };
        let one = text_size(&t, 1920.0);
        assert!((one.y - 120.0).abs() < 0.01 && one.x > 450.0 && one.x < 700.0, "{one}");
        // Lines: twice the height, same width as the longest.
        let two = text_size(&TextSource { text: "Hola mundo\nHola".into(), ..t.clone() }, 1920.0);
        assert!((two.y - 240.0).abs() < 0.01 && (two.x - one.x).abs() < 0.01);
        let wrapped = text_size(&TextSource { max_width: one.x * 0.7, ..t.clone() }, 1920.0);
        assert!((wrapped.y - 240.0).abs() < 0.01 && wrapped.x < one.x * 0.7);
        // Nine gaps between ten letters.
        let spaced = text_size(&TextSource { letter_spacing: 10.0, ..t.clone() }, 1920.0);
        assert!((spaced.x - one.x - 90.0).abs() < 0.5, "{spaced} {one}");
        let boxed = text_size(&TextSource { box_color: [1.0; 4], box_padding: 20.0, ..t.clone() }, 1920.0);
        assert!((boxed - one - 40.0).length() < 0.01);
        // Blank ends do not move centred text.
        assert!(
            (text_size(&TextSource { text: "Hola mundo  ".into(), ..t.clone() }, 1920.0) - one).length()
                < 0.01
        );
        for odd in ["", " ", "\n\n", "\u{0}"] {
            assert!(text_size(&TextSource { text: odd.into(), ..t.clone() }, 100.0).is_finite());
        }
        assert!(
            text_size(
                &TextSource { size: f32::NAN, line_height: -1.0, letter_spacing: f32::INFINITY, ..t },
                100.0
            )
            .is_finite()
        );
    }
    /// The "typewriter" title asks for a font that only Linux brings. Elsewhere it came in Inter, where letters have different widths.
    #[test]
    fn a_missing_fixed_width_font_is_replaced_by_another_one() {
        if !font_families().iter().any(|f| FIXED_WIDTH.contains(&f.as_str())) {
            return;
        }
        for font in ["DejaVu Sans Mono", "Menlo", "Consolas", "Courier New", "Cualquiera Mono"] {
            let wide = |s: &str| {
                text_size(&TextSource { text: s.into(), font: font.into(), ..Default::default() }, 1920.0).x
            };
            // What is measured goes from the first letter to the last one: with the same width, only the count matters.
            assert!(
                (wide("iiiii") - wide("MMMMM")).abs() < 0.5,
                "{font}: {} {}",
                wide("iiiii"),
                wide("MMMMM")
            );
        }
        // Any other missing font is still the one of the program.
        let of = |font: &str| text_size(&TextSource { font: font.into(), ..Default::default() }, 1920.0);
        assert_eq!(of("Una que no existe"), of(DEFAULT_FONT));
    }
    /// Inter has five weights. The ones in between came from whatever font of the system had them, different in each computer.
    #[test]
    fn every_weight_stays_in_its_family() {
        for weight in [1, 100, 300, 400, 500, 600, 650, 700, 800, 900, 1000] {
            for italic in [false, true] {
                let t = TextSource { text: "Hola".into(), weight, italic, ..Default::default() };
                let l = layout(&t, 1920.0);
                let mut f = fonts();
                let faces: Vec<_> = l
                    .glyphs
                    .iter()
                    .map(|g| {
                        let face = f.system.db_mut().face(g.font).unwrap();
                        (face.families[0].0.clone(), face.weight.0)
                    })
                    .collect();
                let want = match weight {
                    ..=400 => 400,
                    401..=500 if italic => 400,
                    401..=500 => 500,
                    501..=600 if !italic => 600,
                    501..=700 => 700,
                    _ if italic => 700,
                    _ => 900,
                };
                assert_eq!(
                    faces,
                    vec![(DEFAULT_FONT.to_string(), want); 4],
                    "weight {weight}, italic {italic}"
                );
            }
        }
    }
    #[test]
    fn families() {
        let f = font_families();
        assert!(f.iter().any(|n| n == DEFAULT_FONT) && f.windows(2).all(|w| w[0] < w[1]));
    }
    #[test]
    fn entrance_and_exit() {
        let s = Time::from_secs;
        let t = TextSource {
            animation: TextAnimation::Pop,
            animation_time: s(1.0),
            animate_out: true,
            ..Default::default()
        };
        let p = |at| progress(&t, s(at), s(10.0));
        assert_eq!((p(0.0), p(0.5), p(5.0), p(9.5), p(10.0)), (0.0, 0.5, 1.0, 0.5, 0.0));
        // Too short for both: they meet in the middle.
        assert_eq!(progress(&t, s(0.5), s(1.0)), 1.0);
        assert_eq!(progress(&TextSource { animate_out: false, ..t }, s(9.9), s(10.0)), 1.0);
    }
}
