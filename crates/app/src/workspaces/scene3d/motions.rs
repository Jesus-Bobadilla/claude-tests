//! Movements in one click. They write ordinary keys, which can then be changed by hand.
use super::s;
use glam::Vec3;
use ve_core::*;

/// A ready-made movement.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Motion {
    Spin,
    Float,
    Rise,
    Bounce,
    Pulse,
    Orbit,
    PushIn,
}

impl Motion {
    /// The ones that make sense for what is selected.
    pub fn for_kind(k: Option<&NodeKind>) -> &'static [Motion] {
        use Motion::*;
        match k {
            Some(NodeKind::Camera(_)) | None => &[Orbit, PushIn],
            Some(NodeKind::Light(_)) => &[Spin, Float],
            Some(NodeKind::ShadowCatcher { .. }) => &[],
            _ => &[Spin, Float, Rise, Bounce, Pulse, Orbit],
        }
    }
    fn id(self) -> &'static str {
        match self {
            Self::Spin => "spin",
            Self::Float => "float",
            Self::Rise => "rise",
            Self::Bounce => "bounce",
            Self::Pulse => "pulse",
            Self::Orbit => "orbit",
            Self::PushIn => "push_in",
        }
    }
    /// Visible name.
    pub fn name(self) -> &'static str {
        s(&format!("motion.{}", self.id()))
    }
    /// What it does.
    pub fn hint(self) -> &'static str {
        s(&format!("motion.{}.hint", self.id()))
    }

    /// Gives the movement to a node, or to the scene's camera around it. `now` is where it is as it should be.
    pub fn apply(self, sc: &mut Scene3D, node: Option<NodeId>, now: Time, fps: FrameRate) {
        let end = sc.duration.max(fps.frame_duration());
        let at = |v: f64| Time::from_secs(v).snap_to_frame(fps);
        if let Self::Orbit | Self::PushIn = self {
            camera(self, sc, node, now, end);
            return;
        }
        let Some(n) = node.and_then(|n| sc.node_mut(n)) else { return };
        let (p, r, z) = (n.position.at(now), n.rotation.at(now), n.scale.at(now));
        let up = |y: f32| p + Vec3::Y * y;
        // Times of a movement that repeats along the whole scene.
        let beats = |every: f64| (0..).map(move |i| i as f64 * every).take_while(move |v| at(*v) < end);
        match self {
            Self::Spin => {
                // About four seconds for each turn, and always whole turns, so that it can be repeated.
                let turns = (end.secs() / 4.0).round().max(1.0) as f32;
                n.rotation = Animated::from(r).with_key(Time::ZERO, r, Interp::Linear).with_key(
                    end,
                    r + Vec3::Y * 360.0 * turns,
                    Interp::Linear,
                );
            }
            Self::Float => {
                n.position = p.into();
                for (i, v) in beats(1.25).enumerate() {
                    n.position.set_key(at(v), up(if i % 2 == 0 { 0.0 } else { 0.12 }));
                }
            }
            Self::Rise => {
                let len = at(0.9).min(end);
                let from = if now + len <= end { now } else { Time::ZERO };
                n.position = Animated::from(p)
                    .with_key(from, up(-3.0), Interp::Bezier { x1: 0.16, y1: 0.9, x2: 0.3, y2: 1.08 })
                    .with_key(from + len, p, Interp::Smooth);
            }
            Self::Bounce => {
                n.position = p.into();
                // Fast on the floor, slow in the air.
                for v in beats(0.9) {
                    n.position = std::mem::take(&mut n.position)
                        .with_key(at(v), p, Interp::EaseOut)
                        .with_key(at(v + 0.45), up(0.5), Interp::EaseIn);
                }
            }
            Self::Pulse => {
                n.scale = z.into();
                for v in beats(1.0) {
                    n.scale = std::mem::take(&mut n.scale)
                        .with_key(at(v), z, Interp::EaseOut)
                        .with_key(at(v + 0.14), z * 1.14, Interp::Smooth)
                        .with_key(at(v + 0.5), z, Interp::Linear);
                }
            }
            Self::Orbit | Self::PushIn => {}
        }
    }
}

/// Name given to the invisible object the camera turns around.
fn pivot_name() -> &'static str {
    s("node.pivot")
}

fn camera(m: Motion, sc: &mut Scene3D, around: Option<NodeId>, now: Time, end: Time) {
    let cam = match around
        .filter(|n| sc.node(*n).is_some_and(|n| matches!(n.kind, NodeKind::Camera(_))))
        .or(sc.camera)
        .filter(|c| sc.node(*c).is_some())
    {
        Some(c) => c,
        None => sc.add(
            Node::new(s("node.camera"), NodeKind::Camera(Camera::default())).at(Vec3::new(0.0, 1.0, 4.0)),
        ),
    };
    if sc.camera.is_none() {
        sc.camera = Some(cam);
    }
    let (eye, back) = sc.active_camera(now).filter(|_| sc.camera == Some(cam)).map_or_else(
        || {
            let m = sc.world_matrix(cam, now);
            (m.w_axis.truncate(), m.z_axis.truncate())
        },
        |(m, _)| (m.w_axis.truncate(), m.z_axis.truncate()),
    );
    let looked = match sc.node(cam).map(|n| &n.kind) {
        Some(NodeKind::Camera(c)) => c.look_at,
        _ => None,
    };
    let target = around
        .filter(|n| *n != cam)
        .or(looked)
        .map(|n| sc.world_matrix(n, now).w_axis.truncate())
        .unwrap_or_else(|| {
            // What it sees in the middle, as far as the things of the scene are: so the picture does not jump.
            let v: Vec<Vec3> = sc
                .nodes
                .iter()
                .filter(|n| n.visible && matches!(n.kind, NodeKind::Model(_) | NodeKind::Shape { .. }))
                .map(|n| sc.world_matrix(n.id, now).w_axis.truncate())
                .collect();
            let depth = if v.is_empty() {
                eye.length()
            } else {
                v.iter().map(|p| (eye - *p).dot(back)).sum::<f32>() / v.len() as f32
            };
            eye - back * depth.clamp(0.5, 200.0)
        });
    let old = sc
        .node(cam)
        .and_then(|n| n.parent)
        .filter(|p| sc.node(*p).is_some_and(|n| n.name == pivot_name() && matches!(n.kind, NodeKind::Empty)));
    if m == Motion::PushIn {
        // Towards what it looks at, without reaching it. It keeps its parent.
        let parent = sc
            .node(cam)
            .and_then(|n| n.parent)
            .map_or(glam::Mat4::IDENTITY, |p| sc.world_matrix(p, now))
            .inverse();
        let near = parent.transform_point3(eye + (target - eye) * 0.35);
        if let Some(n) = sc.node_mut(cam) {
            let p = n.position.at(now);
            n.position =
                Animated::from(p).with_key(Time::ZERO, p, Interp::Smooth).with_key(end, near, Interp::Smooth);
        }
        return;
    }
    let pivot = old.unwrap_or_else(|| sc.add(Node::new(pivot_name(), NodeKind::Empty)));
    // At `now` the camera stays where the person left it.
    let start = -360.0 * (now.0 as f64 / end.0.max(1) as f64) as f32;
    if let Some(n) = sc.node_mut(pivot) {
        n.position = target.into();
        n.scale = Vec3::ONE.into();
        n.rotation = Animated::from(Vec3::ZERO)
            .with_key(Time::ZERO, Vec3::Y * start, Interp::Linear)
            .with_key(end, Vec3::Y * (start + 360.0), Interp::Linear);
    }
    sc.set_parent(pivot, None);
    sc.set_parent(cam, Some(pivot));
    if let Some(n) = sc.node_mut(cam) {
        n.position = (eye - target).into();
        if let NodeKind::Camera(c) = &mut n.kind {
            c.look_at = Some(pivot);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FPS: FrameRate = FrameRate::FPS_30;
    fn secs(v: f64) -> Time {
        Time::from_secs(v)
    }
    fn scene() -> (Scene3D, NodeId) {
        let mut sc = Scene3D::new("x");
        let n = sc.add(
            Node::new("n", NodeKind::Shape { shape: Shape::Cube, material: Material::default() })
                .at(Vec3::new(1.0, 0.5, 0.0))
                .rotated(Vec3::new(0.0, 10.0, 0.0)),
        );
        (sc, n)
    }
    #[test]
    fn spinning_gives_whole_turns() {
        let (mut sc, n) = scene();
        sc.duration = secs(9.0);
        Motion::Spin.apply(&mut sc, Some(n), secs(1.0), FPS);
        let r = &sc.node(n).unwrap().rotation;
        assert_eq!((r.at(Time::ZERO).y, r.at(secs(9.0)).y), (10.0, 730.0));
        assert!((r.at(secs(4.5)).y - 370.0).abs() < 0.01);
    }
    #[test]
    fn movements_come_back_to_the_place_of_the_object() {
        for m in [Motion::Float, Motion::Bounce, Motion::Pulse] {
            let (mut sc, n) = scene();
            let before = sc.node(n).unwrap().clone();
            m.apply(&mut sc, Some(n), Time::ZERO, FPS);
            let x = sc.node(n).unwrap();
            assert!(x.position.is_animated() || x.scale.is_animated());
            assert_eq!(
                (x.position.at(Time::ZERO), x.scale.at(Time::ZERO)),
                (before.position.base, before.scale.base)
            );
            assert!(x.position.keys.iter().all(|k| k.value.y >= 0.5), "{m:?} goes through the floor");
        }
    }
    #[test]
    fn rising_ends_where_it_was() {
        let (mut sc, n) = scene();
        Motion::Rise.apply(&mut sc, Some(n), secs(2.0), FPS);
        let p = &sc.node(n).unwrap().position;
        assert!(p.at(secs(1.0)).y < -2.0);
        assert_eq!(p.at(secs(4.0)), Vec3::new(1.0, 0.5, 0.0));
        // Too late for it: it happens at the beginning.
        Motion::Rise.apply(&mut sc, Some(n), secs(5.0), FPS);
        assert_eq!(sc.node(n).unwrap().position.keys[0].t, Time::ZERO);
    }
    #[test]
    fn the_camera_turns_around_and_does_not_jump() {
        let (mut sc, n) = scene();
        let eye = |sc: &Scene3D, t: f64| sc.active_camera(secs(t)).unwrap().0.w_axis.truncate();
        let before = eye(&sc, 2.0);
        Motion::Orbit.apply(&mut sc, Some(n), secs(2.0), FPS);
        assert!(eye(&sc, 2.0).distance(before) < 1e-3);
        let (a, b) = (eye(&sc, 0.0), eye(&sc, 5.0));
        assert!(a.distance(b) < 1e-3);
        let c = Vec3::new(1.0, 0.5, 0.0);
        for i in 0..10 {
            assert!((eye(&sc, i as f64 * 0.5).distance(c) - before.distance(c)).abs() < 1e-2);
        }
        // A second time does not pile up pivots.
        let count = sc.nodes.len();
        let before = eye(&sc, 3.0);
        Motion::Orbit.apply(&mut sc, Some(n), secs(3.0), FPS);
        assert_eq!(sc.nodes.len(), count);
        assert!(eye(&sc, 3.0).distance(before) < 1e-2);
    }
    #[test]
    fn with_nothing_chosen_the_picture_does_not_jump() {
        let (mut sc, _) = scene();
        let before = sc.active_camera(secs(2.0)).unwrap().0;
        Motion::Orbit.apply(&mut sc, None, secs(2.0), FPS);
        assert!(sc.active_camera(secs(2.0)).unwrap().0.abs_diff_eq(before, 1e-3));
    }
    #[test]
    fn nothing_breaks_without_a_camera() {
        let (mut sc, n) = scene();
        let c = sc.camera.unwrap();
        sc.remove(c);
        sc.camera = None;
        Motion::Orbit.apply(&mut sc, Some(n), Time::ZERO, FPS);
        assert!(sc.active_camera(Time::ZERO).is_some());
        Motion::Spin.apply(&mut sc, Some(NodeId(u64::MAX)), Time::ZERO, FPS);
        Motion::PushIn.apply(&mut sc, None, Time::ZERO, FPS);
    }
}
