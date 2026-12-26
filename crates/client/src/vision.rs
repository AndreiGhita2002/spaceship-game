//! What the local player can see, in the style of Darkwood.

use std::{
    collections::BTreeMap,
    f32::consts::{PI, TAU},
    sync::Arc,
};

use glam::Vec2;
use sim::{BlockKind, Entity, Join, Level, World};

/// Half of the 120 degree view cone.
pub const HALF_CONE: f32 = PI / 3.0;
/// Rays in the visibility map. Must match the texture width used in `common.wgsl`.
pub const RAYS: usize = 2048;
const FAR: f32 = 10_000.0;

/// Distance to the nearest sight blocker in every direction, starting at -PI.
/// Windows let sight through, so those rays run on to the outside.
pub fn visibility_map(level: &Level, eye: Vec2) -> Vec<f32> {
    (0..RAYS)
        .map(|i| {
            let angle = (i as f32 + 0.5) / RAYS as f32 * TAU - PI;
            level.raycast(eye, Vec2::from_angle(angle), FAR, BlockKind::blocks_sight)
        })
        .collect()
}

/// One of `Deck::lights`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeckLight {
    pub on: Entity,
    pub deck: usize,
    pub index: usize,
}

/// Visibility maps of ceiling lights, each in the space of the frame it is in, so that they only
/// change when a hatch opens or closes.
#[derive(Default)]
pub struct LightMaps {
    decks: BTreeMap<(Entity, usize), DeckMaps>,
    packed_for: Vec<DeckLight>,
    packed: Arc<[f32]>,
}

struct DeckMaps {
    /// Which of its hatches were closed.
    closed: Vec<bool>,
    /// One for each light.
    maps: Vec<Vec<f32>>,
}

impl LightMaps {
    /// The maps for these lights, one after the other. The same `Arc` as last time if nothing
    /// changed.
    pub fn get(&mut self, world: &World, lights: Vec<DeckLight>) -> Arc<[f32]> {
        let mut changed = lights != self.packed_for;
        self.decks.retain(|(on, _), _| world.entities.structures.has(*on));
        for DeckLight { on, deck, .. } in &lights {
            let doors = (&world.entities.doors, &world.entities.places).join();
            let closed: Vec<bool> = doors
                .filter(|(_, (_, place))| (place.on, place.deck) == (*on, *deck))
                .map(|(_, (door, _))| door.blocks_sight())
                .collect();
            let known = self.decks.get(&(*on, *deck));
            if known.is_none_or(|known| known.closed != closed) {
                let level = world.deck_level(*on, *deck);
                let lights = &world.entities.structures[*on].layout.decks[*deck].lights;
                let maps = lights.iter().map(|light| visibility_map(&level, *light)).collect();
                self.decks.insert((*on, *deck), DeckMaps { closed, maps });
                changed = true;
            }
        }
        if changed {
            let map = |light: &DeckLight| &self.decks[&(light.on, light.deck)].maps[light.index];
            self.packed = lights.iter().flat_map(map).copied().collect();
            self.packed_for = lights;
        }
        self.packed.clone()
    }
}
