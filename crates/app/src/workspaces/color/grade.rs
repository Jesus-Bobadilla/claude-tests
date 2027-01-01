//! What a grade is: which effects of a clip belong to it, and how they are added, copied and taken away.
//!
//! The corrections the user makes by hand live in one effect of each kind in [`OWN`]. A ready-made look lives in effects of
//! its own that carry a mark, so choosing another look or changing its strength never touches the corrections.
use super::looks;
use ve_core::{effects::Category, *};

/// Kinds the panel edits, in the order they are applied.
pub const OWN: [&str; 5] = ["basic", "curves", "wheels", "hsl", "lut"];
/// Beginning of the hidden parameter that marks the effects of a look. Its value is the strength.
const MARK: &str = "look.";

/// Look an effect belongs to, with its strength.
pub fn mark(e: &Effect) -> Option<(&str, f32)> {
    e.params.iter().find_map(|(k, v)| match v {
        ParamValue::Float(a) => Some((k.strip_prefix(MARK)?, a.base)),
        _ => None,
    })
}
/// Whether an effect changes colours, whoever added it.
pub fn is_grade(e: &Effect) -> bool {
    mark(e).is_some() || e.def().is_some_and(|d| matches!(d.category, Category::Basic | Category::Color))
}
/// Whether there is something to compare, copy or clear.
pub fn has_grade(c: &Clip) -> bool {
    c.effects.iter().any(is_grade)
}
/// Clips whose colours people want to change: pictures, not texts nor plain colours.
pub fn is_picture(c: &Clip) -> bool {
    matches!(c.source, Source::Media(_) | Source::Scene(_) | Source::Sequence(_))
}

/// The user's own effect of a kind.
pub fn own<'a>(c: &'a Clip, kind: &str) -> Option<&'a Effect> {
    c.effects.iter().find(|e| e.kind == kind && mark(e).is_none())
}

/// Changes the user's effect of a kind, adding it where it belongs when there is none. An effect that would do nothing is
/// not added.
pub fn change(c: &mut Clip, kind: &str, f: impl FnOnce(&mut Effect)) {
    if let Some(e) = c.effects.iter_mut().find(|e| e.kind == kind && mark(e).is_none()) {
        f(e);
        e.enabled = true;
        return;
    }
    let Some(mut e) = Effect::new(kind) else { return };
    let neutral = e.params.clone();
    f(&mut e);
    if e.params == neutral {
        return;
    }
    let rank = |e: &Effect| {
        if mark(e).is_some() { OWN.len() } else { OWN.iter().position(|k| *k == e.kind).unwrap_or(OWN.len()) }
    };
    let mine = rank(&e);
    let at = c
        .effects
        .iter()
        .rposition(|x| is_grade(x) && rank(x) < mine)
        .map(|i| i + 1)
        .or_else(|| c.effects.iter().position(|x| is_grade(x) && rank(x) > mine))
        // The colour of the green screen has to be recognised before it changes.
        .unwrap_or_else(|| after_key(c));
    c.effects.insert(at, e);
}
fn after_key(c: &Clip) -> usize {
    c.effects.iter().rposition(|e| e.kind == "chroma_key").map_or(0, |i| i + 1)
}

/// Takes away the user's effect of a kind.
pub fn clear(c: &mut Clip, kind: &str) {
    c.effects.retain(|e| e.kind != kind || mark(e).is_some());
}

/// Look of a clip and its strength.
pub fn look(c: &Clip) -> Option<(String, f32)> {
    c.effects.iter().find_map(mark).map(|(n, s)| (n.to_owned(), s))
}
/// Gives a look to a clip in the place of the one it had. `None` leaves only the corrections.
pub fn set_look(c: &mut Clip, id: Option<&str>, strength: f32) {
    let at = c.effects.iter().position(|e| mark(e).is_some());
    c.effects.retain(|e| mark(e).is_none());
    let Some(id) = id else { return };
    let at = at.unwrap_or(c.effects.len()).min(c.effects.len());
    let new: Vec<Effect> = looks::effects(id, strength)
        .into_iter()
        .map(|mut e| {
            e.set(&format!("{MARK}{id}"), ParamValue::Float(strength.into()));
            e
        })
        .collect();
    c.effects.splice(at..at, new);
}

/// The grade of a clip, to be given to others.
pub fn copy(c: &Clip) -> Vec<Effect> {
    c.effects.iter().filter(|e| is_grade(e)).cloned().collect()
}
/// Replaces the grade of a clip. The rest of its effects stay.
pub fn paste(c: &mut Clip, grade: &[Effect]) {
    let at = c.effects.iter().position(is_grade).unwrap_or_else(|| after_key(c));
    c.effects.retain(|e| !is_grade(e));
    let at = at.min(c.effects.len());
    c.effects.splice(
        at..at,
        grade.iter().cloned().map(|mut e| {
            e.id = EffectId::new();
            e
        }),
    );
}
/// Gives the grade of a clip to every other picture of the timeline. Returns how many changed.
pub fn paste_to_all(s: &mut Sequence, from: ClipId) -> usize {
    let Some(g) = s.clip(from).map(copy) else { return 0 };
    let mut n = 0;
    for c in s
        .video
        .iter_mut()
        .filter(|t| !t.locked)
        .flat_map(|t| &mut t.clips)
        .filter(|c| c.id != from && is_picture(c))
    {
        paste(c, &g);
        n += 1;
    }
    n
}
/// Moves the grade of a clip to an adjustment layer over all the pictures and under the titles. Using it again changes the
/// same layer. Returns the layer.
pub fn to_layer(s: &mut Sequence, from: ClipId, name: &str) -> Option<ClipId> {
    let g = s.clip(from).map(copy).filter(|g| !g.is_empty())?;
    let end = s.duration();
    let old = s
        .video
        .iter()
        .filter(|t| !t.locked)
        .flat_map(|t| &t.clips)
        .find(|c| c.source == Source::Adjustment && c.name == name && c.id != from)
        .map(|c| c.id);
    let id = match old {
        Some(id) => id,
        None => {
            let top = s.video.iter().rposition(|t| t.clips.iter().any(is_picture)).map_or(0, |i| i + 1);
            let track = s.add_track(TrackKind::Video);
            for _ in top + 1..s.video.len() {
                s.move_track(track, false);
            }
            s.place(track, Clip::new(name, Source::Adjustment, Time::ZERO, end), ops::PlaceMode::Overwrite)
                .ok()?
        }
    };
    paste(s.clip_mut(id)?, &g);
    s.clip_mut(from)?.effects.retain(|e| !is_grade(e));
    Some(id)
}

/// The same effect without movement, as it is at `t`.
pub fn frozen(e: &Effect, t: Time) -> Effect {
    let mut e = e.clone();
    for v in e.params.values_mut() {
        match v {
            ParamValue::Float(a) => *a = a.at(t).into(),
            ParamValue::Color(a) => *a = a.at(t).into(),
            _ => {}
        }
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;
    fn clip() -> Clip {
        Clip::new("x", Source::Media(MediaId(1)), Time::ZERO, Time::from_secs(4.0))
    }
    fn kinds(c: &Clip) -> Vec<&str> {
        c.effects.iter().map(|e| e.kind.as_str()).collect()
    }
    fn expose(c: &mut Clip, v: f32) {
        change(c, "basic", |e| e.set("exposure", ParamValue::Float(v.into())));
    }

    #[test]
    fn effects_are_added_once_and_in_order() {
        let mut c = clip();
        c.effects.extend(["chroma_key", "blur"].map(|k| Effect::new(k).unwrap()));
        change(&mut c, "wheels", |e| e.set("midtones", ParamValue::Color([0.1, 0.0, 0.0, 0.0].into())));
        expose(&mut c, 1.0);
        expose(&mut c, 2.0);
        set_look(&mut c, Some("sepia"), 1.0);
        change(&mut c, "curves", |e| e.set("master", ParamValue::Curve(vec![[0.0, 0.1], [1.0, 1.0]])));
        assert_eq!(kinds(&c)[..5], ["chroma_key", "basic", "curves", "wheels", "blur"]);
        assert_eq!(own(&c, "basic").unwrap().float("exposure", Time::ZERO), 2.0);
    }
    #[test]
    fn leaving_a_slider_where_it_was_adds_nothing() {
        let mut c = clip();
        expose(&mut c, 0.0);
        assert!(c.effects.is_empty());
    }
    #[test]
    fn a_look_never_touches_the_corrections() {
        let mut c = clip();
        change(&mut c, "curves", |e| e.set("master", ParamValue::Curve(vec![[0.0, 0.1], [1.0, 1.0]])));
        let before = c.effects.clone();
        set_look(&mut c, Some("cinema"), 0.5);
        set_look(&mut c, Some("vivid"), 0.8);
        assert_eq!(look(&c), Some(("vivid".into(), 0.8)));
        assert_eq!(own(&c, "curves"), Some(&before[0]));
        clear(&mut c, "curves");
        assert!(look(&c).is_some() && own(&c, "curves").is_none());
        set_look(&mut c, None, 1.0);
        assert!(c.effects.is_empty());
    }
    #[test]
    fn pasting_replaces_only_the_colour() {
        let (mut a, mut b) = (clip(), clip());
        expose(&mut a, 1.0);
        set_look(&mut a, Some("sepia"), 1.0);
        b.effects.extend(["blur", "basic", "glow"].map(|k| Effect::new(k).unwrap()));
        paste(&mut b, &copy(&a));
        assert_eq!((kinds(&b)[0], kinds(&b)[1], *kinds(&b).last().unwrap()), ("blur", "basic", "glow"));
        assert_eq!(look(&b).unwrap().0, "sepia");
        assert!(b.effects.iter().all(|e| a.effects.iter().all(|x| x.id != e.id)));
        paste(&mut b, &[]);
        assert_eq!(kinds(&b), ["blur", "glow"]);
    }
    #[test]
    fn one_layer_for_everything_under_the_titles() {
        let mut s = Sequence::new("s", SequenceSettings::default());
        let (v1, v2) = (s.video[0].id, s.video[1].id);
        let mut c = clip();
        expose(&mut c, 1.0);
        let from = s.place(v1, c, ops::PlaceMode::Overwrite).unwrap();
        s.place(
            v2,
            Clip::new("t", Source::Text(TextSource::default()), Time::ZERO, Time::from_secs(2.0)),
            ops::PlaceMode::Overwrite,
        )
        .unwrap();
        let id = to_layer(&mut s, from, "todo").unwrap();
        assert_eq!(s.video.iter().position(|t| t.clips.iter().any(|c| c.id == id)), Some(1));
        assert!(!has_grade(s.clip(from).unwrap()) && has_grade(s.clip(id).unwrap()));
        assert_eq!(s.clip(id).unwrap().duration, s.duration());
        expose(s.clip_mut(from).unwrap(), 2.0);
        assert_eq!(to_layer(&mut s, from, "todo"), Some(id));
        assert_eq!(
            (s.video.len(), own(s.clip(id).unwrap(), "basic").unwrap().float("exposure", Time::ZERO)),
            (3, 2.0)
        );
        assert!(s.validate().is_ok());
        assert_eq!(to_layer(&mut s, from, "todo"), None, "nothing left to move");
    }
    #[test]
    fn to_all_skips_texts_and_locked_tracks() {
        let mut s = Sequence::new("s", SequenceSettings::default());
        let v1 = s.video[0].id;
        let mut a = clip();
        expose(&mut a, 1.0);
        let from = s.place(v1, a, ops::PlaceMode::Overwrite).unwrap();
        let mut b = clip();
        b.start = Time::from_secs(4.0);
        let b = s.place(v1, b, ops::PlaceMode::Overwrite).unwrap();
        let v2 = s.video[1].id;
        let locked = s.place(v2, clip(), ops::PlaceMode::Overwrite).unwrap();
        s.video[1].locked = true;
        assert_eq!(paste_to_all(&mut s, from), 1);
        assert!(has_grade(s.clip(b).unwrap()) && !has_grade(s.clip(locked).unwrap()));
    }
}
