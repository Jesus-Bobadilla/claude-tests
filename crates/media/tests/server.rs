//! Background decoding: right frames, nothing waits, memory under control.
mod common;
use common::*;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use ve_core::{FrameRate, FrameSource, MediaId, MediaItem, MediaKind, Time};
use ve_media::*;

const FPS: FrameRate = FrameRate::FPS_30;
const LONG_GROUPS: &str = "-c:v libx264 -preset veryfast -bf 3 -g 60";

fn item(path: PathBuf, kind: MediaKind) -> MediaItem {
    MediaItem { id: MediaId::new(), name: String::new(), path, kind, info: Default::default(), proxy: None }
}
fn at(n: i64) -> Time {
    Time::from_frame(n, FPS)
}
fn server(mb: usize) -> Arc<FrameServer> {
    Arc::new(FrameServer::new(FrameServerOptions { cache_bytes: mb << 20, ..Default::default() }))
}
/// Asks as the preview does until the exact frame is there.
fn wait(s: &FrameServer, m: MediaId, t: Time, rate: f64) -> (u32, Duration) {
    let from = Instant::now();
    loop {
        s.request(m, t, rate);
        if let FrameResult::Exact(f) = s.try_frame(m, t) {
            return (number(&f), from.elapsed());
        }
        assert!(from.elapsed() < Duration::from_secs(20), "it never came");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn blocking_frames_are_exact_from_many_threads() {
    let Some(d) = Files::new() else { return };
    let a = item(d.counter("a.mp4", "320x180", "30", 200, LONG_GROUPS), MediaKind::Video);
    let b = item(
        d.counter("b.mkv", "320x180", "30", 200, "-c:v libx264 -preset veryfast -g 30"),
        MediaKind::Video,
    );
    let s = server(20);
    s.set_media(&[a.clone(), b.clone()], false);
    std::thread::scope(|scope| {
        for k in 0..4u64 {
            let (s, m) = (s.clone(), if k % 2 == 0 { a.id } else { b.id });
            scope.spawn(move || {
                let mut source = BlockingFrames(s.clone());
                let mut dice = Dice(k);
                for i in 0..200 {
                    let n = match k {
                        0 | 1 => i,
                        2 => 199 - i,
                        _ => dice.below(200) as i64,
                    };
                    assert_eq!(number(&source.frame(m, at(n)).unwrap()) as i64, n, "thread {k}");
                }
            });
        }
    });
    assert_eq!(number(&s.frame_blocking(a.id, Time::from_secs(99.0)).unwrap()), 199);
    assert!(s.cached_bytes() <= 20 << 20 && s.take_errors().is_empty());
}

#[test]
fn memory_has_a_limit() {
    let Some(d) = Files::new() else { return };
    let files: Vec<_> = (0..3)
        .map(|i| item(d.counter(&format!("{i}.mp4"), "640x360", "30", 150, LONG_GROUPS), MediaKind::Video))
        .collect();
    // A frame takes 345 600 bytes: six megabytes are eighteen frames.
    let s = server(6);
    s.set_media(&files, false);
    let mut most = 0;
    for n in 0..150 {
        for (k, f) in files.iter().enumerate() {
            let n = if k == 1 { 149 - n } else { n };
            s.request(f.id, at(n), if k == 1 { -1.0 } else { 1.0 });
            most = most.max(s.cached_bytes());
            assert_eq!(number(&s.frame_blocking(f.id, at(n)).unwrap()) as i64, n);
        }
    }
    eprintln!("most memory used: {} of {}", most, 6 << 20);
    assert!(most <= 6 << 20 && most > 3 << 20);
    // Even less than a frame works.
    let s = FrameServer::new(FrameServerOptions { cache_bytes: 1000, ..Default::default() });
    s.set_media(&files, false);
    for n in [0, 1, 80, 20] {
        assert_eq!(wait(&s, files[0].id, at(n), 1.0).0 as i64, n);
    }
    s.set_media(&[], false);
    assert_eq!(s.cached_bytes(), 0);
}

/// Two clips of the same file, one file more, at 30 pictures per second in both directions.
#[test]
fn playing_in_real_time_keeps_up() {
    let Some(d) = Files::new() else { return };
    let a = item(d.counter("a.mp4", "640x360", "30", 250, LONG_GROUPS), MediaKind::Video);
    let b = item(d.counter("b.mp4", "640x360", "30", 250, LONG_GROUPS), MediaKind::Video);
    let s = server(300);
    s.set_media(&[a.clone(), b.clone()], false);
    for (rate, start) in [(1i64, [0, 120, 30]), (-1, [70, 200, 90])] {
        let places = [(a.id, start[0]), (a.id, start[1]), (b.id, start[2])];
        for (m, n) in places {
            wait(&s, m, at(n), rate as f64);
        }
        let (mut late, from) = (0, Instant::now());
        for i in 0..60 {
            let mut source = RealtimeFrames::new(s.clone(), rate as f64);
            for (m, n) in places {
                let n = n + i * rate;
                let f = source.frame(m, at(n)).expect("there is always something to show");
                if !source.pending {
                    assert_eq!(number(&f) as i64, n);
                }
            }
            late += source.pending as u32;
            std::thread::sleep(
                (from + Duration::from_millis(33) * (i as u32 + 1)).saturating_duration_since(Instant::now()),
            );
        }
        eprintln!("rate {rate}: {late} of 60 pictures were late");
        // The machine of the tests is shared: some lateness is not a fault.
        assert!(late <= 12, "rate {rate}: {late}");
    }
}

#[test]
fn scrubbing_answers_to_the_last_position() {
    let Some(d) = Files::new() else { return };
    let p = d.counter("a.mp4", "1280x720", "30", 250, "-c:v libx264 -preset ultrafast -bf 3 -g 250");
    let m = item(p, MediaKind::Video);
    let s = server(200);
    s.set_media(std::slice::from_ref(&m), false);
    wait(&s, m.id, Time::ZERO, 0.0);
    let (mut dice, mut slowest, mut shown) = (Dice(1), Duration::ZERO, 0);
    for _ in 0..120 {
        let t = at(dice.below(250) as i64);
        let from = Instant::now();
        s.request(m.id, t, 0.0);
        shown += s.try_frame(m.id, t).frame().is_some() as u32;
        slowest = slowest.max(from.elapsed());
        std::thread::sleep(Duration::from_millis(4));
    }
    let (n, took) = wait(&s, m.id, at(240), 0.0);
    // Time that the same jump takes with nothing else to do.
    let alone = Instant::now();
    VideoReader::open(&m.path, ReaderOptions::default()).unwrap().frame_at(at(240)).unwrap();
    let alone = alone.elapsed();
    eprintln!("the slowest answer took {slowest:?}; the last frame came in {took:?} (alone: {alone:?})");
    assert!(n == 240 && shown == 120 && slowest < Duration::from_millis(50));
    assert!(took < alone * 6 + Duration::from_millis(300), "old requests were not dropped");
}

#[test]
fn images_failures_and_proxies() {
    let Some(d) = Files::new() else { return };
    save_image(&d.path("i.png"), 8, 4, &[9, 8, 7, 255].repeat(32)).unwrap();
    std::fs::write(d.path("bad.mp4"), "nothing".repeat(999)).unwrap();
    let image = item(d.path("i.png"), MediaKind::Image);
    let bad = item(d.path("bad.mp4"), MediaKind::Video);
    let sound = item(d.path("x.wav"), MediaKind::Audio);
    let mut video = item(d.counter("v.mp4", "1280x720", "30", 40, LONG_GROUPS), MediaKind::Video);
    let s = server(100);
    let list = |v: &MediaItem| vec![image.clone(), bad.clone(), sound.clone(), v.clone()];
    s.set_media(&list(&video), true);
    assert_eq!(s.frame_blocking(image.id, Time::from_secs(77.0)).unwrap().width, 8);
    assert!(matches!(s.try_frame(image.id, Time::ZERO), FrameResult::Exact(_)));
    assert!(matches!(s.try_frame(sound.id, Time::ZERO), FrameResult::Nothing));
    for _ in 0..5 {
        assert!(format!("{:#}", s.frame_blocking(bad.id, Time::ZERO).unwrap_err()).contains("bad.mp4"));
        s.request(bad.id, Time::ZERO, 1.0);
        assert!(matches!(s.try_frame(bad.id, Time::ZERO), FrameResult::Nothing));
    }
    let e = s.take_errors();
    assert!(e.len() == 1 && e[0].0 == bad.id, "{e:?}");
    assert!(s.take_errors().is_empty());

    // The proxy is used only when asked for, and while it opens the old picture stays.
    assert_eq!(s.frame_blocking(video.id, at(5)).unwrap().width, 1280);
    make_proxy(&video.path, &d.path("p.mp4"), &mut |_| true).unwrap();
    video.proxy = Some(d.path("p.mp4"));
    s.set_media(&list(&video), true);
    assert!(s.try_frame(video.id, at(5)).frame().is_some());
    let f = s.frame_blocking(video.id, at(5)).unwrap();
    assert_eq!((f.width, number(&f)), (960, 5));
    s.set_media(&list(&video), false);
    assert_eq!(s.frame_blocking(video.id, at(6)).unwrap().width, 1280);
    // A damaged proxy is not the end of the world.
    std::fs::write(d.path("q.mp4"), "nothing".repeat(999)).unwrap();
    video.proxy = Some(d.path("q.mp4"));
    s.set_media(&list(&video), true);
    let f = s.frame_blocking(video.id, at(7)).unwrap();
    assert!(f.width == 1280 && number(&f) == 7 && s.take_errors().is_empty());
    // A file that gets repaired.
    std::fs::copy(&video.path, &bad.path).unwrap();
    s.reload(bad.id);
    assert_eq!(number(&s.frame_blocking(bad.id, at(3)).unwrap()), 3);
}

/// Not a check, a measure: `cargo test -p ve-media --test server speed -- --ignored --nocapture`.
#[test]
#[ignore = "measure"]
fn speed() {
    let Some(d) = Files::new() else { return };
    let fast = |p: &Path, name: &str| {
        let n = 300;
        let mut r = VideoReader::open(p, ReaderOptions::default()).unwrap();
        let t = Instant::now();
        for i in 0..n {
            r.frame_at(at(i)).unwrap();
        }
        let reader = n as f64 / t.elapsed().as_secs_f64();
        let m = item(p.into(), MediaKind::Video);
        let s = server(768);
        s.set_media(std::slice::from_ref(&m), false);
        let t = Instant::now();
        for i in 0..n {
            s.frame_blocking(m.id, at(i)).unwrap();
        }
        let served = n as f64 / t.elapsed().as_secs_f64();
        let t = Instant::now();
        std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(p)
            .args(["-f", "null", "-"])
            .status()
            .unwrap();
        eprintln!(
            "{name}: reader {reader:.0} frames/s, server {served:.0}, ffmpeg alone {:.0}",
            n as f64 / t.elapsed().as_secs_f64()
        );
    };
    let src = "-f lavfi -i testsrc2=s=1920x1080:r=30,noise=alls=12:allf=t -frames:v 300 -pix_fmt";
    fast(
        &d.make("h.mp4", &format!("{src} yuv420p -c:v libx264 -preset veryfast -bf 3 -b:v 12M")),
        "H.264 1080p 12 Mbit/s",
    );
    fast(&d.make("p.mov", &format!("{src} yuv422p10le -c:v prores_ks -profile:v 2")), "ProRes 422 1080p");
    let px = vec![90u8; 1920 * 1080 * 4];
    for codec in [VideoCodec::H264, VideoCodec::ProRes4444] {
        let mut e = Encoder::create(
            &d.path("o.mov"),
            EncoderSettings {
                video: Some(VideoSettings {
                    preset: "veryfast".into(),
                    ..VideoSettings::new(1920, 1080, FPS, codec)
                }),
                audio: None,
            },
        )
        .unwrap();
        let t = Instant::now();
        for i in 0..100 {
            e.push_video(FramePixels::Rgba8(&px), i).unwrap();
        }
        e.finish().unwrap();
        eprintln!(
            "{codec:?} encoding of 1080p flat frames: {:.0} frames/s",
            100.0 / t.elapsed().as_secs_f64()
        );
    }
}

/// On the way to a distant frame those that no other needs are not decoded. That must never change what is shown.
#[test]
fn jumps_leave_out_only_what_is_not_seen() {
    let Some(d) = Files::new() else { return };
    // Regular, except for six frames that stay for two seconds.
    let pause =
        |n: i64| Time::from_secs((n + (1..=6).filter(|k| n > k * 18).count() as i64 * 60) as f64 / 30.0);
    let even = |n: i64| Time::from_frame(n, FrameRate::FPS_30);
    let x264 = "-c:v libx264 -preset veryfast -bf 3 -g 60";
    let x265 = "-c:v libx265 -preset ultrafast -bf 3 -g 60 -x265-params log-level=none";
    let uneven = "-vf settb=1/90000,setpts=(N+60*floor(min(max(N-1\\,0)/18\\,6)))/30/TB -fps_mode passthrough -enc_time_base 1/90000 -video_track_timescale 90000";
    let cases: [(&str, String, &dyn Fn(i64) -> Time); 5] = [
        ("a.mp4", x264.into(), &even),
        ("b.ts", format!("{x264} -output_ts_offset 50"), &even),
        ("c.mp4", x265.into(), &even),
        ("d.mp4", format!("{x264} -x264-params open-gop=1"), &even),
        ("e.mp4", format!("{uneven} {x264} -x264-params b-adapt=0:b-pyramid=none:scenecut=0"), &pause),
    ];
    for (name, codec, start) in cases {
        let p = d.counter(name, "320x180", "30", 120, &codec);
        let mut dice = Dice(11);
        for round in 0..12 {
            let (s, m) = (server(if round % 2 == 0 { 1 } else { 64 }), item(p.clone(), MediaKind::Video));
            s.set_media(std::slice::from_ref(&m), false);
            for _ in 0..6 {
                let n = dice.below(119) as i64;
                let t = start(n) + Time(dice.below((start(n + 1) - start(n)).0 as u64) as i64);
                // Sometimes the jump is given up half way for another one.
                if dice.below(3) == 0 {
                    s.request(m.id, start(dice.below(119) as i64), 0.0);
                    s.request(m.id, t, if dice.below(2) == 0 { -1.0 } else { 0.0 });
                }
                let f = s.frame_blocking(m.id, t).unwrap();
                assert_eq!(number(&f) as i64, n, "{name} round {round}");
            }
        }
    }
}

/// A real film, without colour labels and with a single key frame: the same pictures whoever decodes and however they are asked.
#[test]
fn the_chip_gives_the_frames_of_the_processor() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/media/video/conejo.mp4");
    let planes = |f: &ve_core::VideoFrame| match &f.pixels {
        ve_core::frame::Pixels::Yuv { planes, bits, matrix, full_range } => {
            let rows = |p: &ve_core::frame::Plane| {
                p.data
                    .chunks(p.stride)
                    .take(p.height as usize)
                    .flat_map(|r| &r[..p.width as usize])
                    .copied()
                    .collect()
            };
            (format!("{bits} {matrix:?} {full_range}"), planes.iter().map(rows).collect::<Vec<Vec<u8>>>())
        }
        _ => panic!("not a video picture"),
    };
    let mut soft = VideoReader::open(&p, ReaderOptions::default()).unwrap();
    let mut chip = VideoReader::open(&p, ReaderOptions { hardware: true }).unwrap();
    if !chip.uses_hardware() {
        return eprintln!("skipped: no chip here");
    }
    let m = item(p.clone(), MediaKind::Video);
    let served = FrameServer::new(FrameServerOptions { hardware: true, ..Default::default() });
    served.set_media(std::slice::from_ref(&m), false);
    let mut wrong = vec![];
    for t in [3.1, 0.4, 4.8, 2.0, 2.04, 2.08, 0.0] {
        let t = Time::from_secs(t);
        let want = soft.frame_at(t).unwrap();
        for (how, got) in [("reader", chip.frame_at(t)), ("server", served.frame_blocking(m.id, t))] {
            let got = got.unwrap();
            let ((a, x), (b, y)) = (planes(&want), planes(&got));
            let differ: Vec<(u8, f64)> = x
                .iter()
                .zip(&y)
                .map(|(x, y)| {
                    let d = || x.iter().zip(y).map(|(a, b)| a.abs_diff(*b));
                    (d().max().unwrap_or(0), d().map(f64::from).sum::<f64>() / x.len().max(1) as f64)
                })
                .collect();
            // The light is exact. Macs filter the colour a little when they hand it over: FFmpeg alone gives the same
            // differences there, up to 27 on sharp edges and 0.5 on average.
            let close =
                differ[0].0 == 0 && differ[1..].iter().all(|(worst, mean)| *worst <= 40 && *mean < 1.0);
            if want.pts != got.pts || a != b || !close {
                wrong.push(format!(
                    "{how} at {}: pts {} and {}, {a} and {b}, sizes {}x{} and {}x{}, planes differ {differ:?}",
                    t.secs(),
                    want.pts.secs(),
                    got.pts.secs(),
                    want.width,
                    want.height,
                    got.width,
                    got.height
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Asked for more than can be decoded, the picture falls behind but goes on moving, instead of staying on one frame.
#[test]
fn too_slow_to_keep_up_is_late_but_not_frozen() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/videos/viaje.mp4");
    let m = item(p, MediaKind::Video);
    let server = FrameServer::new(FrameServerOptions { workers: 1, ..Default::default() });
    server.set_media(std::slice::from_ref(&m), false);
    server.frame_blocking(m.id, Time::ZERO).unwrap();
    let rate = 24.0;
    let since = Instant::now();
    let (mut shown, mut changed, mut still, mut pictures, mut behind) =
        (Time::ZERO, Instant::now(), Duration::ZERO, 0, 0.0f64);
    while since.elapsed() < Duration::from_secs(4) {
        let t = Time::from_secs(since.elapsed().as_secs_f64() * rate);
        server.request(m.id, t, rate);
        if let Some(f) = server.try_frame(m.id, t).frame()
            && f.pts != shown
        {
            (shown, changed) = (f.pts, Instant::now());
            pictures += 1;
        }
        still = still.max(changed.elapsed());
        behind = behind.max((t - shown).secs() / rate);
        std::thread::sleep(Duration::from_millis(2));
    }
    println!("{pictures} pictures, {still:?} still at most, {behind:.2} s behind at most");
    assert!(pictures >= 4 && still < Duration::from_secs(2), "{pictures} pictures, {still:?} still");
}
