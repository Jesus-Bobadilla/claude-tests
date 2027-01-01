//! 3D scenes: what is in them and how it moves. Right handed, Y up, metres. Key times are scene times.
use crate::{anim::Animated, ids::*, time::Time};
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Scene3D {
    pub id: SceneId,
    pub name: String,
    /// Length given to new clips of this scene.
    pub duration: Time,
    /// A parent may come after its children.
    pub nodes: Vec<Node>,
    pub camera: Option<NodeId>,
    #[serde(default)]
    pub environment: Environment,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Environment {
    /// `.hdr` or `.exr` panorama. Without it a soft studio sky is used.
    pub hdri: Option<PathBuf>,
    /// Multiplies ambient light and reflections.
    pub intensity: Animated<f32>,
    /// Degrees around Y.
    pub rotation: f32,
    /// Draw the panorama. When off the background is transparent, which is what overlays need.
    pub visible: bool,
    /// Opaque sRGB background, drawn when `visible` is off.
    pub background: Option<[f32; 3]>,
    /// Exposure in EV.
    pub exposure: Animated<f32>,
    /// Filmic curve. Off keeps colours exactly as painted.
    pub tonemap: bool,
}
impl Default for Environment {
    fn default() -> Self {
        Self {
            hdri: None,
            intensity: 1.0.into(),
            rotation: 0.0,
            visible: false,
            background: None,
            exposure: 0.0.into(),
            tonemap: true,
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Node {
    pub id: NodeId,
    pub name: String,
    #[serde(default)]
    pub parent: Option<NodeId>,
    pub position: Animated<Vec3>,
    /// Degrees. Applied Y, then X, then Z. Kept as angles so several turns can be animated.
    pub rotation: Animated<Vec3>,
    pub scale: Animated<Vec3>,
    pub visible: bool,
    pub kind: NodeKind,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum NodeKind {
    Empty,
    Model(ModelNode),
    Shape {
        shape: Shape,
        material: Material,
    },
    Light(Light),
    Camera(Camera),
    /// Invisible floor (XZ plane, 1×1 before scale) that only shows the shadows falling on it.
    ShadowCatcher {
        opacity: Animated<f32>,
    },
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct ModelNode {
    pub media: MediaId,
    /// Animation that comes inside the file.
    #[serde(default)]
    pub animation: Option<ModelAnimation>,
    /// Replaces the file's materials, by material index.
    #[serde(default)]
    pub materials: BTreeMap<usize, Material>,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct ModelAnimation {
    pub index: usize,
    pub speed: f32,
    pub offset: Time,
    pub looped: bool,
}

/// Unit sized: they fit in a 1 m cube centred at the origin. Plane is XZ facing up; Screen is XY facing +Z, 16:9, 1 m tall.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Shape {
    Cube,
    Sphere,
    Plane,
    Screen,
    Cylinder,
    Cone,
    Torus,
    /// Extruded 3D title. Letters are 1 m tall, centred.
    Text {
        text: String,
        depth: f32,
    },
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Material {
    pub name: String,
    /// sRGB, multiplies the texture.
    pub base_color: Animated<[f32; 4]>,
    pub metallic: Animated<f32>,
    pub roughness: Animated<f32>,
    pub emissive: Animated<[f32; 3]>,
    pub emissive_strength: Animated<f32>,
    pub base_texture: Option<TextureRef>,
    /// Green = roughness, blue = metal, as in glTF.
    pub metal_rough_texture: Option<TextureRef>,
    pub normal_texture: Option<TextureRef>,
    pub emissive_texture: Option<TextureRef>,
    /// All channels from the texture editor. Wins over the separate textures.
    pub painted: Option<TextureId>,
    pub uv_scale: f32,
    /// Ignore lights, show the colour as is.
    pub unlit: bool,
    pub double_sided: bool,
}
impl Default for Material {
    fn default() -> Self {
        Self {
            name: String::new(),
            base_color: [0.8, 0.8, 0.8, 1.0].into(),
            metallic: 0.0.into(),
            roughness: 0.5.into(),
            emissive: [0.0; 3].into(),
            emissive_strength: 1.0.into(),
            base_texture: None,
            metal_rough_texture: None,
            normal_texture: None,
            emissive_texture: None,
            painted: None,
            uv_scale: 1.0,
            unlit: false,
            double_sided: false,
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum TextureRef {
    /// Image from the media list.
    Image(MediaId),
    /// Video from the media list, played with the scene clock plus an offset.
    Video { media: MediaId, offset: Time },
    /// Texture embedded in the model file (image index).
    Embedded(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum LightKind {
    /// Like the sun: shines along the node's -Z.
    Directional,
    Point,
    /// Shines along -Z.
    Spot,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Light {
    pub kind: LightKind,
    /// sRGB.
    pub color: Animated<[f32; 3]>,
    /// Directional: 1 is a normal sunny scene. Point and spot: light received at 1 m, same scale, falls with distance squared.
    pub intensity: Animated<f32>,
    /// Full cone angle in degrees, spot only.
    pub angle: f32,
    /// 0 hard .. 1 soft cone border.
    pub softness: f32,
    pub shadows: bool,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Camera {
    /// Vertical, degrees.
    pub fov: Animated<f32>,
    pub near: f32,
    pub far: f32,
    /// Keeps looking at this node, ignoring the rotation.
    #[serde(default)]
    pub look_at: Option<NodeId>,
}

impl Node {
    pub fn new(name: impl Into<String>, kind: NodeKind) -> Self {
        Self {
            id: NodeId::new(),
            name: name.into(),
            parent: None,
            position: Vec3::ZERO.into(),
            rotation: Vec3::ZERO.into(),
            scale: Vec3::ONE.into(),
            visible: true,
            kind,
        }
    }
    pub fn at(mut self, p: Vec3) -> Self {
        self.position = p.into();
        self
    }
    pub fn rotated(mut self, deg: Vec3) -> Self {
        self.rotation = deg.into();
        self
    }
    pub fn scaled(mut self, s: Vec3) -> Self {
        self.scale = s.into();
        self
    }
    pub fn local_matrix(&self, t: Time) -> Mat4 {
        Mat4::from_scale_rotation_translation(
            self.scale.at(t),
            euler_to_quat(self.rotation.at(t)),
            self.position.at(t),
        )
    }
}
pub fn euler_to_quat(deg: Vec3) -> Quat {
    Quat::from_euler(EulerRot::YXZ, deg.y.to_radians(), deg.x.to_radians(), deg.z.to_radians())
}
pub fn quat_to_euler(q: Quat) -> Vec3 {
    let (y, x, z) = q.to_euler(EulerRot::YXZ);
    Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
}

impl Default for Light {
    fn default() -> Self {
        Self {
            kind: LightKind::Directional,
            color: [1.0; 3].into(),
            intensity: 1.0.into(),
            angle: 45.0,
            softness: 0.3,
            shadows: true,
        }
    }
}
impl Default for Camera {
    fn default() -> Self {
        Self { fov: 40.0.into(), near: 0.05, far: 200.0, look_at: None }
    }
}

impl Scene3D {
    /// A camera and a sun, ready to receive a model.
    pub fn new(name: impl Into<String>) -> Self {
        let cam = Node::new("Cámara", NodeKind::Camera(Camera::default()))
            .at(Vec3::new(0.0, 1.0, 4.0))
            .rotated(Vec3::new(-12.0, 0.0, 0.0));
        let sun = Node::new("Sol", NodeKind::Light(Light::default()))
            .at(Vec3::new(2.0, 4.0, 3.0))
            .rotated(Vec3::new(-50.0, 35.0, 0.0));
        Self {
            id: SceneId::new(),
            name: name.into(),
            duration: Time::from_secs(5.0),
            camera: Some(cam.id),
            nodes: vec![cam, sun],
            environment: Environment::default(),
        }
    }
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }
    pub fn node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }
    pub fn add(&mut self, n: Node) -> NodeId {
        let id = n.id;
        self.nodes.push(n);
        id
    }
    pub fn is_ancestor(&self, a: NodeId, mut of: NodeId) -> bool {
        for _ in 0..=self.nodes.len() {
            if a == of {
                return true;
            }
            match self.node(of).and_then(|n| n.parent) {
                Some(p) => of = p,
                None => return false,
            }
        }
        true
    }
    /// Refuses to create cycles.
    pub fn set_parent(&mut self, id: NodeId, parent: Option<NodeId>) -> bool {
        if parent.is_some_and(|p| self.is_ancestor(id, p)) {
            return false;
        }
        if let Some(n) = self.node_mut(id) {
            n.parent = parent;
            true
        } else {
            false
        }
    }
    /// Removes a node and everything under it.
    pub fn remove(&mut self, id: NodeId) {
        let gone: Vec<_> = self.nodes.iter().filter(|n| self.is_ancestor(id, n.id)).map(|n| n.id).collect();
        self.nodes.retain(|n| !gone.contains(&n.id));
        if self.camera.is_some_and(|c| gone.contains(&c)) {
            self.camera = self.nodes.iter().find(|n| matches!(n.kind, NodeKind::Camera(_))).map(|n| n.id);
        }
    }
    pub fn world_matrix(&self, id: NodeId, t: Time) -> Mat4 {
        let (mut m, mut cur) = (Mat4::IDENTITY, Some(id));
        for _ in 0..=self.nodes.len() {
            let Some(n) = cur.and_then(|c| self.node(c)) else { break };
            m = n.local_matrix(t) * m;
            cur = n.parent;
        }
        m
    }
    /// Camera to world (no scale) and camera, honouring `look_at`.
    pub fn active_camera(&self, t: Time) -> Option<(Mat4, &Camera)> {
        let n = self.node(self.camera?)?;
        let NodeKind::Camera(c) = &n.kind else { return None };
        let (_, mut r, p) = self.world_matrix(n.id, t).to_scale_rotation_translation();
        if let Some(target) = c.look_at.filter(|x| *x != n.id && self.node(*x).is_some()) {
            let q = self.world_matrix(target, t).w_axis.truncate();
            if (q - p).length() > 1e-4 {
                r = Quat::from_mat4(
                    &glam::camera::rh::view::look_at_mat4(
                        p,
                        q,
                        if (q - p).normalize().y.abs() > 0.999 { Vec3::Z } else { Vec3::Y },
                    )
                    .inverse(),
                );
            }
        }
        Some((Mat4::from_rotation_translation(r, p), c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hierarchy_has_no_cycles() {
        let mut s = Scene3D::new("x");
        let a = s.add(Node::new("a", NodeKind::Empty).at(Vec3::X));
        let b = s.add(Node::new("b", NodeKind::Empty).at(Vec3::Y));
        assert!(s.set_parent(b, Some(a)));
        assert!(!s.set_parent(a, Some(b)));
        assert_eq!(s.world_matrix(b, Time::ZERO).w_axis.truncate(), Vec3::new(1.0, 1.0, 0.0));
        s.remove(a);
        assert!(s.node(b).is_none());
    }
    #[test]
    fn camera_looks_at_target() {
        let mut s = Scene3D::new("x");
        let tgt = s.add(Node::new("t", NodeKind::Empty).at(Vec3::new(3.0, 1.0, 4.0)));
        let cam = s.camera.unwrap();
        if let NodeKind::Camera(c) = &mut s.node_mut(cam).unwrap().kind {
            c.look_at = Some(tgt);
        }
        let (m, _) = s.active_camera(Time::ZERO).unwrap();
        assert!((m.transform_vector3(-Vec3::Z) - Vec3::X).length() < 1e-4);
    }
    #[test]
    fn euler_round_trip() {
        let e = Vec3::new(20.0, -130.0, 45.0);
        assert!((quat_to_euler(euler_to_quat(e)) - e).length() < 1e-2);
    }
}
