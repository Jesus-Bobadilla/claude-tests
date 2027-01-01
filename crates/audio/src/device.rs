//! The sound card, through cpal.
use crate::player::{Feeder, Shared};
use anyhow::{Context, Result, bail};
use cpal::{
    BufferSize, ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig, SupportedBufferSize,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

/// A running output stream.
pub(crate) trait Output {
    fn play(&self);
    fn pause(&self);
}
impl Output for cpal::Stream {
    fn play(&self) {
        if let Err(e) = StreamTrait::play(self) {
            log::warn!("cannot resume the sound device: {e}");
        }
    }
    /// Not every system can pause; then it simply keeps playing silence.
    fn pause(&self) {
        if let Err(e) = StreamTrait::pause(self) {
            log::debug!("cannot pause the sound device: {e}");
        }
    }
}

pub(crate) struct Opened {
    pub stream: Box<dyn Output>,
    pub rate: u32,
    /// For the interface, in Spanish.
    pub info: String,
}

/// Open the default device with its own rate and channels. `feeder` makes what will run in the callback.
pub(crate) fn open(
    base: Instant,
    shared: &Arc<Shared>,
    feeder: &mut dyn FnMut(u32) -> Feeder,
) -> Result<Opened> {
    let device = cpal::default_host().default_output_device().context("no hay dispositivo de salida")?;
    let supported = device.default_output_config().context("el dispositivo no dice qué formatos acepta")?;
    let mut config = supported.config();
    if config.channels == 0 || config.sample_rate < 8_000 {
        bail!("formato de salida no válido");
    }
    // About 10 ms: seeks and pauses answer sooner than with the large buffers some systems use by default.
    let wanted = config.sample_rate / 100;
    let sizes = match supported.buffer_size() {
        SupportedBufferSize::Range { min, max } if *min <= *max => {
            vec![BufferSize::Fixed(wanted.clamp(*min, *max)), BufferSize::Default]
        }
        _ => vec![BufferSize::Default],
    };
    let mut last = None;
    for size in sizes {
        config.buffer_size = size;
        match build(&device, config, supported.sample_format(), base, shared, feeder(config.sample_rate))
            .and_then(|s| {
                StreamTrait::play(&s)?;
                Ok(s)
            }) {
            Ok(s) => {
                let info = format!(
                    "{device}: {} Hz, {}",
                    config.sample_rate,
                    match config.channels {
                        1 => "mono".into(),
                        2 => "estéreo".into(),
                        n => format!("{n} canales"),
                    }
                );
                return Ok(Opened { stream: Box::new(s), rate: config.sample_rate, info });
            }
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("no se pudo abrir el dispositivo")))
}

fn build(
    d: &cpal::Device,
    c: StreamConfig,
    format: SampleFormat,
    base: Instant,
    sh: &Arc<Shared>,
    f: Feeder,
) -> Result<cpal::Stream> {
    match format {
        SampleFormat::F32 => stream::<f32>(d, c, base, sh, f),
        SampleFormat::F64 => stream::<f64>(d, c, base, sh, f),
        SampleFormat::I8 => stream::<i8>(d, c, base, sh, f),
        SampleFormat::I16 => stream::<i16>(d, c, base, sh, f),
        SampleFormat::I24 => stream::<cpal::I24>(d, c, base, sh, f),
        SampleFormat::I32 => stream::<i32>(d, c, base, sh, f),
        SampleFormat::U8 => stream::<u8>(d, c, base, sh, f),
        SampleFormat::U16 => stream::<u16>(d, c, base, sh, f),
        SampleFormat::U32 => stream::<u32>(d, c, base, sh, f),
        other => bail!("formato de muestra {other} no admitido"),
    }
}
fn stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    base: Instant,
    shared: &Arc<Shared>,
    mut feeder: Feeder,
) -> Result<cpal::Stream> {
    let channels = config.channels as usize;
    let sh = shared.clone();
    let stream = device.build_output_stream(
        config,
        move |out: &mut [T], info: &cpal::OutputCallbackInfo| {
            let now = base.elapsed().as_nanos() as u64;
            let t = info.timestamp();
            let wait = t.playback.saturating_duration_since(t.callback).min(Duration::from_secs(1));
            write(&mut feeder, now, now as f64 + wait.as_nanos() as f64, out, channels);
        },
        move |e| match e.kind() {
            ErrorKind::DeviceChanged | ErrorKind::Xrun | ErrorKind::RealtimeDenied => {
                log::warn!("sound device: {e}")
            }
            _ => {
                log::error!("sound device lost: {e}");
                sh.lost.store(true, Ordering::SeqCst);
            }
        },
        Some(Duration::from_secs(2)),
    )?;
    Ok(stream)
}
/// Mono devices get the average; those with more than two channels use the first two.
pub(crate) fn write<T: SizedSample + FromSample<f32>>(
    feeder: &mut Feeder,
    now: u64,
    at: f64,
    out: &mut [T],
    channels: usize,
) {
    let quiet = T::from_sample(0.0);
    out.fill(quiet);
    feeder.fill(now, at, out.len() / channels, |i, f| {
        let to = &mut out[i * channels..(i + 1) * channels];
        // Whole numbers would wrap around or saturate harshly; the limit is the same for every format.
        let f = f.map(|v| v.clamp(-1.0, 1.0));
        match to {
            [m] => *m = T::from_sample((f[0] + f[1]) * 0.5),
            [l, r, ..] => {
                *l = T::from_sample(f[0]);
                *r = T::from_sample(f[1]);
            }
            [] => {}
        }
    });
}
