//! Where every bone is. It follows from the state of the world, so shots hit what is drawn, and
//! nothing about it has to be sent.

use engine::Entity;
use glam::{Quat, Vec2, Vec3};

use crate::{
    BodyPlan, DT, Foot, NavPoint, PartPlan, Parts, Piece, Posture, Role, World, geom::ray_capsule,
};

/// Limits how far the knees bend to keep the feet on the floor, compared to the normal height.
const DEEPEST: f32 = 0.6;
/// In radians, however fast it goes.
const MOST_LEAN: f32 = 0.25;
const GRAVITY: f32 = 9.8;
/// Shots that miss by less than this still hit, in metres.
const EASY_HITS: f32 = 0.04;

/// In the space of the frame that the body is on.
#[derive(Clone, Debug)]
pub struct Pose {
    /// The joint of the root.
    pub pivot: Vec3,
    pub turn: Quat,
    /// The same for the legs, which can point somewhere else.
    pub hips: Quat,
    /// Where the tip of each part should be. Only matters for limbs.
    pub ends: Vec<Vec3>,
    /// Where things are held, and shot from.
    pub hold: Vec3,
    /// Height of the floor below.
    pub floor: f32,
}

/// The corners of the bones of a part, from the joint to the tip.
#[derive(Clone, Debug)]
pub struct Limb {
    pub part: usize,
    pub points: Vec<Vec3>,
}

impl Pose {
    /// Standing still at the origin, looking along x.
    pub fn rest(plan: &BodyPlan) -> Self {
        Self {
            pivot: plan.root().joint,
            turn: Quat::IDENTITY,
            hips: Quat::IDENTITY,
            ends: plan.parts.iter().map(|part| part.tip).collect(),
            hold: Vec3::ZERO,
            floor: 0.0,
        }
    }

    /// Where a point of the resting body is now, if it doesn't move by itself.
    pub fn at(&self, plan: &BodyPlan, point: Vec3) -> Vec3 {
        self.pivot + self.turn * (point - plan.root().joint)
    }

    /// Where a part is attached.
    pub fn joint(&self, plan: &BodyPlan, part: &PartPlan) -> Vec3 {
        let turn = if part.role == Role::Leg { self.hips } else { self.turn };
        self.pivot + turn * (part.joint - plan.root().joint)
    }

    /// All parts that are there.
    pub fn limbs(&self, plan: &BodyPlan, parts: &Parts) -> Vec<Limb> {
        let there = plan.parts.iter().enumerate().filter(|(i, _)| parts.has(*i));
        there
            .map(|(i, part)| {
                let joint = self.joint(plan, part);
                let points = match part.role {
                    Role::Rigid => vec![joint, self.at(plan, part.tip)],
                    Role::Leg => bend(part, joint, self.ends[i], self.hips * part.bend),
                    Role::Arm => bend(part, joint, self.ends[i], self.turn * part.bend),
                };
                Limb { part: i, points }
            })
            .collect()
    }
}

/// Bends the bones so that they reach from `joint` to `tip`, or as far as they can (FABRIK).
fn bend(part: &PartPlan, joint: Vec3, tip: Vec3, towards: Vec3) -> Vec<Vec3> {
    let count = part.bones.len();
    let length: f32 = part.bones.iter().map(|bone| bone.length).sum();
    let tip = joint + (tip - joint).clamp_length_max(length * 0.999);
    let mut points: Vec<Vec3> = (0..=count)
        .map(|i| {
            let along = i as f32 / count as f32;
            joint.lerp(tip, along) + towards * length * along * (1.0 - along)
        })
        .collect();
    for _ in 0..10 {
        points[count] = tip;
        for i in (0..count).rev() {
            points[i] = step_from(points[i + 1], points[i], part.bones[i].length);
        }
        points[0] = joint;
        for i in 0..count {
            points[i + 1] = step_from(points[i], points[i + 1], part.bones[i].length);
        }
    }
    points
}

fn step_from(from: Vec3, towards: Vec3, length: f32) -> Vec3 {
    from + (towards - from).normalize_or(Vec3::NEG_Z) * length
}

impl Foot {
    pub(crate) fn stands(&self, tick: u64) -> bool {
        tick.saturating_sub(self.since) >= u64::from(self.ticks)
    }

    /// 0..1, or 1 when it stands. `now` is in ticks since `tick`.
    pub(crate) fn progress(&self, tick: u64, now: f32) -> f32 {
        let ticks = tick.saturating_sub(self.since) as f32 + now;
        (ticks / f32::from(self.ticks.max(1))).clamp(0.0, 1.0)
    }

    /// How far it is between the two places. It starts and stops gently.
    pub(crate) fn ease(progress: f32) -> f32 {
        progress * progress * (3.0 - 2.0 * progress)
    }
}

impl World {
    /// How someone holds their body when all is still.
    pub fn posture(&self, person: Entity) -> Posture {
        let entities = &self.entities;
        let (plan, parts) = (&entities.anatomies[person], &entities.parts[person]);
        if !parts.alive(plan) {
            return plan.dead;
        }
        let Posture { height, pitch } = plan.stance(parts).posture;
        // Lying down already is as low as it gets.
        if entities.bodies[person].crouching && parts.count(plan, Role::Leg) > 0 {
            return Posture {
                height: height * plan.crouch.height,
                pitch: pitch + plan.crouch.pitch,
            };
        }
        Posture { height, pitch }
    }

    /// `now` is how many ticks after the last one, and may be negative.
    pub fn pose(&self, person: Entity, now: f32) -> Pose {
        let entities = &self.entities;
        let (plan, parts) = (&entities.anatomies[person], &entities.parts[person]);
        let (body, place) = (&entities.bodies[person], entities.places[person]);
        let nav = &entities.structures[place.on].nav;
        let floor = nav.height(place.point());
        let alive = parts.alive(plan);
        let stance = plan.stance(parts);
        let posture = self.posture(person);
        let yaw = Quat::from_rotation_z(body.facing);
        let forward = yaw * Vec3::X;

        // Sags to where legs are missing.
        let mut missing = Vec2::ZERO;
        for (part, _) in plan.parts.iter().zip(&parts.0).filter(|(_, now)| now.is_none()) {
            if part.role == Role::Leg && stance.limbs == Role::Leg && stance.legs > 0 {
                missing += part.tip.truncate();
            }
        }
        let sag = missing.clamp_length_max(1.0) * if alive { 0.25 } else { 0.0 };
        let sagging = Quat::from_rotation_x(-sag.y) * Quat::from_rotation_y(sag.x);
        let lean = (body.vel * stance.lean).clamp_length_max(MOST_LEAN);
        let lean = Quat::from_scaled_axis(Vec3::new(-lean.y, lean.x, 0.0));
        let turn = lean * yaw * sagging * Quat::from_rotation_y(posture.pitch);
        let hips = Quat::from_rotation_z(body.hips) * sagging;

        let ground = floor + body.height;
        let root = plan.root().joint;
        let mut pose = Pose {
            pivot: place.pos.extend(ground + posture.height) + yaw * root.with_z(0.0),
            turn,
            hips,
            ends: Vec::new(),
            hold: Vec3::ZERO,
            floor,
        };

        // Feet stay where they are.
        let feet: Vec<Option<Vec3>> = plan
            .parts
            .iter()
            .zip(&entities.feet[person].0)
            .map(|(part, foot)| {
                let foot = foot.filter(|_| alive)?;
                let t = foot.progress(self.tick, now);
                let pos = foot.from.lerp(foot.to, Foot::ease(t));
                let mut height = nav.height(NavPoint { deck: place.deck, pos });
                if (height - floor).abs() > 0.6 {
                    height = floor; // off the edge of something
                }
                let up = (t * std::f32::consts::PI).sin();
                pose.pivot.z += up * stance.hop;
                let sole = if part.role == Role::Leg { part.tip.z } else { 0.05 };
                Some(pos.extend(height + sole + up * stance.lift))
            })
            .collect();
        // Go down until they can reach the floor.
        let lowest = ground + posture.height * DEEPEST;
        for (part, foot) in plan.parts.iter().zip(&feet) {
            let (Role::Leg, Some(foot)) = (part.role, foot) else { continue };
            let length: f32 = part.bones.iter().map(|bone| bone.length).sum();
            let joint = pose.joint(plan, part);
            let across = (joint - *foot).truncate().length_squared();
            let highest = foot.z + ((length * 0.98).powi(2) - across).max(0.0).sqrt();
            pose.pivot.z = pose.pivot.z.min((pose.pivot.z + highest - joint.z).max(lowest));
        }

        let arms = || plan.parts.iter().filter(|part| part.role == Role::Arm);
        let shoulders = match arms().count() {
            0 => pose.at(plan, plan.root().tip),
            count => arms().map(|arm| pose.at(plan, arm.joint)).sum::<Vec3>() / count as f32,
        };
        pose.hold = shoulders + forward * 0.42 - Vec3::Z * 0.22;
        pose.hold.z = pose.hold.z.max(floor + 0.2);

        let holding = self.holding_arms(person);
        pose.ends = (0..plan.parts.len())
            .map(|i| {
                let part = &plan.parts[i];
                if let Some(foot) = feet[i] {
                    return foot;
                }
                if holding.contains(&i) {
                    return pose.hold + yaw * Vec3::Y * part.tip.y.signum() * 0.05;
                }
                let turn = if part.role == Role::Leg { pose.hips } else { pose.turn };
                let mut tip = pose.pivot + turn * (part.tip - root);
                if alive && part.role == Role::Arm {
                    // Swings against the leg on the same side.
                    let same_side = |leg: &usize| plan.parts[*leg].tip.y * part.tip.y > 0.0;
                    let mut legs = (0..feet.len()).filter(|i| plan.parts[*i].role == Role::Leg);
                    if let Some((leg, foot)) =
                        legs.find(same_side).and_then(|leg| Some((leg, feet[leg]?)))
                    {
                        let ahead = (foot - pose.joint(plan, &plan.parts[leg])).dot(forward);
                        tip += forward * ahead * -0.7 + Vec3::Z * ahead.abs() * 0.25;
                    }
                }
                if body.in_air() && part.role == Role::Leg {
                    tip += Vec3::Z * 0.12 - forward * 0.08;
                }
                tip.with_z(tip.z.max(ground + 0.04))
            })
            .collect();
        pose
    }

    /// The arms that are busy with something.
    pub(crate) fn holding_arms(&self, person: Entity) -> Vec<usize> {
        let (plan, parts) = (&self.entities.anatomies[person], &self.entities.parts[person]);
        let Some(crew) = self.entities.crews.get(person).filter(|_| parts.alive(plan)) else {
            return Vec::new();
        };
        let mut hands = crew.hands_needed();
        if plan.stance(parts).limbs == Role::Arm {
            hands = hands.min(1); // it needs the others to move
        }
        let arms = (0..plan.parts.len()).rev().filter(|i| plan.parts[*i].role == Role::Arm);
        arms.filter(|i| parts.has(*i)).take(hands).collect()
    }

    /// The bones of something that came off, where it lies or falls.
    pub fn piece_limbs(&self, entity: Entity, now: f32) -> Option<Vec<Limb>> {
        let entities = &self.entities;
        let (piece, place) = (entities.pieces.get(entity)?, entities.places.get(entity)?);
        let time = (self.tick.saturating_sub(piece.since) as f32 + now).max(0.0) * DT;
        let height = (piece.drop + 1.5 * time - GRAVITY * 0.5 * time * time).max(0.0);
        let floor = entities.structures[place.on].nav.height(place.point());
        // Turns until it lies down.
        let landing = (1.5 + (1.5_f32.powi(2) + 2.0 * GRAVITY * piece.drop).sqrt()) / GRAVITY;
        let turn = piece.turn.slerp(Quat::from_rotation_z(piece.facing), (time / landing).min(1.0));
        let (plan, parts) = (&entities.anatomies[entity], &entities.parts[entity]);
        let mut limbs = piece.limbs(plan, parts, place.pos.extend(floor + height), turn);
        // Long ones touch the floor before their middle does.
        let thickness = plan.parts[piece.root].bones[0].width.max_element() * 0.5;
        let points = || limbs.iter().flat_map(|limb| &limb.points);
        let lowest = points().map(|point| point.z).fold(f32::MAX, f32::min);
        let lift = Vec3::Z * (floor + thickness - lowest).max(0.0);
        for point in limbs.iter_mut().flat_map(|limb| &mut limb.points) {
            *point += lift;
        }
        Some(limbs)
    }

    /// The closest part that a ray hits, and how far away. Everything is relative to `on`.
    pub fn raycast_bodies(
        &self,
        on: Entity,
        origin: Vec3,
        dir: Vec3,
        now: f32,
        who: impl Fn(Entity) -> bool,
    ) -> Option<(f32, Entity, usize)> {
        let entities = &self.entities;
        let base = &entities.frames[on];
        let mut closest: Option<(f32, Entity, usize)> = None;
        for person in entities.bodies.entities().filter(|person| who(*person)) {
            let (plan, parts) = (&entities.anatomies[person], &entities.parts[person]);
            let frame = entities.frames[entities.places[person].on].seen_from(base);
            for limb in self.pose(person, now).limbs(plan, parts) {
                let ends = limb.points.windows(2).zip(&plan.parts[limb.part].bones);
                for (ends, bone) in ends {
                    let [a, b] = [ends[0], ends[1]].map(|point| frame.to_world(point));
                    let radius = bone.width.element_sum() * 0.25 + EASY_HITS;
                    if let Some(distance) = ray_capsule(origin, dir, a, b, radius)
                        && closest.is_none_or(|(best, ..)| distance < best)
                    {
                        closest = Some((distance, person, limb.part));
                    }
                }
            }
        }
        closest
    }
}

impl Piece {
    /// Turns a part from how it is on a resting body to lying along X.
    pub(crate) fn level(plan: &BodyPlan, part: usize) -> Quat {
        let part = &plan.parts[part];
        Quat::from_rotation_arc((part.tip - part.joint).normalize_or(Vec3::X), Vec3::X)
    }

    /// With its middle at `at`, and lying down if `turn` is level.
    pub fn limbs(&self, plan: &BodyPlan, parts: &Parts, at: Vec3, turn: Quat) -> Vec<Limb> {
        let mut limbs = Pose::rest(plan).limbs(plan, parts);
        let root = &plan.parts[self.root];
        let turn = turn * Self::level(plan, self.root);
        let middle = root.joint.midpoint(root.tip);
        for point in limbs.iter_mut().flat_map(|limb| &mut limb.points) {
            *point = at + turn * (*point - middle);
        }
        limbs
    }
}
