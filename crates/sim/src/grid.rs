//! Finds what is close to a place among many things, without looking at all of them.

use glam::Vec2;

use crate::Rect;

/// How long and wide a square is, in metres.
const SQUARE: f32 = 8.0;

/// For each square, the numbers of the things that are at least partly in it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Grid {
    bounds: Rect,
    size: [usize; 2],
    squares: Vec<Vec<u32>>,
}

impl Grid {
    /// From the area that each thing is in.
    pub fn new(areas: &[Rect]) -> Self {
        let min = areas.iter().map(|area| area.min).reduce(Vec2::min).unwrap_or_default();
        let max = areas.iter().map(|area| area.max).reduce(Vec2::max).unwrap_or_default();
        let size = ((max - min) / SQUARE).floor().as_uvec2() + 1;
        let max = min + size.as_vec2() * SQUARE;
        let size = [size.x as usize, size.y as usize];
        let squares = vec![Vec::new(); size[0] * size[1]];
        let mut grid = Self { bounds: Rect { min, max }, size, squares };
        for (i, area) in areas.iter().enumerate() {
            for square in grid.squares_in(*area) {
                grid.squares[square].push(i as u32);
            }
        }
        grid
    }

    fn squares_in(&self, area: Rect) -> impl Iterator<Item = usize> + use<> {
        let [width, height] = self.size;
        let square = |v: f32, count: usize| ((v / SQUARE).max(0.0) as usize).min(count - 1);
        let (from, to) = (area.min - self.bounds.min, area.max - self.bounds.min);
        let xs = square(from.x, width)..=square(to.x, width);
        let ys = square(from.y, height)..=square(to.y, height);
        ys.flat_map(move |y| xs.clone().map(move |x| y * width + x))
    }

    /// Everything that could be in this area, in order, and maybe more.
    pub fn near(&self, area: Rect) -> Vec<usize> {
        let mut found: Vec<usize> = self
            .squares_in(area)
            .flat_map(|square| &self.squares[square])
            .map(|i| *i as usize)
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }

    /// Distance to the first thing along a ray, or `max`. `hit` says how far away a thing is. `dir` must be
    /// normalised.
    pub fn raycast(
        &self,
        origin: Vec2,
        dir: Vec2,
        max: f32,
        hit: impl Fn(usize) -> Option<f32>,
    ) -> f32 {
        /// To be past the edge between two squares, and not on it.
        const PAST: f32 = 1e-3;
        let Some(start) = self.bounds.raycast(origin, dir) else { return max };
        let mut closest = max;
        let mut at = start + PAST;
        while at < closest {
            let square = ((origin + dir * at - self.bounds.min) / SQUARE).floor();
            let [x, y] = square.to_array();
            if x < 0.0 || y < 0.0 || x >= self.size[0] as f32 || y >= self.size[1] as f32 {
                break;
            }
            for i in &self.squares[y as usize * self.size[0] + x as usize] {
                closest = hit(*i as usize).map_or(closest, |distance| closest.min(distance));
            }
            let mut leaves = f32::INFINITY;
            for axis in 0..2 {
                if dir[axis].abs() > 1e-9 {
                    let line = square[axis] + if dir[axis] > 0.0 { 1.0 } else { 0.0 };
                    let line = self.bounds.min[axis] + line * SQUARE;
                    leaves = leaves.min((line - origin[axis]) / dir[axis]);
                }
            }
            at = leaves.max(at) + PAST;
        }
        closest
    }
}
