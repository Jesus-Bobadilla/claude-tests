//! Reading pictures: every frame, in any order, from every kind of file.
mod common;
use common::*;
use ve_core::{
    FrameRate, MediaKind, Time,
    frame::{ColorMatrix, Pixels, Transfer},
};
use ve_media::*;

const B_FRAMES: &str = "-c:v libx264 -preset veryfast -bf 3 -g 48 -crf 20";

fn open(p: &std::path::Path) -> VideoReader {
    VideoReader::open(p, ReaderOptions::default()).unwrap()
}

/// All orders a user can ask for.
fn check_every_order(p: &std::path::Path, fps: FrameRate, n: u32) {
    let mut r = open(p);
    for i in 0..n {
        let f = r.frame_at(Time::from_frame(i as i64, fps)).unwrap();
        assert_eq!((number(&f), f.pts), (i, Time::from_frame(i as i64, fps)), "sequential {i}");
    }
    // The last frames only come out when the decoder is emptied. Past the end the last one stays.
    assert_eq!(number(&r.frame_at(Time::from_secs(1000.0)).unwrap()), n - 1);
    for i in (0..n).rev() {
        assert_eq!(number(&r.frame_at(Time::from_frame(i as i64, fps)).unwrap()), i, "backwards {i}");
    }
    assert_eq!(number(&r.frame_at(Time::from_secs(-5.0)).unwrap()), 0);
    let mut dice = Dice(7);
    for _ in 0..80 {
        let i = dice.below(n as u64) as i64;
        // Anywhere inside the frame, not only at its start.
        let t = Time::from_frame(i, fps) + Time(dice.below(fps.frame_duration().0 as u64) as i64);
        assert_eq!(number(&r.frame_at(t).unwrap()), i as u32, "random {i}");
    }
    // A new reader that starts at the last frame.
    assert_eq!(number(&open(p).frame_at(Time::from_frame(n as i64 - 1, fps)).unwrap()), n - 1);
}

#[test]
fn every_frame_of_h264_with_b_frames() {
    let Some(d) = Files::new() else { return };
    let p = d.counter("a.mp4", "320x180", "30000/1001", 120, B_FRAMES);
    let (kind, info) = probe(&p).unwrap();
    assert_eq!((kind, info.fps, info.width, info.height), (MediaKind::Video, FrameRate::FPS_29_97, 320, 180));
    assert_eq!(
        (info.duration, info.codec.as_str(), info.has_audio, info.has_alpha),
        (Time::from_frame(120, FrameRate::FPS_29_97), "h264", false, false)
    );
    check_every_order(&p, FrameRate::FPS_29_97, 120);
}

#[test]
fn every_frame_in_other_containers() {
    let Some(d) = Files::new() else { return };
    // Milliseconds only, open groups, a clock that does not start at zero, no index at all.
    for (name, rate, fps, codec) in [
        ("a.mkv", "30000/1001", FrameRate::FPS_29_97, "-c:v libx264 -preset veryfast -bf 3 -g 48"),
        (
            "b.mp4",
            "25",
            FrameRate::FPS_25,
            "-c:v libx264 -preset veryfast -bf 3 -g 30 -x264-params open-gop=1",
        ),
        (
            "c.ts",
            "50",
            FrameRate { num: 50, den: 1 },
            "-c:v libx264 -preset veryfast -bf 2 -g 40 -output_ts_offset 100",
        ),
        ("d.webm", "24", FrameRate::FPS_24, "-c:v libvpx-vp9 -deadline realtime -cpu-used 8 -g 40 -live 1"),
        ("e.mov", "24000/1001", FrameRate::FPS_23_976, "-c:v prores_ks -profile:v 0"),
        (
            "f.mp4",
            "30",
            FrameRate::FPS_30,
            "-c:v libx265 -preset ultrafast -bf 3 -g 48 -x265-params log-level=none",
        ),
        ("g.avi", "25", FrameRate::FPS_25, "-c:v mjpeg -q:v 3"),
    ] {
        let p = d.counter(name, "320x180", rate, 120, codec);
        let (_, info) = probe(&p).unwrap();
        assert_eq!(info.fps, fps, "{name}");
        assert!(
            (info.duration - Time::from_frame(120, fps)).abs() <= Time::from_millis(2),
            "{name}: {}",
            info.duration.secs()
        );
        check_every_order(&p, fps, 120);
    }
}

#[test]
fn variable_frame_rate_shows_each_frame_at_its_own_time() {
    let Some(d) = Files::new() else { return };
    // Frame n starts at n²/300 s: long and short frames in one file.
    let p = d.counter("v.mp4", "320x180", "30", 60, "-vf settb=1/90000,setpts=N*N/300/TB -fps_mode passthrough -enc_time_base 1/90000 -video_track_timescale 90000 -c:v libx264 -bf 3 -g 20");
    let start = |n: i64| Time::from_secs((n * n) as f64 / 300.0);
    let mut r = open(&p);
    let mut dice = Dice(3);
    for k in 0..240 {
        let n = if k < 60 {
            k
        } else if k < 120 {
            119 - k
        } else {
            dice.below(60) as i64
        };
        let f = r.frame_at(start(n) + Time::from_millis(1)).unwrap();
        assert_eq!(number(&f) as i64, n);
        assert!((f.pts - start(n)).abs() < Time::from_millis(1));
        if n > 0 {
            assert_eq!(number(&r.frame_at(start(n) - Time::from_millis(1)).unwrap()) as i64, n - 1);
        }
    }
}

#[test]
fn starts_at_its_first_frame_whatever_its_clock_says() {
    let Some(d) = Files::new() else { return };
    let p = d.counter("a.mkv", "320x180", "25", 50, "-c:v libx264 -bf 2 -g 20 -output_ts_offset 7.3");
    assert_eq!(number(&open(&p).frame_at(Time::ZERO).unwrap()), 0);
    assert!((probe(&p).unwrap().1.duration - Time::from_secs(2.0)).abs() <= Time::from_millis(2));
    // Cut without recompressing: the edit list hides the frames between the key frame and the cut.
    let a = d.counter("b.mp4", "320x180", "25", 100, "-c:v libx264 -bf 3 -g 50");
    let c = d.make("c.mp4", &format!("-ss 1.2 -i {} -c copy", a.display()));
    let mut r = open(&c);
    for i in [0, 1, 40, 69, 3] {
        assert_eq!(number(&r.frame_at(Time::from_frame(i, FrameRate::FPS_25)).unwrap()) as i64, 30 + i);
    }
}

#[test]
fn rotation_and_pixel_shape() {
    let Some(d) = Files::new() else { return };
    let a = d.counter("a.mp4", "320x180", "30", 10, B_FRAMES);
    for (deg, turns) in [(90, 3), (-90, 1), (180, 2)] {
        let p = d.make("r.mp4", &format!("-display_rotation {deg} -i {} -c copy", a.display()));
        let f = open(&p).frame_at(Time::ZERO).unwrap();
        // FFmpeg's option is counter clockwise; ours is clockwise.
        assert_eq!(f.quarter_turns, turns, "{deg}");
        let (_, i) = probe(&p).unwrap();
        let size = if turns == 2 { (320, 180) } else { (180, 320) };
        assert_eq!(((i.width, i.height), f.display_size()), (size, size));
        let t = MediaCache::at(d.path("cache")).thumbnail(&p, Time::ZERO, 90).unwrap();
        assert_eq!((t.width, t.height), if turns == 2 { (160, 90) } else { (51, 90) });
    }
    let p = d.counter("s.mp4", "720x576", "25", 5, "-vf setsar=16/15 -c:v libx264");
    let f = open(&p).frame_at(Time::ZERO).unwrap();
    assert_eq!((f.display_size(), probe(&p).unwrap().1.width), ((768, 576), 768));
}

#[test]
fn pixel_formats_and_colour_labels() {
    let Some(d) = Files::new() else { return };
    let p = d.counter("ten.mp4", "320x180", "30", 12, "-pix_fmt yuv420p10le -c:v libx264 -bf 2");
    let mut r = open(&p);
    for i in 0..12 {
        assert_eq!(number(&r.frame_at(Time::from_frame(i, FrameRate::FPS_30)).unwrap()) as i64, i);
    }
    let f = r.frame_at(Time::ZERO).unwrap();
    let Pixels::Yuv { planes, bits: 10, matrix: ColorMatrix::Bt601, full_range: false } = &f.pixels else {
        panic!("{:?}", f.transfer)
    };
    assert_eq!((planes[0].stride, planes[1].width, planes[1].height), (640, 160, 90));

    let hdr = d.make("hdr.mp4", "-f lavfi -i color=gray:s=1280x720:r=30 -frames:v 3 -pix_fmt yuv420p10le -c:v libx264 -bsf:v h264_metadata=colour_primaries=9:transfer_characteristics=18:matrix_coefficients=9");
    let f = open(&hdr).frame_at(Time::ZERO).unwrap();
    assert!(
        matches!(f.pixels, Pixels::Yuv { matrix: ColorMatrix::Bt2020, .. }) && f.transfer == Transfer::Hlg
    );

    let hd =
        d.make("hd.mp4", "-f lavfi -i color=gray:s=1280x720:r=30 -frames:v 3 -pix_fmt yuv422p -c:v libx264");
    let f = open(&hd).frame_at(Time::ZERO).unwrap();
    assert!(
        matches!(&f.pixels, Pixels::Yuv { matrix: ColorMatrix::Bt709, planes, .. } if (planes[1].width, planes[1].height) == (640, 720))
    );

    let full =
        d.make("full.mov", "-f lavfi -i color=white:s=320x180:r=30 -frames:v 3 -pix_fmt yuvj420p -c:v mjpeg");
    let f = open(&full).frame_at(Time::ZERO).unwrap();
    assert!(matches!(f.pixels, Pixels::Yuv { full_range: true, .. }) && level(&f, 5, 5) > 253.0);

    // Semi planar storage, what graphics cards give, comes out as three planes.
    let nv = d.make("nv.mkv", "-f lavfi -i color=red:s=320x180:r=30 -frames:v 3 -pix_fmt nv12 -c:v rawvideo");
    let f = open(&nv).frame_at(Time::ZERO).unwrap();
    let Pixels::Yuv { planes, .. } = &f.pixels else { panic!() };
    assert!(
        (planes[1].data[50] as i32 - 90).abs() < 3 && (planes[2].data[50] as i32 - 240).abs() < 3,
        "{} {}",
        planes[1].data[50],
        planes[2].data[50]
    );
}

#[test]
fn transparency_survives() {
    let Some(d) = Files::new() else { return };
    // Left half orange and half transparent, right half clear.
    let src = "-f lavfi -i color=black:s=320x180:r=30:d=0.17,format=rgba,geq=r=200:g=100:b=50:a='if(lt(X,160),128,0)'";
    for (name, codec, deep) in [
        ("p.mov", "-c:v prores_ks -profile:v 4444 -pix_fmt yuva444p10le", true),
        ("q.mov", "-c:v png", false),
        ("v.webm", "-c:v libvpx-vp9 -pix_fmt yuva420p -crf 10 -b:v 0", false),
        ("g.gif", "-vf split[a][b];[a]palettegen[p];[b][p]paletteuse=alpha_threshold=10", false),
    ] {
        let p = d.make(name, &format!("{src} {codec}"));
        let (kind, info) = probe(&p).unwrap();
        assert!(info.has_alpha && kind == MediaKind::Video, "{name}");
        let f = open(&p).frame_at(Time::from_millis(40)).unwrap();
        let at = |x: usize, c: usize| match &f.pixels {
            Pixels::Rgba8(p) => p.data[90 * p.stride + x * 4 + c] as f32,
            Pixels::Rgba16(p) => {
                u16::from_le_bytes([
                    p.data[90 * p.stride + x * 8 + c * 2],
                    p.data[90 * p.stride + x * 8 + c * 2 + 1],
                ]) as f32
                    / 257.0
            }
            _ => panic!("{name} lost its transparency"),
        };
        assert_eq!(matches!(f.pixels, Pixels::Rgba16(_)), deep, "{name}");
        assert!(at(300, 3) < 1.5, "{name}");
        if name != "g.gif" {
            let got = [at(80, 0), at(80, 1), at(80, 2), at(80, 3)];
            assert!(
                got.iter().zip([200.0, 100.0, 50.0, 128.0]).all(|(a, b)| (a - b).abs() < 3.5),
                "{name}: {got:?}"
            );
        }
    }
}

#[test]
fn hardware_request_falls_back_to_software() {
    let Some(d) = Files::new() else { return };
    let p = d.counter("a.mp4", "320x180", "30", 30, B_FRAMES);
    let mut r = VideoReader::open(&p, ReaderOptions { hardware: true }).unwrap();
    for i in [0, 29, 12, 13] {
        assert_eq!(number(&r.frame_at(Time::from_frame(i, FrameRate::FPS_30)).unwrap()) as i64, i);
    }
    eprintln!("hardware decoding in this machine: {}", r.uses_hardware());
}

#[test]
fn damaged_and_strange_files_explain_themselves() {
    let Some(d) = Files::new() else { return };
    let say = |p: &std::path::Path| format!("{:#}", import(p).unwrap_err());
    assert!(say(&d.path("no.mp4")).contains("no se encontró «no.mp4»"));
    std::fs::write(d.path("empty.mp4"), b"").unwrap();
    assert!(say(&d.path("empty.mp4")).contains("está vacío"));
    std::fs::write(d.path("text.mp4"), "hola ".repeat(5000)).unwrap();
    let e = say(&d.path("text.mp4"));
    assert!(e.contains("no se pudo importar «text.mp4»") && e.contains("dañado"), "{e}");
    std::fs::create_dir(d.path("dir.mp4")).unwrap();
    assert!(say(&d.path("dir.mp4")).contains("carpeta"));
    std::fs::write(d.path("x.heic"), b"abc").unwrap();
    assert!(say(&d.path("x.heic")).contains("HEIC"));
    // A download cut in half still shows what it has.
    let whole = std::fs::read(d.counter("a.mkv", "320x180", "30", 90, B_FRAMES)).unwrap();
    let half = d.path("half.mkv");
    std::fs::write(&half, &whole[..whole.len() / 2]).unwrap();
    let info = probe(&half).unwrap().1;
    assert!(
        info.duration > Time::from_secs(0.8) && info.duration < Time::from_secs(2.5),
        "{}",
        info.duration.secs()
    );
    let mut r = open(&half);
    assert_eq!(number(&r.frame_at(Time::from_frame(20, FrameRate::FPS_30)).unwrap()), 20);
    let last = number(&r.frame_at(Time::from_secs(10.0)).unwrap());
    assert!((25..80).contains(&last), "{last}");
    std::fs::write(d.path("m.GLB"), b"glTF").unwrap();
    assert_eq!(import(&d.path("m.GLB")).unwrap().kind, MediaKind::Model);
}

#[test]
fn missing_duration_and_bare_streams() {
    let Some(d) = Files::new() else { return };
    // What a browser records: neither length nor index.
    let p = d.counter("live.webm", "320x180", "30", 75, "-c:v libvpx -deadline realtime -g 30 -live 1");
    assert!(
        (probe(&p).unwrap().1.duration - Time::from_secs(2.5)).abs() < Time::from_millis(5),
        "{}",
        probe(&p).unwrap().1.duration.secs()
    );
    check_every_order(&p, FrameRate::FPS_30, 75);
    let p = d.counter(
        "raw.h264",
        "320x180",
        "25",
        60,
        "-c:v libx264 -bf 0 -g 20 -bsf:v h264_mp4toannexb -f h264",
    );
    assert_eq!(probe(&p).unwrap().0, MediaKind::Video);
    let mut r = open(&p);
    for i in [0, 1, 30, 59, 2] {
        assert_eq!(number(&r.frame_at(Time::from_frame(i, FrameRate::FPS_25)).unwrap()) as i64, i);
    }
}

#[test]
fn covers_of_music_are_not_video() {
    let Some(d) = Files::new() else { return };
    let cover = d.make("c.png", "-f lavfi -i color=red:s=300x300 -frames:v 1");
    for (name, options) in [
        ("a.mp3", "-c:a libmp3lame -c:v mjpeg -id3v2_version 3"),
        ("b.m4a", "-c:a aac -c:v png -disposition:v attached_pic"),
        ("c.flac", "-c:a flac -c:v png -disposition:v attached_pic"),
    ] {
        let p = d.make(name, &format!("-f lavfi -i sine=d=2 -i {} -map 0 -map 1 {options}", cover.display()));
        let (kind, i) = probe(&p).unwrap();
        assert_eq!((kind, i.has_video, i.has_audio, i.width), (MediaKind::Audio, false, true, 0), "{name}");
        assert!(
            (i.duration - Time::from_secs(2.0)).abs() < Time::from_millis(80),
            "{name}: {}",
            i.duration.secs()
        );
        assert!(
            VideoReader::open(&p, ReaderOptions::default())
                .err()
                .unwrap()
                .root_cause()
                .to_string()
                .contains("no contiene video")
        );
    }
}

/// Camcorder tapes store chroma at a quarter of the width.
#[test]
fn old_chroma_layouts() {
    let Some(d) = Files::new() else { return };
    let p = d.counter("dv.avi", "720x480", "30000/1001", 40, "-c:v dvvideo -pix_fmt yuv411p");
    let mut r = open(&p);
    for i in [0, 39, 7] {
        assert_eq!(number(&r.frame_at(Time::from_frame(i, FrameRate::FPS_29_97)).unwrap()) as i64, i);
    }
    let Pixels::Yuv { planes, .. } = &r.frame_at(Time::ZERO).unwrap().pixels else { panic!() };
    assert_eq!((planes[1].width, planes[1].height), (180, 480));
    assert_eq!(MediaCache::at(d.path("cache")).thumbnail(&p, Time::ZERO, 120).unwrap().height, 120);
}
