//! Floors dug into something solid, like the streets of Maintenance Access. There can be kilometres of them, so
//! unlike in the rest of a `Layout`, walls aren't listed. They are wherever a floor ends, and nothing can
//! break them.

use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::{
    AGENT_RADIUS, Ledge, NavMesh, NavPolygon, Rect, Slat,
    grid::Grid,
    shapes::{self, Shape},
};

/// Thin, as there is something solid behind them.
const THICKNESS: f32 = 0.04;
/// Walls shorter than this are gaps that nobody could see through.
const SHORTEST: f32 = 0.02;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Burrow {
    /// People get from one to another where they overlap by at least the width of a person.
    pub floors: Vec<Slat>,
    /// Floors that stick out into the open, to the left of their `along`. Ships bump into them.
    pub platforms: Vec<Slat>,
    /// Where there is nothing beside the floors, so no walls, and people fall.
    pub open: Vec<Slat>,
    /// The outside of whatever it is dug into. Floors that reach it make holes in it.
    pub cliffs: Vec<[Vec2; 2]>,
}

/// The walls of a `Burrow`.
#[derive(Clone, Debug, PartialEq)]
pub struct Tunnels {
    /// Those of floors have the floor to the left of their `along`. The outside of what it is dug into comes last.
    pub walls: Vec<Slat>,
    /// How many belong to floors.
    pub inside: usize,
    grid: Grid,
}

/// Around a slat that is turned.
pub(crate) fn around(slat: &Slat) -> Rect {
    let reach = slat.along.abs() * slat.half.x + slat.along.perp().abs() * slat.half.y;
    Rect { min: slat.middle - reach, max: slat.middle + reach }
}

/// Which part of a line is inside of a slat, in metres from its start.
fn within(slat: &Slat, start: Vec2, dir: Vec2, length: f32) -> Option<[f32; 2]> {
    let (mut near, mut far) = (0.0_f32, length);
    for (axis, half) in [(slat.along, slat.half.x), (slat.along.perp(), slat.half.y)] {
        let (at, speed) = ((start - slat.middle).dot(axis), dir.dot(axis));
        if speed.abs() < 1e-6 {
            if at.abs() > half {
                return None;
            }
        } else {
            let (a, b) = ((-half - at) / speed, (half - at) / speed);
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
    }
    (near < far).then_some([near, far])
}

/// The parts of a line that are in none of these.
fn without<'a>(
    start: Vec2,
    dir: Vec2,
    length: f32,
    holes: impl Iterator<Item = &'a Slat>,
) -> Vec<[Vec2; 2]> {
    let mut holes: Vec<[f32; 2]> =
        holes.filter_map(|hole| within(hole, start, dir, length)).collect();
    holes.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let (mut left, mut at) = (Vec::new(), 0.0);
    for [from, to] in holes.into_iter().chain([[length, length]]) {
        if from - at > SHORTEST {
            left.push([start + dir * at, start + dir * from]);
        }
        at = at.max(to);
    }
    left
}

impl Burrow {
    /// All floors, with the platforms first.
    pub fn all_floors(&self) -> impl Iterator<Item = &Slat> {
        self.platforms.iter().chain(&self.floors)
    }

    pub(crate) fn tunnels(&self) -> Tunnels {
        let floors: Vec<Slat> = self.all_floors().copied().collect();
        let grid = Grid::new(&Vec::from_iter(floors.iter().map(around)));
        let mut walls = Vec::new();
        let wall = |[a, b]: [Vec2; 2], out: Vec2| {
            let wall = Slat::between(a, b, THICKNESS);
            let half = wall.half + Vec2::new(THICKNESS * 0.5, 0.0);
            Slat { middle: wall.middle + out * THICKNESS * 0.5, half, ..wall }
        };
        for (i, floor) in floors.iter().enumerate() {
            let near = grid.near(around(floor).grow(0.1));
            for (a, b) in shapes::edges(&floor.corners()) {
                let (dir, length) = (b - a).normalize_and_length();
                let out = -dir.perp();
                let others = near.iter().filter(|other| **other != i).map(|other| &floors[*other]);
                // Just outside of it, so floors that only touch it count too.
                let left = without(a + out * 0.01, dir, length, others.chain(&self.open));
                walls.extend(left.into_iter().map(|ends| wall(ends, out)));
            }
        }
        let inside = walls.len();
        for [a, b] in &self.cliffs {
            let (dir, length) = (*b - *a).normalize_and_length();
            let near = grid.near(Rect { min: a.min(*b), max: a.max(*b) }.grow(0.1));
            let left = without(*a, dir, length, near.iter().map(|i| &floors[*i]));
            walls.extend(left.into_iter().map(|ends| wall(ends, Vec2::ZERO)));
        }
        let grid = Grid::new(&Vec::from_iter(walls.iter().map(around)));
        Tunnels { walls, inside, grid }
    }

    pub(crate) fn nav_mesh(&self) -> NavMesh {
        let polygon = |shape: &[Vec2]| NavPolygon {
            deck: 0,
            gates: Vec::new(),
            corners: shape.iter().map(|corner| corner.extend(0.0)).collect(),
        };
        // Up to the very edge at the open side.
        let platforms = self.platforms.iter().map(|floor| Slat {
            middle: floor.middle + floor.along.perp() * AGENT_RADIUS * 0.5,
            half: floor.half - Vec2::new(1.0, 0.5) * AGENT_RADIUS,
            ..*floor
        });
        let floors = self.floors.iter().map(|floor| floor.grow(-AGENT_RADIUS));
        let all: Vec<Slat> = platforms.chain(floors).collect();
        let grid = Grid::new(&Vec::from_iter(all.iter().map(around)));
        let shapes: Vec<Shape> = all.iter().map(|slat| slat.corners().to_vec()).collect();
        let mut polygons = Vec::new();
        for (i, shape) in shapes.iter().enumerate() {
            // They must not overlap, so each only gets what is left of it.
            let near = grid.near(around(&all[i]));
            let before = near.iter().take_while(|other| **other < i).map(|other| &shapes[*other]);
            let left = shapes::cut_all(vec![shape.clone()], before);
            polygons.extend(left.iter().map(|shape| polygon(shape)));
        }
        let ledges =
            self.open.iter().map(|open| Ledge { area: polygon(&open.corners()), outside: true });
        NavMesh { ledges: ledges.collect(), ..NavMesh::new(polygons) }
    }
}

impl Tunnels {
    /// Distance to the first wall, or `max`.
    pub(crate) fn raycast(&self, origin: Vec2, dir: Vec2, max: f32) -> f32 {
        self.grid.raycast(origin, dir, max, |i| self.walls[i].raycast(origin, dir))
    }

    /// The same for a line in any direction, when walls are that high.
    pub(crate) fn raycast_box(
        &self,
        origin: glam::Vec3,
        dir: glam::Vec3,
        max: f32,
        top: f32,
    ) -> f32 {
        let (flat, speed) = dir.truncate().normalize_and_length();
        if speed < 1e-6 {
            return max;
        }
        let hit = |i: usize| {
            self.walls[i].raycast_box(origin, dir, 0.0, top).map(|distance| distance * speed)
        };
        (self.grid.raycast(origin.truncate(), flat, max * speed, hit) / speed).min(max)
    }

    /// The numbers of the walls that could be in this area.
    pub fn near(&self, area: Rect) -> Vec<usize> {
        self.grid.near(area)
    }
}
