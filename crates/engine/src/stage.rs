//! Everything needed to draw one frame of a sequence: compositor, 3D and painted textures. Preview and export use
//! this same type, which is what keeps them identical.
use anyhow::Result;
use std::collections::{HashMap, HashSet};
use ve_core::*;
use ve_gpu::{Gpu, GpuImage, PaintedMaps};
use ve_paint::PaintDoc;
use ve_render::{Compositor, FrameUploader, RenderOptions, SceneSource};
use ve_scene3d::{SceneAssets, SceneRenderer, SceneView};

pub struct Stage {
    gpu: Gpu,
    compositor: Compositor,
    world: World,
}
/// The part that draws 3D, apart so the compositor can call it while it works.
struct World {
    gpu: Gpu,
    scenes: SceneRenderer,
    uploader: FrameUploader,
    docs: Docs,
}

/// Painted textures in memory. `lost` are those whose file should exist and does not.
#[derive(Default)]
struct Docs {
    open: HashMap<TextureId, Option<PaintDoc>>,
    lost: HashSet<TextureId>,
    problems: Vec<String>,
}

/// Pictures for videos used as textures, next to the painted documents.
struct Assets<'a> {
    gpu: &'a Gpu,
    project: &'a Project,
    docs: &'a mut Docs,
    uploader: &'a mut FrameUploader,
    frames: &'a mut dyn FrameSource,
}
impl SceneAssets for Assets<'_> {
    fn painted(&mut self, id: TextureId) -> Option<PaintedMaps> {
        Some(doc(self.docs, self.project, id)?.maps(self.gpu))
    }
    fn video(&mut self, media: MediaId, t: Time) -> Option<GpuImage> {
        let f = self.frames.frame(media, t)?;
        Some(self.uploader.upload(&f))
    }
}
fn doc<'a>(docs: &'a mut Docs, p: &Project, id: TextureId) -> Option<&'a mut PaintDoc> {
    docs.open
        .entry(id)
        .or_insert_with(|| {
            let item = p.texture(id)?;
            if !item.path.exists() {
                // One that was just created has no file until the project is saved.
                if !docs.lost.contains(&id) {
                    return Some(PaintDoc::new(item.size));
                }
                docs.problems.push(format!(
                    "falta el archivo de la textura «{}»: {}",
                    item.name,
                    item.path.display()
                ));
                return None;
            }
            PaintDoc::load(&item.path)
                .inspect_err(|e| {
                    log::error!("textura {}: {e:#}", item.name);
                    docs.problems.push(format!("no se pudo leer la textura «{}»: {e:#}", item.name));
                })
                .ok()
        })
        .as_mut()
}

/// Gives the compositor its 3D layers. `frames` is shared with the compositor through a second handle.
struct Bridge<'a> {
    world: &'a mut World,
    frames: &'a mut dyn FrameSource,
}
impl SceneSource for Bridge<'_> {
    fn scene(&mut self, project: &Project, scene: SceneId, t: Time, size: (u32, u32)) -> Option<GpuImage> {
        let s = project.scene(scene)?;
        Some(self.world.draw(
            &SceneView { project, scene: s, time: t, size, camera: None, backdrop: None, editor: None },
            self.frames,
        ))
    }
}
impl World {
    fn draw(&mut self, v: &SceneView, frames: &mut dyn FrameSource) -> GpuImage {
        let mut a = Assets {
            gpu: &self.gpu,
            project: v.project,
            docs: &mut self.docs,
            uploader: &mut self.uploader,
            frames,
        };
        self.scenes.render(v, &mut a)
    }
}

impl Stage {
    pub fn new(gpu: &Gpu) -> Self {
        Self {
            gpu: gpu.clone(),
            compositor: Compositor::new(gpu),
            world: World {
                gpu: gpu.clone(),
                scenes: SceneRenderer::new(gpu),
                uploader: FrameUploader::new(gpu),
                docs: Docs::default(),
            },
        }
    }
    /// One frame in the working format. `frames` and `more` read the same files; two handles avoid sharing a borrow.
    pub fn render(
        &mut self,
        p: &Project,
        seq: SequenceId,
        t: Time,
        opts: &RenderOptions,
        frames: &mut dyn FrameSource,
        more: &mut dyn FrameSource,
    ) -> GpuImage {
        self.world.uploader.next_picture();
        let mut b = Bridge { world: &mut self.world, frames: more };
        self.compositor.render(p, seq, t, opts, frames, &mut b)
    }
    /// A scene through any camera, with the editor's helpers and something behind it.
    pub fn render_scene(&mut self, v: &SceneView, frames: &mut dyn FrameSource) -> GpuImage {
        self.world.draw(v, frames)
    }
    pub fn scenes(&mut self) -> &mut SceneRenderer {
        &mut self.world.scenes
    }
    /// Document of a painted texture, loaded on first use.
    pub fn paint(&mut self, p: &Project, id: TextureId) -> Option<&mut PaintDoc> {
        doc(&mut self.world.docs, p, id)
    }
    /// Write the painted textures that changed.
    pub fn save_paint(&mut self, p: &Project) -> Result<()> {
        for (id, d) in &mut self.world.docs.open {
            if let (Some(d), Some(item)) = (d, p.texture(*id))
                && (d.is_dirty() || !item.path.exists())
            {
                if let Some(dir) = item.path.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                d.save(&item.path)?;
            }
        }
        Ok(())
    }
    /// Forget everything that belongs to a project.
    pub fn clear(&mut self) {
        self.world.docs = Docs::default();
    }
    /// The files of these textures have to exist from now on. One that does not is a problem, not an empty canvas.
    pub fn expect_textures(&mut self, p: &Project) {
        self.world.docs.lost = p.textures.iter().filter(|t| !t.path.exists()).map(|t| t.id).collect();
    }
    /// See [`SceneRenderer::set_background`].
    pub fn set_background(&mut self, on: bool) {
        self.world.scenes.set_background(on);
    }
    /// A model of the last pictures was still being read.
    pub fn take_pending(&mut self) -> bool {
        self.world.scenes.take_pending()
    }
    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }
    pub fn warnings(&mut self) -> Vec<String> {
        let mut w = self.compositor.take_warnings();
        w.append(&mut self.world.uploader.take_warnings());
        w.append(&mut self.world.scenes.take_problems());
        w.append(&mut self.world.docs.problems);
        w
    }
    /// The last picture lacks something that is still being read.
    pub fn is_incomplete(&self) -> bool {
        self.compositor.is_incomplete()
    }
    /// Changes whenever a painted texture does.
    pub fn paint_revision(&self) -> u64 {
        self.world
            .docs
            .open
            .values()
            .flatten()
            .map(|d| d.revision())
            .fold(0, |a, r| a.wrapping_mul(31).wrapping_add(r + 1))
    }
}
