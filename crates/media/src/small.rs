//! Small pictures and sound drawings for the interface, remembered on disk between sessions.
use crate::{
    Waveform, audio::AudioReader, av::Scaler, errors::quoted, picture, probe, still, video::VideoReader,
};
use anyhow::{Context, Result, bail};
use parking_lot::Mutex;
use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};
use ve_core::{MediaKind, Time, VideoFrame};

/// Small picture: sRGB, straight alpha, already upright.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Thumb {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Four bytes per pixel, row by row without spaces.
    pub rgba: Vec<u8>,
}

/// Peaks per second of the waveforms.
const PEAK_RATE: u32 = 200;
/// Changes when what is stored changes, so that old files are not used.
const VERSION: u32 = 1;
/// Size the cache of the user is brought back to once per session.
const CACHE_LIMIT: u64 = 1 << 30;

/// Picture of a file at an instant, `height` pixels tall at most. Files with only sound and 3D models have none.
pub fn thumbnail(path: &Path, t: Time, height: u32) -> Result<Thumb> {
    MediaCache::user().thumbnail(path, t, height)
}
/// Peaks of a file, 200 per second.
pub fn waveform(path: &Path) -> Result<Waveform> {
    MediaCache::user().waveform(path)
}

/// Makes thumbnails and waveforms, and keeps them in a folder. Results are found by path, size and date of the file.
///
/// It also keeps the last videos open, so asking for many thumbnails of the same file in order is cheap.
pub struct MediaCache {
    dir: PathBuf,
    open: Mutex<VecDeque<(String, VideoReader)>>,
}

impl MediaCache {
    /// Cache of the current user, in the folder each system has for that.
    pub fn user() -> &'static Self {
        static USER: OnceLock<MediaCache> = OnceLock::new();
        USER.get_or_init(|| {
            let home = || std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
            let base = if cfg!(target_os = "macos") {
                home().join("Library/Caches")
            } else {
                std::env::var_os("XDG_CACHE_HOME")
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute())
                    .unwrap_or_else(|| home().join(".cache"))
            };
            let dir = base.join(ve_core::APP_NAME.to_lowercase()).join("medios");
            let old = dir.clone();
            std::thread::spawn(move || tidy(&old, CACHE_LIMIT));
            Self::at(dir)
        })
    }
    /// Cache in a folder of its own.
    pub fn at(dir: PathBuf) -> Self {
        Self { dir, open: Mutex::default() }
    }

    /// Name of a file as it is now: replacing its contents changes it.
    fn key(path: &Path) -> Result<String> {
        let m = fs::metadata(path).with_context(|| format!("no se puede abrir {}", quoted(path)))?;
        let date = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        let full = std::path::absolute(path)?;
        // FNV-1a: the hash of the standard library may change between versions of Rust.
        let tail = format!("\0{}\0{date}\0{VERSION}", m.len());
        let h = full
            .as_os_str()
            .as_encoded_bytes()
            .iter()
            .chain(tail.as_bytes())
            .fold(0x6c62272e07bb014262b821756295c58du128, |h, b| {
                (h ^ *b as u128).wrapping_mul(0x0000000001000000000000000000013b)
            });
        Ok(format!("{h:032x}"))
    }

    /// Like [`thumbnail`].
    pub fn thumbnail(&self, path: &Path, t: Time, height: u32) -> Result<Thumb> {
        let t = t.max(Time::ZERO);
        let key = Self::key(path)?;
        let file = self.dir.join(format!("{key}-{}-{height}.png", t.0));
        if let Ok(i) = image::open(&file) {
            let i = i.into_rgba8();
            return Ok(Thumb { width: i.width(), height: i.height(), rgba: i.into_raw() });
        }
        let frame = self.frame(path, key, t)?;
        let (width, height, rgba) = picture::small(&frame, height, &mut Scaler::default())
            .with_context(|| format!("no se pudo hacer la miniatura de {}", quoted(path)))?;
        let mut png = vec![];
        let encoder = image::codecs::png::PngEncoder::new(&mut png);
        if image::ImageEncoder::write_image(encoder, &rgba, width, height, image::ExtendedColorType::Rgba8)
            .is_ok()
        {
            store(&file, &png);
        }
        Ok(Thumb { width, height, rgba })
    }

    fn frame(&self, path: &Path, key: String, t: Time) -> Result<std::sync::Arc<VideoFrame>> {
        // Taken out while in use: other threads open their own instead of waiting.
        let known = {
            let mut o = self.open.lock();
            o.iter().position(|(k, _)| *k == key).and_then(|i| o.remove(i))
        };
        if let Some((_, mut r)) = known {
            let f = r.frame_at(t)?;
            self.keep(key, r);
            return Ok(f);
        }
        let image = still::is_other(path)
            || still::format(path).is_some_and(|f| f != image::ImageFormat::Gif || !still::is_animated(path));
        if image {
            return Ok(still::load_image(path)?.into());
        }
        let (kind, _) = probe::probe(path)?;
        if kind != MediaKind::Video {
            bail!("{} no tiene imagen", quoted(path))
        }
        let mut r = VideoReader::open_with(path, false, 0, 32 << 20)?;
        let f = r.frame_at(t)?;
        self.keep(key, r);
        Ok(f)
    }
    fn keep(&self, key: String, r: VideoReader) {
        let mut o = self.open.lock();
        o.push_front((key, r));
        o.truncate(3);
    }

    /// Like [`waveform`].
    pub fn waveform(&self, path: &Path) -> Result<Waveform> {
        let file = self.dir.join(format!("{}.onda", Self::key(path)?));
        if let Ok(b) = fs::read(&file) {
            return Ok(unpack(&b));
        }
        let packed = peaks(path)?;
        store(&file, &packed);
        Ok(unpack(&packed))
    }
}

/// Peaks as pairs of 16 bit numbers.
fn peaks(path: &Path) -> Result<Vec<u8>> {
    let mut r = AudioReader::open(path)?;
    let rate = r.sample_rate() as u64;
    let (mut out, mut n, mut cur) = (vec![], 0u64, [f32::MAX, f32::MIN]);
    let mut flush = |m: [f32; 2]| {
        m.iter().for_each(|v| out.extend(((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes()))
    };
    r.each(&mut |samples| {
        for s in samples.as_chunks::<2>().0 {
            // Peak `i` covers the samples from `i * rate / 200` on, without drifting in rates that do not divide exactly.
            cur = [cur[0].min(s[0]).min(s[1]), cur[1].max(s[0]).max(s[1])];
            n += 1;
            if n * PEAK_RATE as u64 / rate != (n - 1) * PEAK_RATE as u64 / rate {
                flush(cur);
                cur = [f32::MAX, f32::MIN];
            }
        }
    })
    .with_context(|| format!("no se pudo leer el sonido de {}", quoted(path)))?;
    if cur[0] <= cur[1] {
        flush(cur);
    }
    Ok(out)
}
fn unpack(b: &[u8]) -> Waveform {
    let v = |a: u8, b: u8| i16::from_le_bytes([a, b]) as f32 / 32767.0;
    Waveform {
        rate: PEAK_RATE,
        peaks: b.as_chunks::<4>().0.iter().map(|c| (v(c[0], c[1]), v(c[2], c[3]))).collect(),
    }
}

/// Writes aside and renames, so nobody reads half a file. Not being able to remember something is not an error.
fn store(file: &Path, data: &[u8]) {
    static N: AtomicU64 = AtomicU64::new(0);
    let tmp =
        file.with_extension(format!("{}-{}.tmp", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let r = file
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|_| fs::write(&tmp, data))
        .and_then(|_| fs::rename(&tmp, file));
    if let Err(e) = r {
        log::warn!("no se pudo guardar en la caché: {e}");
        let _ = fs::remove_file(&tmp);
    }
}

/// Deletes the oldest files until the folder fits.
fn tidy(dir: &Path, limit: u64) {
    let mut all: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
    let mut total: u64 = all.iter().map(|f| f.1).sum();
    all.sort();
    for (_, size, path) in all {
        if total <= limit {
            break;
        }
        if fs::remove_file(path).is_ok() {
            total -= size;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_cache_forgets_the_oldest_first() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..5 {
            let p = d.path().join(i.to_string());
            fs::write(&p, [0; 100]).unwrap();
            fs::File::open(&p)
                .unwrap()
                .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1000 + i))
                .unwrap();
        }
        tidy(d.path(), 250);
        let mut left: Vec<_> = fs::read_dir(d.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        left.sort();
        assert_eq!(left, ["3", "4"]);
    }
}
