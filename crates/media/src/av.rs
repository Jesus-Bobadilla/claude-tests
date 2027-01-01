//! Thin owners over the raw FFmpeg API: each type frees what it holds and turns error codes into `Result`.
//!
//! Every `unsafe` of the crate lives here. Only calls that exist unchanged from FFmpeg 5.1 to 9.0 are used, and
//! constants that changed their C type between versions (macros that became enums) are spelled out as numbers.
#![allow(unsafe_code)]
use crate::errors::AvError;
use anyhow::{Context, Result, anyhow, bail};
use ffmpeg_the_third::ffi::*;
use std::{
    ffi::{CStr, CString, c_int, c_void},
    ops::{Deref, DerefMut},
    path::Path,
    ptr,
    sync::Once,
};
use ve_core::{Time, time::TICKS_PER_SECOND};

pub use ffmpeg_the_third::ffi::{
    AVChannel, AVCodecContext, AVCodecID, AVColorPrimaries, AVColorRange, AVColorSpace,
    AVColorTransferCharacteristic, AVFormatContext, AVFrame, AVHWDeviceType, AVMediaType, AVPacket,
    AVPixelFormat, AVRational, AVSampleFormat, AVStream,
};

const SEEK_BACKWARD: c_int = 1;
const SWS_BILINEAR: c_int = 2;
const SWS_AREA: c_int = 32;
const SWS_FULL_CHR_H_INT: c_int = 0x2000;
const SWS_ACCURATE_RND: c_int = 0x40000;
const SWS_BITEXACT: c_int = 0x80000;
const DISPOSITION_ATTACHED_PIC: c_int = 0x400;
const DISPOSITION_TIMED_THUMBNAILS: c_int = 0x800;
const DISPOSITION_DEFAULT: c_int = 1;
const CODEC_FLAG_GLOBAL_HEADER: c_int = 1 << 22;
const FORMAT_GLOBAL_HEADER: c_int = 0x40;
const HW_CONFIG_DEVICE_CTX: c_int = 1;
pub const PIX_BE: u64 = 1;
pub const PIX_PAL: u64 = 2;
pub const PIX_BITSTREAM: u64 = 4;
pub const PIX_PLANAR: u64 = 16;
pub const PIX_RGB: u64 = 32;
pub const PIX_ALPHA: u64 = 128;
pub const PIX_FLOAT: u64 = 512;

/// Silences FFmpeg, which otherwise writes to the terminal. Errors reach the user through `Result`.
pub fn init() {
    static ONCE: Once = Once::new();
    // SAFETY: a plain global setter.
    ONCE.call_once(|| unsafe {
        av_log_set_level(if std::env::var_os("MONTAJE_FFMPEG_LOG").is_some() { 32 } else { 8 })
    });
}

fn check(code: c_int) -> Result<c_int, AvError> {
    if code < 0 { Err(AvError(code)) } else { Ok(code) }
}

/// `file:` stops FFmpeg from reading names like `a:b.mp4` as a protocol.
fn url(path: &Path) -> Result<CString> {
    let mut b = b"file:".to_vec();
    b.extend_from_slice(path.as_os_str().as_encoded_bytes());
    CString::new(b).map_err(|_| anyhow!("el nombre del archivo no es válido"))
}

fn text(p: *const std::ffi::c_char) -> String {
    // SAFETY: FFmpeg names are static zero terminated strings; null is handled.
    if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
}

/// Timestamp in `tb` units to editor ticks, exact for every usual time base.
pub fn to_time(ts: i64, tb: AVRational) -> Time {
    let d = (tb.den as i128).max(1);
    let n = ts as i128 * tb.num as i128 * TICKS_PER_SECOND as i128;
    Time((n + d / 2).div_euclid(d) as i64)
}
/// Editor ticks to `tb` units, rounded down.
pub fn from_time(t: Time, tb: AVRational) -> i64 {
    (t.0 as i128 * tb.den as i128).div_euclid((tb.num as i128 * TICKS_PER_SECOND as i128).max(1)) as i64
}
fn known(ts: i64) -> Option<i64> {
    (ts != AV_NOPTS_VALUE).then_some(ts)
}

macro_rules! owner {
    ($(#[$m:meta])* $name:ident, $raw:ty, $free:expr) => {
        $(#[$m])*
        pub struct $name(*mut $raw);
        // SAFETY: FFmpeg objects may move between threads; `&mut self` keeps them on one at a time.
        unsafe impl Send for $name {}
        impl Deref for $name {
            type Target = $raw;
            // SAFETY: the pointer is checked when built and lives until drop.
            fn deref(&self) -> &$raw { unsafe { &*self.0 } }
        }
        impl DerefMut for $name {
            // SAFETY: as above, and the borrow is unique.
            fn deref_mut(&mut self) -> &mut $raw { unsafe { &mut *self.0 } }
        }
        impl Drop for $name {
            // SAFETY: freed once, by its only owner.
            fn drop(&mut self) { unsafe { ($free)(&mut self.0) } }
        }
    };
}

owner!(
    /// Compressed data of one frame.
    Packet,
    AVPacket,
    |p: &mut *mut AVPacket| av_packet_free(p)
);
owner!(
    /// Decoded picture or sound.
    Frame,
    AVFrame,
    |p: &mut *mut AVFrame| av_frame_free(p)
);
owner!(
    /// File being read.
    Input,
    AVFormatContext,
    |p: &mut *mut AVFormatContext| avformat_close_input(p)
);
owner!(
    /// Decoder or encoder.
    Codec,
    AVCodecContext,
    |p: &mut *mut AVCodecContext| avcodec_free_context(p)
);

impl Packet {
    pub fn new() -> Result<Self> {
        // SAFETY: allocation, null is checked.
        let p = unsafe { av_packet_alloc() };
        if p.is_null() {
            bail!("sin memoria")
        }
        Ok(Self(p))
    }
    /// Another owner of the same bytes.
    pub fn share(&self) -> Result<Self> {
        // SAFETY: `self` is valid; null is checked.
        let p = unsafe { av_packet_clone(self.0) };
        if p.is_null() {
            bail!("sin memoria")
        }
        Ok(Self(p))
    }
    pub fn pts(&self) -> Option<i64> {
        known(self.pts)
    }
    pub fn dts(&self) -> Option<i64> {
        known(self.dts)
    }
}

impl Frame {
    pub fn new() -> Result<Self> {
        // SAFETY: allocation, null is checked.
        let p = unsafe { av_frame_alloc() };
        if p.is_null() {
            bail!("sin memoria")
        }
        Ok(Self(p))
    }
    /// Picture with its own memory.
    pub fn picture(format: AVPixelFormat, width: u32, height: u32) -> Result<Self> {
        let mut f = Self::new()?;
        (f.format, f.width, f.height) = (format.0, width as c_int, height as c_int);
        // SAFETY: format and size are set; FFmpeg validates them.
        check(unsafe { av_frame_get_buffer(f.0, 0) })?;
        Ok(f)
    }
    /// Stereo sound with its own memory.
    pub fn sound(format: AVSampleFormat, rate: u32, samples: usize) -> Result<Self> {
        let mut f = Self::new()?;
        (f.format, f.sample_rate, f.nb_samples) = (format.0, rate as c_int, samples as c_int);
        // SAFETY: the layout is written by FFmpeg, then memory for it is allocated.
        unsafe { av_channel_layout_default(&mut f.ch_layout, 2) };
        check(unsafe { av_frame_get_buffer(f.0, 0) })?;
        Ok(f)
    }
    pub fn time(&self) -> Option<i64> {
        known(self.best_effort_timestamp).or(known(self.pts))
    }
    /// Bytes of one row. Rows may be stored bottom to top, which is why whole planes are not offered.
    pub fn row(&self, plane: usize, y: usize, bytes: usize) -> &[u8] {
        let (d, s) = (self.data[plane], self.linesize[plane] as isize);
        if d.is_null() || bytes > s.unsigned_abs() {
            return &[];
        }
        // SAFETY: FFmpeg guarantees `|linesize|` readable bytes for each of the picture's rows; callers ask for rows inside it.
        unsafe { std::slice::from_raw_parts(d.offset(y as isize * s), bytes) }
    }
    /// Memory of the first `N` planes of a frame made by `picture`, with their strides.
    pub fn planes_mut<const N: usize>(&mut self) -> [(&mut [u8], usize); N] {
        let shift = pixel_info(AVPixelFormat(self.format)).map_or(0, |i| i.chroma_shift.1);
        let rows = |i: usize| {
            if i == 1 || i == 2 { (self.height as usize).div_ceil(1 << shift) } else { self.height as usize }
        };
        std::array::from_fn(|i| {
            let (d, s) = (self.data[i], self.linesize[i].max(0) as usize);
            if d.is_null() {
                return (&mut [][..], 1);
            }
            // SAFETY: `av_frame_get_buffer` gives positive strides and that many rows, and planes do not overlap.
            (unsafe { std::slice::from_raw_parts_mut(d, s * rows(i)) }, s)
        })
    }
    fn sound_planes(&self) -> (usize, usize, AVSampleFormat) {
        let f = AVSampleFormat(self.format);
        // SAFETY: pure functions of the format.
        let (planar, bytes) =
            unsafe { (av_sample_fmt_is_planar(f) != 0, av_get_bytes_per_sample(f).max(0) as usize) };
        let ch = self.ch_layout.nb_channels.max(0) as usize;
        if planar {
            (ch, self.nb_samples as usize * bytes, f)
        } else {
            (1, self.nb_samples as usize * bytes * ch, f)
        }
    }
    /// Bytes of a sound plane (all channels when interleaved).
    pub fn sound_plane(&self, i: usize) -> &[u8] {
        let (n, bytes, _) = self.sound_planes();
        // SAFETY: `extended_data` has one pointer per plane with at least `bytes` bytes.
        unsafe {
            if i >= n || self.extended_data.is_null() || (*self.extended_data.add(i)).is_null() {
                return &[];
            }
            std::slice::from_raw_parts(*self.extended_data.add(i), bytes)
        }
    }
    /// Same for a frame made by `sound`.
    pub fn sound_plane_mut(&mut self, i: usize) -> &mut [u8] {
        let (n, bytes, _) = self.sound_planes();
        if i >= n || i >= self.data.len() || self.data[i].is_null() {
            return &mut [];
        }
        // SAFETY: allocated with that size by `av_frame_get_buffer`.
        unsafe { std::slice::from_raw_parts_mut(self.data[i], bytes) }
    }
    /// Meaning of each channel. Files that do not say get the usual order.
    pub fn channels(&self) -> Vec<AVChannel> {
        // SAFETY: the layouts are valid structures; `guess` has no custom map, so nothing needs freeing.
        unsafe {
            let n = self.ch_layout.nb_channels.max(0);
            let mut guess: AVChannelLayout = std::mem::zeroed();
            av_channel_layout_default(&mut guess, n);
            (0..n as u32)
                .map(|i| match av_channel_layout_channel_from_index(&self.ch_layout, i) {
                    c if c.0 < 0 || c.0 >= 64 => av_channel_layout_channel_from_index(&guess, i),
                    c => c,
                })
                .collect()
        }
    }
}

impl Input {
    /// Opens a file and, unless the container already says it all, looks at its first packets.
    pub fn open(path: &Path, analyse: bool) -> Result<Self> {
        init();
        let u = url(path)?;
        let mut p = ptr::null_mut();
        // SAFETY: `p` is either filled with a context we own or left null with an error code.
        check(unsafe { avformat_open_input(&mut p, u.as_ptr(), ptr::null(), ptr::null_mut()) })?;
        let s = Self(p);
        // The index of MP4 and MOV is complete; analysing them only costs time.
        if analyse || !s.format_name().contains("mov") {
            // SAFETY: `s` is open.
            check(unsafe { avformat_find_stream_info(s.0, ptr::null_mut()) })?;
        }
        Ok(s)
    }
    pub fn format_name(&self) -> String {
        // SAFETY: `iformat` is set on an open input.
        if self.iformat.is_null() { String::new() } else { text(unsafe { (*self.iformat).name }) }
    }
    pub fn streams(&self) -> impl Iterator<Item = Stream<'_>> {
        // SAFETY: `streams` holds `nb_streams` valid pointers.
        (0..self.nb_streams as usize).map(|i| Stream(unsafe { &**self.streams.add(i) }))
    }
    pub fn stream(&self, i: usize) -> Option<Stream<'_>> {
        self.streams().nth(i)
    }
    /// Main picture track. Covers of music files are not video.
    pub fn video(&self) -> Option<usize> {
        self.streams()
            .filter(|s| {
                s.kind() == AVMediaType::VIDEO
                    && s.0.disposition & (DISPOSITION_ATTACHED_PIC | DISPOSITION_TIMED_THUMBNAILS) == 0
                    && s.codec_id() != AVCodecID::NONE
            })
            .max_by_key(|s| {
                (
                    s.0.disposition & DISPOSITION_DEFAULT,
                    s.size().0 as u64 * s.size().1 as u64,
                    std::cmp::Reverse(s.0.index),
                )
            })
            .map(|s| s.0.index as usize)
    }
    /// Main sound track.
    pub fn audio(&self) -> Option<usize> {
        self.streams()
            .filter(|s| s.kind() == AVMediaType::AUDIO && s.codec_id() != AVCodecID::NONE)
            .max_by_key(|s| (s.0.disposition & DISPOSITION_DEFAULT, std::cmp::Reverse(s.0.index)))
            .map(|s| s.0.index as usize)
    }
    /// Reads packets of this stream only; the others are skipped without touching the disk when possible.
    pub fn select(&mut self, keep: &[usize]) {
        for i in 0..self.nb_streams as usize {
            // SAFETY: valid stream pointers, unique access through `&mut self`.
            unsafe {
                (**self.streams.add(i)).discard =
                    if keep.contains(&i) { AVDiscard::DEFAULT } else { AVDiscard::ALL }
            };
        }
    }
    /// Next packet; false at the end of the file. Damaged pieces are jumped over by FFmpeg.
    pub fn read(&mut self, p: &mut Packet) -> Result<bool> {
        // SAFETY: both are valid; the packet is emptied first.
        let r = unsafe {
            av_packet_unref(p.0);
            av_read_frame(self.0, p.0)
        };
        match check(r) {
            Ok(_) => Ok(true),
            Err(e) if e.is_eof() => Ok(false),
            // Files cut short end with a read error: what was read is still good.
            Err(e) => {
                log::debug!("lectura interrumpida: {e}");
                Ok(false)
            }
        }
    }
    /// Jumps to the key frame at or before `ts` (units of the stream).
    pub fn seek(&mut self, stream: usize, ts: i64) -> Result<()> {
        // SAFETY: open input.
        check(unsafe { av_seek_frame(self.0, stream as c_int, ts, SEEK_BACKWARD) })?;
        Ok(())
    }
    /// Time stamp of the key frame at or before `ts`, when the container has an index.
    pub fn key_before(&self, stream: usize, ts: i64) -> Option<i64> {
        if stream >= self.nb_streams as usize {
            return None;
        }
        // SAFETY: valid stream; the entry is read at once.
        unsafe {
            let st = *self.streams.add(stream);
            let i = av_index_search_timestamp(st, ts, SEEK_BACKWARD);
            let e = avformat_index_get_entry(st, i);
            if i < 0 || e.is_null() { None } else { Some((*e).timestamp) }
        }
    }
}

/// Track of an open file.
#[derive(Clone, Copy)]
pub struct Stream<'a>(pub &'a AVStream);
impl Stream<'_> {
    fn par(&self) -> &AVCodecParameters {
        // SAFETY: always set by libavformat.
        unsafe { &*self.0.codecpar }
    }
    pub fn kind(&self) -> AVMediaType {
        self.par().codec_type
    }
    pub fn codec_id(&self) -> AVCodecID {
        self.par().codec_id
    }
    /// Short name, like `h264`.
    // SAFETY: returns a static string for any id.
    pub fn codec_name(&self) -> String {
        text(unsafe { avcodec_get_name(self.codec_id()) })
    }
    pub fn size(&self) -> (u32, u32) {
        (self.par().width.max(0) as u32, self.par().height.max(0) as u32)
    }
    pub fn pixel_format(&self) -> AVPixelFormat {
        AVPixelFormat(self.par().format)
    }
    pub fn sample_rate(&self) -> u32 {
        self.par().sample_rate.max(0) as u32
    }
    pub fn channels(&self) -> u32 {
        self.par().ch_layout.nb_channels.max(0) as u32
    }
    pub fn seek_preroll(&self) -> i64 {
        self.par().seek_preroll.max(0) as i64
    }
    pub fn start(&self) -> Option<i64> {
        known(self.0.start_time)
    }
    pub fn duration(&self) -> Option<i64> {
        known(self.0.duration).filter(|d| *d > 0)
    }
    /// Width of a pixel divided by its height.
    pub fn pixel_aspect(&self) -> f32 {
        let (a, b) = (self.0.sample_aspect_ratio, self.par().sample_aspect_ratio);
        aspect(if a.num > 0 { a } else { b })
    }
    /// Text entry of the track.
    pub fn tag(&self, key: &CStr) -> Option<String> {
        // SAFETY: a null dictionary is allowed; the entry is copied at once.
        unsafe {
            let e = av_dict_get(self.0.metadata, key.as_ptr(), ptr::null(), 0);
            if e.is_null() { None } else { Some(text((*e).value)) }
        }
    }
    /// Clockwise quarter turns written by phones instead of turning the pixels.
    pub fn quarter_turns(&self) -> u8 {
        // SAFETY: a display matrix has nine 32 bit numbers; the size is checked before reading it.
        let degrees = unsafe {
            #[cfg(ffmpeg_6_1)]
            let m = {
                let p = self.par();
                let d = av_packet_side_data_get(
                    p.coded_side_data,
                    p.nb_coded_side_data,
                    AVPacketSideDataType::DISPLAYMATRIX,
                );
                if d.is_null() || (*d).size < 36 { ptr::null() } else { (*d).data as *const i32 }
            };
            #[cfg(not(ffmpeg_6_1))]
            let m = {
                let mut size = 0;
                let d = av_stream_get_side_data(self.0, AVPacketSideDataType::DISPLAYMATRIX, &mut size);
                if size < 36 { ptr::null() } else { d as *const i32 }
            };
            if m.is_null() { 0.0 } else { av_display_rotation_get(m) }
        };
        if degrees.is_finite() { (-degrees / 90.0).round().rem_euclid(4.0) as u8 } else { 0 }
    }
}
pub fn aspect(r: AVRational) -> f32 {
    let v = r.num as f32 / r.den as f32;
    if v.is_finite() && (0.05..20.0).contains(&v) { v } else { 1.0 }
}

/// What came out of a codec.
pub enum Step {
    Ready,
    NeedsInput,
    End,
}

/// Hardware decoders of each system.
const HARDWARE: AVHWDeviceType =
    if cfg!(target_os = "macos") { AVHWDeviceType::VIDEOTOOLBOX } else { AVHWDeviceType::VAAPI };

/// Chooses the hardware format saved in `opaque` when offered, otherwise what FFmpeg would choose alone.
unsafe extern "C" fn pick_format(c: *mut AVCodecContext, list: *const AVPixelFormat) -> AVPixelFormat {
    // SAFETY: FFmpeg gives a list that ends in AV_PIX_FMT_NONE, and `opaque` holds a number, not an address.
    unsafe {
        let want = (*c).opaque as usize as c_int;
        let mut p = list;
        while (*p).0 != AVPixelFormat::NONE.0 {
            if (*p).0 == want {
                return *p;
            }
            p = p.add(1);
        }
        avcodec_default_get_format(c, list)
    }
}

impl Codec {
    fn alloc(codec: *const AVCodec) -> Result<Self> {
        // SAFETY: `codec` is a static descriptor; null is checked.
        let p = unsafe { avcodec_alloc_context3(codec) };
        if p.is_null() {
            bail!("sin memoria")
        }
        Ok(Self(p))
    }
    /// Decoder for a track. `hardware` is a wish: without a device this returns an error and the caller asks again without it.
    pub fn decoder(s: Stream, threads: usize, hardware: bool) -> Result<Self> {
        // SAFETY: descriptors are static; the context is owned by `c` before anything can fail.
        unsafe {
            let mut codec: *const AVCodec = ptr::null();
            // FFmpeg's own VP8/VP9 decoders ignore the transparency; the libvpx ones do not.
            if s.tag(c"alpha_mode").as_deref() == Some("1") {
                match s.codec_id() {
                    AVCodecID::VP8 => codec = avcodec_find_decoder_by_name(c"libvpx".as_ptr()),
                    AVCodecID::VP9 => codec = avcodec_find_decoder_by_name(c"libvpx-vp9".as_ptr()),
                    _ => {}
                }
            }
            if codec.is_null() {
                codec = avcodec_find_decoder(s.codec_id());
            }
            if codec.is_null() {
                bail!("FFmpeg no sabe leer el códec «{}»", s.codec_name())
            }
            let mut c = Self::alloc(codec)?;
            check(avcodec_parameters_to_context(c.0, s.0.codecpar))?;
            c.pkt_timebase = s.0.time_base;
            c.thread_count = threads as c_int;
            if hardware {
                let format = (0..)
                    .map_while(|i| avcodec_get_hw_config(codec, i).as_ref())
                    .find(|h| h.device_type == HARDWARE && h.methods as c_int & HW_CONFIG_DEVICE_CTX != 0)
                    .map(|h| h.pix_fmt)
                    .context("este códec no se puede decodificar por hardware")?;
                let mut dev = ptr::null_mut();
                check(av_hwdevice_ctx_create(&mut dev, HARDWARE, ptr::null(), ptr::null_mut(), 0))?;
                c.hw_device_ctx = dev;
                c.opaque = format.0 as usize as *mut c_void;
                c.get_format = Some(pick_format);
            }
            check(avcodec_open2(c.0, codec, ptr::null_mut()))?;
            Ok(c)
        }
    }
    /// Picture memory lives in the graphics card.
    pub fn is_hardware(&self, f: &Frame) -> bool {
        !f.hw_frames_ctx.is_null()
    }
    /// Copy of a hardware picture in normal memory.
    pub fn download(f: &Frame) -> Result<Frame> {
        let out = Frame::new()?;
        // SAFETY: both frames are valid; FFmpeg allocates the destination.
        unsafe {
            check(av_hwframe_transfer_data(out.0, f.0, 0))?;
            check(av_frame_copy_props(out.0, f.0))?;
        }
        Ok(out)
    }
    /// From the next packet on, pictures that no other one needs are not decoded.
    pub fn only_needed(&mut self, on: bool) {
        self.skip_frame = if on { AVDiscard::NONREF } else { AVDiscard::DEFAULT };
    }
    /// Gives a packet, or `None` to announce the end. False when output has to be taken first.
    pub fn send_packet(&mut self, p: Option<&Packet>) -> Result<bool, AvError> {
        // SAFETY: null means "no more"; FFmpeg keeps its own reference.
        match check(unsafe { avcodec_send_packet(self.0, p.map_or(ptr::null(), |p| p.0)) }) {
            Ok(_) => Ok(true),
            Err(e) if e.is_again() => Ok(false),
            // Saying twice that it is over is harmless.
            Err(e) if e.is_eof() => Ok(true),
            Err(e) => Err(e),
        }
    }
    pub fn receive_frame(&mut self, f: &mut Frame) -> Result<Step, AvError> {
        // SAFETY: valid context and frame.
        Self::step(unsafe { avcodec_receive_frame(self.0, f.0) })
    }
    pub fn send_frame(&mut self, f: Option<&Frame>) -> Result<(), AvError> {
        // SAFETY: null means "no more"; FFmpeg takes its own reference.
        check(unsafe { avcodec_send_frame(self.0, f.map_or(ptr::null(), |f| f.0)) }).map(|_| ())
    }
    pub fn receive_packet(&mut self, p: &mut Packet) -> Result<Step, AvError> {
        // SAFETY: valid context and packet.
        Self::step(unsafe { avcodec_receive_packet(self.0, p.0) })
    }
    fn step(code: c_int) -> Result<Step, AvError> {
        match check(code) {
            Ok(_) => Ok(Step::Ready),
            Err(e) if e.is_again() => Ok(Step::NeedsInput),
            Err(e) if e.is_eof() => Ok(Step::End),
            Err(e) => Err(e),
        }
    }
    /// Forget everything, after a jump.
    // SAFETY: valid open context.
    pub fn flush(&mut self) {
        unsafe { avcodec_flush_buffers(self.0) }
    }

    /// Encoder not opened yet, to be configured by the caller.
    pub fn encoder(name: &CStr) -> Result<Self> {
        init();
        // SAFETY: static descriptor or null.
        let codec = unsafe { avcodec_find_encoder_by_name(name.as_ptr()) };
        if codec.is_null() {
            bail!("este FFmpeg no incluye el codificador «{}»", name.to_string_lossy())
        }
        Self::alloc(codec)
    }
    /// Private option of the encoder, like `crf`.
    pub fn option(&mut self, key: &CStr, value: &str) -> Result<()> {
        let v = CString::new(value)?;
        // SAFETY: `priv_data` belongs to the context and describes its own options.
        check(unsafe { av_opt_set(self.priv_data, key.as_ptr(), v.as_ptr(), 0) })
            .with_context(|| format!("opción {} = {value}", key.to_string_lossy()))?;
        Ok(())
    }
    pub fn stereo(&mut self) {
        // SAFETY: writes a plain layout in place.
        unsafe { av_channel_layout_default(&mut self.ch_layout, 2) }
    }
    /// Makes the encoder read its pictures from the graphics card (VAAPI) and gives where to copy them.
    pub fn upload_pool(
        &mut self,
        device: AVHWDeviceType,
        hw: AVPixelFormat,
        sw: AVPixelFormat,
    ) -> Result<()> {
        // SAFETY: every reference is either moved into the context or released here.
        unsafe {
            let mut dev = ptr::null_mut();
            check(av_hwdevice_ctx_create(&mut dev, device, ptr::null(), ptr::null_mut(), 0))?;
            let pool = av_hwframe_ctx_alloc(dev);
            av_buffer_unref(&mut dev);
            if pool.is_null() {
                bail!("sin memoria")
            }
            let f = (*pool).data as *mut AVHWFramesContext;
            ((*f).format, (*f).sw_format, (*f).width, (*f).height, (*f).initial_pool_size) =
                (hw, sw, self.width, self.height, 20);
            self.hw_frames_ctx = pool;
            self.pix_fmt = hw;
            check(av_hwframe_ctx_init(pool))?;
        }
        Ok(())
    }
    /// Copies a picture to the card.
    pub fn upload(&self, f: &Frame) -> Result<Frame> {
        let out = Frame::new()?;
        // SAFETY: `upload_pool` has set the pool.
        unsafe {
            check(av_hwframe_get_buffer(self.hw_frames_ctx, out.0, 0))?;
            check(av_hwframe_transfer_data(out.0, f.0, 0))?;
            check(av_frame_copy_props(out.0, f.0))?;
        }
        Ok(out)
    }
    /// Opens a configured encoder.
    pub fn open(&mut self) -> Result<(), AvError> {
        // SAFETY: the context was made for `self.codec`.
        check(unsafe { avcodec_open2(self.0, self.codec, ptr::null_mut()) }).map(|_| ())
    }
    /// Fixed amount of samples per packet, or zero.
    pub fn block(&self) -> usize {
        self.frame_size.max(0) as usize
    }
}

/// File being written.
pub struct Muxer {
    ctx: *mut AVFormatContext,
    header: bool,
}
// SAFETY: as in `owner!`.
unsafe impl Send for Muxer {}
impl Muxer {
    /// `format` forces a container; without it the extension decides.
    pub fn create(path: &Path, format: Option<&CStr>) -> Result<Self> {
        init();
        let u = url(path)?;
        let mut p = ptr::null_mut();
        // SAFETY: `p` is filled or an error is returned; then it has an owner.
        unsafe {
            check(avformat_alloc_output_context2(
                &mut p,
                ptr::null(),
                format.map_or(ptr::null(), |f| f.as_ptr()),
                u.as_ptr(),
            ))
            .context("la extensión del archivo no corresponde a ningún formato de video o audio")?;
            let s = Self { ctx: p, header: false };
            check(avio_open(&mut (*p).pb, u.as_ptr(), 2)).context("no se pudo crear el archivo")?;
            Ok(s)
        }
    }
    /// Whether the container admits the codec.
    pub fn accepts(&self, c: &Codec) -> bool {
        // SAFETY: valid pointers. A negative answer means "unknown", and then writing the header decides.
        unsafe { avformat_query_codec((*self.ctx).oformat, c.codec_id, -1) != 0 }
    }
    /// To be called before opening the encoder.
    pub fn prepare(&self, c: &mut Codec) {
        // SAFETY: `oformat` is set on every output.
        if unsafe { (*(*self.ctx).oformat).flags } & FORMAT_GLOBAL_HEADER != 0 {
            c.flags |= CODEC_FLAG_GLOBAL_HEADER;
        }
    }
    /// Adds a track for an open encoder.
    pub fn add(&mut self, c: &Codec) -> Result<usize> {
        // SAFETY: valid contexts; the new stream belongs to the output.
        unsafe {
            let st = avformat_new_stream(self.ctx, ptr::null());
            if st.is_null() {
                bail!("sin memoria")
            }
            check(avcodec_parameters_from_context((*st).codecpar, c.0))?;
            (*st).time_base = c.time_base;
            (*st).avg_frame_rate = c.framerate;
            (*st).sample_aspect_ratio = c.sample_aspect_ratio;
            Ok((*st).index as usize)
        }
    }
    /// Writes the beginning. Options unknown to the container are ignored.
    pub fn begin(&mut self, options: &[(&CStr, &CStr)]) -> Result<()> {
        // SAFETY: the dictionary is ours and freed here.
        unsafe {
            let mut d = ptr::null_mut();
            for (k, v) in options {
                av_dict_set(&mut d, k.as_ptr(), v.as_ptr(), 0);
            }
            let r = avformat_write_header(self.ctx, &mut d);
            av_dict_free(&mut d);
            check(r).context("el formato de archivo no admite estos ajustes")?;
        }
        self.header = true;
        Ok(())
    }
    /// Writes a packet whose times are in `tb`.
    pub fn write(&mut self, stream: usize, p: &mut Packet, tb: AVRational) -> Result<()> {
        p.stream_index = stream as c_int;
        // SAFETY: `stream` came from `add`; the packet reference passes to FFmpeg.
        unsafe {
            let st = *(*self.ctx).streams.add(stream);
            av_packet_rescale_ts(p.0, tb, (*st).time_base);
            check(av_interleaved_write_frame(self.ctx, p.0))
                .context("no se pudo escribir (¿disco lleno?)")?;
        }
        Ok(())
    }
    /// Writes the end and closes, telling about any late write error.
    pub fn finish(mut self) -> Result<()> {
        // SAFETY: called once, after the header.
        unsafe {
            if self.header {
                check(av_write_trailer(self.ctx))
                    .context("no se pudo terminar el archivo (¿disco lleno?)")?;
            }
            self.header = false;
            check(avio_closep(&mut (*self.ctx).pb))
                .context("no se pudo terminar el archivo (¿disco lleno?)")?;
        }
        Ok(())
    }
}
impl Drop for Muxer {
    fn drop(&mut self) {
        // SAFETY: frees what is left; `avio_closep` admits null.
        unsafe {
            avio_closep(&mut (*self.ctx).pb);
            avformat_free_context(self.ctx);
        }
    }
}

/// How a pixel format is laid out.
#[derive(Clone, Copy, Debug)]
pub struct PixelInfo {
    pub flags: u64,
    pub components: usize,
    pub depth: u32,
    /// Chroma size is the picture size divided by `1 << n`, rounded up.
    pub chroma_shift: (u32, u32),
    pub layout: [Component; 3],
}
/// Where the samples of a component are inside its plane, in bytes, and how many bits they are shifted up.
#[derive(Clone, Copy, Debug)]
pub struct Component {
    pub plane: usize,
    pub step: usize,
    pub offset: usize,
    pub shift: u32,
}
pub fn pixel_info(f: AVPixelFormat) -> Option<PixelInfo> {
    // SAFETY: static descriptor or null.
    let d = unsafe { av_pix_fmt_desc_get(f).as_ref() }?;
    let l = |i: usize| Component {
        plane: d.comp[i].plane as usize,
        step: d.comp[i].step as usize,
        offset: d.comp[i].offset as usize,
        shift: d.comp[i].shift as u32,
    };
    Some(PixelInfo {
        flags: d.flags as u64,
        components: d.nb_components as usize,
        depth: d.comp[0].depth as u32,
        chroma_shift: (d.log2_chroma_w as u32, d.log2_chroma_h as u32),
        layout: [l(0), l(1), l(2)],
    })
}

/// One side of a conversion.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layout {
    pub format: AVPixelFormat,
    pub width: u32,
    pub height: u32,
    /// Code of the YUV matrix in the standard (1 = BT.709, 5 = BT.601, 9 = BT.2020).
    pub matrix: i32,
    pub full_range: bool,
}

/// Format and size conversion, remembered between calls with the same sizes.
pub struct Scaler {
    ctx: *mut SwsContext,
    key: Option<(Layout, Layout)>,
}
// SAFETY: as in `owner!`.
unsafe impl Send for Scaler {}
impl Default for Scaler {
    fn default() -> Self {
        Self { ctx: ptr::null_mut(), key: None }
    }
}
impl Scaler {
    fn prepare(&mut self, from: Layout, to: Layout) -> Result<()> {
        if self.key == Some((from, to)) {
            return Ok(());
        }
        self.key = None;
        let shrink = to.width < from.width || to.height < from.height;
        let flags = if shrink { SWS_AREA } else { SWS_BILINEAR }
            | SWS_FULL_CHR_H_INT
            | SWS_ACCURATE_RND
            | SWS_BITEXACT;
        // SAFETY: the old context is freed before its replacement; the tables are static.
        unsafe {
            sws_freeContext(self.ctx);
            self.ctx = sws_getContext(
                from.width as c_int,
                from.height as c_int,
                from.format,
                to.width as c_int,
                to.height as c_int,
                to.format,
                flags,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            );
            if self.ctx.is_null() {
                bail!("formato de imagen no admitido")
            }
            // Refused (and not needed) when neither side is YUV.
            sws_setColorspaceDetails(
                self.ctx,
                sws_getCoefficients(from.matrix),
                from.full_range as c_int,
                sws_getCoefficients(to.matrix),
                to.full_range as c_int,
                0,
                1 << 16,
                1 << 16,
            );
        }
        self.key = Some((from, to));
        Ok(())
    }
    /// Converts a decoded frame into another that already has memory.
    pub fn frame(&mut self, src: &Frame, from: Layout, dst: &mut Frame, to: Layout) -> Result<()> {
        self.prepare(from, to)?;
        // SAFETY: both frames have the sizes and formats of the context.
        check(unsafe {
            sws_scale(
                self.ctx,
                src.data.as_ptr() as *const *const u8,
                src.linesize.as_ptr(),
                0,
                from.height as c_int,
                dst.data.as_ptr(),
                dst.linesize.as_ptr(),
            )
        })?;
        Ok(())
    }
    /// Converts planes in our own memory into one packed picture, with rows of `stride` bytes.
    pub fn planes(
        &mut self,
        src: &[(&[u8], usize)],
        from: Layout,
        dst: &mut [u8],
        stride: usize,
        to: Layout,
    ) -> Result<()> {
        let i = pixel_info(from.format).context("formato de imagen no admitido")?;
        let (mut data, mut lines) = ([ptr::null::<u8>(); 4], [0; 4]);
        for (n, (d, s)) in src.iter().take(4).enumerate() {
            let rows = if n == 0 || src.len() < 3 {
                from.height
            } else {
                from.height.div_ceil(1 << i.chroma_shift.1)
            } as usize;
            if d.len() < s * rows {
                bail!("imagen incompleta")
            }
            (data[n], lines[n]) = (d.as_ptr(), *s as c_int);
        }
        if dst.len() < stride * to.height as usize || stride < to.width as usize * 4 {
            bail!("imagen incompleta")
        }
        self.prepare(from, to)?;
        let (out, out_lines) = (
            [dst.as_mut_ptr(), ptr::null_mut(), ptr::null_mut(), ptr::null_mut()],
            [stride as c_int, 0, 0, 0],
        );
        // SAFETY: the sizes of every plane were checked above.
        check(unsafe {
            sws_scale(
                self.ctx,
                data.as_ptr(),
                lines.as_ptr(),
                0,
                from.height as c_int,
                out.as_ptr(),
                out_lines.as_ptr(),
            )
        })?;
        Ok(())
    }
}
impl Drop for Scaler {
    // SAFETY: freed once; null is allowed.
    fn drop(&mut self) {
        unsafe { sws_freeContext(self.ctx) }
    }
}

/// Whether this FFmpeg has an encoder.
pub fn has_encoder(name: &CStr) -> bool {
    // SAFETY: static descriptor or null.
    unsafe { !avcodec_find_encoder_by_name(name.as_ptr()).is_null() }
}
