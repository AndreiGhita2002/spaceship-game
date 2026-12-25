//! What the local player can see, in the style of Darkwood.

use std::f32::consts::{PI, TAU};

use glam::Vec2;
use sim::{BlockKind, ShipLayout};

/// Half of the 120 degree view cone.
pub const HALF_CONE: f32 = PI / 3.0;
/// Rays in the visibility map. Must match the texture width used in `scene.wgsl`.
pub const RAYS: usize = 2048;
const FAR: f32 = 10_000.0;

/// Distance to the nearest sight blocker in every direction, starting at -PI.
/// Windows let sight through, so those rays run on to the outside.
pub fn visibility_map(layout: &ShipLayout, eye: Vec2) -> Vec<f32> {
    (0..RAYS)
        .map(|i| {
            let angle = (i as f32 + 0.5) / RAYS as f32 * TAU - PI;
            layout.raycast(eye, Vec2::from_angle(angle), FAR, BlockKind::blocks_sight)
        })
        .collect()
}
