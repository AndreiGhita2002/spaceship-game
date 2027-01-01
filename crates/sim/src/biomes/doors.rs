//! Doors in the streets of Maintenance Access: heavy ones between sections and where streets reach the void, light ones
//! at rooms, split ones where side streets leave main streets, and some more at the ends of streets with rooms.

use std::collections::{BTreeMap, BTreeSet};

use glam::Vec2;

use super::{
    Network, Passages, Street,
    networks::line_distance,
    rooms::{WALL, overlap},
    streets::{MAIN, NARROW},
};
use crate::{
    Cell, Cells, DoorStyle, Rng, Slat, StreetDoor, burrow::around, doors::POST, grid::Grid,
};

/// How likely there is a door: at a room, where a side street leaves a main one, and at each other end of a street with
/// a room. Special rooms always have one.
const AT_ROOMS: f32 = 0.95;
const AT_MAIN: f32 = 0.7;
const NEAR_ROOMS: f32 = 0.4;

/// How thick doors are.
const THICKNESS: f32 = 0.2;
/// How far they reach into the walls on both sides, so that nobody sees past them.
const INTO_WALLS: f32 = 0.02;
/// Between a door and the street that it is next to.
const FROM_CORNER: f32 = 0.8;
/// Between doors and everything else, like other streets.
const SPACE: f32 = 0.4;
/// Between doors in streets.
const APART: f32 = 4.0;
/// How much further from the end of a street they can be if they don't fit there, and at the void, where platforms reach
/// into the street.
const FURTHER: f32 = 2.0;
const FURTHER_AT_VOID: f32 = 10.0;
/// From the void to doors without a platform, so that people can stand in front of them.
const TO_VOID: f32 = 1.5;
/// How much there is to both sides of doors at the void, so that nobody sees or gets around them.
const BESIDE: f32 = 0.6;
const STEP: f32 = 0.25;

/// Those of one network. The ones that matter most come first, in case there are too many.
pub(super) fn place(map: &Passages, network: &Network, rng: &mut Rng) -> Vec<StreetDoor> {
    let floors: Vec<Slat> = map.burrow(network).all_floors().copied().collect();
    let mut plan = Plan::new(floors);
    let streets: Vec<&Street> = network.streets.iter().map(|i| &map.streets.streets[*i]).collect();
    let heavy = map.streets.crossings.iter().chain(&map.streets.at_void);
    plan.doors.extend(heavy.filter(|(i, _)| network.streets.contains(i)).map(|(_, door)| door));
    let key = |pos: Vec2| pos.to_array().map(f32::to_bits);

    for room in network.rooms.iter().map(|i| &map.rooms[*i]) {
        let style = if room.special { DoorStyle::Split } else { DoorStyle::Light };
        if rng.unit() < AT_ROOMS || room.special {
            // In the middle of the wall between the room and the street.
            plan.doors.push(across(&room.door, 1, WALL * 0.5, style));
        }
    }

    let main: BTreeSet<_> = streets
        .iter()
        .filter(|street| street.width == MAIN)
        .flat_map(|street| street.ends.map(key))
        .collect();
    for street in streets.iter().filter(|street| street.width < MAIN) {
        for (end, pos) in street.ends.into_iter().enumerate() {
            // Always asked, so that one door doesn't change where others are.
            if rng.unit() < AT_MAIN && main.contains(&key(pos)) {
                let from = MAIN * 0.5 + FROM_CORNER;
                plan.doors.extend(plan.find(street, end, from, FURTHER, DoorStyle::Split));
            }
        }
    }

    // Only where there is more than one way to go, and never more than one. Main streets had theirs already.
    let mut junctions: BTreeMap<_, usize> = BTreeMap::new();
    for end in streets.iter().flat_map(|street| street.ends) {
        *junctions.entry(key(end)).or_default() += 1;
    }
    junctions.retain(|at, count| *count > 2 && !main.contains(at));
    let mut add = |plan: &mut Plan, street: &Street, end: usize| {
        let at = key(street.ends[end]);
        let style = if street.width > NARROW { DoorStyle::Split } else { DoorStyle::Light };
        let from = MAIN * 0.5 + FROM_CORNER;
        let door = plan.find(street, end, from, FURTHER, style);
        if let Some(door) = door.filter(|_| junctions.contains_key(&at)) {
            junctions.remove(&at);
            plan.doors.push(door);
        }
    };
    for room in network.rooms.iter().map(|i| &map.rooms[*i]) {
        let from = room.door.ends[0];
        let away = |street: &Street| line_distance(street, from);
        let closest = streets.iter().min_by(|a, b| away(a).total_cmp(&away(b)));
        for end in [0, 1] {
            if let Some(street) = closest.filter(|_| rng.unit() < NEAR_ROOMS) {
                add(&mut plan, street, end);
            }
        }
    }
    plan.doors
}

/// A door across a street, this far from one of its ends. Heavy ones swing away from there.
fn across(street: &Street, end: usize, at: f32, style: DoorStyle) -> StreetDoor {
    let (from, to) = (street.ends[end], street.ends[1 - end]);
    let along = (to - from).normalize();
    let half = Vec2::new(street.width * 0.5 + INTO_WALLS, THICKNESS * 0.5);
    let shape = Slat { middle: from + along * at, along: -along.perp(), half };
    StreetDoor { shape, style }
}

#[derive(Clone)]
pub(super) struct Plan {
    /// All that people walk on.
    floors: Vec<Slat>,
    grid: Grid,
    pub doors: Vec<StreetDoor>,
}

impl Plan {
    pub fn new(floors: Vec<Slat>) -> Self {
        let grid = Grid::new(&Vec::from_iter(floors.iter().map(around)));
        Self { floors, grid, doors: Vec::new() }
    }

    /// A heavy door anywhere in a street, if it fits.
    pub fn crossing(&self, street: &Street) -> Option<StreetDoor> {
        let heavy = DoorStyle::Heavy;
        [1, 0]
            .into_iter()
            .find_map(|end| self.find(street, end, FROM_CORNER, street.length(), heavy))
    }

    /// A heavy door in a street that isn't a part of the plan yet and leads to the void, as close to that as possible.
    pub fn at_void(
        &self,
        street: &Street,
        platform: Option<Slat>,
        cells: &Cells,
    ) -> Option<StreetDoor> {
        let from = if platform.is_some() { 0.0 } else { TO_VOID };
        (0..=(FURTHER_AT_VOID / STEP) as usize).map(|i| from + i as f32 * STEP).find_map(|at| {
            let door = across(street, 1, at, DoorStyle::Heavy);
            let Slat { middle, along, half } = door.shape;
            // The sides of the void are crooked.
            let side = along * (half.x + BESIDE);
            let walls = [middle - side, middle + side];
            let fits = platform.is_none_or(|floor| !overlap(&door.shape.grow(SPACE), &floor))
                && walls.iter().all(|pos| cells.at(*pos) == Cell::Solid)
                && self.fits(&door, street.length() - at, 0);
            fits.then_some(door)
        })
    }

    /// As close to an end of a street as it fits, if it does.
    fn find(
        &self,
        street: &Street,
        end: usize,
        from: f32,
        further: f32,
        style: DoorStyle,
    ) -> Option<StreetDoor> {
        let mut steps = 0..=(further / STEP) as usize;
        steps.find_map(|i| {
            let at = from + i as f32 * STEP;
            let door = across(street, end, at, style);
            self.fits(&door, street.length() - at, 1).then_some(door)
        })
    }

    /// Is there nothing but the street itself, and that for long enough? `own` is 1 if the plan knows the street.
    fn fits(&self, door: &StreetDoor, left: f32, own: usize) -> bool {
        let Slat { middle, along, half } = door.shape;
        // All that it needs, also to swing.
        let (back, front) = (THICKNESS * 0.5 + SPACE, POST.x + door.swing() + SPACE);
        let ends = [middle - along.perp() * back, middle + along.perp() * front];
        let needs = Slat::between(ends[0], ends[1], (half.x + SPACE) * 2.0);
        let away = |other: &StreetDoor| other.shape.middle.distance(middle);
        front < left
            && self.doors.iter().all(|other| away(other) > APART)
            && self
                .grid
                .near(around(&needs))
                .into_iter()
                .filter(|i| overlap(&needs, &self.floors[*i]))
                .count()
                == own
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Biome, SectorNode};

    #[test]
    fn openings_to_the_void_have_heavy_doors() {
        let (mut openings, mut with_door) = (0, 0);
        for seed in 0..60 {
            let map = Passages::new(SectorNode { seed, biome: Biome::MaintenanceAccess, depth: 2 });
            assert_eq!(map.networks().len(), map.doors.len());
            let heavy = || map.doors.iter().flatten().filter(|door| door.style == DoorStyle::Heavy);
            for street in &map.streets.streets {
                if map.streets.openings.contains(&street.ends[1]) {
                    openings += 1;
                    let floor = street.floor();
                    let closed = heavy().any(|door| {
                        let straight = door.shape.along.dot(floor.along).abs() < 1e-3;
                        straight && floor.contains(door.shape.middle)
                    });
                    with_door += usize::from(closed);
                }
            }
        }
        println!("{with_door} of {openings} openings");
        assert!(with_door * 200 > openings * 199, "{with_door} of {openings}");
    }

    #[test]
    fn split_doors_are_common_at_main_streets_and_others_are_close_to_rooms() {
        let reach = MAIN * 0.5 + FROM_CORNER + FURTHER + 0.01;
        let (mut ends, mut with_door, mut close_to_rooms) = (0, 0, 0);
        for seed in 0..60 {
            let map = Passages::new(SectorNode { seed, biome: Biome::MaintenanceAccess, depth: 2 });
            let streets = &map.streets.streets;
            let (main, side): (Vec<Street>, Vec<Street>) =
                streets.iter().partition(|street| street.width == MAIN);
            let main: Vec<Vec2> = main.iter().flat_map(|street| street.ends).collect();
            let at_main = |pos: &Vec2| main.contains(pos);
            ends += side.iter().flat_map(|street| street.ends).filter(at_main).count();
            for door in map.doors.iter().flatten().filter(|door| door.style != DoorStyle::Heavy) {
                let pos = door.shape.middle;
                if map.rooms.iter().any(|room| line_distance(&room.door, pos) < 0.1) {
                    continue;
                }
                let street = side.iter().find(|street| line_distance(street, pos) < 0.01).unwrap();
                // Both, in short streets.
                let mut ends = street.ends.iter().filter(|end| end.distance(pos) < reach);
                if door.style == DoorStyle::Split && ends.any(at_main) {
                    with_door += 1;
                } else {
                    let mut to_street = map.rooms.iter().map(|room| room.door.ends[0]);
                    let has_room = to_street.any(|from| line_distance(street, from) < MAIN);
                    assert!(has_room, "{seed}: {door:?} in {street:?}");
                    close_to_rooms += 1;
                }
            }
        }
        println!(
            "{with_door} at {ends} ends at main streets, {close_to_rooms} more close to rooms"
        );
        assert!(with_door * 3 > ends && with_door * 5 < ends * 3, "{with_door} of {ends}");
    }
}
