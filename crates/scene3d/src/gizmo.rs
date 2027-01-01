//! Handles to move, rotate and scale a node with the mouse. Only numbers: the interface draws them.
//!
//! [`shapes`] gives what to draw, [`hit`] tells the handle under the mouse, and a [`Drag`] turns mouse positions into new
//! values for the node. Everything is measured from the start of the drag, so nothing drifts.
use crate::view::{SceneView, pixel_ray, world_to_pixel};
use glam::{EulerRot, Mat4, Quat, Vec2, Vec3};
use std::f32::consts::{PI, TAU};
use ve_core::{NodeId, euler_to_quat};

/// What the handles do.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    #[default]
    Move,
    Rotate,
    Scale,
}

/// Direction of the handles. Scaling always uses the node's own axes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Space {
    World,
    #[default]
    Local,
}

/// Part of the gizmo that can be dragged. Axes are 0 = X, 1 = Y, 2 = Z.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Handle {
    Axis(usize),
    /// The two other axes.
    Plane(usize),
    /// Move across the screen, turn around the line of sight, or scale evenly.
    Center,
}

/// Something to draw, in pixels of the view.
#[derive(Clone, Debug, PartialEq)]
pub struct GizmoShape {
    pub handle: Handle,
    /// sRGB.
    pub color: [u8; 3],
    pub points: Vec<Vec2>,
    pub closed: bool,
    pub filled: bool,
    /// Line thickness.
    pub width: f32,
}

/// New values for the node. Angles are in degrees and keep counting past a full turn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Local {
    pub position: Vec3,
    pub rotation: Vec3,
    pub scale: Vec3,
}

/// Length of the arrows in pixels.
const SIZE: f32 = 95.0;
const COLORS: [[u8; 3]; 3] = [[240, 74, 88], [124, 200, 66], [66, 138, 250]];

/// Place, directions and size of the gizmo in the world.
struct Frame {
    at: Vec3,
    axes: [Vec3; 3],
    size: f32,
    eye: Vec3,
}
fn frame(view: &SceneView, node: NodeId, mode: Mode, space: Space) -> Option<Frame> {
    view.scene.node(node)?;
    let m = view.scene.world_matrix(node, view.time);
    let cam = view.resolved_camera();
    let (at, eye) = (m.w_axis.truncate(), cam.cam_to_world.w_axis.truncate());
    let depth = (at - eye).dot(-cam.cam_to_world.z_axis.truncate());
    if depth <= cam.near {
        return None;
    }
    let axes = if space == Space::World && mode != Mode::Scale {
        [Vec3::X, Vec3::Y, Vec3::Z]
    } else {
        [(m.x_axis, Vec3::X), (m.y_axis, Vec3::Y), (m.z_axis, Vec3::Z)]
            .map(|(a, d)| a.truncate().normalize_or(d))
    };
    Some(Frame {
        at,
        axes,
        size: depth * (cam.fov.to_radians() * 0.5).tan() * 2.0 * SIZE / view.size.1.max(1) as f32,
        eye,
    })
}

/// What to draw for a node, from back to front. Empty when it is behind the camera.
pub fn shapes(view: &SceneView, node: NodeId, mode: Mode, space: Space) -> Vec<GizmoShape> {
    let Some(f) = frame(view, node, mode, space) else { return vec![] };
    let px = |p: Vec3| world_to_pixel(view, p);
    let Some(mid) = px(f.at) else { return vec![] };
    let circle = |c: Vec2, r: f32| {
        (0..24)
            .map(|i| {
                let (s, k) = (i as f32 / 24.0 * TAU).sin_cos();
                c + Vec2::new(k, s) * r
            })
            .collect::<Vec<_>>()
    };
    let shape = |handle, color, points, closed, filled, width| GizmoShape {
        handle,
        color,
        points,
        closed,
        filled,
        width,
    };
    let mut out = vec![];
    let look = (f.at - f.eye).normalize_or(Vec3::NEG_Z);
    if mode == Mode::Rotate {
        let (u, v) = look.any_orthonormal_pair();
        const N: usize = 72;
        let ring = |a: Vec3, b: Vec3, k: f32| {
            (0..=N).map(move |i| {
                let (s, c) = (i as f32 / N as f32 * TAU).sin_cos();
                (a * c + b * s) * k
            })
        };
        out.push(shape(
            Handle::Center,
            [225; 3],
            ring(u, v, 1.15).filter_map(|d| px(f.at + d * f.size)).collect(),
            true,
            false,
            1.5,
        ));
        for i in 0..3 {
            let (a, b) = (f.axes[(i + 1) % 3], f.axes[(i + 2) % 3]);
            // Only the half in front, or all of it when it faces the viewer.
            let whole = f.axes[i].dot(look).abs() > 0.985;
            let mut run = vec![];
            // Two turns, so that the visible arc comes in one piece wherever it starts.
            for d in ring(a, b, 1.0).chain(ring(a, b, 1.0).skip(1)) {
                if whole || d.dot(look) <= 0.02 {
                    run.extend(px(f.at + d * f.size));
                    if whole && run.len() > N {
                        break;
                    }
                } else if run.len() > N / 3 {
                    break;
                } else {
                    run.clear();
                }
            }
            out.push(shape(Handle::Axis(i), COLORS[i], run, whole, false, 2.5));
        }
        return out;
    }
    let mut order = [0, 1, 2];
    order.sort_by(|a, b| f.axes[*b].dot(look).total_cmp(&f.axes[*a].dot(look)));
    for i in 0..3 {
        let (a, b) = (f.axes[(i + 1) % 3] * f.size, f.axes[(i + 2) % 3] * f.size);
        // A plane seen from its edge cannot be dragged.
        if f.axes[i].dot(look).abs() < 0.2 {
            continue;
        }
        let q: Vec<Vec2> = [(0.3, 0.3), (0.5, 0.3), (0.5, 0.5), (0.3, 0.5)]
            .iter()
            .filter_map(|(x, y)| px(f.at + a * *x + b * *y))
            .collect();
        if q.len() == 4 {
            out.push(shape(Handle::Plane(i), COLORS[i], q, true, true, 1.0));
        }
    }
    for i in order {
        let Some(end) = px(f.at + f.axes[i] * f.size) else { continue };
        let d = end - mid;
        if d.length() < 14.0 {
            continue;
        }
        let (n, c) = (d.normalize(), COLORS[i]);
        out.push(shape(Handle::Axis(i), c, vec![mid + n * 10.0, end], false, false, 3.0));
        let s = n.perp();
        out.push(shape(
            Handle::Axis(i),
            c,
            if mode == Mode::Move {
                vec![end + n * 14.0, end + s * 6.0, end - s * 6.0]
            } else {
                [(1.0, 1.0), (1.0, -1.0), (-1.0, -1.0), (-1.0, 1.0)]
                    .map(|(x, y)| end + (n * x + s * y) * 5.5)
                    .to_vec()
            },
            true,
            true,
            1.0,
        ));
    }
    out.push(shape(Handle::Center, [235; 3], circle(mid, 6.5), true, true, 1.0));
    out
}

/// Handle under the mouse, among the shapes being drawn.
pub fn hit(shapes: &[GizmoShape], pixel: Vec2) -> Option<Handle> {
    let to_line = |a: Vec2, b: Vec2| {
        let d = b - a;
        pixel.distance(a + d * ((pixel - a).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0))
    };
    let inside = |p: &[Vec2]| {
        (0..p.len())
            .filter(|i| {
                let (a, b) = (p[*i], p[(i + 1) % p.len()]);
                (a.y > pixel.y) != (b.y > pixel.y)
                    && pixel.x < (b.x - a.x) * (pixel.y - a.y) / (b.y - a.y) + a.x
            })
            .count()
            % 2
            == 1
    };
    shapes
        .iter()
        .filter(|s| s.points.len() > 1)
        .filter_map(|s| {
            let n = s.points.len();
            let d = if s.filled && inside(&s.points) {
                0.0
            } else {
                (0..if s.closed { n } else { n - 1 })
                    .map(|i| to_line(s.points[i], s.points[(i + 1) % n]))
                    .fold(f32::MAX, f32::min)
                    - s.width * 0.5
            };
            let reach = match s.handle {
                Handle::Plane(_) => 2.0,
                Handle::Center if s.filled => 4.0,
                _ => 7.0,
            };
            (d <= reach).then_some((d.max(0.0), s.handle))
            // On a tie the last drawn is on top.
        })
        .fold(
            None,
            |best: Option<(f32, Handle)>, x| if best.is_none_or(|b| x.0 <= b.0) { Some(x) } else { best },
        )
        .map(|x| x.1)
}

/// The closest way to write a rotation as angles to the ones it had before.
fn nearest_euler(q: Quat, before: Vec3) -> Vec3 {
    let near = |a: f32, b: f32| a + ((b - a) / 360.0).round() * 360.0;
    let (y, x, z) = q.to_euler(EulerRot::YXZ);
    let e = Vec3::new(x, y, z) * (180.0 / PI);
    if e.x.abs() > 89.9 {
        // Looking straight up or down Y and Z are the same turn: leave Z alone.
        let side = q * Quat::from_rotation_z(-before.z.to_radians()) * Vec3::X;
        return Vec3::new(
            near(e.x, before.x),
            near((-side.z).atan2(side.x).to_degrees(), before.y),
            before.z,
        );
    }
    let to = |v: Vec3| Vec3::new(near(v.x, before.x), near(v.y, before.y), near(v.z, before.z));
    let (a, b) = (to(e), to(Vec3::new(180.0 - e.x, e.y + 180.0, e.z + 180.0)));
    if (a - before).abs().element_sum() <= (b - before).abs().element_sum() { a } else { b }
}

/// A handle being dragged.
#[derive(Clone, Debug)]
pub struct Drag {
    handle: Handle,
    mode: Mode,
    start: Local,
    /// From the world to the space the node's values are in.
    to_parent: Mat4,
    at: Vec3,
    axes: [Vec3; 3],
    look: Vec3,
    pixel: Vec2,
    /// Where the mouse grabbed: along the axis, or on the plane.
    grab: Vec3,
    /// Edge-on rings turn by moving along this direction of the screen; in radians per pixel.
    slide: Option<Vec2>,
    last: f32,
    turned: f32,
}

impl Drag {
    /// Starts dragging `handle` with the mouse at `pixel`.
    pub fn start(
        view: &SceneView,
        node: NodeId,
        mode: Mode,
        space: Space,
        handle: Handle,
        pixel: Vec2,
    ) -> Option<Self> {
        let f = frame(view, node, mode, space)?;
        let n = view.scene.node(node)?;
        let t = view.time;
        let parent = n.parent.map_or(Mat4::IDENTITY, |p| view.scene.world_matrix(p, t));
        let to_parent = parent.inverse();
        if !to_parent.is_finite() {
            return None;
        }
        let look = (f.at - f.eye).normalize_or(Vec3::NEG_Z);
        let mut d = Self {
            handle,
            mode,
            start: Local { position: n.position.at(t), rotation: n.rotation.at(t), scale: n.scale.at(t) },
            to_parent,
            at: f.at,
            axes: f.axes,
            look,
            pixel,
            grab: Vec3::ZERO,
            slide: None,
            last: 0.0,
            turned: 0.0,
        };
        if mode == Mode::Rotate
            && let Handle::Axis(i) = handle
            && f.axes[i].dot(look).abs() < 0.25
        {
            let (o, r) = pixel_ray(view, pixel);
            // Grabbed point on the near side of the ring, and where it goes when turning.
            let p = d.on_plane(o, r, look).unwrap_or(f.at) - f.at;
            let p = (p - f.axes[i] * p.dot(f.axes[i])).clamp_length_max(f.size);
            let p = p - look * (f.size * f.size - p.length_squared()).max(0.0).sqrt();
            let e = 0.02;
            let (a, b) = (
                world_to_pixel(view, f.at + p)?,
                world_to_pixel(view, f.at + Quat::from_axis_angle(f.axes[i], e) * p)?,
            );
            let s = (b - a) / e;
            d.slide = Some(s / s.length_squared().max(1.0));
        }
        d.grab = d.point(view, pixel)?;
        d.last = d.angle(d.grab);
        Some(d)
    }
    fn on_plane(&self, o: Vec3, d: Vec3, n: Vec3) -> Option<Vec3> {
        let k = d.dot(n);
        let t = (self.at - o).dot(n) / k;
        (k.abs() > 1e-4 && t > 0.0 && t.is_finite()).then(|| o + d * t)
    }
    fn axis(&self) -> Vec3 {
        match self.handle {
            Handle::Axis(i) | Handle::Plane(i) => self.axes[i],
            Handle::Center => self.look,
        }
    }
    /// What the mouse points at on the handle's own line or plane.
    fn point(&self, view: &SceneView, pixel: Vec2) -> Option<Vec3> {
        let (o, d) = pixel_ray(view, pixel);
        let a = self.axis();
        if self.mode != Mode::Rotate && matches!(self.handle, Handle::Axis(_)) {
            // Plane through the axis that faces the viewer best.
            let n = (self.look - a * a.dot(self.look)).try_normalize()?;
            let p = self.on_plane(o, d, n)?;
            return Some(self.at + a * (p - self.at).dot(a));
        }
        if self.slide.is_some() {
            return Some(self.at);
        }
        self.on_plane(o, d, a)
    }
    fn angle(&self, p: Vec3) -> f32 {
        let (u, v) = self.axis().any_orthonormal_pair();
        let d = p - self.at;
        d.dot(v).atan2(d.dot(u))
    }

    /// New values for the mouse at `pixel`. Call it with every movement: turns are counted from one call to the next.
    /// `snap` is the step, in metres, degrees or scale units.
    pub fn update(&mut self, view: &SceneView, pixel: Vec2, snap: Option<f32>) -> Local {
        let snap = snap.filter(|s| *s > 0.0);
        let step = |v: f32| snap.map_or(v, |s| (v / s).round() * s);
        let mut out = self.start;
        // Pointing at the sky there is no answer: stay as it was.
        let Some(p) = self.point(view, pixel) else {
            return if self.mode == Mode::Rotate {
                self.rotated(step(self.turned.to_degrees()))
            } else {
                out
            };
        };
        match self.mode {
            Mode::Move => {
                let d = p - self.grab;
                let d = match self.handle {
                    Handle::Axis(i) => self.axes[i] * step(d.dot(self.axes[i])),
                    Handle::Plane(i) => [(i + 1) % 3, (i + 2) % 3]
                        .iter()
                        .map(|k| self.axes[*k] * step(d.dot(self.axes[*k])))
                        .sum(),
                    Handle::Center => Vec3::from(d.to_array().map(step)),
                };
                out.position += self.to_parent.transform_vector3(d);
            }
            Mode::Scale => {
                let (a, b) = (self.grab - self.at, p - self.at);
                let k = if self.handle == Handle::Center {
                    let d = pixel - self.pixel;
                    ((d.x - d.y) / 150.0).exp()
                } else {
                    b.dot(a) / a.length_squared().max(1e-12)
                };
                let k = k.clamp(0.01, 1000.0);
                let on = |i: usize| match self.handle {
                    Handle::Axis(j) => i == j,
                    Handle::Plane(j) => i != j,
                    Handle::Center => true,
                };
                let even = if self.handle == Handle::Center { step(k).max(snap.unwrap_or(0.0)) } else { k };
                for i in 0..3 {
                    if on(i) {
                        out.scale[i] *= even;
                        if self.handle != Handle::Center {
                            let v = step(out.scale[i]);
                            if v != 0.0 {
                                out.scale[i] = v;
                            }
                        }
                    }
                }
            }
            Mode::Rotate => {
                if let Some(s) = self.slide {
                    self.turned = (pixel - self.pixel).dot(s);
                } else {
                    let a = self.angle(p);
                    self.turned += (a - self.last + PI).rem_euclid(TAU) - PI;
                    self.last = a;
                }
                return self.rotated(step(self.turned.to_degrees()));
            }
        }
        out
    }
    fn rotated(&self, degrees: f32) -> Local {
        let (_, parent, _) = self.to_parent.to_scale_rotation_translation();
        // A mirrored parent turns the other way round.
        let axis = (parent * self.axis()).normalize_or(Vec3::Y) * self.to_parent.determinant().signum();
        let base = euler_to_quat(self.start.rotation);
        // Followed in small steps through any number of turns. Always the same steps, so that near the poles two mouse
        // positions next to each other do not end in two different ways of writing the same rotation.
        const STEP: f32 = 3.0;
        let n = (degrees.abs() / STEP).floor() as usize;
        let turn = |e: Vec3, d: f32| nearest_euler(Quat::from_axis_angle(axis, d.to_radians()) * base, e);
        let rotation = turn(
            (1..=n).fold(self.start.rotation, |e, i| turn(e, STEP.copysign(degrees) * i as f32)),
            degrees,
        );
        Local { rotation, ..self.start }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ve_core::*;

    fn setup(rot: Vec3, scale: Vec3) -> (Project, Scene3D, NodeId) {
        let mut s = Scene3D::new("x");
        let p = s.add(
            Node::new("p", NodeKind::Empty)
                .at(Vec3::new(0.3, 0.2, -0.4))
                .rotated(Vec3::new(10.0, 50.0, -20.0))
                .scaled(Vec3::splat(1.7)),
        );
        let n =
            s.add(Node::new("n", NodeKind::Empty).at(Vec3::new(0.2, 0.1, 0.3)).rotated(rot).scaled(scale));
        s.set_parent(n, Some(p));
        (Project::default(), s, n)
    }
    fn apply(s: &Scene3D, n: NodeId, l: Local) -> Mat4 {
        let mut s = s.clone();
        let x = s.node_mut(n).unwrap();
        (x.position, x.rotation, x.scale) = (l.position.into(), l.rotation.into(), l.scale.into());
        s.world_matrix(n, Time::ZERO)
    }

    #[test]
    fn every_handle_can_be_grabbed_where_it_is_drawn() {
        let (p, s, n) = setup(Vec3::new(20.0, 30.0, 40.0), Vec3::ONE);
        let v = SceneView::new(&p, &s, Time::ZERO, (900, 600));
        for mode in [Mode::Move, Mode::Rotate, Mode::Scale] {
            for space in [Space::World, Space::Local] {
                let list = shapes(&v, n, mode, space);
                assert!(list.len() >= 4);
                for (i, x) in list.iter().enumerate() {
                    let mid = if x.filled {
                        x.points.iter().sum::<Vec2>() / x.points.len() as f32
                    } else {
                        x.points[x.points.len() / 2]
                    };
                    // Rings cross each other: it is enough that some point of each belongs to it.
                    let free = x.points.iter().chain([&mid]).any(|q| hit(&list, *q) == Some(x.handle));
                    assert!(free, "{mode:?} {space:?} {i} {:?}", x.handle);
                }
                assert_eq!(hit(&list, Vec2::new(3.0, 3.0)), None);
            }
        }
    }
    #[test]
    fn moving_follows_the_mouse() {
        let (p, s, n) = setup(Vec3::new(20.0, 30.0, 40.0), Vec3::new(1.0, 2.0, 0.5));
        let v = SceneView::new(&p, &s, Time::ZERO, (900, 600));
        let m0 = s.world_matrix(n, Time::ZERO);
        let c = world_to_pixel(&v, m0.w_axis.truncate()).unwrap();
        for space in [Space::World, Space::Local] {
            let f = frame(&v, n, Mode::Move, space).unwrap();
            for i in 0..3 {
                // Grab a bit off the middle and go to where the axis is 0.3 m further.
                let (a, b) = (
                    world_to_pixel(&v, f.at + f.axes[i] * 0.1).unwrap(),
                    world_to_pixel(&v, f.at + f.axes[i] * 0.4).unwrap(),
                );
                let l =
                    Drag::start(&v, n, Mode::Move, space, Handle::Axis(i), a).unwrap().update(&v, b, None);
                let d = apply(&s, n, l).w_axis.truncate() - f.at;
                assert!((d - f.axes[i] * 0.3).length() < 2e-3, "{space:?} {i} {d}");
                let l = Drag::start(&v, n, Mode::Move, space, Handle::Axis(i), a).unwrap().update(
                    &v,
                    b,
                    Some(0.25),
                );
                assert!((apply(&s, n, l).w_axis.truncate() - f.at - f.axes[i] * 0.25).length() < 2e-3);
            }
            for h in [Handle::Center, Handle::Plane(0), Handle::Plane(1), Handle::Plane(2)] {
                let to = c + Vec2::new(37.0, -22.0);
                let l = Drag::start(&v, n, Mode::Move, space, h, c).unwrap().update(&v, to, None);
                let m = apply(&s, n, l);
                assert!((world_to_pixel(&v, m.w_axis.truncate()).unwrap() - to).length() < 0.1, "{h:?}");
                if let Handle::Plane(i) = h {
                    assert!((m.w_axis.truncate() - f.at).dot(f.axes[i]).abs() < 1e-3);
                }
            }
        }
    }
    #[test]
    fn rotating_counts_turns_and_matches_the_world() {
        for rot in [Vec3::ZERO, Vec3::new(20.0, 30.0, 40.0), Vec3::new(85.0, -170.0, 10.0)] {
            let (p, s, n) = setup(rot, Vec3::new(1.0, 2.0, 0.5));
            let mut v = SceneView::new(&p, &s, Time::ZERO, (900, 600));
            let m0 = s.world_matrix(n, Time::ZERO);
            let c = m0.w_axis.truncate();
            for space in [Space::World, Space::Local] {
                for h in [Handle::Axis(0), Handle::Axis(1), Handle::Axis(2), Handle::Center] {
                    // Look at the ring from its front.
                    let f = frame(&v, n, Mode::Rotate, space).unwrap();
                    let a = match h {
                        Handle::Axis(i) => f.axes[i],
                        _ => Vec3::new(0.3, 0.4, 1.0).normalize(),
                    };
                    let eye = c + a * 4.0 + a.any_orthonormal_vector() * 0.5;
                    let look =
                        glam::camera::rh::view::look_at_mat4(eye, c, a.any_orthonormal_vector()).inverse();
                    v.camera =
                        Some(crate::ViewCamera { cam_to_world: look, fov: 40.0, near: 0.1, far: 50.0 });
                    let a = if h == Handle::Center { (c - eye).normalize() } else { a };
                    let (x, y) = a.any_orthonormal_pair();
                    let at = |deg: f32| {
                        let (s, k) = deg.to_radians().sin_cos();
                        world_to_pixel(&v, c + (x * k + y * s) * 0.5).unwrap()
                    };
                    let mut d = Drag::start(&v, n, Mode::Rotate, space, h, at(0.0)).unwrap();
                    let mut last = rot;
                    for k in 1..=80 {
                        let deg = k as f32 * 10.0;
                        let l = d.update(&v, at(deg), None);
                        let want =
                            Quat::from_axis_angle(a, deg.to_radians()) * m0.to_scale_rotation_translation().1;
                        let got = apply(&s, n, l).to_scale_rotation_translation().1;
                        assert!(
                            got.angle_between(want).to_degrees() < 0.3,
                            "{rot} {space:?} {h:?} {deg}: {}",
                            got.angle_between(want).to_degrees()
                        );
                        assert!(
                            (l.rotation - last).abs().max_element() < 175.0,
                            "jump {last} -> {}",
                            l.rotation
                        );
                        last = l.rotation;
                    }
                    // The node's own Z only touches the last angle: 800 degrees are 800 more.
                    if space == Space::Local && h == Handle::Axis(2) {
                        assert!((last - rot - Vec3::Z * 800.0).abs().max_element() < 0.5, "{last}");
                    }
                    let mut d = Drag::start(&v, n, Mode::Rotate, space, h, at(0.0)).unwrap();
                    let l = d.update(&v, at(40.0), Some(15.0));
                    let want =
                        Quat::from_axis_angle(a, 45f32.to_radians()) * m0.to_scale_rotation_translation().1;
                    assert!(apply(&s, n, l).to_scale_rotation_translation().1.angle_between(want) < 0.01);
                }
            }
        }
    }
    #[test]
    fn single_axis_turns_stay_on_one_angle() {
        let mut s = Scene3D::new("x");
        let n = s.add(Node::new("n", NodeKind::Empty));
        let p = Project::default();
        let v = SceneView::new(&p, &s, Time::ZERO, (900, 600));
        let mut d =
            Drag::start(&v, n, Mode::Rotate, Space::World, Handle::Axis(0), Vec2::new(300.0, 200.0)).unwrap();
        for deg in [89.0, 90.0, 91.0, 270.0, -450.0, 1234.0] {
            let l = {
                d.turned = deg * PI / 180.0;
                d.rotated(deg)
            };
            assert!((l.rotation - Vec3::X * deg).abs().max_element() < 0.05, "{deg}: {}", l.rotation);
        }
    }
    #[test]
    fn ring_seen_from_its_edge() {
        let mut s = Scene3D::new("x");
        let n = s.add(Node::new("n", NodeKind::Empty));
        let p = Project::default();
        let mut v = SceneView::new(&p, &s, Time::ZERO, (900, 600));
        v.camera = Some(
            crate::OrbitCamera { target: Vec3::ZERO, yaw: 0.0, pitch: 0.0, distance: 4.0, fov: 40.0 }
                .to_view(),
        );
        // The Y ring is a horizontal line: going right turns the front of the object to the right.
        let mut d =
            Drag::start(&v, n, Mode::Rotate, Space::World, Handle::Axis(1), Vec2::new(450.0, 300.0)).unwrap();
        let l = d.update(&v, Vec2::new(450.0 + SIZE * 0.5, 300.0), None);
        assert!(
            l.rotation.y > 20.0 && l.rotation.y < 40.0 && l.rotation.x.abs() + l.rotation.z.abs() < 1e-3,
            "{}",
            l.rotation
        );
    }
    #[test]
    fn scaling() {
        let (p, s, n) = setup(Vec3::new(20.0, 30.0, 40.0), Vec3::new(1.0, 2.0, 0.5));
        let v = SceneView::new(&p, &s, Time::ZERO, (900, 600));
        let f = frame(&v, n, Mode::Scale, Space::World).unwrap();
        for i in 0..3 {
            let (a, b) = (
                world_to_pixel(&v, f.at + f.axes[i] * 0.2).unwrap(),
                world_to_pixel(&v, f.at + f.axes[i] * 0.3).unwrap(),
            );
            let l = Drag::start(&v, n, Mode::Scale, Space::World, Handle::Axis(i), a)
                .unwrap()
                .update(&v, b, None);
            let mut want = Vec3::new(1.0, 2.0, 0.5);
            want[i] *= 1.5;
            assert!((l.scale - want).abs().max_element() < 1e-2, "{}", l.scale);
        }
        let c = world_to_pixel(&v, f.at).unwrap();
        let l = Drag::start(&v, n, Mode::Scale, Space::Local, Handle::Center, c).unwrap().update(
            &v,
            c + Vec2::new(150.0, 0.0),
            None,
        );
        assert!((l.scale / Vec3::new(1.0, 2.0, 0.5) - Vec3::splat(std::f32::consts::E)).length() < 1e-3);
    }
}
