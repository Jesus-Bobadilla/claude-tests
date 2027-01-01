//! Pictures of materials on the GPU.
use crate::{import, model::Model};
use image::RgbaImage;
use rayon::prelude::*;
use std::{collections::HashMap, path::PathBuf, sync::Arc, time::SystemTime};
use ve_core::{MediaId, Time};
use ve_gpu::{Gpu, GpuImage, linear_to_srgb, srgb_to_linear};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Usage {
    /// sRGB.
    Color,
    /// sRGB and its alpha matters: stored premultiplied so that filtering does not drag in hidden colours.
    Cutout,
    /// Numbers, not colours.
    Data,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Key {
    /// Address of the model, which the entry keeps alive, and image index.
    Embedded(usize, usize, Usage),
    File(PathBuf, Usage),
}

pub struct Loaded {
    pub image: GpuImage,
    pub has_alpha: bool,
}
struct Entry {
    tex: Option<Arc<Loaded>>,
    time: Option<SystemTime>,
    used: u64,
    _model: Option<Arc<Model>>,
}

#[derive(Default)]
pub struct Textures {
    /// Pictures that could not be read, for whoever asks.
    pub problems: Vec<String>,
    all: HashMap<Key, Entry>,
    videos: Vec<(MediaId, Time, GpuImage, u64)>,
}

fn premultiply(img: &mut RgbaImage) {
    let lin: Vec<f32> = (0..256).map(|i| srgb_to_linear(i as f32 / 255.0)).collect();
    let enc: Vec<u8> = (0..4096).map(|i| (linear_to_srgb(i as f32 / 4095.0) * 255.0 + 0.5) as u8).collect();
    img.par_chunks_exact_mut(4).with_min_len(4096).for_each(|p| {
        if p[3] == 255 {
            return;
        }
        let a = p[3] as f32 / 255.0;
        for c in &mut p[..3] {
            *c = enc[(lin[*c as usize] * a * 4095.0 + 0.5) as usize];
        }
    });
}

impl Textures {
    /// Load what is missing, decoding in parallel.
    pub fn load(&mut self, gpu: &Gpu, want: &[(Key, Arc<Model>)], frame: u64) {
        let limit = gpu.device.limits().max_texture_dimension_2d;
        let mut missing: Vec<(&Key, &Arc<Model>, Option<SystemTime>)> = vec![];
        for (k, m) in want {
            let time = if let Key::File(p, _) = k {
                std::fs::metadata(p).and_then(|m| m.modified()).ok()
            } else {
                None
            };
            match self.all.get_mut(k) {
                Some(e) if e.time == time => e.used = frame,
                _ => {
                    if !missing.iter().any(|x| x.0 == k) {
                        missing.push((k, m, time));
                    }
                }
            }
        }
        for batch in missing.chunks(8) {
            let done: Vec<_> = batch
                .par_iter()
                .map(|(k, m, _)| {
                    let (img, usage) = match k {
                        Key::Embedded(_, i, u) => (import::decode(&m.images, *i, limit), *u),
                        Key::File(p, u) => (import::decode_file(p, limit), *u),
                    };
                    let mut img = img.map_err(|e| format!("{e:#}"))?;
                    let has_alpha = usage != Usage::Data
                        && img.par_chunks_exact(4).with_min_len(4096).any(|p| p[3] < 255);
                    if has_alpha && usage == Usage::Cutout {
                        premultiply(&mut img);
                    }
                    Ok::<_, String>((img, usage, has_alpha))
                })
                .collect();
            for ((k, m, time), d) in batch.iter().zip(done) {
                let tex = d
                    .map_err(|e| {
                        log::warn!("{e}");
                        self.problems.push(e);
                    })
                    .ok()
                    .map(|(img, usage, has_alpha)| {
                        Arc::new(Loaded {
                            image: gpu.upload_rgba8(
                                img.width(),
                                img.height(),
                                &img,
                                usage != Usage::Data,
                                true,
                                "material",
                            ),
                            has_alpha,
                        })
                    });
                self.all.insert(
                    (*k).clone(),
                    Entry {
                        tex,
                        time: *time,
                        used: frame,
                        _model: matches!(k, Key::Embedded(..)).then(|| (*m).clone()),
                    },
                );
            }
        }
    }
    pub fn get(&self, k: &Key) -> Option<Arc<Loaded>> {
        self.all.get(k)?.tex.clone()
    }
    /// Copy of a video frame with smaller versions, so that distant screens do not shimmer.
    pub fn video(&mut self, gpu: &Gpu, media: MediaId, t: Time, src: GpuImage, frame: u64) -> GpuImage {
        if src.texture.mip_level_count() > 1 {
            return src;
        }
        if let Some(v) = self.videos.iter().find(|v| v.0 == media && v.1 == t && v.3 == frame) {
            return v.2.clone();
        }
        let (w, h) = src.size();
        let dst = match self.videos.iter().position(|v| v.3 != frame && v.2.size() == (w, h)) {
            Some(i) => self.videos.swap_remove(i).2,
            None => {
                gpu.texture(w, h, ve_gpu::WORK_FORMAT, 32 - w.max(h).leading_zeros(), "video on a surface")
            }
        };
        let mut e = gpu.device.create_command_encoder(&Default::default());
        if src.texture.format() == ve_gpu::WORK_FORMAT
            && src.texture.usage().contains(wgpu::TextureUsages::COPY_SRC)
        {
            e.copy_texture_to_texture(
                src.texture.as_image_copy(),
                dst.texture.as_image_copy(),
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
        } else {
            return src;
        }
        gpu.queue.submit([e.finish()]);
        gpu.generate_mips(&dst);
        self.videos.push((media, t, dst.clone(), frame));
        dst
    }
    /// Free what has not been used for a while.
    pub fn trim(&mut self, frame: u64, keep: u64) {
        self.all.retain(|_, e| e.used + keep >= frame);
        self.videos.retain(|v| v.3 + 8 >= frame);
    }
}
