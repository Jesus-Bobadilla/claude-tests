//! Clips at other speeds.
mod common;
use common::*;
use ve_core::*;

/// Short burst centred on a sample.
fn click(at: i64) -> Wave {
    Box::new(move |n| {
        let d = (n - at) as f64 / 48.0;
        [if d.abs() < 6.0 { ((-d * d).exp() * (d * 3.0).cos()) as f32 } else { 0.0 }; 2]
    })
}
/// Centre of the energy, in samples.
fn centre(o: &[[f32; 2]]) -> f64 {
    let (a, b) = o.iter().enumerate().fold((0.0, 0.0), |(a, b), (i, f)| {
        let e = (f[0] * f[0]) as f64;
        (a + e * i as f64, b + e)
    });
    assert!(b > 0.01, "nothing there");
    a / b
}

#[test]
fn varispeed_is_exact_in_pitch_time_and_level() {
    for v in [0.5, 0.75, 1.5, 2.0, 3.3, -1.0, -0.7] {
        let mut r = Rig::new(1);
        let c = r.clip(0, sine(440.0, 0.5), 0.0, 1.0);
        (c.speed, c.keep_pitch, c.source_in) = (v.into(), false, Time::from_secs(4.0));
        let o = r.mix(0, 48_000);
        for (i, f) in o.iter().enumerate() {
            let want = 0.5 * (std::f64::consts::TAU * 440.0 * (4.0 + v * i as f64 / R as f64)).sin();
            assert!((f[0] as f64 - want).abs() < 3e-4, "{v} {i}: {} {want}", f[0]);
        }
    }
}
#[test]
fn varispeed_does_not_alias() {
    // 20 kHz at double speed would be 40 kHz, heard at 8 kHz if it folded back.
    let mut r = Rig::new(1);
    let c = r.clip(0, sine(20_000.0, 0.5), 0.0, 1.0);
    (c.speed, c.keep_pitch) = (2.0.into(), false);
    let o = r.mix(4800, 24_000);
    assert!(db(peak(&o) as f64) < -75.0, "{}", db(peak(&o) as f64));
    // Just under the new limit it passes.
    let mut r = Rig::new(1);
    let c = r.clip(0, sine(9_500.0, 0.5), 0.0, 1.0);
    (c.speed, c.keep_pitch) = (2.0.into(), false);
    assert!(db(tone(&r.mix(4800, 24_000), 0, 19_000.0) / 0.5).abs() < 0.1);
}
#[test]
fn stretching_keeps_pitch_and_level() {
    for v in [0.5, 0.8, 1.25, 2.0, -1.5] {
        let mut r = Rig::new(1);
        let c = r.clip(0, sine(440.0, 0.3), 0.0, 2.0);
        (c.speed, c.source_in) = (v.into(), Time::from_secs(5.0));
        let o = r.mix(0, 96_000);
        for part in [&o[..24_000], &o[36_000..84_000]] {
            let f = pitch(part, 410.0, 470.0);
            assert!((f - 440.0).abs() <= 1.0, "{v}: {f} Hz");
            assert!(db(tone(part, 0, f) / 0.3).abs() < 1.0, "{v}: {} dB", db(tone(part, 0, f) / 0.3));
        }
    }
}
#[test]
fn stretching_keeps_things_in_their_place() {
    for (v, block) in [(2.0, 512), (0.5, 512), (1.5, 100), (0.8, 4096), (-2.0, 512), (-1.0, 512)] {
        for at in [0.3, 1.1] {
            let mut r = Rig::new(1);
            // The source position that should sound at `at`.
            let src = 3.0 + v * at;
            let c = r.clip(0, click((src * R as f64) as i64), 0.25, 2.0);
            (c.speed, c.source_in) = (v.into(), Time::from_secs(3.0));
            let o = r.mix_with(&mut ve_audio::Mixer::new(R), 0, 110_000, block);
            let off = (centre(&o) - (0.25 + at) * R as f64) / 48.0;
            println!("speed {v}, at {at}: {off:.2} ms");
            assert!(off.abs() < 4.0, "speed {v}: {off} ms");
        }
    }
}
#[test]
fn ramps_follow_source_time() {
    for keep in [false, true] {
        for at in [0.4, 1.0, 1.6] {
            let mut r = Rig::new(1);
            let c = r.clip(0, sine(1.0, 0.0), 0.5, 2.0);
            c.keep_pitch = keep;
            c.speed = Animated::from(1.0)
                .with_key(Time::from_secs(0.2), 0.5, Interp::Smooth)
                .with_key(Time::from_secs(1.5), 2.5, Interp::Linear)
                .with_key(Time::from_secs(1.9), 1.0, Interp::Linear);
            let src = c.source_time(Time::from_secs(0.5 + at)).to_samples(R);
            let Source::Media(m) = c.source else { unreachable!() };
            r.src.waves.insert(m, click(src));
            let o = r.mix(0, 120_000);
            let off = (centre(&o) - (0.5 + at) * R as f64) / 48.0;
            println!("keep {keep}, at {at}: {off:.2} ms");
            assert!(off.abs() < if keep { 5.0 } else { 0.2 }, "{keep} {at}: {off} ms");
        }
    }
}
#[test]
fn a_stop_is_silent_and_smooth() {
    for keep in [false, true] {
        let mut r = Rig::new(1);
        let c = r.clip(0, sine(200.0, 0.5), 0.0, 1.0);
        (c.speed, c.keep_pitch) = (0.0.into(), keep);
        c.source_in = Time::from_secs(1.00125);
        assert_eq!(peak(&r.mix(0, 48_000)), 0.0);
        // Forward, stop, back.
        let c = &mut r.track(0).clips[0];
        c.speed = Animated::from(1.0)
            .with_key(Time::from_secs(0.2), 1.0, Interp::Linear)
            .with_key(Time::from_secs(0.5), 0.0, Interp::Linear)
            .with_key(Time::from_secs(0.8), -1.0, Interp::Linear);
        let o = r.mix(0, 48_000);
        let step = o.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max);
        assert!(step < 0.03, "{keep} {step}");
        assert!(peak(&o[23_950..24_050]) < 0.1 && peak(&o[40_000..46_000]) > 0.4, "{keep}");
    }
}
