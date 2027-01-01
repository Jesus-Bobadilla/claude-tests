//! Work without a window: export a project or take one frame from a terminal or a script.
use anyhow::{Context, Result, bail};
use std::{io::Write, path::PathBuf, sync::Arc};
use ve_core::{Time, io};
use ve_export::{ExportSettings, Format, Quality, export, export_frame, size_for};

/// Runs `exportar`, `cuadro` or `medir`. `None` if the arguments are for the window.
pub fn run(args: &[String]) -> Option<Result<()>> {
    match args.first()?.as_str() {
        "exportar" => Some(export_command(&args[1..])),
        "cuadro" => Some(frame_command(&args[1..])),
        "medir" => Some(measure_command(&args[1..])),
        _ => None,
    }
}

/// Values of the options, and the rest in order.
fn split(args: &[String], known: &[&str]) -> Result<(Vec<(String, String)>, Vec<PathBuf>)> {
    let (mut options, mut rest) = (vec![], vec![]);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let Some(name) = a.strip_prefix("--") else {
            rest.push(PathBuf::from(a));
            continue;
        };
        if !known.contains(&name) {
            bail!("opción desconocida: {a}");
        }
        options
            .push((name.to_string(), it.next().with_context(|| format!("falta el valor de {a}"))?.clone()));
    }
    Ok((options, rest))
}
fn seconds(s: &str) -> Result<Time> {
    s.replace(',', ".")
        .parse()
        .map(Time::from_secs)
        .with_context(|| format!("«{s}» no es un número de segundos"))
}

fn open(path: &std::path::Path) -> Result<Arc<ve_core::Project>> {
    let mut p = io::load(path)?;
    crate::workspaces::scene3d::restore_pictures_of(&mut p, path, &crate::settings::config_dir());
    let missing = io::missing_media(&p);
    if !missing.is_empty() {
        bail!(
            "faltan archivos: {}",
            missing
                .iter()
                .filter_map(|id| p.media(*id))
                .map(|m| m.path.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    Ok(Arc::new(p))
}

/// Format for the extension of a file.
fn format_of(path: &std::path::Path, h265: bool) -> Result<Format> {
    Ok(match path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase().as_str() {
        "mp4" => {
            if h265 {
                Format::H265
            } else {
                Format::H264
            }
        }
        "mov" => Format::ProRes4444,
        "gif" => Format::Gif,
        "png" => Format::PngSequence,
        "wav" => Format::Wav,
        "mp3" => Format::Mp3,
        e => bail!("no sé escribir archivos «.{e}»: usa mp4, mov, gif, png, wav o mp3"),
    })
}

fn export_command(args: &[String]) -> Result<()> {
    let (options, files) = split(args, &["altura", "calidad", "codec", "volumen", "desde", "hasta"])?;
    let [project, out] = files.as_slice() else { bail!("uso: montaje exportar proyecto.montaje salida.mp4") };
    let p = open(project)?;
    let mut s = ExportSettings::new(&p, p.seq().id, out);
    let (mut from, mut to, mut h265) = (Time::ZERO, p.seq().duration(), false);
    for (k, v) in &options {
        match k.as_str() {
            "altura" => {
                s.size =
                    size_for(&p.seq().settings, Some(v.parse().context("la altura es un número de píxeles")?))
            }
            "calidad" => {
                s.quality = match v.as_str() {
                    "ligera" => Quality::Light,
                    "normal" => Quality::Normal,
                    "alta" => Quality::High,
                    "maxima" | "máxima" => Quality::Master,
                    _ => bail!("calidad: ligera, normal, alta o maxima"),
                }
            }
            "codec" => {
                h265 = match v.as_str() {
                    "h264" => false,
                    "h265" => true,
                    _ => bail!("codec: h264 o h265"),
                }
            }
            "volumen" => {
                s.loudness = Some(
                    v.replace(',', ".")
                        .parse()
                        .context("el volumen es un número de LUFS, por ejemplo -14")?,
                )
            }
            "desde" => from = seconds(v)?,
            _ => to = seconds(v)?,
        }
    }
    s.format = format_of(out, h265)?;
    s.transparent = s.format == Format::ProRes4444;
    if from >= to {
        bail!("el principio va después del final");
    }
    s.range = Some((from, to));
    let gpu = ve_gpu::Gpu::headless()?;
    let mut last = -1;
    let r = export(&gpu, &p, &s, &mut |x| {
        let n = (x.fraction * 100.0) as i32;
        if n != last {
            last = n;
            eprint!("\r{n:3} %");
            let _ = std::io::stderr().flush();
        }
        true
    })?;
    eprintln!("\r100 %");
    println!("{} ({:.1} MB, {:.0} s)", r.path.display(), r.bytes as f64 / 1e6, r.elapsed.as_secs_f32());
    Ok(())
}

fn frame_command(args: &[String]) -> Result<()> {
    let (_, files) = split(args, &[])?;
    let [project, t, out] = files.as_slice() else {
        bail!("uso: montaje cuadro proyecto.montaje 12.5 imagen.png")
    };
    let p = open(project)?;
    let s = &p.seq().settings;
    export_frame(
        &ve_gpu::Gpu::headless()?,
        &p,
        p.seq().id,
        seconds(&t.to_string_lossy())?,
        (s.width, s.height),
        false,
        out,
    )?;
    println!("{}", out.display());
    Ok(())
}

fn measure_command(args: &[String]) -> Result<()> {
    let (options, files) = split(args, &["segundos"])?;
    let [project] = files.as_slice() else { bail!("uso: montaje medir proyecto.montaje [--segundos 10]") };
    let secs = options.last().map_or(Ok(10.0), |(_, v)| seconds(v).map(Time::secs))?;
    crate::measure::run(ve_gpu::Gpu::headless()?, open(project)?, secs)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn args(s: &str) -> Vec<String> {
        s.split(' ').map(str::to_owned).collect()
    }
    #[test]
    fn options_and_files_are_told_apart() {
        let (o, f) = split(&args("a.montaje --altura 720 b.mp4"), &["altura"]).unwrap();
        assert_eq!((o, f.len()), (vec![("altura".into(), "720".into())], 2));
        assert!(split(&args("--otra 1"), &["altura"]).is_err());
        assert!(split(&args("--altura"), &["altura"]).is_err());
        assert!(run(&args("proyecto.montaje")).is_none());
    }
    #[test]
    fn mistakes_are_explained() {
        assert!(format!("{:#}", run(&args("exportar x.montaje")).unwrap().unwrap_err()).contains("uso"));
        assert!(format_of("a.avi".as_ref(), false).is_err());
        assert_eq!(format_of("A.MP4".as_ref(), true).unwrap(), Format::H265);
        assert!(seconds("1,5").unwrap() == Time::from_secs(1.5) && seconds("x").is_err());
    }
}
