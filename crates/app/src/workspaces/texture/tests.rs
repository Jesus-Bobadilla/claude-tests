use super::*;
use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use egui_kittest::{Harness, kittest::Queryable};

type H = Harness<'static, App>;

fn window(make: impl FnOnce(&mut App)) -> (H, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::with_config(ve_gpu::Gpu::headless().unwrap(), None, dir.path().into()).unwrap();
    app.replace_project(crate::app::new_project());
    app.texture.new_size = 256;
    app.workspace = Workspace::Texture;
    make(&mut app);
    let mut h = Harness::builder()
        .with_size(vec2(1600.0, 900.0))
        .with_max_steps(40)
        .wgpu()
        .with_context_setup(theme::install)
        .build_ui_state(|ui, app: &mut App| app.show(ui), app);
    h.run_steps(3);
    (h, dir)
}
/// Goes on until the work in threads is done.
fn settle(h: &mut H) {
    for _ in 0..600 {
        h.step();
        let s = &h.state().texture;
        if s.making.is_none()
            && s.job.is_none()
            && s.queue.is_empty()
            && s.model.as_ref().is_none_or(|m| m.ready().is_some() || m.error().is_some())
        {
            h.run_steps(2);
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("it never ends");
}
fn cube() -> (H, tempfile::TempDir) {
    let (mut h, d) = window(|_| {});
    h.get_by_label(t("texture.empty.cube")).click();
    h.run_steps(2);
    settle(&mut h);
    (h, d)
}
fn doc(h: &mut H) -> &mut PaintDoc {
    let id = texture(h.state()).unwrap();
    h.state_mut().engine.paint(id).unwrap()
}
/// A whole stroke between two frames, as happens when the computer is slow.
fn stroke(h: &mut H, points: &[Pos2]) {
    h.hover_at(points[0]);
    h.step();
    let b = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.event(b(points[0], true));
    for p in points {
        h.event(Event::PointerMoved(*p));
    }
    h.event(b(points[points.len() - 1], false));
    settle(h);
}
fn press(h: &mut H, k: Key, m: Modifiers) {
    h.key_press_modifiers(m, k);
    h.run_steps(3);
}

#[test]
fn a_stroke_made_in_one_frame_is_painted_whole_and_undone_before_the_project() {
    let (mut h, _d) = cube();
    assert_eq!(h.state().editor.project().textures.len(), 1);
    assert!(!unsaved(h.state()));
    let c = h.get_by_label(t("texture.view.model")).rect();
    assert!(c.width() > 1.0);
    let mid = h.ctx.content_rect().center() + vec2(0.0, 20.0);
    let clean = doc(&mut h).composite_rgba(Channel::Color);
    stroke(&mut h, &[mid - vec2(60.0, 0.0), mid, mid + vec2(60.0, 10.0)]);
    let painted = doc(&mut h).composite_rgba(Channel::Color);
    let n = clean.pixels().zip(painted.pixels()).filter(|(a, b)| a != b).count();
    // The brush alone would leave about thirty.
    assert!(n > 100, "{n} pixels");
    assert!(unsaved(h.state()) && history_labels(h.state())[0].is_some());
    press(&mut h, Key::Z, Modifiers::COMMAND);
    assert!(doc(&mut h).composite_rgba(Channel::Color) == clean);
    assert_eq!(h.state().editor.project().textures.len(), 1);
    press(&mut h, Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(doc(&mut h).composite_rgba(Channel::Color) == painted);
    // Then come the steps of this tab, and nothing breaks when the object goes away.
    for _ in 0..4 {
        press(&mut h, Key::Z, Modifiers::COMMAND);
    }
    assert!(h.state().editor.project().scenes.is_empty());
    assert!(h.query_by_label(t("texture.empty.cube")).is_some());
}

#[test]
fn undo_here_never_touches_what_other_tabs_did() {
    let (mut h, _d) = cube();
    h.state_mut().edit("undo.place", |p| p.scenes[0].name = "otro".into());
    h.run_steps(2);
    press(&mut h, Key::Z, Modifiers::COMMAND);
    assert_eq!(h.state().editor.project().scenes[0].name, "otro");
}

#[test]
fn painting_over_the_canvas_and_over_a_pattern_adds_a_layer() {
    let (mut h, _d) = cube();
    h.get_by_label(t("texture.view.canvas.tip")).click();
    h.run_steps(3);
    run(h.state_mut(), "texture.doing.pattern", None, |d| {
        d.add_noise_layer(presets::patterns()[0].noise, None).map(|_| ())
    });
    settle(&mut h);
    let n = doc(&mut h).layers().len();
    let mid = h.ctx.content_rect().center() + vec2(0.0, 20.0);
    stroke(&mut h, &[mid, mid + vec2(90.0, 0.0)]);
    assert_eq!(doc(&mut h).layers().len(), n + 1);
    assert!(is_paint(doc(&mut h)));
    // The eye, the background and the size keys do not break anything.
    h.event(Event::Text("]".into()));
    h.run_steps(2);
    assert!(h.state().texture.pencil.size > Pencil::default().size);
    for x in &tools::TOOLS {
        h.event(Event::Text(x.key.into()));
        h.run_steps(2);
        assert!(h.state().texture.tool == x.tool);
    }
}

#[test]
fn an_object_deleted_while_it_is_open_is_forgotten() {
    let (mut h, _d) = cube();
    h.state_mut().edit("undo.place", |p| p.scenes.clear());
    h.run_steps(3);
    assert!(h.state().texture.target.is_none());
    assert!(before_save(h.state_mut()).is_ok());
}

#[test]
fn saving_waits_for_the_work_in_the_background() {
    let (mut h, d) = cube();
    run(h.state_mut(), "texture.doing.pattern", None, |d| {
        std::thread::sleep(Duration::from_millis(200));
        d.add_fill_layer(presets::PRESETS[2].on(&Stuff::default()).material(Channels::NONE));
        Ok(())
    });
    assert!(h.state().texture.job.is_some() && history(h.state_mut(), false));
    before_save(h.state_mut()).unwrap();
    assert_eq!(doc(&mut h).layers().len(), 2);
    // And the maps are written with names that say what they are.
    let out = d.path().join("maps");
    std::fs::create_dir(&out).unwrap();
    on_picked(h.state_mut(), &egui::Context::default(), Pick::Export, vec![out.clone()]);
    settle(&mut h);
    let mut names: Vec<_> =
        std::fs::read_dir(&out).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["Cubo_color.png", "Cubo_metal.png", "Cubo_rugosidad.png"]);
}

#[test]
fn tools_that_need_paint_look_for_it_and_say_so_when_there_is_none() {
    let (mut h, _d) = cube();
    let mid = h.ctx.content_rect().center() + vec2(0.0, 20.0);
    for k in [Tool::Erase, Tool::Blur, Tool::Smudge] {
        h.state_mut().texture.set_tool(k);
        stroke(&mut h, &[mid, mid + vec2(30.0, 0.0)]);
        assert!(!doc(&mut h).can_undo(), "{k:?}");
    }
    h.state_mut().texture.set_tool(Tool::Brush);
    stroke(&mut h, &[mid, mid + vec2(30.0, 0.0)]);
    let painted = doc(&mut h).active_layer();
    // With an empty layer over it, blurring goes to the one that is seen.
    doc(&mut h).add_paint_layer();
    h.state_mut().texture.set_tool(Tool::Blur);
    stroke(&mut h, &[mid, mid + vec2(30.0, 0.0)]);
    assert_eq!(doc(&mut h).active_layer(), painted);
    assert_eq!(doc(&mut h).undo_label(), Some("Desenfocar"));
}
