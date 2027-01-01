//! Measuring instruments for the colour panel. They read a small copy of the picture on the CPU.

/// Count of pixels per level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Histogram {
    pub red: [u32; 256],
    pub green: [u32; 256],
    pub blue: [u32; 256],
    pub luma: [u32; 256],
}
/// RGBA with straight alpha on a transparent background, ready for the interface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScopeImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// All the instruments for one picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scopes {
    pub histogram: Histogram,
    /// Brightness (0 at the bottom, 255 at the top) by horizontal position. 256 tall.
    pub waveform: ScopeImage,
    /// Hue as angle and saturation as distance to the centre: Cb to the right, Cr up, Rec.709, full range. 256×256.
    pub vectorscope: ScopeImage,
    /// Waveforms of red, green and blue side by side. 256 tall.
    pub parade: ScopeImage,
}

/// Widest picture of a waveform.
const MAX_COLUMNS: usize = 512;

impl Scopes {
    /// `rgba` is sRGB, tightly packed, `w * h * 4` bytes. Transparent pixels are ignored. Meant for about 480×270.
    /// Anything that does not fit that description gives empty instruments.
    pub fn compute(rgba: &[u8], w: u32, h: u32) -> Self {
        let (w, h) = (w as usize, h as usize);
        let ok = w > 0 && h > 0 && rgba.len() >= w * h * 4;
        let cols = w.clamp(1, MAX_COLUMNS);
        let part = cols.div_ceil(2);
        let mut hist = Histogram { red: [0; 256], green: [0; 256], blue: [0; 256], luma: [0; 256] };
        let mut wave = vec![0u32; cols * 256];
        let mut parade = vec![0u32; part * 3 * 256];
        let mut vector = vec![0u32; 256 * 256];
        if ok {
            for row in rgba[..w * h * 4].chunks_exact(w * 4) {
                for (x, p) in row.as_chunks::<4>().0.iter().enumerate() {
                    if p[3] == 0 {
                        continue;
                    }
                    let (r, g, b) = (p[0] as usize, p[1] as usize, p[2] as usize);
                    let (fr, fg, fb) = (r as f32, g as f32, b as f32);
                    let y = 0.2126 * fr + 0.7152 * fg + 0.0722 * fb;
                    let l = (y + 0.5) as usize;
                    hist.red[r] += 1;
                    hist.green[g] += 1;
                    hist.blue[b] += 1;
                    hist.luma[l.min(255)] += 1;
                    let (c, q) = (x * cols / w, x * part / w);
                    wave[(255 - l.min(255)) * cols + c] += 1;
                    for (i, v) in [r, g, b].into_iter().enumerate() {
                        parade[(255 - v) * part * 3 + i * part + q] += 1;
                    }
                    let (cb, cr) = ((fb - y) / 1.8556 + 128.0, (fr - y) / 1.5748 + 128.0);
                    vector[(255 - (cr as usize).min(255)) * 256 + (cb as usize).min(255)] += 1;
                }
            }
        }
        // As many samples as a column has pixels is a flat colour. A few must already be visible.
        let gain = |per_column: f32| 1.0 / (per_column * 0.12).max(1.0);
        let image = |counts: &[u32], width: usize, k: f32, color: &dyn Fn(usize, usize) -> [u8; 3]| {
            let mut out = vec![0u8; counts.len() * 4];
            for (i, (n, o)) in counts.iter().zip(out.as_chunks_mut::<4>().0.iter_mut()).enumerate() {
                if *n == 0 {
                    continue;
                }
                let a = (*n as f32 * k).min(1.0).sqrt() * 0.85 + 0.15;
                let c = color(i % width, i / width);
                o.copy_from_slice(&[c[0], c[1], c[2], (a * 255.0) as u8]);
            }
            ScopeImage { width: width as u32, height: (counts.len() / width) as u32, rgba: out }
        };
        let hue = |x: usize, y: usize| {
            let (cb, cr) = (x as f32 - 128.0, 127.0 - y as f32);
            let l = 150.0;
            let (r, b) = (l + 1.5748 * cr, l + 1.8556 * cb);
            [r, (l - 0.2126 * r - 0.0722 * b) / 0.7152, b].map(|v| v.clamp(40.0, 255.0) as u8)
        };
        Self {
            histogram: hist,
            waveform: image(&wave, cols, gain((w * h) as f32 / cols as f32), &|_, _| [225, 235, 225]),
            parade: image(&parade, part * 3, gain((w * h) as f32 / part as f32), &|x, _| {
                [[255, 80, 80], [80, 230, 90], [90, 130, 255]][(x / part).min(2)]
            }),
            vectorscope: image(&vector, 256, gain((w * h) as f32 / 256.0), &hue),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn alpha(i: &ScopeImage, x: usize, y: usize) -> u8 {
        i.rgba[(y * i.width as usize + x) * 4 + 3]
    }
    #[test]
    fn halves_of_red_and_grey() {
        let (w, h) = (100, 10);
        let px: Vec<u8> = (0..w * h)
            .flat_map(|i| if i % w < 50 { [255, 0, 0, 255] } else { [128, 128, 128, 255] })
            .collect();
        let s = Scopes::compute(&px, w, h);
        assert_eq!(
            (s.histogram.red[255], s.histogram.red[128], s.histogram.green[0], s.histogram.luma[54]),
            (500, 500, 500, 500)
        );
        assert_eq!(s.waveform.width, 100);
        assert!(
            alpha(&s.waveform, 10, 255 - 54) == 255
                && alpha(&s.waveform, 60, 255 - 128) == 255
                && alpha(&s.waveform, 60, 255 - 54) == 0
        );
        assert!(alpha(&s.vectorscope, 128, 127) > 0, "grey in the centre");
        // Pure red: Cb = -29.2, Cr = 127.5.
        assert!(alpha(&s.vectorscope, 98, 0) > 0);
        assert!(alpha(&s.parade, 10, 0) > 0 && alpha(&s.parade, 60, 255) > 0 && alpha(&s.parade, 60, 0) == 0);
        let empty = Scopes::compute(&[1, 2, 3], 50, 50);
        assert!(empty.histogram.red.iter().all(|v| *v == 0));
    }
}
