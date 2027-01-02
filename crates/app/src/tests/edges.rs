//! Things that only happen when several others happened before.
use super::*;
use crate::{dialogs::Dialog, shortcuts::Command};
use ve_engine::EngineEvent;

#[test]
fn another_project_starts_clean() {
    let (mut app, _dir, m) = app();
    app.add(&Item::Media(vec![m[0]]));
    app.copy(&egui::Context::default());
    assert!(!app.clipboard.is_empty());
    app.replace_project(crate::app::new_project());
    assert!(app.clipboard.is_empty());
}

#[test]
fn files_that_arrive_after_an_undo_fit_in_the_whole_history() {
    let (mut app, _dir, m) = app();
    let item = |n: &str| MediaItem {
        id: MediaId::new(),
        name: n.into(),
        path: format!("/no/{n}").into(),
        kind: MediaKind::Image,
        proxy: None,
        info: MediaInfo::default(),
    };
    let (one, two) = (item("uno.png"), item("dos.png"));
    app.import(vec![one.path.clone(), two.path.clone()], None);
    app.on_engine_event(EngineEvent::Imported(two.clone()));
    app.remove_media(&m);
    app.history(false);
    app.on_engine_event(EngineEvent::Imported(one.clone()));
    let list = |app: &App| app.editor.project().media.iter().map(|m| m.id).collect::<Vec<_>>();
    assert_eq!(list(&app), [m[0], m[1], m[2], one.id, two.id]);
    app.history(true);
    let mut left = list(&app);
    left.sort();
    assert_eq!(left, [one.id, two.id]);
}

#[test]
fn a_light_copy_that_stops_is_not_waited_for() {
    let (mut app, _dir, m) = app();
    app.on_engine_event(EngineEvent::ProxyProgress { media: m[0], progress: 0.3 });
    assert_eq!(app.proxies.len(), 1);
    app.on_engine_event(EngineEvent::ProxyEnded { media: m[0] });
    assert!(app.proxies.is_empty());
}

#[test]
fn playing_goes_by_frames_and_ends_on_the_last_one() {
    let (mut app, _dir, m) = app();
    app.edit("undo.place", |p| {
        let (v, _) = p.clips_for(m[2], s(0.0));
        let mut v = v.unwrap();
        v.duration = s(0.5);
        let t = p.seq().video[0].id;
        p.seq_mut().place(t, v, PlaceMode::Overwrite).unwrap();
    });
    let mut h = window(app, vec2(1280.0, 720.0));
    h.state_mut().toggle_play();
    let mut seen = vec![];
    for _ in 0..400 {
        h.step();
        let a = h.state();
        assert_eq!(a.playhead, a.playhead.snap_to_frame(a.fps()));
        if !a.engine.is_playing() {
            break;
        }
        seen.push(a.playhead);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    h.run_steps(2);
    let a = h.state();
    assert!(!a.engine.is_playing() && seen.iter().any(|t| *t > Time::ZERO));
    assert_eq!((a.playhead, a.shown()), (s(0.5), s(0.5) - a.fps().frame_duration()));
    assert_eq!(a.engine.position(), a.shown());
    // Stopped by hand it stays where it is.
    h.state_mut().seek(Time::ZERO);
    h.state_mut().toggle_play();
    h.step();
    h.state_mut().pause();
    let at = h.state().playhead;
    h.run_steps(3);
    assert_eq!(h.state().playhead, at);
}

#[test]
fn undoing_a_compound_from_inside_goes_back_out() {
    let (mut app, _dir, m) = app();
    app.add(&Item::Media(vec![m[0]]));
    let outer = app.editor.project().active;
    app.compound();
    let Source::Sequence(inner) = app.editor.project().seq().clip(app.sel.clips[0]).unwrap().source else {
        panic!()
    };
    app.open_sequence(inner);
    assert_eq!(app.editor.project().active, inner);
    app.history(false);
    let p = app.editor.project();
    assert!(p.sequence(inner).is_none());
    assert_eq!((p.active, p.seq().clips().count()), (outer, 2));
    // And doing it again does not go inside.
    app.history(true);
    assert_eq!(app.editor.project().active, outer);
    assert!(app.editor.project().sequence(inner).is_some());
}

#[test]
fn a_compound_does_not_go_inside_itself() {
    let (mut app, _dir, m) = app();
    app.add(&Item::Media(vec![m[0]]));
    app.compound();
    app.copy(&egui::Context::default());
    let Source::Sequence(inner) = app.editor.project().seq().clip(app.sel.clips[0]).unwrap().source else {
        panic!()
    };
    app.open_sequence(inner);
    let before = app.editor.project().seq().clone();
    app.run(&egui::Context::default(), Command::Paste);
    assert!(*app.editor.project().seq() == before);
}

#[test]
fn files_of_3d_scenes_are_not_removed_without_asking() {
    let (mut app, _dir, m) = app();
    app.edit("undo.place", |p| {
        let mut sc = Scene3D::new("Escena");
        sc.add(Node::new(
            "Pantalla",
            NodeKind::Shape {
                shape: Shape::Screen,
                material: Material { base_texture: Some(TextureRef::Image(m[2])), ..Default::default() },
            },
        ));
        p.scenes.push(sc);
    });
    app.ask_remove_media(vec![m[2]]);
    assert!(matches!(app.dialog, Some(Dialog::RemoveMedia { used: 0, scenes: 1, .. })));
    assert!(app.editor.project().media(m[2]).is_some());
    app.dialog = None;
    app.ask_remove_media(vec![m[1]]);
    assert!(app.dialog.is_none() && app.editor.project().media(m[1]).is_none());
}

#[test]
fn decoding_with_the_chip_is_a_preference_that_stays() {
    let (mut app, dir, _) = app();
    app.dialog = Some(Dialog::Settings(Default::default()));
    let config = app.config.clone();
    let mut h = window(app, vec2(1280.0, 720.0));
    h.run_steps(3);
    assert!(!h.state().settings.chip_decoding, "off until someone wants it");
    h.get_by_label(crate::i18n::t("settings.chip")).click();
    h.run_steps(3);
    assert!(h.state().settings.chip_decoding);
    assert!(crate::settings::Settings::load(&config).chip_decoding);
    drop(dir);
}

/// Moves the wheel or two fingers over a point, and says how tall the lowest panel is after each frame.
fn heights_while_scrolling(h: &mut H, by: f32) -> Vec<f32> {
    let area = h.state().timeline.view.area;
    h.hover_at(area.center());
    h.step();
    (0..60)
        .map(|_| {
            h.event(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                source: egui::MouseWheelSource::Trackpad,
                delta: vec2(0.0, by),
                phase: egui::TouchPhase::Move,
                modifiers: Modifiers::NONE,
            });
            h.step();
            h.state().timeline.view.area.height()
        })
        .collect()
}

#[test]
fn the_timeline_keeps_its_height_while_scrolling_through_many_tracks() {
    for ws in [Workspace::Edit, Workspace::Audio] {
        let (mut app, _dir, m) = app();
        app.edit("undo.place", |p| {
            let (_, a) = p.clips_for(m[0], s(0.0));
            let t = p.seq().audio[0].id;
            p.seq_mut().place(t, a.unwrap(), PlaceMode::Overwrite).unwrap();
            for _ in 0..25 {
                p.seq_mut().add_track(TrackKind::Video);
                p.seq_mut().add_track(TrackKind::Audio);
            }
        });
        app.workspace = ws;
        let mut h = window(app, vec2(1512.0, 944.0));
        let first = h.state().timeline.view.area.height();
        for by in [-7.0, 7.0] {
            let all = heights_while_scrolling(&mut h, by);
            assert!(all.iter().all(|x| *x == first), "{ws:?}: it was {first} high and then {all:?}");
        }
    }
}
