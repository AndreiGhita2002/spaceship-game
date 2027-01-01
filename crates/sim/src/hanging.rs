//! Where the bones of those are who hold on to a hull. Placeholder: it works for any body, but doesn't
//! know what there is to hold on to.

use std::f32::consts::{FRAC_PI_2, PI};

use engine::Entity;
use glam::{Quat, Vec2, Vec3};

use crate::{BodyPlan, Foot, HANGING, Pose, Role, World, shapes};

/// Between holds, in metres.
const STRIDE: f32 = 0.55;
/// Part of the way that a limb holds on. The rest of it, it moves on.
const HOLDING: f32 = 0.62;
/// How far limbs lift off the wall on their way, in metres.
const LIFT: f32 = 0.12;
/// Between the surface and the middle of a hand, in metres.
const PALM: f32 = 0.05;
/// How far up hands reach, and feet are pulled up, compared to the length of the limb.
const HANDS_UP: f32 = 0.6;
const FEET_UP: f32 = 0.2;

/// How far around a shape a point beside it is, in metres. It doesn't jump, except for once in every round.
fn around(shape: &[Vec2], p: Vec2) -> f32 {
    let near = shapes::nearest(shape, p);
    let mut sum = 0.0;
    let mut last = None;
    let mut found = None;
    for (a, b) in shapes::edges(shape) {
        let out = -(b - a).perp().normalize_or_zero();
        // Around the corner between this edge and the one before.
        if let Some(before) = last {
            let turn = |to: Vec2| Vec2::angle_to(before, to).max(0.0);
            if near.at.distance(a) < 1e-4 {
                found = found.or(Some(sum + turn(near.normal).min(turn(out)) * HANGING));
            }
            sum += turn(out) * HANGING;
        }
        last = Some(out);
        let length = a.distance(b);
        let along = (near.at - a).dot(b - a) / length.max(1e-6);
        let off = (near.at - a.lerp(b, (along / length).clamp(0.0, 1.0))).length();
        if off < 1e-3 {
            found = found.or(Some(sum + along));
        }
        sum += length;
    }
    found.unwrap_or(0.0)
}

/// Where a limb is compared to the middle of its reach, and how far it is off the wall, 0..1, after the body
/// moved this far. While it holds on, it stays where it is.
fn reach(moved: f32) -> (f32, f32) {
    let part = (moved / STRIDE).rem_euclid(1.0);
    let half = STRIDE * HOLDING * 0.5;
    if part < HOLDING {
        return (half - part * STRIDE, 0.0);
    }
    let t = (part - HOLDING) / (1.0 - HOLDING);
    (-half + 2.0 * half * Foot::ease(t), (t * PI).sin())
}

impl World {
    /// The pose of someone who holds on to a hull.
    pub(crate) fn climbing(&self, person: Entity) -> Option<Pose> {
        let entities = &self.entities;
        let (body, place) = (&entities.bodies[person], entities.places[person]);
        body.climb?;
        // Not `Climb::out`, which changes at once at sharp corners.
        let out = -Vec2::from_angle(body.facing);
        let plan = &entities.anatomies[person];
        let structure = &entities.structures[place.on];
        let floor = structure.nav.height(place.point());
        let z = floor + body.height;
        let yaw = Quat::from_rotation_z(body.facing);
        let turn = yaw * Quat::from_rotation_y(plan.climbing.posture.pitch);
        let mut pose = Pose {
            pivot: place.pos.extend(z + plan.climbing.posture.height),
            turn,
            hips: turn,
            ends: Vec::new(),
            hold: Vec3::ZERO,
            floor,
        };

        let along = around(&structure.layout.outline, place.pos);
        let (up, side) = (Vec3::Z, out.perp().extend(0.0));
        let to_wall = |at: Vec3| {
            let gap = (at.truncate() - place.pos).dot(-out);
            at - (out * (HANGING - PALM - gap)).extend(0.0)
        };
        let holding = self.holding_arms(person);
        let last_group = plan.parts.iter().map(|part| part.group).max().unwrap_or(0) + 1;
        pose.hold = held_beside(&pose, plan, &holding, out);
        pose.ends = (0..plan.parts.len())
            .map(|i| {
                let part = &plan.parts[i];
                let rest = pose.at(plan, part.tip);
                let raised = match part.role {
                    Role::Rigid => return rest,
                    Role::Arm if holding.contains(&i) => return pose.hold,
                    // Arms are for above the head.
                    Role::Arm => pose.joint(plan, part) + up * part.length() * HANDS_UP,
                    Role::Leg => rest + up * part.length() * FEET_UP,
                };
                let (sideways, upwards) = (rest - pose.pivot, raised - pose.pivot);
                let home = pose.pivot + side * sideways.dot(side) * 1.15 + up * upwards.dot(up);
                // Hands take turns, and so do feet, with those of the other side.
                let turn = f32::from(part.group) + if part.role == Role::Arm { 0.0 } else { 1.0 };
                let phase = turn / f32::from(last_group) * STRIDE;
                let (over, lift_over) = reach(along + phase);
                let (above, lift_above) = reach(z + phase);
                // Not as far sideways, where limbs would cross.
                let at = to_wall(home + side * over * 0.7 + up * above);
                at + (out * LIFT * lift_over.max(lift_above)).extend(0.0)
            })
            .collect();
        Some(pose)
    }
}

/// Tools are held beside the body, away from the wall, by the arm that has them.
fn held_beside(pose: &Pose, plan: &BodyPlan, holding: &[usize], out: Vec2) -> Vec3 {
    let shoulder = match holding.first() {
        Some(arm) => pose.joint(plan, &plan.parts[*arm]),
        None => pose.at(plan, plan.root().tip),
    };
    let side = shoulder.truncate() - pose.pivot.truncate();
    let side = side.try_normalize().unwrap_or(Vec2::from_angle(-FRAC_PI_2).rotate(-out));
    shoulder + (side * 0.22 + out * 0.12).extend(-0.28)
}

/// How much those who hang on a rope lean back, in radians.
const LEANING: f32 = 0.35;

impl World {
    /// The pose of someone who hangs on their rope: hands on it, and legs down.
    pub(crate) fn dangling(&self, person: Entity) -> Option<Pose> {
        let entities = &self.entities;
        let body = entities.bodies.get(person).filter(|body| body.is_lost())?;
        let rope = entities.ropes.get(person).filter(|rope| rope.caught.is_some())?;
        let hook = rope.hooks.last()?;
        let (place, plan) = (entities.places[person], &entities.anatomies[person]);
        let floor = entities.structures[place.on].nav.height(place.point());
        let alive = self.alive(person);
        // The dead hang as they like.
        let lean = LEANING * if alive { 1.0 } else { 3.0 };
        let yaw = Quat::from_rotation_z(body.facing);
        let turn = yaw * Quat::from_rotation_y(plan.climbing.posture.pitch - lean);
        let mut pose = Pose {
            pivot: place.pos.extend(floor + body.height + plan.climbing.posture.height),
            turn,
            hips: turn,
            ends: Vec::new(),
            hold: Vec3::ZERO,
            floor,
        };
        let holding = self.holding_arms(person);
        let out = -Vec2::from_angle(body.facing);
        pose.hold = held_beside(&pose, plan, &holding, out);
        let mut above = 0.8;
        pose.ends = (0..plan.parts.len())
            .map(|i| {
                let part = &plan.parts[i];
                let joint = pose.joint(plan, part);
                match part.role {
                    Role::Rigid => pose.at(plan, part.tip),
                    Role::Arm if holding.contains(&i) => pose.hold,
                    Role::Arm if alive => {
                        // One above the other.
                        above -= 0.2;
                        let up = (hook.at - joint).normalize_or(Vec3::Z);
                        joint + up * part.length() * (above + 0.2)
                    }
                    Role::Arm => joint - Vec3::Z * part.length() * 0.95,
                    Role::Leg => {
                        let rest = pose.at(plan, part.tip) - joint;
                        let down = -Vec3::Z * part.length() * 0.9;
                        joint + rest.lerp(down, 0.6).clamp_length_max(part.length() * 0.97)
                    }
                }
            })
            .collect();
        Some(pose)
    }
}
