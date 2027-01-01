//! `montaje medir`: how fast this computer plays, jumps and exports a project. The same paths as the window.
use anyhow::{Context, Result};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use ve_core::{MediaKind, Project, Time};
use ve_engine::Engine;
use ve_export::{ExportSettings, Format, export};
use ve_gpu::Gpu;
use ve_media::{ReaderOptions, VideoCodec, VideoReader, available_encoders, make_proxy};

/// Goals of docs/PLAN.md.
const JUMP_GOAL: f64 = 150.0;

/// What was found out.
pub struct Playback {
    /// Frames seen in their moment, and how many there were.
    pub seen: usize,
    pub all: usize,
    /// Most frames lost together, and the second where it happened.
    pub gap: usize,
    pub gap_at: f64,
    /// Seconds between what had to be seen and what was seen, at the worst moment.
    pub behind: f64,
}

fn settle(e: &mut Engine, size: (u32, u32), limit: Duration) -> Result<()> {
    let since = Instant::now();
    loop {
        e.preview(size);
        finish(e.gpu())?;
        if !e.preview_pending() || since.elapsed() > limit {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
/// The picture is done, not only asked for.
fn finish(gpu: &Gpu) -> Result<()> {
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).map(|_| ()).context("la gráfica no responde")
}

/// Starts after a moment of pause, as a person does. Plays `secs` seconds at the real speed and counts the frames that were complete in their moment. Like a window, it does
/// not wait for the graphics card unless two frames are still being drawn.
pub fn playback(e: &mut Engine, p: &Project, size: (u32, u32), secs: f64) -> Result<Playback> {
    let s = p.seq();
    let fps = s.settings.fps;
    let secs = secs.min(s.duration().secs() - 0.1).max(0.1);
    e.pause();
    e.seek(Time::ZERO);
    settle(e, size, Duration::from_secs(20))?;
    std::thread::sleep(Duration::from_millis(500));
    let all = Time::from_secs(secs).to_frame(fps);
    let mut seen = vec![false; all as usize];
    let mut behind = Time::ZERO;
    let drawing = Arc::new(AtomicUsize::new(0));
    e.play();
    let since = Instant::now();
    while since.elapsed().as_secs_f64() < secs * 3.0 + 5.0 {
        let n = e.position().to_frame(fps);
        if n >= all {
            break;
        }
        let _ = e.gpu().device.poll(wgpu::PollType::Poll);
        if seen[n.max(0) as usize] || drawing.load(Ordering::SeqCst) >= 2 {
            std::thread::sleep(Duration::from_micros(300));
            continue;
        }
        e.preview(size);
        behind = behind.max(e.preview_behind());
        drawing.fetch_add(1, Ordering::SeqCst);
        let done = drawing.clone();
        e.gpu().queue.on_submitted_work_done(move || {
            done.fetch_sub(1, Ordering::SeqCst);
        });
        if e.preview_pending() {
            std::thread::sleep(Duration::from_micros(300));
        } else {
            seen[n.max(0) as usize] = true;
        }
    }
    e.pause();
    finish(e.gpu())?;
    let behind = behind.secs();
    let (mut gap, mut gap_at, mut run) = (0, 0, 0);
    for (i, ok) in seen.iter().enumerate() {
        run = if *ok { 0 } else { run + 1 };
        if run > gap {
            (gap, gap_at) = (run, i + 1 - run);
        }
    }
    Ok(Playback {
        seen: seen.iter().filter(|x| **x).count(),
        all: seen.len(),
        gap,
        gap_at: gap_at as f64 / fps.as_f64(),
        behind,
    })
}

/// Milliseconds to draw a frame that is already read: preparing it, and until the graphics card has finished.
pub fn drawing(e: &mut Engine, p: &Arc<Project>, at: Time) -> Result<(f64, f64)> {
    let size = (p.seq().settings.width, p.seq().settings.height);
    e.set_project(p.clone());
    e.seek(at);
    settle(e, size, Duration::from_secs(20))?;
    let (mut cpu, mut all) = (vec![], vec![]);
    for _ in 0..15 {
        // Another copy of the same project: nothing can be reused except what was read.
        e.set_project(Arc::new((**p).clone()));
        let since = Instant::now();
        e.preview(size);
        cpu.push(since.elapsed().as_secs_f64() * 1000.0);
        finish(e.gpu())?;
        all.push(since.elapsed().as_secs_f64() * 1000.0);
    }
    cpu.sort_by(f64::total_cmp);
    all.sort_by(f64::total_cmp);
    Ok((cpu[7], all[7]))
}

/// Milliseconds from a jump to another place until its picture is complete, sorted.
pub fn jumps(e: &mut Engine, p: &Project, count: u64) -> Result<Vec<f64>> {
    let s = p.seq();
    let (size, frames) =
        ((s.settings.width, s.settings.height), s.duration().to_frame(s.settings.fps).max(1) as u64);
    let mut out = vec![];
    for i in 0..count {
        // Spread and always the same, so that two computers can be compared.
        let f = (i * 7919 + 401) % frames;
        let since = Instant::now();
        e.seek(Time::from_frame(f as i64, s.settings.fps));
        settle(e, size, Duration::from_secs(20))?;
        out.push(since.elapsed().as_secs_f64() * 1000.0);
    }
    out.sort_by(f64::total_cmp);
    Ok(out)
}

/// Frames per second of an export of the beginning.
fn exporting(gpu: &Gpu, p: &Arc<Project>, hardware: bool, secs: f64) -> Result<f64> {
    let dir = std::env::temp_dir().join(format!("montaje-medir-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let mut s = ExportSettings::new(p, p.active, dir.join("medida.mp4"));
    (s.format, s.hardware) = (Format::H264, hardware);
    s.range = Some((Time::ZERO, Time::from_secs(secs).min(p.seq().duration())));
    let r = export(gpu, p, &s, &mut |_| true);
    let _ = std::fs::remove_dir_all(&dir);
    let r = r?;
    Ok(r.frames as f64 / r.elapsed.as_secs_f64().max(0.001))
}

/// First video of the project that the graphics chip decodes.
fn chip_decodes(p: &Project) -> bool {
    p.media.iter().filter(|m| m.kind == MediaKind::Video).any(|m| {
        VideoReader::open(Path::new(&m.path), ReaderOptions { hardware: true })
            .and_then(|mut r| r.frame_at(Time::ZERO).map(|_| r.uses_hardware()))
            .unwrap_or(false)
    })
}

/// Runs everything and prints it.
pub fn run(gpu: Gpu, p: Arc<Project>, secs: f64) -> Result<()> {
    let s = &p.seq().settings;
    println!("Proyecto: {} ({}×{}, {} cuadros/s)", p.name, s.width, s.height, s.fps.as_f64());
    println!("Núcleos del procesador: {}", std::thread::available_parallelism().map_or(0, |n| n.get()));
    let chip: Vec<String> = available_encoders()
        .0
        .iter()
        .filter(|c| {
            matches!(c, VideoCodec::H264VideoToolbox | VideoCodec::H264Vaapi | VideoCodec::H265VideoToolbox)
        })
        .map(|c| format!("{c:?}"))
        .collect();
    let decodes = chip_decodes(&p);
    println!("El chip exporta: {}", if chip.is_empty() { "no".into() } else { chip.join(", ") });
    println!("El chip lee los videos: {}", if decodes { "sí" } else { "no" });
    {
        let mut e = Engine::new(gpu.clone())?;
        let at = Time::from_secs(2.0).min(p.seq().duration());
        let (cpu, all) = drawing(&mut e, &p, at)?;
        println!("Dibujar un cuadro: {all:.1} ms, de ellos {cpu:.1} del procesador (meta: 33 ms)");
        // What each row costs is seen by taking it away.
        for (i, t) in p.seq().video.iter().enumerate().filter(|(_, t)| !t.clips.is_empty() && !t.muted) {
            let mut less = (*p).clone();
            less.seq_mut().video[i].muted = true;
            let (_, without) = drawing(&mut e, &Arc::new(less), at)?;
            println!("  {}: {:.1} ms", t.clips[0].name, all - without);
        }
    }
    for hardware in [false, true] {
        if hardware && !decodes {
            continue;
        }
        let way = if hardware { "leyendo con el chip" } else { "leyendo con el procesador" };
        let start = || -> Result<Engine> {
            let mut e = Engine::new(gpu.clone())?;
            e.use_hardware(hardware);
            e.set_project(p.clone());
            Ok(e)
        };
        // Whole, and half as wide, which is about what the picture takes in the window of a laptop. Nothing read before helps.
        for part in [1, 2] {
            let mut e = start()?;
            let size = (s.width / part, s.height / part);
            let r = playback(&mut e, &p, size, secs)?;
            println!(
                "Reproducir a {}×{}, {way}: {} de {} cuadros a tiempo ({:.1} %); los demás, hasta {:.2} s tarde (peor racha, {} en el segundo {:.1})",
                size.0,
                size.1,
                r.seen,
                r.all,
                100.0 * r.seen as f64 / r.all.max(1) as f64,
                r.behind,
                r.gap,
                r.gap_at
            );
        }
        let j = jumps(&mut start()?, &p, 25)?;
        println!(
            "Saltar a otro punto, {way}: {:.0} ms normalmente, {:.0} ms el peor (meta: {JUMP_GOAL:.0} ms)",
            j[j.len() / 2],
            j[j.len() - 1]
        );
    }
    // With light copies, the way for videos that are too heavy. They are made again each time, in a folder that is deleted.
    let dir = std::env::temp_dir().join(format!("montaje-copias-{}", std::process::id()));
    let r = (|| -> Result<()> {
        let mut light = (*p).clone();
        for (i, m) in light.media.iter_mut().filter(|m| m.kind == MediaKind::Video).enumerate() {
            let to = dir.join(format!("{i}.mp4"));
            make_proxy(&m.path, &to, &mut |_| true)?;
            m.proxy = Some(to);
        }
        let light = Arc::new(light);
        let size = (s.width, s.height);
        let start = || -> Result<Engine> {
            let mut e = Engine::new(gpu.clone())?;
            e.set_project(light.clone());
            Ok(e)
        };
        let r = playback(&mut start()?, &light, size, secs)?;
        let j = jumps(&mut start()?, &light, 25)?;
        println!(
            "Con copias ligeras: {} de {} cuadros a tiempo ({:.1} %); saltar, {:.0} ms normalmente, {:.0} ms el peor",
            r.seen,
            r.all,
            100.0 * r.seen as f64 / r.all.max(1) as f64,
            j[j.len() / 2],
            j[j.len() - 1]
        );
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r?;
    println!("Exportar con el procesador: {:.1} cuadros/s", exporting(&gpu, &p, false, secs)?);
    if chip.iter().any(|c| c.starts_with("H264")) {
        println!("Exportar con el chip: {:.1} cuadros/s", exporting(&gpu, &p, true, secs)?);
    }
    Ok(())
}
