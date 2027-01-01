//! Tables: `.cube` files and curves.
use crate::ctx::{Ctx, Tex, f32_to_half, volume};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};
use ve_gpu::WORK_FORMAT;

/// Samples of a baked curve.
const CURVE_SIZE: usize = 1024;
/// How often a file is checked for changes.
const RECHECK: Duration = Duration::from_secs(1);

/// Contents of a `.cube` file. Red changes fastest.
#[derive(Clone, Debug, PartialEq)]
pub struct Cube {
    /// 1D tables have `size` entries, 3D ones `size³`.
    pub size: usize,
    pub is_1d: bool,
    pub domain_min: [f32; 3],
    pub domain_max: [f32; 3],
    pub data: Vec<[f32; 3]>,
}

/// Read the text of a `.cube` file. Errors are ready to be shown.
pub fn parse_cube(text: &str) -> Result<Cube, String> {
    let mut c = Cube { size: 0, is_1d: false, domain_min: [0.0; 3], domain_max: [1.0; 3], data: vec![] };
    for (n, line) in text.lines().enumerate() {
        let line = line.trim_start_matches('\u{feff}').trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = || format!("línea {} incorrecta", n + 1);
        let mut w = line.split_whitespace();
        let first = w.next().unwrap_or_default();
        let nums = |it: std::str::SplitWhitespace| {
            it.map(|x| x.parse::<f32>().ok().filter(|v| v.is_finite())).collect::<Option<Vec<_>>>()
        };
        match first {
            "TITLE" => {}
            "LUT_1D_SIZE" | "LUT_3D_SIZE" => {
                if c.size != 0 {
                    return Err("combina tablas 1D y 3D, que no se admiten juntas".into());
                }
                c.is_1d = first == "LUT_1D_SIZE";
                c.size = w.next().and_then(|x| x.parse().ok()).ok_or_else(bad)?;
                let max = if c.is_1d { 65536 } else { 256 };
                if !(2..=max).contains(&c.size) {
                    return Err(format!("tamaño {} fuera de rango", c.size));
                }
            }
            "DOMAIN_MIN" | "DOMAIN_MAX" => {
                let v = <[f32; 3]>::try_from(nums(w).ok_or_else(bad)?).map_err(|_| bad())?;
                if first == "DOMAIN_MIN" { c.domain_min = v } else { c.domain_max = v }
            }
            "LUT_1D_INPUT_RANGE" | "LUT_3D_INPUT_RANGE" => {
                let v = <[f32; 2]>::try_from(nums(w).ok_or_else(bad)?).map_err(|_| bad())?;
                (c.domain_min, c.domain_max) = ([v[0]; 3], [v[1]; 3]);
            }
            _ if first.starts_with(|x: char| x.is_ascii_digit() || "+-.".contains(x)) => {
                c.data.push(
                    <[f32; 3]>::try_from(nums(line.split_whitespace()).ok_or_else(bad)?)
                        .map_err(|_| bad())?,
                );
            }
            // Other programs add their own keywords.
            _ => {}
        }
    }
    if c.size == 0 {
        return Err("falta el tamaño de la tabla".into());
    }
    let want = if c.is_1d { c.size } else { c.size.pow(3) };
    if c.data.len() != want {
        return Err(format!("tiene {} colores y debería tener {want}", c.data.len()));
    }
    if (0..3).any(|i| c.domain_max[i] - c.domain_min[i] < 1e-6) {
        return Err("el dominio está vacío".into());
    }
    Ok(c)
}

impl Cube {
    fn upload(&self, ctx: &Ctx) -> LutTex {
        let row = |v: [f32; 3]| [v[0], v[1], v[2], 1.0];
        // 3D textures reach 2048 everywhere. Longer 1D tables are resampled.
        let n = if self.is_1d { self.size.min(2048) } else { self.size };
        let data: Vec<_> = if self.is_1d && n != self.size {
            (0..n)
                .map(|i| {
                    let x = i as f32 * (self.size - 1) as f32 / (n - 1) as f32;
                    let (a, k) = (x as usize, x.fract());
                    let b = (a + 1).min(self.size - 1);
                    row(std::array::from_fn(|j| self.data[a][j] + (self.data[b][j] - self.data[a][j]) * k))
                })
                .collect()
        } else {
            self.data.iter().map(|v| row(*v)).collect()
        };
        let size = if self.is_1d { [n as u32, 1, 1] } else { [n as u32; 3] };
        let (_, view) = volume(&ctx.gpu, size, &data);
        LutTex {
            view,
            size: n as f32,
            is_1d: self.is_1d,
            min: self.domain_min,
            inv: std::array::from_fn(|i| 1.0 / (self.domain_max[i] - self.domain_min[i])),
        }
    }
}

#[derive(Clone)]
pub(crate) struct LutTex {
    pub view: wgpu::TextureView,
    pub size: f32,
    pub is_1d: bool,
    pub min: [f32; 3],
    pub inv: [f32; 3],
}
struct LutEntry {
    modified: Option<SystemTime>,
    checked: Instant,
    lut: Option<LutTex>,
}

/// Four curves (master, red, green, blue) as points.
pub(crate) type CurveSet = [Vec<[f32; 2]>; 4];

/// Loaded tables and the problems found with them.
#[derive(Default)]
pub(crate) struct Tables {
    luts: HashMap<PathBuf, LutEntry>,
    curves: HashMap<Vec<u32>, (Tex, u64)>,
    now: u64,
    warned: HashSet<String>,
    pub warnings: Vec<String>,
}

impl Tables {
    /// Say it once.
    pub fn warn(&mut self, w: String) {
        log::warn!("{w}");
        if self.warned.insert(w.clone()) {
            self.warnings.push(w);
        }
    }
    pub fn lut(&mut self, ctx: &Ctx, path: &Path) -> Option<LutTex> {
        if let Some(e) = self.luts.get(path)
            && e.checked.elapsed() < RECHECK
        {
            return e.lut.clone();
        }
        let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        if let Some(e) = self.luts.get_mut(path)
            && e.modified == modified
        {
            e.checked = Instant::now();
            return e.lut.clone();
        }
        // Cube files are text, but old ones may have names in other encodings.
        let read = std::fs::read(path)
            .map_err(|e| e.to_string())
            .and_then(|b| parse_cube(&String::from_utf8_lossy(&b)));
        let lut = match read {
            Ok(c) => Some(c.upload(ctx)),
            Err(e) => {
                self.warn(format!("No se puede usar la LUT «{}»: {e}", path.display()));
                None
            }
        };
        self.luts.insert(path.into(), LutEntry { modified, checked: Instant::now(), lut: lut.clone() });
        lut
    }
    pub fn curves(&mut self, ctx: &Ctx, set: &CurveSet) -> Tex {
        self.now += 1;
        let key: Vec<u32> = set
            .iter()
            .flat_map(|c| std::iter::once(c.len() as u32).chain(c.iter().flatten().map(|v| v.to_bits())))
            .collect();
        if let Some(e) = self.curves.get_mut(&key) {
            e.1 = self.now;
            return e.0.clone();
        }
        if self.curves.len() >= 32 {
            let old = self.now - 16;
            self.curves.retain(|_, e| e.1 > old);
        }
        let eval: Vec<Curve> = set.iter().map(|c| Curve::new(c)).collect();
        let bytes: Vec<u8> = (0..CURVE_SIZE)
            .flat_map(|i| {
                let x = i as f32 / (CURVE_SIZE - 1) as f32;
                let m = eval[0].at(x).clamp(0.0, 1.0);
                [eval[1].at(m) - x, eval[2].at(m) - x, eval[3].at(m) - x, 0.0]
            })
            .flat_map(|v| f32_to_half(v).to_le_bytes())
            .collect();
        // A texture of its own: one from the pool could still be waiting to be read by commands not sent yet.
        let t = Tex::foreign(ctx.gpu.texture(CURVE_SIZE as u32, 1, WORK_FORMAT, 1, "curve"));
        ctx.gpu.write(&t, 0, 0, CURVE_SIZE as u32, 1, CURVE_SIZE as u32 * 8, &bytes);
        self.curves.insert(key, (t.clone(), self.now));
        t
    }
}

/// Monotone cubic through the points: it never overshoots them, and is flat before the first and after the last.
pub struct Curve {
    points: Vec<[f32; 2]>,
    slopes: Vec<f32>,
}
impl Curve {
    /// Points may come in any order; of those sharing `x` the last one counts.
    pub fn new(points: &[[f32; 2]]) -> Self {
        let mut p: Vec<[f32; 2]> =
            points.iter().copied().filter(|p| p[0].is_finite() && p[1].is_finite()).collect();
        p.sort_by(|a, b| a[0].total_cmp(&b[0]));
        p.dedup_by(|b, a| {
            let same = b[0] - a[0] < 1e-5;
            if same {
                a[1] = b[1];
            }
            same
        });
        if p.is_empty() {
            p = vec![[0.0, 0.0], [1.0, 1.0]];
        }
        let n = p.len();
        let d: Vec<f32> = p.windows(2).map(|w| (w[1][1] - w[0][1]) / (w[1][0] - w[0][0])).collect();
        // Fritsch and Carlson.
        let mut m: Vec<f32> = (0..n)
            .map(|i| match (i.checked_sub(1).map(|j| d[j]), d.get(i)) {
                (Some(a), Some(&b)) => {
                    if a * b <= 0.0 {
                        0.0
                    } else {
                        0.5 * (a + b)
                    }
                }
                (Some(a), None) => a,
                (None, Some(&b)) => b,
                (None, None) => 0.0,
            })
            .collect();
        for i in 0..d.len() {
            if d[i] == 0.0 {
                (m[i], m[i + 1]) = (0.0, 0.0);
                continue;
            }
            let (a, b) = (m[i] / d[i], m[i + 1] / d[i]);
            let s = a * a + b * b;
            if s > 9.0 {
                let t = 3.0 / s.sqrt();
                m[i] = t * a * d[i];
                m[i + 1] = t * b * d[i];
            }
        }
        Self { points: p, slopes: m }
    }
    pub fn at(&self, x: f32) -> f32 {
        let p = &self.points;
        let i = p.partition_point(|q| q[0] <= x);
        if i == 0 {
            return p[0][1];
        }
        let Some(b) = p.get(i) else { return p[i - 1][1] };
        let a = p[i - 1];
        let h = b[0] - a[0];
        let t = (x - a[0]) / h;
        let (t2, t3) = (t * t, t * t * t);
        (2.0 * t3 - 3.0 * t2 + 1.0) * a[1]
            + (t3 - 2.0 * t2 + t) * h * self.slopes[i - 1]
            + (3.0 * t2 - 2.0 * t3) * b[1]
            + (t3 - t2) * h * self.slopes[i]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn curve_is_monotone_and_hits_points() {
        let pts = [[0.0, 0.0], [0.2, 0.05], [0.3, 0.8], [0.9, 0.85], [1.0, 1.0]];
        let c = Curve::new(&pts);
        for p in pts {
            assert!((c.at(p[0]) - p[1]).abs() < 1e-5);
        }
        let mut last = -1.0;
        for i in 0..=1000 {
            let y = c.at(i as f32 / 1000.0);
            assert!(y >= last - 1e-5 && y <= 1.0 + 1e-5);
            last = y;
        }
        let id = Curve::new(&[[0.0, 0.0], [1.0, 1.0]]);
        for i in 0..=100 {
            let x = i as f32 / 100.0;
            assert!((id.at(x) - x).abs() < 1e-6);
        }
        // Nothing sensible to draw, but no panics either.
        for bad in [vec![], vec![[0.5, 0.3]], vec![[0.5, 0.3], [0.5, 0.9]], vec![[f32::NAN, 0.0]]] {
            assert!(Curve::new(&bad).at(0.7).is_finite());
        }
    }
    #[test]
    fn cube_files() {
        let id: String = (0..8).map(|i| format!("{} {} {}\n", i & 1, i >> 1 & 1, i >> 2 & 1)).collect();
        let ok = parse_cube(&format!("\u{feff}TITLE \"x\"\r\n# hi\r\nLUT_3D_SIZE 2\r\nDOMAIN_MIN 0 0 0\nDOMAIN_MAX 2 2 2\nOTHER thing\n{id}")).unwrap();
        assert_eq!((ok.size, ok.is_1d, ok.domain_max, ok.data[1]), (2, false, [2.0; 3], [1.0, 0.0, 0.0]));
        assert!(parse_cube("LUT_1D_SIZE 3\n0 0 0\n.5 .5 .5\n1 1 1").unwrap().is_1d);
        for bad in [
            "",
            "hello",
            "LUT_3D_SIZE 2\n0 0 0",
            "LUT_3D_SIZE 99999",
            "LUT_3D_SIZE x",
            "LUT_1D_SIZE 2\n0 0\n1 1",
            "LUT_1D_SIZE 2\n0 0 nan\n1 1 1",
            "LUT_1D_SIZE 2\nDOMAIN_MAX 0 0 0\n0 0 0\n1 1 1",
        ] {
            assert!(parse_cube(bad).is_err(), "{bad:?}");
        }
    }
}
