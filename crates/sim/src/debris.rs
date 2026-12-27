//! Loose wreckage drifting around the ship. It moves only on the flight plane, where it is a
//! circle for collisions, but it tumbles freely in 3D and the radar sees its real shape.

use std::f32::consts::TAU;

use glam::{Quat, Vec2, Vec3, vec2, vec3};
use serde::{Deserialize, Serialize};

use crate::{DT, Rng, geom::ray_circle, shapes, surroundings::Surroundings};

const COUNT: usize = 40;
/// Debris stays in a square around the ship, this far to each side. Further than the radar reaches,
/// so nobody notices it being moved from one edge to the other.
const FIELD: f32 = 175.0;
/// No debris starts this close to the ship.
const START_CLEARANCE: f32 = 30.0;
const MAX_DRIFT: f32 = 3.5;
/// Slows down debris that was knocked faster than it would normally drift.
const DRAG: f32 = 0.2;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Debris {
    pub pos: Vec2,
    pub vel: Vec2,
    pub radius: f32,
    pub rotation: Quat,
    /// Axis times radians per second.
    pub spin: Vec3,
    /// Seed for what it looks like.
    pub shape: u32,
}

/// A box. Debris is several of them stuck together.
#[derive(Clone, Copy, Debug)]
pub struct DebrisPart {
    /// Relative to the middle of the debris, in world orientation.
    pub center: Vec3,
    pub size: Vec3,
    pub rotation: Quat,
}

impl DebrisPart {
    /// Distance along a ray, which starts relative to the middle of the debris.
    fn raycast(&self, origin: Vec3, dir: Vec3) -> Option<f32> {
        let to_box = self.rotation.inverse();
        let (origin, dir) = (to_box * (origin - self.center), to_box * dir);
        // Dividing by zero gives infinities, which work out.
        let a = (-self.size * 0.5 - origin) / dir;
        let b = (self.size * 0.5 - origin) / dir;
        let near = a.min(b).max_element();
        let far = a.max(b).min_element();
        (near <= far && far >= 0.0).then_some(near.max(0.0))
    }
}

impl Debris {
    /// What it is made of. Placeholder shapes, all within `radius` of the middle.
    pub fn parts(&self) -> [DebrisPart; 4] {
        let mut rng = Rng(!u64::from(self.shape));
        // Size and distance from the middle, for a radius of 1.
        [
            (vec3(1.3, 0.9, 0.6), 0.1),
            (vec3(0.9, 0.5, 0.4), 0.44),
            (vec3(0.5, 0.7, 0.5), 0.49),
            (vec3(0.18, 0.18, 1.7), 0.1),
        ]
        .map(|(size, offset)| {
            let mut any = || vec3(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.range(-1.0, 1.0));
            let center = any().clamp_length_max(1.0) * offset;
            DebrisPart {
                center: self.rotation * center * self.radius,
                size: size * self.radius,
                rotation: self.rotation * Quat::from_scaled_axis(any()),
            }
        })
    }

    /// Distance to its actual surface along a level ray, `height` above the flight plane.
    pub(crate) fn raycast(&self, origin: Vec2, dir: Vec2, height: f32) -> Option<f32> {
        ray_circle(origin, dir, self.pos, self.radius)?;
        let from = (origin - self.pos).extend(height);
        self.parts()
            .iter()
            .filter_map(|part| part.raycast(from, dir.extend(0.0)))
            .min_by(f32::total_cmp)
    }

    /// Relative to `ship::MASS`.
    pub(crate) fn mass(&self) -> f32 {
        self.radius.powi(3)
    }

    /// It stays around `middle`.
    pub(crate) fn step(&mut self, middle: Vec2, surroundings: &Surroundings) {
        if self.vel.length() > MAX_DRIFT {
            self.vel *= 1.0 - DRAG * DT;
        }
        self.pos += self.vel * DT;
        self.rotation = (Quat::from_scaled_axis(self.spin * DT) * self.rotation).normalize();

        // Leaving on one side of the field means coming back on the other.
        let offset = self.pos - middle;
        self.pos = middle + (offset + FIELD).rem_euclid(Vec2::splat(FIELD * 2.0)) - FIELD;

        // Some of the debris is inside the wall, where nobody sees it. It has to stay there.
        if let Some(wall) = surroundings.wall
            && (self.pos.x - wall).abs() < self.radius
        {
            let side = if self.pos.x < wall { -1.0 } else { 1.0 };
            self.pos.x = wall + side * self.radius;
            self.vel.x = side * self.vel.x.abs();
        }

        for slab in &surroundings.slabs {
            let local = slab.frame.to_local(self.pos.extend(0.0)).truncate();
            let edge = shapes::nearest(&slab.shape.corners(), local);
            if edge.distance < self.radius {
                let normal = slab.frame.turn_to_world(edge.normal);
                self.pos += normal * (self.radius - edge.distance);
                self.vel -= normal * (2.0 * self.vel.dot(normal).min(0.0));
            }
        }

        for column in &surroundings.columns {
            let away = self.pos - column.pos;
            let reach = column.radius + self.radius;
            if away.length() < reach {
                let normal = away.try_normalize().unwrap_or(Vec2::X);
                self.pos = column.pos + normal * reach;
                self.vel -= normal * (2.0 * self.vel.dot(normal).min(0.0));
            }
        }
    }
}

/// Debris spread around a ship at the origin.
pub(crate) fn field(seed: u64) -> Vec<Debris> {
    let mut rng = Rng(seed ^ 0xDEB1);
    let mut debris = Vec::with_capacity(COUNT);
    while debris.len() < COUNT {
        let pos = vec2(rng.range(-FIELD, FIELD), rng.range(-FIELD, FIELD));
        if pos.length() < START_CLEARANCE {
            continue;
        }
        let size = rng.unit();
        let mut spin = || rng.range(-0.7, 0.7);
        let spin = vec3(spin(), spin(), spin());
        debris.push(Debris {
            pos,
            vel: Vec2::from_angle(rng.range(0.0, TAU)) * rng.range(0.5, MAX_DRIFT),
            // Squared, so big ones are rarer.
            radius: 1.2 + 4.8 * size * size,
            rotation: Quat::from_scaled_axis(spin * TAU),
            spin,
            shape: (rng.unit() * 1e6) as u32,
        });
    }
    debris
}
