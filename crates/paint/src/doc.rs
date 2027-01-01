//! The document: layers, history and settings.
use crate::{composite::Cache, layer::*, material::*, mesh::MeshIndex, noise::Noise, stroke::Stroke};
use anyhow::{Context, Result, bail, ensure};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, path::Path, sync::Arc};
use ve_core::BlendMode;

/// Identifies a layer inside its document, also after undoing.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub struct LayerId(pub(crate) u64);

/// Sizes the engine works with: powers of two from 256 to 4096.
pub(crate) fn valid_size(s: u32) -> u32 {
    s.clamp(256, 4096).next_power_of_two()
}

/// Everything undo brings back. Cloning it is cheap: the pixels are shared.
#[derive(Clone, Debug)]
pub(crate) struct State {
    /// From bottom to top.
    pub layers: Vec<Arc<Layer>>,
    pub active: Option<LayerId>,
    pub background: PaintMaterial,
    pub height_scale: f32,
    pub wrap: bool,
    /// Different for each state of the document, to know if there is something to save.
    pub stamp: u64,
}
impl State {
    pub fn index(&self, id: LayerId) -> Option<usize> {
        self.layers.iter().position(|l| l.id == id)
    }
    fn layer_mut(&mut self, id: LayerId) -> Result<&mut Layer> {
        let i = self.index(id).context("la capa ya no existe")?;
        Ok(Arc::make_mut(&mut self.layers[i]))
    }
    /// Channels that some visible layer touches.
    pub fn channels(&self) -> Channels {
        self.layers.iter().filter(|l| l.visible).fold(Channels::NONE, |c, l| c.union(l.channels()))
    }
}

struct Entry {
    state: State,
    bytes: usize,
    label: &'static str,
    /// Edits of the same thing in a row (dragging a slider) make one step.
    tag: Option<(LayerId, &'static str)>,
}

/// A texture being painted. See the crate documentation for an example.
pub struct PaintDoc {
    pub(crate) size: u32,
    pub(crate) state: State,
    pub(crate) cache: Cache,
    pub(crate) stroke: Option<Stroke>,
    pub(crate) revision: u64,
    undo: VecDeque<Entry>,
    redo: Vec<Entry>,
    sealed: bool,
    limit: usize,
    next: u64,
    saved: u64,
}

impl PaintDoc {
    /// Empty document with one paint layer. `size` is rounded to a power of two between 256 and 4096.
    pub fn new(size: u32) -> Self {
        let l = Layer::new(LayerId(1), "Capa 1", LayerKind::Paint);
        Self::from_state(
            size,
            State {
                active: Some(l.id),
                layers: vec![Arc::new(l)],
                background: PaintMaterial::BLANK,
                height_scale: 0.02,
                wrap: true,
                stamp: 1,
            },
        )
    }
    pub(crate) fn from_state(size: u32, mut state: State) -> Self {
        let size = valid_size(size);
        state.stamp = 1;
        let next = state.layers.iter().map(|l| l.id.0).max().unwrap_or(0).saturating_add(1).max(2);
        Self {
            size,
            cache: Cache::new(size),
            stroke: None,
            revision: 1,
            undo: VecDeque::new(),
            redo: vec![],
            sealed: true,
            limit: 512 << 20,
            next,
            saved: 1,
            state,
        }
    }

    pub fn size(&self) -> u32 {
        self.size
    }
    /// Grows with every visible change, also during a stroke: when it changes, ask for [`Self::maps`] again.
    pub fn revision(&self) -> u64 {
        self.revision
    }
    /// There are changes that are not in the file. Undoing back to the saved point makes it false again.
    pub fn is_dirty(&self) -> bool {
        self.stroke.is_some() || self.state.stamp != self.saved
    }
    pub(crate) fn mark_saved(&mut self) {
        self.saved = self.state.stamp;
        self.sealed = true;
    }

    // ---- Layers

    /// From bottom to top.
    pub fn layers(&self) -> impl DoubleEndedIterator<Item = &Layer> + ExactSizeIterator {
        self.state.layers.iter().map(|l| &**l)
    }
    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        self.state.index(id).map(|i| &*self.state.layers[i])
    }
    /// The one that strokes paint on.
    pub fn active_layer(&self) -> Option<LayerId> {
        self.state.active
    }
    /// Not an undo step.
    pub fn set_active_layer(&mut self, id: LayerId) {
        if self.state.index(id).is_some() {
            self.end_stroke();
            self.state.active = Some(id);
        }
    }

    /// New layer over the active one. It becomes the active one.
    pub fn add_layer(&mut self, name: &str, kind: LayerKind) -> LayerId {
        self.end_stroke();
        let mut l = Layer::new(self.new_id(), name, kind);
        l.rebuild(self.size, None);
        self.insert(l, "Añadir capa")
    }
    /// Same picture without history, to write it from another thread. The pixels are shared, so it costs nothing.
    pub fn copy(&self) -> Self {
        Self::from_state(self.size, self.state.clone())
    }
    pub fn add_paint_layer(&mut self) -> LayerId {
        let n = self.free_name("Capa");
        self.add_layer(&n, LayerKind::Paint)
    }
    pub fn add_fill_layer(&mut self, m: PaintMaterial) -> LayerId {
        let n = self.free_name("Relleno");
        self.add_layer(&n, LayerKind::Fill(m))
    }
    /// With a mesh the pattern follows the surface of the model and has no seams. That pattern is kept in the file.
    pub fn add_noise_layer(&mut self, noise: Noise, mesh: Option<&MeshIndex>) -> Result<LayerId> {
        let n = self.free_name("Ruido");
        self.add_named_noise_layer(&n, noise, mesh)
    }
    /// Same with a name of its own.
    pub fn add_named_noise_layer(
        &mut self,
        name: &str,
        noise: Noise,
        mesh: Option<&MeshIndex>,
    ) -> Result<LayerId> {
        self.check_mesh(mesh)?;
        self.end_stroke();
        let mut l = Layer::new(self.new_id(), name, LayerKind::Noise(noise));
        l.rebuild(self.size, mesh);
        Ok(self.insert(l, "Añadir ruido"))
    }
    /// Picture as a layer, centred and as large as fits.
    pub fn add_image_layer(&mut self, name: &str, pixels: RgbaImage, channel: Channel) -> LayerId {
        self.add_layer(name, LayerKind::Image(ImageSource::new(pixels, channel)))
    }
    /// Same from a file.
    pub fn import_image(&mut self, path: &Path, channel: Channel) -> Result<LayerId> {
        let img = image::ImageReader::open(path)
            .and_then(|r| r.with_guessed_format())
            .with_context(|| format!("no se pudo abrir {}", path.display()))?
            .decode()
            .with_context(|| format!("no se pudo leer la imagen {}", path.display()))?;
        let name = path.file_stem().map_or("Imagen".into(), |s| s.to_string_lossy().into_owned());
        Ok(self.add_image_layer(&name, img.to_rgba8(), channel))
    }
    pub fn remove_layer(&mut self, id: LayerId) -> Result<()> {
        self.edit("Quitar capa", None, |s| {
            let i = s.index(id).context("la capa ya no existe")?;
            s.layers.remove(i);
            if s.active == Some(id) {
                s.active = s.layers.get(i.saturating_sub(1)).map(|l| l.id);
            }
            Ok(())
        })
    }
    /// The copy goes just above and becomes the active one.
    pub fn duplicate_layer(&mut self, id: LayerId) -> Result<LayerId> {
        let new = self.new_id();
        self.edit("Duplicar capa", None, |s| {
            let i = s.index(id).context("la capa ya no existe")?;
            let mut l = (*s.layers[i]).clone();
            (l.id, l.name) = (new, format!("{} copia", l.name));
            s.layers.insert(i + 1, Arc::new(l));
            s.active = Some(new);
            Ok(new)
        })
    }
    /// `index` counts from the bottom, once the layer is out of its old place.
    pub fn move_layer(&mut self, id: LayerId, index: usize) -> Result<()> {
        if self.state.index(id) == Some(index.min(self.state.layers.len().saturating_sub(1))) {
            return Ok(());
        }
        self.edit("Mover capa", None, |s| {
            let i = s.index(id).context("la capa ya no existe")?;
            let l = s.layers.remove(i);
            s.layers.insert(index.min(s.layers.len()), l);
            Ok(())
        })
    }
    pub fn rename_layer(&mut self, id: LayerId, name: &str) -> Result<()> {
        self.set(id, "Cambiar nombre", false, |l| &mut l.name, name.to_owned())
    }
    pub fn set_visible(&mut self, id: LayerId, v: bool) -> Result<()> {
        self.set(id, "Visibilidad", false, |l| &mut l.visible, v)
    }
    pub fn set_opacity(&mut self, id: LayerId, v: f32) -> Result<()> {
        self.set(
            id,
            "Opacidad",
            true,
            |l| &mut l.opacity,
            if v.is_finite() { v.clamp(0.0, 1.0) } else { 1.0 },
        )
    }
    pub fn set_blend(&mut self, id: LayerId, v: BlendMode) -> Result<()> {
        self.set(id, "Modo de mezcla", false, |l| &mut l.blend, v)
    }
    /// Show it only where the first layer below without clipping has something.
    pub fn set_clip(&mut self, id: LayerId, v: bool) -> Result<()> {
        self.set(id, "Recortar con la capa de abajo", false, |l| &mut l.clip, v)
    }
    pub fn set_lock_alpha(&mut self, id: LayerId, v: bool) -> Result<()> {
        self.set(id, "Bloquear transparencia", false, |l| &mut l.lock_alpha, v)
    }
    /// New material for a fill layer.
    pub fn set_fill(&mut self, id: LayerId, m: PaintMaterial) -> Result<()> {
        ensure!(
            matches!(self.layer(id).map(|l| &l.kind), Some(LayerKind::Fill(_))),
            "no es una capa de relleno"
        );
        self.set(id, "Cambiar relleno", true, |l| &mut l.kind, LayerKind::Fill(m))
    }
    /// New settings for a noise layer. A pattern made over a model needs the mesh again, unless only the materials change.
    pub fn set_noise(&mut self, id: LayerId, noise: Noise, mesh: Option<&MeshIndex>) -> Result<()> {
        self.check_mesh(mesh)?;
        let size = self.size;
        let Some(Layer { kind: LayerKind::Noise(old), on_surface, .. }) = self.layer(id) else {
            bail!("no es una capa de ruido")
        };
        let (same, surface) = (old.same_pattern(&noise), *on_surface);
        let rebuild = !same || (mesh.is_some() && !surface);
        ensure!(
            !(rebuild && surface && mesh.is_none()),
            "este ruido sigue la forma de un modelo: abre el modelo para cambiarlo"
        );
        self.edit("Cambiar ruido", Some((id, "noise")), |s| {
            let l = s.layer_mut(id)?;
            l.kind = LayerKind::Noise(noise);
            if rebuild {
                l.rebuild(size, mesh);
            }
            Ok(())
        })
    }
    /// Move, resize or turn the picture of an image layer.
    pub fn set_placement(&mut self, id: LayerId, p: Placement) -> Result<()> {
        let size = self.size;
        self.edit("Mover imagen", Some((id, "placement")), |s| {
            let l = s.layer_mut(id)?;
            let LayerKind::Image(i) = &mut l.kind else { bail!("no es una capa de imagen") };
            i.placement = p;
            l.rebuild(size, None);
            Ok(())
        })
    }
    /// Turn a fill, noise or image layer into pixels that can be painted.
    pub fn rasterize_layer(&mut self, id: LayerId) -> Result<()> {
        let size = self.size;
        if self.layer(id).is_some_and(|l| l.kind == LayerKind::Paint) {
            return Ok(());
        }
        self.edit("Convertir en pintura", None, |s| {
            s.layer_mut(id)?.rasterize(size);
            Ok(())
        })
    }
    /// Empty a paint layer.
    pub fn clear_layer(&mut self, id: LayerId) -> Result<()> {
        self.edit("Vaciar capa", None, |s| {
            let l = s.layer_mut(id)?;
            ensure!(l.kind == LayerKind::Paint, NOT_PAINTABLE);
            l.planes = Default::default();
            Ok(())
        })
    }
    /// Join a layer with the one below. The result keeps the name and blend mode of the one below.
    pub fn merge_down(&mut self, id: LayerId) -> Result<()> {
        let size = self.size;
        self.edit("Combinar hacia abajo", None, |s| {
            let i = s.index(id).context("la capa ya no existe")?;
            ensure!(i > 0, "no hay ninguna capa debajo");
            let (low, top) = (&s.layers[i - 1], &s.layers[i]);
            ensure!(low.visible && top.visible, "muestra las dos capas antes de combinarlas");
            ensure!(
                top.clip || !low.clip,
                "la capa de abajo está recortada y esta no: quita el recorte antes de combinarlas"
            );
            let mut out = (**low).clone();
            out.rasterize(size);
            // The lowest layer has nothing to be clipped to.
            let clip = top.clip && (i == 1 || !low.clip);
            crate::composite::merge(&mut out, low, top, clip, size);
            out.opacity = 1.0;
            s.active = Some(out.id);
            s.layers[i - 1] = Arc::new(out);
            s.layers.remove(i);
            Ok(())
        })
    }

    // ---- Settings of the whole texture

    /// What there is where nothing was painted.
    pub fn background(&self) -> PaintMaterial {
        self.state.background
    }
    /// Values missing in `m` keep the ones of [`PaintMaterial::BLANK`]. A transparent colour makes a transparent texture.
    pub fn set_background(&mut self, m: PaintMaterial) -> Result<()> {
        let m = m.or(PaintMaterial::BLANK);
        if m == self.state.background {
            return Ok(());
        }
        self.edit("Cambiar fondo", Some((LayerId(0), "background")), |s| {
            s.background = m;
            Ok(())
        })
    }
    /// How high the relief is: distance between height 0 and 1, as a fraction of the side of the texture.
    pub fn height_scale(&self) -> f32 {
        self.state.height_scale
    }
    pub fn set_height_scale(&mut self, v: f32) -> Result<()> {
        ensure!(v.is_finite(), "valor no válido");
        if v == self.state.height_scale {
            return Ok(());
        }
        self.edit("Cambiar relieve", Some((LayerId(0), "height")), |s| {
            s.height_scale = v.clamp(-1.0, 1.0);
            Ok(())
        })
    }
    /// Do opposite sides of the texture touch? Decides the relief at the borders. On by default.
    pub fn wraps(&self) -> bool {
        self.state.wrap
    }
    pub fn set_wraps(&mut self, v: bool) -> Result<()> {
        if v == self.state.wrap {
            return Ok(());
        }
        self.edit("Cambiar repetición", None, |s| {
            s.wrap = v;
            Ok(())
        })
    }

    // ---- History

    pub fn can_undo(&self) -> bool {
        self.stroke.is_some() || !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        self.stroke.is_none() && !self.redo.is_empty()
    }
    /// What undo would take back, for the menu.
    pub fn undo_label(&self) -> Option<&'static str> {
        self.undo.back().map(|e| e.label)
    }
    pub fn redo_label(&self) -> Option<&'static str> {
        self.redo.last().map(|e| e.label)
    }
    /// False if there was nothing to undo. A stroke in progress is finished first.
    pub fn undo(&mut self) -> bool {
        self.end_stroke();
        let Some(e) = self.undo.pop_back() else { return false };
        let back = self.restore(e);
        self.redo.push(back);
        true
    }
    pub fn redo(&mut self) -> bool {
        self.end_stroke();
        let Some(e) = self.redo.pop() else { return false };
        let back = self.restore(e);
        self.undo.push_back(back);
        true
    }
    fn restore(&mut self, mut e: Entry) -> Entry {
        // Looking at another layer is not an edit: keep it if it still exists.
        if let Some(a) = self.state.active.filter(|a| e.state.index(*a).is_some()) {
            e.state.active = Some(a);
        }
        std::mem::swap(&mut self.state, &mut e.state);
        self.cache.mark_difference(&e.state, &self.state);
        self.revision += 1;
        self.sealed = true;
        e
    }
    /// The next change is a new undo step even if it is like the last one: call it when a slider is released.
    pub fn finish_edit(&mut self) {
        self.sealed = true;
    }
    /// Memory for undo, 512 MiB at first. The last step is always kept.
    pub fn set_undo_memory(&mut self, bytes: usize) {
        self.limit = bytes;
        self.forget();
    }
    pub fn undo_memory(&self) -> usize {
        self.undo.iter().chain(&self.redo).map(|e| e.bytes).sum()
    }

    fn forget(&mut self) {
        let mut total = self.undo_memory();
        while total > self.limit && self.undo.len() > 1 {
            if let Some(e) = self.undo.pop_front() {
                total -= e.bytes;
            }
        }
    }
    /// Keep `old` as the step before the current state.
    pub(crate) fn push_history(
        &mut self,
        old: State,
        label: &'static str,
        tag: Option<(LayerId, &'static str)>,
    ) {
        self.state.stamp = self.new_id().0;
        self.redo.clear();
        let same = !self.sealed && tag.is_some() && self.undo.back().is_some_and(|e| e.tag == tag);
        self.sealed = false;
        if same {
            if let Some(e) = self.undo.back_mut() {
                e.bytes = weight(&e.state, &self.state);
            }
        } else {
            self.undo.push_back(Entry { bytes: weight(&old, &self.state), state: old, label, tag });
        }
        self.forget();
    }
    pub(crate) fn edit<R>(
        &mut self,
        label: &'static str,
        tag: Option<(LayerId, &'static str)>,
        f: impl FnOnce(&mut State) -> Result<R>,
    ) -> Result<R> {
        self.end_stroke();
        let old = self.state.clone();
        match f(&mut self.state) {
            Ok(r) => {
                self.cache.mark_difference(&old, &self.state);
                self.revision += 1;
                self.push_history(old, label, tag);
                Ok(r)
            }
            Err(e) => {
                self.state = old;
                Err(e)
            }
        }
    }
    /// Change one setting. `slide`: several changes in a row are one undo step.
    fn set<T: PartialEq>(
        &mut self,
        id: LayerId,
        label: &'static str,
        slide: bool,
        field: fn(&mut Layer) -> &mut T,
        v: T,
    ) -> Result<()> {
        self.end_stroke();
        let i = self.state.index(id).context("la capa ya no existe")?;
        let mut l = (*self.state.layers[i]).clone();
        if *field(&mut l) == v {
            return Ok(());
        }
        *field(&mut l) = v;
        self.edit(label, slide.then_some((id, label)), |s| {
            s.layers[i] = Arc::new(l);
            Ok(())
        })
    }
    fn insert(&mut self, l: Layer, label: &'static str) -> LayerId {
        let (id, old) = (l.id, self.state.clone());
        let at =
            self.state.active.and_then(|a| self.state.index(a)).map_or(self.state.layers.len(), |i| i + 1);
        self.state.layers.insert(at, Arc::new(l));
        self.state.active = Some(id);
        self.cache.mark_difference(&old, &self.state);
        self.revision += 1;
        self.push_history(old, label, None);
        id
    }
    fn new_id(&mut self) -> LayerId {
        self.next += 1;
        LayerId(self.next)
    }
    fn free_name(&self, base: &str) -> String {
        (1..)
            .map(|i| format!("{base} {i}"))
            .find(|n| self.state.layers.iter().all(|l| l.name != *n))
            .unwrap_or_default()
    }
    pub(crate) fn check_mesh(&self, mesh: Option<&MeshIndex>) -> Result<()> {
        ensure!(
            mesh.is_none_or(|m| m.size() == self.size),
            "el modelo se preparó para una textura de otro tamaño"
        );
        Ok(())
    }
    /// Index of the active layer if it can be painted, or the reason why not.
    pub(crate) fn paintable(&self) -> Result<usize> {
        let i = self.state.active.and_then(|a| self.state.index(a)).context("elige una capa para pintar")?;
        let l = &self.state.layers[i];
        ensure!(l.kind == LayerKind::Paint, NOT_PAINTABLE);
        ensure!(l.visible, "la capa está oculta: muéstrala para pintar en ella");
        Ok(i)
    }
}

const NOT_PAINTABLE: &str = "esta capa no se puede pintar: crea una capa de pintura o convierte esta";

/// Memory that one of the states holds and the other does not, the larger of both.
fn weight(a: &State, b: &State) -> usize {
    let only = |a: &State, b: &State| {
        let have: std::collections::HashSet<_> = b
            .layers
            .iter()
            .filter(|l| !a.layers.iter().any(|m| Arc::ptr_eq(l, m)))
            .flat_map(|l| l.tiles().map(|t| t.as_ptr()))
            .collect();
        a.layers
            .iter()
            .filter(|l| !b.layers.iter().any(|m| Arc::ptr_eq(l, m)))
            .flat_map(|l| l.tiles())
            .filter(|t| !have.contains(&t.as_ptr()))
            .map(|t| t.len() * 2)
            .sum::<usize>()
    };
    only(a, b).max(only(b, a)).max(1024)
}
