use glam::{Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::DT;

/// A frame of reference that moves through the world. Everything on a ship is stored relative to
/// the ship's frame, so nothing aboard notices the ship moving, however fast it goes or turns.
/// The world itself is the frame that stands still.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub pos: Vec3,
    pub vel: Vec3,
    /// Counter-clockwise around Z; 0 points local +Y at world +Y.
    pub heading: f32,
    pub turn_rate: f32,
}

impl Frame {
    /// Standing still.
    pub fn at(pos: Vec3) -> Self {
        Self { pos, ..Default::default() }
    }

    pub(crate) fn step(&mut self) {
        self.heading += self.turn_rate * DT;
        self.pos += self.vel * DT;
    }

    pub fn rotation(&self) -> Quat {
        Quat::from_rotation_z(self.heading)
    }

    pub fn to_local(&self, world: Vec3) -> Vec3 {
        self.rotation().inverse() * (world - self.pos)
    }

    pub fn to_world(&self, local: Vec3) -> Vec3 {
        self.pos + self.rotation() * local
    }

    /// For directions.
    pub fn turn_to_local(&self, world: Vec2) -> Vec2 {
        Vec2::from_angle(-self.heading).rotate(world)
    }

    /// For directions.
    pub fn turn_to_world(&self, local: Vec2) -> Vec2 {
        Vec2::from_angle(self.heading).rotate(local)
    }

    /// How fast something fixed to this frame moves through the world, which includes turning.
    pub fn velocity_at(&self, local: Vec2) -> Vec2 {
        self.vel.truncate() + self.turn_to_world(local.perp()) * self.turn_rate
    }

    /// The same place and motion, as seen from another frame.
    pub fn seen_from(&self, base: &Self) -> Self {
        let pos = base.to_local(self.pos);
        let vel = self.vel.truncate() - base.velocity_at(pos.truncate());
        Self {
            pos,
            vel: base.turn_to_local(vel).extend(self.vel.z - base.vel.z),
            heading: self.heading - base.heading,
            turn_rate: self.turn_rate - base.turn_rate,
        }
    }
}
