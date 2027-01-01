//! What a brush leaves on the surface.
use glam::Vec4;
use serde::{Deserialize, Serialize};

/// Property of the surface that layers can paint.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Channel {
    Color,
    Roughness,
    Metallic,
    /// 0.5 is the flat surface, 1 sticks out, 0 is carved.
    Height,
    Emission,
}
impl Channel {
    pub const ALL: [Channel; 5] =
        [Self::Color, Self::Roughness, Self::Metallic, Self::Height, Self::Emission];
    pub(crate) fn comps(self) -> usize {
        match self {
            Self::Color | Self::Emission => 4,
            _ => 2,
        }
    }
    /// Name for the interface.
    pub fn label(self) -> &'static str {
        match self {
            Self::Color => "Color",
            Self::Roughness => "Rugosidad",
            Self::Metallic => "Metal",
            Self::Height => "Relieve",
            Self::Emission => "Brillo propio",
        }
    }
}

/// Set of channels.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Channels(u8);
impl Channels {
    pub const NONE: Self = Self(0);
    pub const ALL: Self = Self(31);
    pub const fn only(c: Channel) -> Self {
        Self(1 << c as u8)
    }
    pub const fn with(self, c: Channel) -> Self {
        Self(self.0 | 1 << c as u8)
    }
    pub const fn without(self, c: Channel) -> Self {
        Self(self.0 & !(1 << c as u8))
    }
    pub const fn union(self, o: Self) -> Self {
        Self(self.0 | o.0)
    }
    pub const fn has(self, c: Channel) -> bool {
        self.0 >> c as u8 & 1 == 1
    }
    pub fn iter(self) -> impl Iterator<Item = Channel> {
        Channel::ALL.into_iter().filter(move |c| self.has(*c))
    }
}
impl Default for Channels {
    fn default() -> Self {
        Self::ALL
    }
}

/// Values for each channel, all 0..1. `None` leaves that channel as it was.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PaintMaterial {
    /// sRGB, straight alpha.
    pub color: Option<[f32; 4]>,
    pub roughness: Option<f32>,
    pub metallic: Option<f32>,
    /// 0.5 is the flat surface, 1 sticks out, 0 is carved.
    pub height: Option<f32>,
    /// sRGB. The strength belongs to the material of the scene.
    pub emission: Option<[f32; 3]>,
}
impl PaintMaterial {
    /// Only colour.
    pub fn color(c: [f32; 4]) -> Self {
        Self { color: Some(c), ..Self::default() }
    }
    /// The surface where nothing was painted: white, so that the scene material shows through, half rough and flat.
    pub const BLANK: Self = Self {
        color: Some([1.0; 4]),
        roughness: Some(0.5),
        metallic: Some(0.0),
        height: Some(0.5),
        emission: Some([0.0; 3]),
    };
    pub fn channels(&self) -> Channels {
        Channel::ALL.into_iter().filter(|c| self.source(*c).is_some()).fold(Channels::NONE, Channels::with)
    }
    /// Premultiplied value, ready to blend.
    pub(crate) fn source(&self, ch: Channel) -> Option<Vec4> {
        let one = |v: f32| Vec4::new(v, v, v, 1.0);
        let v = match ch {
            Channel::Color => {
                let c = Vec4::from(self.color?);
                (c * Vec4::new(1.0, 1.0, 1.0, 0.0) + Vec4::W).clamp(Vec4::ZERO, Vec4::ONE)
                    * c.w.clamp(0.0, 1.0)
            }
            Channel::Roughness => one(self.roughness?),
            Channel::Metallic => one(self.metallic?),
            Channel::Height => one(self.height?),
            Channel::Emission => {
                let [r, g, b] = self.emission?;
                Vec4::new(r, g, b, 1.0)
            }
        };
        Some(if v.is_finite() { v.clamp(Vec4::ZERO, Vec4::ONE) } else { Vec4::ZERO })
    }
    /// Values missing here are taken from `o`.
    pub(crate) fn or(self, o: Self) -> Self {
        Self {
            color: self.color.or(o.color),
            roughness: self.roughness.or(o.roughness),
            metallic: self.metallic.or(o.metallic),
            height: self.height.or(o.height),
            emission: self.emission.or(o.emission),
        }
    }
}
/// Blend between two premultiplied sources; a missing one counts as transparent, so the other fades out.
pub(crate) fn mix(a: Option<Vec4>, b: Option<Vec4>, t: f32) -> Vec4 {
    a.unwrap_or(Vec4::ZERO).lerp(b.unwrap_or(Vec4::ZERO), t)
}
