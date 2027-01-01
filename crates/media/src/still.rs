//! Pictures: reading, orientation and colour profile.
use crate::{errors::quoted, picture, video};
use anyhow::{Context, Result, bail};
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};
use std::{fs::File, io::BufReader, path::Path};
use ve_core::{
    Time, VideoFrame,
    frame::{Pixels, Plane, Transfer},
};

/// Picture formats that only FFmpeg reads.
const OTHER: [&str; 7] = ["avif", "jxl", "jp2", "tga", "dpx", "psd", "j2k"];

fn extension(path: &Path) -> String {
    path.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

/// Format of a picture, looking at its contents: names lie often. `None` when it is not a picture.
pub(crate) fn format(path: &Path) -> Option<ImageFormat> {
    let f = ImageReader::open(path).ok()?.with_guessed_format().ok()?.format()?;
    matches!(
        f,
        ImageFormat::Png
            | ImageFormat::Jpeg
            | ImageFormat::WebP
            | ImageFormat::Tiff
            | ImageFormat::Bmp
            | ImageFormat::Gif
            | ImageFormat::OpenExr
            | ImageFormat::Hdr
            | ImageFormat::Ico
    )
    .then_some(f)
}
/// Pictures read through FFmpeg.
pub(crate) fn is_other(path: &Path) -> bool {
    OTHER.contains(&extension(path).as_str())
}

/// Explains the formats that people try and are not read.
pub(crate) fn refuse(path: &Path) -> Result<()> {
    match extension(path).as_str() {
        "heic" | "heif" => {
            bail!("{}: las fotos HEIC no se pueden leer todavía. Conviértela a JPG o PNG", quoted(path))
        }
        "svg" => bail!("{}: los dibujos SVG no se pueden leer todavía. Conviértelo a PNG", quoted(path)),
        _ => Ok(()),
    }
}

/// A GIF with more than one frame is a video.
pub(crate) fn is_animated(path: &Path) -> bool {
    let Ok(f) = File::open(path) else { return false };
    image::codecs::gif::GifDecoder::new(BufReader::new(f)).is_ok_and(|d| d.into_frames().take(2).count() > 1)
}

/// Size once upright and whether it may be transparent, without decoding the pixels.
pub(crate) fn measure(path: &Path) -> Result<(u32, u32, bool)> {
    let mut d = reader(path)?.into_decoder().map_err(|e| explain(path, e))?;
    let (w, h) = d.dimensions();
    let turned = matches!(d.orientation().map_err(|e| explain(path, e))?.to_exif(), 5..=8);
    let (w, h) = if turned { (h, w) } else { (w, h) };
    Ok((w, h, d.color_type().has_alpha()))
}

fn reader(path: &Path) -> Result<ImageReader<BufReader<File>>> {
    let mut r = ImageReader::open(path)
        .and_then(|r| r.with_guessed_format())
        .with_context(|| format!("no se pudo abrir la imagen {}", quoted(path)))?;
    let mut limits = image::Limits::no_limits();
    limits.max_alloc = Some(4 << 30);
    r.limits(limits);
    Ok(r)
}
fn explain(path: &Path, e: image::ImageError) -> anyhow::Error {
    let why = match &e {
        image::ImageError::Limits(_) => "es demasiado grande",
        image::ImageError::Unsupported(_) => "usa una variante del formato que no se admite",
        image::ImageError::IoError(_) => "está incompleta o no se puede leer",
        _ => "está dañada",
    };
    log::debug!("{}: {e}", path.display());
    anyhow::anyhow!("la imagen {} {why}", quoted(path))
}

/// Reads a picture upright and in sRGB: `Rgba8`, or `Rgba16` when the file has more than 8 bits.
pub fn load_image(path: &Path) -> Result<VideoFrame> {
    refuse(path)?;
    if is_other(path) {
        return load_other(path);
    }
    let mut d = reader(path)?.into_decoder().map_err(|e| explain(path, e))?;
    let turn = d.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let profile = d
        .icc_profile()
        .ok()
        .flatten()
        .and_then(|p| ColorProfile::new_from_slice(&p).ok())
        .filter(|p| p.color_space == DataColorSpace::Rgb);
    let mut img = DynamicImage::from_decoder(d).map_err(|e| explain(path, e))?;
    img.apply_orientation(turn);
    let linear = matches!(img, DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_));
    let deep = img.color().bytes_per_pixel() / img.color().channel_count() > 1;
    let (width, height) = (img.width(), img.height());
    let row = width as usize * 4;
    let pixels = if deep {
        let mut p = img.into_rgba16().into_raw();
        if let Some(t) = profile.and_then(|p| {
            p.create_transform_16bit(
                Layout::Rgba,
                &ColorProfile::new_srgb(),
                Layout::Rgba,
                TransformOptions::default(),
            )
            .ok()
        }) {
            in_rows(&mut p, row, |a, b| t.transform(a, b).is_ok());
        }
        // Files and GPUs are little endian on every supported system.
        Pixels::Rgba16(Plane { data: bytemuck::cast_slice(&p).to_vec(), stride: row * 2, width, height })
    } else {
        let mut p = img.into_rgba8().into_raw();
        if let Some(t) = profile.and_then(|p| {
            p.create_transform_8bit(
                Layout::Rgba,
                &ColorProfile::new_srgb(),
                Layout::Rgba,
                TransformOptions::default(),
            )
            .ok()
        }) {
            in_rows(&mut p, row, |a, b| t.transform(a, b).is_ok());
        }
        Pixels::Rgba8(Plane { data: p, stride: row, width, height })
    };
    Ok(VideoFrame {
        width,
        height,
        pixels,
        transfer: if linear { Transfer::Linear } else { Transfer::Srgb },
        quarter_turns: 0,
        pts: Time::ZERO,
        pixel_aspect: 1.0,
    })
}

/// Applies `f` to every row, in parallel. Rows that fail stay as they were.
fn in_rows<T: Copy + Default + Send + Sync>(
    p: &mut [T],
    row: usize,
    f: impl Fn(&[T], &mut [T]) -> bool + Sync,
) {
    use rayon::prelude::*;
    p.par_chunks_mut(row.max(1)).for_each_init(
        || vec![T::default(); row],
        |tmp, r| {
            if f(r, tmp) {
                r.copy_from_slice(tmp)
            }
        },
    );
}

fn load_other(path: &Path) -> Result<VideoFrame> {
    let f = video::VideoReader::open(path, Default::default())?.frame_at(Time::ZERO)?;
    let (_, h) = f.display_size();
    if f.quarter_turns == 0 && f.pixel_aspect == 1.0 && !matches!(f.pixels, Pixels::Yuv { .. }) {
        return Ok(VideoFrame::clone(&f));
    }
    let (width, height, data) = picture::small(&f, h, &mut Default::default())?;
    Ok(VideoFrame {
        width,
        height,
        pixels: Pixels::Rgba8(Plane { data, stride: width as usize * 4, width, height }),
        transfer: Transfer::Srgb,
        quarter_turns: 0,
        pts: Time::ZERO,
        pixel_aspect: 1.0,
    })
}

/// Saves a picture with sRGB values and straight alpha. The extension decides: `.png` keeps the transparency, `.jpg` puts
/// the picture over black (quality 95). If it fails nothing is created and an older file with that name is not touched.
pub fn save_image(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<()> {
    use image::{
        ExtendedColorType::{Rgb8, Rgba8},
        ImageEncoder,
        codecs::{jpeg::JpegEncoder, png::PngEncoder},
    };
    let fail = || format!("no se pudo guardar la imagen {}", quoted(path));
    anyhow::ensure!(
        width > 0 && height > 0 && rgba.len() as u64 == width as u64 * height as u64 * 4,
        "{}: los datos no corresponden a su tamaño",
        fail()
    );
    // Encoded in memory first, so that only a full disk can leave something half written, and that is cleaned up.
    let mut out = vec![];
    match extension(path).as_str() {
        "png" => PngEncoder::new(&mut out).write_image(rgba, width, height, Rgba8),
        "jpg" | "jpeg" => {
            let over_black: Vec<u8> = rgba
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2]].map(|v| ((v as u32 * p[3] as u32 + 127) / 255) as u8))
                .collect();
            JpegEncoder::new_with_quality(&mut out, 95).write_image(&over_black, width, height, Rgb8)
        }
        _ => bail!("{}: la extensión tiene que ser .png o .jpg", fail()),
    }
    .with_context(fail)?;
    let part = path.with_file_name(format!(
        ".{}.parcial-{}",
        path.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    let r = std::fs::write(&part, &out).and_then(|_| std::fs::rename(&part, path));
    if r.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    r.with_context(fail)
}
