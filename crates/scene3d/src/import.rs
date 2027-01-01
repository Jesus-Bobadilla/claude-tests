//! Reading glTF/GLB, OBJ and FBX into a [`Model`]. Sizes are the real ones of the file, in metres.
use crate::model::*;
use anyhow::{Context, Result, anyhow, bail};
use glam::{Mat4, Quat, Vec3};
use image::{DynamicImage, RgbaImage};
use std::{
    collections::HashMap,
    path::{Path as FsPath, PathBuf},
    sync::Arc,
};
use ve_core::{Material, TextureRef, Time};
use ve_gpu::linear_to_srgb;

/// Angle under which faces without normals look like one curved surface.
const CREASE: f32 = 40.0;

/// Reads a model file. Errors are in Spanish.
pub fn load(path: &FsPath) -> Result<Model> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let ext = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    // The format crates may still panic on files crafted or cut in unlucky places.
    let read = std::panic::catch_unwind(|| match ext.as_str() {
        "gltf" | "glb" => gltf_file(path),
        "obj" => obj_file(path),
        "fbx" => fbx_file(path),
        _ => bail!("formato 3D no compatible: usa glTF, GLB, OBJ o FBX"),
    });
    let mut m = read
        .unwrap_or_else(|_| Err(anyhow!("el archivo está dañado")))
        .with_context(|| format!("no se pudo abrir el modelo {name}"))?;
    if m.0.parts.is_empty() {
        bail!("el modelo {name} no tiene ninguna malla");
    }
    describe(&mut m.0, m.1);
    Ok(m.0)
}

fn describe(m: &mut Model, mut warnings: Vec<String>) {
    let pose = m.pose(None);
    let mut b = Aabb::EMPTY;
    let (mut triangles, mut has_uv) = (0, true);
    for p in &m.parts {
        let j = m.joint_matrices(p, &pose);
        b = b.union(m.part_bounds(p, &pose, j.as_deref()));
        let prim = &m.prims[p.prim];
        triangles += prim.indices.len() / 3;
        has_uv &= prim.verts.iter().any(|v| v.uv != prim.verts[0].uv);
    }
    if !has_uv {
        warnings.push("Hay partes sin coordenadas de textura: no se pueden pintar.".into());
    }
    warnings.dedup();
    m.info = Arc::new(ModelInfo {
        materials: m.materials.iter().map(|x| x.mat.clone()).collect(),
        animations: m
            .animations
            .iter()
            .map(|a| (a.name.clone(), Time::from_secs(a.duration as f64)))
            .collect(),
        size: b.size(),
        triangles,
        has_uv,
        warnings,
    });
}

fn srgb3(c: [f32; 3]) -> [f32; 3] {
    c.map(linear_to_srgb)
}

/// Keeps the four strongest influences, adding up to one.
fn strongest(mut w: Vec<(u16, f32)>) -> ([u16; 4], [f32; 4]) {
    w.retain(|x| x.1 > 0.0);
    w.sort_by(|a, b| b.1.total_cmp(&a.1));
    w.truncate(4);
    let sum: f32 = w.iter().map(|x| x.1).sum();
    if sum <= 0.0 {
        return ([0; 4], [1.0, 0.0, 0.0, 0.0]);
    }
    let at = |i: usize| w.get(i).copied().unwrap_or((0, 0.0));
    (std::array::from_fn(|i| at(i).0), std::array::from_fn(|i| at(i).1 / sum))
}

// ---------------------------------------------------------------- glTF

type Loaded = (Model, Vec<String>);

const KNOWN: [&str; 7] = [
    "KHR_materials_unlit",
    "KHR_materials_emissive_strength",
    "KHR_texture_transform",
    "KHR_lights_punctual",
    "KHR_mesh_quantization",
    "KHR_materials_ior",
    "KHR_materials_specular",
];

fn gltf_file(path: &FsPath) -> Result<Loaded> {
    use gltf::animation::{Interpolation, util::ReadOutputs};
    let bytes = std::fs::read(path).context("no se puede leer")?;
    let g = gltf::Gltf::from_slice_without_validation(&bytes).context("no es un glTF válido")?;
    let (doc, blob) = (g.document, g.blob);
    for e in doc.extensions_required() {
        match e {
            "KHR_draco_mesh_compression" | "EXT_meshopt_compression" | "KHR_meshopt_compression" => {
                bail!("la malla está comprimida ({e}). Expórtala sin compresión")
            }
            "KHR_texture_basisu" => bail!("las texturas están en formato KTX2. Expórtalas como PNG o JPEG"),
            _ => {}
        }
    }
    let doc = gltf::Document::from_json(doc.into_json()).context("no es un glTF válido")?;
    let dir = path.parent();
    let buffers = gltf::import_buffers(&doc, dir, blob)
        .context("falta un archivo de datos (.bin) o está incompleto")?;
    let mut warn: Vec<String> = doc
        .extensions_used()
        .filter(|e| !KNOWN.contains(e))
        .map(|e| format!("Se ignora la extensión {e}."))
        .collect();
    let mut m = Model::default();
    for i in doc.images() {
        m.images.push(match i.source() {
            gltf::image::Source::View { view, .. } => {
                let b = buffers
                    .get(view.buffer().index())
                    .and_then(|b| b.get(view.offset()..view.offset() + view.length()))
                    .context("imagen fuera de los datos")?;
                ImageSource::Bytes(b.into())
            }
            gltf::image::Source::Uri { uri, .. } if uri.starts_with("data:") => ImageSource::Bytes(
                gltf::buffer::Data::from_source(gltf::buffer::Source::Uri(uri), dir)
                    .context("imagen incrustada dañada")?
                    .0
                    .into(),
            ),
            gltf::image::Source::Uri { uri, .. } => {
                ImageSource::File(find_texture(path, &percent_decode(uri)))
            }
        });
    }
    m.materials = doc.materials().map(gltf_material).collect();
    let default_material = m.materials.len();

    // Parents first. Nodes reached twice would be a broken file.
    let mut order: Vec<(gltf::Node, Option<usize>)> = vec![];
    let mut at: HashMap<usize, usize> = HashMap::new();
    let has_parent: std::collections::HashSet<usize> =
        doc.nodes().flat_map(|n| n.children().map(|c| c.index()).collect::<Vec<_>>()).collect();
    let mut stack: Vec<_> =
        doc.nodes().filter(|n| !has_parent.contains(&n.index())).map(|n| (n, None)).collect();
    while let Some((n, parent)) = stack.pop() {
        if at.contains_key(&n.index()) {
            continue;
        }
        let me = order.len();
        at.insert(n.index(), me);
        for c in n.children() {
            stack.push((c, Some(me)));
        }
        order.push((n, parent));
    }
    // Only what hangs from the scene is drawn.
    let mut shown = vec![false; order.len()];
    if let Some(s) = doc.default_scene().or_else(|| doc.scenes().next()) {
        for n in s.nodes() {
            if let Some(i) = at.get(&n.index()) {
                shown[*i] = true;
            }
        }
    } else {
        shown.fill(true);
    }

    let mut prims: HashMap<(usize, bool), Vec<usize>> = HashMap::new();
    for (i, (n, parent)) in order.iter().enumerate() {
        if parent.is_some_and(|p| shown[p]) {
            shown[i] = true;
        }
        let (t, r, s) = n.transform().decomposed();
        let targets =
            n.mesh().and_then(|x| x.primitives().next().map(|p| p.morph_targets().count())).unwrap_or(0);
        let mut weights = n
            .weights()
            .or_else(|| n.mesh().and_then(|x| x.weights()))
            .map(<[f32]>::to_vec)
            .unwrap_or_default();
        weights.resize(targets, 0.0);
        m.nodes.push(ModelTreeNode {
            parent: *parent,
            t: t.into(),
            r: Quat::from_array(r).normalize(),
            s: s.into(),
            weights,
        });
        let (Some(mesh), true) = (n.mesh(), shown[i]) else { continue };
        let skin = n.skin().map(|s| s.index());
        let list = match prims.get(&(mesh.index(), skin.is_some())) {
            Some(l) => l.clone(),
            None => {
                let mut l = vec![];
                for p in mesh.primitives() {
                    if let Some(x) = gltf_primitive(
                        &p,
                        &buffers,
                        &m.materials,
                        default_material,
                        skin.is_some(),
                        &mut warn,
                    )? {
                        m.prims.push(x);
                        l.push(m.prims.len() - 1);
                    }
                }
                prims.insert((mesh.index(), skin.is_some()), l.clone());
                l
            }
        };
        m.parts.extend(list.into_iter().map(|prim| Part { node: i, prim, skin }));
    }
    if m.prims.iter().any(|p| p.material == default_material) {
        // What the format says for meshes without a material.
        m.materials.push(FileMaterial::new(Material {
            name: "Sin material".into(),
            base_color: [1.0; 4].into(),
            metallic: 1.0.into(),
            roughness: 1.0.into(),
            ..Default::default()
        }));
    }
    for s in doc.skins() {
        let joints: Vec<usize> = s.joints().filter_map(|j| at.get(&j.index()).copied()).collect();
        let mut inverse_bind: Vec<Mat4> = s
            .reader(|b| buffers.get(b.index()).map(|d| &d[..]))
            .read_inverse_bind_matrices()
            .map(|i| i.map(|x| Mat4::from_cols_array_2d(&x)).collect())
            .unwrap_or_default();
        inverse_bind.resize(joints.len(), Mat4::IDENTITY);
        m.skins.push(Skin { joints, inverse_bind });
    }
    for (i, a) in doc.animations().enumerate() {
        let mut channels = vec![];
        for c in a.channels() {
            let (Some(&node), rd) =
                (at.get(&c.target().node().index()), c.reader(|b| buffers.get(b.index()).map(|d| &d[..])))
            else {
                continue;
            };
            let (Some(times), Some(out)) = (rd.read_inputs(), rd.read_outputs()) else { continue };
            let (path, values): (_, Vec<f32>) = match out {
                ReadOutputs::Translations(v) => (Path::Translation, v.flatten().collect()),
                ReadOutputs::Scales(v) => (Path::Scale, v.flatten().collect()),
                ReadOutputs::Rotations(v) => (Path::Rotation, v.into_f32().flatten().collect()),
                ReadOutputs::MorphTargetWeights(v) => (Path::Weights, v.into_f32().collect()),
            };
            let curve = match c.sampler().interpolation() {
                Interpolation::Step => Curve::Step,
                Interpolation::Linear => Curve::Linear,
                Interpolation::CubicSpline => Curve::Cubic,
            };
            let times: Vec<f32> = times.collect();
            if !times.is_empty() && times.is_sorted() {
                channels.push(Channel { node, path, curve, times, values });
            }
        }
        let duration = channels.iter().filter_map(|c| c.times.last().copied()).fold(0.0, f32::max);
        m.animations.push(FileAnimation {
            name: a.name().map_or_else(|| format!("Animación {}", i + 1), Into::into),
            duration,
            channels,
        });
    }
    Ok((m, warn))
}

fn gltf_material(g: gltf::Material) -> FileMaterial {
    let p = g.pbr_metallic_roughness();
    let [r, gr, b, a] = p.base_color_factor();
    let mut f = FileMaterial::new(Material {
        name: g.name().map_or_else(|| format!("Material {}", g.index().unwrap_or(0) + 1), Into::into),
        base_color: {
            let [r, g, b] = srgb3([r, gr, b]);
            [r, g, b, a]
        }
        .into(),
        metallic: p.metallic_factor().into(),
        roughness: p.roughness_factor().into(),
        emissive: srgb3(g.emissive_factor()).into(),
        emissive_strength: g.emissive_strength().unwrap_or(1.0).into(),
        unlit: g.unlit(),
        double_sided: g.double_sided(),
        ..Default::default()
    });
    fn slot(t: &gltf::Texture, set: u32, x: Option<gltf::texture::TextureTransform>) -> Slot {
        use gltf::texture::WrappingMode as W;
        let w = |w| match w {
            W::ClampToEdge => wgpu::AddressMode::ClampToEdge,
            W::MirroredRepeat => wgpu::AddressMode::MirrorRepeat,
            W::Repeat => wgpu::AddressMode::Repeat,
        };
        let mut s = Slot {
            uv_set: set,
            wrap: [w(t.sampler().wrap_s()), w(t.sampler().wrap_t())],
            ..Default::default()
        };
        if let Some(x) = x {
            let ((sn, c), [sx, sy], [ox, oy]) = (x.rotation().sin_cos(), x.scale(), x.offset());
            s.xf = [c * sx, sn * sy, ox, -sn * sx, c * sy, oy];
            s.uv_set = x.tex_coord().unwrap_or(set);
        }
        s
    }
    let mut info = |i: usize, t: gltf::texture::Info| {
        f.slots[i] = slot(&t.texture(), t.tex_coord(), t.texture_transform());
        Some(TextureRef::Embedded(t.texture().source().index()))
    };
    f.mat.base_texture = p.base_color_texture().and_then(|t| info(BASE, t));
    f.mat.metal_rough_texture = p.metallic_roughness_texture().and_then(|t| info(METAL_ROUGH, t));
    f.mat.emissive_texture = g.emissive_texture().and_then(|t| info(EMISSIVE, t));
    if let Some(t) = g.normal_texture() {
        f.slots[NORMAL] = slot(&t.texture(), t.tex_coord(), None);
        f.normal_scale = t.scale();
        f.mat.normal_texture = Some(TextureRef::Embedded(t.texture().source().index()));
    }
    if let Some(t) = g.occlusion_texture() {
        f.slots[OCCLUSION] = slot(&t.texture(), t.tex_coord(), None);
        f.occlusion_strength = t.strength();
        f.occlusion = Some(t.texture().source().index());
    }
    // These two have no transform in the crate; in practice it is always the one of the base colour.
    for (i, on) in [(NORMAL, g.normal_texture().is_some()), (OCCLUSION, f.occlusion.is_some())] {
        if on && f.slots[i].uv_set == f.slots[BASE].uv_set {
            f.slots[i].xf = f.slots[BASE].xf;
        }
    }
    f.alpha = match g.alpha_mode() {
        gltf::material::AlphaMode::Opaque => Alpha::Opaque,
        gltf::material::AlphaMode::Mask => Alpha::Mask,
        gltf::material::AlphaMode::Blend => Alpha::Blend,
    };
    f.cutoff = g.alpha_cutoff().unwrap_or(0.5);
    f
}

fn gltf_primitive(
    p: &gltf::Primitive,
    buffers: &[gltf::buffer::Data],
    mats: &[FileMaterial],
    default_material: usize,
    skinned: bool,
    warn: &mut Vec<String>,
) -> Result<Option<Prim>> {
    use gltf::mesh::Mode;
    if !matches!(p.mode(), Mode::Triangles | Mode::TriangleStrip | Mode::TriangleFan) {
        warn.push("Se ignoran los puntos y líneas del archivo.".into());
        return Ok(None);
    }
    for (_, a) in p.attributes() {
        let Some(v) = a.view() else { continue };
        let end =
            v.offset() + a.offset() + a.count().saturating_sub(1) * v.stride().unwrap_or(a.size()) + a.size();
        if buffers.get(v.buffer().index()).is_none_or(|b| b.len() < end) {
            bail!("la malla apunta fuera de los datos");
        }
    }
    let rd = p.reader(|b| buffers.get(b.index()).map(|d| &d[..]));
    let Some(pos) = rd.read_positions() else { return Ok(None) };
    let mut raw = RawMesh {
        verts: pos.map(|q| Vertex { pos: q, ..Default::default() }).collect(),
        material: p.material().index().unwrap_or(default_material),
        skinned,
        ..Default::default()
    };
    let v = &mut raw.verts;
    if let Some(n) = rd.read_normals() {
        raw.has_normals = true;
        for (v, n) in v.iter_mut().zip(n) {
            v.normal = n;
        }
    }
    if let Some(t) = rd.read_tangents() {
        raw.has_tangents = true;
        for (v, t) in v.iter_mut().zip(t) {
            v.tangent = t;
        }
    }
    if let Some(u) = rd.read_tex_coords(0) {
        for (v, u) in v.iter_mut().zip(u.into_f32()) {
            v.uv = u;
        }
    }
    if let Some(u) = rd.read_tex_coords(1) {
        for (v, u) in v.iter_mut().zip(u.into_f32()) {
            v.uv1 = u;
        }
    }
    if let Some(c) = rd.read_colors(0) {
        for (v, c) in v.iter_mut().zip(c.into_rgba_u16()) {
            v.color = c;
        }
    }
    if skinned {
        let mut w = vec![Vec::new(); v.len()];
        for set in 0..4 {
            let (Some(j), Some(k)) = (rd.read_joints(set), rd.read_weights(set)) else { break };
            for (w, (j, k)) in w.iter_mut().zip(j.into_u16().zip(k.into_f32())) {
                w.extend(j.into_iter().zip(k));
            }
        }
        for (v, w) in v.iter_mut().zip(w) {
            (v.joints, v.weights) = strongest(w);
        }
    }
    for (dp, dn, _) in rd.read_morph_targets() {
        let mut m = vec![[[0.0; 4]; 2]; v.len()];
        for (k, it) in [dp.map(|i| i.collect::<Vec<_>>()), dn.map(|i| i.collect())].into_iter().enumerate() {
            for (m, [x, y, z]) in m.iter_mut().zip(it.into_iter().flatten()) {
                m[k] = [x, y, z, 0.0];
            }
        }
        raw.morphs.push(m);
    }
    let idx: Vec<u32> = match rd.read_indices() {
        Some(i) => i.into_u32().collect(),
        None => (0..raw.verts.len() as u32).collect(),
    };
    raw.indices = match p.mode() {
        Mode::TriangleStrip => idx
            .windows(3)
            .enumerate()
            .flat_map(|(i, t)| if i % 2 == 0 { [t[0], t[1], t[2]] } else { [t[1], t[0], t[2]] })
            .collect(),
        Mode::TriangleFan => {
            idx.get(1..).unwrap_or_default().windows(2).flat_map(|t| [idx[0], t[0], t[1]]).collect()
        }
        _ => idx,
    };
    raw.tangent_uv = mats.get(raw.material).map_or(0, |m| m.slots[NORMAL].uv_set);
    Ok(Some(raw.finish()))
}

fn percent_decode(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        match s.get(i + 1..i + 3).filter(|_| b[i] == b'%').and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(c) => {
                out.push(c);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------- Textures

/// Artists move files around and mix upper and lower case: look in the usual places before giving up.
fn find_texture(model: &FsPath, name: &str) -> PathBuf {
    let dir = model.parent().unwrap_or(FsPath::new("."));
    let name = name.trim().replace('\\', "/");
    let direct = dir.join(&name);
    if direct.is_file() {
        return direct;
    }
    let base = name.rsplit('/').next().unwrap_or(&name).to_lowercase();
    let stem = model.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let same = |d: PathBuf| {
        std::fs::read_dir(d)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.file_name().is_some_and(|f| f.to_string_lossy().to_lowercase() == base))
    };
    [
        dir.to_path_buf(),
        dir.join("textures"),
        dir.join("Textures"),
        dir.join("tex"),
        dir.join(format!("{stem}.fbm")),
        dir.join("../textures"),
        dir.join("../Textures"),
    ]
    .into_iter()
    .find_map(same)
    .unwrap_or(direct)
}

/// Decodes one picture of a model. `limit` is the largest side the GPU takes.
pub fn decode(images: &[ImageSource], i: usize, limit: u32) -> Result<RgbaImage> {
    let img = match images.get(i).context("el modelo no tiene esa imagen")? {
        ImageSource::Bytes(b) => image::load_from_memory(b).context("imagen incrustada no compatible")?,
        ImageSource::File(p) => return decode_file(p, limit),
        ImageSource::Pack { rough, metal } => {
            let load = |i: &Option<usize>| {
                i.filter(|i| !matches!(images.get(*i), Some(ImageSource::Pack { .. })))
                    .map(|i| decode(images, i, limit))
                    .transpose()
            };
            let (r, m) = (load(rough)?, load(metal)?);
            let (w, h) = r.as_ref().or(m.as_ref()).context("imagen vacía")?.dimensions();
            let fit = |x: Option<RgbaImage>| {
                x.map(|x| {
                    if x.dimensions() == (w, h) {
                        x
                    } else {
                        image::imageops::resize(&x, w, h, image::imageops::FilterType::Triangle)
                    }
                })
            };
            let (r, m) = (fit(r), fit(m));
            let v = |i: &Option<RgbaImage>, x, y| i.as_ref().map_or(255, |i| i.get_pixel(x, y)[0]);
            return Ok(RgbaImage::from_fn(w, h, |x, y| image::Rgba([255, v(&r, x, y), v(&m, x, y), 255])));
        }
    };
    Ok(shrink(img, limit))
}
/// Same for a picture on disk.
pub fn decode_file(p: &FsPath, limit: u32) -> Result<RgbaImage> {
    let img = image::ImageReader::open(p)
        .and_then(|r| r.with_guessed_format())
        .map_err(anyhow::Error::from)
        .and_then(|r| Ok(r.decode()?))
        .with_context(|| format!("no se pudo leer la textura {}", p.display()))?;
    Ok(shrink(img, limit))
}
fn shrink(i: DynamicImage, limit: u32) -> RgbaImage {
    if i.width().max(i.height()) > limit {
        i.resize(limit, limit, image::imageops::FilterType::Triangle)
    } else {
        i
    }
    .into_rgba8()
}

/// Adds pictures to the list once each.
#[derive(Default)]
struct Images {
    list: Vec<ImageSource>,
    seen: HashMap<String, usize>,
}
impl Images {
    fn file(&mut self, model: &FsPath, name: &str) -> usize {
        self.add(name, || ImageSource::File(find_texture(model, name)))
    }
    fn add(&mut self, key: &str, make: impl FnOnce() -> ImageSource) -> usize {
        if let Some(i) = self.seen.get(key) {
            return *i;
        }
        self.list.push(make());
        self.seen.insert(key.into(), self.list.len() - 1);
        self.list.len() - 1
    }
    fn pack(&mut self, rough: Option<usize>, metal: Option<usize>) -> Option<usize> {
        if rough.is_none() && metal.is_none() {
            return None;
        }
        Some(self.add(&format!("\0pack {rough:?} {metal:?}"), || ImageSource::Pack { rough, metal }))
    }
    /// Old formats call "bump" both height maps and normal maps. Normal maps are mostly blue.
    fn is_normal_map(&self, i: usize) -> bool {
        let Ok(img) = decode(&self.list, i, 16384) else { return false };
        let s = image::imageops::thumbnail(&img, 8, 8);
        let mean: [u32; 3] = std::array::from_fn(|c| s.pixels().map(|p| p[c] as u32).sum::<u32>() / 64);
        mean[2] > 180 && mean[2] > mean[0] + 40 && mean[2] > mean[1] + 40
    }
}

// ---------------------------------------------------------------- OBJ

fn obj_file(path: &FsPath) -> Result<Loaded> {
    let text = std::fs::read(path).context("no se puede leer")?;
    let dir = path.parent().unwrap_or(FsPath::new("."));
    let opts =
        tobj::LoadOptions { single_index: true, triangulate: true, ignore_points: true, ignore_lines: true };
    let (shapes, mats) = tobj::load_obj_buf(&mut &text[..], &opts, |p| tobj::load_mtl(dir.join(p)))
        .context("no es un OBJ válido")?;
    let mut warn = vec![];
    let mats = mats.unwrap_or_else(|_| {
        warn.push("Falta el archivo de materiales (.mtl).".into());
        vec![]
    });
    let mut im = Images::default();
    let mut m = Model { nodes: vec![Default::default()], ..Default::default() };
    for x in &mats {
        let f = obj_material(x, path, &mut im, &mut warn);
        m.materials.push(f);
    }
    for s in shapes {
        let s = s.mesh;
        let n = s.positions.len() / 3;
        let (nor, uv, col) =
            (s.normals.len() == n * 3, s.texcoords.len() == n * 2, s.vertex_color.len() == n * 3);
        let v3 = |a: &[f32], i: usize| [a[i * 3], a[i * 3 + 1], a[i * 3 + 2]];
        let verts = (0..n)
            .map(|i| {
                let mut v = Vertex { pos: v3(&s.positions, i), ..Default::default() };
                if nor {
                    v.normal = v3(&s.normals, i);
                }
                if uv {
                    v.uv = [s.texcoords[i * 2], 1.0 - s.texcoords[i * 2 + 1]];
                }
                if col {
                    let c = v3(&s.vertex_color, i)
                        .map(|x| (ve_gpu::srgb_to_linear(x.clamp(0.0, 1.0)) * 65535.0) as u16);
                    v.color = [c[0], c[1], c[2], u16::MAX];
                }
                v
            })
            .collect();
        if s.indices.is_empty() {
            continue;
        }
        m.prims.push(
            RawMesh {
                verts,
                indices: s.indices,
                material: s.material_id.filter(|i| *i < mats.len()).unwrap_or(mats.len()),
                has_normals: nor,
                crease: CREASE,
                ..Default::default()
            }
            .finish(),
        );
        m.parts.push(Part { node: 0, prim: m.prims.len() - 1, skin: None });
    }
    if m.prims.iter().any(|p| p.material == mats.len()) {
        m.materials.push(FileMaterial::new(Material { name: "Sin material".into(), ..Default::default() }));
    }
    m.images = im.list;
    Ok((m, warn))
}

fn obj_material(x: &tobj::Material, path: &FsPath, im: &mut Images, warn: &mut Vec<String>) -> FileMaterial {
    let extra = |keys: &[&str]| {
        x.unknown_param
            .iter()
            .find(|(k, _)| keys.iter().any(|q| q.eq_ignore_ascii_case(k)))
            .map(|(_, v)| v.trim())
    };
    let num = |k: &[&str]| extra(k).and_then(|v| v.parse::<f32>().ok());
    // Options such as `-bm 0.5` come before the name.
    let clean = |s: &str| {
        let w: Vec<&str> = s.split_whitespace().collect();
        let mut i = 0;
        while i < w.len() && w[i].starts_with('-') {
            i += 1;
            while i + 1 < w.len() && (w[i].parse::<f32>().is_ok() || matches!(w[i], "on" | "off")) {
                i += 1;
            }
        }
        if i == 0 { s.trim().to_string() } else { w[i..].join(" ") }
    };
    let mut tex = |s: Option<&str>| s.filter(|s| !s.trim().is_empty()).map(|s| im.file(path, &clean(s)));
    let base = tex(x.diffuse_texture.as_deref());
    let emissive = tex(extra(&["map_Ke"]));
    let (rough, metal) = (tex(extra(&["map_Pr"])), tex(extra(&["map_Pm"])));
    let normal = tex(extra(&["norm", "map_Kn"]));
    let bump = tex(x.normal_texture.as_deref().or(extra(&["bump"])));
    let normal = normal.or_else(|| {
        bump.filter(|b| {
            let n = im.is_normal_map(*b);
            if !n {
                warn.push("Los mapas de relieve (bump) no se usan; los mapas de normales sí.".into());
            }
            n
        })
    });
    let [r, g, b] = x.diffuse.unwrap_or([0.8; 3]);
    let white = base.is_some() && r.max(g).max(b) <= 0.0;
    let alpha = x.dissolve.unwrap_or(1.0);
    // Blinn-Phong exponent to GGX roughness.
    let rough_value =
        num(&["Pr"]).unwrap_or_else(|| x.shininess.map_or(0.6, |n| (2.0 / (n.max(0.0) + 2.0)).powf(0.25)));
    let e = x.emissive.unwrap_or([0.0; 3]);
    let mut f = FileMaterial::new(Material {
        name: x.name.clone(),
        base_color: if white { [1.0, 1.0, 1.0, alpha] } else { [r, g, b, alpha] }.into(),
        metallic: num(&["Pm"]).unwrap_or(if metal.is_some() { 1.0 } else { 0.0 }).into(),
        roughness: if rough.is_some() { 1.0 } else { rough_value.clamp(0.0, 1.0) }.into(),
        emissive: if emissive.is_some() && e == [0.0; 3] { [1.0; 3] } else { e }.into(),
        base_texture: base.map(TextureRef::Embedded),
        emissive_texture: emissive.map(TextureRef::Embedded),
        normal_texture: normal.map(TextureRef::Embedded),
        metal_rough_texture: im.pack(rough, metal).map(TextureRef::Embedded),
        ..Default::default()
    });
    f.alpha = if alpha < 1.0 {
        Alpha::Blend
    } else if x.dissolve_texture.is_some() {
        Alpha::Mask
    } else {
        Alpha::Opaque
    };
    f
}

// ---------------------------------------------------------------- FBX

fn fv3(v: ufbx::Vec3) -> Vec3 {
    Vec3::new(v.x as f32, v.y as f32, v.z as f32)
}
fn fq(q: ufbx::Quat) -> Quat {
    Quat::from_xyzw(q.x as f32, q.y as f32, q.z as f32, q.w as f32).normalize()
}
fn fm(m: &ufbx::Matrix) -> Mat4 {
    Mat4::from_cols_array(
        &[
            m.m00, m.m10, m.m20, 0.0, m.m01, m.m11, m.m21, 0.0, m.m02, m.m12, m.m22, 0.0, m.m03, m.m13,
            m.m23, 1.0,
        ]
        .map(|x| x as f32),
    )
}

fn fbx_file(path: &FsPath) -> Result<Loaded> {
    let data = std::fs::read(path).context("no se puede leer")?;
    let opts = ufbx::LoadOpts {
        target_axes: ufbx::CoordinateAxes::right_handed_y_up(),
        target_unit_meters: 1.0,
        space_conversion: ufbx::SpaceConversion::ModifyGeometry,
        geometry_transform_handling: ufbx::GeometryTransformHandling::HelperNodes,
        inherit_mode_handling: ufbx::InheritModeHandling::HelperNodes,
        generate_missing_normals: true,
        normalize_normals: true,
        clean_skin_weights: true,
        ..Default::default()
    };
    let sc =
        ufbx::load_memory(&data, opts).map_err(|e| anyhow!("no es un FBX válido ({})", &*e.description))?;
    let (mut m, mut warn, mut im) = (Model::default(), vec![], Images::default());
    for x in &sc.materials {
        let f = fbx_material(x, path, &mut im);
        m.materials.push(f);
    }
    let none = m.materials.len();

    let mut at: HashMap<u32, usize> = HashMap::new();
    let mut stack: Vec<(&ufbx::Node, Option<usize>)> = vec![(&sc.root_node, None)];
    let mut nodes = vec![];
    while let Some((n, parent)) = stack.pop() {
        let me = nodes.len();
        at.insert(n.element.typed_id, me);
        for c in &n.children {
            stack.push((c, Some(me)));
        }
        nodes.push((n, parent));
    }
    fn blend_channels(n: &ufbx::Node) -> Vec<&ufbx::BlendChannel> {
        n.mesh
            .iter()
            .flat_map(|x| x.blend_deformers.iter())
            .flat_map(|b| b.channels.iter())
            .map(|c| &**c)
            .collect()
    }
    for (i, (n, parent)) in nodes.iter().enumerate() {
        let t = &n.local_transform;
        m.nodes.push(ModelTreeNode {
            parent: *parent,
            t: fv3(t.translation),
            r: fq(t.rotation),
            s: fv3(t.scale),
            weights: blend_channels(n).iter().map(|c| c.weight as f32).collect(),
        });
        let Some(mesh) = n.mesh.as_ref().filter(|_| n.visible) else { continue };
        // The node's own list wins: instances may have other materials.
        let material = |k: usize| {
            n.materials.get(k).or_else(|| mesh.materials.get(k)).map_or(none, |x| x.element.typed_id as usize)
        };
        let skin = mesh.skin_deformers.first().filter(|s| !s.clusters.is_empty());
        let skin_id = skin.map(|s| {
            let (joints, inverse_bind) = s
                .clusters
                .iter()
                .map(|c| {
                    (
                        c.bone_node.as_ref().and_then(|b| at.get(&b.element.typed_id)).copied().unwrap_or(0),
                        fm(&c.geometry_to_bone),
                    )
                })
                .unzip();
            m.skins.push(Skin { joints, inverse_bind });
            m.skins.len() - 1
        });
        let influences: Vec<([u16; 4], [f32; 4])> = skin
            .map(|s| {
                s.vertices
                    .iter()
                    .map(|v| {
                        strongest(
                            (v.weight_begin..v.weight_begin + v.num_weights)
                                .filter_map(|w| s.weights.get(w as usize))
                                .map(|w| (w.cluster_index as u16, w.weight as f32))
                                .collect(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let shapes: Vec<HashMap<u32, [[f32; 4]; 2]>> = blend_channels(n)
            .iter()
            .map(|c| {
                c.target_shape
                    .as_ref()
                    .map(|s| {
                        let v4 = |l: &[ufbx::Vec3], i: usize| {
                            l.get(i).map_or([0.0; 4], |v| fv3(*v).extend(0.0).into())
                        };
                        s.offset_vertices
                            .iter()
                            .enumerate()
                            .map(|(i, v)| (*v, [v4(&s.position_offsets, i), v4(&s.normal_offsets, i)]))
                            .collect()
                    })
                    .unwrap_or_default()
            })
            .collect();
        let uv1 = mesh.uv_sets.get(1);
        let mut tri = vec![];
        for part in mesh.material_parts.iter().filter(|p| p.num_triangles > 0) {
            let mut raw = RawMesh {
                material: material(part.index as usize),
                has_normals: mesh.vertex_normal.exists,
                crease: CREASE,
                skinned: skin.is_some(),
                morphs: vec![vec![]; shapes.len()],
                ..Default::default()
            };
            for f in part
                .face_indices
                .iter()
                .filter_map(|f| mesh.faces.get(*f as usize))
                .filter(|f| f.num_indices >= 3)
            {
                ufbx::triangulate_face_vec(&mut tri, mesh, *f);
                for &c in tri.iter() {
                    let c = c as usize;
                    let mut v = Vertex { pos: fv3(mesh.vertex_position[c]).into(), ..Default::default() };
                    if mesh.vertex_normal.exists {
                        v.normal = fv3(mesh.vertex_normal[c]).into();
                    }
                    if mesh.vertex_uv.exists {
                        let u = mesh.vertex_uv[c];
                        v.uv = [u.x as f32, 1.0 - u.y as f32];
                    }
                    if let Some(s) = uv1.filter(|s| s.vertex_uv.exists) {
                        let u = s.vertex_uv[c];
                        v.uv1 = [u.x as f32, 1.0 - u.y as f32];
                    }
                    if mesh.vertex_color.exists {
                        let k = mesh.vertex_color[c];
                        v.color = [k.x, k.y, k.z, k.w].map(|x| (x.clamp(0.0, 1.0) * 65535.0) as u16);
                    }
                    let id = mesh.vertex_indices[c];
                    if let Some(i) = influences.get(id as usize) {
                        (v.joints, v.weights) = *i;
                    }
                    for (m, s) in raw.morphs.iter_mut().zip(&shapes) {
                        m.push(s.get(&id).copied().unwrap_or_default());
                    }
                    raw.verts.push(v);
                }
            }
            raw.indices = (0..raw.verts.len() as u32).collect();
            raw.weld();
            m.prims.push(raw.finish());
            m.parts.push(Part { node: i, prim: m.prims.len() - 1, skin: skin_id });
        }
        if !mesh.cache_deformers.is_empty() {
            warn.push("Se ignoran las animaciones de vértices (cache).".into());
        }
    }
    if m.prims.iter().any(|p| p.material == none) {
        m.materials.push(FileMaterial::new(Material { name: "Sin material".into(), ..Default::default() }));
    }
    for (i, s) in sc.anim_stacks.iter().enumerate() {
        let b = match ufbx::bake_anim(
            &sc,
            &s.anim,
            ufbx::BakeOpts { trim_start_time: true, ..Default::default() },
        ) {
            Ok(b) => b,
            Err(_) => {
                warn.push("Una animación no se pudo leer.".into());
                continue;
            }
        };
        let mut channels = vec![];
        for n in &b.nodes {
            let Some(&node) = at.get(&n.typed_id) else { continue };
            let mut add = |path, keys: Vec<(f64, Vec<f32>)>| {
                if !keys.is_empty() {
                    channels.push(Channel {
                        node,
                        path,
                        curve: Curve::Linear,
                        times: keys.iter().map(|k| k.0 as f32).collect(),
                        values: keys.into_iter().flat_map(|k| k.1).collect(),
                    });
                }
            };
            add(
                Path::Translation,
                n.translation_keys.iter().map(|k| (k.time, fv3(k.value).to_array().to_vec())).collect(),
            );
            add(
                Path::Rotation,
                n.rotation_keys.iter().map(|k| (k.time, fq(k.value).to_array().to_vec())).collect(),
            );
            add(
                Path::Scale,
                n.scale_keys.iter().map(|k| (k.time, fv3(k.value).to_array().to_vec())).collect(),
            );
        }
        // Some programs do not write the range: then it lasts until the last key.
        let duration = if b.playback_duration > 0.0 { b.playback_duration } else { b.key_time_max.max(0.0) };
        for (i, (n, _)) in nodes.iter().enumerate() {
            let ch = blend_channels(n);
            if ch.is_empty() || duration <= 0.0 {
                continue;
            }
            let steps = (duration * 30.0).ceil().clamp(1.0, 20_000.0) as usize;
            let times: Vec<f32> = (0..=steps).map(|k| (duration * k as f64 / steps as f64) as f32).collect();
            let values = times
                .iter()
                .flat_map(|t| {
                    ch.iter()
                        .map(|c| ufbx::evaluate_blend_weight(&s.anim, c, s.time_begin + *t as f64) as f32)
                        .collect::<Vec<_>>()
                })
                .collect();
            channels.push(Channel { node: i, path: Path::Weights, curve: Curve::Linear, times, values });
        }
        let name = s.element.name.to_string();
        m.animations.push(FileAnimation {
            name: if name.is_empty() { format!("Animación {}", i + 1) } else { name },
            duration: duration as f32,
            channels,
        });
    }
    m.images = im.list;
    Ok((m, warn))
}

fn fbx_material(x: &ufbx::Material, path: &FsPath, im: &mut Images) -> FileMaterial {
    let p = &x.pbr;
    let mut slots: [Slot; 5] = Default::default();
    let mut tex = |slot: Option<usize>, t: &ufbx::MaterialMap| -> Option<usize> {
        let t = t.texture.as_ref().filter(|_| t.texture_enabled)?;
        let t = if t.has_file { t } else { t.file_textures.first()? };
        if let Some(s) = slot {
            if t.has_uv_transform {
                // FBX coordinates go up; ours go down: v' = 1 - v on both sides.
                let k = |v: f64| v as f32;
                let u = &t.uv_to_texture;
                slots[s].xf =
                    [k(u.m00), -k(u.m01), k(u.m03 + u.m01), -k(u.m10), k(u.m11), 1.0 - k(u.m13 + u.m11)];
            }
            let w = |w| {
                if w == ufbx::WrapMode::Clamp {
                    wgpu::AddressMode::ClampToEdge
                } else {
                    wgpu::AddressMode::Repeat
                }
            };
            slots[s].wrap = [w(t.wrap_u), w(t.wrap_v)];
        }
        let name = if t.relative_filename.is_empty() { &t.filename } else { &t.relative_filename };
        Some(im.add(name, || {
            if t.content.is_empty() {
                ImageSource::File(find_texture(path, name))
            } else {
                ImageSource::Bytes((&t.content[..]).into())
            }
        }))
    };
    let val = |m: &ufbx::MaterialMap, d: f32| if m.has_value { m.value_vec4.x as f32 } else { d };
    let col = |m: &ufbx::MaterialMap, d: f32| {
        if m.has_value {
            [m.value_vec4.x as f32, m.value_vec4.y as f32, m.value_vec4.z as f32]
        } else {
            [d; 3]
        }
    };
    let base = tex(Some(BASE), &p.base_color);
    let emissive = tex(Some(EMISSIVE), &p.emission_color);
    let (rough, metal) = (tex(Some(METAL_ROUGH), &p.roughness), tex(None, &p.metalness));
    let normal = tex(Some(NORMAL), &p.normal_map);
    let bump = tex(Some(NORMAL), &x.fbx.bump);
    let occlusion = tex(Some(OCCLUSION), &p.ambient_occlusion);
    let opacity_map = tex(None, &p.opacity).is_some();
    let normal = normal.or_else(|| bump.filter(|b| im.is_normal_map(*b)));
    let k = val(&p.base_factor, 1.0);
    let [r, g, b] = if base.is_some() { [1.0; 3] } else { srgb3(col(&p.base_color, 0.8).map(|c| c * k)) };
    // Many exporters leave a meaningless zero here.
    let alpha = Some(val(&p.opacity, 1.0)).filter(|a| *a > 0.01 && !opacity_map).unwrap_or(1.0);
    let mr = im.pack(rough, metal);
    let strength = val(&p.emission_factor, 1.0);
    let mut f = FileMaterial::new(Material {
        name: x.element.name.to_string(),
        base_color: [r, g, b, alpha].into(),
        metallic: if metal.is_some() { 1.0 } else { val(&p.metalness, 0.0).clamp(0.0, 1.0) }.into(),
        roughness: if rough.is_some() { 1.0 } else { val(&p.roughness, 0.6).clamp(0.0, 1.0) }.into(),
        emissive: if emissive.is_some() { [1.0; 3] } else { srgb3(col(&p.emission_color, 0.0)) }.into(),
        emissive_strength: strength.into(),
        base_texture: base.map(TextureRef::Embedded),
        metal_rough_texture: mr.map(TextureRef::Embedded),
        normal_texture: normal.map(TextureRef::Embedded),
        emissive_texture: emissive.map(TextureRef::Embedded),
        double_sided: x.features.double_sided.enabled,
        ..Default::default()
    });
    (f.slots, f.occlusion) = (slots, occlusion);
    f.alpha = if alpha < 1.0 {
        Alpha::Blend
    } else if opacity_map && base.is_some() {
        Alpha::Mask
    } else {
        Alpha::Opaque
    };
    f
}
