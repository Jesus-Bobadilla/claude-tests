//! Project for trying the interface without files: run with `MONTAJE_DEMO=1`.
use crate::{
    i18n::t,
    library::{Element, Item, clip_for},
};
use ve_core::{ops::PlaceMode, *};

/// A short edit with a bit of everything.
pub fn project() -> Project {
    let mut p = crate::app::new_project();
    p.name = t("demo.name").into();
    let s = |v: f64| Time::from_secs(v);
    let (v, a) = (p.seq().video[0].id, p.seq().audio[0].id);
    let mut add = |name: &str, kind, secs: f64, sound| {
        let m = MediaItem {
            id: MediaId::new(),
            name: name.into(),
            path: format!("/demo/{name}").into(),
            kind,
            proxy: None,
            info: MediaInfo {
                duration: s(secs),
                width: 1920,
                height: 1080,
                has_video: kind == MediaKind::Video,
                has_audio: sound,
                sample_rate: 48_000,
                channels: 2,
                ..Default::default()
            },
        };
        p.media.push(m.clone());
        m
    };
    let list = [
        add("playa.mp4", MediaKind::Video, 14.0, true),
        add("montaña.mp4", MediaKind::Video, 22.0, true),
        add("ciudad de noche.mp4", MediaKind::Video, 9.0, true),
    ];
    let song = add("canción.mp3", MediaKind::Audio, 95.0, true);
    add("logo.png", MediaKind::Image, 0.0, false);
    let clip = |m: &MediaItem, at: f64, len: f64| {
        let mut c = Clip::new(m.name.clone(), Source::Media(m.id), s(at), s(len));
        c.source_len = Some(m.info.duration);
        c
    };
    let text = |p: &mut Project, i, at: f64, len: f64| {
        clip_for(p, &Item::Text(i), s(at)).map(|mut c| {
            c.duration = s(len);
            c
        })
    };
    let title = text(&mut p, 0, 0.8, 3.4);
    let lower = text(&mut p, 6, 7.0, 4.0);
    let warm = clip_for(&mut p, &Item::Element(Element::Adjustment), s(12.0));
    let q = p.seq_mut();
    let (up, music) = (q.video[1].id, q.audio[1].id);
    let mut at = 0.0;
    for (i, (m, len)) in list.iter().zip([6.0, 8.0, 5.0]).enumerate() {
        let link = Some(LinkId::new());
        let (mut x, mut y) = (clip(m, at, len), clip(m, at, len));
        (x.link, y.link) = (link, link);
        if i == 1 {
            x.transition_in = Some(Transition { kind: TransitionKind::Dissolve, duration: s(0.8) });
            x.effects.extend(Effect::new("basic"));
            x.transform.scale = Animated::from(glam::Vec2::ONE)
                .with_key(s(1.0), glam::Vec2::ONE, anim::Interp::Smooth)
                .with_key(s(5.0), glam::Vec2::splat(1.25), anim::Interp::Smooth);
        }
        for (t, c) in [(v, x), (a, y)] {
            let _ = q.place(t, c, PlaceMode::Overwrite);
        }
        at += len;
    }
    let mut m = clip(&song, 0.0, 19.0);
    (m.audio.fade_in, m.audio.fade_out) = (s(1.0), s(2.5));
    m.audio.volume_db = (-9.0).into();
    let _ = q.place(music, m, PlaceMode::Overwrite);
    for c in [title, lower, warm].into_iter().flatten() {
        let _ = q.place(up, c, PlaceMode::Overwrite);
    }
    q.markers.push(Marker {
        id: MarkerId::new(),
        t: s(6.0),
        name: t("demo.marker").into(),
        color: [1.0, 0.78, 0.3],
    });
    p
}
