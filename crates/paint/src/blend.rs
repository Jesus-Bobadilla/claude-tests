//! Blend formulas and alpha compositing on premultiplied, sRGB encoded values.
use glam::Vec4;
use ve_core::BlendMode;

/// The blend formula for one value, both straight (not premultiplied) and 0..1. W3C definitions.
pub fn blend_channel(mode: BlendMode, below: f32, above: f32) -> f32 {
    let (b, s) = (below, above);
    match mode {
        BlendMode::Normal => s,
        BlendMode::Multiply => b * s,
        BlendMode::Screen => b + s - b * s,
        BlendMode::Overlay => {
            if b <= 0.5 {
                2.0 * b * s
            } else {
                1.0 - 2.0 * (1.0 - b) * (1.0 - s)
            }
        }
        BlendMode::SoftLight => {
            if s <= 0.5 {
                b - (1.0 - 2.0 * s) * b * (1.0 - b)
            } else {
                let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
                b + (2.0 * s - 1.0) * (d - b)
            }
        }
        BlendMode::Add => (b + s).min(1.0),
        BlendMode::Subtract => (b - s).max(0.0),
        BlendMode::Darken => b.min(s),
        BlendMode::Lighten => b.max(s),
        BlendMode::Difference => (b - s).abs(),
        BlendMode::ColorDodge => {
            if b <= 0.0 {
                0.0
            } else if s >= 1.0 {
                1.0
            } else {
                (b / (1.0 - s)).min(1.0)
            }
        }
        BlendMode::ColorBurn => {
            if b >= 1.0 {
                1.0
            } else if s <= 0.0 {
                0.0
            } else {
                1.0 - ((1.0 - b) / s).min(1.0)
            }
        }
    }
}

/// Straight colours of both, blended, with `w` = 1.
#[inline(always)]
fn mixed(mode: BlendMode, b: Vec4, s: Vec4) -> Vec4 {
    let (cb, cs) = (b / b.w, s / s.w);
    Vec4::new(
        blend_channel(mode, cb.x, cs.x),
        blend_channel(mode, cb.y, cs.y),
        blend_channel(mode, cb.z, cs.z),
        1.0,
    )
}

/// `s` over `b`.
#[inline(always)]
pub(crate) fn over(mode: BlendMode, b: Vec4, s: Vec4) -> Vec4 {
    if mode == BlendMode::Normal {
        return s + b * (1.0 - s.w);
    }
    if s.w <= 0.0 {
        return b;
    }
    if b.w <= 0.0 {
        return s;
    }
    s * (1.0 - b.w) + b * (1.0 - s.w) + mixed(mode, b, s) * (s.w * b.w)
}

/// `s` painted only where `b` is: the alpha of `b` does not change.
#[inline(always)]
pub(crate) fn atop(mode: BlendMode, b: Vec4, s: Vec4) -> Vec4 {
    if s.w <= 0.0 || b.w <= 0.0 {
        return b;
    }
    let m = if mode == BlendMode::Normal { s / s.w } else { mixed(mode, b, s) };
    b * (1.0 - s.w) + m * (s.w * b.w)
}
