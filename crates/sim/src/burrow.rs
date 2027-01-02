//! Floors dug into something solid, like the streets of Maintenance Access. There can be kilometres of them, so
//! unlike in the rest of a `Layout`, walls aren't listed. They are wherever a floor ends, and nothing can
//! break them.

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::{
    Furniture, Gates, Ledge, NavMesh, NavPolygon, Rect, Slat, StreetDoor,
    doors::POST,
    grid::Grid,
    shapes::{self, Shape},
};

/// Thin, as there is something solid behind them.
const THICKNESS: f32 = 0.04;
/// Walls shorter than this are gaps that nobody could see through.
const SHORTEST: f32 = 0.02;
/// How close the middle of a person gets to walls. Less than `AGENT_RADIUS`, as streets are narrow: this is about half as
/// wide as people are drawn.
const CLOSEST: f32 = 0.25;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Burrow {
    /// People get from one to another where they overlap by at least the width of a person.
    pub floors: Vec<Slat>,
    /// Floors that stick out into the open, to the left of their `along`. Ships bump into them.
    pub platforms: Vec<Slat>,
    /// Where there is nothing beside the floors, so no walls, and people fall.
    pub open: Vec<Slat>,
    /// Edges of floors that have something solid beside them after all, with the floor to the left.
    pub shut: Vec<[Vec2; 2]>,
    /// The outside of whatever it is dug into. Floors that reach it make holes in it.
    pub cliffs: Vec<[Vec2; 2]>,
    /// Their numbers are those of their gates. Whether they are
    /// open is in the `Door` component.
    pub doors: Vec<StreetDoor>,
    /// In rooms. People walk around it, and bullets hit it, but everybody sees over it.
    pub furniture: Vec<Furniture>,
}

/// The walls of a `Burrow`.
#[derive(Clone, Debug, PartialEq)]
pub struct Tunnels {
    /// Those of floors have the floor to the left of their `along`. Then comes the outside of what it is dug into, and last
    /// the posts of doors.
    pub walls: Vec<Slat>,
    /// How many belong to floors.
    pub inside: usize,
    grid: Grid,
    /// Where each door can be while it moves, by its number.
    doors: Grid,
}

/// Around a slat that is turned.
pub fn around(slat: &Slat) -> Rect {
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
pub(crate) fn without<'a>(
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

    /// On both sides of each door, against the walls.
    pub fn posts(&self) -> impl Iterator<Item = Slat> {
        self.doors.iter().flat_map(StreetDoor::posts)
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
        for [a, b] in &self.shut {
            let (dir, length) = (*b - *a).normalize_and_length();
            let near = grid.near(Rect { min: a.min(*b), max: a.max(*b) }.grow(0.1));
            let out = -dir.perp();
            let left = without(*a + out * 0.01, dir, length, near.iter().map(|i| &floors[*i]));
            walls.extend(left.into_iter().map(|ends| wall(ends, out)));
        }
        let inside = walls.len();
        for [a, b] in &self.cliffs {
            let (dir, length) = (*b - *a).normalize_and_length();
            let near = grid.near(Rect { min: a.min(*b), max: a.max(*b) }.grow(0.1));
            let left = without(*a, dir, length, near.iter().map(|i| &floors[*i]));
            walls.extend(left.into_iter().map(|ends| wall(ends, Vec2::ZERO)));
        }
        walls.extend(self.posts());
        let grid = Grid::new(&Vec::from_iter(walls.iter().map(around)));
        let doors = self.doors.iter().map(|door| around(&door.reach()));
        Tunnels { walls, inside, grid, doors: Grid::new(&Vec::from_iter(doors)) }
    }

    pub(crate) fn nav_mesh(&self) -> NavMesh {
        let polygon = |shape: &[Vec2]| NavPolygon {
            deck: 0,
            gates: Vec::new(),
            corners: shape.iter().map(|corner| corner.extend(0.0)).collect(),
        };
        // Away from the walls of each floor, so routes never touch any. Only up to the very edge at the
        // open side.
        let platforms = self.platforms.iter().map(|floor| Slat {
            middle: floor.middle + floor.along.perp() * CLOSEST * 0.5,
            half: floor.half - Vec2::new(1.0, 0.5) * CLOSEST,
            ..*floor
        });
        let floors = self.floors.iter().map(|floor| floor.grow(-CLOSEST));
        // They come first, so that the floors they are on are cut in two.
        // Also where heavy ones swing, which is as narrow as between the posts.
        let doors = self.doors.iter().enumerate().flat_map(|(i, door)| {
            let (shape, beside) = (door.shape, door.beside());
            let reach = POST.x + CLOSEST;
            let swing = door.swing() * 0.5;
            let part = |off: f32, half: f32| Slat {
                middle: shape.middle + shape.along.perp() * off,
                half: Vec2::new(shape.half.x - CLOSEST, half),
                ..shape
            };
            let swings = (swing > 0.0).then(|| (part(reach + swing, swing), Vec::new(), beside));
            [(part(0.0, reach), vec![i as u32], beside)].into_iter().chain(swings)
        });
        let doors: Vec<(Slat, Vec<u32>, f32)> = doors.collect();
        let all: Vec<Slat> =
            doors.iter().map(|door| door.0).chain(platforms).chain(floors).collect();
        let grid = Grid::new(&Vec::from_iter(all.iter().map(around)));
        let shapes: Vec<Shape> = all.iter().map(|slat| slat.corners().to_vec()).collect();
        let furniture: Vec<Slat> =
            self.furniture.iter().map(|piece| piece.shape.grow(CLOSEST)).collect();
        let in_rooms = Grid::new(&Vec::from_iter(furniture.iter().map(around)));
        let furniture: Vec<Shape> = furniture.iter().map(|slat| slat.corners().to_vec()).collect();
        let mut polygons = Vec::new();
        for (i, shape) in shapes.iter().enumerate() {
            // They must not overlap, so each only gets what is left of it.
            let near = grid.near(around(&all[i]));
            let before = near.iter().take_while(|other| **other < i).map(|other| &shapes[*other]);
            if let Some((_, gates, beside)) = doors.get(i) {
                // Only between the posts, but nothing else gets what is beside them.
                let between = all[i].half - Vec2::new(*beside, 0.0);
                let corners = Slat { half: between, ..all[i] }.corners();
                polygons.push(NavPolygon { gates: gates.clone(), ..polygon(&corners) });
                continue;
            }
            let left = shapes::cut_all(vec![shape.clone()], before);
            let solid = in_rooms.near(around(&all[i])).into_iter().map(|i| &furniture[i]);
            let left = shapes::cut_all(left, solid);
            polygons.extend(left.iter().map(|shape| polygon(shape)));
        }
        let ledges =
            self.open.iter().map(|open| Ledge { area: polygon(&open.corners()), outside: true });
        let grounds = Some(Grounds::new(self));
        NavMesh { ledges: ledges.collect(), grounds, ..NavMesh::new(polygons) }
    }
}

/// Where people walk in a `Burrow`: they are circles, which slide along its walls.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Grounds {
    /// The platforms come first.
    floors: Vec<Slat>,
    platforms: usize,
    grid: Grid,
    tunnels: Tunnels,
    doors: Vec<Slat>,
    furniture: Vec<Slat>,
    in_rooms: Grid,
}

impl Grounds {
    fn new(burrow: &Burrow) -> Self {
        let floors: Vec<Slat> = burrow.all_floors().copied().collect();
        let grid = Grid::new(&Vec::from_iter(floors.iter().map(around)));
        let furniture: Vec<Slat> = burrow.furniture.iter().map(|piece| piece.shape).collect();
        Self {
            in_rooms: Grid::new(&Vec::from_iter(furniture.iter().map(around))),
            furniture,
            floors,
            platforms: burrow.platforms.len(),
            grid,
            tunnels: burrow.tunnels(),
            doors: burrow.doors.iter().map(|door| door.shape).collect(),
        }
    }

    /// Where someone gets to. `leaves` are doors that are open but still somewhere.
    pub fn walk(&self, from: Vec2, step: Vec2, gates: &Gates, leaves: &[Slat]) -> Vec2 {
        /// Shorter than `CLOSEST`, so that nobody gets to the other side of a wall.
        const PART: f32 = 0.1;
        let count = (step.length() / PART).ceil();
        let mut pos = from;
        let reach = step.length() + CLOSEST * 2.0;
        let doors = self.doors.iter().enumerate();
        let shut =
            doors.filter(|(i, door)| !gates.is_open(*i as u32) && door.distance(from) < reach);
        let leaves = leaves.iter().filter(|leaf| leaf.distance(from) < reach);
        let shut: Vec<Slat> = shut.map(|(_, door)| door).chain(leaves).copied().collect();
        for _ in 0..count as usize {
            let next = self.on_floor(self.beside_walls(pos + step / count, &shut));
            // Where it is too narrow, there is no such place.
            let gap = self.gap(next, &shut);
            if gap < CLOSEST - 0.01 && gap < self.gap(pos, &shut) {
                break;
            }
            pos = next;
        }
        pos
    }

    /// Is there a floor right here? `platforms` stick out into the open, and the others are streets.
    pub fn is_floor(&self, pos: Vec2, platforms: bool) -> bool {
        let near = self.grid.near(Rect { min: pos, max: pos });
        let first = if platforms { 0 } else { self.platforms };
        near.into_iter().any(|i| i >= first && self.floors[i].contains(pos))
    }

    /// Those close to a place, with furniture, and all doors that are shut.
    fn walls<'a>(&'a self, pos: Vec2, shut: &'a [Slat]) -> impl Iterator<Item = &'a Slat> {
        let area = Rect { min: pos, max: pos }.grow(CLOSEST);
        let furniture = self.in_rooms.near(area).into_iter().map(|i| &self.furniture[i]);
        let walls = self.tunnels.near(area).into_iter().map(|i| &self.tunnels.walls[i]);
        walls.chain(furniture).chain(shut)
    }

    /// How far it is to the closest wall, if one is close.
    fn gap(&self, pos: Vec2, shut: &[Slat]) -> f32 {
        self.walls(pos, shut).map(|wall| wall.distance(pos)).fold(CLOSEST, f32::min)
    }

    /// Pushed out of all walls.
    fn beside_walls(&self, mut pos: Vec2, shut: &[Slat]) -> Vec2 {
        // Out of one can be into another.
        for _ in 0..8 {
            let mut moved = false;
            for wall in self.walls(pos, shut) {
                let at = closest(wall, pos);
                let (out, distance) = (pos - at).normalize_and_length();
                if distance > 0.0 && distance < CLOSEST - 1e-4 {
                    pos = at + out * CLOSEST;
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
        pos
    }

    /// Back to the edge, if there is no floor.
    fn on_floor(&self, pos: Vec2) -> Vec2 {
        let near = self.grid.near(Rect { min: pos, max: pos }.grow(1.0));
        let places = near.into_iter().map(|i| closest(&self.floors[i], pos));
        places
            .min_by(|a, b| a.distance_squared(pos).total_cmp(&b.distance_squared(pos)))
            .unwrap_or(pos)
    }
}

/// Like `Grid::raycast`, for a line in any direction.
fn raycast_box(
    grid: &Grid,
    origin: Vec3,
    dir: Vec3,
    max: f32,
    hit: impl Fn(usize) -> Option<f32>,
) -> Option<f32> {
    let (flat, speed) = dir.truncate().normalize_and_length();
    if speed < 1e-6 {
        return None;
    }
    let hit = |i: usize| hit(i).map(|distance| distance * speed);
    let longest = max * speed;
    let far = grid.raycast(origin.truncate(), flat, longest, hit);
    // Not by comparing distances along `dir`, where rounding errors could make something out of nothing.
    (far < longest).then_some(far / speed)
}

/// The closest point on or in a slat.
fn closest(slat: &Slat, pos: Vec2) -> Vec2 {
    let off = Vec2::new(slat.along.x, -slat.along.y).rotate(pos - slat.middle);
    slat.middle + slat.along.rotate(off.clamp(-slat.half, slat.half))
}

impl Tunnels {
    /// Distance to the first wall, or `max`.
    #[cfg(test)]
    pub(crate) fn raycast(&self, origin: Vec2, dir: Vec2, max: f32) -> f32 {
        self.grid.raycast(origin, dir, max, |i| self.walls[i].raycast(origin, dir))
    }

    /// Distance to the first wall along a line in any direction, if one is closer than `max`, when walls are that high.
    pub(crate) fn raycast_box(&self, origin: Vec3, dir: Vec3, max: f32, top: f32) -> Option<f32> {
        raycast_box(&self.grid, origin, dir, max, |i| {
            self.walls[i].raycast_box(origin, dir, 0.0, top)
        })
    }

    /// The same for doors. `hit` says how far away each is now, by its number.
    pub(crate) fn raycast_doors(
        &self,
        origin: Vec3,
        dir: Vec3,
        max: f32,
        hit: impl Fn(usize) -> Option<f32>,
    ) -> Option<f32> {
        raycast_box(&self.doors, origin, dir, max, hit)
    }

    /// The numbers of the walls that could be in this area.
    pub fn near(&self, area: Rect) -> Vec<usize> {
        self.grid.near(area)
    }
}
