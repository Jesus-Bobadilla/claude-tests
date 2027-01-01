//! The clock of a scene and how it stays in step with the playhead through the clip that shows it.
use ve_core::*;
pub use ve_engine::when_shown;

/// Time being shown.
#[derive(Default, Debug)]
pub struct Clock {
    /// Scene time.
    pub time: Time,
    /// Playhead when `time` was worked out. When it is another one, the playhead wins.
    pub seen: Option<Time>,
    /// Clip that was playing in the last frame, to come back to its beginning when it ends.
    pub playing: Option<ClipId>,
    /// Playing a scene that is not in the timeline: when it began and from where.
    pub free: Option<(std::time::Instant, Time)>,
}

/// Clip of the open timeline that shows a scene: the one under the playhead, or else the first.
pub fn clip_of(p: &Project, scene: SceneId, playhead: Time) -> Option<&Clip> {
    ve_engine::scene_clip(p, scene, playhead).map(|x| x.1)
}

/// Moves to a key that is less than half a frame away, so that editing changes that key instead of making another.
pub fn stick(t: Time, keys: impl Iterator<Item = Time>, fps: FrameRate) -> Time {
    let half = Time(fps.frame_duration().0 / 2);
    keys.filter(|k| (*k - t).abs() < half).min_by_key(|k| (*k - t).abs()).unwrap_or(t)
}

/// How long the animator has to be: the whole scene and everything its clip shows.
pub fn length(sc: &Scene3D, clip: Option<&Clip>) -> Time {
    clip.map_or(Time::ZERO, |c| c.source_time(c.start).max(c.source_time(c.end())))
        .max(sc.duration)
        .max(Time::from_millis(100))
}

/// Times of all the keys of a node, its place and everything else.
pub fn key_times(n: &Node) -> Vec<Time> {
    fn k<T>(a: &Animated<T>) -> impl Iterator<Item = Time> + '_ {
        a.keys.iter().map(|k| k.t)
    }
    k(&n.position).chain(k(&n.rotation)).chain(k(&n.scale)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(v: f64) -> Time {
        Time::from_secs(v)
    }
    fn clip(speed: f64) -> Clip {
        let mut c = Clip::new("c", Source::Scene(SceneId(1)), s(10.0), s(4.0));
        c.source_in = s(1.0);
        c.speed = speed.into();
        c
    }
    #[test]
    fn goes_and_comes_back_through_the_clip() {
        for v in [1.0, 0.5, 2.0, -1.0] {
            let c = clip(v);
            for at in [10.0, 11.5, 13.9] {
                let t = c.source_time(s(at));
                assert!((when_shown(&c, t).unwrap() - s(at)).abs() < Time(10), "{v} {at}");
            }
            assert_eq!(when_shown(&c, s(20.0)), None);
        }
    }
    #[test]
    fn works_with_speed_ramps() {
        let mut c = clip(1.0);
        c.speed =
            Animated::from(1.0).with_key(s(0.0), 0.5, Interp::Linear).with_key(s(4.0), 3.0, Interp::Linear);
        for at in [10.1, 11.5, 13.9] {
            let t = c.source_time(s(at));
            assert!((when_shown(&c, t).unwrap() - s(at)).secs().abs() < 0.001, "{at}");
        }
        assert_eq!((when_shown(&c, s(0.5)), when_shown(&c, s(30.0))), (None, None));
    }
    #[test]
    fn frozen_clips_show_one_instant() {
        let c = clip(0.0);
        assert_eq!((when_shown(&c, s(1.0)), when_shown(&c, s(1.1))), (Some(s(10.0)), None));
    }
    #[test]
    fn the_clip_under_the_playhead_wins() {
        let mut p = Project::default();
        let id = SceneId(1);
        let t = p.seq().video[0].id;
        for at in [0.0, 10.0] {
            p.seq_mut()
                .place(t, Clip::new("c", Source::Scene(id), s(at), s(5.0)), ops::PlaceMode::Overwrite)
                .unwrap();
        }
        assert_eq!(clip_of(&p, id, s(12.0)).unwrap().start, s(10.0));
        assert_eq!(clip_of(&p, id, s(7.0)).unwrap().start, s(0.0));
        assert!(clip_of(&p, SceneId(9), s(7.0)).is_none());
    }
    #[test]
    fn sticks_to_near_keys_only() {
        let keys = [s(1.0), s(2.0)];
        let f = FrameRate::FPS_30;
        assert_eq!(stick(s(1.01), keys.iter().copied(), f), s(1.0));
        assert_eq!(stick(s(1.03), keys.iter().copied(), f), s(1.03));
    }
}
