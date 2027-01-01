//! What a file is, before it enters the project.
use crate::{
    av::{self, Input, Packet},
    errors::quoted,
    still,
    video::frame_rate,
};
use anyhow::{Context, Result, bail};
use std::path::Path;
use ve_core::{FrameRate, MediaId, MediaInfo, MediaItem, MediaKind, Time};

const MODELS: [&str; 4] = ["glb", "gltf", "obj", "fbx"];
/// Containers whose header tells the exact length of each track.
const EXACT: [&str; 5] = ["mov", "wav", "w64", "aiff", "flac"];
/// Bare streams: no index and no length, only packets one after another. Ogg is here because FFmpeg gives wrong times after
/// jumping near its end.
pub(crate) const BARE: [&str; 10] =
    ["ogg", "mp3", "aac", "ac3", "eac3", "dts", "loas", "h264", "hevc", "m4v"];

/// Analyses a file and prepares it for the media list.
pub fn import(path: &Path) -> Result<MediaItem> {
    let (kind, info) = probe(path)?;
    let path = std::path::absolute(path).unwrap_or_else(|_| path.into());
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    Ok(MediaItem { id: MediaId::new(), name, path, kind, info, proxy: None })
}

/// Kind of a file and its properties. Errors are written for the user.
pub fn probe(path: &Path) -> Result<(MediaKind, MediaInfo)> {
    let name = quoted(path);
    let meta = std::fs::metadata(path).with_context(|| match path.try_exists() {
        Ok(false) => format!("no se encontró {name}"),
        _ => format!("no se puede abrir {name}"),
    })?;
    if meta.is_dir() {
        bail!("{name} es una carpeta, no un archivo")
    }
    if meta.len() == 0 {
        bail!("{name} está vacío")
    }
    if let Err(e) = std::fs::File::open(path) {
        bail!(
            "{name}: {}",
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                "no hay permiso para leerlo".into()
            } else {
                format!("no se puede leer ({e})")
            }
        )
    }
    let ext = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if MODELS.contains(&ext.as_str()) {
        return Ok((MediaKind::Model, MediaInfo { codec: ext, ..Default::default() }));
    }
    still::refuse(path)?;
    if let Some(f) = still::format(path)
        && !(f == image::ImageFormat::Gif && still::is_animated(path))
    {
        let (width, height, has_alpha) = still::measure(path)?;
        return Ok((
            MediaKind::Image,
            MediaInfo {
                width,
                height,
                has_alpha,
                has_video: true,
                codec: f.extensions_str().first().unwrap_or(&"").to_string(),
                ..Default::default()
            },
        ));
    }
    let r = probe_av(path).with_context(|| format!("no se pudo importar {name}"))?;
    Ok(if r.0 == MediaKind::Video && still::is_other(path) {
        (MediaKind::Image, MediaInfo { duration: Time::ZERO, fps: FrameRate::default(), ..r.1 })
    } else {
        r
    })
}

fn probe_av(path: &Path) -> Result<(MediaKind, MediaInfo)> {
    let mut input = Input::open(path, true)?;
    let (v, a) = (input.video(), input.audio());
    let mut info = MediaInfo { has_video: v.is_some(), has_audio: a.is_some(), ..Default::default() };
    if let Some(s) = a.and_then(|i| input.stream(i)) {
        (info.sample_rate, info.channels, info.codec) = (s.sample_rate(), s.channels(), s.codec_name());
    }
    if let Some(s) = v.and_then(|i| input.stream(i)) {
        let (w, h) = s.size();
        if w == 0 || h == 0 {
            bail!("no se reconoce el tamaño de la imagen")
        }
        let w = (w as f32 * s.pixel_aspect()).round().max(1.0) as u32;
        (info.width, info.height) = if s.quarter_turns() % 2 == 1 { (h, w) } else { (w, h) };
        info.codec = s.codec_name();
        info.fps = frame_rate(s);
        info.has_alpha = s.tag(c"alpha_mode").as_deref() == Some("1")
            || av::pixel_info(s.pixel_format()).is_some_and(|i| i.flags & av::PIX_ALPHA != 0);
    }
    let kind = match (v, a) {
        (Some(_), _) => MediaKind::Video,
        (None, Some(_)) => MediaKind::Audio,
        _ => bail!("no contiene imagen ni sonido"),
    };
    let tracks: Vec<usize> = v.into_iter().chain(a).collect();
    let spans = spans(&mut input, path, &tracks, info.fps)?;
    let origin = spans.first().map_or(Time::ZERO, |s| s.0);
    let end = spans.first().map_or(Time::ZERO, |s| s.1);
    let sound_end = spans.last().map_or(Time::ZERO, |s| s.1);
    // Sound a little longer than the picture is normal and would show a frozen frame at the end of every clip.
    // When it is much longer it is worth hearing.
    info.duration = if sound_end > end + Time::from_millis(500) { sound_end } else { end } - origin;
    if info.duration <= Time::ZERO {
        info.duration = info.fps.frame_duration();
    }
    Ok((kind, info))
}

/// Start and end of each track in the clock of the file.
fn spans(input: &mut Input, path: &Path, tracks: &[usize], fps: FrameRate) -> Result<Vec<(Time, Time)>> {
    let names = input.format_name();
    let named = |list: &[&str]| names.split(',').any(|n| list.contains(&n));
    let header: Option<Vec<_>> = tracks
        .iter()
        .map(|i| {
            let s = input.stream(*i)?;
            let start = av::to_time(s.start().unwrap_or(0), s.0.time_base);
            Some((start, start + av::to_time(s.duration()?, s.0.time_base)))
        })
        .collect();
    if let Some(h) = header.filter(|_| named(&EXACT)) {
        return Ok(h);
    }
    // The other containers only give an approximate length, or none: look at the last packets.
    let starts: Vec<Option<Time>> = tracks
        .iter()
        .map(|i| input.stream(*i).and_then(|s| Some(av::to_time(s.start()?, s.0.time_base))))
        .collect();
    let mut ends = vec![None; tracks.len()];
    input.select(tracks);
    if !named(&BARE) {
        // A little before the end, because packets are not stored in showing order.
        let about = input.duration.max(0) as f64 / 1e6;
        let near_end = if about > 0.0 {
            starts[0].unwrap_or_default() + Time::from_secs(about - 2.0)
        } else {
            Time::from_secs(1e8)
        };
        let ts = input.stream(tracks[0]).map_or(0, |s| av::from_time(near_end, s.0.time_base));
        if input.seek(tracks[0], ts).is_ok() {
            read_ends(input, tracks, fps, &mut ends)?;
        }
    }
    if ends.iter().any(Option::is_none) {
        *input = Input::open(path, true)?;
        input.select(tracks);
        read_ends(input, tracks, fps, &mut ends)?;
    }
    Ok(starts
        .iter()
        .zip(ends)
        .map(|(s, e)| {
            let s = s.unwrap_or_default();
            (s, e.unwrap_or(s).max(s))
        })
        .collect())
}

fn read_ends(input: &mut Input, tracks: &[usize], fps: FrameRate, ends: &mut [Option<Time>]) -> Result<()> {
    let mut p = Packet::new()?;
    while input.read(&mut p)? {
        let Some(n) = tracks.iter().position(|t| *t == p.stream_index as usize) else { continue };
        let Some(s) = input.stream(tracks[n]) else { continue };
        let tb = s.0.time_base;
        let length = if p.duration > 0 {
            av::to_time(p.duration, tb)
        } else if s.kind() == av::AVMediaType::VIDEO {
            fps.frame_duration()
        } else {
            Time::ZERO
        };
        let end = match p.pts().or(p.dts()) {
            Some(t) => av::to_time(t, tb) + length,
            // Bare video has no clock: count frames.
            None => ends[n].unwrap_or_default() + length,
        };
        ends[n] = Some(ends[n].map_or(end, |e: Time| e.max(end)));
    }
    Ok(())
}
