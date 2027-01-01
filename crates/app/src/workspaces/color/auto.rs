//! Measures a picture and says which corrections would make it look right.
use ve_core::{Effect, ParamValue, Time};
use ve_gpu::{linear_to_srgb, srgb_to_linear};

/// Values for the basic correction.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Fix {
    pub exposure: f32,
    pub contrast: f32,
    pub temperature: f32,
    pub tint: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub blacks: f32,
    pub vibrance: f32,
}
impl Fix {
    /// Writes the values in an effect of kind `basic`. What it does not decide stays as it was.
    pub fn apply(&self, e: &mut Effect, t: Time) {
        for (n, v) in [
            ("exposure", self.exposure),
            ("contrast", self.contrast),
            ("temperature", self.temperature),
            ("tint", self.tint),
            ("highlights", self.highlights),
            ("shadows", self.shadows),
            ("blacks", self.blacks),
            ("vibrance", self.vibrance),
        ] {
            let v = (v * 100.0).round() / 100.0;
            match e.params.get_mut(n) {
                Some(ParamValue::Float(a)) => a.set_at(t, v),
                _ => e.set(n, ParamValue::Float(v.into())),
            }
        }
    }
    /// The picture is already fine.
    pub fn is_small(&self) -> bool {
        self.exposure.abs() < 0.08
            && [self.contrast, self.temperature, self.tint, self.highlights, self.shadows, self.blacks]
                .iter()
                .all(|v| v.abs() < 0.05)
    }
}

/// Corrections for a picture in sRGB, `rgba`. They are moderate on purpose: a night must still look like a night.
pub fn fix(rgba: &[u8]) -> Fix {
    let mut f = Fix::default();
    let lin: Vec<f32> = (0..256).map(|i| srgb_to_linear(i as f32 / 255.0)).collect();
    let (mut light, mut grey, mut greys, mut color) = (vec![], [0f64; 3], 0usize, 0.0f32);
    for p in rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 127) {
        let c = [lin[p[0] as usize], lin[p[1] as usize], lin[p[2] as usize]];
        light.push(0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]);
        let (hi, lo) = (p[0].max(p[1]).max(p[2]) as f32, p[0].min(p[1]).min(p[2]) as f32);
        let sat = (hi - lo) / hi.max(1.0);
        color += sat;
        // Things that could be grey under white light. Very dark and burnt ones say nothing.
        if sat < 0.35 && (30.0..245.0).contains(&hi) {
            greys += 1;
            for i in 0..3 {
                grey[i] += c[i] as f64;
            }
        }
    }
    if light.len() < 16 {
        return f;
    }
    let n = light.len();
    light.sort_unstable_by(f32::total_cmp);
    let level = |k: f32| light[((n - 1) as f32 * k) as usize];

    if greys * 20 > n {
        let [r, g, b] = grey.map(|v| (v / greys as f64).max(1e-5).ln() as f32);
        // How much each control moves ln(red / blue) and ln(green / √(red · blue)) of a grey.
        let warm = (b - r) / 0.96;
        let green = (r + b) * 0.5 - g;
        let few = (greys as f32 / n as f32 * 3.0).min(1.0) * 0.7;
        f.temperature = (warm * few).clamp(-0.5, 0.5);
        f.tint = ((0.115 * warm - green) / 0.39 * few).clamp(-0.4, 0.4);
    }

    let (black, mid, white) = (level(0.01), level(0.5), level(0.99));
    if white < 0.002 {
        return Fix::default();
    }
    // The brightest part close to white, as long as the middle does not get too bright. When it is already there, only a
    // picture that is bright as a whole gets darker: a white dot is no reason.
    let to_white = (srgb_to_linear(0.95) / white).log2();
    let to_mid = (srgb_to_linear(0.52) / mid.max(1e-4)).log2();
    f.exposure = if to_white > 0.0 {
        to_white.min(to_mid.max(0.0)).min(1.5) * 0.8
    } else {
        (to_mid * 0.5).clamp(-0.5, 0.0)
    };
    let gain = f.exposure.exp2();
    let [black, mid] = [black, mid].map(|v| linear_to_srgb((v * gain).min(1.0)));
    if mid < 0.4 {
        f.shadows = ((0.42 - mid) * 1.3).min(0.4);
    }
    if mid > 0.62 {
        f.highlights = -((mid - 0.58) * 1.3).min(0.5);
    }
    if black > 0.03 {
        f.blacks = -((black - 0.02) / (0.15 * (1.0 - black).powi(3)) * 0.8).min(0.8);
    }
    let spread = [0.1, 0.9].map(|k| linear_to_srgb((level(k) * gain).min(1.0)));
    f.contrast = ((0.5 - (spread[1] - spread[0])) * 0.5).clamp(0.0, 0.25);
    f.vibrance = ((0.3 - color / n as f32) * 0.8).clamp(0.0, 0.2);
    f
}

#[cfg(test)]
mod tests {
    use super::{
        super::looks::{Studio, still},
        *,
    };
    use ve_gpu::Gpu;
    fn picture(f: impl Fn(f32, f32) -> [f32; 3]) -> Vec<u8> {
        (0..64 * 36)
            .flat_map(|i| {
                let c = f((i % 64) as f32 / 63.0, (i / 64) as f32 / 35.0);
                [c[0], c[1], c[2], 1.0].map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8)
            })
            .collect()
    }
    fn corrected(px: Vec<u8>) -> (Fix, Vec<u8>) {
        let gpu = Gpu::headless().unwrap();
        let fix = fix(&px);
        let mut e = Effect::new("basic").unwrap();
        fix.apply(&mut e, Time::ZERO);
        (fix, Studio::new(&gpu).with(&gpu, &still(px, 64, 36), (1920, 1080), vec![e]).unwrap())
    }
    fn mean(px: &[u8]) -> [f32; 3] {
        let mut m = [0.0; 3];
        for p in px.as_chunks::<4>().0 {
            for i in 0..3 {
                m[i] += p[i] as f32;
            }
        }
        m.map(|v| v / (px.len() / 4) as f32)
    }

    #[test]
    fn a_good_picture_is_left_alone() {
        let f = fix(&picture(|x, _| [x; 3]));
        assert!(f.is_small(), "{f:?}");
    }
    #[test]
    fn a_dark_picture_gets_light() {
        let px = picture(|x, _| [x * 0.45; 3]);
        let before = mean(&px)[1];
        let (f, out) = corrected(px);
        assert!(f.exposure > 0.5 && mean(&out)[1] > before * 1.4, "{f:?}");
        assert!(out.as_chunks::<4>().0.iter().filter(|p| p[0] == 255).count() < 40, "nothing burns");
    }
    #[test]
    fn a_colour_cast_goes_away() {
        for tint in [[1.0, 0.92, 0.78], [0.8, 0.93, 1.0], [0.9, 1.0, 0.9]] {
            let px = picture(|x, _| tint.map(|k| x * 0.95 * k));
            let gap = |m: [f32; 3]| {
                m.iter().copied().fold(f32::MIN, f32::max) - m.iter().copied().fold(f32::MAX, f32::min)
            };
            let before = gap(mean(&px));
            let (f, out) = corrected(px);
            assert!(gap(mean(&out)) < before * 0.5, "{tint:?} {f:?}: {before} -> {}", gap(mean(&out)));
        }
    }
    #[test]
    fn fog_gets_its_black_back() {
        let (f, out) = corrected(picture(|x, _| [0.35 + 0.35 * x; 3]));
        let lo = out.as_chunks::<4>().0.iter().map(|p| p[0]).min().unwrap();
        assert!(f.blacks < 0.0 && lo < 85, "{f:?} {lo}");
    }
    #[test]
    fn nothing_to_measure_is_not_a_problem() {
        assert_eq!((fix(&[]), fix(&picture(|_, _| [0.0; 3]))), (Fix::default(), Fix::default()));
    }
}
