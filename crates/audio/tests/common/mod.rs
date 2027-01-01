//! Synthetic sources and measuring tools shared by the tests.
#![allow(dead_code)]
use std::{collections::HashMap, f64::consts::TAU};
use ve_audio::Mixer;
use ve_core::*;

pub const R: u32 = 48_000;
pub type Wave = Box<dyn Fn(i64) -> [f32; 2] + std::marker::Send>;

/// Sounds defined by a formula of the sample number.
#[derive(Default)]
pub struct Syn {
    pub waves: HashMap<MediaId, Wave>,
    pub reads: usize,
}
impl AudioSource for Syn {
    fn read(&mut self, media: MediaId, start: i64, _rate: u32, out: &mut [f32]) -> bool {
        self.reads += 1;
        let Some(w) = self.waves.get(&media) else { return false };
        for (i, f) in out.chunks_mut(2).enumerate() {
            f.copy_from_slice(&w(start + i as i64));
        }
        true
    }
}
pub fn sine(freq: f64, amp: f64) -> Wave {
    Box::new(move |n| [(amp * (TAU * freq * n as f64 / R as f64).sin()) as f32; 2])
}
pub fn impulse(at: i64) -> Wave {
    Box::new(move |n| if n == at { [1.0; 2] } else { [0.0; 2] })
}
/// White noise that only depends on the sample number.
pub fn noise(amp: f32, seed: u64) -> Wave {
    Box::new(move |n| {
        let h = |k: u64| {
            let mut x =
                (n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ k.wrapping_mul(0xD1B5_4A32_D192_ED03);
            x ^= x >> 30;
            x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
            x ^= x >> 27;
            x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
            x ^= x >> 31;
            ((x >> 40) as f32 / (1u64 << 23) as f32 - 1.0) * amp
        };
        [h(seed * 2 + 1), h(seed * 2 + 2)]
    })
}

pub struct Rig {
    pub p: Project,
    pub src: Syn,
}
impl Rig {
    /// A project with `n` empty audio tracks.
    pub fn new(n: usize) -> Self {
        let mut p = Project::default();
        p.sequences[0].audio = (0..n).map(|i| Track::new(TrackKind::Audio, format!("A{i}"))).collect();
        Self { p, src: Syn::default() }
    }
    pub fn media(&mut self, w: Wave) -> MediaId {
        let id = MediaId::new();
        self.src.waves.insert(id, w);
        id
    }
    /// Put a sound on a track.
    pub fn clip(&mut self, track: usize, w: Wave, start: f64, dur: f64) -> &mut Clip {
        let m = self.media(w);
        let t = &mut self.p.sequences[0].audio[track];
        t.clips.push(Clip::new("c", Source::Media(m), Time::from_secs(start), Time::from_secs(dur)));
        t.clips.last_mut().unwrap()
    }
    pub fn track(&mut self, i: usize) -> &mut Track {
        &mut self.p.sequences[0].audio[i]
    }
    pub fn fx(&mut self, i: usize, e: Effect) -> EffectId {
        let id = e.id;
        self.track(i).mix.effects.push(e);
        id
    }
    pub fn bus(&mut self) -> BusId {
        let b =
            Bus { id: BusId::new(), name: "B".into(), muted: false, solo: false, mix: ChannelMix::default() };
        let id = b.id;
        self.p.sequences[0].buses.push(b);
        id
    }
    pub fn mix_with(&mut self, m: &mut Mixer, start: i64, n: usize, block: usize) -> Vec<[f32; 2]> {
        let mut out = vec![0.0; n * 2];
        let mut at = start;
        for c in out.chunks_mut(block * 2) {
            m.mix(&self.p, self.p.active, at, c, &mut self.src);
            at += c.len() as i64 / 2;
        }
        out.as_chunks::<2>().0.to_vec()
    }
    pub fn mix(&mut self, start: i64, n: usize) -> Vec<[f32; 2]> {
        self.mix_with(&mut Mixer::new(R), start, n, 512)
    }
}
pub fn fx(kind: &str) -> Effect {
    Effect::new(kind).unwrap()
}

pub fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}
pub fn rms(x: &[[f32; 2]], c: usize) -> f64 {
    (x.iter().map(|f| (f[c] as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}
pub fn peak(x: &[[f32; 2]]) -> f32 {
    x.iter().flatten().fold(0.0, |m, v| m.max(v.abs()))
}
/// Amplitude of a frequency, with a Hann window.
pub fn tone(x: &[[f32; 2]], c: usize, freq: f64) -> f64 {
    let (mut re, mut im, mut sum) = (0.0, 0.0, 0.0);
    for (i, f) in x.iter().enumerate() {
        let w = (std::f64::consts::PI * i as f64 / x.len() as f64).sin().powi(2);
        let (s, k) = (TAU * freq * i as f64 / R as f64).sin_cos();
        re += f[c] as f64 * k * w;
        im += f[c] as f64 * s * w;
        sum += w;
    }
    2.0 * (re * re + im * im).sqrt() / sum
}
/// Frequency with the most energy between two limits.
pub fn pitch(x: &[[f32; 2]], lo: f64, hi: f64) -> f64 {
    let (mut best, mut at) = (0.0, lo);
    let mut f = lo;
    while f < hi {
        let v = tone(x, 0, f);
        if v > best {
            best = v;
            at = f;
        }
        f += 1.0;
    }
    at
}
/// Largest difference between two sounds.
pub fn diff(a: &[[f32; 2]], b: &[[f32; 2]]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).flat_map(|(a, b)| [(a[0] - b[0]).abs(), (a[1] - b[1]).abs()]).fold(0.0, f32::max)
}
pub fn write_wav(path: &std::path::Path, x: &[[f32; 2]], rate: u32) {
    let mut b = Vec::new();
    let data = x.len() as u32 * 8;
    b.extend(b"RIFF");
    b.extend((36 + data).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(3u16.to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(rate.to_le_bytes());
    b.extend((rate * 8).to_le_bytes());
    b.extend(8u16.to_le_bytes());
    b.extend(32u16.to_le_bytes());
    b.extend(b"data");
    b.extend(data.to_le_bytes());
    for f in x {
        for v in f {
            b.extend(v.to_le_bytes());
        }
    }
    std::fs::write(path, b).unwrap();
}
