//! Ready-made looks: what each one is made of, and small pictures of the current frame with every one of them.
use super::auto;
use std::sync::{Arc, mpsc};
use ve_core::{
    frame::{Pixels, Plane, Transfer},
    *,
};
use ve_gpu::{Gpu, GpuImage};
use ve_render::{Compositor, RenderOptions, SceneSource, Scopes};

/// Names of the looks, in the order they are shown. Their texts are `color.look.<id>`.
pub const ALL: [&str; 11] =
    ["warm", "cold", "vivid", "cinema", "sunset", "soft", "sepia", "black_white", "noir", "retro", "night"];

fn fx(kind: &str) -> Effect {
    Effect::new(kind).unwrap_or_else(|| Effect {
        id: EffectId::new(),
        kind: kind.into(),
        enabled: true,
        params: Default::default(),
    })
}
fn curve(channels: &[(&str, &[[f32; 2]])]) -> Effect {
    let mut e = fx("curves");
    for (c, p) in channels {
        e.set(c, ParamValue::Curve(p.to_vec()));
    }
    e
}
fn wheels(shadows: [f32; 4], midtones: [f32; 4], highlights: [f32; 4]) -> Effect {
    let mut e = fx("wheels");
    for (n, v) in [("shadows", shadows), ("midtones", midtones), ("highlights", highlights)] {
        e.set(n, ParamValue::Color(v.into()));
    }
    e
}
fn tones(dark: [f32; 3], light: [f32; 3], amount: f32) -> Effect {
    let mut e = fx("duotone").with("amount", amount);
    for (n, c) in [("dark", dark), ("light", light)] {
        e.set(n, ParamValue::Color([c[0], c[1], c[2], 1.0].into()));
    }
    e
}
const HUES: [&str; 8] = ["red", "orange", "yellow", "green", "cyan", "blue", "purple", "magenta"];
/// The same change of saturation for every hue.
fn saturation(v: f32) -> Effect {
    HUES.iter().fold(fx("hsl"), |e, h| e.with(&format!("{h}_s"), v))
}

fn full(id: &str) -> Vec<Effect> {
    match id {
        "warm" => vec![wheels([0.03, 0.0, -0.04, 0.0], [0.14, 0.02, -0.16, 0.02], [0.08, 0.02, -0.12, 0.0])],
        "cold" => vec![wheels([-0.04, 0.0, 0.05, 0.0], [-0.15, 0.0, 0.16, 0.0], [-0.1, 0.0, 0.08, 0.0])],
        "vivid" => {
            vec![curve(&[("master", &[[0.0, 0.0], [0.25, 0.2], [0.75, 0.81], [1.0, 1.0]])]), saturation(0.45)]
        }
        "cinema" => vec![
            curve(&[("master", &[[0.0, 0.02], [0.25, 0.19], [0.7, 0.74], [1.0, 0.97]])]),
            wheels([-0.16, 0.0, 0.14, 0.0], [0.02, -0.01, 0.0, 0.0], [0.16, 0.03, -0.16, 0.0]),
            fx("black_white").with("amount", 0.12),
        ],
        "sunset" => vec![
            wheels([0.1, -0.06, 0.1, 0.0], [0.2, -0.02, -0.14, 0.0], [0.18, 0.0, -0.3, 0.0]),
            saturation(0.15),
        ],
        "soft" => vec![
            curve(&[("master", &[[0.0, 0.13], [0.5, 0.55], [1.0, 0.94]])]),
            fx("black_white").with("amount", 0.3),
        ],
        "sepia" => vec![tones([0.11, 0.06, 0.02], [1.0, 0.91, 0.74], 1.0)],
        "black_white" => vec![fx("black_white")],
        "noir" => vec![
            fx("black_white"),
            curve(&[("master", &[[0.0, 0.0], [0.3, 0.13], [0.7, 0.8], [1.0, 1.0]])]),
            fx("vignette").with("amount", 0.55),
        ],
        "retro" => vec![
            curve(&[
                ("master", &[[0.0, 0.07], [0.5, 0.52], [1.0, 0.96]]),
                ("red", &[[0.0, 0.03], [0.5, 0.55], [1.0, 1.0]]),
                ("blue", &[[0.0, 0.12], [0.5, 0.48], [1.0, 0.82]]),
            ]),
            fx("black_white").with("amount", 0.15),
            fx("grain").with("amount", 0.25),
            fx("vignette").with("amount", 0.3),
        ],
        "night" => vec![
            curve(&[("master", &[[0.0, 0.0], [0.5, 0.33], [1.0, 0.8]])]),
            wheels([-0.06, 0.0, 0.12, 0.0], [-0.18, -0.02, 0.24, 0.0], [-0.14, 0.0, 0.12, 0.0]),
            fx("black_white").with("amount", 0.3),
        ],
        _ => vec![],
    }
}
/// Effects of a look between nothing (0) and complete (1).
pub fn effects(id: &str, strength: f32) -> Vec<Effect> {
    let k = strength.clamp(0.0, 1.0);
    let mut v = full(id);
    for e in &mut v {
        // Without an amount, the values themselves go from neutral to what they are.
        let amount = e.params.contains_key("amount");
        for (n, p) in &mut e.params {
            match p {
                ParamValue::Curve(c) => {
                    for q in c {
                        q[1] = q[0] + (q[1] - q[0]) * k;
                    }
                }
                ParamValue::Float(a) if !amount || n == "amount" => a.base *= k,
                ParamValue::Color(a) if !amount => {
                    for x in &mut a.base {
                        *x *= k;
                    }
                }
                _ => {}
            }
        }
    }
    v
}

/// What is needed to draw the small pictures.
pub struct Order {
    /// The frame without any grade, as [`ve_engine::Engine::picture`] gives it.
    pub base: GpuImage,
    /// Which frame it is, to recognise the answer.
    pub number: u64,
    /// Clip it belongs to.
    pub clip: ClipId,
    /// Corrections of the user, without movement. They go before the look.
    pub own: Vec<Effect>,
    /// Size of the sequence: some effects measure in its pixels.
    pub canvas: (u32, u32),
}
/// The small pictures, and what was measured in the frame.
pub struct Answer {
    /// Frame they belong to.
    pub number: u64,
    /// Clip they belong to.
    pub clip: ClipId,
    /// First without a look, then one for each of [`ALL`].
    pub pictures: Vec<egui::ColorImage>,
    /// Instruments of the frame without any grade.
    pub scopes: Arc<Scopes>,
    /// Corrections that would fix it.
    pub auto: auto::Fix,
}

/// Draws the small pictures in its own thread.
pub struct Painter {
    orders: mpsc::Sender<Order>,
    answers: mpsc::Receiver<Option<Answer>>,
    busy: bool,
}
impl Painter {
    /// Starts the thread. `notify` is called with every answer.
    pub fn new(gpu: Gpu, notify: impl Fn() + std::marker::Send + 'static) -> Self {
        let (orders, inbox) = mpsc::channel::<Order>();
        let (outbox, answers) = mpsc::channel();
        let work = move || {
            let mut studio = Studio::new(&gpu);
            while let Ok(mut o) = inbox.recv() {
                // Only the last one matters.
                while let Ok(n) = inbox.try_recv() {
                    o = n;
                }
                // A failure is also an answer, or nothing more would be asked.
                let a = studio.draw(&gpu, &o).inspect_err(|e| log::warn!("looks: {e:#}")).ok();
                if outbox.send(a).is_err() {
                    return;
                }
                notify();
            }
        };
        if let Err(e) = std::thread::Builder::new().name("estilos".into()).spawn(work) {
            log::error!("{e}");
        }
        Self { orders, answers, busy: false }
    }
    /// Asks for pictures. Only while [`Painter::is_free`], so that orders do not pile up.
    pub fn ask(&mut self, o: Order) {
        self.busy = self.orders.send(o).is_ok();
    }
    /// Whether it has nothing to do.
    pub fn is_free(&self) -> bool {
        !self.busy
    }
    /// The answer, if it arrived.
    pub fn poll(&mut self) -> Option<Answer> {
        let a = self.answers.try_iter().last();
        if a.is_some() {
            self.busy = false;
        }
        a.flatten()
    }
}

struct Still(Arc<VideoFrame>);
impl FrameSource for Still {
    fn frame(&mut self, _: MediaId, _: Time) -> Option<Arc<VideoFrame>> {
        Some(self.0.clone())
    }
}
struct NoScenes;
impl SceneSource for NoScenes {
    fn scene(&mut self, _: &Project, _: SceneId, _: Time, _: (u32, u32)) -> Option<GpuImage> {
        None
    }
}

/// A compositor for one picture with different effects.
pub(super) struct Studio {
    compositor: Compositor,
}
impl Studio {
    pub(super) fn new(gpu: &Gpu) -> Self {
        Self { compositor: Compositor::new(gpu) }
    }
    fn draw(&mut self, gpu: &Gpu, o: &Order) -> anyhow::Result<Answer> {
        let (w, h) = o.base.size();
        let px = gpu.read_raw(&o.base, 4)?;
        let (scopes, auto) = (Arc::new(Scopes::compute(&px, w, h)), auto::fix(&px));
        let frame = still(px, w, h);
        let mut pictures = vec![];
        for id in std::iter::once("").chain(ALL) {
            let list = o.own.iter().cloned().chain(effects(id, 1.0)).collect();
            let out = self.with(gpu, &frame, o.canvas, list)?;
            pictures.push(egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &out));
        }
        Ok(Answer { number: o.number, clip: o.clip, pictures, scopes, auto })
    }
    /// The picture with some effects, sRGB.
    pub(super) fn with(
        &mut self,
        gpu: &Gpu,
        frame: &Arc<VideoFrame>,
        canvas: (u32, u32),
        effects: Vec<Effect>,
    ) -> anyhow::Result<Vec<u8>> {
        let mut p =
            Project::new("", SequenceSettings { width: canvas.0, height: canvas.1, ..Default::default() });
        let info =
            MediaInfo { width: frame.width, height: frame.height, has_video: true, ..Default::default() };
        let m = MediaItem {
            id: MediaId::new(),
            name: String::new(),
            path: Default::default(),
            kind: MediaKind::Image,
            info,
            proxy: None,
        };
        let mut c = Clip::new("", Source::Media(m.id), Time::ZERO, Time::from_secs(1.0));
        c.transform.fit = FitMode::Stretch;
        c.effects = effects;
        p.media.push(m);
        p.seq_mut().video[0].clips.push(c);
        let img = self.compositor.render(
            &p,
            p.active,
            Time::ZERO,
            &RenderOptions::new((frame.width, frame.height)),
            &mut Still(frame.clone()),
            &mut NoScenes,
        );
        for w in self.compositor.take_warnings() {
            log::warn!("looks: {w}");
        }
        gpu.read_rgba8(&img)
    }
}
pub(super) fn still(rgba: Vec<u8>, width: u32, height: u32) -> Arc<VideoFrame> {
    Arc::new(VideoFrame {
        width,
        height,
        pixels: Pixels::Rgba8(Plane { data: rgba, stride: width as usize * 4, width, height }),
        transfer: Transfer::Srgb,
        quarter_turns: 0,
        pts: Time::ZERO,
        pixel_aspect: 1.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn looks_without_strength_do_nothing_and_change_the_picture_with_it() {
        let gpu = Gpu::headless().unwrap();
        let mut s = Studio::new(&gpu);
        // Greys on top, a skin colour and a sky below.
        let px: Vec<u8> = (0..32 * 16u32)
            .flat_map(|i| {
                let (x, y) = (i % 32, i / 32);
                if y < 8 {
                    let v = (x * 8) as u8;
                    [v, v, v, 255]
                } else if x < 16 {
                    [200, 150, 120, 255]
                } else {
                    [90, 140, 200, 255]
                }
            })
            .collect();
        let f = still(px.clone(), 32, 16);
        let [skin, grey] = [12 * 32 + 8, 2 * 32 + 16].map(|i| {
            move |p: &[u8]| {
                let i = i * 4;
                [p[i] as i32, p[i + 1] as i32, p[i + 2] as i32]
            }
        });
        for id in ALL {
            assert!(!effects(id, 1.0).is_empty(), "{id}");
            let none = s.with(&gpu, &f, (1920, 1080), effects(id, 0.0)).unwrap();
            assert!(none.iter().zip(&px).all(|(a, b)| a.abs_diff(*b) <= 2), "{id} at 0");
            let all = s.with(&gpu, &f, (1920, 1080), effects(id, 1.0)).unwrap();
            let change: f32 =
                all.iter().zip(&px).map(|(a, b)| a.abs_diff(*b) as f32).sum::<f32>() / px.len() as f32;
            assert!((3.0..70.0).contains(&change), "{id}: {change}");
            let ([r, g, b], [gr, _, gb]) = (skin(&all), grey(&all));
            match id {
                "black_white" | "noir" => {
                    assert!((r - g).abs() <= 2 && (g - b).abs() <= 2, "{id} {r} {g} {b}")
                }
                "warm" | "sunset" | "sepia" => assert!(gr - gb > 12, "{id} {gr} {gb}"),
                "cold" | "night" => assert!(gr - gb < -8, "{id} {gr} {gb}"),
                _ => {}
            }
        }
    }
}
