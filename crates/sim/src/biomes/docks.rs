//! Platforms at the void, where ships can stop next to a street and open their hatch.

use glam::Vec2;

use super::{passages::ENTRANCE_HALF, rooms::overlap};
use crate::{Cell, Cells, Rect, Slat};

/// Half of how long platforms are, and how far they reach into the solid part, to close gaps.
const HALF_LENGTH: f32 = 5.0;
const BEHIND: f32 = 2.0;
/// How far they may reach into the void from where the street ends.
const REACH: [f32; 2] = [2.0, 8.0];
/// The hatch is to starboard, this far ahead of the middle. See `Deck::lower`.
const HATCH: f32 = 4.3;
/// From the edge of the platform to the middle of the ship. The ramp is longer than the gap.
const TO_SHIP: f32 = 7.0;
/// All of this has to be void: to both sides of the hatch along the ship, and away from the platform. Ships can turn
/// around in there.
const CLEAR: [f32; 2] = [16.0, 8.0];
const CLEAR_AHEAD: f32 = 26.0;
/// How much room ships need all the way there, and how finely the space at the dock is checked.
const WAY: f32 = 8.0;
const CHECK: f32 = 1.0;
/// Half of how long and wide ships are.
const SHIP_HALF: Vec2 = Vec2::new(10.0, 6.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dock {
    /// Where the street reaches the void, which is on the platform.
    pub opening: Vec2,
    pub platform: Slat,
    /// The middle of a ship that has its hatch at the platform, and where its bow points.
    pub ship: Vec2,
    pub bow: Vec2,
}

impl Dock {
    /// At the end of a street, facing any of eight directions, if ships fit there.
    pub(super) fn new(cells: &Cells, from: Vec2, opening: Vec2) -> Option<Self> {
        let along = (opening - from).normalize_or_zero();
        let ways = (0..8).map(|i| Vec2::from_angle(i as f32 * std::f32::consts::FRAC_PI_4));
        let mut found: Vec<(f32, Self)> = Vec::new();
        for out in ways.filter(|out| out.dot(along) > 0.35) {
            let bow = (-out).perp();
            let steps = ((REACH[1] - REACH[0]) / 0.5) as usize;
            let reach = (0..=steps).map(|i| REACH[0] + i as f32 * 0.5);
            let Some(reach) =
                reach.into_iter().find(|r| is_clear(cells, opening + out * r, out, bow))
            else {
                continue;
            };
            let platform = Slat {
                middle: opening + out * (reach - BEHIND) * 0.5,
                along: bow,
                half: Vec2::new(HALF_LENGTH, (reach + BEHIND) * 0.5),
            };
            let ship = opening + out * (reach + TO_SHIP) - bow * HATCH;
            // Rather short platforms, and streets that arrive straight.
            found.push((reach - out.dot(along) * 2.0, Self { opening, platform, ship, bow }));
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.first().map(|(_, dock)| *dock)
    }

    /// The ship that is there.
    pub(super) fn hull(&self) -> Slat {
        Slat { middle: self.ship, along: self.bow, half: SHIP_HALF }
    }

    /// Is any of it, or a ship that is there, where ships arrive or leave the sector?
    pub(super) fn is_at(&self, entrance: Vec2, exits: &[Rect]) -> bool {
        [self.platform, self.hull()].iter().any(|part| {
            part.distance(entrance) <= ENTRANCE_HALF
                || exits.iter().any(|exit| overlap(part, &Slat::from(*exit)))
        })
    }

    /// Where a ship can turn around in front of it.
    pub(super) fn turning(&self) -> Vec2 {
        let out = self.bow.perp();
        self.ship + out * (CLEAR_AHEAD * 0.5 - TO_SHIP)
    }

    /// Only those that ships get to from the entrance.
    pub(super) fn reachable(cells: &Cells, entrance: Vec2, all: &mut [Option<Self>]) {
        let places: Vec<Vec2> =
            all.iter().map(|dock| dock.map_or(entrance, |dock| dock.turning())).collect();
        for (dock, room) in all.iter_mut().zip(cells.widest_ways(entrance, &places)) {
            if room < WAY {
                *dock = None;
            }
        }
    }
}

/// Is there nothing in front of the edge of a platform?
fn is_clear(cells: &Cells, edge: Vec2, out: Vec2, bow: Vec2) -> bool {
    let count = |length: f32| (length / CHECK) as usize;
    (0..=count(CLEAR_AHEAD)).all(|i| {
        (0..=count(CLEAR[0] + CLEAR[1])).all(|j| {
            let side = j as f32 * CHECK - CLEAR[0];
            cells.at(edge + out * (i as f32 * CHECK + 0.1) + bow * side) == Cell::Void
        })
    })
}
