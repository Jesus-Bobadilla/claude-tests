//! Loudness of a finished mix, following EBU R128.
use crate::Mixer;
use anyhow::{Context, Result, bail};
use ebur128::{EbuR128, Mode};
use ve_core::{AudioSource, Project, SequenceId, Time};

/// Result of [`analyze`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loudness {
    /// Whole programme, in LUFS. Minus infinity for silence.
    pub integrated_lufs: f64,
    /// Highest peak between samples, in dBTP. Minus infinity for silence.
    pub true_peak_db: f64,
    /// Loudness range, in LU.
    pub range_lu: f64,
}

/// Mix part of a sequence and measure it. `progress` receives 0..=1 and stops the work by returning false.
pub fn analyze(
    project: &Project,
    seq: SequenceId,
    range: (Time, Time),
    src: &mut dyn AudioSource,
    progress: &mut dyn FnMut(f32) -> bool,
) -> Result<Loudness> {
    let s = project.sequence(seq).context("La secuencia no existe")?;
    let rate = s.settings.sample_rate.clamp(8_000, 192_000);
    let (from, to) = (range.0.to_samples(rate), range.1.to_samples(rate));
    let mut meter = EbuR128::new(2, rate, Mode::I | Mode::LRA | Mode::TRUE_PEAK)
        .context("No se pudo preparar el medidor de sonoridad")?;
    let mut mixer = Mixer::new(rate);
    let mut buf = vec![0.0f32; 2 * 4096];
    let mut pos = from;
    while pos < to {
        let n = (to - pos).min(4096);
        let b = &mut buf[..2 * n as usize];
        mixer.mix(project, seq, pos, b, src);
        meter.add_frames_f32(b).context("No se pudo medir el sonido")?;
        pos += n;
        if !progress((pos - from) as f32 / (to - from) as f32) {
            bail!("Análisis cancelado");
        }
    }
    let peak = meter.true_peak(0)?.max(meter.true_peak(1)?);
    Ok(Loudness {
        integrated_lufs: meter.loudness_global()?,
        true_peak_db: 20.0 * peak.log10(),
        range_lu: meter.loudness_range()?,
    })
}

/// dB to add so that the integrated loudness becomes `target` LUFS. Zero for silence. Positive gains can push peaks over the
/// limit: compare with `true_peak_db`, or keep a limiter in the master.
pub fn gain_to_target(loudness: &Loudness, target: f64) -> f32 {
    if loudness.integrated_lufs.is_finite() && target.is_finite() {
        (target - loudness.integrated_lufs) as f32
    } else {
        0.0
    }
}
