//! Rooms beside the streets of Maintenance Access. There are more of them where it is far to the next dock,
//! and at the ends of streets that go nowhere else. A few are special. Most blocks have none.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
};

use glam::Vec2;

use super::{Furniture, Street, Streets};
use crate::{AGENT_RADIUS, Cell, Cells, Rect, Rng, Slat};

/// There is one room for this many metres of streets, about.
const STREET_PER_ROOM: f32 = 190.0;
/// How long rooms are along the street, and how deep.
const SIZE: [[f32; 2]; 2] = [[3.5, 9.0], [3.5, 8.0]];
const SPECIAL_SIZE: [[f32; 2]; 2] = [[8.0, 13.0], [8.0, 12.0]];
const SPECIAL: [u32; 2] = [2, 4];
const SPECIAL_APART: f32 = 110.0;
/// Special rooms are at streets that are further away from docks than this part of all others.
const SPECIAL_FAR: f32 = 0.6;
/// How likely there is a room where a street just ends.
const AT_ENDS: f32 = 0.35;
/// How likely a street close to a dock is good enough for a room. Those this far away always are.
const CLOSE: f32 = 0.25;
const FAR: f32 = 220.0;
/// Between rooms, streets and each other.
pub(super) const WALL: f32 = 0.5;
const TO_VOID: f32 = 2.5;
pub(super) const DOOR: f32 = 1.2;
/// Between a door and the corners of its room.
const BESIDE_DOOR: f32 = 0.3;

/// How likely there is something in the corner of a room next to a dock, and `FAR` away.
const RESOURCES: [f32; 2] = [0.15, 0.5];
const SPECIAL_RESOURCES: f32 = 0.8;
/// From the walls to what is in a corner.
const IN_CORNER: f32 = 0.8;

#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    /// Without its walls.
    pub shape: Slat,
    /// From the middle of the street, or its end, to the room.
    pub door: Street,
    /// For something that isn't found everywhere, like what opens an exit.
    pub special: bool,
    /// How far people walk to the door from the closest dock, in metres.
    pub from_dock: f32,
    /// Where resources could be. What they are is decided later.
    pub resources: Vec<Vec2>,
    pub furniture: Vec<Furniture>,
}

/// How people get around, from the docks.
struct Walks {
    /// For both ends of each street, in the same order.
    to_ends: Vec<[f32; 2]>,
    /// Ends that no other street has, but not at the void.
    loose: Vec<(usize, usize)>,
}

impl Walks {
    fn new(streets: &Streets) -> Self {
        let key = |pos: Vec2| pos.to_array().map(f32::to_bits);
        let mut uses: BTreeMap<[u32; 2], Vec<usize>> = BTreeMap::new();
        for (i, street) in streets.streets.iter().enumerate() {
            street.ends.iter().for_each(|end| uses.entry(key(*end)).or_default().push(i));
        }
        // In millimetres, as floats can't be sorted.
        let mut found: BTreeMap<[u32; 2], u32> = BTreeMap::new();
        let mut next: BinaryHeap<_> =
            streets.docks.iter().map(|dock| Reverse((0, key(dock.opening)))).collect();
        while let Some(Reverse((distance, at))) = next.pop() {
            if found.contains_key(&at) {
                continue;
            }
            found.insert(at, distance);
            for street in uses.get(&at).into_iter().flatten().map(|i| &streets.streets[*i]) {
                let length = (street.length() * 1000.0) as u32;
                next.extend(street.ends.map(|end| Reverse((distance + length, key(end)))));
            }
        }
        let to_ends = streets.streets.iter().map(|street| {
            street.ends.map(|end| found.get(&key(end)).map_or(f32::MAX, |d| *d as f32 / 1000.0))
        });
        let ends = (0..streets.streets.len()).flat_map(|i| [(i, 0), (i, 1)]);
        let loose = ends.filter(|(i, end)| {
            let pos = streets.streets[*i].ends[*end];
            uses[&key(pos)].len() == 1 && !streets.openings.contains(&pos)
        });
        Self { to_ends: to_ends.collect(), loose: loose.collect() }
    }

    /// To a place on a street, this far from its start.
    fn to(&self, street: usize, at: f32, length: f32) -> f32 {
        let [a, b] = self.to_ends[street];
        (a + at).min(b + length - at)
    }
}

/// `rng` decides where rooms are, and `luck` what is in them.
pub(super) fn place(
    bounds: Rect,
    cells: &Cells,
    streets: &Streets,
    rng: &mut Rng,
    luck: &mut Rng,
) -> Vec<Room> {
    let walks = Walks::new(streets);
    let mut plan = Plan { bounds, cells, streets, walks, rooms: Vec::new() };
    plan.add_special(rng);
    plan.add_at_ends(rng);
    plan.add_others(rng);
    let mut rooms = plan.rooms;
    rooms.iter_mut().for_each(|room| room.add_resources(luck));
    rooms
}

struct Plan<'a> {
    bounds: Rect,
    cells: &'a Cells,
    streets: &'a Streets,
    walks: Walks,
    rooms: Vec<Room>,
}

impl Plan<'_> {
    fn add_special(&mut self, rng: &mut Rng) {
        let count = SPECIAL[0] + rng.below(SPECIAL[1] - SPECIAL[0] + 1);
        let mut distances: Vec<f32> = self.walks.to_ends.iter().map(|ends| ends[0]).collect();
        distances.sort_by(f32::total_cmp);
        let Some(far) = distances.get((distances.len() as f32 * SPECIAL_FAR) as usize) else {
            return;
        };
        let far = *far;
        // If there is no space for large ones, smaller and closer ones have to do.
        for tries in 0..1500 {
            let ease = (tries as f32 / 1000.0).min(1.0);
            let Some(mut room) = self.beside(SPECIAL_SIZE, 1.0 - ease * 0.45, rng) else {
                continue;
            };
            let middle = room.shape.middle;
            let apart = SPECIAL_APART * (1.0 - ease * 0.6);
            let alone = self.rooms.iter().all(|other| other.shape.middle.distance(middle) > apart);
            if alone && room.from_dock > far * (1.0 - ease) {
                room.special = true;
                self.rooms.push(room);
            }
            if self.rooms.len() == count as usize {
                break;
            }
        }
    }

    fn add_at_ends(&mut self, rng: &mut Rng) {
        for (street, end) in std::mem::take(&mut self.walks.loose) {
            if rng.unit() > AT_ENDS {
                continue;
            }
            for _ in 0..6 {
                if let Some(room) = self.at_end(street, end, rng) {
                    self.rooms.push(room);
                    break;
                }
            }
        }
    }

    fn add_others(&mut self, rng: &mut Rng) {
        let count = self.rooms.len() + (self.streets.length() / STREET_PER_ROOM) as usize;
        for _ in 0..count * 40 {
            if self.rooms.len() >= count {
                break;
            }
            let Some(room) = self.beside(SIZE, 1.0, rng) else { continue };
            if rng.unit() < CLOSE + (1.0 - CLOSE) * room.from_dock / FAR {
                self.rooms.push(room);
            }
        }
    }

    /// Somewhere at the side of any street.
    fn beside(&self, size: [[f32; 2]; 2], scale: f32, rng: &mut Rng) -> Option<Room> {
        let i = rng.below(self.streets.streets.len() as u32) as usize;
        let side = if rng.below(2) == 0 { 1.0 } else { -1.0 };
        let half = size.map(|[min, max]| rng.range(min, max) * scale * 0.5);
        let half = Vec2::from_array(half);
        let (door_at, room_at) = (rng.unit(), rng.unit());
        let street = self.streets.streets[i];
        let (along, length) = (street.ends[1] - street.ends[0]).normalize_and_length();
        // Doors aren't in the corners of streets.
        let from_end = DOOR * 0.5 + street.width;
        if length < from_end * 2.0
            || self.streets.is_crossing(i)
            || self.streets.openings.contains(&street.ends[1])
        {
            return None;
        }
        let at = from_end + (length - from_end * 2.0) * door_at;
        let out = along.perp() * side;
        let off = (half.x - DOOR * 0.5 - BESIDE_DOOR) * (room_at * 2.0 - 1.0);
        let start = street.ends[0] + along * at;
        let edge = start + out * (street.width * 0.5 + WALL);
        let shape = Slat { middle: edge + out * half.y + along * off, along, half };
        let from_dock = self.walks.to(i, at, length);
        self.fits(&shape).then(|| Room::new(shape, [start, edge], from_dock))
    }

    /// Straight ahead where a street stops.
    fn at_end(&self, street: usize, end: usize, rng: &mut Rng) -> Option<Room> {
        let Street { ends, width } = self.streets.streets[street];
        let half = Vec2::from_array(SIZE.map(|[min, max]| rng.range(min, max) * 0.5));
        let out = (ends[end] - ends[1 - end]).normalize_or_zero();
        let edge = ends[end] + out * (width * 0.5 + WALL);
        let shape = Slat { middle: edge + out * half.y, along: out.perp(), half };
        let from_dock = self.walks.to_ends[street][end];
        self.fits(&shape).then(|| Room::new(shape, [ends[end], edge], from_dock))
    }

    /// Is everything solid there, and also a bit around it?
    fn fits(&self, shape: &Slat) -> bool {
        let around = shape.grow(TO_VOID);
        let steps = (around.half * 2.0 / 1.5).ceil();
        let solid = (0..=steps.x as usize).all(|x| {
            (0..=steps.y as usize).all(|y| {
                let part = Vec2::new(x as f32, y as f32) / steps * 2.0 - 1.0;
                let pos = around.middle + around.along.rotate(part * around.half);
                self.bounds.contains(pos) && self.cells.at(pos) == Cell::Solid
            })
        });
        // Its own street is exactly one wall away.
        let walls = shape.grow(WALL - 0.01);
        solid
            && self.streets.streets.iter().all(|street| !overlap(&walls, &street.floor()))
            && self.streets.docks.iter().all(|dock| !overlap(&walls, &dock.platform))
            && self
                .rooms
                .iter()
                .all(|room| !overlap(&walls, &room.shape) && !overlap(&walls, &room.door.floor()))
    }
}

impl Room {
    fn new(shape: Slat, door: [Vec2; 2], from_dock: f32) -> Self {
        let door = Street { ends: door, width: DOOR };
        Self {
            shape,
            door,
            special: false,
            from_dock,
            resources: Vec::new(),
            furniture: Vec::new(),
        }
    }

    fn add_resources(&mut self, luck: &mut Rng) {
        let far = (self.from_dock / FAR).min(1.0);
        let likely = match self.special {
            true => SPECIAL_RESOURCES,
            false => RESOURCES[0] + (RESOURCES[1] - RESOURCES[0]) * far,
        };
        for corner in self.shape.grow(-IN_CORNER).corners() {
            let lucky = luck.unit() < likely;
            // Not in the way of whoever comes in.
            if lucky && corner.distance(self.door.ends[1]) > DOOR * 0.5 + AGENT_RADIUS {
                self.resources.push(corner);
            }
        }
    }
}

/// Do they have any place in common?
pub(super) fn overlap(a: &Slat, b: &Slat) -> bool {
    let reach = a.half.length() + b.half.length();
    if a.middle.distance_squared(b.middle) > reach * reach {
        return false;
    }
    let corners = [a, b].map(Slat::corners);
    [a.along, a.along.perp(), b.along, b.along.perp()].into_iter().all(|axis| {
        let [a, b] = corners.map(|corners| {
            let along = corners.map(|corner| corner.dot(axis));
            let min = along.into_iter().fold(f32::INFINITY, f32::min);
            (min, along.into_iter().fold(f32::NEG_INFINITY, f32::max))
        });
        a.0 < b.1 && b.0 < a.1
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Biome, Passages, SectorNode};

    fn all() -> impl Iterator<Item = (u64, Passages)> {
        let node = |seed| SectorNode { seed, biome: Biome::MaintenanceAccess, depth: 2 };
        (0..60).map(move |seed| (seed, Passages::new(node(seed))))
    }

    #[test]
    fn rooms_only_touch_their_own_street_at_the_door() {
        for (seed, map) in all() {
            for (i, room) in map.rooms.iter().enumerate() {
                let near = map
                    .streets
                    .streets
                    .iter()
                    .filter(|street| overlap(&room.shape.grow(WALL * 0.9), &street.floor()));
                assert_eq!(near.count(), 0, "{seed}");
                let doors = map.streets.streets.iter();
                assert!(
                    doors.filter(|street| overlap(&room.door.floor(), &street.floor())).count() > 0
                );
                assert!(room.shape.distance(room.door.ends[1]) < 0.01, "{seed}");
                for other in &map.rooms[..i] {
                    assert!(!overlap(&room.shape, &other.shape), "{seed}");
                    assert!(!overlap(&room.shape, &other.door.floor()), "{seed}");
                }
                for corner in room.shape.corners() {
                    assert_eq!(map.cells.at(corner), Cell::Solid, "{seed}");
                }
            }
        }
    }

    #[test]
    fn there_are_special_rooms_and_resources_in_every_sector() {
        let (mut close, mut far) = ([0.0; 2], [0.0; 2]);
        for (seed, map) in all() {
            let special = map.rooms.iter().filter(|room| room.special).count();
            assert!((SPECIAL[0]..=SPECIAL[1]).contains(&(special as u32)), "{seed}: {special}");
            assert!(map.rooms.len() > 15, "{seed}: {}", map.rooms.len());
            for room in &map.rooms {
                assert!(room.from_dock < 5000.0, "{seed}: nobody gets there");
                let inside = |pos: &Vec2| room.shape.contains(*pos);
                assert!(room.resources.iter().all(inside), "{seed}");
                let which = if room.from_dock < FAR * 0.5 { &mut close } else { &mut far };
                if !room.special {
                    which[0] += room.resources.len() as f32;
                    which[1] += 1.0;
                }
            }
        }
        assert!(far[0] / far[1] > close[0] / close[1], "it pays to go further");
    }
}
