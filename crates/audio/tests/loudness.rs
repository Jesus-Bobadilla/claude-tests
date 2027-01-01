//! Loudness, and the two checks that are run by hand (`--ignored`).
mod common;
use common::*;
use ve_audio::*;
use ve_core::*;

fn measure(r: &mut Rig, a: f64, b: f64) -> Loudness {
    analyze(&r.p, r.p.active, (Time::from_secs(a), Time::from_secs(b)), &mut r.src, &mut |_| true).unwrap()
}

#[test]
fn reference_tones() {
    // EBU Tech 3341, case 1: 1 kHz in both channels at -23 dBFS is -23 LUFS.
    let mut r = Rig::new(1);
    r.clip(0, sine(1000.0, 10f64.powf(-23.0 / 20.0)), 0.0, 20.0);
    let l = measure(&mut r, 0.0, 20.0);
    assert!(
        (l.integrated_lufs + 23.0).abs() < 0.1 && (l.true_peak_db + 23.0).abs() < 0.1 && l.range_lu < 0.1,
        "{l:?}"
    );
    let g = gain_to_target(&l, -14.0);
    r.p.sequences[0].master.volume_db = g.into();
    assert!((measure(&mut r, 0.0, 20.0).integrated_lufs + 14.0).abs() < 0.05);
    // Case of a range: 20 dB apart.
    let mut r = Rig::new(1);
    r.clip(0, sine(1000.0, 0.1), 0.0, 20.0);
    r.clip(0, sine(1000.0, 0.01), 20.0, 20.0);
    assert!((measure(&mut r, 0.0, 40.0).range_lu - 20.0).abs() < 1.0);
    let silence = measure(&mut Rig::new(1), 0.0, 2.0);
    assert!(silence.integrated_lufs == f64::NEG_INFINITY && gain_to_target(&silence, -14.0) == 0.0);
    // Stops when asked.
    let mut calls = 0;
    assert!(
        analyze(&r.p, r.p.active, (Time::ZERO, Time::from_secs(40.0)), &mut r.src, &mut |_| {
            calls += 1;
            calls < 3
        })
        .is_err()
            && calls == 3
    );
}

/// Bass, chords, a tune and something like drums, with effects everywhere.
fn song() -> Rig {
    let mut r = Rig::new(4);
    let b = r.bus();
    let note = |f: f64, t: f64, d: f64| {
        if t < 0.0 {
            0.0
        } else {
            (-t / d).exp()
                * (1.0 - (-t * 400.0).exp())
                * (1..6)
                    .map(|h| (std::f64::consts::TAU * f * h as f64 * t).sin() / (h * h) as f64)
                    .sum::<f64>()
        }
    };
    let at = |n: i64| n as f64 / R as f64;
    r.clip(
        0,
        Box::new(move |n| {
            let t = at(n);
            let i = (t * 2.0) as i64;
            [(0.35 * note([55.0, 55.0, 82.4, 65.4][(i / 4 % 4) as usize], t - i as f64 / 2.0, 0.3)) as f32; 2]
        }),
        0.0,
        16.0,
    );
    r.clip(
        1,
        Box::new(move |n| {
            let t = at(n);
            let i = (t / 2.0) as i64;
            let c =
                [[220.0, 261.6, 329.6], [220.0, 277.2, 329.6], [246.9, 329.6, 392.0], [261.6, 329.6, 392.0]]
                    [(i % 4) as usize];
            let s =
                |k: f64| c.iter().map(|f| note(f * k, t - 2.0 * i as f64, 1.2)).sum::<f64>() as f32 * 0.12;
            [s(1.0), s(1.003)]
        }),
        0.0,
        16.0,
    );
    r.clip(
        2,
        Box::new(move |n| {
            let t = at(n);
            let i = (t * 4.0) as i64;
            [(0.2 * note(
                [440.0, 523.3, 659.3, 587.3, 523.3, 493.9, 440.0, 392.0][(i * 5 % 8) as usize],
                t - i as f64 / 4.0,
                0.2,
            )) as f32; 2]
        }),
        2.0,
        12.0,
    );
    let hiss = noise(1.0, 4);
    r.clip(
        3,
        Box::new(move |n| {
            let t = at(n);
            let k = t * 2.0 % 1.0 / 2.0;
            let h = t * 4.0 % 1.0 / 4.0;
            let kick = 0.8
                * (-k * 14.0).exp()
                * (std::f64::consts::TAU * (50.0 * k + 3.0 * (1.0 - (-k * 40.0).exp()))).sin();
            let w = hiss(n);
            let e = 0.12 * (-h * 60.0).exp();
            [(kick + w[0] as f64 * e) as f32, (kick + w[1] as f64 * e) as f32]
        }),
        0.0,
        16.0,
    );
    let drums = r.track(3).id;
    let mut duck = fx("compressor").with("threshold", -30.0);
    duck.set("sidechain", ParamValue::Track(Some(drums)));
    r.fx(0, duck);
    r.fx(1, fx("eq").with("low_cut", 150.0).with("high_gain", 3.0));
    r.fx(2, fx("delay").with("time", 375.0));
    r.track(2).mix.pan = 0.4.into();
    for i in [1, 2] {
        r.track(i).mix.sends.push(ve_core::Send { bus: b, level_db: (-8.0).into() });
    }
    r.p.sequences[0].buses[0].mix.effects.push(fx("reverb").with("mix", 1.0));
    r.p.sequences[0].master.effects.push(fx("limiter").with("gain", 6.0));
    r
}
/// Writes the song to the file named in `VE_AUDIO_WAV`, to compare these numbers with those of other programs.
#[test]
#[ignore = "writes a file to be measured with ffmpeg"]
fn render_song() {
    let mut r = song();
    let o = r.mix(0, 17 * R as usize);
    let l = measure(&mut r, 0.0, 17.0);
    println!(
        "{l:?} peak {:.2} dB, rms {:.2} dB",
        db(peak(&o) as f64),
        10.0 * ((rms(&o, 0).powi(2) + rms(&o, 1).powi(2)) / 2.0).log10()
    );
    if let Ok(p) = std::env::var("VE_AUDIO_WAV") {
        write_wav(std::path::Path::new(&p), &o, R);
    }
}

/// 8 tracks with equaliser and compressor, sends to one reverb, for 20 s.
#[test]
#[ignore = "measures speed"]
fn cost() {
    let time = |name: &str, r: &mut Rig, secs: usize| {
        let mut m = Mixer::new(R);
        let t = std::time::Instant::now();
        r.mix_with(&mut m, 0, 512, 512);
        let first = t.elapsed().as_secs_f64();
        let o = r.mix_with(&mut m, 512, secs * R as usize, 512);
        let t = t.elapsed().as_secs_f64();
        println!(
            "{name}: {:.0} times real time ({:.2} % of a core), start {:.1} ms, peak {:.2}",
            secs as f64 / t,
            100.0 * t / secs as f64,
            first * 1000.0,
            peak(&o)
        );
    };
    // The source is part of the cost: a table is as cheap as decoded sound in memory.
    let table: std::sync::Arc<Vec<[f32; 2]>> = std::sync::Arc::new((0..48_000).map(noise(0.1, 1)).collect());
    let cheap = || -> Wave {
        let t = table.clone();
        Box::new(move |n| t[n.rem_euclid(48_000) as usize])
    };
    let build = |fx_on: bool| {
        let mut r = Rig::new(8);
        let b = r.bus();
        for i in 0..8 {
            r.clip(i, cheap(), 0.0, 60.0);
            if !fx_on {
                continue;
            }
            r.fx(
                i,
                fx("eq")
                    .with("low_cut", 80.0)
                    .with("low_gain", 3.0)
                    .with("mid1_gain", -4.0)
                    .with("mid2_gain", 2.0)
                    .with("high_gain", 3.0)
                    .with("high_cut", 18_000.0),
            );
            r.fx(i, fx("compressor").with("threshold", -30.0));
            r.track(i).mix.sends.push(ve_core::Send { bus: b, level_db: (-10.0).into() });
        }
        if fx_on {
            r.p.sequences[0].buses[0].mix.effects.push(fx("reverb").with("mix", 1.0));
        }
        r
    };
    time("8 plain tracks", &mut build(false), 20);
    time("8 tracks, eq + compressor each, one reverb", &mut build(true), 20);
    let one = |f: &dyn Fn(&mut Rig)| {
        let mut r = Rig::new(1);
        r.clip(0, cheap(), 0.0, 60.0);
        f(&mut r);
        r
    };
    for e in ["eq", "compressor", "gate", "limiter", "reverb", "delay", "pitch"] {
        time(
            e,
            &mut one(&|r| {
                let mut x = fx(e);
                if e == "pitch" {
                    x = x.with("semitones", 3.0);
                }
                r.fx(0, x);
            }),
            20,
        );
    }
    time(
        "varispeed 1.5",
        &mut one(&|r| {
            let c = &mut r.track(0).clips[0];
            (c.speed, c.keep_pitch) = (1.5.into(), false);
        }),
        20,
    );
    time("stretch 1.5", &mut one(&|r| r.track(0).clips[0].speed = 1.5.into()), 20);
    // A reverb whose tail has died must not become slow.
    let mut r = Rig::new(1);
    r.clip(0, impulse(0), 0.0, 1.0);
    r.fx(0, fx("reverb"));
    time("silence after a reverb", &mut r, 60);
}
