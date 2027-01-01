//! Each effect measured through the whole mixer.
mod common;
use common::*;
use ve_audio::*;
use ve_core::*;

fn with(w: Wave, secs: f64, e: Effect) -> Rig {
    let mut r = Rig::new(1);
    r.clip(0, w, 0.0, secs);
    r.fx(0, e);
    r
}

#[test]
fn neutral_eq_is_transparent() {
    let mut r = with(noise(0.9, 1), 1.0, fx("eq"));
    let w = noise(0.9, 1);
    assert_eq!(r.mix(0, 48_000), (0..48_000).map(w).collect::<Vec<_>>());
}
#[test]
fn eq_matches_its_curve() {
    let e = fx("eq")
        .with("low_cut", 60.0)
        .with("low_freq", 150.0)
        .with("low_gain", 5.0)
        .with("mid1_freq", 500.0)
        .with("mid1_gain", -9.0)
        .with("mid1_q", 2.0)
        .with("mid2_freq", 3000.0)
        .with("mid2_gain", 7.0)
        .with("mid2_q", 0.7)
        .with("high_freq", 9000.0)
        .with("high_gain", -4.0)
        .with("high_cut", 16_000.0);
    let freqs = [30.0f32, 60.0, 100.0, 200.0, 500.0, 1000.0, 3000.0, 6000.0, 10_000.0, 16_000.0, 20_000.0];
    let curve = eq_response(&e, Time::ZERO, &freqs);
    for (f, want) in freqs.into_iter().zip(curve) {
        let out = with(sine(f as f64, 0.1), 2.0, e.clone()).mix(48_000, 48_000);
        let got = db(tone(&out, 0, f as f64) / 0.1);
        assert!((got - want as f64).abs() < 0.05, "{f} Hz: {got} vs {want}");
    }
    // Known points of single filters.
    let one = |e: Effect, f: f32| eq_response(&e, Time::ZERO, &[f])[0];
    assert!((one(fx("eq").with("mid1_gain", 6.0), 400.0) - 6.0).abs() < 1e-3);
    assert!((one(fx("eq").with("low_cut", 100.0), 100.0) + 3.01).abs() < 0.02);
    assert!((one(fx("eq").with("low_cut", 100.0), 50.0) + 24.1).abs() < 0.3);
    assert!(
        (one(fx("eq").with("low_gain", 8.0), 100.0) - 4.0).abs() < 0.02
            && (one(fx("eq").with("low_gain", 8.0), 20.0) - 8.0).abs() < 0.1
    );
}
#[test]
fn eq_moves_without_noise() {
    // A band sweeping over a pure tone must not add anything away from the tone.
    let mut e = fx("eq").with("mid1_q", 1.0);
    let k = |a: f32, b: f32| {
        let mut x = Animated::from(a);
        for i in 0..10 {
            x = x.with_key(Time::from_millis(i * 100), if i % 2 == 0 { a } else { b }, Interp::Smooth);
        }
        ParamValue::Float(x)
    };
    e.set("mid1_gain", k(-18.0, 18.0));
    e.set("mid1_freq", k(200.0, 4000.0));
    let out = with(sine(1000.0, 0.1), 1.0, e).mix(0, 48_000);
    for f in [3000.0, 5000.0, 9000.0, 15_000.0] {
        let v = db(tone(&out, 0, f) / 0.1);
        assert!(v < -75.0, "{f}: {v}");
    }
}
#[test]
fn compressor_follows_its_curve() {
    for (thr, ratio, knee, makeup) in
        [(-20.0, 4.0, 0.0, 0.0), (-30.0, 2.0, 12.0, 6.0), (-18.0, 20.0, 6.0, 0.0)]
    {
        let e = fx("compressor")
            .with("threshold", thr)
            .with("ratio", ratio)
            .with("knee", knee)
            .with("makeup", makeup);
        for lv in [-50.0f32, -33.0, -24.0, -18.0, -10.0, -3.0] {
            let out = with(sine(1000.0, 10f64.powf(lv as f64 / 20.0)), 2.0, e.clone()).mix(48_000, 24_000);
            let got = db(tone(&out, 0, 1000.0));
            let want = compressor_curve(&e, Time::ZERO, &[lv])[0] as f64;
            assert!((got - want).abs() < 0.3, "{thr} {ratio} {knee} at {lv}: {got} vs {want}");
        }
    }
}
/// 1 kHz square wave, whose peak level is constant, that changes level at 0.5 s and at 1 s.
fn burst(lo: f32, hi: f32) -> Wave {
    Box::new(move |n| {
        let a = if (24_000..48_000).contains(&n) { hi } else { lo };
        [if n % 48 < 24 { a } else { -a }; 2]
    })
}
#[test]
fn compressor_timing() {
    let out = with(
        burst(0.01, 0.5),
        2.0,
        fx("compressor")
            .with("threshold", -26.0206)
            .with("ratio", 20.0)
            .with("knee", 0.0)
            .with("attack", 20.0)
            .with("release", 200.0),
    )
    .mix(0, 96_000);
    let gr = |i: usize| db(out[i][0].abs() as f64 / if (24_000..48_000).contains(&i) { 0.5 } else { 0.01 });
    // 63 % of the 19 dB after one time constant.
    assert!((gr(24_000 + 960) + 19.0 * 0.632).abs() < 0.3, "{}", gr(24_960));
    assert!((gr(47_000) + 19.0).abs() < 0.1);
    // The detector adds a few milliseconds to the release.
    let t = (48_000..96_000).find(|i| gr(*i) > -19.0 * 0.368).unwrap() - 48_000;
    assert!((9_600..11_500).contains(&t), "{t}");
}
#[test]
fn side_chain_ducks_even_from_a_muted_track_and_survives_cycles() {
    let mut r = Rig::new(2);
    r.clip(0, sine(1000.0, 0.1), 0.0, 2.0);
    r.clip(1, sine(300.0, 0.5), 0.5, 0.5);
    let (a, b) = (r.track(0).id, r.track(1).id);
    let duck = |key| {
        let mut e = fx("compressor").with("threshold", -26.0206).with("ratio", 2.0).with("knee", 0.0);
        e.set("sidechain", ParamValue::Track(Some(key)));
        e
    };
    r.fx(0, duck(b));
    let level = |r: &mut Rig, s: f64| {
        let o = r.mix((s * R as f64) as i64, 9600);
        db(tone(&o, 0, 1000.0) / 0.1)
    };
    let all = r.mix(0, 96_000);
    assert!(db(tone(&all[9600..19_200], 0, 1000.0) / 0.1).abs() < 0.02);
    assert!((db(tone(&all[36_000..45_600], 0, 1000.0) / 0.1) + 10.0).abs() < 0.3);
    r.track(1).muted = true;
    assert!((level(&mut r, 0.75) + 10.0).abs() < 0.3);
    assert!(tone(&r.mix(36_000, 9600), 0, 300.0) < 1e-4);
    // Keyed by itself: an ordinary compressor.
    r.track(0).mix.effects[0].set("sidechain", ParamValue::Track(Some(a)));
    assert!(level(&mut r, 0.75).abs() < 3.1 + 0.3);
    // Each one keyed by the other, also from a clip.
    r.track(1).muted = false;
    r.track(0).mix.effects[0] = duck(b);
    r.fx(1, duck(a));
    r.track(1).clips[0].effects.push(duck(a));
    let o = r.mix(0, 96_000);
    assert!(
        o.iter().flatten().all(|v| v.is_finite())
            && (db(tone(&o[36_000..45_600], 0, 1000.0) / 0.1) + 10.0).abs() < 2.0
    );
}
#[test]
fn side_chain_is_aligned_with_the_key() {
    // The key has look-ahead of its own; the gate of the ducking must still open on its first sample.
    let mut r = Rig::new(2);
    r.clip(0, Box::new(|_| [0.1; 2]), 0.0, 1.0);
    r.clip(1, Box::new(|n| if n >= 20_000 { [0.5; 2] } else { [0.0; 2] }), 0.0, 1.0);
    r.fx(1, fx("pitch"));
    r.track(1).muted = true;
    let b = r.track(1).id;
    let mut e = fx("compressor").with("threshold", -40.0).with("attack", 0.1);
    e.set("sidechain", ParamValue::Track(Some(b)));
    r.fx(0, e);
    let o = r.mix(0, 24_000);
    assert!(o[19_999][0] == 0.1 && o[20_001][0] < 0.098, "{:?}", &o[19_998..20_003]);
}
#[test]
fn gate_holds_and_closes() {
    let w: Wave = Box::new(|n| {
        let a = if (9_600..19_200).contains(&n) { 0.5 } else { 0.001 };
        [if n % 48 < 24 { a } else { -a }; 2]
    });
    let o = with(
        w,
        1.0,
        fx("gate")
            .with("threshold", -30.0)
            .with("hold", 100.0)
            .with("release", 20.0)
            .with("range", -40.0)
            .with("attack", 1.0),
    )
    .mix(0, 48_000);
    let g = |i: usize| db(o[i][0].abs() as f64 / if (9_600..19_200).contains(&i) { 0.5 } else { 0.001 });
    assert!((g(9_000) + 40.0).abs() < 0.1 && g(9_600 + 240).abs() < 0.1 && g(15_000) == 0.0);
    // Falling under the threshold takes the detector 25 dB at 8 ms per 8.7 dB, then the hold.
    let open = (19_200..48_000).find(|i| g(*i) < -1.0).unwrap() - 19_200;
    assert!((4_800..6_500).contains(&open), "{open}");
    assert!((g(40_000) + 40.0).abs() < 0.1);
}
#[test]
fn limiter_never_passes_its_ceiling() {
    for (ceiling, gain, release) in [(-1.0f32, 12.0, 80.0), (-6.0, 24.0, 5.0), (0.0, 0.0, 1000.0)] {
        let mut r = with(
            spiky(),
            2.0,
            fx("limiter").with("ceiling", ceiling).with("gain", gain).with("release", release),
        );
        let o = r.mix(0, 96_000);
        let top = 10f32.powf(ceiling / 20.0);
        assert!(peak(&o) <= top * 1.000_001 && peak(&o) > top * 0.9, "{} {top}", peak(&o));
    }
    // Peaks between samples: a tone at a quarter of the rate whose samples miss its crest by 3 dB.
    let w: Wave = Box::new(|n| {
        [(std::f64::consts::FRAC_PI_2 * n as f64 + std::f64::consts::FRAC_PI_4).sin() as f32; 2]
    });
    let mut r = with(w, 1.0, fx("limiter").with("ceiling", -3.0));
    let l =
        analyze(&r.p, r.p.active, (Time::from_secs(0.2), Time::from_secs(0.9)), &mut r.src, &mut |_| true)
            .unwrap();
    assert!((l.true_peak_db + 3.0).abs() < 0.2, "{l:?}");
    // Under the ceiling, peaks between samples included, nothing changes.
    let w = noise(0.3, 3);
    assert_eq!(
        with(noise(0.3, 3), 1.0, fx("limiter")).mix(0, 40_000),
        (0..40_000).map(w).collect::<Vec<_>>()
    );
}
fn spiky() -> Wave {
    Box::new(|n| {
        let w = noise(1.0, 5)(n);
        let k = if n % 3001 < 2 {
            8.0
        } else if n % 20_000 > 12_000 {
            1.5
        } else {
            0.1
        };
        [w[0] * k, w[1] * k]
    })
}

#[test]
fn reverb_decays_as_promised_and_is_dense() {
    for (size, rt) in [(0.2, 0.62), (0.6, 1.98), (1.0, 6.3)] {
        let mut r = with(
            impulse(100),
            9.0,
            fx("reverb").with("mix", 1.0).with("size", size).with("damping", 0.0).with("predelay", 0.0),
        );
        let o = r.mix(0, (R as f64 * (rt + 0.5)) as usize);
        // Slope between two windows.
        let e = |t: f64| {
            let a = (t * R as f64) as usize;
            db((rms(&o[a..a + 4800], 0).powi(2) + rms(&o[a..a + 4800], 1).powi(2)).sqrt())
        };
        let (a, b) = (0.15, 0.15 + rt * 0.5);
        let got = 60.0 * (b - a) / (e(a) - e(b));
        assert!((got / rt - 1.0).abs() < 0.15, "size {size}: {got} s, {rt} expected");
        // Density: in a diffuse tail samples follow a normal distribution, whose kurtosis is 3. Isolated echoes give far more.
        let x: Vec<f64> = o[9_600..14_400]
            .iter()
            .enumerate()
            .map(|(i, f)| f[0] as f64 * 10f64.powf(3.0 * i as f64 / (rt * R as f64)))
            .collect();
        let (m2, m4) = (
            x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64,
            x.iter().map(|v| v.powi(4)).sum::<f64>() / x.len() as f64,
        );
        assert!(m4 / (m2 * m2) < 3.9, "size {size}: kurtosis {}", m4 / (m2 * m2));
        // Not metallic: no frequency of the tail sticks out. 1000 bins from a stretch of it.
        let part = &o[9_600..(9_600 + 24_000).min(o.len())];
        let bins: Vec<f64> = (0..300).map(|i| tone(part, 0, 300.0 + i as f64 * 7.3).powi(2)).collect();
        let mean = bins.iter().sum::<f64>() / 300.0;
        let top = bins.iter().fold(0.0f64, |a, b| a.max(*b)) / mean;
        assert!(top < 12.0, "size {size}: a mode {top} times over the mean");
    }
}
#[test]
fn reverb_level_width_and_stability() {
    let mut last = None;
    for size in [0.0, 0.6, 1.0] {
        let mut r =
            with(noise(0.5, 8), 31.0, fx("reverb").with("mix", 1.0).with("size", size).with("damping", 0.3));
        let n = if size == 1.0 { 30 } else { 8 };
        let o = r.mix(0, R as usize * n);
        let level =
            db(rms(&o[R as usize * 6..], 0) / rms(&(0..48_000).map(noise(0.5, 8)).collect::<Vec<_>>(), 0));
        println!("size {size}: wet level {level:.1} dB");
        assert!(level.abs() < 2.5, "{level}");
        if size == 1.0 {
            last = Some(o);
        }
    }
    let o = last.unwrap();
    let (a, b) = (rms(&o[10 * R as usize..15 * R as usize], 0), rms(&o[25 * R as usize..], 0));
    assert!(db(a / b).abs() < 1.0, "the level drifts");
    let corr = |o: &[[f32; 2]]| {
        let s = o.iter().map(|f| (f[0] * f[1]) as f64).sum::<f64>() / o.len() as f64;
        s / (rms(o, 0) * rms(o, 1))
    };
    assert!(corr(&o[96_000..]).abs() < 0.15, "{}", corr(&o[96_000..]));
    let mono = with(noise(0.5, 8), 3.0, fx("reverb").with("mix", 1.0).with("width", 0.0)).mix(48_000, 48_000);
    assert!(mono.iter().all(|f| f[0] == f[1]));
}
#[test]
fn delay_taps_land_on_time() {
    let run = |ping: bool| {
        let mut e = fx("delay").with("time", 250.0).with("feedback", 0.5).with("tone", 1.0).with("mix", 0.5);
        e.set("ping_pong", ParamValue::Bool(ping));
        with(impulse(1000), 2.0, e).mix(0, 60_000)
    };
    let h = 0.5f32.sqrt();
    let o = run(false);
    for (i, f) in o.iter().enumerate() {
        let want = match i {
            1000 => h,
            13_000 => h,
            25_000 => h * 0.5,
            37_000 => h * 0.25,
            49_000 => h * 0.125,
            _ => 0.0,
        };
        assert!((f[0] - want).abs() < 1e-6 && f[0] == f[1], "{i} {f:?}");
    }
    let o = run(true);
    assert!((o[13_000][0] - h).abs() < 1e-6 && o[13_000][1] == 0.0);
    assert!((o[25_000][1] - h * 0.5).abs() < 1e-6 && o[25_000][0] == 0.0);
    assert!((o[37_000][0] - h * 0.25).abs() < 1e-6 && o[37_000][1] == 0.0);
}
#[test]
fn pitch_shifts_and_stays_aligned() {
    for semi in [-12.0f32, -5.0, 3.0, 7.0, 12.0] {
        let o = with(sine(440.0, 0.3), 2.0, fx("pitch").with("semitones", semi)).mix(24_000, 48_000);
        let want = 440.0 * 2f64.powf(semi as f64 / 12.0);
        let got = pitch(&o, want * 0.94, want * 1.06);
        assert!((got / want - 1.0).abs() < 0.005, "{semi}: {got} {want}");
        assert!(db(tone(&o, 0, got) / 0.3).abs() < 1.5, "{semi}: {}", db(tone(&o, 0, got) / 0.3));
    }
    // Where a short burst lands after the compensation.
    let w: Wave = Box::new(|n| {
        let d = (n - 48_000) as f64 / 400.0;
        [((-d * d).exp() * (n as f64 * 0.2).sin()) as f32; 2]
    });
    let o = with(w, 2.0, fx("pitch").with("semitones", 4.0)).mix(0, 96_000);
    let (a, b) = o.iter().enumerate().fold((0.0, 0.0), |(a, b), (i, f)| {
        let e = (f[0] * f[0]) as f64;
        (a + e * i as f64, b + e)
    });
    assert!((a / b - 48_000.0).abs() < 240.0, "{}", a / b - 48_000.0);
}
#[test]
fn switching_effects_does_not_click() {
    let mut r = with(sine(200.0, 0.3), 5.0, fx("eq").with("low_gain", 12.0).with("low_freq", 400.0));
    r.fx(0, fx("pitch").with("semitones", 0.0));
    r.fx(0, fx("limiter").with("gain", 6.0).with("ceiling", 0.0));
    let mut m = ve_audio::Mixer::new(R);
    let mut out = vec![];
    for k in 0..40 {
        for (i, e) in r.track(0).mix.effects.iter_mut().enumerate() {
            e.enabled = (k >> i) & 1 == 0;
        }
        out.extend(r.mix_with(&mut m, k * 4800, 4800, 480));
    }
    // 200 Hz at twice the level and a shelf of almost +12 dB: the steepest legitimate step is about 0.05.
    let step = out.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max);
    assert!(step < 0.07, "{step}");
}
#[test]
fn absurd_parameters_never_break_the_sound() {
    let mut seed = 12345u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 20) as f32 / (1u64 << 44) as f32
    };
    for round in 0..40 {
        let mut r = Rig::new(2);
        r.clip(0, noise(2.0, round), 0.0, 1.0);
        r.clip(1, sine(60.0 + 300.0 * rnd() as f64, 1.0), 0.1, 0.5);
        let key = r.track(1).id;
        for _ in 0..3 {
            let kinds: Vec<_> = effects::audio_effects().collect();
            let d = kinds[(rnd() * kinds.len() as f32) as usize % kinds.len()];
            let mut e = fx(d.id);
            for p in &d.params {
                match &p.kind {
                    effects::ParamKind::Float { min, max, .. } => {
                        let mut v = || match (rnd() * 12.0) as u32 {
                            0 => *min,
                            1 => *max,
                            2 => f32::NAN,
                            3 => f32::INFINITY,
                            4 => -1e30,
                            _ => min + (max - min) * rnd(),
                        };
                        let mut a = Animated::from(v());
                        if v() > (min + max) * 0.5 {
                            for t in 0..6 {
                                a = a.with_key(
                                    Time::from_millis(t * 70),
                                    v(),
                                    if t % 2 == 0 { Interp::Hold } else { Interp::Smooth },
                                );
                            }
                        }
                        e.set(p.id, ParamValue::Float(a));
                    }
                    effects::ParamKind::Bool { .. } => e.set(p.id, ParamValue::Bool(rnd() > 0.5)),
                    effects::ParamKind::Track => e.set(p.id, ParamValue::Track(Some(key))),
                    _ => {}
                }
            }
            let to_clip = rnd() > 0.7;
            if to_clip {
                r.track(0).clips[0].effects.push(e)
            } else {
                r.track((rnd() > 0.5) as usize).mix.effects.push(e)
            }
        }
        r.track(0).mix.pan = f32::NAN.into();
        let o = r.mix(0, 30_000);
        // Four boosts of 24 dB on a level of 2 stay far under this.
        assert!(
            o.iter().flatten().all(|v| v.is_finite() && v.abs() < 1e7),
            "round {round}: {:?}",
            r.p.sequences[0].audio
        );
    }
}
#[test]
fn a_live_parameter_keeps_the_tail() {
    let mut r = with(impulse(100), 5.0, fx("reverb").with("mix", 1.0));
    let mut m = ve_audio::Mixer::new(R);
    r.mix_with(&mut m, 0, 24_000, 512);
    r.track(0).mix.effects[0].set("damping", ParamValue::Float(0.8.into()));
    r.track(0).mix.effects[0].set("width", ParamValue::Float(0.5.into()));
    assert!(rms(&r.mix_with(&mut m, 24_000, 4800, 512), 0) > 1e-4);
}
