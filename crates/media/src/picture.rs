//! From FFmpeg frames to the pictures of the editor, and from those to small sRGB ones.
use crate::av::{
    self, AVColorRange as Range, AVColorSpace as Space, AVColorTransferCharacteristic as Curve,
    AVPixelFormat as Format, Frame, Layout, Scaler, pixel_info,
};
use anyhow::{Context, Result};
use ve_core::{
    Time, VideoFrame,
    frame::{ColorMatrix, Pixels, Plane, Transfer},
};

/// What the container says about a track and the frames do not.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub quarter_turns: u8,
    pub pixel_aspect: f32,
}

/// Bytes a picture takes in memory.
pub fn bytes(f: &VideoFrame) -> usize {
    match &f.pixels {
        Pixels::Yuv { planes, .. } => planes.iter().map(|p| p.data.len()).sum(),
        Pixels::Rgba8(p) | Pixels::Rgba16(p) => p.data.len(),
    }
}

/// Unlabelled video follows the custom of its size: standard definition is BT.601, anything wider or taller is BT.709.
pub fn matrix(f: &Frame) -> ColorMatrix {
    match f.colorspace {
        Space::BT709 | Space::SMPTE240M => ColorMatrix::Bt709,
        Space::BT470BG | Space::SMPTE170M | Space::FCC => ColorMatrix::Bt601,
        Space::BT2020_NCL | Space::BT2020_CL => ColorMatrix::Bt2020,
        _ if f.height < 720 && f.width < 1280 => ColorMatrix::Bt601,
        _ => ColorMatrix::Bt709,
    }
}
/// Code of a matrix in the standard, as swscale wants it.
pub fn matrix_code(m: ColorMatrix) -> i32 {
    match m {
        ColorMatrix::Bt709 => 1,
        ColorMatrix::Bt601 => 5,
        ColorMatrix::Bt2020 => 9,
    }
}

fn transfer(f: &Frame, rgb: bool) -> Transfer {
    match f.color_trc {
        Curve::IEC61966_2_1 => Transfer::Srgb,
        Curve::LINEAR => Transfer::Linear,
        Curve::SMPTE2084 => Transfer::Pq,
        Curve::ARIB_STD_B67 => Transfer::Hlg,
        Curve::UNSPECIFIED if rgb => Transfer::Srgb,
        _ => Transfer::Bt709,
    }
}

/// Copies pictures out of FFmpeg, keeping YUV as it is and turning everything else into RGBA.
#[derive(Default)]
pub struct Converter {
    scaler: Scaler,
}
impl Converter {
    pub fn convert(&mut self, f: &Frame, look: Look, pts: Time) -> Result<VideoFrame> {
        let format = Format(f.format);
        let i = pixel_info(format).context("formato de imagen desconocido")?;
        let (width, height) = (f.width.max(0) as u32, f.height.max(0) as u32);
        anyhow::ensure!(width > 0 && height > 0, "la imagen está vacía");
        let rgb = i.flags & (av::PIX_RGB | av::PIX_PAL) != 0;
        let old_full =
            matches!(format, Format::YUVJ420P | Format::YUVJ422P | Format::YUVJ444P | Format::YUVJ440P);
        let (matrix, full_range) = (matrix(f), old_full || f.color_range == Range::JPEG);
        let odd = av::PIX_BE | av::PIX_BITSTREAM | av::PIX_FLOAT | av::PIX_ALPHA;
        let plain = !rgb
            && i.components == 3
            && i.flags & odd == 0
            && i.depth <= 16
            && (i.flags & av::PIX_PLANAR != 0 || i.depth == 8);
        let pixels = if plain {
            let wide = i.depth > 8;
            let (cw, ch) = (width.div_ceil(1 << i.chroma_shift.0), height.div_ceil(1 << i.chroma_shift.1));
            let plane =
                |n: usize, w: u32, h: u32| {
                    let stride = w as usize * if wide { 2 } else { 1 };
                    let c = i.layout[n];
                    let mut data = Vec::with_capacity(stride * h as usize);
                    for y in 0..h as usize {
                        if c.step == stride / w as usize && c.shift == 0 {
                            data.extend_from_slice(f.row(c.plane, y, stride));
                        } else {
                            // Interleaved chroma (what hardware gives) or samples stored in the high bits.
                            let row = f.row(
                                c.plane,
                                y,
                                c.step * (w as usize - 1) + c.offset + if wide { 2 } else { 1 },
                            );
                            let samples = row.get(c.offset..).unwrap_or_default().chunks(c.step);
                            if wide {
                                data.extend(samples.flat_map(|s| {
                                    (u16::from_le_bytes([s[0], s[1]]) >> c.shift).to_le_bytes()
                                }))
                            } else {
                                data.extend(samples.map(|s| s[0]))
                            }
                        }
                        data.resize(stride * (y + 1), 0);
                    }
                    Plane { data, stride, width: w, height: h }
                };
            Pixels::Yuv {
                planes: [plane(0, width, height), plane(1, cw, ch), plane(2, cw, ch)],
                bits: i.depth,
                matrix,
                full_range,
            }
        } else {
            let (to, stride) = if i.depth > 8 {
                (Format::RGBA64LE, width as usize * 8)
            } else {
                (Format::RGBA, width as usize * 4)
            };
            let mut out = Frame::picture(to, width, height)?;
            let code = matrix_code(matrix);
            self.scaler.frame(
                f,
                Layout { format, width, height, matrix: code, full_range: full_range || rgb },
                &mut out,
                Layout { format: to, width, height, matrix: code, full_range: true },
            )?;
            let mut data = Vec::with_capacity(stride * height as usize);
            for y in 0..height as usize {
                data.extend_from_slice(out.row(0, y, stride));
            }
            if i.flags & av::PIX_ALPHA == 0 {
                // Some formats carry an unused fourth byte.
                if i.depth > 8 {
                    data.as_chunks_mut::<8>().0.iter_mut().for_each(|p| p[6..].fill(255))
                } else {
                    data.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255)
                }
            }
            let p = Plane { data, stride, width, height };
            if i.depth > 8 { Pixels::Rgba16(p) } else { Pixels::Rgba8(p) }
        };
        let own = av::aspect(f.sample_aspect_ratio);
        Ok(VideoFrame {
            width,
            height,
            pixels,
            transfer: transfer(f, rgb),
            quarter_turns: look.quarter_turns,
            pts,
            pixel_aspect: if own != 1.0 { own } else { look.pixel_aspect },
        })
    }
}

/// FFmpeg's name for the planes of a picture, when it has one.
pub fn yuv_format(planes: &[Plane; 3], bits: u32) -> Option<Format> {
    let (y, c) = (&planes[0], &planes[1]);
    let halves = |a: u32, b: u32| (0..3).find(|n| a.div_ceil(1 << n) == b);
    Some(match (halves(y.width, c.width)?, halves(y.height, c.height)?, bits) {
        (2, 0, 8) => Format::YUV411P,
        (2, 2, 8) => Format::YUV410P,
        (1, 1, 8) => Format::YUV420P,
        (1, 0, 8) => Format::YUV422P,
        (0, 0, 8) => Format::YUV444P,
        (0, 1, 8) => Format::YUV440P,
        (1, 1, 10) => Format::YUV420P10LE,
        (1, 0, 10) => Format::YUV422P10LE,
        (0, 0, 10) => Format::YUV444P10LE,
        (1, 1, 12) => Format::YUV420P12LE,
        (1, 0, 12) => Format::YUV422P12LE,
        (0, 0, 12) => Format::YUV444P12LE,
        (1, 1, 16) => Format::YUV420P16LE,
        (1, 0, 16) => Format::YUV422P16LE,
        (0, 0, 16) => Format::YUV444P16LE,
        _ => return None,
    })
}

/// Planes of a picture and how FFmpeg calls them.
pub fn layout(f: &VideoFrame) -> Result<(Vec<(&[u8], usize)>, Layout)> {
    let (width, height) = (f.width, f.height);
    Ok(match &f.pixels {
        Pixels::Yuv { planes, bits, matrix, full_range } => {
            let format = yuv_format(planes, *bits).context("formato de imagen no admitido")?;
            (
                planes.iter().map(|p| (&p.data[..], p.stride)).collect(),
                Layout { format, width, height, matrix: matrix_code(*matrix), full_range: *full_range },
            )
        }
        Pixels::Rgba8(p) => (
            vec![(&p.data[..], p.stride)],
            Layout { format: Format::RGBA, width, height, matrix: 1, full_range: true },
        ),
        Pixels::Rgba16(p) => (
            vec![(&p.data[..], p.stride)],
            Layout { format: Format::RGBA64LE, width, height, matrix: 1, full_range: true },
        ),
    })
}

/// Turns a packed picture clockwise. `px` is the size of a pixel in bytes.
pub fn turn(data: Vec<u8>, w: usize, h: usize, px: usize, turns: u8) -> (Vec<u8>, usize, usize) {
    let (nw, nh) = if turns % 2 == 1 { (h, w) } else { (w, h) };
    if turns.is_multiple_of(4) {
        return (data, w, h);
    }
    let mut out = Vec::with_capacity(data.len());
    for y in 0..nh {
        for x in 0..nw {
            let (sx, sy) = match turns % 4 {
                1 => (y, h - 1 - x),
                2 => (w - 1 - x, h - 1 - y),
                _ => (w - 1 - y, x),
            };
            let at = (sy * w + sx) * px;
            out.extend_from_slice(&data[at..at + px]);
        }
    }
    (out, nw, nh)
}

/// Curve that makes HDR and linear pictures look normal on an 8 bit screen. Not colorimetric: only for thumbnails.
fn preview_curve(t: Transfer) -> Option<[u8; 256]> {
    let srgb = |l: f32| if l <= 0.0031308 { 12.92 * l } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 };
    let linear: fn(f32) -> f32 = match t {
        Transfer::Srgb | Transfer::Bt709 => return None,
        Transfer::Linear => |v| v,
        // Relative to a white of 203 cd/m².
        Transfer::Pq => |v| {
            let p = v.powf(1.0 / 78.84375);
            ((p - 0.8359375).max(0.0) / (18.851_563 - 18.6875 * p)).powf(1.0 / 0.159_301_76) * 10000.0 / 203.0
        },
        Transfer::Hlg => |v| {
            let e = if v <= 0.5 {
                v * v / 3.0
            } else {
                (((v - 0.559_910_7) / 0.17883277).exp() + 0.28466892) / 12.0
            };
            e.powf(1.2) * 1000.0 / 203.0
        },
    };
    let hdr = matches!(t, Transfer::Pq | Transfer::Hlg);
    Some(std::array::from_fn(|i| {
        let l = linear(i as f32 / 255.0);
        // Reinhard with a white point of 5 times the normal white.
        let l = if hdr { l * (1.0 + l / 25.0) / (1.0 + l) * 1.6 } else { l };
        (srgb(l.clamp(0.0, 1.0)) * 255.0).round() as u8
    }))
}

/// Upright sRGB picture of the given height.
pub fn small(f: &VideoFrame, height: u32, scaler: &mut Scaler) -> Result<(u32, u32, Vec<u8>)> {
    let (dw, dh) = f.display_size();
    let height = height.clamp(1, dh.max(1));
    let width = ((dw as u64 * height as u64 + dh as u64 / 2) / dh.max(1) as u64).clamp(1, 16384) as u32;
    let (w, h) = if f.quarter_turns % 2 == 1 { (height, width) } else { (width, height) };
    let (planes, from) = layout(f)?;
    let stride = w as usize * 4;
    let mut out = vec![0; stride * h as usize];
    scaler.planes(
        &planes,
        from,
        &mut out,
        stride,
        Layout { format: Format::RGBA, width: w, height: h, matrix: 1, full_range: true },
    )?;
    if let Some(c) = preview_curve(f.transfer) {
        out.as_chunks_mut::<4>()
            .0
            .iter_mut()
            .for_each(|p| p[..3].iter_mut().for_each(|v| *v = c[*v as usize]));
    }
    let (out, w, h) = turn(out, w as usize, h as usize, 4, f.quarter_turns);
    Ok((w as u32, h as u32, out))
}
