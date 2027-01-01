//! The tab as a person uses it, with the pointer and the keys.
use super::*;
use egui::{Event, PointerButton, Pos2, pos2, vec2};
use egui_kittest::{Harness, kittest::Queryable};

type H = Harness<'static, App>;
fn secs(v: f64) -> Time {
    Time::from_secs(v)
}

fn window(make: impl FnOnce(&mut App)) -> (H, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::with_config(ve_gpu::Gpu::headless().unwrap(), None, dir.path().into()).unwrap();
    app.replace_project(crate::app::new_project());
    app.workspace = crate::workspaces::Workspace::Scene3d;
    make(&mut app);
    let mut h = Harness::builder()
        .with_size(vec2(1600.0, 900.0))
        .with_max_steps(40)
        .with_accessibility_check(false)
        .wgpu()
        .with_context_setup(theme::install)
        .build_ui_state(|ui, app: &mut App| app.show(ui), app);
    h.run_steps(3);
    (h, dir)
}
fn with(x: templates::Template) -> (H, tempfile::TempDir) {
    let (mut h, d) = window(|_| {});
    h.get_by_label(x.name()).click();
    h.run_steps(4);
    (h, d)
}
fn scene(h: &H) -> Scene3D {
    let a = h.state();
    a.editor.project().scene(a.scene3d.scene.unwrap()).unwrap().clone()
}
fn selected(h: &H) -> Node {
    scene(h).node(h.state().scene3d.selected.unwrap()).unwrap().clone()
}
fn press(h: &mut H, pos: Pos2, pressed: bool) {
    h.event(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    });
    h.step();
}
fn drag(h: &mut H, a: Pos2, b: Pos2) {
    h.hover_at(a);
    h.step();
    press(h, a, true);
    for i in 1..=8 {
        h.hover_at(a + (b - a) * (i as f32 / 8.0));
        h.step();
    }
    press(h, b, false);
    h.run_steps(2);
}
/// Centre of the picture of the scene.
fn picture(h: &H) -> egui::Rect {
    h.get_by_label(s("view.picture")).rect()
}

#[test]
fn a_template_is_one_click_and_one_undo() {
    for x in templates::Template::ALL {
        let (mut h, _d) = with(x);
        let p = h.state().editor.project();
        assert_eq!(
            (p.scenes.len(), p.seq().video.iter().map(|t| t.clips.len()).sum::<usize>()),
            (1, 1),
            "{x:?}"
        );
        assert_eq!(h.state().scene3d.clock.time, x.arrived());
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.run_steps(3);
        assert!(h.state().editor.project().scenes.is_empty());
        // The cards are back.
        h.get_by_label(x.name());
    }
}
#[test]
fn dragging_an_object_over_the_video_moves_it_in_one_step() {
    let (mut h, _d) = with(templates::Template::Screen);
    h.state_mut().scene3d.selected = None;
    h.run_steps(2);
    let before = scene(&h);
    let (c, undo) = (picture(&h).center(), h.state().editor.revision());
    drag(&mut h, c, c + vec2(90.0, 0.0));
    let n = selected(&h);
    assert!(matches!(n.kind, NodeKind::Shape { shape: Shape::Screen, .. }));
    assert!(n.position.base.x > before.node(n.id).unwrap().position.base.x + 0.2);
    assert_ne!(undo, h.state().editor.revision());
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert_eq!(scene(&h), before);
}
#[test]
fn recording_makes_keys_when_something_moves() {
    let (mut h, _d) = with(templates::Template::Screen);
    h.get_by(|n| n.label().is_some_and(|l| l.ends_with(s("record")))).click();
    h.run_steps(2);
    let (id, p) = (h.state().scene3d.scene.unwrap(), h.state().editor.snapshot());
    let mut st = std::mem::take(&mut h.state_mut().scene3d);
    go(h.state_mut(), &mut st, p.scene(id).unwrap(), secs(2.0));
    h.state_mut().scene3d = st;
    h.run_steps(2);
    assert_eq!(h.state().playhead, secs(2.0));
    let c = picture(&h).center();
    drag(&mut h, c + vec2(-60.0, 20.0), c + vec2(40.0, 20.0));
    let keys: Vec<Time> = selected(&h).position.keys.iter().map(|k| k.t).collect();
    assert_eq!(keys, [Time::ZERO, secs(2.0)]);
}
#[test]
fn keys_of_the_tab() {
    let (mut h, _d) = with(templates::Template::Product);
    let (n, count) = (h.state().scene3d.selected.unwrap(), scene(&h).nodes.len());
    h.key_press(Key::H);
    h.run_steps(2);
    assert!(!scene(&h).node(n).unwrap().visible);
    h.key_press_modifiers(Modifiers::COMMAND, Key::D);
    h.run_steps(2);
    assert_eq!(scene(&h).nodes.len(), count + 6);
    h.key_press(Key::Delete);
    h.run_steps(2);
    assert_eq!(scene(&h).nodes.len(), count);
    h.key_press(Key::Num3);
    h.run_steps(2);
    assert!(h.state().scene3d.view.free);
    h.key_press(Key::Num0);
    h.key_press(Key::E);
    h.run_steps(2);
    assert!(!h.state().scene3d.view.free && h.state().scene3d.view.mode == gizmo::Mode::Rotate);
}
/// A box of 200 x 400 x 100, as programs that count in millimetres write it.
fn model(dir: &Path) -> PathBuf {
    let p = dir.join("caja.obj");
    let mut t = String::new();
    for i in 0..8 {
        t += &format!("v {} {} {}\n", (i & 1) * 200, (i >> 1 & 1) * 400, (i >> 2) * 100);
    }
    for f in ["1 3 4 2", "5 6 8 7", "1 2 6 5", "3 7 8 4", "1 5 7 3", "2 4 8 6"] {
        t += &format!("f {f}\n");
    }
    std::fs::write(&p, t).unwrap();
    p
}
fn arrive(h: &mut H, goal: Goal, file: PathBuf) {
    let mut st = std::mem::take(&mut h.state_mut().scene3d);
    bring(h.state_mut(), &mut st, vec![file], goal);
    h.state_mut().scene3d = st;
    for _ in 0..600 {
        h.step();
        if h.state().scene3d.waiting.is_empty() {
            h.run_steps(2);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the file never arrives");
}
#[test]
fn a_model_of_the_person_makes_its_scene() {
    let (mut h, d) = window(|_| {});
    let f = model(d.path());
    arrive(&mut h, Goal::Add(None), f.clone());
    let n = selected(&h);
    assert!(matches!(n.kind, NodeKind::Model(_)));
    // Of a sensible size, in the middle and on the floor.
    assert!((n.scale.base.y * 400.0 - 1.6).abs() < 1e-3);
    assert!(
        (n.position.base.x + 0.4).abs() < 1e-3 && n.position.base.y.abs() < 1e-3,
        "{:?}",
        n.position.base
    );
    assert_eq!(h.state().editor.project().seq().video.iter().map(|t| t.clips.len()).sum::<usize>(), 1);
    // The same file again is another object, not another file.
    let id = h.state().scene3d.scene.unwrap();
    arrive(&mut h, Goal::Add(Some(id)), f);
    assert_eq!(h.state().editor.project().media.len(), 1);
    assert_eq!(scene(&h).nodes.iter().filter(|n| matches!(n.kind, NodeKind::Model(_))).count(), 2);
}
#[test]
fn a_model_takes_the_place_of_the_product_and_its_movement() {
    let (mut h, d) = with(templates::Template::Product);
    let (id, g) = (h.state().scene3d.scene.unwrap(), selected(&h));
    let f = model(d.path());
    arrive(&mut h, Goal::Replace(id, g.id), f);
    let sc = scene(&h);
    assert_eq!(sc.node(g.id).unwrap().rotation, g.rotation);
    let kids: Vec<&Node> = sc.nodes.iter().filter(|n| n.parent == Some(g.id)).collect();
    assert!(kids.len() == 1 && matches!(kids[0].kind, NodeKind::Model(_)));
}
#[test]
fn a_broken_model_is_told_and_changes_nothing() {
    let (mut h, d) = with(templates::Template::Empty);
    let f = d.path().join("rota.glb");
    std::fs::write(&f, b"esto no es un modelo").unwrap();
    let (id, before) = (h.state().scene3d.scene.unwrap(), scene(&h));
    arrive(&mut h, Goal::Add(Some(id)), f);
    assert_eq!(scene(&h), before);
    assert!(!h.state().toasts.texts().is_empty());
}
#[test]
fn nothing_breaks_when_things_are_missing() {
    // A model whose file is not there, a parent and a camera that do not exist, no camera at all.
    let (mut h, _d) = window(|app| {
        app.edit("x", |p| {
            let id = MediaId::new();
            p.media.push(MediaItem {
                id,
                name: "x.glb".into(),
                path: "/no/x.glb".into(),
                kind: MediaKind::Model,
                info: MediaInfo::default(),
                proxy: None,
            });
            let mut sc = Scene3D::new("rara");
            for m in [id, MediaId(u64::MAX)] {
                let mut n = Node::new(
                    "m",
                    NodeKind::Model(ModelNode {
                        media: m,
                        animation: Some(ModelAnimation {
                            index: 9,
                            speed: 0.0,
                            offset: Time::ZERO,
                            looped: true,
                        }),
                        materials: Default::default(),
                    }),
                );
                n.parent = Some(NodeId(u64::MAX));
                sc.add(n);
            }
            sc.camera = Some(NodeId(u64::MAX));
            sc.duration = Time::ZERO;
            p.scenes.push(sc);
        })
    });
    let all: Vec<NodeId> = scene(&h).nodes.iter().map(|n| n.id).collect();
    for free in [false, true] {
        h.state_mut().scene3d.view.free = free;
        for n in &all {
            h.state_mut().scene3d.selected = Some(*n);
            h.run_steps(3);
            h.key_press(Key::F);
            h.key_press(Key::Space);
            h.run_steps(3);
        }
        let c = picture(&h).center();
        drag(&mut h, c, c + vec2(30.0, 30.0));
    }
    // Without anything inside.
    let id = h.state().scene3d.scene.unwrap();
    h.state_mut().edit("x", |p| p.scene_mut(id).unwrap().nodes.clear());
    h.run_steps(3);
    let c = picture(&h).center();
    drag(&mut h, c, pos2(c.x + 40.0, c.y));
}
#[test]
fn the_scene_and_the_playhead_go_together() {
    let (mut h, _d) = with(templates::Template::Product);
    h.state_mut().seek(secs(3.0));
    h.run_steps(2);
    assert_eq!(h.state().scene3d.clock.time, secs(3.0));
    // With the clip at double speed and cut at the beginning.
    h.state_mut().edit("x", |p| {
        let c = p.seq_mut().video.iter_mut().flat_map(|t| &mut t.clips).next().unwrap();
        (c.source_in, c.speed, c.duration, c.start) = (secs(1.0), 2.0.into(), secs(3.0), secs(2.0));
    });
    h.state_mut().seek(secs(4.0));
    h.run_steps(2);
    assert_eq!(h.state().scene3d.clock.time, secs(5.0));
    h.key_press(Key::Home);
    h.run_steps(2);
    assert_eq!((h.state().playhead, h.state().scene3d.clock.time), (secs(2.0), secs(1.0)));
}

// Models that go straight to the timeline, from any tab.
use crate::{
    app::{Row, Spot},
    library::Item,
};
fn add_media(app: &mut App, name: &str, path: PathBuf, kind: MediaKind, d: f64) -> MediaId {
    let id = MediaId::new();
    app.editor.amend(|p| {
        p.media.push(MediaItem {
            id,
            name: name.into(),
            path: path.clone(),
            kind,
            info: MediaInfo {
                duration: secs(d),
                width: 320,
                height: 180,
                has_video: kind == MediaKind::Video,
                ..Default::default()
            },
            proxy: None,
        })
    });
    id
}
/// The window in the edit tab with a fox that walks, a box and a video.
fn edit_tab() -> (H, tempfile::TempDir, [MediaId; 3]) {
    let mut ids = vec![];
    let (h, d) = window(|app| {
        app.workspace = crate::workspaces::Workspace::Edit;
        ids.push(add_media(
            app,
            "zorro.glb",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/media/modelos/zorro.glb"),
            MediaKind::Model,
            0.0,
        ));
        let f = model(&app.config.clone());
        ids.push(add_media(app, "caja.obj", f, MediaKind::Model, 0.0));
        ids.push(add_media(app, "playa.mp4", "/no/playa.mp4".into(), MediaKind::Video, 3.0));
    });
    (h, d, [ids[0], ids[1], ids[2]])
}
fn placed(h: &mut H) {
    for _ in 0..1000 {
        h.step();
        if h.state().placing.is_empty() {
            h.run_steps(2);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the models never arrive");
}
/// Track, start, end and name of every clip of the picture.
fn clips(h: &H) -> Vec<(usize, Time, Time, String)> {
    h.state()
        .editor
        .project()
        .seq()
        .video
        .iter()
        .enumerate()
        .flat_map(|(i, t)| t.clips.iter().map(move |c| (i, c.start, c.end(), c.name.clone())))
        .collect()
}

#[test]
fn a_model_dropped_in_the_timeline_is_ready_to_be_seen() {
    let (mut h, _d, m) = edit_tab();
    h.state_mut()
        .place(&Item::Media(vec![m[2]]), Spot { time: Time::ZERO, row: Some(Row::Video(0)), insert: false });
    let before = h.state().editor.snapshot();
    h.state_mut()
        .place(&Item::Media(vec![m[0]]), Spot { time: secs(1.0), row: Some(Row::Video(1)), insert: false });
    placed(&mut h);
    let app = h.state();
    let p = app.editor.project();
    assert_eq!(p.scenes.len(), 1);
    let sc = &p.scenes[0];
    assert_eq!(sc.name, "zorro");
    assert!(sc.nodes.iter().any(|n| matches!(n.kind, NodeKind::ShadowCatcher { .. })));
    let n = sc
        .nodes
        .iter()
        .find(|n| matches!(&n.kind, NodeKind::Model(x) if x.animation.as_ref().is_some_and(|a| a.index == 0)))
        .unwrap();
    assert!(n.scale.base.y < 0.1, "the fox is more than 100 units long: {:?}", n.scale.base);
    let c = &p.seq().video[1].clips[0];
    assert_eq!((c.start, &c.source, &app.sel.clips), (secs(1.0), &Source::Scene(sc.id), &vec![c.id]));
    // One step.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    let p = h.state().editor.project();
    assert_eq!((p.scenes.len(), p.seq().clips().count()), (0, before.seq().clips().count()));
}
#[test]
fn files_after_a_model_wait_for_it() {
    let (mut h, _d, m) = edit_tab();
    h.state_mut().place(
        &Item::Media(vec![m[0], m[2], m[1]]),
        Spot { time: secs(1.0), row: Some(Row::Video(0)), insert: false },
    );
    placed(&mut h);
    let want = [(secs(1.0), secs(6.0)), (secs(6.0), secs(9.0)), (secs(9.0), secs(14.0))];
    let got = clips(&h);
    assert_eq!(got.iter().map(|c| (c.1, c.2)).collect::<Vec<_>>(), want, "{got:?}");
    assert_eq!(h.state().sel.clips.len(), 3);
}
#[test]
fn clicking_twice_on_several_models_puts_them_in_a_row() {
    let (mut h, _d, m) = edit_tab();
    for i in [0, 1] {
        h.state_mut().add(&Item::Media(vec![m[i]]));
    }
    placed(&mut h);
    let names: Vec<_> = clips(&h).into_iter().map(|c| (c.3, c.1)).collect();
    assert_eq!(names, [("zorro".to_owned(), Time::ZERO), ("caja".to_owned(), secs(5.0))]);
    assert_eq!(h.state().playhead, secs(10.0));
}
#[test]
fn models_of_the_system_keep_their_order_and_the_broken_ones_are_told() {
    let (mut h, d, m) = edit_tab();
    let (bad, good) =
        (d.path().join("rota.glb"), h.state().editor.project().media(m[1]).unwrap().path.clone());
    std::fs::write(&bad, b"esto no es un modelo").unwrap();
    let id = add_media(h.state_mut(), "rota.glb", bad, MediaKind::Model, 0.0);
    h.state_mut().place(&Item::Media(vec![id, m[1]]), Spot { time: Time::ZERO, row: None, insert: false });
    placed(&mut h);
    assert!(!h.state().toasts.texts().is_empty());
    assert_eq!(clips(&h).iter().map(|c| c.3.as_str()).collect::<Vec<_>>(), ["caja"]);
    // Dropped by another program: they are analysed first.
    let (a, b) = (d.path().join("a.obj"), d.path().join("b.obj"));
    for f in [&a, &b] {
        std::fs::copy(&good, f).unwrap();
    }
    h.state_mut()
        .import(vec![a, b], Some(Spot { time: secs(20.0), row: Some(Row::Video(0)), insert: false }));
    for _ in 0..1000 {
        h.step();
        if clips(&h).len() == 3 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let c = clips(&h);
    assert_eq!(
        c[1..].iter().map(|c| (c.3.as_str(), c.1)).collect::<Vec<_>>(),
        [("a", secs(20.0)), ("b", secs(25.0))]
    );
}
#[test]
fn our_lost_pictures_come_back_when_opening() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("x.montaje");
    let mut p = crate::app::new_project();
    let mut sc = Scene3D::new("x");
    sc.environment.hdri = Some("/otro/ordenador/cielo_dia.hdr".into());
    p.scenes.push(sc);
    p.media.push(MediaItem {
        id: MediaId::new(),
        name: "madera.png".into(),
        path: "/otro/ordenador/madera.png".into(),
        kind: MediaKind::Image,
        info: MediaInfo::default(),
        proxy: None,
    });
    io::save(&p, &file).unwrap();
    let well =
        |p: &Project| p.media[0].path.exists() && p.scenes[0].environment.hdri.as_ref().unwrap().exists();
    let (mut h, c) = window(|app| app.open_path(&egui::Context::default(), &file));
    h.run_steps(1);
    assert!(well(h.state().editor.project()) && h.state().dialog.is_none());
    // And without a window.
    restore_pictures_of(&mut p, &file, c.path());
    assert!(well(&p));
}

/// A texture whose file is lost cannot be painted and stops the export, so there has to be a way to leave it.
#[test]
fn the_paint_of_an_object_can_be_taken_off() {
    let (mut h, _d) = with(templates::Template::Title);
    let id = TextureId::new();
    let (sc, node) = (h.state().scene3d.scene.unwrap(), h.state().scene3d.selected.unwrap());
    let painted = |h: &H| match &scene(h).node(node).unwrap().kind {
        NodeKind::Shape { material, .. } => material.painted,
        _ => panic!("a title is a shape"),
    };
    h.state_mut().edit("undo.place", |p| {
        let path = "/no/textura.pintura".into();
        p.textures.push(TextureItem { id, name: "Texto".into(), size: 256, path });
        if let NodeKind::Shape { material, .. } = &mut p.scene_mut(sc).unwrap().node_mut(node).unwrap().kind {
            material.painted = Some(id);
        }
    });
    h.run_steps(2);
    assert_eq!(painted(&h), Some(id));
    h.get_by_label_contains(s("material.unpaint")).click();
    h.run_steps(3);
    assert_eq!(painted(&h), None);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(3);
    assert_eq!(painted(&h), Some(id));
}
