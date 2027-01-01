//! Reading sound: exact positions, whatever the format and the order.
mod common;
use common::*;
use std::path::{Path, PathBuf};
use ve_core::{AudioSource, MediaInfo, MediaItem, MediaKind, Time};
use ve_media::*;

const RATE: u32 = 44_100;

/// Six seconds of music-like sound, different in each ear, as 16 bit samples.
fn song() -> Vec<f32> {
    let mut dice = Dice(5);
    let (mut a, mut b) = (0.0f64, 0.0f64);
    (0..RATE as usize * 6)
        .flat_map(|i| {
            let t = i as f64 / RATE as f64;
            let noise = dice.below(2000) as f64 / 1000.0 - 1.0;
            a += (noise - a) * 0.1;
            b += (noise - b) * 0.02;
            let beat = (-(t % 0.37) * 12.0).exp();
            let l = 0.3 * (t * 440.0 * std::f64::consts::TAU + 3.0 * (t * 2.0).sin()).sin() * beat + 0.3 * a;
            let r = 0.3 * (t * 277.0 * std::f64::consts::TAU).sin() + 0.5 * b;
            [l, r].map(|v| ((v * 32767.0).round() / 32768.0) as f32)
        })
        .collect()
}
fn write_wav(p: &Path, samples: &[f32], rate: u32) {
    let mut e = Encoder::create(
        p,
        EncoderSettings { video: None, audio: Some(AudioSettings::new(AudioCodec::Pcm16, rate)) },
    )
    .unwrap();
    e.push_audio(samples).unwrap();
    e.finish().unwrap();
}
fn read(r: &mut AudioReader, start: i64, rate: u32, frames: usize) -> Vec<f32> {
    let mut v = vec![9.0; frames * 2];
    r.read(start, rate, &mut v).unwrap();
    v
}
/// Delay of `b` against `a` in samples, and how alike they are once aligned (1 = equal).
fn delay(a: &[f32], b: &[f32], from: i64) -> (i64, f64) {
    let n = 10_000;
    let at = |v: &[f32], i: i64| v[i as usize * 2] as f64;
    (-2500..=2500i64)
        .map(|lag| {
            let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
            for i in from..from + n {
                let (x, y) = (at(a, i), at(b, i + lag));
                ab += x * y;
                aa += x * x;
                bb += y * y;
            }
            (lag, ab / (aa * bb).sqrt().max(1e-9))
        })
        .max_by(|x, y| x.1.total_cmp(&y.1))
        .unwrap()
}

#[test]
fn random_reading_equals_sequential_reading_in_every_format() {
    let Some(d) = Files::new() else { return };
    let (song, wav) = (song(), d.path("song.wav"));
    write_wav(&wav, &song, RATE);
    let n = song.len() / 2;
    // (file, options, likeness, allowed delay, lossless)
    for (name, codec, alike, slack, exact) in [
        ("s.wav", "-c:a pcm_s16le", 0.99999, 0, true),
        ("s.flac", "-c:a flac", 0.99999, 0, true),
        ("s.m4a", "-c:a aac -b:a 160k", 0.95, 0, false),
        ("s.mp3", "-c:a libmp3lame -b:a 160k", 0.95, 0, false),
        ("vbr.mp3", "-c:a libmp3lame -q:a 3", 0.95, 0, false),
        ("s.webm", "-c:a libopus -b:a 160k", 0.95, 45, false),
        ("s.ogg", "-c:a libvorbis -q:a 6", 0.95, 0, false),
        ("s.opus", "-c:a libopus -b:a 160k", 0.95, 1, false),
        // Containers with coarse clocks: milliseconds and 1/90000. (So is WebM.)
        // Matroska does not note the silence added by the AAC encoder, only its effect on the clock.
        ("aac.mkv", "-c:a aac -b:a 160k", 0.95, 1100, false),
        ("vorbis.mkv", "-c:a libvorbis -q:a 6", 0.95, 45, false),
        ("pcm.mkv", "-c:a pcm_s16le", 0.99999, 0, true),
        ("s.ts", "-c:a aac -b:a 160k", 0.95, 1100, false),
        // Bare AAC does not say how much silence the encoder added.
        ("s.aac", "-c:a aac -b:a 160k", 0.95, 1100, false),
        ("s.ac3", "-c:a ac3 -b:a 256k", 0.95, 300, false),
    ] {
        if codec.contains("libvorbis") && !d.can_encode("libvorbis") {
            continue;
        }
        let p = d.make(name, &format!("-i {} {codec}", wav.display()));
        let (kind, info) = probe(&p).unwrap();
        assert_eq!(
            (kind, info.has_audio, info.has_video, info.channels),
            (MediaKind::Audio, true, false, 2),
            "{name}"
        );
        assert!(
            (info.duration - Time::from_secs(6.0)).abs() < Time::from_millis(75),
            "{name}: {}",
            info.duration.secs()
        );
        let mut r = AudioReader::open(&p).unwrap();
        let all: Vec<f32> =
            (0..n as i64).step_by(1000).flat_map(|s| read(&mut r, s, RATE, 1000)).take(n * 2).collect();
        // In the middle, over the joint of two chunks, and at the end.
        for from in [60_000, 192_000, 250_000] {
            let (lag, like) = delay(&song, &all, from);
            assert!(lag.abs() <= slack && like > alike, "{name}: at {from} delay {lag}, likeness {like}");
        }
        if exact {
            assert!(all.iter().zip(&song).all(|(a, b)| (a - b).abs() < 2e-5), "{name}");
        }
        // Blocks of changing length with a clock of milliseconds: after a jump the place is only known to that precision.
        if name == "vorbis.mkv" {
            continue;
        }
        // Any order, with new readers too, gives the same bits.
        let mut dice = Dice(11);
        for k in 0..60 {
            if k % 20 == 0 {
                r = AudioReader::open(&p).unwrap();
            }
            let (s, len) = (dice.below(n as u64 - 5000) as usize, 1 + dice.below(4999) as usize);
            assert!(read(&mut r, s as i64, RATE, len) == all[s * 2..(s + len) * 2], "{name}: {s} + {len}");
        }
        // Outside there is silence.
        assert!(read(&mut r, -3000, RATE, 2000).iter().all(|v| *v == 0.0), "{name}: before");
        assert!(read(&mut r, n as i64 + 9000, RATE, 500).iter().all(|v| *v == 0.0), "{name}: after");
        assert!(read(&mut r, -100, RATE, 300)[200..] == all[..400]);
    }
}

#[test]
fn other_rates_do_not_depend_on_the_order_either() {
    let Some(d) = Files::new() else { return };
    let p = d.path("tone.wav");
    let tone =
        |n: i64, rate: u32| (n as f64 / rate as f64 * 1000.0 * std::f64::consts::TAU).sin() as f32 * 0.5;
    write_wav(
        &p,
        &(0..RATE as i64 * 4).flat_map(|n| [tone(n, RATE), -tone(n, RATE)]).collect::<Vec<_>>(),
        RATE,
    );
    let mut r = AudioReader::open(&p).unwrap();
    assert_eq!(r.sample_rate(), RATE);
    for rate in [48_000, 96_000, 22_050] {
        let all = read(&mut r, 0, rate, rate as usize * 4);
        for n in 200..all.len() as i64 / 2 - 200 {
            assert!(
                (all[n as usize * 2] - tone(n, rate)).abs() < 1e-3
                    && (all[n as usize * 2 + 1] + tone(n, rate)).abs() < 1e-3,
                "{rate} Hz, {n}"
            );
        }
        let mut dice = Dice(2);
        for _ in 0..40 {
            let s = dice.below(rate as u64 * 3) as usize;
            assert!(read(&mut r, s as i64, rate, 777) == all[s * 2..(s + 777) * 2]);
        }
    }
}

#[test]
fn channels_are_folded_to_stereo() {
    let Some(d) = Files::new() else { return };
    let mono = d.make("m.wav", "-f lavfi -i aevalsrc=0.5:s=48000:d=1 -c:a pcm_f32le");
    assert!(
        read(&mut AudioReader::open(&mono).unwrap(), 1000, 48_000, 10).iter().all(|v| (v - 0.5).abs() < 1e-6)
    );
    assert_eq!(probe(&mono).unwrap().1.channels, 1);
    // Order of 5.1: left, right, centre, bass, back left, back right.
    let s =
        d.make("s.wav", "-f lavfi -i aevalsrc=0.1|0.2|0.3|0.9|0.05|0.07:c=5.1:s=48000:d=1 -c:a pcm_f32le");
    let v = read(&mut AudioReader::open(&s).unwrap(), 1000, 48_000, 1);
    let h = std::f32::consts::FRAC_1_SQRT_2;
    assert!((v[0] - (0.1 + h * 0.35)).abs() < 1e-5 && (v[1] - (0.2 + h * 0.37)).abs() < 1e-5, "{v:?}");
}

/// Instant of the loudest sample, and of the first white frame.
fn click_and_flash(p: &Path) -> (Time, Time) {
    let mut a = AudioReader::open(p).unwrap();
    let rate = a.sample_rate();
    let v = read(&mut a, 0, rate, rate as usize * 3);
    let click = (0..v.len() / 2).max_by(|a, b| v[a * 2].abs().total_cmp(&v[b * 2].abs())).unwrap();
    assert!(v[click * 2].abs() > 0.2);
    let mut r = VideoReader::open(p, ReaderOptions::default()).unwrap();
    let mut t = Time::ZERO;
    loop {
        let f = r.frame_at(t).unwrap();
        if level(&f, 10, 10) > 128.0 {
            return (Time::from_samples(click as i64, rate), f.pts);
        }
        t += Time::from_millis(5);
        assert!(t < Time::from_secs(3.0));
    }
}

#[test]
fn sound_stays_with_the_picture_when_they_do_not_start_together() {
    let Some(d) = Files::new() else { return };
    // Flash from 1.2 s on, click at 1.2 s.
    let v = d.make("v.mp4", "-f lavfi -i color=black:s=320x180:r=25:d=2,format=yuv420p,geq=lum='if(gte(N,30),235,16)':cb=128:cr=128 -c:v libx264 -bf 2");
    let a = d.make("a.m4a", "-f lavfi -i aevalsrc='if(eq(n,57600),1,0)':s=48000:d=2 -c:a aac -b:a 256k");
    for (name, late) in [
        ("a.mp4", "-i {v} -i {a}"),
        ("b.mkv", "-i {v} -i {a}"),
        ("c.mp4", "-i {v} -itsoffset 0.5 -i {a}"),
        ("d.mkv", "-i {v} -itsoffset 0.5 -i {a}"),
        ("e.mkv", "-itsoffset 0.3 -i {v} -i {a}"),
        ("f.ts", "-i {v} -i {a}"),
        ("g.mp4", "-itsoffset 0.3 -i {v} -i {a}"),
    ] {
        let p = d.make(
            name,
            &format!(
                "{} -map 0:v -map 1:a -c copy",
                late.replace("{v}", v.to_str().unwrap()).replace("{a}", a.to_str().unwrap())
            ),
        );
        let (click, flash) = click_and_flash(&p);
        let want = if late.contains("0.5") {
            0.5
        } else if late.contains("0.3") {
            -0.3
        } else {
            0.0
        };
        // Transport streams have no way to say that the encoder added silence at the start.
        let slack = if name == "f.ts" { Time::from_millis(23) } else { Time::from_millis(1) };
        assert_eq!(flash, Time::from_secs(1.2), "{name}");
        assert!((click - flash - Time::from_secs(want)).abs() <= slack, "{name}: {}", (click - flash).secs());
    }
}

fn item(path: PathBuf, kind: MediaKind, has_audio: bool) -> MediaItem {
    MediaItem {
        id: ve_core::MediaId::new(),
        name: String::new(),
        path,
        kind,
        info: MediaInfo { has_audio, ..Default::default() },
        proxy: None,
    }
}

#[test]
fn the_server_reports_each_problem_once() {
    let Some(d) = Files::new() else { return };
    let good = d.make("g.wav", "-f lavfi -i aevalsrc=0.5:s=48000:d=1 -c:a pcm_f32le");
    std::fs::write(d.path("bad.wav"), b"nothing useful here").unwrap();
    let items = [
        item(good, MediaKind::Audio, true),
        item(d.path("bad.wav"), MediaKind::Audio, true),
        item(d.path("x.png"), MediaKind::Image, false),
    ];
    let s = AudioServer::new();
    // Another handle, as the mixing thread would have.
    let mut mixer = s.clone();
    s.set_media(&items);
    let mut out = [1.0; 64];
    assert!(mixer.read(items[0].id, 500, 48_000, &mut out) && out.iter().all(|v| (v - 0.5).abs() < 1e-6));
    for _ in 0..3 {
        assert!(!mixer.read(items[1].id, 0, 48_000, &mut out) && out == [0.0; 64]);
    }
    assert!(!mixer.read(items[2].id, 0, 48_000, &mut out));
    let e = s.take_errors();
    assert!(e.len() == 1 && e[0].0 == items[1].id && e[0].1.contains("bad.wav"), "{e:?}");
    assert!(s.take_errors().is_empty());
}

#[test]
fn waveforms_have_200_peaks_per_second_and_are_remembered() {
    let Some(d) = Files::new() else { return };
    // Silence, then a loud second, then half of it.
    let p = d.make(
        "w.wav",
        "-f lavfi -i aevalsrc='if(lt(t,1),0,if(lt(t,2),0.8,0.4))*sin(2*PI*997*t)|0':s=44100:d=3",
    );
    let c = MediaCache::at(d.path("cache"));
    let w = c.waveform(&p).unwrap();
    assert_eq!((w.rate, w.peaks.len()), (200, 600));
    let near = |a: (f32, f32), v: f32| (a.0 + v).abs() < 0.02 && (a.1 - v).abs() < 0.02;
    assert!(
        w.peaks[..199].iter().all(|p| near(*p, 0.0))
            && w.peaks[201..399].iter().all(|p| near(*p, 0.8))
            && w.peaks[401..].iter().all(|p| near(*p, 0.4))
    );
    assert!(near(w.range(Time::from_secs(0.5), Time::from_secs(2.9)), 0.8));
    let saved = std::fs::read_dir(d.path("cache")).unwrap().next().unwrap().unwrap().path();
    std::fs::write(&saved, [0xff, 0x7f, 0xff, 0x7f]).unwrap();
    assert_eq!(c.waveform(&p).unwrap().peaks, [(1.0, 1.0)]);
    assert!(c.waveform(&d.path("none.wav")).is_err());
}

/// Not a check, a measure: `cargo test -p ve-media --test audio speed -- --ignored --nocapture`.
#[test]
#[ignore = "measure"]
fn speed() {
    let Some(d) = Files::new() else { return };
    let p = d.make("long.m4a", "-f lavfi -i anoisesrc=d=900:r=44100 -ac 2 -c:a aac -b:a 192k");
    let t = std::time::Instant::now();
    MediaCache::at(d.path("cache")).waveform(&p).unwrap();
    eprintln!("waveform of 15 minutes of AAC: {:?}", t.elapsed());
    let mut r = AudioReader::open(&p).unwrap();
    let t = std::time::Instant::now();
    let mut out = [0.0; 2048];
    for i in 0..48_000 * 60 / 1024 {
        r.read(i * 1024, 48_000, &mut out).unwrap();
    }
    eprintln!("a minute of sound at another rate: {:?}", t.elapsed());
}
