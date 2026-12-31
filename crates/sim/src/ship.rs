use glam::{Vec2, Vec3, vec3};
use serde::{Deserialize, Serialize};

use crate::{
    DT, Debris, Frame,
    megastructure::Column,
    shapes::{self, Nearest, Shape},
    surroundings::Slab,
    thrusters::{Power, Steering},
};

/// Impacts slower than this (m/s) do no damage.
const SAFE_IMPACT: f32 = 2.0;
/// Impacts this fast do the most damage a single hit can.
const WORST_IMPACT: f32 = 25.0;
/// What is left of the thrust when all engines are destroyed, and the same for thrusters. Never nothing, so nobody is stranded.
const WEAKEST: f32 = 0.15;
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
    /// Sideways.
    strafe: f32,
    turn_thrust: f32,
    turn_drag: f32,
}

impl FlightMode {
    fn handling(self) -> Handling {
        match self {
            Self::Fine => {
                Handling { thrust: 7.0, drag: 0.9, strafe: 3.0, turn_thrust: 1.4, turn_drag: 2.4 }
            }
            Self::Cruise => {
                Handling { thrust: 12.0, drag: 0.3, strafe: 2.5, turn_thrust: 0.4, turn_drag: 1.2 }
            }
        }
    }

    /// Speed reached at full thrust.
    pub fn top_speed(self) -> f32 {
        let handling = self.handling();
        handling.thrust / handling.drag
    }
}

/// How a ship is flown. How it moves is in its `Frame`, and damage is in `Walls` and `Machine`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ship {
    pub mode: FlightMode,
    /// 0..1. Only used in cruise mode.
    pub throttle: f32,
    /// How much there is to breathe, 0..1.
    pub air: f32,
    /// What the pilots want right now. Shows which thrusters work.
    pub steering: Steering,
}

impl Default for Ship {
    fn default() -> Self {
        Self { mode: FlightMode::default(), throttle: 0.0, air: 1.0, steering: Steering::default() }
    }
}

/// A ship while it is being moved.
pub(crate) struct Hull<'a> {
    pub ship: &'a mut Ship,
    pub frame: &'a mut Frame,
    /// See `Plan::shell`.
    pub shell: &'a [Shape],
}

impl Hull<'_> {
    pub fn step(&mut self, steering: Steering, power: Power) {
        let Self { ship, frame, .. } = self;
        let handling = ship.mode.handling();
        let left = |works: f32| WEAKEST + (1.0 - WEAKEST) * works;
        ship.steering = steering;
        let thrust = match ship.mode {
            FlightMode::Fine => {
                ship.throttle = 0.0;
                steering.push.y
            }
            FlightMode::Cruise => {
                ship.throttle = (ship.throttle + steering.push.y * 0.6 * DT).clamp(0.0, 1.0);
                ship.throttle
            }
        };
        let turn = steering.turn * handling.turn_thrust * left(power.turning);
        frame.turn_rate += (turn - frame.turn_rate * handling.turn_drag) * DT;
        let ahead = thrust * handling.thrust * left(power.engines);
        let sideways = steering.push.x * handling.strafe * left(power.sideways);
        let accel = frame.rotation() * vec3(sideways, ahead, 0.0);
        frame.vel += (accel - frame.vel * handling.drag) * DT;
        frame.vel.z = 0.0; // flight is locked to a plane for now
    }

    /// Where its surface is closest to a point.
    fn nearest(&self, p: Vec2) -> Nearest {
        let all = self.shell.iter().map(|shape| shapes::nearest(shape, p));
        all.min_by(|a, b| a.distance.total_cmp(&b.distance)).expect("ships have a shell")
    }

    /// Pushes the ship out of a column. Returns the place that was hit (ship-local) and how badly
    /// (0..1), if it was hard enough to do damage.
    pub fn collide(&mut self, column: &Column) -> Option<(Vec2, f32)> {
        let center = self.frame.to_local(column.pos.extend(self.frame.pos.z)).truncate();
        let Nearest { at, normal, distance } = self.nearest(center);
        if distance >= column.radius {
            return None;
        }
        let normal = self.frame.rotation() * normal.extend(0.0);
        self.bump(at, normal, column.radius - distance)
    }

    /// Like `collide`, for a wall that fills everything past some X.
    pub fn collide_wall(&mut self, wall: f32) -> Option<(Vec2, f32)> {
        let corners = self.shell.iter().flatten();
        let furthest = corners
            .map(|corner| self.frame.to_world(corner.extend(0.0)).x)
            .fold(f32::NEG_INFINITY, f32::max);
        if furthest <= wall {
            return None;
        }
        self.bump(self.foremost(Vec2::X), Vec3::X, furthest - wall)
    }

    /// Like `collide`, for a rectangle turned any way.
    pub fn collide_slab(&mut self, slab: &Slab) -> Option<(Vec2, f32)> {
        let theirs = slab.shape.corners();
        let theirs = theirs
            .map(|corner| slab.frame.to_world(corner.extend(0.0)))
            .map(|corner| self.frame.to_local(corner).truncate());
        let overlaps = self.shell.iter().filter_map(|shape| shapes::overlap(shape, &theirs));
        let (depth, normal) = overlaps.max_by(|a, b| a.0.total_cmp(&b.0))?;
        let normal = self.frame.turn_to_world(normal);
        self.bump(self.foremost(normal), normal.extend(0.0), depth)
    }

    /// The place on the ship that is furthest in some direction in the world.
    fn foremost(&self, direction: Vec2) -> Vec2 {
        let direction = self.frame.turn_to_local(direction);
        let corners = self.shell.iter().flatten();
        let furthest = corners.clone().map(|c| c.dot(direction)).fold(f32::NEG_INFINITY, f32::max);
        // A whole side can hit at once, and then the middle of it gets the dent.
        let touching = corners.filter(|c| c.dot(direction) > furthest - 0.2);
        touching.clone().sum::<Vec2>() / touching.count() as f32
    }

    /// Pushes the ship back along `normal`, which points into the obstacle.
    fn bump(&mut self, contact: Vec2, normal: Vec3, depth: f32) -> Option<(Vec2, f32)> {
        self.frame.pos -= normal * depth;
        let speed = self.frame.vel.dot(normal);
        if speed <= 0.0 {
            return None;
        }
        self.frame.vel -= normal * speed * (1.0 + BOUNCE);
        if speed < SAFE_IMPACT {
            return None;
        }
        self.ship.throttle = 0.0; // don't keep ramming it
        let severity = (speed / WORST_IMPACT).min(1.0);
        Some((contact, severity))
    }

    /// Bounces a piece of debris off the hull. Returns the same as `collide`.
    pub fn hit_debris(&mut self, debris: &mut Debris) -> Option<(Vec2, f32)> {
        let center = self.frame.to_local(debris.pos.extend(self.frame.pos.z)).truncate();
        let Nearest { at: contact, normal: outwards, distance } = self.nearest(center);
        if distance >= debris.radius {
            return None;
        }
        let pushed = contact + outwards * debris.radius;

        let normal = self.frame.turn_to_world(outwards);
        // The hull also moves when the ship turns.
        let hull_vel = self.frame.velocity_at(contact);
        let speed = (hull_vel - debris.vel).dot(normal);
        debris.pos = self.frame.to_world(pushed.extend(0.0)).truncate();
        if speed <= 0.0 {
            return None;
        }
        let impulse = normal * speed * (1.0 + BOUNCE) / (MASS + debris.mass());
        debris.vel += impulse * MASS;
        self.frame.vel -= (impulse * debris.mass()).extend(0.0);
        if speed < SAFE_IMPACT {
            return None;
        }
        let severity = (speed / WORST_IMPACT).min(1.0) * (debris.radius / HEAVY_DEBRIS).min(1.0);
        Some((contact, severity))
    }
}
