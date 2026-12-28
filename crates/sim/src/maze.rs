//! A small maze beside the landing platform, different for each seed. Placeholder.

use std::ops::RangeInclusive;

use glam::{Vec2, vec2};

use crate::Rng;

/// How many cells there are, along X and Y.
const SIZE: [usize; 2] = [6, 7];
/// Cells of the first row with a way in.
const ENTRANCES: [usize; 2] = [1, 4];
/// The first of 2 by 2 cells without walls between them.
const ROOM: [usize; 2] = [2, 3];
/// How many of the walls that aren't needed are taken out, so that there are ways around.
const LOOPS: f32 = 0.35;
/// And how many are too low to block the view.
const LOW: f32 = 0.2;
/// How many people guard it, and how many cells they walk at least.
const GUARDS: usize = 5;
const PATROL: usize = 4;

type Cell = [usize; 2];

#[derive(Clone, Copy, PartialEq)]
enum Wall {
    High,
    /// To look and shoot over.
    Low,
    None,
}

pub struct Maze {
    /// The corner at the start of the first row. Rows go towards -Y from there.
    start: Vec2,
    /// Size of a cell, from the middle of one wall to the next.
    cell: f32,
    /// Is there a wall between a cell and the next one along X, and the next row?
    walls: [[[Wall; SIZE[1]]; SIZE[0]]; 2],
    rng: Rng,
}

/// A straight wall, between two points along X or Y.
pub struct Run {
    pub along_x: bool,
    pub at: f32,
    pub range: [f32; 2],
    pub low: bool,
}

impl Maze {
    /// As wide as `width`, with the entrances at the edge that starts at `start`.
    pub fn new(seed: u64, start: Vec2, width: f32) -> Self {
        let walls = [[[Wall::High; SIZE[1]]; SIZE[0]]; 2];
        let cell = width / SIZE[0] as f32;
        let mut maze = Self { start, cell, walls, rng: Rng(seed ^ 0x3A2E) };
        let [x, y] = ROOM;
        for (a, b) in [([x, y], [x + 1, y]), ([x, y + 1], [x + 1, y + 1])] {
            *maze.wall_mut(a, b) = Wall::None;
        }
        for (a, b) in [([x, y], [x, y + 1]), ([x + 1, y], [x + 1, y + 1])] {
            *maze.wall_mut(a, b) = Wall::None;
        }
        // Dig from cell to cell until all can be reached.
        let mut reached = vec![[0, 0]];
        let mut trail = reached.clone();
        while let Some(&here) = trail.last() {
            let ways: Vec<Cell> =
                neighbours(here).into_iter().filter(|cell| !reached.contains(cell)).collect();
            if ways.is_empty() {
                trail.pop();
                continue;
            }
            let next = ways[maze.pick(ways.len())];
            *maze.wall_mut(here, next) = Wall::None;
            reached.push(next);
            trail.push(next);
        }
        for x in 0..SIZE[0] {
            for y in 0..SIZE[1] {
                for next in neighbours([x, y]) {
                    if next < [x, y] || maze.open([x, y], next) {
                        continue;
                    }
                    *maze.wall_mut([x, y], next) = match maze.rng.unit() {
                        dice if dice < LOOPS => Wall::None,
                        dice if dice < LOOPS + LOW => Wall::Low,
                        _ => Wall::High,
                    };
                }
            }
        }
        maze
    }

    fn pick(&mut self, count: usize) -> usize {
        (self.rng.unit() * count as f32) as usize % count
    }

    fn wall_mut(&mut self, a: Cell, b: Cell) -> &mut Wall {
        let [x, y] = a.min(b);
        &mut self.walls[usize::from(a[0] == b[0])][x][y]
    }

    fn open(&self, a: Cell, b: Cell) -> bool {
        let [x, y] = a.min(b);
        self.walls[usize::from(a[0] == b[0])][x][y] == Wall::None
    }

    /// From the entrances to the other end.
    pub fn depth(&self) -> f32 {
        self.cell * SIZE[1] as f32
    }

    fn corner(&self, x: usize, y: usize) -> Vec2 {
        self.start + vec2(x as f32, -(y as f32)) * self.cell
    }

    fn middle(&self, [x, y]: Cell) -> Vec2 {
        self.corner(x, y) + vec2(0.5, -0.5) * self.cell
    }

    /// Where the ways in are, along X.
    pub fn entrances(&self) -> [f32; ENTRANCES.len()] {
        ENTRANCES.map(|x| self.middle([x, 0]).x)
    }

    /// The walls inside, each as long as possible, and two low ones in the room.
    pub fn runs(&self) -> Vec<Run> {
        let mut runs = Vec::new();
        for (kind, low) in [(Wall::High, false), (Wall::Low, true)] {
            for x in 0..SIZE[0] - 1 {
                for rows in stretches(SIZE[1], |y| self.walls[0][x][y] == kind) {
                    let range =
                        [self.corner(0, *rows.end() + 1).y, self.corner(0, *rows.start()).y];
                    runs.push(Run { along_x: false, at: self.corner(x + 1, 0).x, range, low });
                }
            }
            for y in 0..SIZE[1] - 1 {
                for cells in stretches(SIZE[0], |x| self.walls[1][x][y] == kind) {
                    let range =
                        [self.corner(*cells.start(), 0).x, self.corner(*cells.end() + 1, 0).x];
                    runs.push(Run { along_x: true, at: self.corner(0, y + 1).y, range, low });
                }
            }
        }
        let room = self.corner(ROOM[0] + 1, ROOM[1] + 1);
        for (from, up) in [(-2.0, 1.1), (0.0, -1.1)] {
            let range = [room.x + from, room.x + from + 2.0];
            runs.push(Run { along_x: true, at: room.y + up, range, low: true });
        }
        runs
    }

    /// Beside the walls, to be out of the way.
    pub fn lamps(&self) -> Vec<Vec2> {
        let cells = [[1, 0], [4, 1], [0, 3], [5, 4], [1, 6], [4, 6]];
        let mut lamps = cells.map(|cell| self.middle(cell) + self.cell * 0.32).to_vec();
        lamps.push(self.corner(ROOM[0] + 1, ROOM[1] + 1));
        lamps
    }

    /// Cells by how many steps it takes to get there.
    fn steps_from(&self, start: Cell) -> Vec<(Cell, usize)> {
        let mut found = vec![(start, 0)];
        let mut next = 0;
        while let Some(&(cell, steps)) = found.get(next) {
            next += 1;
            for other in neighbours(cell) {
                if self.open(cell, other) && !found.iter().any(|(cell, _)| *cell == other) {
                    found.push((other, steps + 1));
                }
            }
        }
        found
    }

    /// Two places for each guard to walk between. None of them start close to a way in.
    pub fn patrols(&mut self) -> Vec<[Vec2; 2]> {
        let mut free: Vec<Cell> =
            (0..SIZE[0]).flat_map(|x| (2..SIZE[1]).map(move |y| [x, y])).collect();
        let mut patrols = Vec::new();
        for _ in 0..GUARDS {
            let from = free[self.pick(free.len())];
            // Not all in the same place.
            free.retain(|cell| cell[0].abs_diff(from[0]) + cell[1].abs_diff(from[1]) > 1);
            let cells = self.steps_from(from);
            let far: Vec<Cell> =
                cells.iter().filter(|(_, steps)| *steps >= PATROL).map(|(cell, _)| *cell).collect();
            let to = far[self.pick(far.len())];
            patrols.push([self.middle(from), self.middle(to)]);
        }
        patrols
    }
}

fn neighbours([x, y]: Cell) -> Vec<Cell> {
    let mut all = Vec::new();
    all.extend((x > 0).then(|| [x - 1, y]));
    all.extend((x + 1 < SIZE[0]).then(|| [x + 1, y]));
    all.extend((y > 0).then(|| [x, y - 1]));
    all.extend((y + 1 < SIZE[1]).then(|| [x, y + 1]));
    all
}

/// Where something is true for several numbers in a row.
fn stretches(count: usize, is: impl Fn(usize) -> bool) -> Vec<RangeInclusive<usize>> {
    let mut all: Vec<RangeInclusive<usize>> = Vec::new();
    for i in (0..count).filter(|i| is(*i)) {
        match all.last_mut().filter(|last| *last.end() + 1 == i) {
            Some(last) => *last = *last.start()..=i,
            None => all.push(i..=i),
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_maze_can_be_explored_and_has_guards() {
        for seed in 0..500 {
            let mut maze = Maze::new(seed, Vec2::ZERO, 19.0);
            assert_eq!(maze.steps_from([0, 0]).len(), SIZE[0] * SIZE[1], "seed {seed}");
            let patrols = maze.patrols();
            assert_eq!(patrols.len(), GUARDS);
            assert!(patrols.iter().all(|[from, _]| from.y < -maze.cell * 2.0));
        }
    }
}
