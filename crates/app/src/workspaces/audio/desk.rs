//! What the mixer edits: channels, clips and the effects in them. Nothing here draws.
use ve_core::{anim::Interp, *};

/// A strip of the mixer.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Channel {
    Track(TrackId),
    Bus(BusId),
    /// The final mix.
    #[default]
    Master,
}

/// Whatever has a chain of effects.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Owner {
    Channel(Channel),
    Clip(ClipId),
}

/// The two values of a strip that can be moved while playing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Knob {
    Volume,
    Pan,
}

/// Range of the faders. The lowest value is silence.
pub const SILENCE: f32 = -96.0;
/// Top of the faders.
pub const TOP: f32 = 12.0;

/// Strip of a track or a group. The master has none.
pub fn mix(s: &Sequence, c: Channel) -> Option<&ChannelMix> {
    match c {
        Channel::Track(id) => s.audio.iter().find(|t| t.id == id).map(|t| &t.mix),
        Channel::Bus(id) => s.bus(id).map(|b| &b.mix),
        Channel::Master => None,
    }
}
fn mix_mut(s: &mut Sequence, c: Channel) -> Option<&mut ChannelMix> {
    match c {
        Channel::Track(id) => s.audio.iter_mut().find(|t| t.id == id).map(|t| &mut t.mix),
        Channel::Bus(id) => s.bus_mut(id).map(|b| &mut b.mix),
        Channel::Master => None,
    }
}
/// Volume of a strip.
pub fn volume(s: &Sequence, c: Channel) -> Option<&Animated<f32>> {
    if c == Channel::Master { Some(&s.master.volume_db) } else { mix(s, c).map(|m| &m.volume_db) }
}
/// One of the moving values of a strip, to change it.
pub fn knob_mut(s: &mut Sequence, c: Channel, k: Knob) -> Option<&mut Animated<f32>> {
    match (c, k) {
        (Channel::Master, Knob::Volume) => Some(&mut s.master.volume_db),
        (Channel::Master, Knob::Pan) => None,
        (_, Knob::Volume) => mix_mut(s, c).map(|m| &mut m.volume_db),
        (_, Knob::Pan) => mix_mut(s, c).map(|m| &mut m.pan),
    }
}
/// Name of a strip. The master has the one of the interface.
pub fn name(s: &Sequence, c: Channel) -> Option<&str> {
    match c {
        Channel::Track(id) => s.audio.iter().find(|t| t.id == id).map(|t| t.name.as_str()),
        Channel::Bus(id) => s.bus(id).map(|b| b.name.as_str()),
        Channel::Master => Some(crate::i18n::t("audio.master")),
    }
}
/// Chain of effects.
pub fn effects(s: &Sequence, o: Owner) -> Option<&Vec<Effect>> {
    match o {
        Owner::Channel(Channel::Master) => Some(&s.master.effects),
        Owner::Channel(c) => mix(s, c).map(|m| &m.effects),
        Owner::Clip(id) => s.clip(id).map(|c| &c.effects),
    }
}
/// Chain of effects, to change it.
pub fn effects_mut(s: &mut Sequence, o: Owner) -> Option<&mut Vec<Effect>> {
    match o {
        Owner::Channel(Channel::Master) => Some(&mut s.master.effects),
        Owner::Channel(c) => mix_mut(s, c).map(|m| &mut m.effects),
        Owner::Clip(id) => s.clip_mut(id).map(|c| &mut c.effects),
    }
}
/// Instant of the keys of an owner when the sequence is at `t`.
pub fn clock(s: &Sequence, o: Owner, t: Time) -> Time {
    match o {
        Owner::Clip(id) => s.clip(id).map_or(t, |c| c.local(t).clamp(Time::ZERO, c.duration)),
        _ => t,
    }
}
/// Instant of the sequence for a key of an owner.
pub fn to_sequence(s: &Sequence, o: Owner, t: Time) -> Time {
    match o {
        Owner::Clip(id) => s.clip(id).map_or(t, |c| c.start + t),
        _ => t,
    }
}

/// Adds to every value of a volume, animated or not.
pub fn shift_db(a: &mut Animated<f32>, d: f32, top: f32) {
    let f = |v: f32| if v <= SILENCE { v } else { (v + d).clamp(SILENCE, top) };
    a.base = f(a.base);
    for k in &mut a.keys {
        k.value = f(k.value);
    }
}

/// A compressor that listens to another track: the music goes down when the voice speaks.
pub fn is_duck(e: &Effect) -> bool {
    e.kind == "compressor" && e.track("sidechain").is_some()
}

/// A movement being recorded.
#[derive(Clone, Copy, Debug)]
pub struct Take {
    pub channel: Channel,
    pub knob: Knob,
    from: Time,
    last: Time,
}
impl Take {
    /// Starts at `t` from the value there was.
    pub fn begin(a: &mut Animated<f32>, channel: Channel, knob: Knob, t: Time) -> Self {
        let v = a.at(t);
        let i = a.set_key(t, v);
        a.keys[i].interp = Interp::Linear;
        Self { channel, knob, from: t, last: t }
    }
    /// Whether `t` goes on with this movement. Going back in time (a loop) needs another one.
    pub fn follows(&self, t: Time) -> bool {
        t >= self.last
    }
    /// Writes the value of now over whatever was there.
    pub fn put(&mut self, a: &mut Animated<f32>, t: Time, v: f32) {
        let last = self.last;
        a.keys.retain(|k| k.t <= last || k.t > t);
        let i = a.set_key(t, v);
        a.keys[i].interp = Interp::Linear;
        self.last = t;
    }
    /// Keeps only the points that matter, so that the curve can be edited by hand afterwards.
    pub fn finish(self, a: &mut Animated<f32>) {
        let tolerance = match self.knob {
            Knob::Volume => 0.4,
            Knob::Pan => 0.02,
        };
        let (i, j) =
            (a.keys.partition_point(|k| k.t < self.from), a.keys.partition_point(|k| k.t <= self.last));
        if j - i < 3 {
            return;
        }
        let mut keep = vec![false; j - i];
        thin(&a.keys[i..j], tolerance, &mut keep);
        let mut n = 0;
        a.keys.retain(|_| {
            let k = n;
            n += 1;
            k < i || k >= j || keep[k - i]
        });
    }
}
/// Douglas-Peucker: the point furthest from the straight line stays, and then the same at both sides.
fn thin(k: &[anim::Keyframe<f32>], tolerance: f32, keep: &mut [bool]) {
    let mut todo = vec![(0, k.len() - 1)];
    (keep[0], keep[k.len() - 1]) = (true, true);
    while let Some((a, b)) = todo.pop() {
        let line = |t: Time| {
            k[a].value
                + (k[b].value - k[a].value)
                    * ((t - k[a].t).0 as f64 / (k[b].t - k[a].t).0.max(1) as f64) as f32
        };
        let Some((i, far)) =
            (a + 1..b).map(|i| (i, (k[i].value - line(k[i].t)).abs())).max_by(|x, y| x.1.total_cmp(&y.1))
        else {
            continue;
        };
        if far > tolerance {
            keep[i] = true;
            todo.push((a, i));
            todo.push((i, b));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(v: f64) -> Time {
        Time::from_secs(v)
    }
    #[test]
    fn a_recorded_movement_keeps_its_shape_with_few_points() {
        let mut a = Animated::from(-6.0f32);
        let mut k = Take::begin(&mut a, Channel::Master, Knob::Volume, s(1.0));
        // Down for one second, still for another.
        for i in 1..=120 {
            let t = i as f64 / 60.0;
            k.put(&mut a, s(1.0 + t), if t < 1.0 { -6.0 - 20.0 * t as f32 } else { -26.0 });
        }
        assert!(a.keys.len() > 100);
        k.finish(&mut a);
        assert!(a.keys.len() <= 4, "{}", a.keys.len());
        for (t, v) in [(0.0, -6.0), (1.5, -16.0), (2.5, -26.0), (9.0, -26.0)] {
            assert!((a.at(s(t)) - v).abs() < 0.6, "{t}: {}", a.at(s(t)));
        }
    }
    #[test]
    fn recording_replaces_only_the_part_that_was_played() {
        let mut a = Animated::from(0.0f32)
            .with_key(s(0.0), 0.0, Interp::Linear)
            .with_key(s(2.0), -10.0, Interp::Linear)
            .with_key(s(5.0), -3.0, Interp::Linear);
        let mut k = Take::begin(&mut a, Channel::Master, Knob::Volume, s(1.0));
        k.put(&mut a, s(1.5), 3.0);
        k.put(&mut a, s(2.5), 3.0);
        assert!(!k.follows(s(2.0)));
        k.finish(&mut a);
        assert!(a.key_at(s(2.0)).is_none() && a.key_at(s(0.0)).is_some());
        assert_eq!((a.at(s(5.0)), a.at(s(2.4))), (-3.0, 3.0));
    }
    #[test]
    fn a_shift_moves_the_whole_curve_but_not_silence() {
        let mut a = Animated::from(0.0f32)
            .with_key(s(0.0), SILENCE, Interp::Linear)
            .with_key(s(1.0), -5.0, Interp::Linear)
            .with_key(s(2.0), 10.0, Interp::Linear);
        shift_db(&mut a, 6.0, TOP);
        assert_eq!(a.keys.iter().map(|k| k.value).collect::<Vec<_>>(), [SILENCE, 1.0, TOP]);
    }
}
