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

    /// Few boxes that cover all squares of a kind, and nothing else. They touch, but never overlap.
    pub fn boxes(&self, cell: Cell) -> Vec<Rect> {
        let [width, height] = self.size;
        let mut left: Vec<bool> = self.cells.iter().map(|c| *c == cell).collect();
        let mut boxes = Vec::new();
        for i in 0..left.len() {
            if !left[i] {
                continue;
            }
            let (x, y) = (i % width, i / width);
            // As wide as possible, and then as long as that fits.
            let wide = (x..width).take_while(|x| left[y * width + x]).count();
            let is_free = |y: &usize| left[y * width + x..][..wide].iter().all(|free| *free);
            let long = (y..height).take_while(is_free).count();
            for row in y..y + long {
                left[row * width + x..][..wide].fill(false);
            }
            let min = self.min + vec2(x as f32, y as f32) * CELL;
            boxes.push(Rect { min, max: min + vec2(wide as f32, long as f32) * CELL });
        }
        boxes
    }

    /// Straight lines where the void ends, and for each the direction towards the void.
    pub fn edges(&self) -> Vec<([Vec2; 2], Vec2)> {
        let mut edges = Vec::new();
        for (axis, along) in [(0, Vec2::X), (1, Vec2::Y)] {
            let out = Vec2::ONE - along;
            let (length, lines) = (self.size[axis], self.size[1 - axis]);
            let is_void = |at: usize, line: Option<usize>| {
                line.filter(|line| *line < lines).is_some_and(|line| {
                    let i = if axis == 0 { line * length + at } else { at * lines + line };
                    self.cells[i] == Cell::Void
                })
            };
            for line in 0..=lines {
                // Where the current one started, and on which side of it the void is.
                let mut run: Option<(usize, f32)> = None;
                for at in 0..=length {
                    let sides = [line.checked_sub(1), Some(line)];
                    let side = match sides.map(|line| at < length && is_void(at, line)) {
                        [false, true] => Some(1.0),
                        [true, false] => Some(-1.0),
                        _ => None,
                    };
                    if run.map(|(_, side)| side) == side {
                        continue;
                    }
                    if let Some((from, side)) = run {
                        let place =
                            |at: usize| self.min + (along * at as f32 + out * line as f32) * CELL;
                        edges.push(([place(from), place(at)], out * side));
                    }
                    run = side.map(|side| (at, side));
                }
            }
        }
        edges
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

    #[test]
    fn boxes_cover_everything_solid_once_and_edges_go_around_the_void() {
        let mut cells = Cells::new(Rect { min: vec2(-40.0, -20.0), max: vec2(40.0, 60.0) });
        cells.fill(Rect::new(vec2(-20.0, 0.0), vec2(12.0, 24.0)), Cell::Void, |_| true);
        cells.fill(Rect::new(vec2(0.0, 20.0), vec2(40.0, 40.0)), Cell::Void, |_| true);
        let boxes = cells.boxes(Cell::Solid);
        for i in 0..cells.cells.len() {
            let pos = cells.middle(i);
            let covered = boxes.iter().filter(|rect| rect.contains(pos)).count();
            assert_eq!(covered, usize::from(cells.cells[i] == Cell::Solid), "{pos}");
        }
        let edges = cells.edges();
        for ([from, to], out) in &edges {
            let middle = from.midpoint(*to);
            assert_eq!(cells.at(middle + *out), Cell::Void);
            assert_eq!(cells.at(middle - *out), Cell::Solid);
        }
        let length: f32 = edges.iter().map(|([from, to], _)| from.distance(*to)).sum();
        assert_eq!(length, 2.0 * (60.0 + 40.0));
        assert_eq!(edges.len(), 8);
    }
}
