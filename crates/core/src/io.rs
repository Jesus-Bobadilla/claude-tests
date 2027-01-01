//! Project files: readable JSON with relative paths.
use crate::{effects::{Effect, ParamValue}, ids, project::*, scene::Scene3D};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

pub const EXTENSION: &str = "montaje";

#[derive(Serialize, Deserialize)]
struct File { next_id: u64, project: Project }

/// Folder that goes with the project: painted textures, proxies.
pub fn assets_dir(project_file: &Path) -> PathBuf {
    let mut n = project_file.file_stem().unwrap_or_default().to_os_string();
    n.push("_archivos");
    project_file.with_file_name(n)
}

fn each_path(p: &mut Project, f: &mut dyn FnMut(&mut PathBuf)) {
    for m in &mut p.media { f(&mut m.path); if let Some(x) = &mut m.proxy { f(x); } }
    for t in &mut p.textures { f(&mut t.path); }
    for Scene3D { environment, .. } in &mut p.scenes { if let Some(h) = &mut environment.hdri { f(h); } }
    let fx = |l: &mut Vec<Effect>, f: &mut dyn FnMut(&mut PathBuf)| for e in l { for v in e.params.values_mut() { if let ParamValue::File(Some(x)) = v { f(x); } } };
    for s in &mut p.sequences {
        for t in s.video.iter_mut().chain(&mut s.audio) { fx(&mut t.mix.effects, f); for c in &mut t.clips { fx(&mut c.effects, f); } }
    }
}

fn clean(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() { match c { Component::ParentDir => { if !out.pop() { out.push(".."); } } Component::CurDir => {} c => out.push(c) } }
    out
}
fn relative(p: &Path, base: &Path) -> PathBuf {
    if !p.is_absolute() { return p.into(); }
    let (a, b): (Vec<_>, Vec<_>) = (p.components().collect(), base.components().collect());
    let n = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    // Nothing in common but the root: keep it absolute.
    if n <= 1 { return p.into(); }
    std::iter::repeat_n(Component::ParentDir, b.len() - n).chain(a[n..].iter().copied()).collect()
}

fn absolute(p: &Path) -> Result<PathBuf> { Ok(clean(&std::path::absolute(p)?)) }

pub fn save(p: &Project, path: &Path) -> Result<()> {
    let path = absolute(path)?;
    let base = path.parent().context("ruta sin carpeta")?;
    let mut p = p.clone();
    p.version = FORMAT_VERSION;
    each_path(&mut p, &mut |x| *x = relative(x, base));
    let text = serde_json::to_string_pretty(&File { next_id: ids::peek_next(), project: p })?;
    std::fs::create_dir_all(base)?;
    // Write aside and rename, so a crash never leaves half a project.
    let mut tmp = path.clone().into_os_string();
    tmp.push(".tmp");
    std::fs::write(&tmp, text).with_context(|| format!("no se pudo escribir {}", path.display()))?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

pub fn load(path: &Path) -> Result<Project> {
    let path = absolute(path)?;
    let text = std::fs::read_to_string(&path).with_context(|| format!("no se pudo leer {}", path.display()))?;
    let mut v: serde_json::Value = serde_json::from_str(&text).context("el archivo de proyecto está dañado")?;
    migrate(&mut v)?;
    let File { next_id, mut project } = serde_json::from_value(v).context("el archivo de proyecto está dañado")?;
    ids::reserve_below(next_id);
    let base = path.parent().context("ruta sin carpeta")?;
    each_path(&mut project, &mut |x| if x.is_relative() { *x = clean(&base.join(&*x)); });
    if project.sequences.is_empty() { bail!("el proyecto no tiene secuencias"); }
    for s in &project.sequences { s.validate().map_err(|e| anyhow::anyhow!("secuencia dañada: {e}"))?; }
    Ok(project)
}

/// Upgrade old files step by step. Newer ones are refused instead of losing data.
fn migrate(v: &mut serde_json::Value) -> Result<()> {
    let ver = v["project"]["version"].as_u64().unwrap_or(0) as u32;
    if ver > FORMAT_VERSION { bail!("el proyecto se creó con una versión más nueva del programa"); }
    v["project"]["version"] = FORMAT_VERSION.into();
    Ok(())
}

/// Media whose file is not where the project says.
pub fn missing_media(p: &Project) -> Vec<ids::MediaId> { p.media.iter().filter(|m| !m.path.exists()).map(|m| m.id).collect() }

/// Look for missing files by name inside `dir` and its subfolders. Returns how many were found.
pub fn relink(p: &mut Project, dir: &Path) -> usize {
    let mut wanted: Vec<&mut MediaItem> = p.media.iter_mut().filter(|m| !m.path.exists()).collect();
    let (mut stack, mut found, mut seen) = (vec![dir.to_path_buf()], 0, 0);
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            seen += 1;
            if seen > 200_000 { return found; }
            let (Ok(t), path) = (e.file_type(), e.path()) else { continue };
            if t.is_dir() { stack.push(path); continue; }
            if let Some(m) = wanted.iter_mut().find(|m| !m.path.exists() && m.path.file_name() == path.file_name()) { m.path = path; found += 1; }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip_with_relative_paths() {
        let d = tempfile::tempdir().unwrap();
        let media = d.path().join("clips/a.mp4");
        std::fs::create_dir_all(media.parent().unwrap()).unwrap();
        std::fs::write(&media, b"x").unwrap();
        let mut p = Project::default();
        p.media.push(MediaItem { id: ids::MediaId::new(), name: "a".into(), path: media.clone(), kind: MediaKind::Video, info: MediaInfo::default(), proxy: None });
        p.scenes.push(Scene3D::new("e"));
        let mut lut = Effect::new("lut").unwrap();
        lut.set("file", ParamValue::File(Some(d.path().join("x.cube"))));
        let t = p.seq().video[0].id;
        let mut c = Clip::new("t", Source::Text(TextSource::default()), crate::Time::ZERO, crate::Time::from_secs(1.0));
        c.effects.push(lut);
        p.seq_mut().place(t, c, crate::ops::PlaceMode::Overwrite).unwrap();
        let f = d.path().join("proyectos/p.montaje");
        save(&p, &f).unwrap();
        assert!(!std::fs::read_to_string(&f).unwrap().contains(d.path().to_str().unwrap()));
        assert_eq!(load(&f).unwrap(), p);
        // Moving the whole folder keeps it working; moving one file can be repaired.
        std::fs::rename(&media, d.path().join("a.mp4")).unwrap();
        let mut q = load(&f).unwrap();
        assert_eq!(missing_media(&q).len(), 1);
        assert_eq!(relink(&mut q, d.path()), 1);
        assert!(missing_media(&q).is_empty());
    }
}
