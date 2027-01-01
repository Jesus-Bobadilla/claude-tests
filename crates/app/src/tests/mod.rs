//! Interactions through the real interface, with the pointer and the keys.
mod docs;
mod edges;
mod files;
mod texts;

use crate::{
    app::{App, Row},
    library::{Item, texts as presets},
    panels, theme,
    workspaces::Workspace,
};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, pos2, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use ve_core::{ops::PlaceMode, *};

type H = Harness<'static, App>;

fn s(v: f64) -> Time {
    Time::from_secs(v)
}

fn media(p: &mut Project, name: &str, kind: MediaKind, secs: f64) -> MediaId {
    let m = MediaItem {
        id: MediaId::new(),
        name: name.into(),
        path: format!("/no/{name}").into(),
        kind,
        proxy: None,
        info: MediaInfo {
            duration: s(secs),
            width: 1920,
            height: 1080,
            fps: FrameRate::FPS_30,
            has_video: kind == MediaKind::Video,
            has_audio: kind != MediaKind::Image,
            sample_rate: 48_000,
            channels: 2,
            ..Default::default()
        },
    };
    let id = m.id;
    p.media.push(m);
    id
}

/// App with three files and nothing in the timeline. The folder must outlive it.
fn app() -> (App, tempfile::TempDir, [MediaId; 3]) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::with_config(ve_gpu::Gpu::headless().unwrap(), None, dir.path().into()).unwrap();
    let mut p = crate::app::new_project();
    let ids = [
        media(&mut p, "playa.mp4", MediaKind::Video, 10.0),
        media(&mut p, "bosque.mp4", MediaKind::Video, 20.0),
        media(&mut p, "foto.png", MediaKind::Image, 0.0),
    ];
    app.replace_project(p);
    (app, dir, ids)
}

fn window(app: App, size: egui::Vec2) -> H {
    let mut h = Harness::builder()
        .with_size(size)
        .with_max_steps(40)
        .with_step_dt(1.0 / 30.0)
        .wgpu()
        .with_context_setup(theme::install)
        .build_ui_state(|ui, app: &mut App| app.show(ui), app);
    h.run_steps(4);
    h
}

/// Two clips of 4 and 6 seconds one after the other, each with its sound.
fn two_clips() -> (H, tempfile::TempDir, [ClipId; 2]) {
    let (mut app, dir, m) = app();
    app.edit("undo.place", |p| {
        let (v, a) = (p.seq().video[0].id, p.seq().audio[0].id);
        for (id, at, len, from) in [(m[0], 0.0, 4.0, 1.0), (m[1], 4.0, 6.0, 2.0)] {
            let (mut x, mut y) = p.clips_for(id, s(at));
            for (t, c) in [(v, &mut x), (a, &mut y)] {
                let mut c = c.take().unwrap();
                (c.duration, c.source_in) = (s(len), s(from));
                p.seq_mut().place(t, c, PlaceMode::Overwrite).unwrap();
            }
        }
    });
    let ids = [0, 1].map(|i| app.editor.project().seq().video[0].clips[i].id);
    (window(app, vec2(1600.0, 950.0)), dir, ids)
}

fn press(h: &mut H, p: Pos2, pressed: bool, modifiers: Modifiers) {
    h.event(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers });
    h.step();
}
fn click(h: &mut H, p: Pos2) {
    h.hover_at(p);
    h.step();
    press(h, p, true, Modifiers::NONE);
    press(h, p, false, Modifiers::NONE);
    h.run_steps(2);
}
/// Presses, goes there in several steps, as a hand does, and releases.
fn drag(h: &mut H, a: Pos2, b: Pos2, m: Modifiers) {
    h.event(Event::ModifiersChanged(m));
    h.hover_at(a);
    h.step();
    press(h, a, true, m);
    for i in 1..=8 {
        h.hover_at(a + (b - a) * (i as f32 / 8.0));
        h.step();
    }
    press(h, b, false, m);
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(2);
}
fn key(h: &mut H, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(3);
}

fn at(h: &H, t: f64, row: Row) -> Pos2 {
    let st = &h.state().timeline;
    pos2(st.view.x(s(t)), st.row_y(row).unwrap())
}
fn seq(h: &H) -> &Sequence {
    h.state().editor.project().seq()
}
/// Start and length of every clip of a row, in seconds.
fn clips(h: &H, r: Row) -> Vec<(f64, f64)> {
    let t = match r {
        Row::Video(i) => &seq(h).video[i],
        Row::Audio(i) => &seq(h).audio[i],
    };
    t.clips
        .iter()
        .map(|c| ((c.start.secs() * 1000.0).round() / 1000.0, (c.duration.secs() * 1000.0).round() / 1000.0))
        .collect()
}
const V1: Row = Row::Video(0);
const A1: Row = Row::Audio(0);

#[test]
fn media_goes_from_the_panel_to_the_timeline() {
    let (app, _dir, _) = app();
    let mut h = window(app, vec2(1600.0, 950.0));
    let from = h.get_by_label("playa.mp4").rect().center();
    let to = at(&h, 0.0, V1);
    drag(&mut h, from, to + vec2(3.0, 0.0), Modifiers::NONE);
    assert_eq!((clips(&h, V1), clips(&h, A1)), (vec![(0.0, 10.0)], vec![(0.0, 10.0)]));
    assert_eq!(h.state().sel.clips.len(), 2, "what arrives is selected, with its sound");
    // Double click leaves the next one at the playhead.
    h.state_mut().seek(s(10.0));
    h.run_steps(2);
    let p = h.get_by_label("foto.png").rect().center();
    h.hover_at(p);
    h.step();
    for _ in 0..2 {
        press(&mut h, p, true, Modifiers::NONE);
        press(&mut h, p, false, Modifiers::NONE);
    }
    h.run_steps(3);
    assert_eq!(clips(&h, V1).len(), 2);
    assert_eq!(clips(&h, V1)[1].0, 10.0);
}

#[test]
fn split_undo_and_redo_with_keys() {
    let (mut h, _dir, _) = two_clips();
    let ruler = pos2(
        h.state().timeline.view.x(s(2.0)),
        h.get_by_label(crate::i18n::t("timeline.ruler")).rect().center().y,
    );
    click(&mut h, ruler);
    assert!((h.state().playhead.secs() - 2.0).abs() < 0.05);
    h.state_mut().seek(s(2.0));
    key(&mut h, Modifiers::NONE, Key::S);
    assert_eq!(clips(&h, V1), [(0.0, 2.0), (2.0, 2.0), (4.0, 6.0)]);
    assert_eq!(clips(&h, A1), clips(&h, V1), "the sound is cut with the picture");
    key(&mut h, Modifiers::COMMAND, Key::Z);
    assert_eq!(clips(&h, V1), [(0.0, 4.0), (4.0, 6.0)]);
    key(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    assert_eq!(clips(&h, V1).len(), 3);
}

#[test]
fn a_dragged_clip_sticks_to_the_end_of_another() {
    let (mut h, _dir, ids) = two_clips();
    // Leave a hole, then bring it back almost to the cut: the magnet does the rest.
    let (a, b) = (at(&h, 7.0, V1), at(&h, 10.0, V1));
    drag(&mut h, a, b, Modifiers::NONE);
    assert!((clips(&h, V1)[1].0 - 7.0).abs() < 0.1, "{:?}", clips(&h, V1));
    assert_eq!(clips(&h, A1), clips(&h, V1), "linked sound moves too");
    let now = clips(&h, V1)[1].0;
    let (a, near) = (at(&h, now + 3.0, V1), at(&h, 7.0, V1) + vec2(5.0, 0.0));
    drag(&mut h, a, near, Modifiers::NONE);
    assert_eq!(clips(&h, V1), [(0.0, 4.0), (4.0, 6.0)]);
    assert_eq!(h.state().sel.clips[0], ids[1]);
    // Without the magnet it stays where it is left.
    key(&mut h, Modifiers::NONE, Key::N);
    let a = at(&h, 7.0, V1);
    drag(&mut h, a, a + vec2(9.0, 0.0), Modifiers::NONE);
    assert!(clips(&h, V1)[1].0 > 4.02, "{:?}", clips(&h, V1));
}

#[test]
fn edges_trim_and_shift_closes_the_hole() {
    let (mut h, _dir, _) = two_clips();
    let edge = at(&h, 10.0, V1) - vec2(3.0, 0.0);
    let to = at(&h, 8.0, V1) - vec2(3.0, 0.0);
    drag(&mut h, edge, to, Modifiers::NONE);
    let c = clips(&h, V1);
    assert!((c[1].1 - 4.0).abs() < 0.07 && c[1].0 == 4.0, "{c:?}");
    // With Shift what follows comes along.
    let (edge, to) = (at(&h, 4.0, V1) - vec2(3.0, 0.0), at(&h, 3.0, V1) - vec2(3.0, 0.0));
    drag(&mut h, edge, to, Modifiers::SHIFT);
    let c = clips(&h, V1);
    assert!((c[0].1 - 3.0).abs() < 0.07, "{c:?}");
    assert_eq!(c[1].0, c[0].1, "no hole");
    assert_eq!(clips(&h, A1), c);
}

#[test]
fn a_hole_that_cannot_be_closed_is_explained() {
    let (mut h, _dir, ids) = two_clips();
    let m = h.state().editor.project().media[1].id;
    h.state_mut().edit("undo.place", |p| {
        let (_, sound) = p.clips_for(m, s(0.0));
        let row = p.seq().audio[1].id;
        p.seq_mut().place(row, sound.unwrap(), PlaceMode::Overwrite).unwrap();
    });
    h.state_mut().sel.clips = vec![ids[0]];
    key(&mut h, Modifiers::SHIFT, Key::Delete);
    assert_eq!(clips(&h, V1), [(4.0, 6.0)], "the music goes on under the hole, so nothing moves");
    let said = crate::i18n::t("toast.gap_stays");
    assert!(h.state().toasts.texts().contains(&said));
}
#[test]
fn delete_leaves_a_hole_and_shift_delete_does_not() {
    let (mut h, _dir, _) = two_clips();
    let p = at(&h, 2.0, V1);
    click(&mut h, p);
    key(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!((clips(&h, V1), clips(&h, A1)), (vec![(4.0, 6.0)], vec![(4.0, 6.0)]));
    key(&mut h, Modifiers::COMMAND, Key::Z);
    click(&mut h, p);
    key(&mut h, Modifiers::SHIFT, Key::Delete);
    assert_eq!(clips(&h, V1), [(0.0, 6.0)]);
}

#[test]
fn the_title_is_written_on_the_picture() {
    let (mut app, _dir, _) = app();
    app.media.tab = panels::media::Tab::Text;
    let mut h = window(app, vec2(1600.0, 950.0));
    h.get_all_by_label(presets()[0].name).next().unwrap().click();
    // Long enough for the next clicks not to count together with this one.
    h.run_steps(15);
    let id = h.state().sel.clips[0];
    let text = |h: &H| match &seq(h).clip(id).unwrap().source {
        Source::Text(t) => t.text.clone(),
        _ => panic!(),
    };
    assert_eq!(text(&h), crate::i18n::t("text.sample.title"));
    // It is open for writing already, and the sample goes away with the first letter.
    assert_eq!(h.state().viewer.editing_text, Some(id));
    h.event(Event::Text("Sopa de tomate".into()));
    h.run_steps(3);
    assert_eq!(text(&h), "Sopa de tomate");
    // These keys are letters now, not commands.
    h.key_press(Key::S);
    h.run_steps(2);
    assert_eq!(seq(&h).clips().count(), 1);
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.state().viewer.editing_text.is_none());
    // Moved with the pointer.
    let c = h.state().viewer.picture.center();
    let before = seq(&h).clip(id).unwrap().transform.position.base;
    drag(&mut h, c, c + vec2(60.0, 90.0), Modifiers::NONE);
    let moved = seq(&h).clip(id).unwrap().transform.position.base - before;
    let k = 1920.0 / h.state().viewer.picture.width();
    assert!((moved.y - 90.0 * k).abs() < 12.0 * k && (moved.x - 60.0 * k).abs() < 12.0 * k, "{moved} {k}");
}

#[test]
fn the_end_shows_the_last_frame() {
    let (mut app, _dir, m) = app();
    app.add(&Item::Media(vec![m[2]]));
    let end = app.editor.project().seq().duration();
    assert_eq!((app.playhead, app.shown()), (end, end - app.fps().frame_duration()));
    // More material after it: now there is something to see right there.
    app.add(&Item::Media(vec![m[1]]));
    app.seek(end);
    assert_eq!(app.shown(), end);
    assert_eq!(app.engine.position(), end);
}

#[test]
fn files_dropped_together_keep_their_order() {
    let (mut app, _dir, _) = app();
    let spot = crate::app::Spot { time: Time::ZERO, row: Some(V1), insert: false };
    app.import(["a.mp4", "b.mp4", "c.mp4"].map(|n| format!("/no/{n}").into()).to_vec(), Some(spot));
    // The engine says that they do not exist; here they are ready, the last one first.
    let mut other = crate::app::new_project();
    for (n, len) in [("c.mp4", 3.0), ("a.mp4", 1.0), ("b.mp4", 2.0)] {
        media(&mut other, n, MediaKind::Video, len);
        app.on_engine_event(ve_engine::EngineEvent::Imported(other.media.last().unwrap().clone()));
    }
    let p = app.editor.project();
    assert_eq!(
        p.media.iter().skip(3).map(|m| m.name.as_str()).collect::<Vec<_>>(),
        ["a.mp4", "b.mp4", "c.mp4"]
    );
    assert_eq!(
        p.seq().video[0].clips.iter().map(|c| (c.start, c.duration)).collect::<Vec<_>>(),
        [(s(0.0), s(1.0)), (s(1.0), s(2.0)), (s(3.0), s(3.0))]
    );
}

#[test]
fn sound_tracks_start_at_the_top_and_the_edit_tab_keeps_its_scroll() {
    let (mut app, _dir, _) = app();
    app.edit("undo.track", |p| {
        for _ in 0..7 {
            p.seq_mut().add_track(TrackKind::Video);
        }
    });
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 260.0))
        .with_max_steps(40)
        .wgpu()
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, (app, audio): &mut (App, bool)| {
                app.sync();
                if *audio { panels::timeline::show_audio(app, ui) } else { panels::timeline::show(app, ui) }
            },
            (app, false),
        );
    h.run_steps(3);
    let first = |h: &Harness<(App, bool)>| {
        let t = &h.state().0.timeline;
        (t.lanes[0].top - t.view.area.top(), t.lanes[0].row)
    };
    let edit = first(&h);
    assert!(edit.0 < 0.0, "nine video tracks do not fit: {edit:?}");
    h.state_mut().1 = true;
    h.run_steps(3);
    let sound = first(&h);
    assert!(sound.0 >= 0.0 && sound.1 == A1, "{sound:?}");
    h.state_mut().1 = false;
    h.run_steps(3);
    assert_eq!(first(&h), edit);
}

#[test]
fn hidden_timeline_does_not_answer_to_keys() {
    let (mut h, _dir, _) = two_clips();
    let p = at(&h, 2.0, V1);
    click(&mut h, p);
    for ws in [Workspace::Color, Workspace::Scene3d, Workspace::Texture, Workspace::Export] {
        h.state_mut().workspace = ws;
        key(&mut h, Modifiers::NONE, Key::S);
        key(&mut h, Modifiers::NONE, Key::Delete);
        assert_eq!(clips(&h, V1).len(), 2, "{ws:?}");
    }
}

#[test]
fn a_thousand_clips_stay_fast() {
    let (mut app, _dir, m) = app();
    app.edit("undo.place", |p| {
        for i in 0..500 {
            let (a, b) = p.clips_for(m[1], s(i as f64 * 2.0));
            let (v, x) = (p.seq().video[0].id, p.seq().audio[0].id);
            for (t, c) in [(v, a), (x, b)] {
                let mut c = c.unwrap();
                c.duration = s(2.0);
                p.seq_mut().place(t, c, PlaceMode::Overwrite).unwrap();
            }
        }
    });
    let mut h = window(app, vec2(1600.0, 950.0));
    let t = std::time::Instant::now();
    for i in 0..20 {
        h.hover_at(pos2(400.0 + i as f32 * 20.0, 800.0));
        h.step();
    }
    let each = t.elapsed().as_secs_f64() * 1000.0 / 20.0;
    println!("{each:.1} ms per frame");
    // Loose, because other programs run at the same time as the tests.
    assert!(each < 60.0, "{each} ms");
}

#[test]
fn sizes_of_window_keep_everything_inside() {
    for size in [vec2(1600.0, 950.0), vec2(1280.0, 720.0), vec2(960.0, 600.0)] {
        let (app, _dir, _) = app();
        let h = window(app, size);
        for name in ["ws.edit", "ws.texture", "ws.export", "media.import", "viewer.play", "viewer.fit"] {
            for n in h.query_all_by_label(crate::i18n::t(name)) {
                let r = n.rect();
                assert!(
                    r.min.x >= 0.0 && r.max.x <= size.x + 0.5 && r.max.y <= size.y + 0.5,
                    "{name} {r:?} in {size}"
                );
            }
        }
    }
}

#[test]
fn items_can_be_added_from_every_tab() {
    let (mut app, _dir, m) = app();
    for i in [
        Item::Media(vec![m[0]]),
        Item::Text(1),
        Item::Element(crate::library::Element::Gradient),
        Item::Element(crate::library::Element::Scene),
    ] {
        app.add(&i);
    }
    let n = app.editor.project().seq().clips().count();
    assert_eq!(n, 5, "video with its sound and three more");
    app.editor.project().seq().validate().unwrap();
    app.add_effect("blur");
    let id = app.sel.clips[0];
    assert!(app.editor.project().seq().clip(id).unwrap().effects.iter().any(|e| e.kind == "blur"));
}

#[test]
fn panels_keep_their_size_in_another_session() {
    let size = vec2(1600.0, 900.0);
    // The picture starts where the library ends.
    let edge = |h: &H| {
        let b = h.get_all_by_label_contains(crate::i18n::t("media.import"));
        b.map(|n| n.rect()).find(|r| r.top() > 50.0 && r.left() < 300.0).expect("button").right()
    };
    let (app, _dir, _) = app();
    let mut h = window(app, size);
    assert!(h.state().settings.panels.is_empty(), "nothing was touched: {:?}", h.state().settings.panels);
    let (was, y) = (edge(&h), 300.0);
    let border = (was as i32..was as i32 + 40)
        .map(|x| pos2(x as f32, y))
        .find(|p| {
            h.hover_at(*p);
            h.run_steps(2);
            matches!(
                h.output().platform_output.cursor_icon,
                egui::CursorIcon::ResizeHorizontal
                    | egui::CursorIcon::ResizeEast
                    | egui::CursorIcon::ResizeWest
            )
        })
        .expect("the border can be held");
    drag(&mut h, border, border + vec2(90.0, 0.0), Modifiers::NONE);
    h.run_steps(4);
    let wide = edge(&h);
    assert!(wide > was + 60.0, "{was} → {wide}");
    let dir = tempfile::tempdir().unwrap();
    h.state().settings.save(dir.path()).unwrap();

    let again = App::with_config(ve_gpu::Gpu::headless().unwrap(), None, dir.path().into()).unwrap();
    let h = window(again, size);
    assert!((edge(&h) - wide).abs() < 3.0, "{wide} → {}", edge(&h));
}

/// Errors carry the path of a file, which can be longer than the window.
#[test]
fn long_messages_are_read_whole() {
    let (app, _dir, _) = app();
    let mut h = window(app, vec2(1000.0, 700.0));
    let text =
        format!("No se pudo leer el archivo {}: está dañado", "/una carpeta/con otra dentro".repeat(12));
    h.state_mut().toasts.error(text.clone());
    h.run_steps(3);
    let r = h.get_by_label(&text).rect();
    assert!(r.left() >= 0.0 && r.right() <= 1000.0, "{r}");
    assert!(r.height() > 30.0, "in several lines: {r}");
}
