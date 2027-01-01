//! Writing files and reading them again.
mod common;
use common::*;
use std::path::Path;
use ve_core::{
    FrameRate, MediaKind, Time, VideoFrame,
    frame::{ColorMatrix, Pixels, Transfer},
};
use ve_media::*;

/// Colours that suffer most: pure, skin, greys, dark.
const PATCHES: [[u8; 3]; 16] = [
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
    [255, 255, 0],
    [0, 255, 255],
    [255, 0, 255],
    [255, 255, 255],
    [0, 0, 0],
    [128, 128, 128],
    [18, 18, 18],
    [235, 180, 150],
    [90, 50, 30],
    [200, 30, 60],
    [20, 90, 200],
    [255, 128, 0],
    [60, 200, 90],
];
fn patches(w: usize, h: usize) -> Vec<u8> {
    (0..h)
        .flat_map(|y| (0..w).map(move |x| PATCHES[(y * 2 / h) * 8 + x * 8 / w]))
        .flat_map(|[r, g, b]| [r, g, b, 255])
        .collect()
}
fn wide(p: &[u8]) -> Vec<u16> {
    p.iter().map(|v| *v as u16 * 257).collect()
}

/// Colour at a point as a person would see it, by the book.
fn rgb(f: &VideoFrame, x: usize, y: usize) -> [f64; 3] {
    match &f.pixels {
        Pixels::Yuv { planes, bits, matrix, full_range } => {
            assert!(*matrix == ColorMatrix::Bt709 && !full_range);
            let get = |p: usize| {
                let (x, y) = if p == 0 {
                    (x, y)
                } else {
                    (
                        x * planes[p].width as usize / f.width as usize,
                        y * planes[p].height as usize / f.height as usize,
                    )
                };
                let d = &planes[p];
                if *bits > 8 {
                    u16::from_le_bytes([d.data[y * d.stride + x * 2], d.data[y * d.stride + x * 2 + 1]])
                        as f64
                        / (1 << (bits - 8)) as f64
                } else {
                    d.data[y * d.stride + x] as f64
                }
            };
            let (l, u, v) = ((get(0) - 16.0) / 219.0, (get(1) - 128.0) / 224.0, (get(2) - 128.0) / 224.0);
            let (r, b) = (l + 1.5748 * v, l + 1.8556 * u);
            [r, (l - 0.2126 * r - 0.0722 * b) / 0.7152, b].map(|c| (c * 255.0).clamp(0.0, 255.0))
        }
        Pixels::Rgba16(p) => [0, 2, 4].map(|c| {
            u16::from_le_bytes([p.data[y * p.stride + x * 8 + c], p.data[y * p.stride + x * 8 + c + 1]])
                as f64
                / 257.0
        }),
        Pixels::Rgba8(p) => [0, 1, 2].map(|c| p.data[y * p.stride + x * 4 + c] as f64),
    }
}
fn video(w: u32, h: u32, fps: FrameRate, codec: VideoCodec) -> EncoderSettings {
    EncoderSettings {
        video: Some(VideoSettings { preset: "veryfast".into(), ..VideoSettings::new(w, h, fps, codec) }),
        audio: None,
    }
}
fn can(c: VideoCodec) -> bool {
    let ok = available_encoders().0.contains(&c);
    if !ok {
        eprintln!("skipped: {c:?} is not in this FFmpeg");
    }
    ok
}
fn open(p: &Path) -> VideoReader {
    VideoReader::open(p, ReaderOptions::default()).unwrap()
}

/// Frame whose bars say its number, as `common::number` reads them.
fn counter(w: usize, h: usize, n: u32) -> Vec<u8> {
    (0..w * h)
        .flat_map(|i| {
            let v = if n >> ((i % w) * 8 / w) & 1 == 1 { 210 } else { 30 };
            [v, v, v, 255]
        })
        .collect()
}

#[test]
fn colours_come_back_as_they_went() {
    let d = tempfile::tempdir().unwrap();
    for (name, codec, deep, limit) in [
        ("a.mp4", VideoCodec::H264, false, 2.5),
        ("b.mp4", VideoCodec::H265, true, 2.0),
        ("c.mov", VideoCodec::ProRes4444, true, 1.5),
    ] {
        if !can(codec) {
            continue;
        }
        let p = d.path().join(name);
        let mut s = video(1280, 720, FrameRate::FPS_30, codec);
        if let Some(v) = &mut s.video {
            (v.quality, v.ten_bit) = (12, deep);
        }
        let mut e = Encoder::create(&p, s).unwrap();
        let px = patches(1280, 720);
        for i in 0..4 {
            if deep {
                e.push_video(FramePixels::Rgba16(&wide(&px)), i).unwrap()
            } else {
                e.push_video(FramePixels::Rgba8(&px), i).unwrap()
            }
        }
        e.finish().unwrap();
        let f = open(&p).frame_at(Time::from_millis(50)).unwrap();
        assert_eq!(f.transfer, Transfer::Bt709);
        let mut worst = 0.0f64;
        for (i, want) in PATCHES.iter().enumerate() {
            let got = rgb(&f, (i % 8) * 160 + 80, (i / 8) * 360 + 180);
            for c in 0..3 {
                worst = worst.max((got[c] - want[c] as f64).abs());
            }
        }
        eprintln!("{name}: largest colour error {worst:.2} of 255");
        assert!(worst < limit, "{name}: {worst}");
    }
}

/// The graphics chip writes and reads the same pictures in the same order, where there is one.
#[test]
fn the_chip_writes_and_reads_like_the_processor() {
    let d = tempfile::tempdir().unwrap();
    let fps = FrameRate::FPS_30;
    for (name, codec) in [
        ("a.mp4", VideoCodec::H264VideoToolbox),
        ("b.mp4", VideoCodec::H265VideoToolbox),
        ("c.mp4", VideoCodec::H264Vaapi),
    ] {
        if !can(codec) {
            continue;
        }
        let p = d.path().join(name);
        let mut s = video(1280, 720, fps, codec);
        if let Some(v) = &mut s.video {
            v.quality = 12;
        }
        let mut e = Encoder::create(&p, s).unwrap();
        for i in 0..60 {
            e.push_video(FramePixels::Rgba8(&counter(1280, 720, i)), i as i64).unwrap();
        }
        for i in 60..70 {
            e.push_video(FramePixels::Rgba8(&patches(1280, 720)), i).unwrap();
        }
        e.finish().unwrap();
        for hardware in [false, true] {
            let mut r = VideoReader::open(&p, ReaderOptions { hardware }).unwrap();
            for i in (0..60).chain([5, 59, 33]) {
                assert_eq!(number(&r.frame_at(Time::from_frame(i, fps)).unwrap()) as i64, i, "{name}");
            }
            let f = r.frame_at(Time::from_frame(69, fps)).unwrap();
            let mut worst = 0.0f64;
            for (i, want) in PATCHES.iter().enumerate() {
                let got = rgb(&f, (i % 8) * 160 + 80, (i / 8) * 360 + 180);
                for c in 0..3 {
                    worst = worst.max((got[c] - want[c] as f64).abs());
                }
            }
            eprintln!(
                "{codec:?}: read with the chip {}, largest colour error {worst:.2} of 255",
                r.uses_hardware()
            );
            assert!(worst < 6.0, "{name}: {worst}");
        }
    }
}

/// What another program understands from our files.
#[test]
fn other_programs_read_the_same_colours_and_labels() {
    let Some(d) = Files::new() else { return };
    if !can(VideoCodec::H264) {
        return;
    }
    let p = d.path("a.mp4");
    let mut s = video(1280, 720, FrameRate::FPS_29_97, VideoCodec::H264);
    if let Some(v) = &mut s.video {
        v.quality = 12;
    }
    let mut e = Encoder::create(&p, s).unwrap();
    for i in 0..3 {
        e.push_video(FramePixels::Rgba8(&patches(1280, 720)), i).unwrap();
    }
    e.finish().unwrap();
    let out = std::process::Command::new("ffprobe").args(["-v", "error", "-select_streams", "v", "-show_entries", "stream=color_range,color_space,color_transfer,color_primaries,r_frame_rate,pix_fmt,nb_frames,duration_ts,time_base", "-of", "default=nk=0:nw=1"]).arg(&p).output().unwrap();
    let out = String::from_utf8_lossy(&out.stdout).into_owned();
    for want in [
        "color_range=tv",
        "color_space=bt709",
        "color_transfer=bt709",
        "color_primaries=bt709",
        "r_frame_rate=30000/1001",
        "pix_fmt=yuv420p",
        "nb_frames=3",
        "duration_ts=3003",
        "time_base=1/30000",
    ] {
        assert!(out.contains(want), "{want} in\n{out}");
    }
    let raw = std::fs::read(d.make(
        "a.rgb",
        &format!(
            "-i {} -frames:v 1 -vf scale=sws_flags=accurate_rnd+full_chroma_int -pix_fmt rgb24 -f rawvideo",
            p.display()
        ),
    ))
    .unwrap();
    for (i, want) in PATCHES.iter().enumerate() {
        let at = (((i / 8) * 360 + 180) * 1280 + (i % 8) * 160 + 80) * 3;
        assert!(
            (0..3).all(|c| (raw[at + c] as i32 - want[c] as i32).abs() <= 4),
            "{want:?} {:?}",
            &raw[at..at + 3]
        );
    }
    // The index is before the pictures.
    let b = std::fs::read(&p).unwrap();
    let find = |k: &[u8]| b.windows(4).position(|w| w == k).unwrap();
    assert!(find(b"moov") < find(b"mdat"));
}

#[test]
fn every_frame_is_where_it_should() {
    let d = tempfile::tempdir().unwrap();
    for (name, codec, fps) in [
        ("a.mp4", VideoCodec::H264, FrameRate::FPS_29_97),
        ("b.mkv", VideoCodec::H264, FrameRate::FPS_60),
        ("c.mov", VideoCodec::ProRes4444, FrameRate::FPS_23_976),
        ("d.gif", VideoCodec::Gif, FrameRate::FPS_25),
        ("e.mov", VideoCodec::H265, FrameRate { num: 12, den: 1 }),
    ] {
        if !can(codec) {
            continue;
        }
        let p = d.path().join(name);
        let mut e = Encoder::create(&p, video(320, 180, fps, codec)).unwrap();
        for i in 0..70 {
            e.push_video(FramePixels::Rgba8(&counter(320, 180, i)), i as i64).unwrap();
        }
        e.finish().unwrap();
        let (kind, info) = probe(&p).unwrap();
        assert_eq!((kind, info.fps), (MediaKind::Video, fps), "{name}");
        assert!(
            (info.duration - Time::from_frame(70, fps)).abs() <= Time::from_millis(1),
            "{name}: {}",
            info.duration.secs()
        );
        let mut r = open(&p);
        for i in (0..70).chain([5, 69, 33]) {
            let f = r.frame_at(Time::from_frame(i, fps)).unwrap();
            assert_eq!((number(&f) as i64, f.pts), (i, Time::from_frame(i, fps)), "{name}");
        }
    }
}

#[test]
fn transparency_goes_and_comes() {
    let d = tempfile::tempdir().unwrap();
    // Alpha grows from left to right over a flat colour.
    let px: Vec<u8> = (0..320 * 180).flat_map(|i| [200, 100, 50, ((i % 320) * 255 / 319) as u8]).collect();
    for (name, codec) in [("a.mov", VideoCodec::ProRes4444), ("s.png", VideoCodec::PngSequence)] {
        let p = d.path().join(name);
        let mut e = Encoder::create(&p, video(320, 180, FrameRate::FPS_25, codec)).unwrap();
        for i in 0..3 {
            e.push_video(FramePixels::Rgba16(&wide(&px)), i).unwrap();
        }
        e.finish().unwrap();
        let f = if name == "s.png" {
            assert!(exists(&d.path().join("s_00002.png")));
            load_image(&d.path().join("s_00000.png")).unwrap()
        } else {
            VideoFrame::clone(&open(&p).frame_at(Time::ZERO).unwrap())
        };
        let Pixels::Rgba16(pl) = &f.pixels else { panic!("{name}") };
        for x in [0, 40, 160, 250, 319] {
            let at = 90 * pl.stride + x * 8;
            let a = u16::from_le_bytes([pl.data[at + 6], pl.data[at + 7]]) as f64 / 257.0;
            assert!((a - (x * 255 / 319) as f64).abs() < 0.8, "{name} {x}: {a}");
            let c = rgb(&f, x, 90);
            assert!(
                c.iter().zip([200.0, 100.0, 50.0]).all(|(a, b)| (a - b).abs() < 2.0),
                "{name} {x}: {c:?}"
            );
        }
    }
}

#[test]
fn a_click_and_a_flash_written_together_stay_together() {
    let Some(d) = Files::new() else { return };
    if !can(VideoCodec::H264) {
        return;
    }
    let fps = FrameRate::FPS_29_97;
    for (name, codec) in [
        ("a.mp4", AudioCodec::Aac),
        ("b.mov", AudioCodec::Pcm16),
        ("c.mkv", AudioCodec::Flac),
        ("d.mov", AudioCodec::Pcm24),
    ] {
        let p = d.path(name);
        let mut e = Encoder::create(
            &p,
            EncoderSettings {
                audio: Some(AudioSettings::new(codec, 48_000)),
                ..video(320, 180, fps, VideoCodec::H264)
            },
        )
        .unwrap();
        // Flash in frame 40, click in the same sample where that frame starts.
        let at = Time::from_frame(40, fps).to_samples(48_000) as usize;
        let sound: Vec<f32> =
            (0..48_000 * 3).flat_map(|i| if i == at { [0.9, 0.9] } else { [0.0, 0.0] }).collect();
        for i in 0..90 {
            e.push_video(FramePixels::Rgba8(&vec![if i == 40 { 255 } else { 0 }; 320 * 180 * 4]), i).unwrap();
            let s = |n: i64| (Time::from_frame(n, fps).to_samples(48_000) as usize * 2).min(sound.len());
            e.push_audio(&sound[s(i)..s(i + 1)]).unwrap();
        }
        e.finish().unwrap();
        // As this program reads it.
        let mut a = AudioReader::open(&p).unwrap();
        let mut v = vec![0.0; 48_000 * 6];
        a.read(0, 48_000, &mut v).unwrap();
        let loudest =
            |v: &[f32]| (0..v.len() / 2).max_by(|a, b| v[a * 2].abs().total_cmp(&v[b * 2].abs())).unwrap();
        assert!(
            loudest(&v).abs_diff(at) <= if codec == AudioCodec::Aac { 2 } else { 0 },
            "{name}: {} {at}",
            loudest(&v)
        );
        let mut r = open(&p);
        let level_at =
            |r: &mut VideoReader, i: i64| level(&r.frame_at(Time::from_frame(i, fps)).unwrap(), 100, 100);
        assert!(level_at(&mut r, 39) < 40.0 && level_at(&mut r, 40) > 200.0 && level_at(&mut r, 41) < 40.0);
        // And as ffmpeg does.
        let wav = d.make(
            "x.wav",
            &format!("-i {} -vn -af aresample=async=1:first_pts=0 -c:a pcm_f32le", p.display()),
        );
        let mut a = AudioReader::open(&wav).unwrap();
        a.read(0, 48_000, &mut v).unwrap();
        // Millisecond containers move it up to half a millisecond.
        assert!(
            loudest(&v).abs_diff(at) <= if name == "c.mkv" { 26 } else { 2 },
            "{name}: {} {at}",
            loudest(&v)
        );
    }
}

#[test]
fn sound_alone_and_its_formats() {
    let d = tempfile::tempdir().unwrap();
    let tone: Vec<f32> = (0..44_100 * 2)
        .flat_map(|i| {
            let v = (i as f32 * 0.05).sin() * 0.5;
            [v, -v]
        })
        .collect();
    for (name, codec, limit) in [
        ("a.wav", AudioCodec::Pcm16, 2e-5),
        ("b.wav", AudioCodec::Pcm24, 1e-6),
        ("c.wav", AudioCodec::PcmFloat, 0.0),
        ("d.flac", AudioCodec::Flac, 1e-6),
        ("e.m4a", AudioCodec::Aac, 0.02),
        ("f.mp3", AudioCodec::Mp3, 0.02),
    ] {
        if !available_encoders().1.contains(&codec) {
            eprintln!("skipped: {codec:?}");
            continue;
        }
        let p = d.path().join(name);
        let mut e = Encoder::create(
            &p,
            EncoderSettings { video: None, audio: Some(AudioSettings::new(codec, 44_100)) },
        )
        .unwrap();
        for c in tone.chunks(1234) {
            e.push_audio(c).unwrap();
        }
        e.finish().unwrap();
        let mut v = vec![0.0; tone.len()];
        AudioReader::open(&p).unwrap().read(0, 44_100, &mut v).unwrap();
        let worst = v
            .iter()
            .zip(&tone)
            .skip(4000)
            .take(tone.len() - 8000)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(worst <= limit, "{name}: {worst}");
        assert!(
            (probe(&p).unwrap().1.duration - Time::from_secs(2.0)).abs() < Time::from_millis(60),
            "{name}"
        );
    }
}

#[test]
fn odd_sizes_mistakes_and_cancelling() {
    let d = tempfile::tempdir().unwrap();
    if !can(VideoCodec::H264) {
        return;
    }
    let p = d.path().join("odd.mp4");
    let mut e = Encoder::create(&p, video(321, 181, FrameRate::FPS_30, VideoCodec::H264)).unwrap();
    assert_eq!(e.size(), (320, 180));
    e.push_video(FramePixels::Rgba8(&counter(321, 181, 77)), 0).unwrap();
    assert!(e.push_video(FramePixels::Rgba8(&[0; 16]), 1).is_err());
    assert!(e.push_video(FramePixels::Rgba8(&counter(321, 181, 77)), 0).is_err());
    e.finish().unwrap();
    assert_eq!(number(&open(&p).frame_at(Time::ZERO).unwrap()), 77);

    // Dropped half way: nothing is left, and what was there before is not touched.
    let before = std::fs::read(&p).unwrap();
    let mut e = Encoder::create(&p, video(320, 180, FrameRate::FPS_30, VideoCodec::H264)).unwrap();
    for i in 0..50 {
        e.push_video(FramePixels::Rgba8(&counter(320, 180, 1)), i).unwrap();
    }
    drop(e);
    assert_eq!(std::fs::read(&p).unwrap(), before);
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);

    let say = |name: &str, s| format!("{:#}", Encoder::create(&d.path().join(name), s).err().unwrap());
    let e = say("a.mp4x", video(320, 180, FrameRate::FPS_30, VideoCodec::H264));
    assert!(e.contains("no corresponde a ningún formato"), "{e}");
    let e = say("a.wav", video(320, 180, FrameRate::FPS_30, VideoCodec::H264));
    assert!(e.contains("no admite"), "{e}");
    let mut s = video(320, 180, FrameRate::FPS_30, VideoCodec::H264);
    if let Some(v) = &mut s.video {
        v.preset = "turbo".into();
    }
    assert!(say("a.mp4", s).contains("no se pudo crear «a.mp4»"));
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
}

#[test]
fn missing_frames_make_the_previous_one_last() {
    let d = tempfile::tempdir().unwrap();
    if !can(VideoCodec::H264) {
        return;
    }
    let p = d.path().join("a.mp4");
    let mut e = Encoder::create(&p, video(320, 180, FrameRate::FPS_30, VideoCodec::H264)).unwrap();
    for i in [0, 1, 10, 11] {
        e.push_video(FramePixels::Rgba8(&counter(320, 180, i)), i as i64).unwrap();
    }
    e.finish().unwrap();
    let mut r = open(&p);
    for (i, n) in [(0, 0), (1, 1), (9, 1), (10, 10), (11, 11)] {
        assert_eq!(number(&r.frame_at(Time::from_frame(i, FrameRate::FPS_30)).unwrap()), n);
    }
}

#[test]
fn proxies_match_their_original() {
    let Some(d) = Files::new() else { return };
    let side = "geq=lum='if(mod(floor(N/pow(2,floor(X/(W/8)))),2),200,40)':cb=90:cr=200";
    for (name, input, codec) in [
        (
            "a.mp4",
            "-f lavfi -i color=black:s=1280x720:r=30000/1001",
            "-frames:v 60 -c:v libx264 -preset ultrafast -bf 3",
        ),
        (
            "v.mp4",
            "-f lavfi -i color=black:s=1280x720:r=30",
            "-vf settb=1/90000,setpts=N*N/300/TB -frames:v 40 -fps_mode passthrough -enc_time_base 1/90000 -video_track_timescale 90000 -c:v libx264 -preset ultrafast",
        ),
        (
            "k.mkv",
            "-f lavfi -i color=black:s=1280x720:r=24000/1001",
            "-frames:v 60 -c:v libx264 -preset ultrafast",
        ),
    ] {
        let p = d.make(name, &format!("{input},format=yuv420p,{side} {codec}"));
        let out = d.path(&format!("p_{name}.mp4"));
        let mut seen = vec![];
        assert!(
            make_proxy(&p, &out, &mut |v| {
                seen.push(v);
                true
            })
            .unwrap()
        );
        assert!(seen.windows(2).all(|w| w[0] <= w[1]) && seen.last() == Some(&1.0));
        let (mut a, mut b) = (open(&p), open(&out));
        let mut t = Time::ZERO;
        let end = probe(&p).unwrap().1.duration;
        while t < end {
            let (x, y) = (a.frame_at(t).unwrap(), b.frame_at(t).unwrap());
            assert_eq!((number(&x), x.pts), (number(&y), y.pts), "{name} {}", t.secs());
            assert_eq!((y.width, y.height), (960, 540));
            // Unlabelled HD stays BT.709 although the copy is small.
            let (Pixels::Yuv { planes: p, matrix: m, .. }, Pixels::Yuv { planes: q, matrix: n, .. }) =
                (&x.pixels, &y.pixels)
            else {
                panic!()
            };
            assert!(m == n && (p[2].data[1000] as i32 - q[2].data[1000] as i32).abs() < 3);
            t += Time::from_millis(21);
        }
    }
    // Turned and transparent.
    let a = d.counter("t.mp4", "1280x720", "30", 10, "-c:v libx264 -preset ultrafast");
    let r = d.make("r.mp4", &format!("-display_rotation -90 -i {} -c copy", a.display()));
    let out = d.path("pr.mp4");
    make_proxy(&r, &out, &mut |_| true).unwrap();
    let f = open(&out).frame_at(Time::from_millis(170)).unwrap();
    // Frame 5: after a clockwise turn the left bar is on top.
    assert_eq!((f.width, f.height, f.quarter_turns), (540, 960, 0));
    assert_eq!((0..8).map(|b| ((level(&f, 270, 60 + b * 120) > 120.0) as u32) << b).sum::<u32>(), 5);
    let q = d.make(
        "q.mov",
        "-f lavfi -i color=black:s=640x360:r=30:d=0.2,format=rgba,geq=r=200:g=100:b=50:a=128 -c:v png",
    );
    make_proxy(&q, &d.path("pq.mp4"), &mut |_| true).unwrap();
    assert!(probe(&d.path("pq.mp4")).unwrap().1.has_alpha);
    // Cancelled.
    let n = std::fs::read_dir(d.path("x").parent().unwrap()).unwrap().count();
    assert!(!make_proxy(&a, &d.path("no.mp4"), &mut |_| false).unwrap());
    assert_eq!(std::fs::read_dir(d.path("x").parent().unwrap()).unwrap().count(), n);
}
