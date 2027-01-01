//! Doors in the streets of Maintenance Access: heavy ones where streets reach docks, light ones at rooms, split ones
//! where side streets leave main streets, and a few heavy ones between blocks.

use std::collections::BTreeSet;

use glam::Vec2;

use super::{
    Network, Passages, Street,
    rooms::{WALL, overlap},
    streets::MAIN,
};
use crate::{DoorStyle, Gates, Rng, Slat, StreetDoor, burrow::around, doors::POST, grid::Grid};

/// How likely there is a door: where a street reaches a dock, at a room, and where a side street leaves a main one.
/// Special rooms always have one.
const AT_DOCKS: f32 = 0.95;
const AT_ROOMS: f32 = 0.8;
const AT_MAIN: f32 = 0.5;
/// How likely there is a heavy one at any other side street.
const BETWEEN_BLOCKS: f32 = 0.012;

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
/// How much further from the end of a street they can be if they don't fit there, and at docks, where the platform
/// reaches into the street.
const FURTHER: f32 = 2.0;
const FURTHER_AT_DOCKS: f32 = 10.0;
const STEP: f32 = 0.25;

/// Those of one network. The ones that matter most come first, in case there are too many.
pub(super) fn place(map: &Passages, network: &Network, rng: &mut Rng) -> Vec<StreetDoor> {
    let floors: Vec<Slat> = map.burrow(network).all_floors().copied().collect();
    let grid = Grid::new(&Vec::from_iter(floors.iter().map(around)));
    let mut plan = Plan { floors, grid, doors: Vec::new() };
    let streets: Vec<&Street> = network.streets.iter().map(|i| &map.streets.streets[*i]).collect();
    let key = |pos: Vec2| pos.to_array().map(f32::to_bits);

    let docks: BTreeSet<_> =
        network.docks.iter().map(|i| key(map.streets.docks[*i].opening)).collect();
    for street in &streets {
        for (end, pos) in street.ends.into_iter().enumerate() {
            if docks.contains(&key(pos)) && rng.unit() < AT_DOCKS {
                plan.add(street, end, 0.0, FURTHER_AT_DOCKS, DoorStyle::Heavy);
            }
        }
    }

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
            let (likely, style) = match main.contains(&key(pos)) {
                true => (AT_MAIN, DoorStyle::Split),
                false => (BETWEEN_BLOCKS, DoorStyle::Heavy),
            };
            // Always asked, so that one door doesn't change where others are.
            if rng.unit() < likely {
                plan.add(street, end, MAIN * 0.5 + FROM_CORNER, FURTHER, style);
            }
        }
    }
    plan.doors.truncate(Gates::MAX);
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

struct Plan {
    /// All of the network.
    floors: Vec<Slat>,
    grid: Grid,
    doors: Vec<StreetDoor>,
}

impl Plan {
    /// As close to an end of a street as it fits, if it does.
    fn add(&mut self, street: &Street, end: usize, from: f32, further: f32, style: DoorStyle) {
        let steps = 0..=(further / STEP) as usize;
        let mut doors = steps.map(|i| (from + i as f32 * STEP, style));
        let door = doors.find_map(|(at, style)| {
            let door = across(street, end, at, style);
            self.fits(&door, street.length() - at).then_some(door)
        });
        self.doors.extend(door);
    }

    /// Is there only the street itself, and that for long enough?
    fn fits(&self, door: &StreetDoor, left: f32) -> bool {
        let Slat { middle, along, half } = door.shape;
        // All that it needs, also to swing.
        let (back, front) = (THICKNESS * 0.5 + SPACE, POST.x + door.swing() + SPACE);
        let ends = [middle - along.perp() * back, middle + along.perp() * front];
        let needs = Slat::between(ends[0], ends[1], (half.x + SPACE) * 2.0);
        front < left
            && self.doors.iter().all(|other| other.shape.middle.distance(middle) > APART)
            && self
                .grid
                .near(around(&needs))
                .into_iter()
                .filter(|i| overlap(&needs, &self.floors[*i]))
                .count()
                == 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Biome, SectorNode};

    #[test]
    fn most_docks_have_heavy_doors_and_few_other_places() {
        let (mut docks, mut with_door, mut elsewhere, mut streets) = (0, 0, 0, 0);
        for seed in 0..60 {
            let map = Passages::new(SectorNode { seed, biome: Biome::MaintenanceAccess, depth: 2 });
            let networks = map.networks();
            assert_eq!(networks.len(), map.doors.len());
            for (network, doors) in networks.iter().zip(&map.doors) {
                assert!(doors.len() < Gates::MAX, "{seed}: some are missing");
                let openings: Vec<Vec2> =
                    network.docks.iter().map(|i| map.streets.docks[*i].opening).collect();
                let heavy = || doors.iter().filter(|door| door.style == DoorStyle::Heavy);
                let is_at = |door: &StreetDoor, pos: &Vec2| {
                    door.shape.middle.distance(*pos) < FURTHER_AT_DOCKS + 0.1
                };
                docks += openings.len();
                with_door +=
                    openings.iter().filter(|pos| heavy().any(|door| is_at(door, pos))).count();
                elsewhere +=
                    heavy().filter(|door| !openings.iter().any(|pos| is_at(door, pos))).count();
                streets += network.streets.len();
            }
        }
        println!("{with_door} of {docks} docks, {elsewhere} between blocks in {streets} streets");
        assert!(with_door * 10 > docks * 8, "{with_door} of {docks}");
        assert!(elsewhere > 0 && elsewhere * 12 < streets, "{elsewhere} in {streets}");
    }
}
