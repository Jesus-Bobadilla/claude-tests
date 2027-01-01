//! Saving, opening and recovering.
use super::*;
use crate::{
    dialogs::{After, Dialog},
    files,
};

#[test]
fn saving_and_opening_again_gives_the_same_project() {
    let (mut app, dir, m) = app();
    let ctx = egui::Context::default();
    app.add(&Item::Media(vec![m[1]]));
    assert!(app.is_dirty());
    let path = dir.path().join("mi viaje");
    app.save_to(&ctx, &path);
    let path = path.with_extension("montaje");
    assert!(path.exists() && !app.is_dirty());
    assert_eq!(app.editor.project().name, "mi viaje", "a project without a name takes the one of its file");
    let saved = app.editor.project().clone();
    app.proceed(&ctx, After::New);
    assert_eq!(app.editor.project().seq().clips().count(), 0);
    app.open_path(&ctx, &path);
    assert_eq!(serde_json::to_value(&saved).unwrap(), serde_json::to_value(app.editor.project()).unwrap());
    assert!(matches!(app.dialog, Some(Dialog::Missing)), "its files do not exist");
    assert_eq!(app.settings.recent, [path]);
}

#[test]
fn closing_with_changes_asks_first() {
    let (mut app, _dir, m) = app();
    let ctx = egui::Context::default();
    app.add(&Item::Media(vec![m[1]]));
    app.guard(&ctx, After::New);
    assert!(matches!(app.dialog, Some(Dialog::Unsaved(After::New))));
    assert_eq!(app.editor.project().seq().clips().count(), 2);
}

#[test]
fn a_broken_file_is_explained() {
    let (mut app, dir, _) = app();
    let path = dir.path().join("roto.montaje");
    std::fs::write(&path, "{ esto no").unwrap();
    let before = app.editor.project().clone();
    app.open_path(&egui::Context::default(), &path);
    assert_eq!(serde_json::to_value(before).unwrap(), serde_json::to_value(app.editor.project()).unwrap());
}

#[test]
fn painted_textures_follow_the_project() {
    let (mut app, dir, _) = app();
    let id = TextureId::new();
    let loose = app.new_texture_path(id);
    assert!(loose.starts_with(&app.config));
    std::fs::create_dir_all(loose.parent().unwrap()).unwrap();
    ve_paint::PaintDoc::new(256).save(&loose).unwrap();
    app.edit("undo.place", |p| {
        p.textures.push(TextureItem { id, name: "Madera".into(), size: 256, path: loose.clone() })
    });
    let ctx = egui::Context::default();
    app.save_to(&ctx, &dir.path().join("uno.montaje"));
    let one = app.editor.project().textures[0].path.clone();
    assert_eq!(one.parent().unwrap(), dir.path().join("uno_archivos"));
    assert!(one.exists() && !loose.exists());
    // Another name gets its own copy, and the first keeps its own.
    app.save_to(&ctx, &dir.path().join("dos.montaje"));
    let two = app.editor.project().textures[0].path.clone();
    assert!(two.exists() && one.exists() && two != one);
    assert!(!app.is_dirty());
}

#[test]
fn work_is_recovered_after_a_crash() {
    let (mut app, _dir, m) = app();
    app.add(&Item::Media(vec![m[1]]));
    let copy = app.config.join("recuperacion").join("x.montaje");
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    io::save(app.editor.project(), &copy).unwrap();
    let r = files::Recovery { copy: copy.clone(), original: None, name: "Viaje".into(), pid: 0, when: 5 };
    app.replace_project(crate::app::new_project());
    app.recover(&r);
    assert_eq!(app.editor.project().seq().clips().count(), 2);
    assert!(app.is_dirty(), "not saved by the user yet");
    assert!(copy.exists(), "it is the only one until there is another");
    app.write_copy();
    wait(|| !copy.exists());
    assert!(
        files::find_recovery(&app.config).is_some_and(|r| r.pid == std::process::id()),
        "the new one is there before the old one goes"
    );
    app.forget_copies();
    assert!(files::find_recovery(&app.config).is_none());
}

/// No process has this number.
const GONE: u32 = 4_294_967_000;

/// Lets a thread finish.
fn wait(mut done: impl FnMut() -> bool) {
    for _ in 0..500 {
        if done() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("it never ends");
}

#[test]
fn a_copy_that_cannot_be_read_is_kept() {
    let (mut app, _dir, _) = app();
    let folder = app.config.join("recuperacion");
    std::fs::create_dir_all(&folder).unwrap();
    let r = files::Recovery {
        copy: folder.join("7.montaje"),
        original: None,
        name: "Viaje".into(),
        pid: GONE,
        when: 5,
    };
    std::fs::write(&r.copy, "{ a medias").unwrap();
    std::fs::write(folder.join("7.json"), serde_json::to_string(&r).unwrap()).unwrap();
    assert!(files::find_recovery(&app.config).is_some());
    app.recover(&r);
    assert!(files::find_recovery(&app.config).is_none(), "not offered again");
    assert_eq!(std::fs::read_to_string(folder.join("7.5.montaje.danado")).unwrap(), "{ a medias");
}

#[test]
fn what_is_painted_is_in_the_recovery_copy() {
    let (mut app, dir, _) = app();
    let ctx = egui::Context::default();
    let id = TextureId::new();
    let file = app.new_texture_path(id);
    ve_paint::PaintDoc::new(256).save(&file).unwrap();
    app.edit("undo.place", |p| {
        p.textures.push(TextureItem { id, name: "Madera".into(), size: 256, path: file })
    });
    app.save_to(&ctx, &dir.path().join("uno.montaje"));
    let saved = app.editor.project().textures[0].path.clone();
    app.engine.paint(id).unwrap().add_paint_layer();
    crate::workspaces::texture::touch(&mut app, id);
    crate::workspaces::texture::tick(&mut app, &ctx);
    assert!(!app.editor.is_dirty() && app.is_dirty());
    app.write_copy();
    wait(|| files::find_recovery(&app.config).is_some());
    let r = files::find_recovery(&app.config).unwrap();
    let copy = io::load(&r.copy).unwrap();
    let layers = |p: &std::path::Path| ve_paint::PaintDoc::load(p).unwrap().layers().count();
    assert_eq!((layers(&copy.textures[0].path), layers(&saved)), (2, 1), "the saved one is as it was");
    assert!(app.engine.paint(id).unwrap().is_dirty(), "still not saved");
    // Recovered and saved, it goes back to its place.
    app.recover(&r);
    app.save_to(&ctx, &dir.path().join("uno.montaje"));
    assert_eq!((app.editor.project().textures[0].path.clone(), layers(&saved)), (saved.clone(), 2));
}

#[test]
fn textures_of_closed_sessions_are_removed_when_nobody_needs_them() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("texturas").join(GONE.to_string());
    let json = dir.path().join("recuperacion").join("1.json");
    for d in [&old, &json.parent().unwrap().to_path_buf()] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(&json, "{}").unwrap();
    files::sweep(dir.path());
    assert!(old.exists());
    std::fs::remove_file(json).unwrap();
    files::sweep(dir.path());
    assert!(!old.exists());
}

#[test]
fn names_with_dots_get_our_extension() {
    let (mut app, dir, _) = app();
    let ctx = egui::Context::default();
    app.on_picked(&ctx, crate::picker::Purpose::SaveProject, vec![dir.path().join("viaje v1.2")]);
    let file = dir.path().join("viaje v1.2.montaje");
    assert!(file.exists() && app.files.path.as_ref() == Some(&file));
    // Somebody else's project with the name that was not written whole.
    let other = dir.path().join("otro.montaje");
    std::fs::write(&other, "algo").unwrap();
    app.on_picked(&ctx, crate::picker::Purpose::SaveProject, vec![dir.path().join("otro")]);
    assert!(matches!(&app.dialog, Some(Dialog::Overwrite(p)) if *p == other));
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "algo");
}

#[test]
fn found_files_forget_their_light_copies() {
    let (mut app, dir, m) = app();
    app.editor.amend(|p| {
        for x in &mut p.media {
            x.proxy = Some("/no/ligera.mp4".into());
        }
    });
    let inside = dir.path().join("fotos/2024");
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::write(inside.join("playa.mp4"), "x").unwrap();
    app.relink_in(&egui::Context::default(), dir.path().into());
    assert!(app.files.is_searching());
    wait(|| {
        app.take_search();
        !app.files.is_searching()
    });
    let p = app.editor.project();
    assert_eq!(
        (&p.media(m[0]).unwrap().path, &p.media(m[0]).unwrap().proxy),
        (&inside.join("playa.mp4"), &None)
    );
    assert!(p.media(m[1]).unwrap().proxy.is_some(), "this one is still missing");
    let other = dir.path().join("otra.mp4");
    app.on_picked(&egui::Context::default(), crate::picker::Purpose::Relink(m[1]), vec![other.clone()]);
    assert_eq!(
        (&app.editor.project().media(m[1]).unwrap().path, &app.editor.project().media(m[1]).unwrap().proxy),
        (&other, &None)
    );
}

#[test]
fn own_files_are_recognised() {
    let (mut app, dir, m) = app();
    let file = dir.path().join("playa.mp4");
    std::fs::write(&file, "x").unwrap();
    app.editor.amend(|p| p.media_mut(m[0]).unwrap().path = file.clone());
    let p = app.editor.project();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    assert!(files::is_own_media(p, &file) && files::is_own_media(p, &dir.path().join("sub/../playa.mp4")));
    assert!(!files::is_own_media(p, &dir.path().join("final.mp4")));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&file, dir.path().join("atajo.mp4")).unwrap();
        assert!(files::is_own_media(p, &dir.path().join("atajo.mp4")));
    }
}

/// Cmd+Q and the menu of a Mac do not close the window: they end the program, and with it what was not saved.
#[test]
fn quitting_from_the_system_with_changes_asks_first() {
    let (app, _dir, m) = app();
    let mut h = window(app, vec2(1280.0, 800.0));
    assert!(h.state().requests.may_quit(), "nothing to lose");
    h.state_mut().add(&Item::Media(vec![m[1]]));
    h.run_steps(2);
    assert!(!h.state().requests.may_quit());
    h.run_steps(2);
    assert!(matches!(h.state().dialog, Some(Dialog::Unsaved(After::Quit))));
}

/// A double click on a project in the Finder arrives like this, with the program open or starting.
#[test]
fn a_project_given_by_the_system_opens() {
    let (mut app, dir, m) = app();
    app.add(&Item::Media(vec![m[1]]));
    let path = dir.path().join("mi año.montaje");
    app.save_to(&egui::Context::default(), &path);
    app.proceed(&egui::Context::default(), After::New);
    app.requests.open(vec![path]);
    let mut h = window(app, vec2(1280.0, 800.0));
    assert_eq!(h.state().editor.project().name, "mi año");
    // With changes, it asks before leaving them.
    h.state_mut().dialog = None;
    h.state_mut().add(&Item::Media(vec![m[1]]));
    h.state().requests.open(vec![dir.path().join("otro.montaje")]);
    h.run_steps(2);
    assert!(matches!(h.state().dialog, Some(Dialog::Unsaved(After::Open(Some(_))))));
}

/// A Mac gives the names of its files with the accents apart.
#[cfg(target_os = "macos")]
#[test]
fn accents_of_the_system_arrive_in_one_piece() {
    let (mut app, dir, m) = app();
    let ctx = egui::Context::default();
    app.add(&Item::Media(vec![m[1]]));
    app.save_to(&ctx, &dir.path().join("mi a\u{f1}o.montaje"));
    app.take_files(&ctx, vec![dir.path().join("mi an\u{303}o.montaje")], None);
    assert!(
        app.settings.recent.iter().all(|p| p.ends_with("mi a\u{f1}o.montaje")),
        "{:?}",
        app.settings.recent
    );
    app.take_files(&ctx, vec![dir.path().join("cancio\u{301}n.wav")], None);
    assert!(app.importing[0].0.ends_with("canci\u{f3}n.wav"));
}

/// The same folder can be written in two ways: through a link, with other capitals, or with the accents apart. Copying a
/// texture over itself would empty it.
#[cfg(unix)]
#[test]
fn saving_through_another_name_of_the_folder_keeps_the_textures() {
    let (mut app, dir, _) = app();
    let ctx = egui::Context::default();
    let (real, link) = (dir.path().join("real"), dir.path().join("enlace"));
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let id = TextureId::new();
    let loose = app.new_texture_path(id);
    std::fs::create_dir_all(loose.parent().unwrap()).unwrap();
    ve_paint::PaintDoc::new(256).save(&loose).unwrap();
    app.edit("undo.place", |p| {
        p.textures.push(TextureItem { id, name: "Madera".into(), size: 256, path: loose.clone() })
    });
    app.save_to(&ctx, &real.join("uno.montaje"));
    app.save_to(&ctx, &link.join("uno.montaje"));
    let path = &app.editor.project().texture(id).unwrap().path;
    assert!(path.starts_with(&link));
    ve_paint::PaintDoc::load(path).unwrap();
}
