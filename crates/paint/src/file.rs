//! One file per texture: a header in JSON and the tiles, each one compressed on its own.
//!
//! `MONTAJE-PINTURA\n`, version (u32), length of the header (u32), header compressed with zlib, and the blocks it lists.
//! Numbers are little endian. Before compressing, each texel keeps its difference from the previous one and high and low
//! bytes go apart, which makes painted tiles several times smaller. zlib's checksum detects damaged blocks.
use crate::{doc::*, layer::*, material::*, tiles::*};
use anyhow::{Context, Result, bail, ensure};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use image::RgbaImage;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::{Read, Write},
    path::Path,
    sync::Arc,
};

/// Extension of the files of the texture editor.
pub const EXTENSION: &str = "pintura";
const MAGIC: &[u8; 16] = b"MONTAJE-PINTURA\n";
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Header {
    size: u32,
    active: Option<LayerId>,
    background: PaintMaterial,
    height_scale: f32,
    wrap: bool,
    layers: Vec<LayerFile>,
    /// Offset after the header and length of each block.
    blocks: Vec<(u64, u64)>,
}
#[derive(Serialize, Deserialize)]
struct LayerFile {
    layer: Layer,
    planes: Vec<(Channel, Tiles)>,
    field: Option<Tiles>,
    /// Width, height and block of the original picture.
    image: Option<(u32, u32, usize)>,
}
/// Tile number and its block.
type Tiles = Vec<(usize, usize)>;

fn squeeze(comps: usize, data: &[u16]) -> Result<Vec<u8>> {
    let mut bytes = vec![0u8; data.len() * 2];
    let n = data.len() / comps;
    for c in 0..comps {
        let (hi, lo) = bytes[c * n * 2..][..n * 2].split_at_mut(n);
        for i in 0..n {
            let prev = if i % TILE as usize > 0 {
                data[(i - 1) * comps + c]
            } else if i > 0 {
                data[(i - TILE as usize) * comps + c]
            } else {
                0
            };
            [hi[i], lo[i]] = data[i * comps + c].wrapping_sub(prev).to_be_bytes();
        }
    }
    zip(&bytes)
}
fn expand(comps: usize, block: &[u8]) -> Result<Arc<[u16]>> {
    let n = TILE_LEN;
    let bytes = unzip(block, n * comps * 2)?;
    let mut out = vec![0u16; n * comps];
    for c in 0..comps {
        let (hi, lo) = bytes[c * n * 2..][..n * 2].split_at(n);
        for i in 0..n {
            let prev = if i % TILE as usize > 0 {
                out[(i - 1) * comps + c]
            } else if i > 0 {
                out[(i - TILE as usize) * comps + c]
            } else {
                0
            };
            out[i * comps + c] = u16::from_be_bytes([hi[i], lo[i]]).wrapping_add(prev);
        }
    }
    // Nothing else makes sense in premultiplied values, and blending relies on it.
    if comps > 1 {
        for p in out.chunks_exact_mut(comps) {
            let a = p[comps - 1];
            for v in &mut p[..comps - 1] {
                *v = (*v).min(a);
            }
        }
    }
    Ok(out.into())
}
fn zip(data: &[u8]) -> Result<Vec<u8>> {
    let mut e = ZlibEncoder::new(vec![], Compression::new(4));
    e.write_all(data)?;
    Ok(e.finish()?)
}
/// Exactly `len` bytes: a damaged file cannot ask for endless memory.
fn unzip(block: &[u8], len: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    ZlibDecoder::new(block).take(len as u64 + 1).read_to_end(&mut out)?;
    ensure!(out.len() == len, "bloque de tamaño inesperado");
    Ok(out)
}

impl PaintDoc {
    /// Write the document. The old file is replaced only when the new one is complete.
    pub fn save(&mut self, path: &Path) -> Result<()> {
        self.end_stroke();
        enum Job {
            Tile(usize, Arc<[u16]>),
            Image(Arc<RgbaImage>),
        }
        let (mut jobs, mut seen) = (vec![], HashMap::new());
        let mut tiles = |p: &Plane, jobs: &mut Vec<Job>| -> Tiles {
            p.tiles
                .iter()
                .enumerate()
                .filter_map(|(i, t)| t.as_ref().map(|t| (i, t)))
                .map(|(i, t)| {
                    (
                        i,
                        *seen.entry(t.as_ptr()).or_insert_with(|| {
                            jobs.push(Job::Tile(p.comps, t.clone()));
                            jobs.len() - 1
                        }),
                    )
                })
                .collect()
        };
        let mut layers = vec![];
        for l in &self.state.layers {
            let (mut planes, mut image) = (vec![], None);
            match &l.kind {
                LayerKind::Paint => {
                    for c in Channel::ALL {
                        if let Some(p) = &l.planes[c as usize] {
                            planes.push((c, tiles(p, &mut jobs)));
                        }
                    }
                }
                LayerKind::Image(s) => {
                    image = Some((s.pixels.width(), s.pixels.height(), jobs.len()));
                    jobs.push(Job::Image(s.pixels.clone()));
                }
                _ => {}
            }
            // Other patterns are made again when loading.
            let field = l.field.as_ref().filter(|_| l.on_surface).map(|f| tiles(f, &mut jobs));
            layers.push(LayerFile { layer: (**l).clone(), planes, field, image });
        }
        let data: Vec<Vec<u8>> = jobs
            .par_iter()
            .map(|j| match j {
                Job::Tile(c, t) => squeeze(*c, t),
                Job::Image(i) => zip(i.as_raw()),
            })
            .collect::<Result<_>>()?;
        let mut at = 0;
        let blocks = data
            .iter()
            .map(|d| {
                let b = (at, d.len() as u64);
                at += b.1;
                b
            })
            .collect();
        let s = &self.state;
        let header = zip(&serde_json::to_vec(&Header {
            size: self.size,
            active: s.active,
            background: s.background,
            height_scale: s.height_scale,
            wrap: s.wrap,
            layers,
            blocks,
        })?)?;
        let path = std::path::absolute(path)?;
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let mut tmp = path.clone().into_os_string();
        tmp.push(".tmp");
        let write = || -> std::io::Result<()> {
            let mut f = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
            f.write_all(MAGIC)?;
            f.write_all(&VERSION.to_le_bytes())?;
            f.write_all(&(header.len() as u32).to_le_bytes())?;
            f.write_all(&header)?;
            for d in &data {
                f.write_all(d)?;
            }
            f.into_inner()?.sync_all()?;
            std::fs::rename(&tmp, &path)
        };
        if let Err(e) = write() {
            // Best effort: the error that matters is the first one.
            let _ = std::fs::remove_file(&tmp);
            return Err(e).with_context(|| format!("no se pudo guardar {}", path.display()));
        }
        self.mark_saved();
        Ok(())
    }

    /// Open a document. History starts empty.
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("no se pudo leer {}", path.display()))?;
        parse(&bytes)
            .with_context(|| format!("la textura {} está dañada o no es de este programa", path.display()))
    }
}

fn parse(bytes: &[u8]) -> Result<PaintDoc> {
    let number = |at: usize| {
        bytes
            .get(at..at + 4)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
            .context("archivo incompleto")
    };
    ensure!(bytes.starts_with(MAGIC), "no es un archivo de textura");
    let (version, len) = (number(16)?, number(20)? as usize);
    if version > VERSION {
        bail!("se creó con una versión más nueva del programa");
    }
    let rest = &bytes[24..];
    ensure!(len <= rest.len(), "archivo incompleto");
    let (head, body) = rest.split_at(len);
    let mut text = Vec::new();
    ZlibDecoder::new(head).take(64 << 20).read_to_end(&mut text)?;
    let h: Header = serde_json::from_slice(&text)?;
    ensure!(h.size == valid_size(h.size), "tamaño no válido");
    ensure!(h.height_scale.is_finite(), "relieve no válido");
    let block = |i: usize| -> Result<&[u8]> {
        let (at, len) = *h.blocks.get(i).context("falta un bloque")?;
        usize::try_from(at)
            .ok()
            .and_then(|a| Some(a..a.checked_add(usize::try_from(len).ok()?)?))
            .and_then(|r| body.get(r))
            .context("archivo incompleto")
    };
    let plane = |comps: usize, tiles: &Tiles| -> Result<Plane> {
        let mut p = Plane::new(h.size, comps);
        let data: Vec<_> =
            tiles.par_iter().map(|(i, b)| Ok((*i, expand(comps, block(*b)?)?))).collect::<Result<_>>()?;
        for (i, t) in data {
            *p.tiles.get_mut(i).context("bloque fuera de la textura")? = Some(t);
        }
        Ok(p)
    };
    let mut layers: Vec<Arc<Layer>> = vec![];
    for f in &h.layers {
        let mut l = f.layer.clone();
        ensure!(layers.iter().all(|o| o.id != l.id), "capas repetidas");
        l.opacity = if l.opacity.is_finite() { l.opacity.clamp(0.0, 1.0) } else { 1.0 };
        for (c, t) in &f.planes {
            l.planes[*c as usize] = Some(plane(c.comps(), t)?);
        }
        match (&mut l.kind, &f.field, f.image) {
            (LayerKind::Noise(_), Some(t), _) => {
                l.field = Some(plane(1, t)?);
                l.on_surface = true;
            }
            (LayerKind::Image(s), _, Some((w, hh, b))) => {
                let n = (w as usize)
                    .checked_mul(hh as usize)
                    .and_then(|n| n.checked_mul(4))
                    .context("imagen no válida")?;
                s.pixels =
                    Arc::new(RgbaImage::from_raw(w, hh, unzip(block(b)?, n)?).context("imagen no válida")?);
                l.rebuild(h.size, None);
            }
            _ => l.rebuild(h.size, None),
        }
        layers.push(Arc::new(l));
    }
    let active = h.active.filter(|a| layers.iter().any(|l| l.id == *a)).or(layers.last().map(|l| l.id));
    Ok(PaintDoc::from_state(
        h.size,
        State {
            layers,
            active,
            background: h.background.or(PaintMaterial::BLANK),
            height_scale: h.height_scale,
            wrap: h.wrap,
            stamp: 1,
        },
    ))
}
