//! Project files: readable JSON with relative paths.
use crate::{
    effects::{Effect, ParamValue},
    ids,
    project::*,
    scene::Scene3D,
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io::Write,
    path::{Component, Path, PathBuf},
};

pub const EXTENSION: &str = "montaje";

#[derive(Serialize, Deserialize)]
struct File {
    next_id: u64,
    project: Project,
}

/// Folder that goes with the project: painted textures, proxies.
pub fn assets_dir(project_file: &Path) -> PathBuf {
    let mut n = project_file.file_stem().unwrap_or_default().to_os_string();
    n.push("_archivos");
    project_file.with_file_name(n)
}

fn each_path(p: &mut Project, f: &mut dyn FnMut(&mut PathBuf)) {
    for m in &mut p.media {
        f(&mut m.path);
        if let Some(x) = &mut m.proxy {
            f(x);
        }
    }
    for t in &mut p.textures {
        f(&mut t.path);
    }
    for Scene3D { environment, .. } in &mut p.scenes {
        if let Some(h) = &mut environment.hdri {
            f(h);
        }
    }
    let fx = |l: &mut Vec<Effect>, f: &mut dyn FnMut(&mut PathBuf)| {
        for e in l {
            for v in e.params.values_mut() {
                if let ParamValue::File(Some(x)) = v {
                    f(x);
                }
            }
        }
    };
    for s in &mut p.sequences {
        for t in s.video.iter_mut().chain(&mut s.audio) {
            fx(&mut t.mix.effects, f);
            for c in &mut t.clips {
                fx(&mut c.effects, f);
            }
        }
    }
}

fn clean(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}
fn relative(p: &Path, base: &Path) -> PathBuf {
    if !p.is_absolute() {
        return p.into();
    }
    let (a, b): (Vec<_>, Vec<_>) = (p.components().collect(), base.components().collect());
    let n = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    // Nothing in common but the root: keep it absolute.
    if n <= 1 {
        return p.into();
    }
    std::iter::repeat_n(Component::ParentDir, b.len() - n).chain(a[n..].iter().copied()).collect()
}

fn absolute(p: &Path) -> Result<PathBuf> {
    Ok(clean(&std::path::absolute(p)?))
}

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
    // What was written must be readable: a number that is not finite would be lost in JSON.
    serde_json::from_str::<File>(&text).context("el proyecto tiene un valor que no se puede guardar")?;
    let write = || -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()
    };
    write().with_context(|| format!("no se pudo escribir {}", path.display()))?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

pub fn load(path: &Path) -> Result<Project> {
    let path = absolute(path)?;
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("no se pudo leer {}", path.display()))?;
    let mut v: serde_json::Value =
        serde_json::from_str(&text).context("el archivo de proyecto está dañado")?;
    migrate(&mut v)?;
    let File { next_id, mut project } =
        serde_json::from_value(v).context("el archivo de proyecto está dañado")?;
    ids::reserve_below(next_id);
    let base = path.parent().context("ruta sin carpeta")?;
    each_path(&mut project, &mut |x| {
        if x.is_relative() {
            *x = clean(&base.join(&*x));
        }
    });
    if project.sequences.is_empty() {
        bail!("el proyecto no tiene secuencias");
    }
    for m in &mut project.media {
        if m.info.fps.num == 0 || m.info.fps.den == 0 {
            m.info.fps = Default::default();
        }
    }
    for s in &project.sequences {
        let x = &s.settings;
        if x.fps.num == 0 || x.fps.den == 0 || x.width == 0 || x.height == 0 {
            bail!("secuencia dañada: «{}» no tiene tamaño o velocidad", s.name);
        }
    }
    for s in &project.sequences {
        s.validate().map_err(|e| anyhow::anyhow!("secuencia dañada: {e}"))?;
    }
    Ok(project)
}

/// Upgrade old files step by step. Newer ones are refused instead of losing data.
fn migrate(v: &mut serde_json::Value) -> Result<()> {
    let ver = v["project"]["version"].as_u64().unwrap_or(0) as u32;
    if ver > FORMAT_VERSION {
        bail!("el proyecto se creó con una versión más nueva del programa");
    }
    v["project"]["version"] = FORMAT_VERSION.into();
    Ok(())
}

/// Media whose file is not where the project says.
pub fn missing_media(p: &Project) -> Vec<ids::MediaId> {
    p.media.iter().filter(|m| !m.path.exists()).map(|m| m.id).collect()
}

/// Look for missing files by name inside `dir` and its subfolders. Changes nothing, and may take long in big folders.
/// Between files with the same name, the one in the most similar folder is chosen; the same file is not given to two media.
pub fn find_missing(p: &Project, dir: &Path) -> Vec<(ids::MediaId, PathBuf)> {
    let (missing, here): (Vec<_>, Vec<_>) = p.media.iter().partition(|m| !m.path.exists());
    let names: HashSet<_> = missing.iter().filter_map(|m| m.path.file_name()).collect();
    let taken: HashSet<_> = here.iter().map(|m| m.path.as_path()).collect();
    let (mut stack, mut files, mut seen) = (vec![dir.to_path_buf()], vec![], 0);
    'walk: while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            seen += 1;
            if seen > 200_000 {
                break 'walk;
            }
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                stack.push(e.path());
            } else if names.contains(e.file_name().as_os_str()) {
                files.push(e.path());
            }
        }
    }
    files.sort();
    let alike = |a: &Path, b: &Path| {
        a.components().rev().zip(b.components().rev()).take_while(|(x, y)| x == y).count()
    };
    let mut pairs: Vec<(usize, &MediaItem, &PathBuf)> = missing
        .iter()
        .flat_map(|m| {
            files
                .iter()
                .filter(|f| f.file_name() == m.path.file_name() && !taken.contains(f.as_path()))
                .map(move |f| (alike(&m.path, f), *m, f))
        })
        .collect();
    pairs.sort_by_key(|x| std::cmp::Reverse(x.0));
    let mut out: Vec<(&MediaItem, &PathBuf)> = vec![];
    for (_, m, f) in pairs {
        if !out.iter().any(|(n, g)| n.id == m.id || (*g == f && n.path != m.path)) {
            out.push((m, f));
        }
    }
    out.into_iter().map(|(m, f)| (m.id, f.clone())).collect()
}
/// Uses what [`find_missing`] found. The light copy belonged to the old file, so it is forgotten.
pub fn relink(p: &mut Project, dir: &Path) -> usize {
    let found = find_missing(p, dir);
    for (id, path) in &found {
        if let Some(m) = p.media.iter_mut().find(|m| m.id == *id) {
            m.path = path.clone();
            m.proxy = None;
        }
    }
    found.len()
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
        p.media.push(MediaItem {
            id: ids::MediaId::new(),
            name: "a".into(),
            path: media.clone(),
            kind: MediaKind::Video,
            info: MediaInfo::default(),
            proxy: None,
        });
        p.scenes.push(Scene3D::new("e"));
        let mut lut = Effect::new("lut").unwrap();
        lut.set("file", ParamValue::File(Some(d.path().join("x.cube"))));
        let t = p.seq().video[0].id;
        let mut c = Clip::new(
            "t",
            Source::Text(TextSource::default()),
            crate::Time::ZERO,
            crate::Time::from_secs(1.0),
        );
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
    fn item(path: PathBuf) -> MediaItem {
        MediaItem {
            id: ids::MediaId::new(),
            name: "x".into(),
            path,
            kind: MediaKind::Video,
            info: MediaInfo::default(),
            proxy: Some("/cache/x.mp4".into()),
        }
    }
    #[test]
    fn cameras_repeat_names() {
        let d = tempfile::tempdir().unwrap();
        for c in ["nuevo/A", "nuevo/B"] {
            std::fs::create_dir_all(d.path().join(c)).unwrap();
        }
        let mut p = Project::default();
        p.media = vec![item("/viejo/A/C0001.MP4".into()), item("/viejo/B/C0001.MP4".into())];
        std::fs::write(d.path().join("nuevo/B/C0001.MP4"), b"b").unwrap();
        assert_eq!(relink(&mut p, d.path()), 1);
        assert_eq!(
            (p.media[0].path.to_str(), p.media[1].path.clone(), p.media[1].proxy.clone()),
            (Some("/viejo/A/C0001.MP4"), d.path().join("nuevo/B/C0001.MP4"), None)
        );
        // The file of B is in use: it is not offered to A either.
        assert_eq!(relink(&mut p, d.path()), 0);
        std::fs::write(d.path().join("nuevo/A/C0001.MP4"), b"a").unwrap();
        assert_eq!((relink(&mut p, d.path()), missing_media(&p).len()), (1, 0));
    }
    #[test]
    fn damaged_values_are_refused() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("p.montaje");
        let mut p = Project::default();
        save(&p, &f).unwrap();
        let good = std::fs::read_to_string(&f).unwrap();
        let t = p.seq().video[0].id;
        let mut c = Clip::new(
            "t",
            Source::Text(TextSource::default()),
            crate::Time::ZERO,
            crate::Time::from_secs(1.0),
        );
        c.transform.opacity = f32::NAN.into();
        p.seq_mut().place(t, c, crate::ops::PlaceMode::Overwrite).unwrap();
        assert!(save(&p, &f).is_err());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), good, "the good file stays");
        let mut v: serde_json::Value = serde_json::from_str(&good).unwrap();
        v["project"]["sequences"][0]["settings"]["fps"]["num"] = 0.into();
        std::fs::write(&f, v.to_string()).unwrap();
        assert!(load(&f).is_err());
    }
}
