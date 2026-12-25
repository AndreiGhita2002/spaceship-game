use glam::{Quat, Vec2, Vec3, vec2};
use serde::{Deserialize, Serialize};

use crate::{DT, Debris, Rect, megastructure::Column};

/// Impacts slower than this (m/s) do no damage.
const SAFE_IMPACT: f32 = 2.0;
/// Impacts this fast do the most damage a single hit can.
const WORST_IMPACT: f32 = 25.0;
/// Hits this close together (metres) make existing damage worse instead of adding more.
const DAMAGE_MERGE_DISTANCE: f32 = 2.0;
const BOUNCE: f32 = 0.3;
/// Compared to `Debris::mass`.
const MASS: f32 = 400.0;
/// Debris this big does as much damage as a solid wall.
const HEAVY_DEBRIS: f32 = 6.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FlightMode {
    /// Slow and responsive. Coasts to a stop when nobody is steering.
    #[default]
    Fine,
    /// Fast, but sluggish. The throttle stays where it was set, even if the pilot leaves.
    Cruise,
}

struct Handling {
    thrust: f32,
    drag: f32,
    turn_thrust: f32,
    turn_drag: f32,
}

impl FlightMode {
    fn handling(self) -> Handling {
        match self {
            Self::Fine => Handling { thrust: 7.0, drag: 0.9, turn_thrust: 1.4, turn_drag: 2.4 },
            Self::Cruise => Handling { thrust: 12.0, drag: 0.3, turn_thrust: 0.4, turn_drag: 1.2 },
        }
    }

    /// Speed reached at full thrust.
    pub fn top_speed(self) -> f32 {
        let handling = self.handling();
        handling.thrust / handling.drag
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct HullDamage {
    /// On the edge of the hull, ship-local.
    pub pos: Vec2,
    /// 0..1
    pub severity: f32,
}

/// The ship's motion through the megastructure, and the state of its hull.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ship {
    pub pos: Vec3,
    pub vel: Vec3,
    /// Counter-clockwise around Z; 0 points the bow at world +Y.
    pub heading: f32,
    pub turn_rate: f32,
    pub mode: FlightMode,
    /// 0..1. Only used in cruise mode.
    pub throttle: f32,
    pub damage: Vec<HullDamage>,
}

impl Ship {
    /// `controls`: x turns (positive is right), y is thrust, or changes the throttle in cruise
    /// mode. Each in -1..=1.
    pub fn step(&mut self, controls: Vec2) {
        let handling = self.mode.handling();
        let thrust = match self.mode {
            FlightMode::Fine => {
                self.throttle = 0.0;
                controls.y
            }
            FlightMode::Cruise => {
                self.throttle = (self.throttle + controls.y * 0.6 * DT).clamp(0.0, 1.0);
                self.throttle
            }
        };
        self.turn_rate +=
            (-controls.x * handling.turn_thrust - self.turn_rate * handling.turn_drag) * DT;
        self.heading += self.turn_rate * DT;
        let accel = self.rotation() * Vec3::Y * (thrust * handling.thrust);
        self.vel += (accel - self.vel * handling.drag) * DT;
        self.vel.z = 0.0; // flight is locked to a plane for now
        self.pos += self.vel * DT;
    }

    /// Pushes the ship out of a column and dents the hull. Returns the place that was hit
    /// (ship-local) and how badly (0..1), if it was hard enough to notice.
    pub(crate) fn collide(&mut self, hull: Rect, column: &Column) -> Option<(Vec2, f32)> {
        let center = self.to_local(column.pos.extend(self.pos.z)).truncate();
        let contact = center.clamp(hull.min, hull.max);
        let gap = center.distance(contact);
        if gap >= column.radius {
            return None;
        }
        let towards = (center - contact).try_normalize().unwrap_or(Vec2::Y);
        let normal = self.rotation() * towards.extend(0.0);
        self.bump(contact, normal, column.radius - gap)
    }

    /// Like `collide`, for a wall that fills everything past some X.
    pub(crate) fn collide_wall(&mut self, hull: Rect, wall: f32) -> Option<(Vec2, f32)> {
        let corners =
            [hull.min, vec2(hull.max.x, hull.min.y), hull.max, vec2(hull.min.x, hull.max.y)]
                .map(|corner| (corner, self.pos.x + (self.rotation() * corner.extend(0.0)).x));
        let furthest = corners.iter().map(|c| c.1).fold(f32::NEG_INFINITY, f32::max);
        if furthest <= wall {
            return None;
        }
        // A whole side can hit at once, and then the middle of it gets the dent.
        let touching = corners.iter().filter(|c| c.1 > furthest - 0.2);
        let contact = touching.clone().map(|c| c.0).sum::<Vec2>() / touching.count() as f32;
        self.bump(contact, Vec3::X, furthest - wall)
    }

    /// Pushes the ship back along `normal`, which points into the obstacle.
    fn bump(&mut self, contact: Vec2, normal: Vec3, depth: f32) -> Option<(Vec2, f32)> {
        self.pos -= normal * depth;
        let speed = self.vel.dot(normal);
        if speed <= 0.0 {
            return None;
        }
        self.vel -= normal * speed * (1.0 + BOUNCE);
        if speed < SAFE_IMPACT {
            return None;
        }
        self.throttle = 0.0; // don't keep ramming it
        let severity = (speed / WORST_IMPACT).min(1.0);
        self.add_damage(contact, severity);
        Some((contact, severity))
    }

    /// Bounces a piece of debris off the hull. Returns the same as `collide`.
    pub(crate) fn hit_debris(&mut self, hull: Rect, debris: &mut Debris) -> Option<(Vec2, f32)> {
        let center = self.to_local(debris.pos.extend(self.pos.z)).truncate();
        let pushed = hull.push_out(center, debris.radius);
        let outwards = (pushed - center).try_normalize()?;
        let contact = center.clamp(hull.min, hull.max);

        let to_world = |v: Vec2| Vec2::from_angle(self.heading).rotate(v);
        let normal = to_world(outwards);
        // The hull also moves when the ship turns.
        let hull_vel = self.vel.truncate() + to_world(contact.perp()) * self.turn_rate;
        let speed = (hull_vel - debris.vel).dot(normal);
        debris.pos = self.pos.truncate() + to_world(pushed);
        if speed <= 0.0 {
            return None;
        }
        let impulse = normal * speed * (1.0 + BOUNCE) / (MASS + debris.mass());
        debris.vel += impulse * MASS;
        self.vel -= (impulse * debris.mass()).extend(0.0);
        if speed < SAFE_IMPACT {
            return None;
        }
        let severity = (speed / WORST_IMPACT).min(1.0) * (debris.radius / HEAVY_DEBRIS).min(1.0);
        self.add_damage(contact, severity);
        Some((contact, severity))
    }

    fn add_damage(&mut self, pos: Vec2, severity: f32) {
        match self.damage.iter_mut().find(|d| d.pos.distance(pos) < DAMAGE_MERGE_DISTANCE) {
            Some(damage) => damage.severity = (damage.severity + severity).min(1.0),
            None => self.damage.push(HullDamage { pos, severity }),
        }
    }

    pub fn rotation(&self) -> Quat {
        Quat::from_rotation_z(self.heading)
    }

    /// World space to ship-local space.
    pub fn to_local(&self, world: Vec3) -> Vec3 {
        self.rotation().inverse() * (world - self.pos)
    }
}
