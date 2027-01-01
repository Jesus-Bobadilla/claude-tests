//! Scenes that are ready to use, things to add to a scene, and the operations on the list of objects.
use super::{motions::Motion, s};
use glam::{Mat4, Vec3};
use std::collections::HashMap;
use ve_core::{
    ops::{OpError, PlaceMode},
    *,
};

/// Scenes offered when starting.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Template {
    Title,
    Product,
    Character,
    Screen,
    Empty,
}

/// A matte or shiny material.
pub fn paint(c: [f32; 3], metallic: f32, roughness: f32) -> Material {
    Material {
        base_color: [c[0], c[1], c[2], 1.0].into(),
        metallic: metallic.into(),
        roughness: roughness.into(),
        ..Default::default()
    }
}
fn shape(name: &str, shape: Shape, m: Material) -> Node {
    Node::new(s(name), NodeKind::Shape { shape, material: m })
}
fn floor(size: f32, opacity: f32) -> Node {
    Node::new(s("node.floor"), NodeKind::ShadowCatcher { opacity: opacity.into() })
        .scaled(Vec3::new(size, 1.0, size))
}
/// What a screen needs to show a picture as it is, like a real one that gives light.
pub fn screen_material(media: Option<(MediaId, MediaKind)>) -> Material {
    let Some((media, kind)) = media else {
        return Material { unlit: true, ..paint([0.16, 0.2, 0.3], 0.0, 0.3) };
    };
    let tex = if kind == MediaKind::Video {
        TextureRef::Video { media, offset: Time::ZERO }
    } else {
        TextureRef::Image(media)
    };
    Material { base_color: [1.0; 4].into(), base_texture: Some(tex), unlit: true, ..Default::default() }
}
/// Video for a new screen: the one under the playhead, or else the first of the project.
pub fn some_video(p: &Project, playhead: Time) -> Option<(MediaId, MediaKind)> {
    let video = |m: MediaId| {
        p.media(m).filter(|m| m.kind == MediaKind::Video && m.info.has_video).map(|m| (m.id, m.kind))
    };
    p.seq()
        .video
        .iter()
        .filter_map(|t| t.clip_at(playhead))
        .find_map(|c| if let Source::Media(m) = c.source { video(m) } else { None })
        .or_else(|| p.media.iter().find_map(|m| video(m.id)))
}

impl Template {
    /// In the order shown.
    pub const ALL: [Template; 5] = [Self::Title, Self::Product, Self::Character, Self::Screen, Self::Empty];
    fn id(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Product => "product",
            Self::Character => "character",
            Self::Screen => "screen",
            Self::Empty => "empty",
        }
    }
    /// Visible name.
    pub fn name(self) -> &'static str {
        s(&format!("template.{}", self.id()))
    }
    /// What it is for.
    pub fn hint(self) -> &'static str {
        s(&format!("template.{}.hint", self.id()))
    }

    /// When everything has come in and is where it stays.
    pub fn arrived(self) -> Time {
        if self == Self::Title { Time::from_secs(0.9) } else { Time::ZERO }
    }

    /// The scene and the object to select in it. `video` goes on the screens.
    pub fn build(self, video: Option<(MediaId, MediaKind)>) -> (Scene3D, Option<NodeId>) {
        let fps = FrameRate::FPS_30;
        let mut sc = Scene3D::new(self.name());
        let camera = |sc: &mut Scene3D, from: Vec3, to: Vec3, fov: f32| {
            let d = (from - to).normalize();
            if let Some(n) = sc.camera.and_then(|c| sc.node_mut(c)) {
                n.position = from.into();
                n.rotation = Vec3::new(-d.y.asin().to_degrees(), d.x.atan2(d.z).to_degrees(), 0.0).into();
                n.kind = NodeKind::Camera(Camera { fov: fov.into(), ..Default::default() });
            }
        };
        let sun = |sc: &mut Scene3D, power: f32| {
            if let Some(Node { kind: NodeKind::Light(l), .. }) =
                sc.nodes.iter_mut().find(|n| matches!(n.kind, NodeKind::Light(_)))
            {
                l.intensity = power.into();
            }
        };
        let main = match self {
            Self::Title => {
                sc.duration = Time::from_secs(5.0);
                camera(&mut sc, Vec3::new(0.0, 0.55, 5.4), Vec3::new(0.0, 0.45, 0.0), 40.0);
                sun(&mut sc, 1.4);
                let text = Shape::Text { text: s("template.title.text").into(), depth: 0.3 };
                let id = sc.add(
                    shape("node.text", text, paint([1.0, 0.74, 0.32], 1.0, 0.22))
                        .at(Vec3::new(0.0, 0.5, 0.0))
                        .scaled(Vec3::splat(0.72)),
                );
                sc.add(floor(14.0, 0.5).at(Vec3::new(0.0, 0.0, 0.0)));
                Motion::Rise.apply(&mut sc, Some(id), Time::ZERO, fps);
                if let Some(n) = sc.node_mut(id) {
                    n.rotation = Animated::from(Vec3::ZERO)
                        .with_key(Time::ZERO, Vec3::new(0.0, -70.0, 0.0), Interp::EaseOut)
                        .with_key(self.arrived(), Vec3::ZERO, Interp::Smooth);
                }
                Some(id)
            }
            Self::Product => {
                sc.duration = Time::from_secs(8.0);
                camera(&mut sc, Vec3::new(0.0, 1.7, 6.0), Vec3::new(0.0, 0.72, 0.0), 30.0);
                sun(&mut sc, 1.3);
                sc.add(
                    shape("node.stand", Shape::Cylinder, paint([0.93, 0.93, 0.95], 0.0, 0.25))
                        .at(Vec3::new(0.0, 0.09, 0.0))
                        .scaled(Vec3::new(1.7, 0.18, 1.7)),
                );
                let g = sc.add(Node::new(s("node.product"), NodeKind::Empty).at(Vec3::new(0.0, 0.18, 0.0)));
                let (body, gold) = (paint([0.95, 0.36, 0.24], 0.0, 0.18), paint([1.0, 0.76, 0.34], 1.0, 0.2));
                for (name, kind, m, y, size) in [
                    ("node.cylinder", Shape::Cylinder, body.clone(), 0.42, Vec3::new(0.62, 0.84, 0.62)),
                    ("node.sphere", Shape::Sphere, body, 0.84, Vec3::new(0.62, 0.34, 0.62)),
                    ("node.cylinder", Shape::Cylinder, gold.clone(), 1.1, Vec3::new(0.24, 0.3, 0.24)),
                    ("node.torus", Shape::Torus, gold, 0.42, Vec3::new(0.66, 0.3, 0.66)),
                ] {
                    let mut n = shape(name, kind, m).at(Vec3::new(0.0, y, 0.0)).scaled(size);
                    n.parent = Some(g);
                    sc.add(n);
                }
                // Something that is not round, to see that it turns.
                let mut label = shape("node.cube", Shape::Cube, paint([0.98, 0.97, 0.94], 0.0, 0.5))
                    .at(Vec3::new(0.0, 0.42, 0.29))
                    .scaled(Vec3::new(0.3, 0.34, 0.06));
                label.parent = Some(g);
                sc.add(label);
                sc.add(floor(10.0, 0.45));
                Motion::Spin.apply(&mut sc, Some(g), Time::ZERO, fps);
                Some(g)
            }
            Self::Character => {
                sc.duration = Time::from_secs(6.0);
                camera(&mut sc, Vec3::new(0.0, 1.25, 5.6), Vec3::new(0.0, 0.95, 0.0), 38.0);
                sun(&mut sc, 1.4);
                let g = sc.add(
                    Node::new(s("node.character"), NodeKind::Empty)
                        .at(Vec3::new(1.2, 0.0, 0.0))
                        .rotated(Vec3::new(0.0, -18.0, 0.0)),
                );
                let (skin, dark) = (paint([0.99, 0.78, 0.6], 0.0, 0.5), paint([0.07, 0.07, 0.1], 0.0, 0.2));
                for (name, kind, m, at, size) in [
                    (
                        "node.cone",
                        Shape::Cone,
                        paint([0.25, 0.52, 0.96], 0.0, 0.4),
                        Vec3::new(0.0, 0.62, 0.0),
                        Vec3::new(0.95, 1.24, 0.95),
                    ),
                    ("node.sphere", Shape::Sphere, skin, Vec3::new(0.0, 1.3, 0.0), Vec3::splat(0.7)),
                    (
                        "node.sphere",
                        Shape::Sphere,
                        dark.clone(),
                        Vec3::new(-0.13, 1.36, 0.3),
                        Vec3::splat(0.1),
                    ),
                    ("node.sphere", Shape::Sphere, dark, Vec3::new(0.13, 1.36, 0.3), Vec3::splat(0.1)),
                ] {
                    let mut n = shape(name, kind, m).at(at).scaled(size);
                    n.parent = Some(g);
                    sc.add(n);
                }
                sc.add(floor(14.0, 0.55));
                Motion::Bounce.apply(&mut sc, Some(g), Time::ZERO, fps);
                Some(g)
            }
            Self::Screen => {
                sc.duration = Time::from_secs(8.0);
                camera(&mut sc, Vec3::new(1.6, 1.35, 5.2), Vec3::new(0.0, 1.0, 0.0), 36.0);
                sun(&mut sc, 0.35);
                sc.environment.intensity = 0.7.into();
                sc.add(
                    shape("node.ground", Shape::Plane, paint([0.3, 0.2, 0.14], 0.0, 0.35))
                        .scaled(Vec3::splat(16.0)),
                );
                sc.add(
                    shape("node.wall", Shape::Cube, paint([0.48, 0.52, 0.64], 0.0, 0.85))
                        .at(Vec3::new(0.0, 2.5, -0.9))
                        .scaled(Vec3::new(16.0, 5.0, 0.1)),
                );
                sc.add(
                    shape("node.furniture", Shape::Cube, paint([0.55, 0.3, 0.16], 0.0, 0.4))
                        .at(Vec3::new(0.0, 0.16, 0.0))
                        .scaled(Vec3::new(3.2, 0.32, 0.7)),
                );
                let frame = sc.add(
                    shape("node.frame", Shape::Cube, paint([0.05, 0.05, 0.06], 0.5, 0.35))
                        .at(Vec3::new(0.0, 1.16, -0.045))
                        .scaled(Vec3::new(2.62, 1.5, 0.08)),
                );
                let id = sc.add(
                    shape("node.screen", Shape::Screen, screen_material(video))
                        .at(Vec3::new(0.0, 1.16, 0.0))
                        .scaled(Vec3::splat(1.4)),
                );
                // The frame goes with the screen.
                reparent(&mut sc, frame, Some(id), Time::ZERO);
                Motion::PushIn.apply(&mut sc, None, Time::ZERO, fps);
                Some(id)
            }
            Self::Empty => {
                sc.add(floor(10.0, 0.5));
                None
            }
        };
        (sc, main)
    }
}

/// Puts a scene in the open timeline at `at`, over everything that is there.
pub fn place(p: &mut Project, scene: SceneId, at: Time) -> Result<ClipId, OpError> {
    let sc = p.scene(scene).ok_or(OpError::NotFound)?;
    let (name, dur) = (sc.name.clone(), sc.duration);
    let sq = p.seq_mut();
    let fps = sq.settings.fps;
    let c = Clip::new(
        name,
        Source::Scene(scene),
        at.max(Time::ZERO).snap_to_frame(fps),
        dur.snap_to_frame(fps).max(fps.frame_duration()),
    );
    let above = sq
        .video
        .iter()
        .rposition(|t| t.clips.iter().any(|x| x.start < c.end() && x.end() > c.start))
        .map_or(0, |i| i + 1);
    let track = sq.free_track(TrackKind::Video, c.start, c.end(), above);
    sq.place(track, c, PlaceMode::Overwrite)
}

/// Things that can be added to a scene.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Thing {
    Cube,
    Sphere,
    Cylinder,
    Cone,
    Torus,
    Plane,
    Text,
    Screen,
    Floor,
    Sun,
    Bulb,
    Spot,
    Camera,
    Group,
}
impl Thing {
    /// Plain shapes.
    pub const SHAPES: [Thing; 6] =
        [Self::Cube, Self::Sphere, Self::Cylinder, Self::Cone, Self::Torus, Self::Plane];
    /// Things with a purpose.
    pub const SPECIAL: [Thing; 4] = [Self::Text, Self::Screen, Self::Floor, Self::Group];
    /// Lights and cameras.
    pub const LIGHTS: [Thing; 4] = [Self::Sun, Self::Bulb, Self::Spot, Self::Camera];
    fn id(self) -> &'static str {
        match self {
            Self::Cube => "cube",
            Self::Sphere => "sphere",
            Self::Cylinder => "cylinder",
            Self::Cone => "cone",
            Self::Torus => "torus",
            Self::Plane => "plane",
            Self::Text => "text",
            Self::Screen => "screen",
            Self::Floor => "floor",
            Self::Sun => "sun",
            Self::Bulb => "bulb",
            Self::Spot => "spot",
            Self::Camera => "camera",
            Self::Group => "group",
        }
    }
    /// Name of the new object.
    pub fn name(self) -> &'static str {
        s(&format!("node.{}", self.id()))
    }
    /// Name in the list of things to add, where there is little room.
    pub fn short(self) -> &'static str {
        if self == Self::Floor { s("thing.floor.short") } else { self.name() }
    }
    /// What it is for.
    pub fn hint(self) -> &'static str {
        s(&format!("thing.{}.hint", self.id()))
    }
    /// The object, in a place where it is seen.
    pub fn make(self, video: Option<(MediaId, MediaKind)>) -> Node {
        let m = || paint([1.0, 0.51, 0.37], 0.0, 0.45);
        let on_floor = Vec3::Y * 0.5;
        let solid = |shape| NodeKind::Shape { shape, material: m() };
        let light = |kind, intensity: f32| {
            NodeKind::Light(Light { kind, intensity: intensity.into(), ..Default::default() })
        };
        let n = |k| Node::new(self.name(), k);
        match self {
            Self::Cube => n(solid(Shape::Cube)).at(on_floor),
            Self::Sphere => n(solid(Shape::Sphere)).at(on_floor),
            Self::Cylinder => n(solid(Shape::Cylinder)).at(on_floor),
            Self::Cone => n(solid(Shape::Cone)).at(on_floor),
            Self::Torus => n(solid(Shape::Torus)).at(on_floor).rotated(Vec3::new(90.0, 0.0, 0.0)),
            Self::Plane => {
                n(NodeKind::Shape { shape: Shape::Plane, material: paint([0.72, 0.72, 0.75], 0.0, 0.6) })
                    .scaled(Vec3::splat(4.0))
            }
            Self::Text => n(NodeKind::Shape {
                shape: Shape::Text { text: s("thing.text.sample").into(), depth: 0.25 },
                material: paint([0.97, 0.97, 1.0], 0.0, 0.3),
            })
            .at(on_floor)
            .scaled(Vec3::splat(0.8)),
            Self::Screen => n(NodeKind::Shape { shape: Shape::Screen, material: screen_material(video) })
                .at(Vec3::Y * 0.75)
                .scaled(Vec3::splat(1.5)),
            Self::Floor => floor(10.0, 0.5),
            Self::Sun => n(light(LightKind::Directional, 1.0))
                .at(Vec3::new(-2.0, 3.0, 2.5))
                .rotated(Vec3::new(-45.0, -40.0, 0.0)),
            Self::Bulb => n(light(LightKind::Point, 4.0)).at(Vec3::new(1.2, 1.8, 1.2)),
            Self::Spot => n(light(LightKind::Spot, 8.0))
                .at(Vec3::new(0.0, 3.0, 1.5))
                .rotated(Vec3::new(-63.0, 0.0, 0.0)),
            Self::Camera => n(NodeKind::Camera(Camera::default()))
                .at(Vec3::new(2.5, 1.4, 3.5))
                .rotated(Vec3::new(-12.0, 35.0, 0.0)),
            Self::Group => n(NodeKind::Empty),
        }
    }
}

/// A name that is not taken: "Cubo", "Cubo 2"...
pub fn free_name(sc: &Scene3D, name: &str) -> String {
    let taken = |x: &str| sc.nodes.iter().any(|n| n.name == x);
    let base = name.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
    let base = if base.is_empty() { name } else { base };
    std::iter::once(name.to_owned())
        .chain((2..).map(|i| format!("{base} {i}")))
        .find(|x| !taken(x))
        .unwrap_or_else(|| name.to_owned())
}
/// Adds a node next to what is already there instead of inside of it.
pub fn add_beside(sc: &mut Scene3D, mut n: Node) -> NodeId {
    n.name = free_name(sc, &n.name);
    if matches!(n.kind, NodeKind::Shape { .. } | NodeKind::Model(_))
        && !matches!(n.kind, NodeKind::Shape { shape: Shape::Plane, .. })
    {
        let others: Vec<Vec3> = sc
            .nodes
            .iter()
            .filter(|o| {
                o.parent.is_none()
                    && matches!(o.kind, NodeKind::Shape { .. } | NodeKind::Model(_) | NodeKind::Empty)
            })
            .map(|o| o.position.at(Time::ZERO))
            .collect();
        let free =
            |p: Vec3| others.iter().all(|o| (*o - p).truncate().length() > 0.9 || (o.z - p.z).abs() > 0.9);
        // Right, left, further right...
        let step = (0..20)
            .map(|i| if i % 2 == 0 { -(i / 2) } else { i / 2 + 1 } as f32 * 1.3)
            .find(|x| free(n.position.base + Vec3::X * *x))
            .unwrap_or(0.0);
        n.position.base.x += step;
    }
    sc.add(n)
}

/// Copies a node with everything under it. Returns the copy.
pub fn duplicate(sc: &mut Scene3D, id: NodeId) -> Option<NodeId> {
    sc.node(id)?;
    let list: Vec<Node> = sc.nodes.iter().filter(|n| sc.is_ancestor(id, n.id)).cloned().collect();
    let ids: HashMap<NodeId, NodeId> = list.iter().map(|n| (n.id, NodeId::new())).collect();
    for mut n in list {
        remap(&mut n, &ids);
        if n.id == ids[&id] {
            n.name = free_name(sc, &n.name);
            // On top of the original nobody would see it.
            let d = Vec3::X * 0.6;
            n.position.base += d;
            for k in &mut n.position.keys {
                k.value += d;
            }
        }
        sc.add(n);
    }
    Some(ids[&id])
}
fn remap(n: &mut Node, ids: &HashMap<NodeId, NodeId>) {
    let new = |i: NodeId| ids.get(&i).copied().unwrap_or(i);
    n.parent = n.parent.map(new);
    if let NodeKind::Camera(c) = &mut n.kind {
        c.look_at = c.look_at.map(new);
    }
    n.id = new(n.id);
}
/// Copy of a whole scene, with identities of its own.
pub fn duplicate_scene(sc: &Scene3D, name: String) -> Scene3D {
    let ids: HashMap<NodeId, NodeId> = sc.nodes.iter().map(|n| (n.id, NodeId::new())).collect();
    let mut c = sc.clone();
    (c.id, c.name, c.camera) = (SceneId::new(), name, sc.camera.and_then(|x| ids.get(&x).copied()));
    for n in &mut c.nodes {
        remap(n, &ids);
    }
    c
}

/// Hangs a node from another one without moving it on screen. Returns whether it could.
pub fn reparent(sc: &mut Scene3D, id: NodeId, parent: Option<NodeId>, t: Time) -> bool {
    let world = |sc: &Scene3D, p: Option<NodeId>| p.map_or(Mat4::IDENTITY, |p| sc.world_matrix(p, t));
    let Some(old) = sc.node(id).map(|n| n.parent) else { return false };
    if old == parent {
        return false;
    }
    let change = world(sc, parent).inverse() * world(sc, old);
    if !change.is_finite() || !sc.set_parent(id, parent) {
        return false;
    }
    let (scale, turn, _) = change.to_scale_rotation_translation();
    let Some(n) = sc.node_mut(id) else { return false };
    let place = |p: Vec3| change.transform_point3(p);
    n.position.base = place(n.position.base);
    for k in &mut n.position.keys {
        k.value = place(k.value);
    }
    n.scale.base *= scale;
    for k in &mut n.scale.keys {
        k.value *= scale;
    }
    // Angles are left alone when they do not have to change: they may count several turns.
    if turn.angle_between(glam::Quat::IDENTITY) > 1e-3 {
        let spin = |e: Vec3| quat_to_euler(turn * euler_to_quat(e));
        n.rotation.base = spin(n.rotation.base);
        if n.rotation.keys.len() < 2 {
            for k in &mut n.rotation.keys {
                k.value = spin(k.value);
            }
        }
    }
    true
}

/// Places a model that was just read: a sensible size, standing on the floor. `min` and `max` are its box at its own size.
pub fn settle(n: &mut Node, min: Vec3, max: Vec3, height: Option<f32>) {
    let size = max - min;
    let big = size.max_element();
    if !big.is_finite() || big <= 0.0 {
        return;
    }
    let k = match height {
        Some(h) if size.y > 0.0 => h / size.y,
        _ if (0.4..=3.0).contains(&big) => 1.0,
        _ => 1.6 / big,
    };
    n.scale = Vec3::splat(k).into();
    let mid = (min + max) * 0.5;
    n.position.base += Vec3::new(-mid.x * k, -min.y * k, -mid.z * k);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_template_is_a_sound_scene() {
        for x in Template::ALL {
            let (sc, sel) = x.build(None);
            assert!(sc.active_camera(Time::ZERO).is_some());
            assert!(sel.is_none_or(|i| sc.node(i).is_some()));
            assert!(sc.nodes.iter().all(|n| n.parent.is_none_or(|p| sc.node(p).is_some())));
            if let Some(n) = sel.filter(|_| x.arrived() > Time::ZERO).and_then(|i| sc.node(i)) {
                assert!(n.position.key_at(x.arrived()).is_some() && n.rotation.key_at(x.arrived()).is_some());
            }
            assert!(!x.name().contains("scene3d."), "{}", x.name());
        }
    }
    #[test]
    fn cameras_of_templates_look_at_their_subject() {
        let (sc, _) = Template::Product.build(None);
        let (m, _) = sc.active_camera(Time::ZERO).unwrap();
        let to = (Vec3::new(0.0, 0.72, 0.0) - m.w_axis.truncate()).normalize();
        assert!(m.transform_vector3(-Vec3::Z).dot(to) > 0.9999);
    }
    #[test]
    fn a_scene_goes_over_the_video_and_undoes_in_one_step() {
        let mut e = Editor::new(Project::default());
        let t = e.project().seq().video[0].id;
        e.edit("v", |p| {
            p.seq_mut().place(
                t,
                Clip::new("v", Source::Solid([1.0; 4]), Time::ZERO, Time::from_secs(20.0)),
                PlaceMode::Overwrite,
            )
        })
        .unwrap();
        let id = e
            .edit("3d", |p| {
                let (sc, _) = Template::Title.build(None);
                let id = sc.id;
                p.scenes.push(sc);
                place(p, id, Time::from_secs(3.0))
            })
            .unwrap();
        let sq = e.project().seq();
        assert_eq!(sq.video.iter().position(|t| t.clips.iter().any(|c| c.id == id)), Some(1));
        assert_eq!(
            (sq.clip(id).unwrap().start, sq.clip(id).unwrap().duration),
            (Time::from_secs(3.0), Time::from_secs(5.0))
        );
        // A second one in the same place goes even higher.
        let id2 = e
            .edit("3d", |p| {
                let s = p.scenes[0].id;
                place(p, s, Time::from_secs(4.0))
            })
            .unwrap();
        assert_eq!(e.project().seq().video.iter().position(|t| t.clips.iter().any(|c| c.id == id2)), Some(2));
        e.undo();
        e.undo();
        assert!(e.project().scenes.is_empty() && e.project().seq().video[1].clips.is_empty());
    }
    #[test]
    fn copies_keep_their_own_family() {
        let (mut sc, g) = Template::Product.build(None);
        let g = g.unwrap();
        let n = sc.nodes.len();
        let c = duplicate(&mut sc, g).unwrap();
        assert_eq!(sc.nodes.len(), n + 6);
        assert_eq!(sc.nodes.iter().filter(|x| x.parent == Some(c)).count(), 5);
        assert_eq!(sc.nodes.iter().filter(|x| x.parent == Some(g)).count(), 5);
        assert_ne!(sc.node(c).unwrap().name, sc.node(g).unwrap().name);
        let d = duplicate_scene(&sc, "y".into());
        assert!(
            d.nodes.iter().all(|x| sc.node(x.id).is_none() && x.parent.is_none_or(|p| d.node(p).is_some()))
        );
        assert!(d.active_camera(Time::ZERO).is_some());
    }
    #[test]
    fn changing_parent_does_not_move_it() {
        let mut sc = Scene3D::new("x");
        let p = sc.add(
            Node::new("p", NodeKind::Empty)
                .at(Vec3::new(1.0, 2.0, 3.0))
                .rotated(Vec3::new(10.0, 50.0, 0.0))
                .scaled(Vec3::splat(2.0)),
        );
        let n = sc.add(
            Node::new("n", NodeKind::Empty).at(Vec3::new(-1.0, 0.0, 0.5)).rotated(Vec3::new(0.0, 30.0, 5.0)),
        );
        let before = sc.world_matrix(n, Time::ZERO);
        assert!(reparent(&mut sc, n, Some(p), Time::ZERO));
        assert!(sc.world_matrix(n, Time::ZERO).abs_diff_eq(before, 1e-3));
        assert!(!reparent(&mut sc, p, Some(n), Time::ZERO));
        assert!(reparent(&mut sc, n, None, Time::ZERO));
        assert!(sc.world_matrix(n, Time::ZERO).abs_diff_eq(before, 1e-3));
    }
    #[test]
    fn new_things_do_not_pile_up() {
        let mut sc = Scene3D::new("x");
        let ids: Vec<_> = (0..4).map(|_| add_beside(&mut sc, Thing::Cube.make(None))).collect();
        let x: Vec<f32> = ids.iter().map(|i| sc.node(*i).unwrap().position.base.x).collect();
        for i in 0..4 {
            for j in 0..i {
                assert!((x[i] - x[j]).abs() > 1.0, "{x:?}");
            }
        }
        assert_eq!(sc.node(ids[1]).unwrap().name, format!("{} 2", Thing::Cube.name()));
    }
    #[test]
    fn models_get_a_sensible_size_and_stand_on_the_floor() {
        let mut n = Node::new("fox", NodeKind::Empty);
        settle(&mut n, Vec3::new(-10.0, -5.0, -80.0), Vec3::new(10.0, 75.0, 80.0), None);
        assert!((n.scale.base.x - 0.01).abs() < 1e-4);
        assert!((n.position.base.y - 0.05).abs() < 1e-4);
        let mut n = Node::new("x", NodeKind::Empty);
        settle(&mut n, Vec3::splat(-0.5), Vec3::splat(0.5), None);
        assert_eq!((n.scale.base, n.position.base), (Vec3::ONE, Vec3::Y * 0.5));
        settle(&mut n, Vec3::ZERO, Vec3::ZERO, None);
        assert!(n.scale.base.is_finite());
    }
}
