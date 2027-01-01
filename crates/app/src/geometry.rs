//! Help for the handles over the picture. Where a clip is comes from the renderer, so handles always match what is seen.
use glam::Vec2;
pub use ve_render::{ClipQuad, clip_at_point, clip_quad};

/// Pulls a moved picture to the centre or the edges of the canvas.
/// Returns the correction and the guides to draw (`true` is vertical, with its position).
pub fn snap_move(corners: &[Vec2; 4], canvas: Vec2, tolerance: f32) -> (Vec2, Vec<(bool, f32)>) {
    let lo = corners.iter().copied().reduce(Vec2::min).unwrap_or_default();
    let hi = corners.iter().copied().reduce(Vec2::max).unwrap_or_default();
    let mid = (lo + hi) * 0.5;
    let mut fix = Vec2::ZERO;
    let mut guides = vec![];
    for axis in 0..2 {
        let best = [(mid[axis], canvas[axis] * 0.5), (lo[axis], 0.0), (hi[axis], canvas[axis])]
            .into_iter()
            .map(|(a, to)| (to - a, to))
            .filter(|(d, _)| d.abs() <= tolerance)
            .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()));
        if let Some((d, to)) = best {
            fix[axis] = d;
            guides.push((axis == 0, to));
        }
    }
    (fix, guides)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moving_sticks_to_the_centre_and_the_edges() {
        let canvas = Vec2::new(1920.0, 1080.0);
        let rect = |x: f32, y: f32, w: f32, h: f32| {
            [Vec2::new(x, y), Vec2::new(x + w, y), Vec2::new(x + w, y + h), Vec2::new(x, y + h)]
        };
        // 400 wide, its centre is 4 px from the middle; its top is 3 px from the edge.
        let (fix, guides) = snap_move(&rect(764.0, 3.0, 400.0, 200.0), canvas, 8.0);
        assert_eq!(fix, Vec2::new(-4.0, -3.0));
        assert_eq!(guides, [(true, 960.0), (false, 0.0)]);
        assert_eq!(snap_move(&rect(300.0, 300.0, 100.0, 100.0), canvas, 8.0), (Vec2::ZERO, vec![]));
    }
}
