//! Sounds ready to use: chains of effects with a plain name.
use super::desk::is_duck;
use crate::theme::icon;
use ve_core::{Effect, ParamValue};

type Settings = &'static [(&'static str, f32)];

/// A chain of effects with a name. Texts are `audio.preset.<id>` and `audio.preset.<id>.hint`.
pub struct Preset {
    pub id: &'static str,
    pub icon: &'static str,
    chain: &'static [(&'static str, Settings)],
}

/// For clips, tracks and groups.
pub const VOICES: &[Preset] = &[
    Preset {
        id: "clear_voice",
        icon: icon::MICROPHONE,
        chain: &[
            (
                "eq",
                &[
                    ("low_cut", 85.0),
                    ("mid1_freq", 300.0),
                    ("mid1_gain", -3.0),
                    ("mid1_q", 1.0),
                    ("mid2_freq", 3500.0),
                    ("mid2_gain", 3.5),
                    ("mid2_q", 0.8),
                    ("high_freq", 9000.0),
                    ("high_gain", 2.0),
                ],
            ),
            (
                "compressor",
                &[("threshold", -22.0), ("ratio", 2.5), ("attack", 8.0), ("release", 140.0), ("makeup", 3.0)],
            ),
        ],
    },
    Preset {
        id: "podcast",
        icon: icon::MICROPHONE_STAGE,
        chain: &[
            (
                "eq",
                &[
                    ("low_cut", 65.0),
                    ("low_freq", 140.0),
                    ("low_gain", 2.5),
                    ("mid1_freq", 380.0),
                    ("mid1_gain", -3.5),
                    ("mid2_freq", 4200.0),
                    ("mid2_gain", 2.5),
                    ("mid2_q", 0.8),
                ],
            ),
            (
                "compressor",
                &[("threshold", -26.0), ("ratio", 4.0), ("attack", 5.0), ("release", 110.0), ("makeup", 6.0)],
            ),
            ("limiter", &[("ceiling", -1.5)]),
        ],
    },
    Preset {
        id: "quiet_room",
        icon: icon::BROOM,
        chain: &[
            ("eq", &[("low_cut", 100.0), ("high_cut", 14000.0)]),
            (
                "gate",
                &[
                    ("threshold", -42.0),
                    ("attack", 3.0),
                    ("hold", 140.0),
                    ("release", 220.0),
                    ("range", -24.0),
                ],
            ),
        ],
    },
    Preset {
        id: "background",
        icon: icon::MUSIC_NOTES,
        chain: &[
            (
                "eq",
                &[
                    ("low_cut", 40.0),
                    ("mid1_freq", 900.0),
                    ("mid1_gain", -4.0),
                    ("mid1_q", 0.6),
                    ("mid2_freq", 2800.0),
                    ("mid2_gain", -7.0),
                    ("mid2_q", 0.6),
                    ("high_gain", -2.0),
                ],
            ),
            (
                "compressor",
                &[("threshold", -28.0), ("ratio", 3.0), ("attack", 25.0), ("release", 300.0), ("knee", 12.0)],
            ),
        ],
    },
    Preset {
        id: "bass",
        icon: icon::SPEAKER_HIFI,
        chain: &[
            ("eq", &[("low_freq", 110.0), ("low_gain", 7.0), ("mid1_freq", 350.0), ("mid1_gain", -2.0)]),
            ("limiter", &[("ceiling", -1.0)]),
        ],
    },
    Preset {
        id: "deep",
        icon: icon::USER_SOUND,
        chain: &[("pitch", &[("semitones", -4.0)]), ("eq", &[("low_freq", 130.0), ("low_gain", 3.0)])],
    },
    Preset {
        id: "room",
        icon: icon::HOUSE_LINE,
        chain: &[("reverb", &[("size", 0.5), ("damping", 0.5), ("predelay", 8.0), ("mix", 0.25)])],
    },
    Preset {
        id: "cathedral",
        icon: icon::CHURCH,
        chain: &[("reverb", &[("size", 0.95), ("damping", 0.25), ("predelay", 40.0), ("mix", 0.45)])],
    },
    Preset {
        id: "mountain",
        icon: icon::MOUNTAINS,
        chain: &[
            ("delay", &[("time", 480.0), ("feedback", 0.5), ("tone", 0.35), ("mix", 0.4)]),
            ("reverb", &[("size", 0.8), ("mix", 0.12)]),
        ],
    },
    Preset {
        id: "phone",
        icon: icon::PHONE,
        chain: &[
            (
                "eq",
                &[
                    ("low_cut", 420.0),
                    ("mid2_freq", 1800.0),
                    ("mid2_gain", 7.0),
                    ("mid2_q", 0.9),
                    ("high_cut", 3200.0),
                ],
            ),
            (
                "compressor",
                &[("threshold", -30.0), ("ratio", 8.0), ("attack", 2.0), ("release", 60.0), ("makeup", 7.0)],
            ),
        ],
    },
    Preset {
        id: "radio",
        icon: icon::RADIO,
        chain: &[
            (
                "eq",
                &[
                    ("low_cut", 260.0),
                    ("mid1_freq", 900.0),
                    ("mid1_gain", 5.0),
                    ("mid1_q", 0.7),
                    ("high_cut", 4800.0),
                ],
            ),
            (
                "compressor",
                &[("threshold", -26.0), ("ratio", 5.0), ("attack", 4.0), ("release", 90.0), ("makeup", 5.0)],
            ),
        ],
    },
    Preset { id: "cartoon", icon: icon::SMILEY_STICKER, chain: &[("pitch", &[("semitones", 7.0)])] },
];
/// For the final mix.
pub const MASTER: &[Preset] = &[
    Preset { id: "protect", icon: icon::CHECK_CIRCLE, chain: &[("limiter", &[("ceiling", -1.0)])] },
    Preset {
        id: "punch",
        icon: icon::BARBELL,
        chain: &[
            ("eq", &[("low_freq", 90.0), ("low_gain", 1.5), ("high_freq", 9000.0), ("high_gain", 1.5)]),
            (
                "compressor",
                &[
                    ("threshold", -20.0),
                    ("ratio", 2.0),
                    ("attack", 25.0),
                    ("release", 180.0),
                    ("makeup", 3.0),
                ],
            ),
            ("limiter", &[("ceiling", -1.0), ("gain", 2.0)]),
        ],
    },
    Preset {
        id: "bright",
        icon: icon::SPARKLE,
        chain: &[
            ("eq", &[("mid1_freq", 300.0), ("mid1_gain", -1.5), ("high_freq", 7500.0), ("high_gain", 4.0)]),
            ("limiter", &[("ceiling", -1.0)]),
        ],
    },
];

impl Preset {
    /// New effects with these settings.
    pub fn build(&self) -> Vec<Effect> {
        self.chain
            .iter()
            .filter_map(|(k, s)| Some(s.iter().fold(Effect::new(k)?, |e, (p, v)| e.with(p, *v))))
            .collect()
    }
    /// Whether a chain is this one, untouched.
    pub fn is(&self, chain: &[Effect]) -> bool {
        let mut now = chain.iter().filter(|e| !is_duck(e));
        let same = self.build().iter().all(|b| {
            now.next().is_some_and(|e| {
                e.kind == b.kind
                    && e.enabled
                    && b.params.iter().all(|(k, v)| e.params.get(k).is_none_or(|x| x == v))
            })
        });
        same && now.next().is_none()
    }
    /// Takes the place of the effects there were. What lowers the music when somebody speaks stays.
    pub fn put(&self, chain: &mut Vec<Effect>) {
        clear(chain);
        chain.splice(0..0, self.build());
    }
}
/// Without effects, except what lowers the music when somebody speaks.
pub fn clear(chain: &mut Vec<Effect>) {
    chain.retain(is_duck);
}

/// Effect with a track to listen to.
pub fn duck(voice: ve_core::TrackId, ratio: f32) -> Option<Effect> {
    let mut e = Effect::new("compressor")?
        .with("threshold", super::assist::DUCK_FROM)
        .with("ratio", ratio)
        .with("attack", 60.0)
        .with("release", 650.0)
        .with("knee", 8.0);
    e.set("sidechain", ParamValue::Track(Some(voice)));
    Some(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ve_core::{TrackId, effects::ParamKind};
    #[test]
    fn presets_use_real_parameters_inside_their_limits() {
        for p in VOICES.iter().chain(MASTER) {
            assert_eq!(p.build().len(), p.chain.len(), "{}", p.id);
            for (kind, set) in p.chain {
                let d = ve_core::effects::def(kind).unwrap();
                for (n, v) in *set {
                    let Some(ParamKind::Float { min, max, .. }) =
                        d.params.iter().find(|x| x.id == *n).map(|x| &x.kind)
                    else {
                        panic!("{}: {kind}.{n}", p.id)
                    };
                    assert!((*min..=*max).contains(v), "{}: {kind}.{n}", p.id);
                }
            }
            for k in ["", ".hint"] {
                assert!(crate::i18n::has(&format!("audio.preset.{}{k}", p.id)), "{}{k}", p.id);
            }
        }
    }
    #[test]
    fn a_preset_is_recognised_and_respects_the_ducking() {
        let voice = TrackId::new();
        let mut chain = vec![Effect::new("delay").unwrap(), duck(voice, 2.0).unwrap()];
        VOICES[0].put(&mut chain);
        assert!(VOICES[0].is(&chain) && !VOICES[1].is(&chain));
        assert_eq!(chain.last().unwrap().track("sidechain"), Some(voice));
        chain[0] = chain[0].clone().with("low_cut", 300.0);
        assert!(!VOICES[0].is(&chain));
        clear(&mut chain);
        assert_eq!(chain.len(), 1);
        assert!(VOICES.iter().all(|p| !p.is(&chain)));
    }
}
