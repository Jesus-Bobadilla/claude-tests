//! Folders and files: where things go, whether they exist, and how to open them.
use crate::{
    app::App,
    i18n::{t, tf},
};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use ve_export::{ExportSettings, Format};

/// Folder chosen, or the one of the project, or the one for videos.
pub(super) fn folder(app: &App) -> PathBuf {
    app.export
        .form
        .folder
        .clone()
        .or_else(|| {
            app.files
                .path
                .as_ref()
                .and_then(|p| p.parent())
                .filter(|d| !d.as_os_str().is_empty())
                .map(Into::into)
        })
        .unwrap_or_else(videos)
}
fn videos() -> PathBuf {
    let home = std::env::home_dir().unwrap_or_else(std::env::temp_dir);
    if cfg!(target_os = "macos") {
        return home.join("Movies");
    }
    let config =
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config"));
    std::fs::read_to_string(config.join("user-dirs.dirs"))
        .ok()
        .and_then(|s| user_dir(&s, "XDG_VIDEOS_DIR", &home))
        .filter(|d| d.is_dir())
        .unwrap_or(home)
}
/// Folder of the desktop, which has its name in the language of the system.
fn user_dir(text: &str, key: &str, home: &Path) -> Option<PathBuf> {
    let v =
        text.lines().find_map(|l| l.trim().strip_prefix(key)?.strip_prefix('='))?.trim().trim_matches('"');
    Some(match v.strip_prefix("$HOME") {
        Some(r) => home.join(r.trim_start_matches('/')),
        None => PathBuf::from(v),
    })
}
/// Path with `~` for the home folder.
pub(super) fn short(p: &Path) -> String {
    match std::env::home_dir().and_then(|h| p.strip_prefix(h).ok().map(Path::to_path_buf)) {
        Some(r) if r.as_os_str().is_empty() => "~".into(),
        Some(r) => format!("~/{}", r.display()),
        None => p.display().to_string(),
    }
}

/// Name without what file systems do not accept.
pub(super) fn clean(s: &str) -> String {
    let s: String =
        s.trim().chars().map(|c| if "/\\:*?\"<>|".contains(c) || c.is_control() { '-' } else { c }).collect();
    let s = s.trim_start_matches('.').trim();
    // Room for the extension and for the name while it is being written: systems stop at 255 bytes.
    let end = s.char_indices().map(|(i, c)| i + c.len_utf8()).take_while(|i| *i <= 200).last().unwrap_or(0);
    if end == 0 { t("export.untitled").into() } else { s[..end].into() }
}
/// Whether exporting would replace something, be it on disk or waiting in the queue.
pub(super) fn taken(app: &App, s: &ExportSettings) -> bool {
    being_made(app, s)
        || if s.format == Format::PngSequence {
            s.path.parent().and_then(|d| d.read_dir().ok()).is_some_and(|mut d| d.next().is_some())
        } else {
            s.path.exists()
        }
}
/// Whether that same file is waiting or being written.
pub(super) fn being_made(app: &App, s: &ExportSettings) -> bool {
    app.export
        .queue
        .as_ref()
        .is_some_and(|q| q.jobs().iter().any(|j| !j.state.is_over() && j.settings.path == s.path))
}
/// First of `name.mp4`, `name 2.mp4`, `name 3.mp4`... that is free.
pub(super) fn free(p: &Path, taken: impl Fn(&Path) -> bool) -> PathBuf {
    if !taken(p) {
        return p.into();
    }
    let (stem, ext) = (
        p.file_stem().unwrap_or_default().to_string_lossy(),
        p.extension().unwrap_or_default().to_string_lossy(),
    );
    (2..10_000)
        .map(|n| p.with_file_name(format!("{stem} {n}.{ext}")))
        .find(|x| !taken(x))
        .unwrap_or_else(|| p.into())
}

/// The same export under a name that is free.
pub(super) fn renamed(app: &App, s: &ExportSettings) -> ExportSettings {
    let at = |p: &Path| ExportSettings {
        path: if s.format == Format::PngSequence { in_folder(p) } else { p.to_path_buf() },
        ..s.clone()
    };
    let own = if s.format == Format::PngSequence {
        s.path
            .parent()
            .map(|d| d.as_os_str().to_owned())
            .map(|mut d| {
                d.push(".png");
                d.into()
            })
            .unwrap_or_else(|| s.path.clone())
    } else {
        s.path.clone()
    };
    at(&free(&own, |p| taken(app, &at(p))))
}
/// `dir/name.png` as `dir/name/name.png`: hundreds of pictures need a folder of their own.
pub(super) fn in_folder(p: &Path) -> PathBuf {
    p.with_extension("").join(p.file_name().unwrap_or_default())
}

/// Opens a file with the program of the system for it.
pub(super) fn open(app: &mut App, p: &Path) {
    let mut c = Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" });
    c.arg(p);
    run(app, c, p);
}
/// Opens the folder of a file, with the file selected where the system can.
pub(super) fn reveal(app: &mut App, p: &Path) {
    if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg("-R").arg(p);
        run(app, c, p);
    } else if let Some(d) = p.parent() {
        open(app, d);
    }
}
fn run(app: &mut App, mut c: Command, p: &Path) {
    if !p.exists() {
        app.toasts.error(tf("export.gone", &[("name", &p.display().to_string())]));
        return;
    }
    match c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        // Somebody has to wait for it, or it stays as a zombie.
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => app.toasts.error(tf("export.open_failed", &[("error", &e.to_string())])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_that_any_system_accepts() {
        assert_eq!([clean(" a/b:c? "), clean(".oculto"), clean("día 1.5")], ["a-b-c-", "oculto", "día 1.5"]);
        assert!(!clean("  ").is_empty() && clean(&"ñ".repeat(300)).len() <= 200);
    }
    #[test]
    fn a_free_name_counts_up() {
        let used = [Path::new("/v/a.mp4"), Path::new("/v/a 2.mp4")];
        assert_eq!(free(Path::new("/v/a.mp4"), |p| used.contains(&p)), Path::new("/v/a 3.mp4"));
        assert_eq!(free(Path::new("/v/b.mp4"), |p| used.contains(&p)), Path::new("/v/b.mp4"));
        assert_eq!(in_folder(Path::new("/v/día 1.5 2.png")), Path::new("/v/día 1.5 2/día 1.5 2.png"));
    }
    #[test]
    fn folders_of_the_desktop() {
        let s = "# x\nXDG_MUSIC_DIR=\"$HOME/Música\"\nXDG_VIDEOS_DIR=\"$HOME/Vídeos\"\n";
        assert_eq!(user_dir(s, "XDG_VIDEOS_DIR", Path::new("/home/a")), Some("/home/a/Vídeos".into()));
        assert_eq!(user_dir("", "XDG_VIDEOS_DIR", Path::new("/")), None);
    }
}
