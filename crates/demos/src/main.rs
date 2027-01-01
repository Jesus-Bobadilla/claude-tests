//! Builds the demo projects with the editor's own operations, and exports them with its own exporter.
//!
//! `montaje-demos <demos folder> [viaje|tres_d|tutorial|velocidad]... [--frames 1.5,20] [--draft] [--projects]`
mod catalogo;
#[cfg(test)]
mod cobertura;
mod kit;
mod pintura;
mod tres_d;
mod tutorial;
mod velocidad;
mod viaje;

use anyhow::{Context, Result};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};
use ve_core::*;
use ve_export::{ExportSettings, Phase, Quality, export, export_frame};
use ve_gpu::Gpu;

fn main() -> Result<()> {
    env_logger::init();
    let mut which = vec![];
    let (mut root, mut frames, mut draft, mut only_projects) = (None, vec![], false, false);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--frames" => {
                frames = args
                    .next()
                    .context("faltan los segundos")?
                    .split(',')
                    .map(str::parse::<f64>)
                    .collect::<Result<_, _>>()?
            }
            "--draft" => draft = true,
            "--projects" => only_projects = true,
            _ if root.is_none() => root = Some(PathBuf::from(a)),
            _ => which.push(a),
        }
    }
    let root =
        std::fs::canonicalize(root.context("uso: montaje-demos <carpeta demos> [viaje|tres_d|tutorial]")?)?;
    let media = root.join("media");
    let projects = root.join("proyectos");
    std::fs::create_dir_all(&projects)?;
    std::fs::create_dir_all(root.join("salida"))?;
    let gpu = Gpu::headless()?;
    let want = |n: &str| which.is_empty() || which.iter().any(|w| w == n);
    let mut todo: Vec<(&str, Editor)> = vec![];
    if want("viaje") {
        todo.push(("viaje", viaje::build(&media)?));
    }
    if want("tres_d") {
        let green = media.join("video/zorro_verde.mp4");
        if !green.exists() {
            render(&gpu, &tres_d::green_screen(&media)?.snapshot(), &green, Quality::Master, 1.0)?;
        }
        let painted = pintura::paint(&io::assets_dir(&projects.join("tres_d.montaje")))?;
        todo.push(("tres_d", tres_d::build(&media, &painted)?));
    }
    if want("tutorial") {
        todo.push(("tutorial", tutorial::build(&media)?));
    }
    // Only to measure: it is never one of the videos.
    if which.iter().any(|w| w == "velocidad") {
        todo.push(("velocidad", velocidad::build(&media)?));
    }
    for (name, ed) in todo {
        let p = ed.project();
        for s in &p.sequences {
            s.validate().map_err(|e| anyhow::anyhow!("{name}: {e}"))?;
        }
        let file = projects.join(format!("{name}.montaje"));
        io::save(p, &file)?;
        println!(
            "{} ({:.1} s, {} clips)",
            file.display(),
            p.seq().duration().secs(),
            p.seq().tracks().map(|t| t.clips.len()).sum::<usize>()
        );
        // What is exported is the saved file, read back.
        let p = Arc::new(io::load(&file)?);
        if !frames.is_empty() {
            for t in &frames {
                export_frame(
                    &gpu,
                    &p,
                    p.active,
                    Time::from_secs(*t),
                    (960, 540),
                    false,
                    &root.join(format!("salida/{name}_{t:06.2}.png")),
                )?;
            }
        } else if !only_projects {
            let out = root.join(format!("salida/{name}{}.mp4", if draft { "_borrador" } else { "" }));
            render(
                &gpu,
                &p,
                &out,
                if draft { Quality::Light } else { Quality::High },
                if draft { 1.0 / 3.0 } else { 1.0 },
            )?;
        }
    }
    Ok(())
}

fn render(gpu: &Gpu, p: &Arc<Project>, out: &Path, quality: Quality, scale: f32) -> Result<()> {
    let mut s = ExportSettings::new(p, p.active, out);
    s.quality = quality;
    s.size = ((s.size.0 as f32 * scale) as u32 & !1, (s.size.1 as f32 * scale) as u32 & !1);
    if quality != Quality::Master {
        s.loudness = Some(-14.0);
    }
    let mut last = -1;
    let r = export(gpu, p, &s, &mut |p| {
        let n = (p.fraction * 20.0) as i32;
        if n != last && p.phase == Phase::Writing {
            last = n;
            print!(
                "\r{} {:3.0} %  faltan {:.0} s   ",
                out.display(),
                p.fraction * 100.0,
                p.remaining.map_or(0.0, |d| d.as_secs_f32())
            );
            let _ = std::io::stdout().flush();
        }
        true
    })?;
    println!(
        "\r{}: {} cuadros, {:.1} MB, {:.0} s, ajuste de volumen {:?} dB",
        r.path.display(),
        r.frames,
        r.bytes as f64 / 1e6,
        r.elapsed.as_secs_f32(),
        r.gain_db
    );
    Ok(())
}
