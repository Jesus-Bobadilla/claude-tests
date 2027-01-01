//! Writes real files and reads them back.
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use ve_core::*;
use ve_export::*;
use ve_gpu::Gpu;

const RATE: u32 = 48_000;

/// Two seconds: red, then half-transparent blue, with a tone.
fn project(dir: &Path) -> Arc<Project> {
    let wav = dir.join("tono.wav");
    let n = RATE * 2;
    let mut b = vec![];
    b.extend(b"RIFF");
    b.extend((36 + n * 4).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(RATE.to_le_bytes());
    b.extend((RATE * 4).to_le_bytes());
    b.extend(4u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend((n * 4).to_le_bytes());
    for i in 0..n {
        let v = ((i as f32 * 997.0 / RATE as f32 * std::f32::consts::TAU).sin() * 3276.0) as i16;
        b.extend(v.to_le_bytes());
        b.extend(v.to_le_bytes());
    }
    std::fs::write(&wav, b).unwrap();
    let item = ve_media::import(&wav).unwrap();
    let mut p = Project::new("Prueba", SequenceSettings { width: 320, height: 180, ..Default::default() });
    let id = item.id;
    p.media.push(item);
    let s = p.seq_mut();
    while s.video.is_empty() {
        s.add_track(TrackKind::Video);
    }
    while s.audio.is_empty() {
        s.add_track(TrackKind::Audio);
    }
    let (v, a) = (s.video[0].id, s.audio[0].id);
    let sec = Time::from_secs(1.0);
    s.place(
        v,
        Clip::new("Rojo", Source::Solid([1.0, 0.0, 0.0, 1.0]), Time::ZERO, sec),
        ops::PlaceMode::Overwrite,
    )
    .unwrap();
    s.place(v, Clip::new("Azul", Source::Solid([0.0, 0.0, 1.0, 0.5]), sec, sec), ops::PlaceMode::Overwrite)
        .unwrap();
    let mut c = Clip::new("Tono", Source::Media(id), Time::ZERO, sec + sec);
    c.source_len = Some(sec + sec);
    s.place(a, c, ops::PlaceMode::Overwrite).unwrap();
    Arc::new(p)
}
fn setup() -> (Gpu, tempfile::TempDir, Arc<Project>) {
    let d = tempfile::tempdir().unwrap();
    let p = project(d.path());
    (Gpu::headless().unwrap(), d, p)
}
fn run(gpu: &Gpu, p: &Arc<Project>, s: &ExportSettings) -> Report {
    export(gpu, p, s, &mut |_| true).unwrap()
}
fn settings(p: &Arc<Project>, path: PathBuf, format: Format) -> ExportSettings {
    ExportSettings { format, quality: Quality::Normal, ..ExportSettings::new(p, p.active, path) }
}
/// Colour of the middle of the picture at `t`.
fn colour(path: &Path, t: f64) -> [u8; 4] {
    let x = ve_media::thumbnail(path, Time::from_secs(t), 90).unwrap();
    let i = ((x.height / 2 * x.width + x.width / 2) * 4) as usize;
    x.rgba[i..i + 4].try_into().unwrap()
}
fn near(a: [u8; 4], b: [u8; 4], tol: i32) {
    assert!(a.iter().zip(b).all(|(a, b)| (*a as i32 - b as i32).abs() <= tol), "{a:?} is not {b:?}");
}

#[test]
fn mp4_has_every_frame_colour_and_sound() {
    let (gpu, d, p) = setup();
    for format in [Format::H264, Format::H265] {
        let s = settings(&p, d.path().join(format!("{format:?}.mp4")), format);
        let r = run(&gpu, &p, &s);
        assert_eq!(r.frames, 60);
        let m = ve_media::import(&s.path).unwrap();
        assert_eq!((m.info.width, m.info.height), (320, 180));
        assert!((m.info.duration.secs() - 2.0).abs() < 0.05, "{:?}", m.info.duration);
        assert!(m.info.has_audio);
        near(colour(&s.path, 0.5), [255, 0, 0, 255], 6);
        // Half blue over black, mixed in linear light.
        near(colour(&s.path, 1.5), [0, 0, 188, 255], 6);
        // The cut is on its exact frame.
        near(colour(&s.path, 29.5 / 30.0), [255, 0, 0, 255], 6);
        near(colour(&s.path, 30.5 / 30.0), [0, 0, 188, 255], 6);
    }
}

#[test]
fn prores_keeps_transparency() {
    let (gpu, d, p) = setup();
    let s = ExportSettings { transparent: true, ..settings(&p, d.path().join("a.mov"), Format::ProRes4444) };
    run(&gpu, &p, &s);
    near(colour(&s.path, 1.5), [0, 0, 255, 128], 4);
}

#[test]
fn range_size_and_rate() {
    let (gpu, d, p) = setup();
    let s = ExportSettings {
        range: Some((Time::from_secs(0.5), Time::from_secs(1.5))),
        size: (160, 90),
        fps: FrameRate::from_f64(50.0),
        ..settings(&p, d.path().join("r.mp4"), Format::H264)
    };
    assert_eq!(run(&gpu, &p, &s).frames, 50);
    assert_eq!(ve_media::import(&s.path).unwrap().info.width, 160);
    near(colour(&s.path, 0.25), [255, 0, 0, 255], 6);
    near(colour(&s.path, 0.75), [0, 0, 188, 255], 6);
}

#[test]
fn loudness_reaches_the_target_in_both_directions() {
    let (gpu, d, p) = setup();
    for target in [-14.0, -30.0] {
        let s = ExportSettings {
            loudness: Some(target),
            ..settings(&p, d.path().join(format!("{target}.wav")), Format::Wav)
        };
        let r = run(&gpu, &p, &s);
        assert!(r.gain_db.is_some());
        let mut q = Project::new("Medir", SequenceSettings::default());
        let m = ve_media::import(&s.path).unwrap();
        let (id, len) = (m.id, m.info.duration);
        q.media.push(m);
        let sq = q.seq_mut();
        while sq.audio.is_empty() {
            sq.add_track(TrackKind::Audio);
        }
        let mut c = Clip::new("x", Source::Media(id), Time::ZERO, len);
        c.source_len = Some(len);
        let t = sq.audio[0].id;
        sq.place(t, c, ops::PlaceMode::Overwrite).unwrap();
        let mut a = ve_media::AudioServer::new();
        a.set_media(&q.media);
        let l = ve_audio::analyze(&q, q.active, (Time::ZERO, len), &mut a, &mut |_| true).unwrap();
        assert!((l.integrated_lufs - target).abs() < 0.5, "{} instead of {target}", l.integrated_lufs);
        assert!(l.true_peak_db < -0.5);
    }
}

#[test]
fn pictures_gif_and_single_frame() {
    let (gpu, d, p) = setup();
    let s = ExportSettings {
        range: Some((Time::ZERO, Time::from_secs(0.2))),
        ..settings(&p, d.path().join("n.png"), Format::PngSequence)
    };
    let r = run(&gpu, &p, &s);
    assert!(r.path == d.path().join("n_00000.png") && r.path.exists() && r.bytes > 500, "{r:?}");
    assert_eq!(
        std::fs::read_dir(d.path())
            .unwrap()
            .flatten()
            .filter(|f| f.file_name().to_string_lossy().starts_with("n_"))
            .count(),
        6
    );
    let g = settings(&p, d.path().join("g.gif"), Format::Gif);
    run(&gpu, &p, &g);
    near(colour(&g.path, 0.5), [255, 0, 0, 255], 12);
    let one = d.path().join("nueva carpeta/uno.png");
    export_frame(&gpu, &p, p.active, Time::from_secs(1.5), (320, 180), true, &one).unwrap();
    near(colour(&one, 0.0), [0, 0, 255, 128], 1);
}

#[test]
fn cancelling_and_failing_leave_nothing() {
    let (gpu, d, p) = setup();
    let s = settings(&p, d.path().join("c.mp4"), Format::H264);
    let e = export(&gpu, &p, &s, &mut |x| x.frame < 20).unwrap_err();
    assert!(e.is::<Cancelled>());
    // A file that disappeared is an error, not a hole.
    let mut q = (*p).clone();
    q.media[0].path = d.path().join("no existe.wav");
    let e = export(&gpu, &Arc::new(q), &s, &mut |_| true).unwrap_err();
    assert!(format!("{e:#}").contains("tono"), "{e:#}");
    // One of the project's own files is never replaced.
    let own = settings(&p, p.media[0].path.clone(), Format::Wav);
    assert!(format!("{:#}", export(&gpu, &p, &own, &mut |_| true).unwrap_err()).contains("usa el proyecto"));
    let left: Vec<_> = std::fs::read_dir(d.path())
        .unwrap()
        .flatten()
        .map(|f| f.file_name())
        .filter(|f| f != "tono.wav")
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// Each thing that a scene or an effect needs from the disk is an error when it is not there.
#[test]
fn every_missing_file_stops_the_export() {
    use scene::{Material, Node, NodeKind, Scene3D, Shape};
    let (gpu, d, p) = setup();
    let gone = d.path().join("no existe");
    let scene = |make: &dyn Fn(&mut Project, &mut Scene3D)| {
        let mut q = (*p).clone();
        let mut s = Scene3D::new("Escena");
        make(&mut q, &mut s);
        let (id, v) = (s.id, q.seq().video[0].id);
        q.scenes.push(s);
        q.seq_mut()
            .place(
                v,
                Clip::new("Escena", Source::Scene(id), Time::ZERO, Time::from_secs(1.0)),
                ops::PlaceMode::Overwrite,
            )
            .unwrap();
        q
    };
    let painted = scene(&|q, s| {
        let t = TextureItem {
            id: TextureId::new(),
            name: "Flores".into(),
            size: 1024,
            path: gone.join("t.pintura"),
        };
        s.add(Node::new(
            "Cubo",
            NodeKind::Shape {
                shape: Shape::Cube,
                material: Material { painted: Some(t.id), ..Default::default() },
            },
        ));
        q.textures.push(t);
    });
    let sky = scene(&|_, s| {
        s.environment.hdri = Some(gone.join("cielo.hdr"));
        s.environment.visible = true;
    });
    let mut lut = (*p).clone();
    let mut fx = effects::Effect::new("lut").unwrap();
    fx.set("file", effects::ParamValue::File(Some(gone.join("x.cube"))));
    lut.seq_mut().video[0].clips[0].effects.push(fx);
    for (q, word) in [(painted, "Flores"), (sky, "cielo.hdr"), (lut, "x.cube")] {
        let s = settings(&p, d.path().join("m.mp4"), Format::H264);
        let e = export(&gpu, &Arc::new(q), &s, &mut |_| true)
            .err()
            .unwrap_or_else(|| panic!("{word}: exported with a hole"));
        assert!(format!("{e:#}").contains(word), "{word}: {e:#}");
        assert!(!s.path.exists());
    }
}

#[test]
fn queue_runs_in_order_and_cancels() {
    let (gpu, d, p) = setup();
    let q = ExportQueue::new(gpu, || {});
    let a = q.add(p.clone(), settings(&p, d.path().join("1.mp4"), Format::H264));
    let b = q.add(p.clone(), settings(&p, d.path().join("2.mp4"), Format::H264));
    q.cancel(b);
    for _ in 0..600 {
        if !q.is_busy() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let j = q.jobs();
    assert!(j[0].id == a && matches!(j[0].state, JobState::Done(_)), "{:?}", j[0].state);
    assert!(matches!(j[1].state, JobState::Cancelled));
    assert!(!d.path().join("2.mp4").exists());
    q.clear_finished();
    assert!(q.jobs().is_empty());
}
