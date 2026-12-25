use glam::{Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::DT;

const THRUST: f32 = 14.0;
const TURN_THRUST: f32 = 1.4;
const DRAG: f32 = 0.45;
const TURN_DRAG: f32 = 1.6;

/// The ship's motion through the megastructure.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ship {
    pub pos: Vec3,
    pub vel: Vec3,
    /// Counter-clockwise around Z; 0 points the bow at world +Y.
    pub heading: f32,
    pub turn_rate: f32,
}

impl Ship {
    /// `controls`: x turns (positive is right), y is forward thrust. Each in -1..=1.
    pub fn step(&mut self, controls: Vec2) {
        self.turn_rate += (-controls.x * TURN_THRUST - self.turn_rate * TURN_DRAG) * DT;
        self.heading += self.turn_rate * DT;
        let accel = self.rotation() * Vec3::Y * (controls.y * THRUST);
        self.vel += (accel - self.vel * DRAG) * DT;
        self.vel.z = 0.0; // flight is locked to a plane for now
        self.pos += self.vel * DT;
    }

    pub fn rotation(&self) -> Quat {
        Quat::from_rotation_z(self.heading)
    }

    /// World space to ship-local space.
    pub fn to_local(&self, world: Vec3) -> Vec3 {
        self.rotation().inverse() * (world - self.pos)
    }
}
