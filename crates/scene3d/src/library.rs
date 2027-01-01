//! Loaded models and generated shapes, and the list of meshes a scene shows at an instant.
use crate::{import, model::*, shapes};
use anyhow::{Result, anyhow};
use glam::Mat4;
use parking_lot::Mutex;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};
use ve_core::*;

type Entry = (Option<SystemTime>, Result<Arc<Model>, String>);

/// Models already read, shared between threads. Files are read again when they change on disk.
///
/// Loading takes a while with big files. Call [`ModelCache::load`] from a background thread before the first
/// picture to avoid a pause in the interface.
#[derive(Clone, Default)]
pub struct ModelCache(Arc<Shared>);
#[derive(Default)]
struct Shared {
    models: Mutex<HashMap<PathBuf, Entry>>,
    busy: Mutex<HashSet<PathBuf>>,
    problems: Mutex<Vec<String>>,
}
impl ModelCache {
    /// The model if it is in memory; otherwise a thread begins to read it.
    fn get_soon(&self, path: &Path) -> Option<Result<Arc<Model>>> {
        let time = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        if let Some((t, m)) = self.0.models.lock().get(path)
            && *t == time
        {
            return Some(m.clone().map_err(|e| anyhow!(e)));
        }
        if self.0.busy.lock().insert(path.into()) {
            let (cache, p) = (self.clone(), path.to_path_buf());
            let read = move || {
                let _ = cache.get(&p);
                cache.0.busy.lock().remove(&p);
            };
            if let Err(e) = std::thread::Builder::new().name("modelo".into()).spawn(read) {
                log::error!("no se pudo crear un hilo: {e}");
                self.0.busy.lock().remove(path);
                return Some(self.get(path));
            }
        }
        None
    }
    pub(crate) fn get(&self, path: &Path) -> Result<Arc<Model>> {
        let time = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        if let Some((t, m)) = self.0.models.lock().get(path)
            && *t == time
        {
            return m.clone().map_err(|e| anyhow!(e));
        }
        let m = import::load(path).map(Arc::new).map_err(|e| format!("{e:#}"));
        if let Err(e) = &m {
            log::warn!("{e}");
            self.0.problems.lock().push(e.clone());
        }
        self.0.models.lock().insert(path.into(), (time, m.clone()));
        m.map_err(|e| anyhow!(e))
    }
    /// Reads a model if it is not there yet, and describes it.
    pub fn load(&self, path: &Path) -> Result<Arc<ModelInfo>> {
        Ok(self.get(path)?.info.clone())
    }
    /// Pixels of `TextureRef::Embedded(index)` of a model, at their own size.
    pub fn texture(&self, path: &Path, index: usize) -> Result<image::RgbaImage> {
        import::decode(&self.get(path)?.images, index, u32::MAX)
    }
}

pub struct Item<'a> {
    pub node: &'a Node,
    pub world: Mat4,
    pub model: Arc<Model>,
    pub pose: Pose,
    /// Opacity of a shadow catcher; `None` for things that are seen.
    pub catcher: Option<f32>,
}
impl Item<'_> {
    /// Editable material in use and the file's extra settings.
    pub fn material(&self, i: usize) -> Option<(&Material, &FileMaterial)> {
        let file = self.model.materials.get(i)?;
        Some((
            match &self.node.kind {
                NodeKind::Shape { material, .. } => material,
                NodeKind::Model(m) => m.materials.get(&i).unwrap_or(&file.mat),
                _ => &file.mat,
            },
            file,
        ))
    }
    /// World box of everything in the item.
    pub fn bounds(&self) -> Aabb {
        self.model
            .parts
            .iter()
            .map(|p| {
                self.model
                    .part_bounds(p, &self.pose, self.model.joint_matrices(p, &self.pose).as_deref())
                    .transformed(&self.world)
            })
            .fold(Aabb::EMPTY, Aabb::union)
    }
}

/// Seconds inside a file's animation for a scene time.
fn animation_time(a: &ModelAnimation, t: Time, duration: f32) -> f32 {
    let s = t.secs() * a.speed as f64 + a.offset.secs();
    (if a.looped && duration > 0.0 { s.rem_euclid(duration as f64) } else { s.clamp(0.0, duration as f64) })
        as f32
}

#[derive(Default)]
pub struct Library {
    pub models: ModelCache,
    shapes: HashMap<String, Arc<Model>>,
    /// Do not wait for files: what is still being read is left out and `pending` says so.
    pub background: bool,
    pub pending: bool,
}
impl Library {
    /// Files that could not be read since the last call.
    pub fn take_problems(&mut self) -> Vec<String> {
        std::mem::take(&mut *self.models.0.problems.lock())
    }
    fn shape(&mut self, s: &Shape) -> Arc<Model> {
        // Every letter typed in a title makes a new mesh.
        if self.shapes.len() > 64 {
            self.shapes.clear();
        }
        self.shapes
            .entry(format!("{s:?}"))
            .or_insert_with(|| Arc::new(Model::single(shapes::build(s), Material::default())))
            .clone()
    }
    /// Posed mesh of one node, or nothing if it has none or its file cannot be read.
    pub fn item<'a>(
        &mut self,
        project: &Project,
        scene: &'a Scene3D,
        node: &'a Node,
        t: Time,
    ) -> Option<Item<'a>> {
        let (model, anim, catcher) = match &node.kind {
            NodeKind::Model(m) => {
                let path = &project.media(m.media)?.path;
                let model = if self.background {
                    let Some(r) = self.models.get_soon(path) else {
                        self.pending = true;
                        return None;
                    };
                    r.ok()?
                } else {
                    self.models.get(path).ok()?
                };
                let anim = m.animation.as_ref().and_then(|a| {
                    Some((a.index, animation_time(a, t, model.animations.get(a.index)?.duration)))
                });
                (model, anim, None)
            }
            NodeKind::Shape { shape, .. } => (self.shape(shape), None, None),
            NodeKind::ShadowCatcher { opacity } => {
                (self.shape(&Shape::Plane), None, Some(opacity.at(t).clamp(0.0, 1.0)))
            }
            NodeKind::Empty | NodeKind::Light(_) | NodeKind::Camera(_) => return None,
        };
        let pose = model.pose(anim);
        Some(Item { node, world: scene.world_matrix(node.id, t), model, pose, catcher })
    }
    pub fn items<'a>(&mut self, project: &Project, scene: &'a Scene3D, t: Time) -> Vec<Item<'a>> {
        scene
            .nodes
            .iter()
            .filter(|n| is_shown(scene, n))
            .filter_map(|n| self.item(project, scene, n, t))
            .collect()
    }
}

/// A hidden parent hides everything under it.
pub fn is_shown(scene: &Scene3D, n: &Node) -> bool {
    let mut cur = Some(n);
    for _ in 0..=scene.nodes.len() {
        let Some(c) = cur else { break };
        if !c.visible {
            return false;
        }
        cur = c.parent.and_then(|p| scene.node(p));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn animation_clock() {
        let a = |speed, offset, looped| ModelAnimation {
            index: 0,
            speed,
            offset: Time::from_secs(offset),
            looped,
        };
        let t = Time::from_secs(2.5);
        assert_eq!(animation_time(&a(1.0, 0.0, true), t, 2.0), 0.5);
        assert_eq!(animation_time(&a(1.0, 0.0, false), t, 2.0), 2.0);
        assert_eq!(animation_time(&a(2.0, 0.25, true), t, 2.0), 1.25);
        assert_eq!(animation_time(&a(-1.0, 0.0, true), t, 2.0), 1.5);
        assert_eq!(animation_time(&a(1.0, 0.0, true), t, 0.0), 0.0);
    }
}
