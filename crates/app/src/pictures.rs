//! Thumbnails and the preview as egui textures.
use egui::{ColorImage, TextureHandle, TextureOptions};
use std::collections::HashMap;
use ve_core::{MediaId, Time};
use ve_engine::Engine;
use ve_gpu::GpuImage;

const LIMIT: usize = 900;

struct Entry {
    tex: TextureHandle,
    used: u64,
}

/// Textures that were already sent to the GPU.
#[derive(Default)]
pub struct Pictures {
    thumbs: HashMap<(MediaId, i64, u32), Entry>,
    preview: Option<(wgpu::Texture, egui::TextureId)>,
    frame: u64,
    /// Something was asked for and is not ready.
    waiting: bool,
    /// Last time something arrived or the user did something, in seconds.
    progress: f64,
}

impl Pictures {
    /// Thumbnail at a source time, `height` pixels tall, if it is ready.
    pub fn thumb(
        &mut self,
        ctx: &egui::Context,
        engine: &mut Engine,
        media: MediaId,
        t: Time,
        height: u32,
    ) -> Option<TextureHandle> {
        let key = (media, t.0, height);
        if let Some(e) = self.thumbs.get_mut(&key) {
            e.used = self.frame;
            return Some(e.tex.clone());
        }
        let Some(img) = engine
            .thumbnail(media, t, height)
            .filter(|i| i.width > 0 && i.rgba.len() == (i.width * i.height * 4) as usize)
        else {
            self.waiting = true;
            return None;
        };
        let c = ColorImage::from_rgba_unmultiplied([img.width as usize, img.height as usize], &img.rgba);
        let tex = ctx.load_texture("thumb", c, TextureOptions::LINEAR);
        self.progress = ctx.input(|i| i.time);
        self.thumbs.insert(key, Entry { tex: tex.clone(), used: self.frame });
        Some(tex)
    }
    /// A waveform or something similar is missing.
    pub fn wait(&mut self) {
        self.waiting = true;
    }
    /// Forgets every thumbnail.
    pub fn clear(&mut self) {
        self.thumbs.clear();
    }
    /// Forget what was read from a file that changed.
    pub fn forget(&mut self, media: MediaId) {
        self.thumbs.retain(|k, _| k.0 != media);
    }

    /// The engine's picture as an egui texture.
    pub fn preview(&mut self, rs: &eframe::egui_wgpu::RenderState, img: &GpuImage) -> egui::TextureId {
        if let Some((t, id)) = &self.preview
            && *t == img.texture
        {
            return *id;
        }
        let mut r = rs.renderer.write();
        let f = wgpu::FilterMode::Linear;
        let id = match self.preview.take() {
            Some((_, id)) => {
                r.update_egui_texture_from_wgpu_texture(&rs.device, &img.view, f, id);
                id
            }
            None => r.register_native_texture(&rs.device, &img.view, f),
        };
        self.preview = Some((img.texture.clone(), id));
        id
    }

    /// Call once per frame. Returns whether to look again soon.
    pub fn end_frame(&mut self, ctx: &egui::Context) -> bool {
        self.frame += 1;
        if self.thumbs.len() > LIMIT {
            let mut ages: Vec<_> = self.thumbs.values().map(|e| e.used).collect();
            ages.sort_unstable();
            let cut = ages[self.thumbs.len() - LIMIT * 3 / 4];
            let now = self.frame;
            self.thumbs.retain(|_, e| e.used >= cut || e.used + 2 > now);
        }
        let now = ctx.input(|i| {
            if !i.events.is_empty() {
                self.progress = i.time;
            }
            i.time
        });
        // What never arrives (a damaged file) must not keep the program awake.
        std::mem::take(&mut self.waiting) && now - self.progress < 6.0
    }
}
