//! Small bounding volume hierarchy for ray tests against rigid meshes.
use crate::model::Aabb;
use glam::Vec3;

struct Node {
    bounds: Aabb,
    /// Leaf: first item. Branch: index of the second child, the first one follows the node.
    at: u32,
    count: u32,
}
pub struct Bvh {
    nodes: Vec<Node>,
    items: Vec<u32>,
}

const LEAF: usize = 4;

impl Bvh {
    pub fn build(n: usize, bounds: impl Fn(usize) -> Aabb) -> Self {
        let boxes: Vec<Aabb> = (0..n).map(bounds).collect();
        let mut b = Self { nodes: Vec::with_capacity(n / 2 + 1), items: (0..n as u32).collect() };
        if n > 0 {
            b.split(&boxes, 0, n);
        }
        b
    }
    fn split(&mut self, boxes: &[Aabb], from: usize, to: usize) -> u32 {
        let items = &mut self.items[from..to];
        let bounds = items.iter().fold(Aabb::EMPTY, |b, i| b.union(boxes[*i as usize]));
        let me = self.nodes.len();
        self.nodes.push(Node { bounds, at: from as u32, count: (to - from) as u32 });
        if to - from > LEAF {
            let axis = Aabb::of(items.iter().map(|i| boxes[*i as usize].center())).size().max_position();
            // Median: always halves, so the depth is bounded also for degenerate meshes.
            let mid = items.len() / 2;
            items.select_nth_unstable_by(mid, |a, b| {
                boxes[*a as usize].center()[axis].total_cmp(&boxes[*b as usize].center()[axis])
            });
            self.split(boxes, from, from + mid);
            let second = self.split(boxes, from + mid, to);
            self.nodes[me].at = second;
            self.nodes[me].count = 0;
        }
        me as u32
    }
    /// Calls `test` with the items the ray may touch; it returns the distance of a hit. Gives the nearest.
    pub fn nearest<T>(
        &self,
        o: Vec3,
        d: Vec3,
        mut test: impl FnMut(usize) -> Option<(f32, T)>,
    ) -> Option<(f32, usize, T)> {
        let inv = d.recip();
        let mut best: Option<(f32, usize, T)> = None;
        let mut stack = vec![0u32];
        while let Some(i) = stack.pop() {
            let Some(n) = self.nodes.get(i as usize) else { continue };
            match n.bounds.ray(o, inv) {
                Some(t) if best.as_ref().is_none_or(|b| t <= b.0) => {}
                _ => continue,
            }
            if n.count == 0 {
                stack.push(n.at);
                stack.push(i + 1);
                continue;
            }
            for &it in &self.items[n.at as usize..(n.at + n.count) as usize] {
                if let Some((t, x)) = test(it as usize)
                    && best.as_ref().is_none_or(|b| t < b.0)
                {
                    best = Some((t, it as usize, x));
                }
            }
        }
        best
    }
}
