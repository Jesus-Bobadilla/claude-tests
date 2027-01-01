//! Writing videos, sounds, GIFs and sequences of PNG.
//!
//! Colour goes from RGB to BT.709 video levels here, not in swscale: it is exact, uses every core and does not depend on
//! the version of FFmpeg. Encoding runs in its own thread, so whoever draws the frames only waits when it falls behind.
use crate::{
    av::{
        self, AVCodecID, AVColorPrimaries, AVColorRange, AVColorSpace, AVColorTransferCharacteristic,
        AVHWDeviceType, AVPixelFormat as Format, AVRational, AVSampleFormat, Codec, Frame, Muxer, Packet,
        Step,
    },
    errors::quoted,
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use rayon::prelude::*;
use std::{
    ffi::CStr,
    fs,
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread::JoinHandle,
};
use ve_core::FrameRate;

/// Kinds of video that can be written.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum VideoCodec {
    /// H.264 made by the processor (x264). Plays everywhere.
    H264,
    /// H.264 made by the chip of Apple computers.
    H264VideoToolbox,
    /// H.264 made by the graphics card on Linux.
    H264Vaapi,
    /// H.265 made by the processor (x265): half the size, slower.
    H265,
    /// H.265 made by the chip of Apple computers.
    H265VideoToolbox,
    /// Large files of very high quality that keep transparency, to go on editing. Needs a `.mov`.
    ProRes4444,
    /// Animated picture of 256 colours.
    Gif,
    /// One PNG per frame, with transparency: `name.png` gives `name_00000.png`, `name_00001.png`...
    PngSequence,
}
impl VideoCodec {
    /// All of them, in the order to offer them. See [`available_encoders`].
    pub const ALL: [Self; 8] = [
        Self::H264,
        Self::H264VideoToolbox,
        Self::H264Vaapi,
        Self::H265,
        Self::H265VideoToolbox,
        Self::ProRes4444,
        Self::Gif,
        Self::PngSequence,
    ];
    /// Name in FFmpeg. GIF and PNG are written without it.
    fn ffmpeg(self) -> Option<&'static CStr> {
        Some(match self {
            Self::H264 => c"libx264",
            Self::H264VideoToolbox => c"h264_videotoolbox",
            Self::H264Vaapi => c"h264_vaapi",
            Self::H265 => c"libx265",
            Self::H265VideoToolbox => c"hevc_videotoolbox",
            Self::ProRes4444 => c"prores_ks",
            Self::Gif | Self::PngSequence => return None,
        })
    }
    /// Whether transparency is kept.
    pub fn has_alpha(self) -> bool {
        matches!(self, Self::ProRes4444 | Self::Gif | Self::PngSequence)
    }
    /// Usual extension of the file.
    pub fn extension(self) -> &'static str {
        match self {
            Self::ProRes4444 => "mov",
            Self::Gif => "gif",
            Self::PngSequence => "png",
            _ => "mp4",
        }
    }
}

/// Kinds of sound that can be written.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum AudioCodec {
    /// The usual one in `.mp4`, `.mov` and `.m4a`.
    Aac,
    /// For `.mp3`.
    Mp3,
    /// Uncompressed, for `.wav` and `.mov`.
    Pcm16,
    /// The same with 24 bits.
    Pcm24,
    /// The same with 32 bit floats, which do not clip.
    PcmFloat,
    /// Compressed without loss, 24 bits.
    Flac,
}
impl AudioCodec {
    /// All of them, in the order to offer them.
    pub const ALL: [Self; 6] = [Self::Aac, Self::Mp3, Self::Pcm16, Self::Pcm24, Self::PcmFloat, Self::Flac];
    fn ffmpeg(self) -> (&'static CStr, AVSampleFormat) {
        match self {
            Self::Aac => (c"aac", AVSampleFormat::FLTP),
            Self::Mp3 => (c"libmp3lame", AVSampleFormat::FLTP),
            Self::Pcm16 => (c"pcm_s16le", AVSampleFormat::S16),
            Self::Pcm24 => (c"pcm_s24le", AVSampleFormat::S32),
            Self::PcmFloat => (c"pcm_f32le", AVSampleFormat::FLT),
            Self::Flac => (c"flac", AVSampleFormat::S32),
        }
    }
}

/// Picture part of an export.
#[derive(Clone, PartialEq, Debug)]
pub struct VideoSettings {
    /// Size of the frames that will be given. Odd sizes lose their last row or column, which video does not admit.
    pub width: u32,
    /// See `width`.
    pub height: u32,
    /// Exact rate: frame `n` starts at `n / fps`.
    pub fps: FrameRate,
    /// Kind of video.
    pub codec: VideoCodec,
    /// Constant quality (CRF): 0 is perfect, 18 cannot be told from the original, 23 is normal, 51 is the worst.
    /// Hardware encoders turn it into a similar bit rate.
    pub quality: u8,
    /// Effort of x264 and x265, from `ultrafast` to `veryslow`.
    pub preset: String,
    /// Bits per second. Replaces `quality`.
    pub bitrate: Option<u64>,
    /// 10 bits per channel (H.265 only): soft gradients without bands.
    pub ten_bit: bool,
}
impl VideoSettings {
    /// Very high quality at normal speed.
    pub fn new(width: u32, height: u32, fps: FrameRate, codec: VideoCodec) -> Self {
        Self {
            width,
            height,
            fps,
            codec,
            quality: 18,
            preset: "medium".into(),
            bitrate: None,
            ten_bit: false,
        }
    }
}
/// Sound part of an export.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AudioSettings {
    /// Kind of sound.
    pub codec: AudioCodec,
    /// Samples per second of what will be given.
    pub sample_rate: u32,
    /// Bits per second, for AAC and MP3.
    pub bitrate: u64,
}
impl AudioSettings {
    /// 256 kbit/s where it applies.
    pub fn new(codec: AudioCodec, sample_rate: u32) -> Self {
        Self { codec, sample_rate, bitrate: 256_000 }
    }
}
/// What to write. Without video, a file with only sound.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct EncoderSettings {
    /// Picture, if any.
    pub video: Option<VideoSettings>,
    /// Sound, if any.
    pub audio: Option<AudioSettings>,
}

/// Packed frame with sRGB values and straight alpha, without spaces between rows.
#[derive(Clone, Copy, Debug)]
pub enum FramePixels<'a> {
    /// 8 bits per channel.
    Rgba8(&'a [u8]),
    /// 16 bits per channel.
    Rgba16(&'a [u16]),
}

/// What this computer can write. Hardware encoders are tried for real, once.
pub fn available_encoders() -> &'static (Vec<VideoCodec>, Vec<AudioCodec>) {
    static LIST: OnceLock<(Vec<VideoCodec>, Vec<AudioCodec>)> = OnceLock::new();
    LIST.get_or_init(|| {
        let works = |c: VideoCodec| match (c.ffmpeg(), c) {
            (None, _) => true,
            (
                Some(n),
                VideoCodec::H264VideoToolbox | VideoCodec::H264Vaapi | VideoCodec::H265VideoToolbox,
            ) => {
                av::has_encoder(n)
                    && video_codec(&VideoSettings::new(1280, 720, FrameRate::FPS_30, c))
                        .and_then(|mut c| Ok(c.open()?))
                        .is_ok()
            }
            (Some(n), _) => av::has_encoder(n),
        };
        av::init();
        (
            VideoCodec::ALL.into_iter().filter(|c| works(*c)).collect(),
            AudioCodec::ALL.into_iter().filter(|c| av::has_encoder(c.ffmpeg().0)).collect(),
        )
    })
}

// ---------------------------------------------------------------------------------------------------------------- colour

/// A channel of the frames given: 8 or 16 bits.
trait Channel: Copy + Sync + Send {
    const MAX: i32;
    /// Bits dropped from the sum of eight samples: 16 bit ones have precision to spare and the products must fit.
    const SPARE: u32;
    fn get(self) -> i32;
}
impl Channel for u8 {
    const MAX: i32 = 255;
    const SPARE: u32 = 0;
    #[inline(always)]
    fn get(self) -> i32 {
        self as i32
    }
}
impl Channel for u16 {
    const MAX: i32 = 65535;
    const SPARE: u32 = 3;
    #[inline(always)]
    fn get(self) -> i32 {
        self as i32
    }
}

/// Where a colour goes: 8 bit samples or 16 bit ones.
trait Sample: Copy + Sync + Send {
    fn from(v: i32) -> Self;
    fn put(row: &mut [u8], i: usize, v: Self);
}
impl Sample for u8 {
    #[inline(always)]
    fn from(v: i32) -> Self {
        v as u8
    }
    #[inline(always)]
    fn put(row: &mut [u8], i: usize, v: Self) {
        row[i] = v
    }
}
impl Sample for u16 {
    #[inline(always)]
    fn from(v: i32) -> Self {
        v as u16
    }
    #[inline(always)]
    fn put(row: &mut [u8], i: usize, v: Self) {
        row.as_chunks_mut::<2>().0[i] = v.to_le_bytes()
    }
}

/// BT.709 from R'G'B' to video levels, in fixed point.
#[derive(Clone, Copy)]
struct Matrix {
    y: [i32; 3],
    u: [i32; 3],
    v: [i32; 3],
    base_y: i32,
    base_c: i32,
    shift: u32,
}
impl Matrix {
    /// For inputs up to `max` and outputs of `bits`. Everything fits in 32 bits.
    fn new(max: i32, bits: u32) -> Self {
        const K: [f64; 3] = [0.2126, 0.7152, 0.0722];
        let (shift, unit) = (30 - bits, (1 << (bits - 8)) as f64);
        let scale = |k: [f64; 3], range: f64| {
            k.map(|k| (k * range * unit / max as f64 * (1u64 << shift) as f64).round() as i32)
        };
        let half = 1 << (shift - 1);
        let (u, v) = (
            [-K[0], -K[1], 1.0 - K[2]].map(|k| k / (2.0 * (1.0 - K[2]))),
            [1.0 - K[0], -K[1], -K[2]].map(|k| k / (2.0 * (1.0 - K[0]))),
        );
        Self {
            y: scale(K, 219.0),
            u: scale(u, 224.0),
            v: scale(v, 224.0),
            base_y: ((16 << (bits - 8)) << shift) + half,
            base_c: ((128 << (bits - 8)) << shift) + half,
            shift,
        }
    }
    #[inline(always)]
    fn apply(k: [i32; 3], base: i32, shift: u32, c: [i32; 3]) -> i32 {
        (k[0] * c[0] + k[1] * c[1] + k[2] * c[2] + base) >> shift
    }
}

fn luma<C: Channel, S: Sample>(src: &[[C; 4]], dst: &mut [u8], m: Matrix) {
    for (i, p) in src.iter().enumerate() {
        S::put(dst, i, S::from(Matrix::apply(m.y, m.base_y, m.shift, [p[0].get(), p[1].get(), p[2].get()])));
    }
}

/// 4:2:0. `m` is made for sums of eight samples: chroma sits over the left pixel of each pair, as players expect, so the
/// neighbours on both sides weigh half.
fn chroma<C: Channel, S: Sample>(a: &[[C; 4]], b: &[[C; 4]], u: &mut [u8], v: &mut [u8], m: Matrix) {
    for i in 0..a.len() / 2 {
        let x = i * 2;
        let (l, r) = (x.saturating_sub(1), x + 1);
        let c = [0, 1, 2]
            .map(|k| {
                a[l][k].get()
                    + b[l][k].get()
                    + 2 * (a[x][k].get() + b[x][k].get())
                    + a[r][k].get()
                    + b[r][k].get()
            })
            .map(|s| s >> C::SPARE);
        S::put(u, i, S::from(Matrix::apply(m.u, m.base_c, m.shift, c)));
        S::put(v, i, S::from(Matrix::apply(m.v, m.base_c, m.shift, c)));
    }
}

/// Fills a frame from packed pixels `stride` pixels apart.
fn to_video<C: Channel>(src: &[C], stride: usize, f: &mut Frame) -> Result<()> {
    let (w, h, format) = (f.width as usize, f.height as usize, Format(f.format));
    let src = src.as_chunks::<4>().0;
    ensure!(src.len() >= stride * h && stride >= w, "el cuadro no tiene el tamaño anunciado");
    let row = |y: usize| &src[y * stride..][..w];
    match format {
        Format::YUV420P | Format::NV12 | Format::YUV420P10LE => {
            let deep = format == Format::YUV420P10LE;
            let bits = if deep { 10 } else { 8 };
            let (my, mc) = (Matrix::new(C::MAX, bits), Matrix::new((C::MAX * 8) >> C::SPARE, bits));
            let lines = |y: usize, l: &mut [u8], stride_y: usize, u: &mut [u8], v: &mut [u8]| {
                let (a, b) = (row(y * 2), row(y * 2 + 1));
                let (la, lb) = l.split_at_mut(stride_y);
                if deep {
                    luma::<C, u16>(a, la, my);
                    luma::<C, u16>(b, lb, my);
                    chroma::<C, u16>(a, b, u, v, mc);
                } else {
                    luma::<C, u8>(a, la, my);
                    luma::<C, u8>(b, lb, my);
                    chroma::<C, u8>(a, b, u, v, mc);
                }
            };
            if format == Format::NV12 {
                let [(l, sl), (c, sc)] = f.planes_mut::<2>();
                l.par_chunks_mut(sl * 2).zip(c.par_chunks_mut(sc)).take(h / 2).enumerate().for_each_init(
                    || vec![0; w / 2],
                    |tmp, (y, (l, c))| {
                        let (a, b) = (&mut c[..w], &mut tmp[..]);
                        lines(y, l, sl, a, b);
                        for i in (0..w / 2).rev() {
                            a[i * 2] = a[i];
                            a[i * 2 + 1] = b[i];
                        }
                    },
                );
            } else {
                let [(l, sl), (u, su), (v, sv)] = f.planes_mut::<3>();
                l.par_chunks_mut(sl * 2)
                    .zip(u.par_chunks_mut(su))
                    .zip(v.par_chunks_mut(sv))
                    .take(h / 2)
                    .enumerate()
                    .for_each(|(y, ((l, u), v))| lines(y, l, sl, u, v));
            }
        }
        Format::YUVA444P10LE => {
            let m = Matrix::new(C::MAX, 10);
            let [(l, sl), (u, su), (v, sv), (a, sa)] = f.planes_mut::<4>();
            l.par_chunks_mut(sl)
                .zip(u.par_chunks_mut(su))
                .zip(v.par_chunks_mut(sv))
                .zip(a.par_chunks_mut(sa))
                .take(h)
                .enumerate()
                .for_each(|(y, (((l, u), v), a))| {
                    for (i, p) in row(y).iter().enumerate() {
                        let c = [p[0].get(), p[1].get(), p[2].get()];
                        u16::put(l, i, Matrix::apply(m.y, m.base_y, m.shift, c) as u16);
                        u16::put(u, i, Matrix::apply(m.u, m.base_c, m.shift, c) as u16);
                        u16::put(v, i, Matrix::apply(m.v, m.base_c, m.shift, c) as u16);
                        u16::put(
                            a,
                            i,
                            ((p[3].get() as u32 * 1023 + C::MAX as u32 / 2) / C::MAX as u32) as u16,
                        );
                    }
                });
        }
        _ => bail!("formato de imagen no admitido"),
    }
    Ok(())
}

// -------------------------------------------------------------------------------------------------------------- encoders

fn ratio(num: u32, den: u32) -> AVRational {
    AVRational { num: num as i32, den: den as i32 }
}

/// Configured but not opened.
fn video_codec(v: &VideoSettings) -> Result<Codec> {
    let name = v.codec.ffmpeg().context("este formato no usa FFmpeg")?;
    let mut c = Codec::encoder(name)?;
    (c.width, c.height) = (v.width as i32, v.height as i32);
    (c.time_base, c.framerate, c.sample_aspect_ratio) =
        (ratio(v.fps.den, v.fps.num), ratio(v.fps.num, v.fps.den), ratio(1, 1));
    // The pictures are sRGB, but the label everybody uses for normal video is BT.709: players and other editors then show
    // the result like the camera files it came from, and this program reads both labels the same way.
    (c.colorspace, c.color_primaries, c.color_trc, c.color_range) = (
        AVColorSpace::BT709,
        AVColorPrimaries::BT709,
        AVColorTransferCharacteristic::BT709,
        AVColorRange::MPEG,
    );
    c.thread_count = 0;
    // A key frame every two seconds makes the result easy to jump in.
    c.gop_size = v.fps.nominal() as i32 * 2;
    let quality = v.quality.min(51);
    // About a tenth of a bit per pixel looks like CRF 23, and six steps of CRF double the size.
    let about =
        v.width as f64 * v.height as f64 * v.fps.as_f64() * 0.1 * 2f64.powf((23.0 - quality as f64) / 6.0);
    let rate = v.bitrate.unwrap_or(about as u64).clamp(100_000, 800_000_000) as i64;
    // `hvc1` is the only mark of H.265 that Apple players take.
    let hvc1 = u32::from_le_bytes(*b"hvc1");
    c.pix_fmt = Format::YUV420P;
    match v.codec {
        VideoCodec::H264 | VideoCodec::H265 => {
            c.option(c"preset", &v.preset).context("la velocidad de codificación no es válida")?;
            if v.bitrate.is_some() {
                c.bit_rate = rate;
            } else {
                c.option(c"crf", &quality.to_string())?;
            }
            if v.codec == VideoCodec::H265 {
                c.option(c"x265-params", "log-level=none")?;
                c.codec_tag = hvc1;
                if v.ten_bit {
                    c.pix_fmt = Format::YUV420P10LE;
                }
            }
        }
        VideoCodec::H264VideoToolbox | VideoCodec::H265VideoToolbox => {
            c.bit_rate = rate;
            c.pix_fmt = Format::NV12;
            c.option(c"allow_sw", "1")?;
            if v.codec == VideoCodec::H265VideoToolbox {
                c.codec_tag = hvc1;
            }
        }
        VideoCodec::H264Vaapi => {
            c.bit_rate = rate;
            c.upload_pool(AVHWDeviceType::VAAPI, Format::VAAPI, Format::NV12)
                .context("no hay una tarjeta gráfica que codifique video")?;
        }
        VideoCodec::ProRes4444 => {
            c.pix_fmt = Format::YUVA444P10LE;
            c.option(c"profile", "4444")?;
            c.option(c"vendor", "apl0")?;
            c.option(c"alpha_bits", "16")?;
        }
        VideoCodec::Gif | VideoCodec::PngSequence => {}
    }
    Ok(c)
}

fn audio_codec(a: &AudioSettings) -> Result<Codec> {
    let (name, format) = a.codec.ffmpeg();
    let mut c = Codec::encoder(name)?;
    (c.sample_rate, c.sample_fmt, c.time_base) = (a.sample_rate as i32, format, ratio(1, a.sample_rate));
    c.stereo();
    match a.codec {
        AudioCodec::Aac | AudioCodec::Mp3 => {
            c.bit_rate =
                a.bitrate.clamp(32_000, if a.codec == AudioCodec::Mp3 { 320_000 } else { 512_000 }) as i64
        }
        AudioCodec::Flac | AudioCodec::Pcm24 => c.bits_per_raw_sample = 24,
        _ => {}
    }
    Ok(c)
}

struct Track {
    codec: Codec,
    stream: usize,
    time_base: AVRational,
}

/// Everything that is written through FFmpeg.
struct Film {
    mux: Muxer,
    video: Option<Track>,
    upload: bool,
    audio: Option<Track>,
    pending: Vec<f32>,
    samples: i64,
    packet: Packet,
}

impl Film {
    fn open(path: &Path, s: &EncoderSettings) -> Result<(Self, Format)> {
        let mut mux = Muxer::create(path, None)?;
        let mut add = |mut codec: Codec| -> Result<Track> {
            mux.prepare(&mut codec);
            if !mux.accepts(&codec) {
                bail!(
                    "un archivo «.{}» no admite este códec",
                    path.extension().unwrap_or_default().to_string_lossy()
                )
            }
            codec.open().context("el codificador no admite estos ajustes")?;
            Ok(Track { stream: mux.add(&codec)?, time_base: codec.time_base, codec })
        };
        let video = s.video.as_ref().map(|v| add(video_codec(v)?)).transpose()?;
        let audio = s.audio.as_ref().map(|a| add(audio_codec(a)?)).transpose()?;
        // The index goes first, so that the file starts playing before it is fully downloaded.
        mux.begin(&[(c"movflags", c"+faststart")])?;
        let upload = video.as_ref().is_some_and(|v| !v.codec.hw_frames_ctx.is_null());
        let format =
            if upload { Format::NV12 } else { video.as_ref().map_or(Format::NONE, |v| v.codec.pix_fmt) };
        Ok((Self { mux, video, upload, audio, pending: vec![], samples: 0, packet: Packet::new()? }, format))
    }

    fn encode(mux: &mut Muxer, t: &mut Track, p: &mut Packet, f: Option<&Frame>, length: i64) -> Result<()> {
        t.codec.send_frame(f).context("falló el codificador")?;
        while let Step::Ready = t.codec.receive_packet(p).context("falló el codificador")? {
            // Without it the last frame would last nothing.
            if p.duration <= 0 {
                p.duration = length;
            }
            mux.write(t.stream, p, t.time_base)?;
        }
        Ok(())
    }

    fn picture(&mut self, f: &Frame) -> Result<()> {
        let Some(t) = &mut self.video else { return Ok(()) };
        let card =
            if self.upload { Some(t.codec.upload(f).context("falló la tarjeta gráfica")?) } else { None };
        Self::encode(&mut self.mux, t, &mut self.packet, Some(card.as_ref().unwrap_or(f)), 1)
    }

    fn sound(&mut self, samples: &[f32], last: bool) -> Result<()> {
        let Some(t) = &mut self.audio else { return Ok(()) };
        self.pending.extend_from_slice(samples);
        let block = match t.codec.block() {
            0 => 4096,
            n => n,
        };
        let mut used = 0;
        loop {
            let n = ((self.pending.len() - used) / 2).min(block);
            if n == 0 || n < block && !last {
                break;
            }
            let format = t.codec.sample_fmt;
            let mut f = Frame::sound(format, t.codec.sample_rate as u32, n)?;
            f.pts = self.samples;
            let s = &self.pending[used..used + n * 2];
            let whole = |v: f32, max: f64| (v as f64 * max).round().clamp(-max, max - 1.0);
            match format {
                AVSampleFormat::FLTP => {
                    for c in 0..2 {
                        f.sound_plane_mut(c)
                            .as_chunks_mut()
                            .0
                            .iter_mut()
                            .zip(s.iter().skip(c).step_by(2))
                            .for_each(|(o, v)| *o = v.to_ne_bytes());
                    }
                }
                AVSampleFormat::FLT => f
                    .sound_plane_mut(0)
                    .as_chunks_mut()
                    .0
                    .iter_mut()
                    .zip(s)
                    .for_each(|(o, v)| *o = v.to_ne_bytes()),
                AVSampleFormat::S16 => f
                    .sound_plane_mut(0)
                    .as_chunks_mut()
                    .0
                    .iter_mut()
                    .zip(s)
                    .for_each(|(o, v)| *o = (whole(*v, 32768.0) as i16).to_ne_bytes()),
                // 24 bits, in the high part of 32.
                _ => f
                    .sound_plane_mut(0)
                    .as_chunks_mut()
                    .0
                    .iter_mut()
                    .zip(s)
                    .for_each(|(o, v)| *o = ((whole(*v, 8388608.0) as i32) << 8).to_ne_bytes()),
            }
            Self::encode(&mut self.mux, t, &mut self.packet, Some(&f), n as i64)?;
            self.samples += n as i64;
            used += n * 2;
        }
        self.pending.drain(..used);
        Ok(())
    }

    fn finish(mut self) -> Result<()> {
        self.sound(&[], true)?;
        if let Some(t) = &mut self.video {
            Self::encode(&mut self.mux, t, &mut self.packet, None, 1)?;
        }
        if let Some(t) = &mut self.audio {
            Self::encode(&mut self.mux, t, &mut self.packet, None, 0)?;
        }
        self.mux.finish()
    }
}

/// Frames waiting to be written, already in the form the encoder wants.
enum Message {
    Video(Frame),
    Picture(image::DynamicImage, i64),
    Sound(Vec<f32>),
    End,
}

type Gif = image::codecs::gif::GifEncoder<std::io::BufWriter<fs::File>>;
enum Writer {
    Film(Box<Film>),
    /// The last frame waits for the next one to know how long it lasts.
    Gif {
        file: Gif,
        fps: FrameRate,
        last: Option<(image::RgbaImage, i64)>,
    },
    Png {
        base: PathBuf,
        written: Vec<PathBuf>,
    },
}
impl Writer {
    fn run(mut self, queue: Receiver<Message>) -> Result<()> {
        let r = loop {
            let Ok(m) = queue.recv() else { break Err(anyhow!("exportación cancelada")) };
            let r = match (&mut self, m) {
                (_, Message::End) => break Ok(()),
                (Self::Film(f), Message::Video(p)) => f.picture(&p),
                (Self::Film(f), Message::Sound(s)) => f.sound(&s, false),
                (Self::Gif { file, fps, last }, Message::Picture(p, n)) => {
                    gif_frame(file, *fps, last, Some((p.into_rgba8(), n)))
                }
                (Self::Png { base, written }, Message::Picture(p, n)) => {
                    let stem = base.file_stem().unwrap_or_default().to_string_lossy();
                    let path = base.with_file_name(format!("{stem}_{n:05}.png"));
                    written.push(path.clone());
                    fs::File::create(&path)
                        .map_err(image::ImageError::IoError)
                        .and_then(|f| {
                            let fast = image::codecs::png::PngEncoder::new_with_quality(
                                std::io::BufWriter::new(f),
                                image::codecs::png::CompressionType::Fast,
                                image::codecs::png::FilterType::Adaptive,
                            );
                            p.write_with_encoder(fast)
                        })
                        .with_context(|| format!("no se pudo escribir {}", quoted(&path)))
                }
                _ => Ok(()),
            };
            if r.is_err() {
                break r;
            }
        };
        match (self, r) {
            (Self::Film(f), Ok(())) => f.finish(),
            (Self::Gif { mut file, fps, mut last }, Ok(())) => gif_frame(&mut file, fps, &mut last, None),
            (Self::Png { written, .. }, Err(e)) => {
                written.iter().for_each(|p| {
                    let _ = fs::remove_file(p);
                });
                Err(e)
            }
            (_, r) => r,
        }
    }
}

/// Writes the frame that was waiting. GIF counts time in hundredths, so lengths alternate to keep the average exact.
fn gif_frame(
    file: &mut Gif,
    fps: FrameRate,
    last: &mut Option<(image::RgbaImage, i64)>,
    new: Option<(image::RgbaImage, i64)>,
) -> Result<()> {
    let at = |n: i64| (n as i128 * 100 * fps.den as i128 * 2 + fps.num as i128) / (2 * fps.num as i128);
    let Some((p, n)) = last.take() else {
        *last = new;
        return Ok(());
    };
    let length = at(new.as_ref().map_or(n + 1, |x| x.1)) - at(n);
    // Browsers slow down frames shorter than two hundredths: leave some out instead.
    if new.is_some() && length < 2 {
        *last = Some((p, n));
        return Ok(());
    }
    *last = new;
    let delay = image::Delay::from_numer_denom_ms(length.clamp(2, 60_000) as u32 * 10, 1);
    file.encode_frame(image::Frame::from_parts(p, 0, 0, delay)).context("no se pudo escribir el GIF")
}

/// Writes a file from frames and sound given in order. Nothing appears at the destination until [`Encoder::finish`]; if it
/// is dropped before, what was written is deleted.
pub struct Encoder {
    queue: Option<SyncSender<Message>>,
    thread: Option<JoinHandle<Result<()>>>,
    path: PathBuf,
    /// Where it is being written. `None` for sequences.
    part: Option<PathBuf>,
    /// Size of the frames received, and of the video.
    given: (u32, u32),
    size: (u32, u32),
    format: Format,
    last: i64,
}

impl Encoder {
    /// Starts a file. The extension decides the container: mp4, mov, mkv, m4a, wav, flac, mp3, gif, png.
    pub fn create(path: &Path, mut settings: EncoderSettings) -> Result<Self> {
        let given = settings.video.as_ref().map_or((0, 0), |v| (v.width, v.height));
        let mut size = given;
        if let Some(v) = &mut settings.video {
            ensure!(
                v.width >= 2 && v.height >= 2 && v.width <= 16384 && v.height <= 16384,
                "el tamaño {}×{} no es válido",
                v.width,
                v.height
            );
            ensure!(v.fps.num > 0 && v.fps.den > 0, "los cuadros por segundo no son válidos");
            if v.codec.ffmpeg().is_some() {
                (v.width, v.height) = (v.width & !1, v.height & !1);
            }
            size = (v.width, v.height);
        }
        ensure!(settings.video.is_some() || settings.audio.is_some(), "no hay nada que exportar");
        if let Some(d) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(d).with_context(|| format!("no se pudo crear la carpeta {}", d.display()))?;
        }
        let ext = path.extension().unwrap_or_default().to_string_lossy().into_owned();
        let part = path.with_file_name(format!(
            ".{}.parcial-{}.{ext}",
            path.file_stem().unwrap_or_default().to_string_lossy(),
            std::process::id()
        ));
        let fail = || format!("no se pudo crear {}", quoted(path));
        let (writer, format, part) = match &settings.video {
            Some(VideoSettings { codec: VideoCodec::PngSequence, .. }) => {
                (Writer::Png { base: path.into(), written: vec![] }, Format::NONE, None)
            }
            Some(VideoSettings { codec: VideoCodec::Gif, fps, .. }) => {
                let mut file = Gif::new_with_speed(
                    std::io::BufWriter::new(fs::File::create(&part).with_context(fail)?),
                    10,
                );
                file.set_repeat(image::codecs::gif::Repeat::Infinite).with_context(fail)?;
                (Writer::Gif { file, fps: *fps, last: None }, Format::NONE, Some(part))
            }
            _ => match Film::open(&part, &settings) {
                Ok((f, format)) => (Writer::Film(Box::new(f)), format, Some(part)),
                Err(e) => {
                    let _ = fs::remove_file(&part);
                    return Err(e).with_context(fail);
                }
            },
        };
        let (queue, rx) = sync_channel(4);
        let thread = std::thread::Builder::new().name("codificador".into()).spawn(move || writer.run(rx))?;
        Ok(Self {
            queue: Some(queue),
            thread: Some(thread),
            path: path.into(),
            part,
            given,
            size,
            format,
            last: -1,
        })
    }

    /// Size of the video being written.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Adds the frame number `index`. Numbers must grow; if some are missing, the previous frame lasts longer.
    /// Opaque formats ignore alpha.
    pub fn push_video(&mut self, pixels: FramePixels, index: i64) -> Result<()> {
        ensure!(self.given.0 > 0, "este archivo no tiene video");
        ensure!(index > self.last, "el cuadro {index} llega después del {}", self.last);
        self.last = index;
        let (w, h) = self.given;
        let m = if self.format == Format::NONE {
            let bad = || anyhow!("el cuadro no tiene el tamaño anunciado");
            Message::Picture(
                match pixels {
                    FramePixels::Rgba8(p) => {
                        image::RgbaImage::from_raw(w, h, p.to_vec()).ok_or_else(bad)?.into()
                    }
                    FramePixels::Rgba16(p) => {
                        image::ImageBuffer::<image::Rgba<u16>, _>::from_raw(w, h, p.to_vec())
                            .ok_or_else(bad)?
                            .into()
                    }
                },
                index,
            )
        } else {
            let mut f = Frame::picture(self.format, self.size.0, self.size.1)?;
            (f.colorspace, f.color_primaries, f.color_trc, f.color_range) = (
                AVColorSpace::BT709,
                AVColorPrimaries::BT709,
                AVColorTransferCharacteristic::BT709,
                AVColorRange::MPEG,
            );
            f.pts = index;
            match pixels {
                FramePixels::Rgba8(p) => to_video(p, w as usize, &mut f)?,
                FramePixels::Rgba16(p) => to_video(p, w as usize, &mut f)?,
            }
            Message::Video(f)
        };
        self.send(m)
    }

    /// Adds interleaved stereo sound after the previous one. Give it along with the frames: a file mixes both.
    pub fn push_audio(&mut self, samples: &[f32]) -> Result<()> {
        self.send(Message::Sound(samples.to_vec()))
    }

    fn send(&mut self, m: Message) -> Result<()> {
        match &self.queue {
            Some(q) if q.send(m).is_ok() => Ok(()),
            _ => Err(self.join().err().unwrap_or_else(|| anyhow!("la exportación ya había terminado"))),
        }
    }
    fn join(&mut self) -> Result<()> {
        self.queue = None;
        let r = match self.thread.take() {
            Some(t) => t.join().unwrap_or_else(|_| Err(anyhow!("error interno al codificar"))),
            None => Ok(()),
        };
        r.with_context(|| format!("no se pudo exportar {}", quoted(&self.path)))
    }

    /// Writes what is left and puts the file in its place.
    pub fn finish(mut self) -> Result<()> {
        self.send(Message::End)?;
        self.join()?;
        if let Some(p) = self.part.take() {
            fs::rename(&p, &self.path)
                .with_context(|| format!("no se pudo guardar {}", quoted(&self.path)))?;
        }
        Ok(())
    }
}
impl Drop for Encoder {
    fn drop(&mut self) {
        let _ = self.join();
        if let Some(p) = &self.part {
            let _ = fs::remove_file(p);
        }
    }
}

/// Codec of a light copy for editing: small groups, nothing that makes decoding slow.
pub(crate) fn proxy_codec(
    width: u32,
    height: u32,
    fps: FrameRate,
    time_base: AVRational,
    alpha: bool,
) -> Result<Codec> {
    let codec = if alpha {
        VideoCodec::ProRes4444
    } else if av::has_encoder(c"libx264") {
        VideoCodec::H264
    } else {
        VideoCodec::H264VideoToolbox
    };
    let mut c = video_codec(&VideoSettings {
        quality: 22,
        preset: "superfast".into(),
        ..VideoSettings::new(width, height, fps, codec)
    })?;
    c.time_base = time_base;
    (c.gop_size, c.max_b_frames) = (6, 0);
    if codec == VideoCodec::H264 {
        c.option(c"tune", "fastdecode")?;
        c.option(c"forced-idr", "1")?;
    }
    if codec == VideoCodec::H264VideoToolbox {
        c.pix_fmt = Format::YUV420P;
    }
    debug_assert!(c.codec_id == AVCodecID::H264 || alpha);
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Compared with the formula in floating point, for every depth.
    #[test]
    fn rgb_to_video_levels_is_exact() {
        let colours: Vec<[u8; 4]> = (0..4096u32)
            .map(|i| [(i * 37) as u8, ((i * 101) >> 2) as u8, ((i * 59) >> 4) as u8, 255])
            .chain([[255; 4], [0, 0, 0, 255], [255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]])
            .collect();
        for c in colours {
            let [r, g, b] = [c[0], c[1], c[2]].map(|v| v as f64 / 255.0);
            let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let (u, v) = ((b - y) / 1.8556, (r - y) / 1.5748);
            for (format, unit, step) in [
                (Format::YUV420P, 1.0, 1),
                (Format::NV12, 1.0, 2),
                (Format::YUV420P10LE, 4.0, 1),
                (Format::YUVA444P10LE, 4.0, 1),
            ] {
                let want = [16.0 + 219.0 * y, 128.0 + 224.0 * u, 128.0 + 224.0 * v].map(|v| v * unit);
                for wide in [false, true] {
                    let mut f = Frame::picture(format, 4, 2).unwrap();
                    let px: Vec<u8> = c.iter().copied().cycle().take(32).collect();
                    if wide {
                        to_video(&px.iter().map(|v| *v as u16 * 257).collect::<Vec<_>>(), 4, &mut f).unwrap()
                    } else {
                        to_video(&px, 4, &mut f).unwrap()
                    }
                    let get = |p: usize, i: usize| {
                        if unit > 1.0 {
                            let d = f.row(p, 0, i * 2 + 2);
                            u16::from_le_bytes([d[i * 2], d[i * 2 + 1]]) as f64
                        } else {
                            f.row(p, 0, i + 1)[i] as f64
                        }
                    };
                    let got = if step == 2 {
                        [get(0, 1), get(1, 2), get(1, 3)]
                    } else {
                        [get(0, 1), get(1, 1), get(2, 1)]
                    };
                    assert!(
                        got.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.62),
                        "{c:?} {format:?}: {got:?} {want:?}"
                    );
                }
            }
        }
    }
}
