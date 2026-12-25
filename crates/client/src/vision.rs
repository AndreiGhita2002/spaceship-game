//! What the local player can see, in the style of Darkwood.

use std::f32::consts::{PI, TAU};

use glam::Vec2;
use sim::{BlockKind, Deck, ShipLayout};

/// Half of the 120 degree view cone.
pub const HALF_CONE: f32 = PI / 3.0;
/// Rays in the visibility map. Must match the texture width used in `common.wgsl`.
pub const RAYS: usize = 2048;
const FAR: f32 = 10_000.0;

/// Visibility maps for every ceiling light, one after the other, in the order they are in the decks.
pub fn light_maps(layout: &ShipLayout) -> Vec<f32> {
    let lights = layout.decks.iter().flat_map(|deck| deck.lights.iter().map(move |l| (deck, l)));
    lights.flat_map(|(deck, light)| visibility_map(deck, *light)).collect()
}

/// Distance to the nearest sight blocker in every direction, starting at -PI.
/// Windows let sight through, so those rays run on to the outside.
pub fn visibility_map(deck: &Deck, eye: Vec2) -> Vec<f32> {
    (0..RAYS)
        .map(|i| {
            let angle = (i as f32 + 0.5) / RAYS as f32 * TAU - PI;
            deck.raycast(eye, Vec2::from_angle(angle), FAR, BlockKind::blocks_sight)
        })
        .collect()
}
