//! Who belongs together, and who fights whom. Players are a faction like any other.

use engine::{Entity, Join};
use serde::{Deserialize, Serialize};

use crate::{Layout, NavPoint, Rng, World};

/// Only the crew of a ship can use its stations. Whether people may take over ships of others isn't decided
/// yet. Nothing else depends on this, so without it they can.
const STATIONS_LOCKED: bool = true;

/// What people and ships belong to. Those without one have no enemies, and everyone can use such a ship.
/// TODO: all but the players are placeholders.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Faction {
    Players,
    /// Those on the platform.
    Guards,
    Pirates,
    Traders,
}

impl Faction {
    /// TODO: if this can change in a run, it has to be in `World`.
    pub fn is_hostile_to(self, other: Self) -> bool {
        self != other && self != Self::Traders && other != Self::Traders
    }
}

impl World {
    /// Would these two people, or ships, fight each other?
    pub fn is_hostile(&self, a: Entity, b: Entity) -> bool {
        let factions = &self.entities.factions;
        factions.get(a).zip(factions.get(b)).is_some_and(|(a, b)| a.is_hostile_to(*b))
    }

    pub(crate) fn is_friend(&self, a: Entity, b: Entity) -> bool {
        let factions = &self.entities.factions;
        factions.get(a).is_some_and(|faction| factions.get(b) == Some(faction))
    }

    /// Does nobody see or hear this person? Only for debugging.
    pub(crate) fn is_unnoticed(&self, person: Entity) -> bool {
        self.entities.crews.get(person).is_some_and(|crew| crew.unnoticed)
    }

    /// All people that someone would fight if they saw them, dead or alive.
    pub(crate) fn foes(&self, person: Entity) -> impl Iterator<Item = Entity> + '_ {
        let all = (&self.entities.factions, &self.entities.bodies).join().map(|(who, _)| who);
        all.filter(move |who| self.is_hostile(person, *who) && !self.is_unnoticed(*who))
    }

    /// Does a ship, or whatever else, belong to the faction of this person, or to nobody?
    pub(crate) fn is_at_home(&self, person: Entity, on: Entity) -> bool {
        let factions = &self.entities.factions;
        factions.get(on).is_none_or(|owner| factions.get(person) == Some(owner))
    }

    /// May someone use this station?
    pub fn may_use(&self, person: Entity, station: Entity) -> bool {
        let place = self.entities.places.get(station);
        !STATIONS_LOCKED || place.is_some_and(|place| self.is_at_home(person, place.on))
    }

    /// Somewhere inside a ship, where nobody is in the way of a hatch or on stairs.
    pub(crate) fn somewhere_aboard(&self, ship: Entity, rng: &mut Rng) -> Option<NavPoint> {
        let structure = &self.entities.structures[ship];
        let spots: Vec<NavPoint> = structure
            .nav
            .polygons
            .iter()
            .filter_map(|polygon| {
                let pos = polygon.middle();
                let layout: &Layout = &structure.layout;
                let inside = polygon.deck < layout.decks.len() && layout.covers(pos);
                let free =
                    polygon.gates.is_empty() && layout.stairs_at(polygon.deck, pos).is_none();
                (inside && free).then_some(NavPoint { deck: polygon.deck, pos })
            })
            .collect();
        (!spots.is_empty()).then(|| spots[rng.below(spots.len() as u32) as usize])
    }
}
