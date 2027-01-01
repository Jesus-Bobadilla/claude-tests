//! Plays a soft tone for some seconds and tells what the player sees. For checking a real sound card by ear:
//! `cargo run -p ve-audio --example tone -- 5`. Unplug the device in the middle to see it go on with the internal clock.
use std::{sync::Arc, time::Duration};
use ve_audio::Player;
use ve_core::*;

struct Tone;
impl AudioSource for Tone {
    fn read(&mut self, _: MediaId, start: i64, rate: u32, out: &mut [f32]) -> bool {
        for (i, f) in out.chunks_mut(2).enumerate() {
            let t = (start + i as i64) as f64 / rate as f64;
            // One note per second, climbing, so that jumps and pitch can be heard.
            let note = 220.0 * 2f64.powf((t.floor() % 12.0) / 12.0);
            f.fill((0.1 * (std::f64::consts::TAU * note * t).sin() * (-3.0 * t.fract()).exp()) as f32);
        }
        true
    }
}

fn main() {
    let secs: f64 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(5.0);
    let mut p = Project::default();
    p.sequences[0].audio[0].clips.push(Clip::new(
        "tone",
        Source::Media(MediaId::new()),
        Time::ZERO,
        Time::from_secs(secs),
    ));
    let player = Player::new(Box::new(Tone));
    player.set_project(Arc::new(p));
    player.play(Time::ZERO);
    while player.is_playing() {
        let m = player.meters().master;
        println!(
            "{:6.3} s  peak {:.3}  underruns {}  {}",
            player.position().secs(),
            m.peak[0],
            player.underruns(),
            player.output_info()
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    println!("end at {:.3} s", player.position().secs());
}
