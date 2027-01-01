//! Shared by the tests: a GPU, scenes in one line and a small GLB writer.
#![allow(dead_code)]
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};
use ve_core::{
    glam::{Mat4, Vec3},
    *,
};
use ve_gpu::{Gpu, GpuImage, PaintedMaps};
use ve_scene3d::*;

pub fn gpu() -> &'static Gpu {
    static G: OnceLock<Gpu> = OnceLock::new();
    G.get_or_init(|| Gpu::headless().unwrap())
}

#[derive(Default)]
pub struct Assets {
    pub painted: Option<PaintedMaps>,
    pub video: Option<GpuImage>,
    pub asked: Vec<Time>,
}
impl SceneAssets for Assets {
    fn painted(&mut self, _: TextureId) -> Option<PaintedMaps> {
        self.painted.clone()
    }
    fn video(&mut self, _: MediaId, t: Time) -> Option<GpuImage> {
        self.asked.push(t);
        self.video.clone()
    }
}

/// No light at all, no tone mapping: only what the test adds.
pub fn dark(eye: Vec3, look: Vec3) -> Scene3D {
    let mut s = Scene3D::new("x");
    s.nodes.clear();
    s.environment = Environment { intensity: 0.0.into(), tonemap: false, ..Default::default() };
    let target = s.add(Node::new("t", NodeKind::Empty).at(look));
    let cam = s.add(
        Node::new("c", NodeKind::Camera(Camera { look_at: Some(target), ..Default::default() })).at(eye),
    );
    s.camera = Some(cam);
    s
}
pub fn unlit(c: [f32; 4]) -> Material {
    Material { base_color: c.into(), unlit: true, ..Default::default() }
}
pub fn matte() -> Material {
    Material { base_color: [1.0; 4].into(), roughness: 1.0.into(), ..Default::default() }
}
pub fn shape(s: Shape, m: Material) -> Node {
    Node::new("s", NodeKind::Shape { shape: s, material: m })
}
pub fn sun(intensity: f32, rot: Vec3) -> Node {
    Node::new("sol", NodeKind::Light(Light { intensity: intensity.into(), ..Default::default() }))
        .rotated(rot)
}
/// Something else that matters, kept apart so that the tests read well.
pub struct Shot {
    pub px: Vec<[f32; 4]>,
    pub w: u32,
    pub h: u32,
}
impl Shot {
    pub fn at(&self, x: f32, y: f32) -> [f32; 4] {
        self.px[(y as u32).min(self.h - 1) as usize * self.w as usize + (x as u32).min(self.w - 1) as usize]
    }
}
pub fn shoot(r: &mut SceneRenderer, v: &SceneView, a: &mut Assets) -> Shot {
    let p = r.render(v, a);
    Shot { px: gpu().read_f32(&p).unwrap(), w: v.size.0, h: v.size.1 }
}
pub fn media(p: &mut Project, path: &Path, kind: MediaKind) -> MediaId {
    let id = MediaId::new();
    p.media.push(MediaItem {
        id,
        name: "m".into(),
        path: path.into(),
        kind,
        info: Default::default(),
        proxy: None,
    });
    id
}
pub fn model(media: MediaId) -> Node {
    Node::new("m", NodeKind::Model(ModelNode { media, animation: None, materials: Default::default() }))
}

/// Red grows with u and green with v, so a picture of it tells the coordinates.
pub fn uv_image(path: &Path) {
    image::RgbaImage::from_fn(256, 256, |x, y| image::Rgba([x as u8, y as u8, 0, 255])).save(path).unwrap();
}

/// Builds a GLB piece by piece.
#[derive(Default)]
pub struct Glb {
    pub bin: Vec<u8>,
    pub views: Vec<Value>,
    pub accessors: Vec<Value>,
    pub root: serde_json::Map<String, Value>,
}
impl Glb {
    pub fn view(&mut self, data: &[u8]) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        self.views.push(json!({"buffer": 0, "byteOffset": self.bin.len(), "byteLength": data.len()}));
        self.bin.extend(data);
        self.views.len() - 1
    }
    pub fn floats(&mut self, kind: &str, width: usize, data: &[f32]) -> usize {
        let v = self.view(&data.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<_>>());
        let of = |f: fn(f32, f32) -> f32, start| {
            (0..width)
                .map(|k| data.iter().skip(k).step_by(width).copied().fold(start, f))
                .collect::<Vec<f32>>()
        };
        let (lo, hi) = (of(f32::min, f32::MAX), of(f32::max, f32::MIN));
        self.accessors.push(json!({"bufferView": v, "componentType": 5126, "count": data.len() / width, "type": kind, "min": lo, "max": hi}));
        self.accessors.len() - 1
    }
    pub fn shorts(&mut self, kind: &str, width: usize, data: &[u16]) -> usize {
        let v = self.view(&data.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<_>>());
        self.accessors
            .push(json!({"bufferView": v, "componentType": 5123, "count": data.len() / width, "type": kind}));
        self.accessors.len() - 1
    }
    pub fn save(mut self, path: &Path) -> PathBuf {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        for (k, v) in [
            ("asset", json!({"version": "2.0"})),
            ("buffers", json!([{"byteLength": self.bin.len()}])),
            ("bufferViews", json!(self.views)),
            ("accessors", json!(self.accessors)),
        ] {
            self.root.insert(k.into(), v);
        }
        let mut text = serde_json::to_vec(&self.root).unwrap();
        while !text.len().is_multiple_of(4) {
            text.push(b' ');
        }
        let mut out = b"glTF".to_vec();
        for n in [2u32, (28 + text.len() + self.bin.len()) as u32, text.len() as u32] {
            out.extend(n.to_le_bytes());
        }
        out.extend(b"JSON");
        out.extend(&text);
        out.extend((self.bin.len() as u32).to_le_bytes());
        out.extend(b"BIN\0");
        out.extend(&self.bin);
        std::fs::write(path, out).unwrap();
        path.into()
    }
}

/// A strip standing on the XY plane from y = 0 to 2, half a metre wide, with a joint at 0 and another at 1. In two
/// seconds the upper joint turns 90° to the left (around +Z), and the second animation moves the morph, which pushes
/// everything 0.4 m to +X. The texture is `uv_image`. The mesh node has a transform that must be ignored.
pub fn bending_strip(path: &Path) -> PathBuf {
    let mut g = Glb::default();
    let (mut p, mut uv, mut j, mut w, mut idx) = (vec![], vec![], vec![], vec![], vec![]);
    for i in 0..=8 {
        let y = i as f32 * 0.25;
        for x in [-0.25f32, 0.25] {
            p.extend([x, y, 0.0]);
            uv.extend([x * 2.0 + 0.5, 1.0 - y / 2.0]);
            j.extend([0u16, 1, 0, 0]);
            w.extend(if y > 1.0 { [0.0, 1.0, 0.0, 0.0] } else { [1.0, 0.0, 0.0, 0.0f32] });
        }
        if i < 8 {
            let a = i as u16 * 2;
            idx.extend([a, a + 1, a + 3, a, a + 3, a + 2]);
        }
    }
    let n = p.len() / 3;
    let (pos, tex, jo, we, ix) = (
        g.floats("VEC3", 3, &p),
        g.floats("VEC2", 2, &uv),
        g.shorts("VEC4", 4, &j),
        g.floats("VEC4", 4, &w),
        g.shorts("SCALAR", 1, &idx),
    );
    let morph = g.floats("VEC3", 3, &[0.4, 0.0, 0.0].repeat(n));
    let ibm: Vec<f32> = [Mat4::IDENTITY, Mat4::from_translation(Vec3::new(0.0, -1.0, 0.0))]
        .iter()
        .flat_map(|m| m.to_cols_array())
        .collect();
    let ibm = g.floats("MAT4", 16, &ibm);
    let times = g.floats("SCALAR", 1, &[0.0, 2.0]);
    let h = std::f32::consts::FRAC_PI_4;
    let turn = g.floats("VEC4", 4, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, h.sin(), h.cos()]);
    let weights = g.floats("SCALAR", 1, &[0.0, 1.0]);
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("t.png");
    uv_image(&png);
    let img = g.view(&std::fs::read(png).unwrap());
    for (k, v) in [
        ("scene", json!(0)),
        ("scenes", json!([{"nodes": [0, 1]}])),
        (
            "nodes",
            json!([{"mesh": 0, "skin": 0, "translation": [5, 5, 5]}, {"children": [2]}, {"translation": [0, 1, 0]}]),
        ),
        (
            "meshes",
            json!([{"weights": [0.0], "primitives": [{"attributes": {"POSITION": pos, "TEXCOORD_0": tex, "JOINTS_0": jo, "WEIGHTS_0": we}, "indices": ix, "material": 0, "targets": [{"POSITION": morph}]}]}]),
        ),
        ("skins", json!([{"joints": [1, 2], "inverseBindMatrices": ibm}])),
        ("images", json!([{"bufferView": img, "mimeType": "image/png"}])),
        ("textures", json!([{"source": 0}])),
        (
            "materials",
            json!([{"name": "tira", "doubleSided": true, "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}, "extensions": {"KHR_materials_unlit": {}}}]),
        ),
        ("extensionsUsed", json!(["KHR_materials_unlit"])),
        (
            "animations",
            json!([
                {"name": "doblar", "channels": [{"sampler": 0, "target": {"node": 2, "path": "rotation"}}], "samplers": [{"input": times, "output": turn}]},
                {"name": "empujar", "channels": [{"sampler": 0, "target": {"node": 0, "path": "weights"}}], "samplers": [{"input": times, "output": weights}]},
            ]),
        ),
    ] {
        g.root.insert(k.into(), v);
    }
    g.save(path)
}
