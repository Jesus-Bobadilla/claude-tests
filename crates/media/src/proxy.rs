//! Light copies of heavy videos, used only while editing.
use crate::{
    av::{
        self, AVColorRange, AVColorSpace, AVPixelFormat as Format, AVRational, Frame, Layout, Muxer, Packet,
        Scaler, Step, pixel_info,
    },
    encode::proxy_codec,
    errors::quoted,
    picture::{matrix, matrix_code, turn},
    probe,
    video::VideoReader,
};
use anyhow::{Context, Result};
use std::{fs, path::Path};
use ve_core::{MediaKind, Time};

/// Shorter side of a proxy.
const SIDE: u32 = 540;

/// Makes a copy of about 540 lines that is quick to jump in, whose frames start at the same instants as the original ones.
///
/// Turning and pixel shape are already applied in the copy, colour labels are kept and there is no sound. Videos with
/// transparency become ProRes 4444 in QuickTime format, whatever the extension of `output`; the rest are H.264.
/// `progress` receives 0..=1 and stops the work by returning false: then nothing is left on disk and the result is `false`.
pub fn make_proxy(input: &Path, output: &Path, progress: &mut dyn FnMut(f32) -> bool) -> Result<bool> {
    let part = output.with_file_name(format!(
        ".{}.parcial-{}",
        output.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    if let Some(d) = output.parent() {
        fs::create_dir_all(d).with_context(|| format!("no se pudo crear la carpeta {}", d.display()))?;
    }
    let r = write(input, &part, progress).and_then(|done| {
        if done {
            fs::rename(&part, output).context("no se pudo guardar")?;
        }
        Ok(done)
    });
    if !matches!(r, Ok(true)) {
        let _ = fs::remove_file(&part);
    }
    r.with_context(|| format!("no se pudo crear el proxy de {}", quoted(input)))
}

fn write(input: &Path, part: &Path, progress: &mut dyn FnMut(f32) -> bool) -> Result<bool> {
    let (kind, info) = probe::probe(input)?;
    anyhow::ensure!(kind == MediaKind::Video, "no es un video");
    let mut reader = VideoReader::open_with(input, false, 0, 1)?;
    let turns = reader.look().quarter_turns;
    let k = (SIDE as f64 / info.width.min(info.height).max(1) as f64).min(1.0);
    let even = |v: u32| ((v as f64 * k / 2.0).round() as u32 * 2).max(2);
    let (width, height) = (even(info.width), even(info.height));
    // Before turning.
    let (w, h) = if turns % 2 == 1 { (height, width) } else { (width, height) };
    // Coarse clocks are replaced by one that holds milliseconds and every usual rate without rounding.
    let tb = reader.time_base();
    let tb = AVRational { num: 1, den: if tb.den >= 10_000 { tb.den } else { 720_000 } };
    let mut codec = proxy_codec(width, height, info.fps, tb, info.has_alpha)?;
    let mut mux = Muxer::create(part, Some(if info.has_alpha { c"mov" } else { c"mp4" }))?;
    mux.prepare(&mut codec);
    let (mut stream, mut scaler, mut packet) = (None, Scaler::default(), Packet::new()?);
    let mut drain = |codec: &mut av::Codec, mux: &mut Muxer, stream: usize| -> Result<()> {
        while let Step::Ready = codec.receive_packet(&mut packet)? {
            mux.write(stream, &mut packet, tb)?;
        }
        Ok(())
    };
    while let Some((f, pts)) = reader.next_raw()? {
        let format = Format(f.format);
        let rgb = pixel_info(format).is_some_and(|i| i.flags & (av::PIX_RGB | av::PIX_PAL) != 0);
        // RGB becomes normal video; YUV keeps its matrix and levels, written down because a smaller size changes what
        // players would suppose.
        let code = if rgb { 1 } else { matrix_code(matrix(&f)) };
        let full = f.color_range == AVColorRange::JPEG
            || matches!(format, Format::YUVJ420P | Format::YUVJ422P | Format::YUVJ444P | Format::YUVJ440P);
        let stream = match stream {
            Some(s) => s,
            None => {
                codec.colorspace = AVColorSpace(code as _);
                codec.color_range = if full && !rgb { AVColorRange::JPEG } else { AVColorRange::MPEG };
                (codec.color_primaries, codec.color_trc) = (f.color_primaries, f.color_trc);
                codec.open()?;
                let s = mux.add(&codec)?;
                mux.begin(&[(c"movflags", c"+faststart")])?;
                *stream.insert(s)
            }
        };
        let to = Layout {
            format: codec.pix_fmt,
            width: w,
            height: h,
            matrix: code,
            full_range: codec.color_range == AVColorRange::JPEG,
        };
        let mut out = Frame::picture(to.format, w, h)?;
        scaler.frame(
            &f,
            Layout {
                format,
                width: f.width as u32,
                height: f.height as u32,
                matrix: code,
                full_range: full || rgb,
            },
            &mut out,
            to,
        )?;
        let mut out = if turns == 0 { out } else { turned(&out, turns)? };
        (out.colorspace, out.color_range, out.color_primaries, out.color_trc) =
            (codec.colorspace, codec.color_range, codec.color_primaries, codec.color_trc);
        out.pts = av::from_time(Time(pts.0 + 1), tb);
        codec.send_frame(Some(&out))?;
        drain(&mut codec, &mut mux, stream)?;
        if !progress((pts.secs() / info.duration.secs().max(1e-3)).clamp(0.0, 1.0) as f32) {
            return Ok(false);
        }
    }
    let stream = stream.context("el video no tiene ningún cuadro que se pueda leer")?;
    codec.send_frame(None)?;
    drain(&mut codec, &mut mux, stream)?;
    mux.finish()?;
    progress(1.0);
    Ok(true)
}

/// Same picture turned clockwise, plane by plane.
fn turned(f: &Frame, turns: u8) -> Result<Frame> {
    let format = Format(f.format);
    let i = pixel_info(format).context("formato de imagen desconocido")?;
    let px = if i.depth > 8 { 2 } else { 1 };
    let (w, h) = (f.width as u32, f.height as u32);
    let (nw, nh) = if turns % 2 == 1 { (h, w) } else { (w, h) };
    let mut out = Frame::picture(format, nw, nh)?;
    for (n, (dst, stride)) in out.planes_mut::<4>().into_iter().enumerate().take(i.components) {
        let (pw, ph) = if n == 1 || n == 2 {
            (w.div_ceil(1 << i.chroma_shift.0), h.div_ceil(1 << i.chroma_shift.1))
        } else {
            (w, h)
        };
        let (pw, ph) = (pw as usize, ph as usize);
        let plane: Vec<u8> = (0..ph).flat_map(|y| f.row(n, y, pw * px)).copied().collect();
        let (data, tw, _) = turn(plane, pw, ph, px, turns);
        for (d, s) in dst.chunks_mut(stride).zip(data.chunks(tw * px)) {
            d[..s.len()].copy_from_slice(s);
        }
    }
    Ok(out)
}
