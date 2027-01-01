//! Routing, levels, timing and block independence.
mod common;
use common::*;
use ve_audio::Mixer;
use ve_core::*;

#[test]
fn unity_gain_is_bit_exact_and_cuts_are_sample_exact() {
    let mut r = Rig::new(1);
    let c = r.clip(0, noise(0.9, 1), 0.5, 1.0);
    c.source_in = Time::from_samples(1000, R);
    let out = r.mix(0, 96_000);
    let w = noise(0.9, 1);
    for (i, f) in out.iter().enumerate() {
        let i = i as i64;
        assert_eq!(*f, if (24_000..72_000).contains(&i) { w(i - 24_000 + 1000) } else { [0.0; 2] }, "{i}");
    }
}
#[test]
fn splitting_a_clip_changes_nothing() {
    let mut r = Rig::new(1);
    r.p.sequences[0].settings.fps = FrameRate::FPS_29_97;
    let id = {
        let c = r.clip(0, noise(0.5, 2), 0.1, 2.0);
        c.source_in = Time::from_secs(0.333);
        c.id
    };
    let a = r.mix(0, 96_000);
    // 29.97 fps frames do not fall on samples.
    r.p.sequences[0].split(&[id], Time::from_frame(31, FrameRate::FPS_29_97)).unwrap();
    assert_eq!(a, r.mix(0, 96_000));
}
#[test]
fn gain_and_pan_laws() {
    for (vol, pan, want) in [
        (0.0, 0.0, [0.0, 0.0]),
        (-6.0, 0.0, [-6.0, -6.0]),
        (12.0, 0.0, [12.0, 12.0]),
        (0.0, 1.0, [-240.0, 3.0103]),
        (0.0, -1.0, [3.0103, -240.0]),
        (-3.0, 0.5, [-8.3329, -0.6774]),
    ] {
        // Same numbers at the clip, the track and the bus.
        for place in 0..3 {
            let mut r = Rig::new(1);
            let b = r.bus();
            r.clip(0, sine(1000.0, 0.1), 0.0, 1.0);
            r.track(0).mix.output = Some(b);
            match place {
                0 => {
                    let a = &mut r.track(0).clips[0].audio;
                    a.volume_db = vol.into();
                    a.pan = pan.into();
                }
                1 => {
                    let m = &mut r.track(0).mix;
                    m.volume_db = vol.into();
                    m.pan = pan.into();
                }
                _ => {
                    let m = &mut r.p.sequences[0].buses[0].mix;
                    m.volume_db = vol.into();
                    m.pan = pan.into();
                }
            }
            let out = r.mix(0, 24_000);
            for (c, want) in want.into_iter().enumerate() {
                let got = db(rms(&out, c) / (0.1 / 2f64.sqrt()));
                assert!((got - want).abs() < 0.01, "vol {vol} pan {pan} canal {c}: {got}");
            }
        }
    }
}
#[test]
fn fades_are_smooth_and_hit_their_marks() {
    let mut r = Rig::new(1);
    let c = r.clip(0, Box::new(|_| [1.0; 2]), 0.5, 2.0);
    c.audio.fade_in = Time::from_secs(0.5);
    c.audio.fade_out = Time::from_secs(1.0);
    let out = r.mix(0, 144_000);
    let at = |s: f64| out[(s * R as f64) as usize][0];
    assert!(
        at(0.5) == 0.0
            && (at(0.75) - 0.5).abs() < 1e-3
            && at(1.2) == 1.0
            && (at(2.0) - 0.5).abs() < 1e-3
            && at(2.4999) < 1e-4
            && at(2.5) == 0.0
    );
    // Steepest slope of a sine squared over 0.5 s.
    let step = out.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max);
    assert!(step < 1.05 * std::f32::consts::PI / 2.0 / 24_000.0, "{step}");
}
#[test]
fn crossfade_keeps_power_and_uses_material_past_the_cut() {
    let mut r = Rig::new(1);
    r.clip(0, noise(0.5, 3), 0.0, 1.0);
    let c = r.clip(0, noise(0.5, 4), 1.0, 2.0);
    c.transition_in = Some(Transition { kind: TransitionKind::Dissolve, duration: Time::from_secs(1.0) });
    let out = r.mix(0, 144_000);
    let want = db(rms(&out[..48_000], 0));
    for k in 0..30 {
        let a = 48_000 + k * 1600;
        let got = db(rms(&out[a..a + 4800], 0));
        assert!((got - want).abs() < 0.35, "{k}: {got} {want}");
    }
    // At the middle both are at -3 dB: take them apart by correlation.
    let (w3, w4) = (noise(0.5, 3), noise(0.5, 4));
    let corr = |w: &Wave, off: i64| {
        let (mut a, mut b) = (0.0f64, 0.0f64);
        for i in 70_000..74_000i64 {
            let v = w(i - off)[0] as f64;
            a += v * out[i as usize][0] as f64;
            b += v * v;
        }
        db(a / b)
    };
    assert!((corr(&w3, 0) + 3.01).abs() < 0.3 && (corr(&w4, 48_000) + 3.01).abs() < 0.3);
    // Same answer as Track::state_at about who sounds and until when.
    assert!(matches!(
        r.track(0).state_at(Time::from_secs(1.5)),
        TrackState::Mix { from: Some(_), to: Some(_), .. }
    ));
    assert_eq!(out[96_000..], (96_000..144_000).map(|i| w4(i - 48_000)).collect::<Vec<_>>()[..]);
}
#[test]
fn transition_from_nothing_is_a_fade() {
    let mut r = Rig::new(1);
    let c = r.clip(0, Box::new(|_| [1.0; 2]), 0.0, 2.0);
    c.transition_in = Some(Transition { kind: TransitionKind::Dissolve, duration: Time::from_secs(1.0) });
    c.transition_out = Some(Transition { kind: TransitionKind::Dissolve, duration: Time::from_secs(0.5) });
    let out = r.mix(0, 96_000);
    assert!(
        (out[24_000][0] - 0.5).abs() < 1e-3 && out[60_000][0] == 1.0 && (out[84_000][0] - 0.5).abs() < 1e-3
    );
}
#[test]
fn volume_automation_is_followed_without_steps() {
    let mut r = Rig::new(1);
    r.clip(0, Box::new(|_| [1.0; 2]), 0.0, 2.0);
    r.track(0).mix.volume_db = Animated::from(0.0)
        .with_key(Time::from_secs(0.5), 0.0, Interp::Linear)
        .with_key(Time::from_secs(1.5), -40.0, Interp::Linear);
    let out = r.mix(0, 96_000);
    for s in [0.6f64, 0.9, 1.25, 1.45] {
        let got = db(out[(s * R as f64) as usize][0] as f64);
        assert!((got + 40.0 * (s - 0.5)).abs() < 0.01, "{got}");
    }
    for w in out.windows(2) {
        assert!((w[1][0] - w[0][0]).abs() < 1.2e-4);
    }
}
#[test]
fn live_fader_changes_do_not_click() {
    let mut r = Rig::new(1);
    r.clip(0, Box::new(|_| [1.0; 2]), 0.0, 2.0);
    let mut m = Mixer::new(R);
    let mut out = r.mix_with(&mut m, 0, 4800, 480);
    r.track(0).mix.volume_db = (-20.0).into();
    out.extend(r.mix_with(&mut m, 4800, 9600, 480));
    r.track(0).muted = true;
    out.extend(r.mix_with(&mut m, 14_400, 9600, 480));
    let step = out.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max);
    assert!(step < 0.003, "{step}");
    assert!((out[14_000][0] - 0.1).abs() < 1e-4 && out[23_900][0] == 0.0);
    assert!(m.meters().master.peak[0] == 0.0);
}
#[test]
fn mute_solo_and_buses() {
    // Three tracks with different tones: 0 straight, 1 to the bus, 2 straight with a send.
    let build = || {
        let mut r = Rig::new(3);
        let b = r.bus();
        for (i, f) in [500.0, 1000.0, 2000.0].into_iter().enumerate() {
            r.clip(i, sine(f, 0.1), 0.0, 1.0);
        }
        r.track(1).mix.output = Some(b);
        r.track(2).mix.sends.push(ve_core::Send { bus: b, level_db: (-6.0206).into() });
        r
    };
    let levels = |r: &mut Rig| {
        let o = r.mix(9600, 9600);
        [500.0, 1000.0, 2000.0].map(|f| (tone(&o, 0, f) * 100.0).round() / 10.0)
    };
    let mut r = build();
    assert_eq!(levels(&mut r), [1.0, 1.0, 1.5]);
    r.track(0).muted = true;
    assert_eq!(levels(&mut r), [0.0, 1.0, 1.5]);
    r.track(0).solo = true;
    assert_eq!(levels(&mut r), [0.0, 0.0, 0.0]);
    r.track(0).muted = false;
    assert_eq!(levels(&mut r), [1.0, 0.0, 0.0]);
    r.track(2).solo = true;
    assert_eq!(levels(&mut r), [1.0, 0.0, 1.5]);
    let mut r = build();
    r.p.sequences[0].buses[0].solo = true;
    assert_eq!(levels(&mut r), [0.0, 1.0, 0.5]);
    r.p.sequences[0].buses[0].muted = true;
    assert_eq!(levels(&mut r), [0.0, 0.0, 0.0]);
    let mut r = build();
    r.p.sequences[0].buses[0].mix.volume_db = (-20.0).into();
    r.p.sequences[0].master.volume_db = 6.0206.into();
    assert_eq!(levels(&mut r), [2.0, 0.2, 2.1]);
    // A bus that does not exist is the master.
    r.p.sequences[0].buses.clear();
    assert_eq!(levels(&mut r), [2.0, 2.0, 2.0]);
}
#[test]
fn look_ahead_is_compensated_to_the_sample() {
    let clicks = || -> Wave { Box::new(|n| if n % 9_601 == 77 { [0.5, -0.25] } else { [0.0; 2] }) };
    let mut r = Rig::new(4);
    let b = r.bus();
    for i in 0..4 {
        r.clip(i, clicks(), 0.0, 2.0);
    }
    r.fx(1, fx("limiter"));
    r.fx(1, fx("limiter"));
    r.track(2).mix.output = Some(b);
    r.p.sequences[0].buses[0].mix.effects.push(fx("limiter"));
    r.track(3).clips[0].effects.push(fx("limiter"));
    // A neutral pitch shifter still has its latency.
    r.fx(3, fx("pitch"));
    let mut pass = fx("limiter");
    pass.enabled = false;
    r.p.sequences[0].master.effects.push(pass);
    let mut m = Mixer::new(R);
    let out = r.mix_with(&mut m, 0, 90_000, 777);
    assert_eq!(m.latency(), 5760 + 256);
    let w = clicks();
    for (i, f) in out.iter().enumerate() {
        let v = w(i as i64);
        assert!((f[0] - 4.0 * v[0]).abs() < 1e-6 && (f[1] - 4.0 * v[1]).abs() < 1e-6, "{i} {f:?}");
    }
}
/// A bit of everything.
fn busy() -> Rig {
    let mut r = Rig::new(3);
    let b = r.bus();
    r.clip(0, noise(0.4, 7), 0.013, 0.6).audio.fade_in = Time::from_secs(0.1);
    let c = r.clip(0, sine(300.0, 0.5), 0.613, 1.0);
    c.transition_in = Some(Transition { kind: TransitionKind::Dissolve, duration: Time::from_secs(0.2) });
    c.effects.push(fx("eq").with("low_gain", 6.0));
    let c = r.clip(1, sine(440.0, 0.5), 0.1, 1.5);
    c.speed = Animated::from(1.0).with_key(Time::ZERO, 0.5, Interp::Linear).with_key(
        Time::from_secs(1.0),
        1.7,
        Interp::Linear,
    );
    c.keep_pitch = false;
    r.clip(2, noise(0.3, 9), 0.0, 1.9).speed = 1.25.into();
    r.fx(0, fx("compressor").with("threshold", -30.0));
    r.fx(1, fx("delay"));
    r.fx(2, fx("limiter").with("gain", 12.0));
    let key = r.track(0).id;
    let mut duck = fx("compressor").with("threshold", -40.0);
    duck.set("sidechain", ParamValue::Track(Some(key)));
    r.p.sequences[0].buses[0].mix.effects = vec![duck, fx("reverb")];
    r.track(1).mix.output = Some(b);
    r.track(2).mix.sends.push(ve_core::Send { bus: b, level_db: (-3.0).into() });
    r.track(2).mix.pan = Animated::from(0.0).with_key(Time::ZERO, -1.0, Interp::Smooth).with_key(
        Time::from_secs(1.5),
        1.0,
        Interp::Smooth,
    );
    r.p.sequences[0].master.effects.push(fx("limiter"));
    r
}
#[test]
fn block_size_does_not_matter() {
    let mut r = busy();
    let a = r.mix_with(&mut Mixer::new(R), 0, 96_000, 96_000);
    for b in [1usize, 63, 64, 480, 1000, 4096] {
        let n = if b == 1 { 9000 } else { 96_000 };
        assert_eq!(a[..n], r.mix_with(&mut Mixer::new(R), 0, n, b)[..], "block {b}");
    }
}
#[test]
fn starting_anywhere_gives_the_same_sound() {
    let mut r = Rig::new(2);
    let c = r.clip(0, noise(0.4, 7), 0.0, 1.0);
    c.speed = 1.3.into();
    c.keep_pitch = false;
    r.clip(1, sine(440.0, 0.5), 0.2, 1.5).audio.fade_out = Time::from_secs(1.0);
    r.track(1).mix.volume_db = Animated::from(0.0).with_key(Time::ZERO, -30.0, Interp::Smooth).with_key(
        Time::from_secs(1.5),
        0.0,
        Interp::Smooth,
    );
    let all = r.mix(0, 96_000);
    for at in [1usize, 64, 9_999, 30_000, 70_001] {
        let mut m = Mixer::new(R);
        r.mix_with(&mut m, 500, 1000, 100);
        m.reset();
        assert!(diff(&all[at..at + 20_000], &r.mix_with(&mut m, at as i64, 20_000, 512)) < 1e-6, "{at}");
    }
    // With effects that have memory it converges.
    let mut r = busy();
    for t in 0..3 {
        r.track(t).clips.iter_mut().for_each(|c| c.keep_pitch = false);
    }
    r.track(1).mix.effects.clear();
    r.p.sequences[0].buses[0].mix.effects.pop();
    let all = r.mix(0, 96_000);
    let part = r.mix(40_000, 40_000);
    assert!(
        diff(&all[60_000..80_000], &part[20_000..]) < 2e-3,
        "{}",
        diff(&all[60_000..80_000], &part[20_000..])
    );
}
#[test]
fn a_jump_fades_instead_of_clicking() {
    let mut r = Rig::new(1);
    r.clip(0, sine(100.0, 0.8), 0.0, 5.0);
    let mut m = Mixer::new(R);
    let mut out = r.mix_with(&mut m, 0, 4920, 512);
    out.extend(r.mix_with(&mut m, 100_123, 4800, 512));
    let step = out.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max);
    assert!(step < 0.025, "{step}");
    assert_eq!(out[4920 + 200..], r.mix(100_123, 4800)[200..]);
}
#[test]
fn loops_are_seamless() {
    let mut r = Rig::new(1);
    // 100 Hz fits exactly in the loop, so any fault at the joint shows.
    r.clip(0, sine(100.0, 0.8), 0.0, 5.0);
    let mut m = Mixer::new(R);
    m.set_loop(Some((4800, 4800 + 4801 - 1)));
    let out = r.mix_with(&mut m, 4800, 40_000, 333);
    let w = sine(100.0, 0.8);
    for (i, f) in out.iter().enumerate() {
        assert!((f[0] - w(i as i64)[0]).abs() < 1e-5, "{i}");
    }
    // Echoes cross the joint. The loop is not a multiple of anything.
    let mut r = Rig::new(1);
    r.clip(0, impulse(1000), 0.0, 5.0);
    r.fx(0, fx("delay").with("time", 100.0).with("tone", 1.0));
    let mut m = Mixer::new(R);
    m.set_loop(Some((0, 5003)));
    let out = r.mix_with(&mut m, 0, 20_000, 512);
    for k in 0..3 {
        let t = 5003 * k + 1000;
        assert!(out[t][0] > 0.9 && out[t + 4800][0] > 0.3, "{k}");
    }
}
#[test]
fn nested_sequences_play_with_their_own_desk() {
    let mut r = Rig::new(1);
    let mut inner = Sequence::new("in", SequenceSettings::default());
    let m = r.media(sine(1000.0, 0.25));
    inner.audio[0].clips.push(Clip::new("x", Source::Media(m), Time::from_secs(0.5), Time::from_secs(1.0)));
    inner.audio[0].mix.volume_db = (-6.0206).into();
    inner.master.effects.push(fx("limiter"));
    let id = inner.id;
    r.p.sequences.push(inner);
    let mut c = Clip::new("n", Source::Sequence(id), Time::from_secs(1.0), Time::from_secs(2.0));
    c.source_in = Time::from_secs(0.25);
    r.track(0).clips.push(c);
    let out = r.mix(0, 144_000);
    let w = sine(1000.0, 0.125);
    for (i, f) in out.iter().enumerate() {
        let i = i as i64;
        let want = if (60_000..108_000).contains(&i) { w(i - 60_000)[0] } else { 0.0 };
        assert!((f[0] - want).abs() < 1e-5, "{i} {} {want}", f[0]);
    }
    // Backwards at the same pace: the mirrored sound.
    let c = &mut r.track(0).clips[0];
    c.speed = (-1.0).into();
    c.source_in = Time::from_secs(1.5);
    let back = r.mix(0, 144_000);
    for (i, f) in back.iter().enumerate().take(95_800).skip(48_200) {
        assert!((f[0] - w(48_000 - (i as i64 - 48_000))[0]).abs() < 1e-4, "{i}");
    }
    // A sequence inside itself is silence, not an endless loop.
    let me = r.p.active;
    r.p.sequences[1].audio[1].clips.push(Clip::new(
        "loop",
        Source::Sequence(me),
        Time::ZERO,
        Time::from_secs(9.0),
    ));
    r.p.sequences[1].audio[1].clips.push(Clip::new(
        "self",
        Source::Sequence(id),
        Time::from_secs(9.0),
        Time::from_secs(9.0),
    ));
    assert_eq!(back, r.mix(0, 144_000));
}
#[test]
fn meters_tell_levels_and_reduction() {
    let mut r = Rig::new(2);
    let b = r.bus();
    r.clip(0, sine(1000.0, 0.5), 0.0, 1.0);
    r.track(0).mix.pan = (-1.0).into();
    r.track(0).mix.output = Some(b);
    let comp = r.fx(
        0,
        fx("compressor")
            .with("threshold", -26.0206)
            .with("ratio", 20.0)
            .with("knee", 0.0)
            .with("release", 500.0),
    );
    let mut m = Mixer::new(R);
    r.mix_with(&mut m, 0, 24_000, 4800);
    let s = m.meters();
    let id = r.p.sequences[0].audio[0].id;
    assert!((s.reduction[&comp] - 19.0).abs() < 0.3, "{:?}", s.reduction);
    let want = 0.5 * 10f32.powf(-19.0 / 20.0) * 2f32.sqrt();
    for x in [s.tracks[&id], s.buses[&b], s.master] {
        assert!(
            (x.peak[0] - want).abs() < 0.03 * want
                && x.peak[1] == 0.0
                && (x.rms[0] / x.peak[0] - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.02,
            "{x:?}"
        );
    }
    assert_eq!(s.tracks[&r.p.sequences[0].audio[1].id].peak, [0.0; 2]);
}
#[test]
fn missing_media_and_bad_samples_are_silence() {
    let mut r = Rig::new(2);
    r.clip(0, Box::new(|n| [if n % 7 == 0 { f32::NAN } else { f32::INFINITY }, 0.25]), 0.0, 1.0);
    r.track(1).clips.push(Clip::new("gone", Source::Media(MediaId::new()), Time::ZERO, Time::from_secs(1.0)));
    let mut m = Mixer::new(R);
    let out = r.mix_with(&mut m, 0, 4800, 512);
    assert!(out.iter().all(|f| *f == [0.0, 0.25]) && m.starved() > 0);
}

#[test]
fn other_rates() {
    for rate in [44_100, 96_000] {
        let mut r = Rig::new(2);
        for i in 0..2 {
            r.clip(i, noise(0.3, 1), 0.0, 1.0);
        }
        r.fx(0, fx("pitch"));
        r.fx(0, fx("limiter"));
        let o = r.mix_with(&mut Mixer::new(rate), 0, 40_000, 512);
        let w = noise(0.3, 1);
        for (i, f) in o.iter().enumerate() {
            assert!((f[0] - 2.0 * w(i as i64)[0]).abs() < 1e-6, "{rate} {i}");
        }
    }
}
#[test]
fn adding_and_removing_look_ahead_while_playing_keeps_the_place() {
    let mut r = Rig::new(2);
    let b = r.bus();
    for i in 0..2 {
        r.clip(i, sine(100.0, 0.2), 0.0, 9.0);
    }
    r.track(1).mix.output = Some(b);
    let w = sine(100.0, 0.4);
    let mut m = Mixer::new(R);
    let mut at = 0;
    let mut last = 0.0f32;
    for step in 0..8 {
        match step {
            1 => {
                r.fx(0, fx("limiter"));
            }
            2 => r.p.sequences[0].buses[0].mix.effects.push(fx("pitch")),
            3 => r.p.sequences[0].master.effects.push(fx("limiter")),
            4 => r.track(0).mix.effects.clear(),
            5 => r.p.sequences[0].buses[0].mix.effects.clear(),
            6 => r.p.sequences[0].master.effects.clear(),
            _ => {}
        }
        let o = r.mix_with(&mut m, at, 9600, 480);
        for (i, f) in o.iter().enumerate() {
            assert!((f[0] - last).abs() < 0.02, "a click at step {step}, {i}");
            last = f[0];
            if i > 256 {
                assert!((f[0] - w(at + i as i64)[0]).abs() < 2e-4, "step {step}, {i}");
            }
        }
        at += 9600;
    }
}
#[test]
fn any_edit_while_playing_ends_in_the_same_sound() {
    let mut seed = 99u64;
    let mut rnd = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    for round in 0..12 {
        let mut r = Rig::new(3);
        for i in 0..3 {
            r.clip(i, noise(0.2, i as u64), 0.0, 60.0);
        }
        let mut m = Mixer::new(R);
        let mut at = 0i64;
        for _ in 0..25 {
            let n = r.p.sequences[0].audio.len() as u64;
            let i = rnd(n) as usize;
            let half = Time::from_samples(at + 9000, R);
            match rnd(12) {
                0 => r.track(i).muted ^= true,
                1 => r.track(i).solo ^= true,
                2 => {
                    let b = r.bus();
                    r.track(i).mix.output = Some(b);
                }
                3 => {
                    let b = r.bus();
                    r.track(i).mix.sends.push(ve_core::Send { bus: b, level_db: (-6.0).into() });
                }
                4 => {
                    r.p.sequences[0].buses.pop();
                }
                5 => {
                    let t = r.p.sequences[0].audio.remove(i);
                    r.p.sequences[0].audio.push(t);
                }
                6 if n > 1 => {
                    r.p.sequences[0].audio.remove(i);
                }
                7 => {
                    let c = r.track(i).clips[0].clone();
                    let mut t = Track::new(TrackKind::Audio, "n");
                    t.clips.push(c);
                    r.p.sequences[0].audio.push(t);
                }
                8 => {
                    r.fx(i, fx(if rnd(2) == 0 { "limiter" } else { "pitch" }));
                }
                9 => {
                    r.track(i).mix.effects.pop();
                }
                10 => r.track(i).mix.volume_db = (-(rnd(20) as f32)).into(),
                _ => {
                    r.p.sequences[0].split_all(half);
                }
            }
            let k = 100 + rnd(9000) as usize;
            r.mix_with(&mut m, at, k, 1 + rnd(900) as usize);
            at += k as i64;
        }
        // Once the fades are over it is what a new mixer gives.
        r.mix_with(&mut m, at, 20_000, 512);
        at += 20_000;
        let (a, b) = (r.mix_with(&mut m, at, 5000, 512), r.mix(at, 5000));
        assert!(diff(&a, &b) < 1e-5, "round {round}: {}", diff(&a, &b));
    }
}
