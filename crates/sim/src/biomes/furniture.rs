//! What stands around in the rooms of Maintenance Access: shelves, cabinets and bulky machines. All of it is solid and does
//! nothing yet. Later there can be things on and around it, so places for resources stay free.

use glam::Vec2;
use serde::{Deserialize, Serialize};

use super::{
    Room,
    rooms::{DOOR, overlap},
};
use crate::{Rng, Slat};

/// Between the walls and what stands there, for pipes and everything else that hangs on them.
const TO_WALL: f32 = 0.15;
/// From the corners of the room.
const TO_CORNER: f32 = 0.2;
/// Between those at the same wall: in a group, and otherwise.
const IN_GROUP: f32 = 0.03;
const APART: [f32; 2] = [0.15, 1.6];
const GROUPED: f32 = 0.55;
/// Between all others, so that people get everywhere.
const WAY: f32 = 0.8;
/// How far whoever comes in gets without having to walk around anything.
const AT_DOOR: f32 = 1.5;
/// Around the middle of the room, and where resources could be.
const IN_MIDDLE: f32 = 1.0;
const AT_RESOURCES: f32 = 0.4;
/// How much of its walls a room uses at most.
const MOST: [f32; 2] = [0.45, 0.85];
/// Only in rooms where both sides are this long is there something away from the walls too.
const LARGE: f32 = 6.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum FurnitureKind {
    /// Open in front, with boards at a few heights.
    Shelf,
    /// For instruments and electronics, next to each other.
    Cabinets,
    Bench,
    /// Round and upright.
    Tank,
    Pump,
    Transformer,
    Crates,
    Drums,
}

impl FurnitureKind {
    pub const ALL: [Self; 8] = [
        Self::Shelf,
        Self::Cabinets,
        Self::Bench,
        Self::Tank,
        Self::Pump,
        Self::Transformer,
        Self::Crates,
        Self::Drums,
    ];

    /// In metres. At most as high as what is drawn of walls.
    pub fn height(self) -> f32 {
        match self {
            Self::Shelf | Self::Cabinets => 1.15,
            Self::Tank => 1.1,
            Self::Transformer => 1.0,
            Self::Bench | Self::Pump | Self::Drums => 0.8,
            Self::Crates => 0.65,
        }
    }

    /// Along the wall, and out of it.
    fn size(self, rng: &mut Rng) -> Vec2 {
        let (any, count) = (rng.unit(), rng.below(3) as f32);
        match self {
            Self::Shelf => Vec2::new(1.2 + any, 0.44),
            Self::Cabinets => Vec2::new(0.62 * (count + 1.0), 0.5),
            Self::Bench => Vec2::new(1.4 + any * 0.6, 0.62),
            Self::Tank => Vec2::splat(0.9),
            Self::Pump => Vec2::new(1.7, 0.8),
            Self::Transformer => Vec2::new(1.3, 0.8),
            Self::Crates => Vec2::new(1.1, 0.8),
            Self::Drums => Vec2::new(0.6 * (count + 1.0), 0.6),
        }
    }
}

/// `along` is along the wall, and the front is to its left.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Furniture {
    pub kind: FurnitureKind,
    pub shape: Slat,
}

/// What a room was for. Those that come first are the most likely ones.
const PURPOSES: [[FurnitureKind; 4]; 4] = {
    use FurnitureKind::*;
    [
        [Shelf, Crates, Drums, Shelf],
        [Cabinets, Transformer, Cabinets, Shelf],
        [Pump, Tank, Transformer, Drums],
        [Bench, Shelf, Crates, Drums],
    ]
};

impl Room {
    pub(super) fn furnish(&mut self, rng: &mut Rng) {
        let purpose = PURPOSES[rng.below(PURPOSES.len() as u32) as usize];
        let pick = |rng: &mut Rng| {
            let luck = rng.unit();
            purpose[(luck * luck * purpose.len() as f32) as usize]
        };
        let most = rng.range(MOST[0], MOST[1]);
        for side in 0..4 {
            // With the room to its left.
            let along = [Vec2::X, Vec2::Y, Vec2::NEG_X, Vec2::NEG_Y][side];
            let along = self.shape.along.rotate(along);
            let half = self.shape.half;
            let (length, far) = if side % 2 == 0 { (half.x, half.y) } else { (half.y, half.x) };
            let (mut at, end) = (TO_CORNER - length, length - TO_CORNER);
            let (mut used, mut last) = (0.0, None);
            at += rng.range(0.0, 1.0);
            while at < end {
                let group = last.filter(|_| rng.unit() < GROUPED);
                let kind = group.unwrap_or_else(|| pick(rng));
                let size = kind.size(rng);
                let middle = self.shape.middle + along * (at + size.x * 0.5)
                    - along.perp() * (far - TO_WALL - size.y * 0.5);
                let shape = Slat { middle, along, half: size * 0.5 };
                let fits = at + size.x < end && used + size.x < length * 2.0 * most;
                if fits && self.is_free(&shape) {
                    self.furniture.push(Furniture { kind, shape });
                    used += size.x;
                    let gap = [IN_GROUP, rng.range(APART[0], APART[1])];
                    at += size.x + gap[usize::from(rng.unit() > GROUPED)];
                    last = Some(kind);
                } else {
                    at += 0.35;
                    last = None;
                }
            }
        }
        if self.shape.half.min_element() * 2.0 < LARGE {
            return;
        }
        for _ in 0..12 {
            let kind = pick(rng);
            let size = kind.size(rng);
            let at = Vec2::new(rng.range(-0.6, 0.6), rng.range(-0.6, 0.6)) * self.shape.half;
            let turned = if rng.unit() < 0.5 { Vec2::X } else { Vec2::NEG_X };
            let middle = self.shape.middle + self.shape.along.rotate(at);
            let along = self.shape.along.rotate(turned);
            let shape = Slat { middle, along, half: size * 0.5 };
            if self.is_free(&shape) {
                self.furniture.push(Furniture { kind, shape });
            }
        }
    }

    fn is_free(&self, shape: &Slat) -> bool {
        let [from, to] = self.door.ends;
        let into = (to - from).normalize();
        let door = Slat::between(to, to + into * AT_DOOR, DOOR + 0.3);
        let in_way = |other: &Slat| {
            // Those side by side at the same wall can be as close as they want.
            let off = other.middle - shape.middle;
            let in_line = other.along.dot(shape.along) > 0.99
                && off.dot(shape.along.perp()).abs() < 0.3
                && self.shape.grow(-1.0).distance(shape.middle) > 0.0;
            overlap(shape, &if in_line { *other } else { other.grow(WAY) })
        };
        !overlap(shape, &door)
            && shape.distance(self.shape.middle) > IN_MIDDLE
            && self.resources.iter().all(|pos| shape.distance(*pos) > AT_RESOURCES)
            && !self.furniture.iter().any(|other| in_way(&other.shape))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::{Biome, Passages, SectorNode};

    #[test]
    fn rooms_have_all_kinds_and_nothing_is_in_the_way() {
        let mut counts = BTreeMap::new();
        let mut rooms = 0;
        for seed in 0..30 {
            let map = Passages::new(SectorNode { seed, biome: Biome::MaintenanceAccess, depth: 0 });
            for room in &map.rooms {
                rooms += 1;
                for (i, Furniture { kind, shape }) in room.furniture.iter().enumerate() {
                    *counts.entry(*kind).or_insert(0) += 1;
                    let inside = shape.corners().iter().all(|at| room.shape.contains(*at));
                    assert!(inside, "{seed}: {kind:?} sticks into a wall");
                    assert!(shape.distance(room.shape.middle) > 0.9, "{seed}");
                    assert!(shape.distance(room.door.ends[1]) > 0.5, "{seed}: in the door");
                    let others = &room.furniture[..i];
                    assert!(!others.iter().any(|other| overlap(shape, &other.shape)), "{seed}");
                }
            }
        }
        println!("{rooms} rooms: {counts:?}");
        assert!(FurnitureKind::ALL.iter().all(|kind| counts[kind] > rooms / 10), "{counts:?}");
        assert!(counts.values().sum::<usize>() > rooms * 3);
    }
}
