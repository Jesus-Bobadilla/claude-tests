//! What the tests and the contact sheets share: a fake frame source and a colourful picture.
#![allow(dead_code)]
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};
use ve_core::{
    frame::{Pixels, Plane, Transfer},
    *,
};
use ve_gpu::{Gpu, GpuImage};
use ve_render::{Compositor, RenderOptions};

pub fn gpu() -> &'static Gpu {
    static G: OnceLock<Gpu> = OnceLock::new();
    G.get_or_init(|| Gpu::headless().expect("a GPU, even a software one"))
}

/// One still per media.
#[derive(Default)]
pub struct Stills(pub HashMap<MediaId, Arc<VideoFrame>>);
impl FrameSource for Stills {
    fn frame(&mut self, media: MediaId, _: Time) -> Option<Arc<VideoFrame>> {
        self.0.get(&media).cloned()
    }
}

pub fn rgba_frame(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Arc<VideoFrame> {
    let data = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).flat_map(|(x, y)| f(x, y)).collect();
    Arc::new(VideoFrame {
        width: w,
        height: h,
        pixels: Pixels::Rgba8(Plane { data, stride: w as usize * 4, width: w, height: h }),
        transfer: Transfer::Srgb,
        quarter_turns: 0,
        pts: Time::ZERO,
        pixel_aspect: 1.0,
    })
}

pub struct Rig {
    pub c: Compositor,
    pub project: Project,
    pub stills: Stills,
    pub size: (u32, u32),
}
impl Rig {
    /// Canvas and picture of the same size.
    pub fn new(w: u32, h: u32) -> Self {
        let project = Project::new("t", SequenceSettings { width: w, height: h, ..Default::default() });
        Self { c: Compositor::new(gpu()), project, stills: Stills::default(), size: (w, h) }
    }
    pub fn media(&mut self, f: Arc<VideoFrame>) -> MediaId {
        let id = MediaId::new();
        let (width, height) = f.display_size();
        self.project.media.push(MediaItem {
            id,
            name: "m".into(),
            path: "m".into(),
            kind: MediaKind::Image,
            info: MediaInfo { width, height, has_video: true, ..Default::default() },
            proxy: None,
        });
        self.stills.0.insert(id, f);
        id
    }
    /// Put a clip of 10 s at 0 on track `i`, adding tracks when needed.
    pub fn put(&mut self, i: usize, mut c: Clip) -> ClipId {
        while self.project.seq().video.len() <= i {
            self.project.seq_mut().video.push(Track::new(TrackKind::Video, "V"));
        }
        if c.duration == Time::ZERO {
            c.duration = secs(10.0);
        }
        let id = c.id;
        let t = &mut self.project.seq_mut().video[i].clips;
        t.push(c);
        t.sort_by_key(|c| c.start);
        id
    }
    pub fn clear(&mut self) {
        for t in &mut self.project.seq_mut().video {
            t.clips.clear();
        }
    }
    pub fn picture(&mut self, t: f64) -> GpuImage {
        self.picture_with(t, &RenderOptions::new(self.size))
    }
    pub fn picture_with(&mut self, t: f64, o: &RenderOptions) -> GpuImage {
        self.c.render(&self.project, self.project.active, secs(t), o, &mut self.stills, &mut ())
    }
    /// sRGB, straight alpha.
    pub fn rgba(&mut self, t: f64) -> Vec<[u8; 4]> {
        let i = self.picture(t);
        pixels(&i)
    }
    /// Linear, premultiplied.
    pub fn linear(&mut self, t: f64) -> Vec<[f32; 4]> {
        let i = self.picture(t);
        gpu().read_f32(&i).unwrap()
    }
}
pub fn pixels(i: &GpuImage) -> Vec<[u8; 4]> {
    gpu().read_rgba8(i).unwrap().as_chunks::<4>().0.iter().map(|p| [p[0], p[1], p[2], p[3]]).collect()
}
pub fn secs(s: f64) -> Time {
    Time::from_secs(s)
}
pub fn clip(s: Source) -> Clip {
    Clip::new("c", s, Time::ZERO, secs(10.0))
}
pub fn solid(c: [u8; 3]) -> Clip {
    clip(Source::Solid([c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, 1.0]))
}
pub fn fx(kind: &str) -> Effect {
    Effect::new(kind).unwrap()
}

fn hsv(h: f32, s: f32, v: f32) -> [f32; 3] {
    [5.0, 3.0, 1.0].map(|n: f32| {
        let k = (n + h * 6.0) % 6.0;
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    })
}
/// Something like a photograph: sky, sun, hills, skin and grey patches, fine detail.
pub fn photo(x: u32, y: u32, w: u32, h: u32) -> [u8; 4] {
    let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
    let mix = |a: [f32; 3], b: [f32; 3], k: f32| {
        std::array::from_fn::<f32, 3, _>(|i| a[i] + (b[i] - a[i]) * k.clamp(0.0, 1.0))
    };
    let mut c = mix([0.16, 0.38, 0.75], [0.95, 0.75, 0.55], v * 1.6);
    let sun = ((u - 0.75).powi(2) * 3.16 + (v - 0.25).powi(2)).sqrt();
    c = mix([1.0, 0.98, 0.85], c, (sun - 0.07) * 12.0);
    let hill = 0.6 + 0.08 * (u * 9.0).sin();
    if v > hill {
        let grass = 0.5 + 0.5 * ((u * 160.0).sin() * (v * 130.0).cos());
        c = mix([0.10, 0.25, 0.07], [0.35, 0.55, 0.15], grass);
    }
    // Patches: eight hues, skin tones and a grey ramp.
    if v > 0.72 && v < 0.84 && u > 0.05 && u < 0.95 {
        let i = ((u - 0.05) / 0.9 * 8.0).floor();
        c = hsv(i / 8.0, 0.8, 0.85);
    }
    if v > 0.87 && v < 0.97 && u > 0.05 && u < 0.95 {
        let i = ((u - 0.05) / 0.9 * 12.0).floor() as usize;
        c = if i < 3 {
            [[0.95, 0.78, 0.66], [0.78, 0.55, 0.42], [0.42, 0.27, 0.2]][i]
        } else {
            [(i - 3) as f32 / 8.0; 3]
        };
    }
    if v > 0.1 && v < 0.35 && u > 0.08 && u < 0.3 {
        let k = (x / 2 + y / 2) % 2;
        c = [k as f32; 3];
    }
    [(c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8, 255]
}
/// Person-like shape in front of a green screen with uneven light and noise.
pub fn green_screen(x: u32, y: u32, w: u32, h: u32) -> [u8; 4] {
    let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
    let noise = ((x.wrapping_mul(7919) ^ y.wrapping_mul(104_729)).wrapping_mul(2_654_435_761) >> 24) as f32
        / 255.0
        - 0.5;
    let light = 0.55 + 0.45 * (1.0 - ((u - 0.4).powi(2) + (v - 0.4).powi(2)).sqrt()) + noise * 0.06;
    let screen = [0.08 * light, 0.82 * light, 0.25 * light];
    let d = |cx: f32, cy: f32, rx: f32, ry: f32| (((u - cx) / rx).powi(2) + ((v - cy) / ry).powi(2)).sqrt();
    let edge = |d: f32, r: f32| ((1.0 - d) * r * h as f32 * 0.7 + 0.5).clamp(0.0, 1.0);
    let (head, body, hair) = (
        edge(d(0.5, 0.38, 0.085, 0.19), 0.15),
        edge(d(0.5, 1.02, 0.22, 0.45), 0.3),
        edge(d(0.5, 0.33, 0.1, 0.21), 0.15),
    );
    let mix =
        |a: [f32; 3], b: [f32; 3], k: f32| std::array::from_fn::<f32, 3, _>(|i| a[i] + (b[i] - a[i]) * k);
    let mut c = mix(screen, [0.2, 0.3, 0.14], hair);
    c = mix(c, [0.25, 0.3, 0.55], body);
    c = mix(c, [0.86, 0.74, 0.55], head);
    if v > 0.75 && (0.47..0.53).contains(&u) {
        c = [0.95, 0.95, 0.95];
    }
    [(c[0] * 255.0) as u8, (c[1].min(1.0) * 255.0) as u8, (c[2] * 255.0) as u8, 255]
}
