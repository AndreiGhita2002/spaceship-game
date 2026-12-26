use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::{DT, Debris, Frame, Rect, megastructure::Column, surroundings::Slab};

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

/// The engines and hull of a ship. How it moves is in its `Frame`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ship {
    pub mode: FlightMode,
    /// 0..1. Only used in cruise mode.
    pub throttle: f32,
    pub damage: Vec<HullDamage>,
}

/// A ship while it is being moved.
pub(crate) struct Hull<'a> {
    pub ship: &'a mut Ship,
    pub frame: &'a mut Frame,
    /// The outline.
    pub rect: Rect,
}

impl Hull<'_> {
    /// `controls`: x turns (positive is right), y is thrust, or changes the throttle in cruise
    /// mode. Each in -1..=1.
    pub fn step(&mut self, controls: Vec2) {
        let Self { ship, frame, .. } = self;
        let handling = ship.mode.handling();
        let thrust = match ship.mode {
            FlightMode::Fine => {
                ship.throttle = 0.0;
                controls.y
            }
            FlightMode::Cruise => {
                ship.throttle = (ship.throttle + controls.y * 0.6 * DT).clamp(0.0, 1.0);
                ship.throttle
            }
        };
        frame.turn_rate +=
            (-controls.x * handling.turn_thrust - frame.turn_rate * handling.turn_drag) * DT;
        let accel = frame.rotation() * Vec3::Y * (thrust * handling.thrust);
        frame.vel += (accel - frame.vel * handling.drag) * DT;
        frame.vel.z = 0.0; // flight is locked to a plane for now
    }

    /// Pushes the ship out of a column and dents the hull. Returns the place that was hit
    /// (ship-local) and how badly (0..1), if it was hard enough to notice.
    pub fn collide(&mut self, column: &Column) -> Option<(Vec2, f32)> {
        let center = self.frame.to_local(column.pos.extend(self.frame.pos.z)).truncate();
        let contact = center.clamp(self.rect.min, self.rect.max);
        let gap = center.distance(contact);
        if gap >= column.radius {
            return None;
        }
        let towards = (center - contact).try_normalize().unwrap_or(Vec2::Y);
        let normal = self.frame.rotation() * towards.extend(0.0);
        self.bump(contact, normal, column.radius - gap)
    }

    /// Like `collide`, for a wall that fills everything past some X.
    pub fn collide_wall(&mut self, wall: f32) -> Option<(Vec2, f32)> {
        let corners =
            self.rect.corners().map(|corner| (corner, self.frame.to_world(corner.extend(0.0)).x));
        let furthest = corners.iter().map(|c| c.1).fold(f32::NEG_INFINITY, f32::max);
        if furthest <= wall {
            return None;
        }
        self.bump(self.foremost(Vec2::X), Vec3::X, furthest - wall)
    }

    /// Like `collide`, for a rectangle turned any way.
    pub fn collide_slab(&mut self, slab: &Slab) -> Option<(Vec2, f32)> {
        let outline = |frame: &Frame, rect: Rect| {
            rect.corners().map(|corner| frame.to_world(corner.extend(0.0)).truncate())
        };
        let (ours, theirs) = (outline(self.frame, self.rect), outline(&slab.frame, slab.rect));
        // Two rectangles are apart if they are along the direction of any of their sides. If they
        // aren't, the quickest way out is where they overlap least.
        let sides = [&*self.frame, &slab.frame]
            .map(|frame| [Vec2::X, Vec2::Y].map(|side| frame.turn_to_world(side)));
        let (depth, normal) = sides
            .into_iter()
            .flatten()
            .flat_map(|side| [side, -side])
            .map(|side| {
                let front = ours.iter().map(|c| c.dot(side)).fold(f32::NEG_INFINITY, f32::max);
                let back = theirs.iter().map(|c| c.dot(side)).fold(f32::INFINITY, f32::min);
                (front - back, side)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
        if depth <= 0.0 {
            return None;
        }
        self.bump(self.foremost(normal), normal.extend(0.0), depth)
    }

    /// The place on the hull that is furthest in some direction in the world.
    fn foremost(&self, direction: Vec2) -> Vec2 {
        let direction = self.frame.turn_to_local(direction);
        let corners = self.rect.corners();
        let furthest = corners.iter().map(|c| c.dot(direction)).fold(f32::NEG_INFINITY, f32::max);
        // A whole side can hit at once, and then the middle of it gets the dent.
        let touching = corners.iter().filter(|c| c.dot(direction) > furthest - 0.2);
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
        self.add_damage(contact, severity);
        Some((contact, severity))
    }

    /// Bounces a piece of debris off the hull. Returns the same as `collide`.
    pub fn hit_debris(&mut self, debris: &mut Debris) -> Option<(Vec2, f32)> {
        let center = self.frame.to_local(debris.pos.extend(self.frame.pos.z)).truncate();
        let pushed = self.rect.push_out(center, debris.radius);
        let outwards = (pushed - center).try_normalize()?;
        let contact = center.clamp(self.rect.min, self.rect.max);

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
        self.add_damage(contact, severity);
        Some((contact, severity))
    }

    fn add_damage(&mut self, pos: Vec2, severity: f32) {
        match self.ship.damage.iter_mut().find(|d| d.pos.distance(pos) < DAMAGE_MERGE_DISTANCE) {
            Some(damage) => damage.severity = (damage.severity + severity).min(1.0),
            None => self.ship.damage.push(HullDamage { pos, severity }),
        }
    }
}
