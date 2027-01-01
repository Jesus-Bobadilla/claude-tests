//! Files of every format, made here so that every number is known.
mod common;
use common::*;
use std::{fs, path::Path};
use ve_core::{
    glam::{Vec2, Vec3},
    *,
};
use ve_scene3d::*;

fn close(a: Vec3, b: Vec3, e: f32) -> bool {
    (a - b).length() < e
}

/// For every pixel: what the picture shows (a texture that tells its coordinates) is what the ray finds.
fn compare_pick(r: &mut SceneRenderer, v: &SceneView, label: &str) -> usize {
    let x = shoot(r, v, &mut Assets::default());
    let (mut seen, mut wrong, mut total) = (0, 0, 0);
    for y in (1..v.size.1).step_by(3) {
        for x0 in (1..v.size.0).step_by(3) {
            let q = Vec2::new(x0 as f32 + 0.5, y as f32 + 0.5);
            let c = x.at(q.x, q.y);
            if c[3] > 0.001 && c[3] < 0.999 {
                continue;
            }
            total += 1;
            match r.pick(v, q) {
                None => {
                    if c[3] > 0.0 {
                        wrong += 1;
                    }
                }
                Some(h) => {
                    seen += 1;
                    let uv = Vec2::new(ve_gpu::linear_to_srgb(c[0]), ve_gpu::linear_to_srgb(c[1])) * 255.0
                        / 256.0
                        + 0.5 / 256.0;
                    let d = (uv - h.uv.rem_euclid(Vec2::ONE)).abs();
                    // Texture filtering mixes both sides of a seam.
                    if c[3] == 0.0 || d.min(1.0 - d).max_element() > 0.03 {
                        wrong += 1;
                    }
                    assert!(
                        (world_to_pixel(v, h.position).unwrap() - q).length() < 0.05
                            && (h.normal.length() - 1.0).abs() < 1e-3
                    );
                }
            }
        }
    }
    assert!(seen > 100 && wrong * 50 <= total, "{label}: {wrong} wrong of {total}, {seen} hits");
    seen
}

#[test]
fn picking_agrees_with_the_picture_on_every_shape() {
    let dir = tempfile::tempdir().unwrap();
    uv_image(&dir.path().join("uv.png"));
    let (mut r, mut p) = (SceneRenderer::new(gpu()), Project::default());
    let img = media(&mut p, &dir.path().join("uv.png"), MediaKind::Image);
    let text = Shape::Text { text: "Rg".into(), depth: 0.3 };
    for (i, k) in [
        Shape::Cube,
        Shape::Sphere,
        Shape::Plane,
        Shape::Screen,
        Shape::Cylinder,
        Shape::Cone,
        Shape::Torus,
        text,
    ]
    .into_iter()
    .enumerate()
    {
        for mirrored in [1.0, -1.0] {
            let mut s = dark(Vec3::new(0.8, 1.6, 2.4), Vec3::ZERO);
            let m = Material { base_texture: Some(TextureRef::Image(img)), ..unlit([1.0; 4]) };
            let n = s.add(
                shape(k.clone(), m)
                    .rotated(Vec3::new(20.0, 30.0 + i as f32 * 40.0, 0.0))
                    .scaled(Vec3::new(mirrored, 1.2, 0.9)),
            );
            if matches!(k, Shape::Screen | Shape::Plane) {
                s.node_mut(n).unwrap().rotation =
                    Vec3::new(if k == Shape::Plane { 30.0 } else { -20.0 }, 10.0, 0.0).into();
            }
            compare_pick(
                &mut r,
                &SceneView::new(&p, &s, Time::ZERO, (200, 200)),
                &format!("{k:?} {mirrored}"),
            );
        }
    }
}

#[test]
fn glb_with_skin_morph_and_animations() {
    let dir = tempfile::tempdir().unwrap();
    let file = bending_strip(&dir.path().join("tira.glb"));
    let (mut r, mut p) = (SceneRenderer::new(gpu()), Project::default());
    let info = r.model_info(&file).unwrap();
    assert!(close(info.size, Vec3::new(0.5, 2.0, 0.0), 1e-5), "{}", info.size);
    assert_eq!((info.triangles, info.has_uv, info.materials.len()), (16, true, 1));
    assert_eq!(
        info.animations,
        [("doblar".into(), Time::from_secs(2.0)), ("empujar".into(), Time::from_secs(2.0))]
    );
    assert!(
        info.materials[0].unlit
            && info.materials[0].double_sided
            && info.materials[0].name == "tira"
            && info.warnings.is_empty(),
        "{info:?}"
    );
    assert_eq!(info.materials[0].base_texture, Some(TextureRef::Embedded(0)));

    let id = media(&mut p, &file, MediaKind::Model);
    let mut s = dark(Vec3::new(0.0, 1.0, 6.0), Vec3::new(0.0, 1.0, 0.0));
    let n = s.add(model(id).at(Vec3::new(0.5, 0.0, 0.0)));
    let set = |s: &mut Scene3D, a: Option<ModelAnimation>| {
        if let NodeKind::Model(m) = &mut s.node_mut(n).unwrap().kind {
            m.animation = a;
        }
    };
    let size = (300, 300);
    // At rest: straight up. The mesh node's own place is ignored, as the format says for skins.
    let h = {
        let v = SceneView::new(&p, &s, Time::ZERO, size);
        compare_pick(&mut r, &v, "rest");
        r.pick(&v, world_to_pixel(&v, Vec3::new(0.5, 1.9, 0.0)).unwrap()).unwrap()
    };
    assert!(
        close(h.position, Vec3::new(0.5, 1.9, 0.0), 1e-3)
            && (h.uv - Vec2::new(0.5, 0.05)).length() < 1e-3
            && h.node == n,
        "{h:?}"
    );

    // The upper half turned `deg` around the joint at y = 1. A vertex at (x, 1 + h) goes to (x·cos - h·sin, 1 + x·sin + h·cos).
    let bent = |deg: f32, x: f32, h: f32| {
        let (s, c) = deg.to_radians().sin_cos();
        Vec3::new(0.5 + x * c - h * s, 1.0 + x * s + h * c, 0.0)
    };
    for (speed, offset, looped, t, deg) in [
        (1.0, 0.0, true, 1.0, 45.0),
        (1.0, 0.0, false, 9.0, 90.0),
        (2.0, 0.5, true, 2.0, 22.5),
        (1.0, 0.0, true, 3.0, 45.0),
    ] {
        set(&mut s, Some(ModelAnimation { index: 0, speed, offset: Time::from_secs(offset), looped }));
        let v = SceneView::new(&p, &s, Time::from_secs(t), size);
        compare_pick(&mut r, &v, "bent");
        for (x, h) in [(0.0, 0.5), (0.2, 0.9), (-0.2, 0.9)] {
            let q = bent(deg, x, h);
            let hit = r.pick(&v, world_to_pixel(&v, q).unwrap()).unwrap();
            assert!(close(hit.position, q, 2e-3), "{deg}: {} {q}", hit.position);
            assert!(
                (hit.uv - Vec2::new(x * 2.0 + 0.5, 1.0 - (1.0 + h) / 2.0)).length() < 2e-3,
                "{deg}: {}",
                hit.uv
            );
        }
        // And nothing where the top used to be.
        assert!(
            r.pick(&v, world_to_pixel(&v, Vec3::new(0.5, 1.9, 0.0)).unwrap())
                .is_none_or(|h| deg < 30.0 || h.position.y < 1.7)
        );
        let b = r.bounds(&p, &s, Some(n), Time::from_secs(t));
        for (x, h) in [(0.25, 1.0), (-0.25, 1.0)] {
            let q = bent(deg, x, h);
            assert!(q.cmpge(b.min - 1e-3).all() && q.cmple(b.max + 1e-3).all());
        }
    }
    // Morph: half way, 0.2 m to the right.
    set(&mut s, Some(ModelAnimation { index: 1, speed: 1.0, offset: Time::ZERO, looped: false }));
    let v = SceneView::new(&p, &s, Time::from_secs(1.0), size);
    compare_pick(&mut r, &v, "morph");
    let hit = r.pick(&v, world_to_pixel(&v, Vec3::new(0.7, 0.5, 0.0)).unwrap()).unwrap();
    assert!((hit.uv - Vec2::new(0.5, 0.75)).length() < 1e-3, "{hit:?}");

    // The mesh to paint on does not move, and the triangle of a hit belongs to it.
    let m = r.paint_mesh(&p, &s, n, 0).unwrap();
    assert!(
        close(m.to_world.w_axis.truncate(), Vec3::new(0.5, 0.0, 0.0), 1e-6)
            && m.positions.iter().any(|q| close(*q, Vec3::new(0.25, 2.0, 0.0), 1e-5))
    );
    let t: Vec<Vec2> = (0..3).map(|k| m.uvs[m.indices[hit.triangle * 3 + k] as usize]).collect();
    assert!(
        hit.uv.y >= t.iter().map(|u| u.y).fold(1.0, f32::min) - 1e-3
            && hit.uv.y <= t.iter().map(|u| u.y).fold(0.0, f32::max) + 1e-3
    );
    assert!(r.paint_mesh(&p, &s, n, 1).is_none());
}

/// Two quads side by side: one with a cut-out texture and another half transparent, both with vertex colours.
#[test]
fn glb_alpha_modes_vertex_colours_and_separate_files() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    image::RgbaImage::from_fn(64, 64, |x, _| image::Rgba([255, 255, 255, if x < 32 { 255 } else { 0 }]))
        .save(d.join("con espacio.png"))
        .unwrap();
    let mut g = Glb::default();
    let quad = |x: f32| [x, -1.0, 0.0, x + 1.0, -1.0, 0.0, x + 1.0, 1.0, 0.0, x, 1.0, 0.0];
    let (a, b) = (g.floats("VEC3", 3, &quad(-1.0)), g.floats("VEC3", 3, &quad(0.0)));
    let uv = g.floats("VEC2", 2, &[0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0]);
    let col = g.floats("VEC3", 3, &[0.5, 1.0, 0.0].repeat(4));
    let idx = g.shorts("SCALAR", 1, &[0, 1, 2, 0, 2, 3]);
    use serde_json::json;
    for (k, v) in [
        ("scenes", json!([{"nodes": [0]}])),
        ("nodes", json!([{"mesh": 0, "scale": [1, 1, 1]}])),
        ("images", json!([{"uri": "con%20espacio.png"}])),
        ("textures", json!([{"source": 0}])),
        (
            "materials",
            json!([
            {"alphaMode": "MASK", "alphaCutoff": 0.4, "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}, "extensions": {"KHR_materials_unlit": {}}},
            {"alphaMode": "BLEND", "pbrMetallicRoughness": {"baseColorFactor": [1, 1, 1, 0.5], "baseColorTexture": {"index": 0, "extensions": {"KHR_texture_transform": {"scale": [0.25, 1.0], "offset": [0.1, 0.0]}}}}, "extensions": {"KHR_materials_unlit": {}}}]),
        ),
        (
            "extensionsUsed",
            json!(["KHR_materials_unlit", "KHR_texture_transform", "KHR_materials_clearcoat"]),
        ),
        (
            "meshes",
            json!([{"primitives": [
            {"attributes": {"POSITION": a, "TEXCOORD_0": uv, "COLOR_0": col}, "indices": idx, "material": 0},
            {"attributes": {"POSITION": b, "TEXCOORD_0": uv, "COLOR_0": col}, "indices": idx, "material": 1}]}]),
        ),
    ] {
        g.root.insert(k.into(), v);
    }
    let file = g.save(&d.join("a.glb"));
    let (mut r, mut p) = (SceneRenderer::new(gpu()), Project::default());
    assert_eq!(r.model_info(&file).unwrap().warnings, ["Se ignora la extensión KHR_materials_clearcoat."]);
    let id = media(&mut p, &file, MediaKind::Model);
    let mut s = dark(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO);
    let n = s.add(model(id));
    let v = SceneView::new(&p, &s, Time::ZERO, (200, 200));
    let x = shoot(&mut r, &v, &mut Assets::default());
    let at = |x0: f32| {
        let q = world_to_pixel(&v, Vec3::new(x0, 0.2, 0.0)).unwrap();
        x.at(q.x, q.y)
    };
    let is = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 3e-3);
    assert!(is(at(-0.75), [0.5, 1.0, 0.0, 1.0]), "{:?}", at(-0.75));
    assert_eq!(at(-0.25), [0.0; 4]);
    // The transform keeps the second quad in the opaque half of the picture.
    assert!(
        is(at(0.3), [0.25, 0.5, 0.0, 0.5]) && is(at(0.9), [0.25, 0.5, 0.0, 0.5]),
        "{:?} {:?}",
        at(0.3),
        at(0.9)
    );
    // Replacing a material from the project.
    let q = world_to_pixel(&v, Vec3::new(0.3, 0.2, 0.0)).unwrap();
    if let NodeKind::Model(m) = &mut s.node_mut(n).unwrap().kind {
        m.materials.insert(1, Material { double_sided: true, ..unlit([1.0, 1.0, 1.0, 1.0]) });
    }
    let y = shoot(&mut r, &SceneView::new(&p, &s, Time::ZERO, (200, 200)), &mut Assets::default());
    assert!(is(y.at(q.x, q.y), [0.5, 1.0, 0.0, 1.0]), "{:?}", y.at(q.x, q.y));
}

#[test]
fn obj_with_materials() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::create_dir(d.join("textures")).unwrap();
    image::RgbaImage::from_fn(8, 8, |_, y| {
        image::Rgba(if y < 4 { [255, 0, 0, 255] } else { [0, 0, 255, 255] })
    })
    .save(d.join("textures/Madera.PNG"))
    .unwrap();
    fs::write(
        d.join("m.mtl"),
        "newmtl foto\nKd 1 1 1\nmap_Kd C:\\cosas\\madera.png\nNs 98\nnewmtl vidrio\nKd 0.2 0.4 0.6\nd 0.3\n",
    )
    .unwrap();
    // Two metre square facing +Z, and a triangle behind.
    fs::write(d.join("m.obj"), "mtllib m.mtl\nv -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nusemtl foto\nf 1/1 2/2 3/3 4/4\nusemtl vidrio\nf 1/1 2/2 3/3\n").unwrap();
    let (mut r, mut p) = (SceneRenderer::new(gpu()), Project::default());
    let i = r.model_info(&d.join("m.obj")).unwrap();
    assert_eq!((i.size, i.triangles, i.materials.len(), i.has_uv), (Vec3::new(2.0, 2.0, 0.0), 3, 2, true));
    assert!(
        (i.materials[0].roughness.base - 0.02f32.powf(0.25)).abs() < 1e-4
            && i.materials[1].base_color.base == [0.2, 0.4, 0.6, 0.3]
    );
    let id = media(&mut p, &d.join("m.obj"), MediaKind::Model);
    let mut s = dark(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO);
    let mut m = model(id);
    // The first material without light, to read the picture; the second out of the way.
    let (a, b) = (Material { unlit: true, ..i.materials[0].clone() }, unlit([0.0; 4]));
    if let NodeKind::Model(m) = &mut m.kind {
        m.materials = [(0, a), (1, b)].into();
    }
    s.add(m);
    let x = shoot(&mut r, &SceneView::new(&p, &s, Time::ZERO, (100, 100)), &mut Assets::default());
    assert!(
        x.at(40.0, 35.0)[0] > 0.99 && x.at(40.0, 65.0)[2] > 0.99,
        "{:?} {:?}",
        x.at(40.0, 35.0),
        x.at(40.0, 65.0)
    );
}

/// A text FBX in centimetres with Z up: a box 100 × 50 × 200 with its base on the floor, and a parent 1 m to the right
/// that turns half a circle around the vertical in one second.
fn fbx(path: &Path) {
    let v: Vec<String> =
        [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0), (0, 0, 1), (1, 0, 1), (1, 1, 1), (0, 1, 1)]
            .iter()
            .map(|(x, y, z)| format!("{},{},{}", x * 100 - 50, y * 50 - 25, z * 200))
            .collect();
    let (half, t) = (46_186_158_000i64 / 2, "46186158000");
    fs::write(
        path,
        format!(
            r#"; FBX 7.4.0 project file
FBXHeaderExtension: {{ FBXHeaderVersion: 1003
 FBXVersion: 7400 }}
GlobalSettings: {{ Version: 1000
 Properties70: {{
  P: "UpAxis", "int", "Integer", "",2
  P: "UpAxisSign", "int", "Integer", "",1
  P: "FrontAxis", "int", "Integer", "",1
  P: "FrontAxisSign", "int", "Integer", "",-1
  P: "CoordAxis", "int", "Integer", "",0
  P: "CoordAxisSign", "int", "Integer", "",1
  P: "UnitScaleFactor", "double", "Number", "",1
 }} }}
Objects: {{
 Geometry: 100, "Geometry::caja", "Mesh" {{
  Vertices: *24 {{ a: {} }}
  PolygonVertexIndex: *24 {{ a: 0,3,2,-2,4,5,6,-8,0,1,5,-5,1,2,6,-6,2,3,7,-7,3,0,4,-8 }}
  GeometryVersion: 124
  LayerElementMaterial: 0 {{ Version: 101
   MappingInformationType: "AllSame"
   ReferenceInformationType: "IndexToDirect"
   Materials: *1 {{ a: 0 }} }}
  Layer: 0 {{ Version: 100
   LayerElement: {{ Type: "LayerElementMaterial"
    TypedIndex: 0 }} }} }}
 Model: 200, "Model::padre", "Null" {{ Version: 232
  Properties70: {{ P: "Lcl Translation", "Lcl Translation", "", "A",100,0,0 }} }}
 Model: 201, "Model::caja", "Mesh" {{ Version: 232 }}
 Material: 300, "Material::pintura", "" {{ Version: 102
  ShadingModel: "phong"
  Properties70: {{ P: "DiffuseColor", "Color", "", "A",1,0,0 }} }}
 AnimationStack: 400, "AnimStack::girar", "" {{ Properties70: {{
  P: "LocalStop", "KTime", "Time", "",{t}
  P: "ReferenceStop", "KTime", "Time", "",{t} }} }}
 AnimationLayer: 401, "AnimLayer::capa", "" {{ }}
 AnimationCurveNode: 402, "AnimCurveNode::R", "" {{ Properties70: {{
  P: "d|X", "Number", "", "A",0
  P: "d|Y", "Number", "", "A",0
  P: "d|Z", "Number", "", "A",0 }} }}
 AnimationCurve: 403, "AnimCurve::", "" {{ Default: 0
  KeyVer: 4008
  KeyTime: *3 {{ a: 0,{half},{t} }}
  KeyValueFloat: *3 {{ a: 0,90,180 }}
  KeyAttrFlags: *1 {{ a: 4 }}
  KeyAttrDataFloat: *4 {{ a: 0,0,0,0 }}
  KeyAttrRefCount: *1 {{ a: 3 }} }}
}}
Connections: {{
 C: "OO",200,0
 C: "OO",201,200
 C: "OO",100,201
 C: "OO",300,201
 C: "OO",401,400
 C: "OO",402,401
 C: "OP",402,200, "Lcl Rotation"
 C: "OP",403,402, "d|Z"
}}
"#,
            v.join(",")
        ),
    )
    .unwrap();
}

#[test]
fn fbx_axes_units_and_animation() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("caja.fbx");
    fbx(&file);
    let (mut r, mut p) = (SceneRenderer::new(gpu()), Project::default());
    let i = r.model_info(&file).unwrap();
    assert!(close(i.size, Vec3::new(1.0, 2.0, 0.5), 1e-3), "{}", i.size);
    assert_eq!((i.triangles, i.animations.len(), i.has_uv), (12, 1, false));
    assert!(
        (i.animations[0].1.secs() - 1.0).abs() < 1e-3 && i.animations[0].0 == "girar",
        "{:?}",
        i.animations
    );
    assert!(
        i.materials[0].name == "pintura"
            && i.materials[0].base_color.base[0] > 0.99
            && i.materials[0].base_color.base[1] < 0.01
    );
    let id = media(&mut p, &file, MediaKind::Model);
    let mut s = dark(Vec3::new(0.0, 1.0, 9.0), Vec3::new(0.0, 1.0, 0.0));
    let n = s.add(model(id));
    let b = r.bounds(&p, &s, Some(n), Time::ZERO);
    assert!(
        close(b.min, Vec3::new(0.5, 0.0, -0.25), 1e-3) && close(b.max, Vec3::new(1.5, 2.0, 0.25), 1e-3),
        "{b:?}"
    );
    if let NodeKind::Model(m) = &mut s.node_mut(n).unwrap().kind {
        m.animation = Some(ModelAnimation { index: 0, speed: 1.0, offset: Time::ZERO, looped: false });
    }
    // A quarter turn: long side towards the viewer.
    let b = r.bounds(&p, &s, Some(n), Time::from_secs(0.5));
    assert!(
        close(b.min, Vec3::new(0.75, 0.0, -0.5), 2e-3) && close(b.max, Vec3::new(1.25, 2.0, 0.5), 2e-3),
        "{b:?}"
    );
}

#[test]
fn broken_files_give_an_error_in_spanish() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let good = fs::read(bending_strip(&d.join("ok.glb"))).unwrap();
    let mut r = SceneRenderer::new(gpu());
    let mut fails = |name: &str, data: &[u8]| {
        let f = d.join(name);
        fs::write(&f, data).unwrap();
        let e = format!("{:#}", r.model_info(&f).err().unwrap_or_else(|| panic!("{name} was accepted")));
        assert!(e.starts_with("no se pudo abrir el modelo") || e.contains("no tiene ninguna malla"), "{e}");
        e
    };
    fails("basura.glb", b"esto no es un modelo");
    fails("vacio.gltf", b"");
    fails("basura.fbx", &[7; 300]);
    fails("basura.obj", b"v 1 2\nf 1 2 x\n");
    fails("nada.obj", b"# nada\n");
    fails("foto.txt", b"");
    for cut in [30, 200, good.len() / 2, good.len() - 400] {
        fails("cortado.glb", &good[..cut]);
    }
    // Same length, wrong insides: an accessor that reads outside of the data.
    let text = String::from_utf8_lossy(&good[20..]).into_owned();
    let at = text.find("\"count\":18").unwrap() + 20;
    let mut bad = good.clone();
    bad[at + 8..at + 10].copy_from_slice(b"99");
    fails("indices.glb", &bad);
    let e = fails("draco.gltf", br#"{"asset":{"version":"2.0"},"extensionsUsed":["KHR_draco_mesh_compression"],"extensionsRequired":["KHR_draco_mesh_compression"]}"#);
    assert!(e.contains("comprimida"), "{e}");
    assert!(r.model_info(Path::new("/no/existe.glb")).is_err());
    // A scene with a broken model is still drawn.
    let mut p = Project::default();
    let id = media(&mut p, &d.join("basura.glb"), MediaKind::Model);
    let mut s = dark(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO);
    s.add(model(id));
    s.add(shape(Shape::Cube, unlit([1.0; 4])));
    assert!(
        shoot(&mut r, &SceneView::new(&p, &s, Time::ZERO, (32, 32)), &mut Assets::default()).at(16.0, 16.0)
            [3]
            > 0.99
    );
}

/// A file that changes on disk is read again.
#[test]
fn changed_files_are_read_again() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("a.obj");
    let mut r = SceneRenderer::new(gpu());
    let size = |r: &mut SceneRenderer| r.model_info(&f).unwrap().size.x;
    fs::write(&f, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    assert_eq!(size(&mut r), 1.0);
    fs::write(&f, "v 0 0 0\nv 3 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    fs::File::options()
        .write(true)
        .open(&f)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5))
        .unwrap();
    assert_eq!(size(&mut r), 3.0);
}

/// The example of KHR_texture_transform (lower left quarter of the picture, turned), a sparse accessor, and curves that
/// jump or bend.
#[test]
fn glb_texture_transform_sparse_data_and_curves() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    uv_image(&dir.path().join("t.png"));
    let mut g = Glb::default();
    let pos = g.floats("VEC3", 3, &[-1.0, -1.0, 0.0, 1.0, -1.0, 0.0, 1.0, 1.0, 0.0, -1.0, 0.0, 0.0]);
    // The last corner is corrected by the sparse part: it goes up to y = 1.
    let (at, val) = (
        g.view(&[3, 0]),
        g.view(&[-1.0f32, 1.0, 0.0].iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<_>>()),
    );
    g.accessors[pos]["sparse"] = json!({"count": 1, "indices": {"bufferView": at, "componentType": 5123}, "values": {"bufferView": val}});
    g.accessors[pos]["max"] = json!([1, 1, 0]);
    let uv = g.floats("VEC2", 2, &[0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0]);
    let idx = g.shorts("SCALAR", 1, &[0, 1, 2, 0, 2, 3]);
    let times = g.floats("SCALAR", 1, &[0.0, 1.0, 2.0]);
    let jump = g.floats("VEC3", 3, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 3.0, 0.0, 0.0]);
    let times2 = g.floats("SCALAR", 1, &[0.0, 2.0]);
    // In tangent, value, out tangent. Starts at 0 with a slope of 3 per second and arrives at 1 flat.
    let bend = g.floats(
        "VEC3",
        3,
        &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
    );
    for (k, v) in [
        ("scenes", json!([{"nodes": [1]}])),
        ("nodes", json!([{"mesh": 0}, {"children": [0]}])),
        ("images", json!([{"uri": "t.png"}])),
        ("textures", json!([{"source": 0}])),
        (
            "materials",
            json!([{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0, "extensions": {"KHR_texture_transform": {"offset": [0, 1], "rotation": std::f32::consts::FRAC_PI_2, "scale": [0.5, 0.5]}}}}, "extensions": {"KHR_materials_unlit": {}}}]),
        ),
        ("extensionsUsed", json!(["KHR_materials_unlit", "KHR_texture_transform"])),
        (
            "meshes",
            json!([{"primitives": [{"attributes": {"POSITION": pos, "TEXCOORD_0": uv}, "indices": idx, "material": 0}]}]),
        ),
        (
            "animations",
            json!([{"channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}, {"sampler": 1, "target": {"node": 1, "path": "translation"}}],
            "samplers": [{"input": times, "output": jump, "interpolation": "STEP"}, {"input": times2, "output": bend, "interpolation": "CUBICSPLINE"}]}]),
        ),
    ] {
        g.root.insert(k.into(), v);
    }
    let file = g.save(&dir.path().join("a.glb"));
    let (mut r, mut p) = (SceneRenderer::new(gpu()), Project::default());
    assert_eq!(r.model_info(&file).unwrap().size, Vec3::new(2.0, 2.0, 0.0));
    let id = media(&mut p, &file, MediaKind::Model);
    let mut s = dark(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO);
    let n = s.add(model(id));
    let v = SceneView::new(&p, &s, Time::ZERO, (200, 200));
    let x = shoot(&mut r, &v, &mut Assets::default());
    for (a, b) in [(0.1f32, 0.2f32), (0.9, 0.3), (0.5, 0.8)] {
        let q = world_to_pixel(&v, Vec3::new(a * 2.0 - 1.0, 1.0 - b * 2.0, 0.0)).unwrap();
        let c = x.at(q.x, q.y);
        // A quarter turn: along v first, then up from the bottom.
        let (u2, v2) = (0.5 * b, 1.0 - 0.5 * a);
        let got = Vec2::new(ve_gpu::linear_to_srgb(c[0]), ve_gpu::linear_to_srgb(c[1])) * 255.0 / 256.0
            + 0.5 / 256.0;
        assert!((got - Vec2::new(u2, v2)).length() < 0.01, "({a}, {b}): {got} instead of ({u2}, {v2})");
    }
    if let NodeKind::Model(m) = &mut s.node_mut(n).unwrap().kind {
        m.animation = Some(ModelAnimation { index: 0, speed: 1.0, offset: Time::ZERO, looped: false });
    }
    // With k from 0 to 1, a tangent of 3 per second lasts 2 s: 6·(k³ - 2k² + k) + 3k² - 2k³.
    let bend = |k: f32| 6.0 * (k.powi(3) - 2.0 * k * k + k) + 3.0 * k * k - 2.0 * k.powi(3);
    for (t, x) in [(0.5, 0.0), (1.0, 1.0), (1.9, 1.0), (5.0, 3.0)] {
        let (c, want) = (
            r.bounds(&p, &s, Some(n), Time::from_secs(t)).center(),
            Vec3::new(x, bend((t as f32 / 2.0).min(1.0)), 0.0),
        );
        assert!(close(c, want, 2e-3), "{t}: {c} instead of {want}");
    }
}
