//! A map of a sector in squares, for deciding what goes where before anything is made of it.

use std::collections::{BTreeSet, BinaryHeap};

use glam::{Vec2, vec2};

use crate::Rect;

/// How long and wide a square is, in metres.
pub const CELL: f32 = 4.0;
/// Nothing is measured further than this.
const FAR: f32 = 80.0;
/// Fewer squares than this are rubble and not an island.
const ISLAND: usize = 25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    Solid,
    /// Ships can fly here.
    Void,
}

/// Everything outside of it is solid.
#[derive(Clone, Debug, PartialEq)]
pub struct Cells {
    min: Vec2,
    size: [usize; 2],
    cells: Vec<Cell>,
}

impl Cells {
    /// All solid.
    pub fn new(bounds: Rect) -> Self {
        let size = (bounds.size() / CELL).round().as_uvec2();
        let size = [size.x as usize, size.y as usize];
        Self { min: bounds.min, size, cells: vec![Cell::Solid; size[0] * size[1]] }
    }

    pub fn at(&self, pos: Vec2) -> Cell {
        self.index(pos).map_or(Cell::Solid, |i| self.cells[i])
    }

    pub(crate) fn index(&self, pos: Vec2) -> Option<usize> {
        let at = ((pos - self.min) / CELL).floor();
        let inside =
            at.cmpge(Vec2::ZERO).all() && at.x < self.size[0] as f32 && at.y < self.size[1] as f32;
        inside.then(|| at.y as usize * self.size[0] + at.x as usize)
    }

    fn middle(&self, i: usize) -> Vec2 {
        self.min + (vec2((i % self.size[0]) as f32, (i / self.size[0]) as f32) + 0.5) * CELL
    }

    /// Changes all squares whose middle is in this area and for which `inside` is true.
    pub fn fill(&mut self, area: Rect, cell: Cell, inside: impl Fn(Vec2) -> bool) {
        let limit = |v: f32, axis: usize| (v.max(0.0) as usize).min(self.size[axis]);
        let (from, to) = ((area.min - self.min) / CELL, ((area.max - self.min) / CELL).ceil());
        for y in limit(from.y, 1)..limit(to.y, 1) {
            for x in limit(from.x, 0)..limit(to.x, 0) {
                let i = y * self.size[0] + x;
                let pos = self.middle(i);
                if area.contains(pos) && inside(pos) {
                    self.cells[i] = cell;
                }
            }
        }
    }

    /// How much of it is like that, 0..1.
    pub fn share(&self, cell: Cell) -> f32 {
        self.cells.iter().filter(|c| **c == cell).count() as f32 / self.cells.len() as f32
    }

    /// The squares beside one, not diagonally.
    fn beside(&self, i: usize) -> impl Iterator<Item = usize> + use<> {
        let [width, height] = self.size;
        let (x, y) = (i % width, i / width);
        let sides = [
            (x > 0).then(|| i - 1),
            (x + 1 < width).then(|| i + 1),
            (y > 0).then(|| i - width),
            (y + 1 < height).then(|| i + width),
        ];
        sides.into_iter().flatten()
    }

    /// From the middle of each square to the closest one of a kind, in metres, but at most `FAR`.
    pub(crate) fn distances(&self, to: Cell) -> Vec<f32> {
        let bounds = Rect {
            min: self.min,
            max: self.min + vec2(self.size[0] as f32, self.size[1] as f32) * CELL,
        };
        let reach = (FAR / CELL) as isize;
        let [width, height] = self.size.map(|size| size as isize);
        let measure = |i: usize| {
            if self.cells[i] == to {
                return 0.0;
            }
            let pos = self.middle(i);
            let edge = match to {
                Cell::Solid => (pos - bounds.min).min(bounds.max - pos).min_element().min(FAR),
                Cell::Void => FAR,
            };
            let (x, y) = (i as isize % width, i as isize / width);
            let mut closest = edge * edge;
            // In growing squares, until nothing further out can be closer.
            for ring in 1..=reach {
                let nearest = (ring as f32 - 0.5) * CELL;
                if nearest * nearest >= closest {
                    break;
                }
                for dy in (-ring).max(-y)..=ring.min(height - 1 - y) {
                    let step = if dy.abs() == ring { 1 } else { 2 * ring };
                    for dx in (-ring..=ring).step_by(step as usize) {
                        let inside = (0..width).contains(&(x + dx));
                        if !inside || self.cells[((y + dy) * width + x + dx) as usize] != to {
                            continue;
                        }
                        // To its side or corner, and not to its middle.
                        let gap = vec2(dx.abs() as f32 - 0.5, dy.abs() as f32 - 0.5);
                        closest = closest.min((gap.max(Vec2::ZERO) * CELL).length_squared());
                    }
                }
            }
            closest.sqrt()
        };
        (0..self.cells.len()).map(measure).collect()
    }

    /// The widest way through the void to each of these places, as the radius of the largest circle that
    /// gets there. It is 0 where there is no way.
    pub fn widest_ways(&self, from: Vec2, to: &[Vec2]) -> Vec<f32> {
        let clearance = self.distances(Cell::Solid);
        let mut found = vec![0; self.cells.len()];
        // In millimetres, as floats can't be sorted.
        let room = |i: usize| (clearance[i] * 1000.0) as u32;
        let mut next: BinaryHeap<(u32, usize)> =
            self.index(from).map(|i| (room(i), i)).into_iter().collect();
        while let Some((width, i)) = next.pop() {
            if width <= found[i] {
                continue;
            }
            found[i] = width;
            next.extend(self.beside(i).map(|other| (width.min(room(other)), other)));
        }
        to.iter().map(|pos| self.index(*pos).map_or(0.0, |i| found[i] as f32 / 1000.0)).collect()
    }

    /// How many solid parts have void all around them.
    pub fn islands(&self) -> usize {
        let [width, height] = self.size;
        let mut left: BTreeSet<usize> =
            (0..self.cells.len()).filter(|i| self.cells[*i] == Cell::Solid).collect();
        let mut islands = 0;
        while let Some(first) = left.pop_first() {
            let (mut part, mut at_edge, mut done) = (vec![first], false, 0);
            while let Some(&i) = part.get(done) {
                done += 1;
                let (x, y) = (i % width, i / width);
                at_edge |= x == 0 || y == 0 || x + 1 == width || y + 1 == height;
                part.extend(self.beside(i).filter(|other| left.remove(other)));
            }
            islands += usize::from(!at_edge && part.len() >= ISLAND);
        }
        islands
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ways_are_as_wide_as_their_narrowest_place() {
        let mut cells = Cells::new(Rect { min: Vec2::ZERO, max: vec2(200.0, 100.0) });
        let mut void = |a, b| cells.fill(Rect::new(a, b), Cell::Void, |_| true);
        void(vec2(20.0, 20.0), vec2(80.0, 80.0));
        void(vec2(120.0, 20.0), vec2(180.0, 80.0));
        let (left, right) = (vec2(50.0, 50.0), vec2(150.0, 50.0));
        assert_eq!(cells.widest_ways(left, &[right]), [0.0]);
        cells.fill(Rect::new(vec2(70.0, 40.0), vec2(130.0, 60.0)), Cell::Void, |_| true);
        let found = cells.widest_ways(left, &[right])[0];
        assert!((9.0..=10.0).contains(&found), "{found}");
        assert_eq!(cells.islands(), 0);
        let ring = |pos: Vec2| pos.distance(left) > 12.0;
        cells.fill(Rect::new(left - 12.0, left + 12.0), Cell::Solid, |pos| !ring(pos));
        assert_eq!(cells.islands(), 1);
    }
}
