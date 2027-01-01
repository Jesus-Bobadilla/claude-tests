//! Ready-made materials and lights, and the pictures they need, which are drawn by code the first time.
use super::s;
use anyhow::{Context, Result};
use glam::{Quat, Vec3};
use std::path::{Path, PathBuf};
use ve_core::*;

/// A material with a name everybody knows.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Look {
    Gold,
    Silver,
    Copper,
    Plastic,
    Matte,
    Ceramic,
    Rubber,
    Glass,
    Wood,
    Marble,
    CarPaint,
    Neon,
}
impl Look {
    /// In the order shown.
    pub const ALL: [Look; 12] = [
        Self::Gold,
        Self::Silver,
        Self::Copper,
        Self::CarPaint,
        Self::Plastic,
        Self::Matte,
        Self::Ceramic,
        Self::Rubber,
        Self::Glass,
        Self::Wood,
        Self::Marble,
        Self::Neon,
    ];
    fn id(self) -> &'static str {
        match self {
            Self::Gold => "gold",
            Self::Silver => "silver",
            Self::Copper => "copper",
            Self::Plastic => "plastic",
            Self::Matte => "matte",
            Self::Ceramic => "ceramic",
            Self::Rubber => "rubber",
            Self::Glass => "glass",
            Self::Wood => "wood",
            Self::Marble => "marble",
            Self::CarPaint => "car_paint",
            Self::Neon => "neon",
        }
    }
    /// Visible name.
    pub fn name(self) -> &'static str {
        s(&format!("look.{}", self.id()))
    }
    /// File of the picture it needs.
    pub fn picture(self) -> Option<&'static str> {
        match self {
            Self::Wood => Some("madera.png"),
            Self::Marble => Some("marmol.png"),
            _ => None,
        }
    }
    /// Its settings. `picture` is the one of [`Look::picture`].
    pub fn material(self, picture: Option<MediaId>) -> Material {
        let m = |c: [f32; 4], metallic: f32, roughness: f32| Material {
            name: self.name().into(),
            base_color: c.into(),
            metallic: metallic.into(),
            roughness: roughness.into(),
            ..Default::default()
        };
        match self {
            Self::Gold => m([1.0, 0.76, 0.33, 1.0], 1.0, 0.2),
            Self::Silver => m([0.95, 0.96, 0.98, 1.0], 1.0, 0.1),
            Self::Copper => m([0.96, 0.6, 0.45, 1.0], 1.0, 0.28),
            Self::Plastic => m([0.16, 0.45, 0.95, 1.0], 0.0, 0.22),
            Self::Matte => m([0.95, 0.42, 0.32, 1.0], 0.0, 0.9),
            Self::Ceramic => m([0.97, 0.96, 0.93, 1.0], 0.0, 0.08),
            Self::Rubber => m([0.07, 0.07, 0.08, 1.0], 0.0, 0.75),
            Self::Glass => Material { double_sided: false, ..m([0.78, 0.93, 1.0, 0.34], 0.1, 0.02) },
            Self::Wood => Material {
                base_texture: picture.map(TextureRef::Image),
                ..m(if picture.is_some() { [1.0; 4] } else { [0.6, 0.38, 0.2, 1.0] }, 0.0, 0.5)
            },
            Self::Marble => Material {
                base_texture: picture.map(TextureRef::Image),
                ..m(if picture.is_some() { [1.0; 4] } else { [0.93, 0.93, 0.94, 1.0] }, 0.0, 0.15)
            },
            Self::CarPaint => m([0.78, 0.03, 0.08, 1.0], 0.55, 0.22),
            Self::Neon => Material {
                emissive: [0.25, 1.0, 0.8].into(),
                emissive_strength: 2.2.into(),
                ..m([0.1, 0.5, 0.4, 1.0], 0.0, 0.5)
            },
        }
    }
}

/// Light that comes from everywhere, with a sun that goes with it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Ambient {
    Studio,
    Day,
    Sunset,
    Night,
}
impl Ambient {
    /// In the order shown.
    pub const ALL: [Ambient; 4] = [Self::Studio, Self::Day, Self::Sunset, Self::Night];
    /// Visible name.
    pub fn name(self) -> &'static str {
        s(match self {
            Self::Studio => "ambient.studio",
            Self::Day => "ambient.day",
            Self::Sunset => "ambient.sunset",
            Self::Night => "ambient.night",
        })
    }
    /// File of its panorama. The studio is part of the engine.
    pub fn file(self) -> Option<&'static str> {
        match self {
            Self::Studio => None,
            Self::Day => Some("cielo_dia.hdr"),
            Self::Sunset => Some("cielo_atardecer.hdr"),
            Self::Night => Some("cielo_noche.hdr"),
        }
    }
    /// Colour, strength and angles of the sun (or the moon).
    fn sun(self) -> ([f32; 3], f32, Vec3) {
        match self {
            Self::Studio => ([1.0, 1.0, 1.0], 1.0, Vec3::new(-50.0, 35.0, 0.0)),
            Self::Day => ([1.0, 0.97, 0.9], 1.7, Vec3::new(-55.0, 40.0, 0.0)),
            Self::Sunset => ([1.0, 0.6, 0.3], 1.6, Vec3::new(-14.0, 62.0, 0.0)),
            Self::Night => ([0.55, 0.68, 1.0], 0.45, Vec3::new(-48.0, -35.0, 0.0)),
        }
    }
    /// Which one a scene has. `None` when it uses a panorama of the user.
    pub fn of(e: &Environment) -> Option<Ambient> {
        let Some(h) = &e.hdri else { return Some(Self::Studio) };
        let name = h.file_name()?.to_str()?;
        Self::ALL.into_iter().find(|a| a.file() == Some(name))
    }
    /// Changes the light of a scene. Its first sun changes too; a scene without one stays without it.
    pub fn apply(self, sc: &mut Scene3D, panorama: Option<PathBuf>) {
        sc.environment.hdri = panorama;
        sc.environment.rotation = 0.0;
        let (color, power, angles) = self.sun();
        if let Some(n) = sc
            .nodes
            .iter_mut()
            .find(|n| matches!(&n.kind, NodeKind::Light(l) if l.kind == LightKind::Directional))
        {
            n.rotation = angles.into();
            if let NodeKind::Light(l) = &mut n.kind {
                l.color = color.into();
                l.intensity = power.into();
            }
        }
    }
}

/// Smooth noise that repeats every `period`, 0..1.
fn noise(x: f32, y: f32, period: i32, seed: u32) -> f32 {
    let h = |x: i32, y: i32| {
        let mut h = (x.rem_euclid(period) as u32).wrapping_mul(0x9E37_79B1)
            ^ (y.rem_euclid(period) as u32).wrapping_mul(0x85EB_CA77)
            ^ seed.wrapping_mul(0xC2B2_AE3D);
        h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
        h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
        (h ^ (h >> 15)) as f32 / u32::MAX as f32
    };
    let (i, j) = (x.floor(), y.floor());
    let f = |v: f32| v * v * (3.0 - 2.0 * v);
    let (u, v, i, j) = (f(x - i), f(y - j), i as i32, j as i32);
    let l = |a: f32, b: f32, k: f32| a + (b - a) * k;
    l(l(h(i, j), h(i + 1, j), u), l(h(i, j + 1), h(i + 1, j + 1), u), v)
}
/// Several sizes of noise together. `x` and `y` go from 0 to 1 and repeat.
fn clouds(x: f32, y: f32, period: i32, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut total, mut k) = (0.0, 0.0, 1.0);
    for o in 0..octaves {
        let p = period << o;
        sum += k * noise(x * p as f32, y * p as f32, p, seed + o);
        total += k;
        k *= 0.5;
    }
    sum / total
}
const TAU: f32 = std::f32::consts::TAU;

const SIDE: u32 = 768;
fn wood() -> image::RgbImage {
    image::RgbImage::from_fn(SIDE, SIDE, |i, j| {
        let (x, y) = (i as f32 / SIDE as f32, j as f32 / SIDE as f32);
        // Planks: each with its own veins.
        let plank = (y * 4.0).floor();
        let q = (y * 4.0).fract();
        let off = noise(plank * 3.7, 1.5, 64, 5);
        let bend = clouds(x, off, 3, 3, 11 + plank as u32) * 1.6;
        let ring = ((q * 3.0 + bend + off * 6.0) * TAU * 1.4).sin() * 0.5 + 0.5;
        let fine = noise(x * 24.0, y * SIDE as f32 * 0.5, 768, 3) * 0.5
            + noise(x * 90.0, y * SIDE as f32 * 0.5, 768, 4) * 0.5;
        let k = ring.powf(1.6) * 0.45 + fine * 0.3 + off * 0.3;
        let seam = (q.min(1.0 - q) * 50.0).clamp(0.35, 1.0);
        image::Rgb([0, 1, 2].map(|c| {
            let (a, b) = ([196.0, 138.0, 86.0][c], [112.0, 66.0, 34.0][c]);
            ((a + (b - a) * k) * seam).clamp(0.0, 255.0) as u8
        }))
    })
}
fn marble() -> image::RgbImage {
    image::RgbImage::from_fn(SIDE, SIDE, |i, j| {
        let (x, y) = (i as f32 / SIDE as f32, j as f32 / SIDE as f32);
        let w = clouds(x, y, 3, 5, 21) * 2.4;
        let vein = |k: f32, p: f32| 1.0 - ((x * k + y * 2.0 + w * p) * TAU).sin().abs();
        let v = vein(1.0, 1.0).powi(12) * 0.75
            + vein(3.0, 1.7).powi(18) * 0.35
            + (1.0 - clouds(x, y, 4, 4, 33)) * 0.16;
        image::Rgb([0, 1, 2].map(|c| {
            let (a, b) = ([246.0, 245.0, 243.0][c], [96.0, 100.0, 112.0][c]);
            (a + (b - a) * v.clamp(0.0, 1.0)) as u8
        }))
    })
}

/// Panorama of a sky, linear light.
pub fn sky(a: Ambient, w: u32, h: u32) -> image::Rgb32FImage {
    let (_, _, angles) = a.sun();
    let sun = euler_to_quat(angles) * Vec3::Z;
    let v = Vec3::from_array;
    // Zenith, horizon, horizon on the side of the sun, ground.
    let (top, low, near, ground) = match a {
        Ambient::Studio => (Vec3::splat(0.5), Vec3::splat(0.8), Vec3::splat(0.9), Vec3::splat(0.2)),
        Ambient::Day => {
            (v([0.1, 0.27, 0.72]), v([0.62, 0.8, 1.0]), v([0.85, 0.92, 1.0]), v([0.2, 0.19, 0.16]))
        }
        Ambient::Sunset => {
            (v([0.06, 0.09, 0.26]), v([0.42, 0.24, 0.34]), v([1.5, 0.52, 0.14]), v([0.07, 0.045, 0.05]))
        }
        Ambient::Night => {
            (v([0.006, 0.01, 0.035]), v([0.03, 0.045, 0.11]), v([0.05, 0.075, 0.16]), v([0.008, 0.01, 0.018]))
        }
    };
    image::Rgb32FImage::from_fn(w, h, |i, j| {
        let (x, y) = ((i as f32 + 0.5) / w as f32, (j as f32 + 0.5) / h as f32);
        let (yaw, el) = ((x - 0.5) * TAU, (0.5 - y) * TAU * 0.5);
        let d = Vec3::new(yaw.sin() * el.cos(), el.sin(), -yaw.cos() * el.cos());
        let side = ((d * Vec3::new(1.0, 0.0, 1.0))
            .normalize_or_zero()
            .dot((sun * Vec3::new(1.0, 0.0, 1.0)).normalize_or_zero())
            * 0.5
            + 0.5)
            .powi(2);
        let horizon = low.lerp(near, side);
        let to_sun = d.dot(sun).clamp(-1.0, 1.0).acos().to_degrees();
        let mut c = if d.y >= 0.0 {
            horizon.lerp(top, d.y.powf(0.55))
        } else {
            (horizon * 0.5).lerp(ground, (-d.y * 9.0).min(1.0))
        };
        if d.y > 0.0 {
            // Clouds on a flat ceiling, which gives them perspective.
            let k = ((clouds(x, (1.0 - d.y).powi(2) * 0.5 + 0.25, 5, 5, 77) - 0.5) * 3.6).clamp(0.0, 1.0)
                * (d.y * 7.0).min(1.0)
                * (1.0 - d.y * 0.6);
            let lit = match a {
                Ambient::Day => Vec3::splat(1.15),
                Ambient::Sunset => v([0.5, 0.3, 0.34]).lerp(v([1.9, 0.72, 0.3]), side),
                Ambient::Night => v([0.035, 0.045, 0.085]),
                Ambient::Studio => Vec3::ONE,
            };
            c = c.lerp(lit, k * 0.8);
            if a == Ambient::Night && noise(i as f32 * 0.7, j as f32 * 0.7, 4096, 9) > 0.965 {
                c += Vec3::splat(0.5 * (1.0 - k));
            }
        }
        let (glow, disc) = match a {
            Ambient::Day => (v([1.0, 0.95, 0.8]), 9.0),
            Ambient::Sunset => (v([2.2, 0.9, 0.25]), 12.0),
            Ambient::Night => (v([0.1, 0.13, 0.2]), 2.5),
            Ambient::Studio => (Vec3::ZERO, 0.0),
        };
        c += glow * (-to_sun / 14.0).exp() + glow * disc * ((3.2 - to_sun) / 0.8).clamp(0.0, 1.0);
        image::Rgb(c.to_array())
    })
}

/// Writes one of our pictures in a folder unless it is there. Returns where it is.
pub fn write_picture(dir: &Path, name: &str) -> Result<PathBuf> {
    let path = dir.join(name);
    if path.exists() {
        return Ok(path);
    }
    std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    // With another name until it is whole.
    let tmp = dir.join(format!(".{}-{name}", std::process::id()));
    match name {
        "madera.png" => wood().save(&tmp)?,
        "marmol.png" => marble().save(&tmp)?,
        _ => {
            let a =
                Ambient::ALL.into_iter().find(|a| a.file() == Some(name)).context("imagen desconocida")?;
            // Stars need more detail than clouds.
            let (w, h) = if a == Ambient::Night { (3072, 1536) } else { (1024, 512) };
            let img = sky(a, w, h);
            let px: Vec<image::Rgb<f32>> = img.pixels().copied().collect();
            image::codecs::hdr::HdrEncoder::new(std::io::BufWriter::new(std::fs::File::create(&tmp)?))
                .encode(&px, w as usize, h as usize)?;
        }
    }
    std::fs::rename(&tmp, &path)?;
    Ok(path)
}
/// The same, copying it when it was already made in `made`: it is much faster than drawing it again.
pub fn fetch_picture(dir: &Path, made: &Path, name: &str) -> Result<PathBuf> {
    let (from, to) = (made.join(name), dir.join(name));
    if !to.exists()
        && from.exists()
        && std::fs::create_dir_all(dir).and_then(|_| std::fs::copy(&from, &to)).is_ok()
    {
        return Ok(to);
    }
    write_picture(dir, name)
}
/// Makes again in `dir` the pictures of ours that a project uses and are lost, or in `made` when it cannot be written.
/// Returns the old and the new path of each one.
pub fn make_again(p: &Project, dir: &Path, made: &Path) -> Vec<(PathBuf, PathBuf)> {
    let mut list: Vec<&Path> = p
        .scenes
        .iter()
        .filter_map(|x| x.environment.hdri.as_deref())
        .chain(p.media.iter().map(|m| m.path.as_path()))
        .filter(|x| !x.exists())
        .collect();
    list.sort();
    list.dedup();
    list.into_iter()
        .filter_map(|old| {
            let name = is_ours(old)?;
            let new = fetch_picture(dir, made, name).or_else(|_| write_picture(made, name));
            new.inspect_err(|e| log::warn!("{name}: {e:#}")).ok().map(|n| (old.to_path_buf(), n))
        })
        .collect()
}
/// Changes in a project the paths given by [`make_again`].
pub fn use_instead(p: &mut Project, list: &[(PathBuf, PathBuf)]) {
    for x in p
        .scenes
        .iter_mut()
        .filter_map(|x| x.environment.hdri.as_mut())
        .chain(p.media.iter_mut().map(|m| &mut m.path))
    {
        if let Some((_, new)) = list.iter().find(|l| l.0 == *x) {
            *x = new.clone();
        }
    }
}
/// Whether a missing file is one of ours, which can be made again.
pub fn is_ours(p: &Path) -> Option<&'static str> {
    let n = p.file_name()?.to_str()?;
    Look::ALL
        .iter()
        .filter_map(|l| l.picture())
        .chain(Ambient::ALL.iter().filter_map(|a| a.file()))
        .find(|x| *x == n)
}

/// Rotation that looks along `dir`, for lights and cameras.
pub fn look_along(dir: Vec3) -> Vec3 {
    let d = dir.normalize_or(Vec3::NEG_Z);
    Vec3::new(d.y.clamp(-1.0, 1.0).asin().to_degrees(), (-d.x).atan2(-d.z).to_degrees(), 0.0)
}
/// The way of writing a rotation closest to the angles it had.
pub fn near_angles(q: Quat, before: Vec3) -> Vec3 {
    let e = quat_to_euler(q);
    e + ((before - e) / 360.0).round() * 360.0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pictures_are_made_once_and_can_be_read() {
        let d = tempfile::tempdir().unwrap();
        for n in ["madera.png", "marmol.png", "cielo_dia.hdr", "cielo_noche.hdr"] {
            let p = write_picture(d.path(), n).unwrap();
            assert!(image::open(&p).unwrap().width() >= 512);
            let t = std::fs::metadata(&p).unwrap().modified().unwrap();
            assert_eq!(write_picture(d.path(), n).unwrap(), p);
            assert_eq!(std::fs::metadata(&p).unwrap().modified().unwrap(), t);
            assert_eq!(is_ours(&p), Some(n));
        }
        assert!(write_picture(d.path(), "otra.hdr").is_err());
        assert_eq!(is_ours(Path::new("/x/foto.png")), None);
    }
    #[test]
    fn the_sun_of_the_sky_is_where_the_light_comes_from() {
        for a in [Ambient::Day, Ambient::Sunset] {
            let img = sky(a, 256, 128);
            let (x, y, _) = img.enumerate_pixels().max_by(|a, b| a.2.0[0].total_cmp(&b.2.0[0])).unwrap();
            let (yaw, el) = ((x as f32 / 256.0 - 0.5) * TAU, (0.5 - y as f32 / 128.0) * TAU * 0.5);
            let d = Vec3::new(yaw.sin() * el.cos(), el.sin(), -yaw.cos() * el.cos());
            assert!(d.dot(euler_to_quat(a.sun().2) * Vec3::Z) > 0.995, "{a:?}");
        }
    }
    #[test]
    fn lights_of_a_scene_are_recognised() {
        let mut sc = Scene3D::new("x");
        for a in Ambient::ALL {
            a.apply(&mut sc, a.file().map(PathBuf::from));
            assert_eq!(Ambient::of(&sc.environment), Some(a));
        }
        sc.environment.hdri = Some("mi_casa.hdr".into());
        assert_eq!(Ambient::of(&sc.environment), None);
    }
    #[test]
    fn looking_along_a_direction() {
        for d in [Vec3::new(1.0, -2.0, 3.0), Vec3::NEG_Y, Vec3::new(-1.0, 0.3, -0.2)] {
            assert!((euler_to_quat(look_along(d)) * Vec3::NEG_Z).dot(d.normalize()) > 0.9999);
        }
        assert!(
            (near_angles(Quat::IDENTITY, Vec3::new(0.0, 725.0, 0.0)) - Vec3::new(0.0, 720.0, 0.0)).length()
                < 1e-3
        );
    }
}
