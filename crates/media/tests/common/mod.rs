//! Test files made with the ffmpeg program, and how to read what they contain.
#![allow(dead_code)]
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use ve_core::{
    VideoFrame,
    frame::{Pixels, Plane},
};

/// Bars that write the frame number in binary: bit `b` is the bar number `b` of eight.
pub const COUNTER: &str = "geq=lum='if(mod(floor(N/pow(2,floor(X/(W/8)))),2),200,40)':cb=128:cr=128";

pub struct Files {
    dir: tempfile::TempDir,
}
impl Files {
    /// `None`, with a message, when the program is missing.
    pub fn new() -> Option<Self> {
        let ok = Command::new("ffmpeg")
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            eprintln!("skipped: the ffmpeg program is not installed");
            return None;
        }
        Some(Self { dir: tempfile::tempdir().unwrap() })
    }
    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
    /// Whether this ffmpeg was built with an encoder. Homebrew's lacks libvorbis and libwebp; those cases are left out there.
    pub fn can_encode(&self, name: &str) -> bool {
        let list = Command::new("ffmpeg").args(["-hide_banner", "-encoders"]).output().unwrap().stdout;
        let yes = String::from_utf8_lossy(&list).lines().any(|l| l.split_whitespace().nth(1) == Some(name));
        if !yes {
            eprintln!("skipped: this ffmpeg has no {name}");
        }
        yes
    }
    /// Runs ffmpeg with arguments separated by spaces (`~` stands for a space inside an argument).
    pub fn make(&self, name: &str, args: &str) -> PathBuf {
        let p = self.path(name);
        let out = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y"])
            .args(args.split_whitespace().map(|a| a.replace('~', " ")))
            .arg(&p)
            .current_dir(self.dir.path())
            .output()
            .unwrap();
        assert!(out.status.success(), "ffmpeg {args}\n{}", String::from_utf8_lossy(&out.stderr));
        p
    }
    /// Video whose frames carry their number. `codec` are the encoder options.
    pub fn counter(&self, name: &str, size: &str, rate: &str, frames: u32, codec: &str) -> PathBuf {
        self.make(name, &format!("-f lavfi -i color=black:s={size}:r={rate},format=yuv420p,{COUNTER} -frames:v {frames} {codec}"))
    }
}

fn sample(p: &Plane, wide: bool, bits: u32, x: u32, y: u32) -> f32 {
    let at = y as usize * p.stride + x as usize * if wide { 2 } else { 1 };
    if wide {
        u16::from_le_bytes([p.data[at], p.data[at + 1]]) as f32 / (1 << (bits - 8)) as f32
    } else {
        p.data[at] as f32
    }
}
/// Luma (or red) at a point, in 8 bit units.
pub fn level(f: &VideoFrame, x: u32, y: u32) -> f32 {
    match &f.pixels {
        Pixels::Yuv { planes, bits, .. } => sample(&planes[0], *bits > 8, *bits, x, y),
        Pixels::Rgba8(p) => p.data[y as usize * p.stride + x as usize * 4] as f32,
        Pixels::Rgba16(p) => sample(p, true, 16, x * 4, y),
    }
}
/// Number written in a frame.
pub fn number(f: &VideoFrame) -> u32 {
    (0..8)
        .map(|b| {
            let v = level(f, f.width * (2 * b + 1) / 16, f.height / 2);
            assert!((v - 40.0).abs() < 50.0 || (v - 200.0).abs() < 50.0, "unreadable bar: {v}");
            ((v > 120.0) as u32) << b
        })
        .sum()
}
/// Repeatable random numbers.
pub struct Dice(pub u64);
impl Dice {
    pub fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}
pub fn exists(p: &Path) -> bool {
    p.metadata().is_ok_and(|m| m.len() > 0)
}
