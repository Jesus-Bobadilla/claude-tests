//! Every text that the program uses exists in Spanish.
use crate::{i18n::has, shortcuts::Command};
use std::{collections::BTreeSet, path::Path};
use ve_core::{BlendMode, TextAnimation, TransitionKind, effects, effects::ParamKind};

fn sources(dir: &Path, out: &mut String) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            if !p.ends_with("tests") {
                sources(&p, out);
            }
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push_str(&std::fs::read_to_string(&p).unwrap());
        }
    }
}

/// Literals that look like a key: words joined by dots, starting with the name of a known group.
fn keys(src: &str) -> BTreeSet<String> {
    let groups: BTreeSet<&str> = crate::i18n::keys().filter_map(|k| k.split('.').next()).collect();
    src.split('"')
        .filter(|s| {
            let mut parts = s.split('.');
            parts.next().is_some_and(|g| groups.contains(g))
                && s.contains('.')
                && !s.ends_with('.')
                && s.chars().all(|c| c.is_ascii_alphanumeric() || "._".contains(c))
        })
        .filter(|s| !["json", "png", "mp4", "mp3", "wgsl"].iter().any(|e| s.ends_with(&format!(".{e}"))))
        .map(Into::into)
        .collect()
}

#[test]
fn every_key_in_the_code_has_a_text() {
    let mut src = String::new();
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut src);
    let used = keys(&src);
    assert!(used.len() > 300, "{}", used.len());
    // The 3D tab writes its keys without the first word.
    let missing: Vec<_> = used.iter().filter(|k| !has(k) && !has(&format!("scene3d.{k}"))).collect();
    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
fn names_made_by_the_program_exist() {
    let mut want: Vec<String> = Command::ALL.iter().map(|c| format!("cmd.{}", c.id())).collect();
    for d in effects::registry() {
        want.push(format!("fx.{}", d.id));
        want.extend(d.params.iter().map(|p| format!("fx.{}.{}", d.id, p.id)));
        assert!(
            d.params.iter().all(|p| !matches!(p.kind, ParamKind::Float { min, max, .. } if min >= max)),
            "{}",
            d.id
        );
    }
    want.extend(TransitionKind::ALL.iter().map(|k| format!("transition.{k:?}")));
    want.extend(BlendMode::ALL.iter().map(|k| format!("blend.{k:?}")));
    want.extend(TextAnimation::ALL.iter().map(|k| format!("anim.{k:?}")));
    let missing: Vec<_> = want.iter().filter(|k| !has(k)).collect();
    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
fn no_text_is_empty_or_repeated_as_its_key() {
    for k in crate::i18n::keys() {
        let v = crate::i18n::t(k);
        assert!(!v.trim().is_empty() && v != k, "{k}");
    }
}
