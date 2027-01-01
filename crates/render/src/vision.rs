//! What the local player can see, in the style of Darkwood.

use std::{
    collections::BTreeMap,
    f32::consts::{PI, TAU},
    sync::Arc,
};

use glam::{Vec2, Vec3};
use sim::{Condition, Cover, Entity, Join, Layout, Space, World};

/// Half of the 120 degree view cone.
const HALF_CONE: f32 = PI / 3.0;
/// How far to see to either side of where the player looks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Vision {
    /// In every direction. Walls still block it.
    AllAround,
    Cone,
    /// In every direction aboard ships, and in a cone elsewhere.
    #[default]
    ConeOutside,
}

impl Vision {
    pub const ALL: [Self; 3] = [Self::AllAround, Self::Cone, Self::ConeOutside];

    pub fn name(self) -> &'static str {
        match self {
            Self::AllAround => "All around",
            Self::Cone => "Cone",
            Self::ConeOutside => "Cone outside ships",
        }
    }

    /// Cosine of half the angle, for the shaders. `danger` is 0 where it is safe and 1 elsewhere.
    pub fn cos_half(self, danger: f32) -> f32 {
        let narrow = match self {
            Self::AllAround => 0.0,
            Self::Cone => 1.0,
            Self::ConeOutside => danger,
        };
        // The edge is soft, so it has to go below -1 to leave no gap behind the player.
        (PI + (HALF_CONE - PI) * narrow).cos() - 0.05 * (1.0 - narrow)
    }
}

/// Rays in the visibility map. Must match the texture width used in `common.wgsl`.
pub const RAYS: usize = 2048;
const FAR: f32 = 10_000.0;

/// How high above the floor of a deck light is stopped by whatever stops sight, in metres.
pub const LIGHT_HEIGHT: f32 = 1.2;

/// Distance to the nearest sight blocker in every direction, starting at -PI, at the height of the eye.
/// Windows let sight through, so those rays run on to the outside.
pub fn visibility_map(space: &Space, eye: Vec3) -> Vec<f32> {
    (0..RAYS)
        .map(|i| {
            let angle = (i as f32 + 0.5) / RAYS as f32 * TAU - PI;
            space.level(eye, Vec2::from_angle(angle), FAR, Cover::Low)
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
/// change when a hatch opens or closes, or a wall is damaged.
#[derive(Default)]
pub struct LightMaps {
    decks: BTreeMap<(Entity, usize), DeckMaps>,
    packed_for: Vec<DeckLight>,
    packed: Arc<[f32]>,
}

struct DeckMaps {
    /// Which of its hatches were closed, and how far its sliding doors were open, in steps.
    closed: Vec<bool>,
    doors: Vec<u8>,
    /// Of all walls of what it belongs to.
    walls: Vec<Condition>,
    /// For the lights that were needed so far, as there can be hundreds.
    maps: BTreeMap<usize, Vec<f32>>,
}

impl LightMaps {
    /// The maps for these lights, one after the other. The same `Arc` as last time if nothing
    /// changed.
    pub fn get(&mut self, world: &World, lights: Vec<DeckLight>) -> Arc<[f32]> {
        let mut changed = lights != self.packed_for;
        self.decks.retain(|(on, _), _| world.entities.structures.has(*on));
        for DeckLight { on, deck, index } in &lights {
            let doors = (&world.entities.doors, &world.entities.places).join();
            let closed: Vec<bool> = doors
                .filter(|(_, (_, place))| (place.on, place.deck) == (*on, *deck))
                .map(|(_, (door, _))| door.blocks_sight())
                .collect();
            let doors = (&world.entities.sliding_doors, &world.entities.places).join();
            // Only in a few steps, as all lights of the deck are worked out again for each.
            let step = |open: f32| match open {
                0.0 => 0,
                1.0 => 4,
                _ => 1 + (open * 3.0) as u8,
            };
            let doors: Vec<u8> = doors
                .filter(|(_, (_, place))| (place.on, place.deck) == (*on, *deck))
                .map(|(_, (door, _))| step(door.open))
                .collect();
            let layout = &world.entities.structures[*on].layout;
            let walls: Vec<_> = world.entities.walls[*on].conditions(layout).collect();
            let known = self.decks.get(&(*on, *deck));
            if known.is_none_or(|known| {
                known.closed != closed || known.doors != doors || known.walls != walls
            }) {
                let maps = BTreeMap::new();
                self.decks.insert((*on, *deck), DeckMaps { closed, doors, walls, maps });
                changed = true;
            }
            let known = self.decks.get_mut(&(*on, *deck)).expect("it was just added");
            known.maps.entry(*index).or_insert_with(|| {
                let space = world.space(&world.entities.frames[*on]).only(*on);
                let light = layout.decks[*deck].lights[*index];
                visibility_map(&space, light.extend(Layout::deck_z(*deck) + LIGHT_HEIGHT))
            });
        }
        if changed {
            let map = |light: &DeckLight| &self.decks[&(light.on, light.deck)].maps[&light.index];
            self.packed = lights.iter().flat_map(map).copied().collect();
            self.packed_for = lights;
        }
        self.packed.clone()
    }
}
