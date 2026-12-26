//! Moving bodies: stepping, jumping, and parts coming off and being put back.

use std::collections::BTreeSet;

use engine::Entity;
use glam::{Quat, Vec2, Vec3};

use crate::{Body, DT, Feet, Foot, Frame, Parts, Piece, Place, Role, World};

const GRAVITY: f32 = 9.8;
/// How quickly pieces on the floor stop sliding, in metres per second squared.
const FRICTION: f32 = 9.0;
/// How far from where it belongs a limb may be before it is put there without a step.
const LOST: f32 = 2.0;
/// The same, but for not waiting for its turn to step, compared to the length of the limb.
const STRETCH: f32 = 0.75;
/// How far the body may move while a limb stands, compared to its length.
const LONGEST_STRIDE: f32 = 0.97;
/// The middle of where crawling arms reach, ahead of the shoulders.
const ARM_REACH: f32 = 0.03;
/// Of the health of a part, after putting it back on.
const REATTACHED: f32 = 0.5;
/// The oldest ones disappear.
const MAX_PIECES: usize = 40;

/// Jumps that have started, and falling.
pub(crate) fn jumps(world: &mut World) {
    for body in world.entities.bodies.values_mut().filter(|body| body.in_air()) {
        body.rise -= GRAVITY * DT;
        body.height += body.rise * DT;
        if body.height <= 0.0 {
            (body.height, body.rise) = (0.0, 0.0);
        }
    }
}

/// Decides which limbs take a step, and to where.
pub(crate) fn steps(world: &mut World) {
    let all: Vec<Entity> = world.entities.bodies.entities().collect();
    for person in all {
        let feet = step(world, person);
        if world.entities.feet[person] != feet {
            world.entities.feet[person] = feet;
        }
    }
}

fn step(world: &World, person: Entity) -> Feet {
    let entities = &world.entities;
    let (plan, parts) = (&entities.anatomies[person], &entities.parts[person]);
    let (body, place) = (&entities.bodies[person], entities.places[person]);
    let mut feet = entities.feet[person].clone();
    let stance = plan.stance(parts);
    let standing = parts.alive(plan) && !body.in_air();
    let holding = world.holding_arms(person);
    let walks = |i: usize| {
        standing && parts.has(i) && plan.parts[i].role == stance.limbs && !holding.contains(&i)
    };
    let walking: Vec<usize> = (0..plan.parts.len()).filter(|i| walks(*i)).collect();
    for i in (0..feet.0.len()).filter(|i| !walking.contains(i)) {
        feet.0[i] = None;
    }
    if walking.is_empty() {
        return feet;
    }

    let turn = Vec2::from_angle(body.facing);
    let home = |i: usize| {
        let part = &plan.parts[i];
        let at = match part.role {
            Role::Leg => part.tip.truncate(),
            // Crawling: from ahead of the shoulders to behind them.
            _ => {
                let up = part.joint.z - plan.root().joint.z;
                let (sin, _) = stance.posture.pitch.sin_cos();
                Vec2::new(up * sin + ARM_REACH, part.joint.y * 1.4)
            }
        };
        place.pos + turn.rotate(at)
    };
    // How far limbs go past where they belong, so that they are there on average.
    let groups = walking.iter().map(|i| plan.parts[*i].group).collect::<BTreeSet<_>>().len();
    // While the others take their turn.
    let stands = ((groups as f32 - 1.0) * stance.step_time).max(stance.rest_time);
    // The faster, the quicker the steps, or limbs would have to reach further than they can.
    let shortest = walking.iter().map(|i| plan.parts[*i].length()).fold(f32::MAX, f32::min);
    let stride = body.vel.length() * stands.max(stance.step_time);
    let hurry = (shortest * LONGEST_STRIDE / stride.max(1e-3)).min(1.0);
    let ticks = |seconds: f32| ((seconds * hurry / DT).round() as u64).max(2);
    let (air, rest) = (ticks(stance.step_time), ticks(stance.rest_time));
    let rest = if stance.rest_time > 0.0 { rest } else { 0 };
    // They swing a bit further back than ahead.
    let lead = body.vel * (air as f32 * DT + stands * hurry * 0.4);
    let gates = world.gates(place.on);
    let nav = &entities.structures[place.on].nav;
    // Not into walls or over edges.
    let goal = |i: usize| {
        let step = home(i) + lead - place.pos;
        nav.walk(place.point(), step, gates).pos
    };

    let mut in_air = false;
    let mut errors = Vec::new();
    let mut ready = Vec::new();
    for &i in &walking {
        let foot = feet.0[i].filter(|foot| foot.to.distance(home(i)) < LOST + lead.length());
        let Some(foot) = foot else {
            let at = nav.walk(place.point(), home(i) - place.pos, gates).pos;
            feet.0[i] = Some(Foot { from: at, to: at, since: 0, ticks: 0 });
            continue;
        };
        let since = world.tick.saturating_sub(foot.since);
        let length = plan.parts[i].length();
        if since < u64::from(foot.ticks) {
            in_air = true;
            // Aim for somewhere else if the body went another way. It stays where it is now.
            let done = Foot::ease(foot.progress(world.tick, 0.0));
            if done < 0.75 && foot.to.distance(home(i) + lead) > length * 1.3 {
                let to = goal(i);
                let now = foot.from.lerp(foot.to, done);
                feet.0[i] = Some(Foot { from: (now - to * done) / (1.0 - done), to, ..foot });
            }
        }
        // The goal takes longer to find, so only if it matters.
        if since >= u64::from(foot.ticks) && foot.to.distance(home(i) + lead) > stance.slack {
            let error = foot.to.distance(goal(i));
            // For example by suddenly turning back.
            let stretched = foot.to.distance(home(i)) > length * STRETCH;
            let rested = since >= u64::from(foot.ticks) + rest;
            if error > stance.slack && (stretched || rested) {
                ready.push((stretched, error, i));
            }
            errors.push((error, i));
        }
    }
    // Only those that are stretched too far don't wait for others to land.
    let next = ready.into_iter().filter(|(stretched, ..)| *stretched || !in_air);
    let worst = next.max_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let Some((.., worst)) = worst else { return feet };
    let group = plan.parts[worst].group;
    // Everyone in the group, or some would fall out of step.
    for (error, i) in errors {
        if plan.parts[i].group == group && error > stance.slack * 0.5 {
            let from = feet.0[i].map_or(home(i), |foot| foot.to);
            feet.0[i] = Some(Foot { from, to: goal(i), since: world.tick, ticks: air as u8 });
        }
    }
    feet
}

/// What comes off slides over the floor a little.
pub(crate) fn pieces(world: &mut World) {
    let moving = world.entities.pieces.iter().filter(|(_, piece)| piece.vel != Vec2::ZERO);
    let moving: Vec<Entity> = moving.map(|(entity, _)| entity).collect();
    for entity in moving {
        let Some(from) = world.entities.places.get(entity).copied() else { continue };
        let vel = world.entities.pieces[entity].vel;
        let to = world.walk(from, vel * DT);
        let (old, new) = (world.entities.frames[from.on], world.entities.frames[to.on]);
        let piece = &mut world.entities.pieces[entity];
        piece.facing += old.heading - new.heading;
        let slower = vel.clamp_length_max((vel.length() - FRICTION * DT).max(0.0));
        piece.vel = new.turn_to_local(old.turn_to_world(slower));
        world.entities.places[entity] = to;
    }
}

/// Keeps limbs where they are in the world when someone steps onto something else.
pub(crate) fn change_frame(feet: &mut Feet, from: &Frame, to: &Frame) {
    for foot in feet.0.iter_mut().flatten() {
        for pos in [&mut foot.from, &mut foot.to] {
            *pos = to.to_local(from.to_world(pos.extend(0.0))).truncate();
        }
    }
}

impl World {
    /// Starts a jump, if possible.
    pub fn jump(&mut self, person: Entity) {
        let (plan, parts) = (&self.entities.anatomies[person], &self.entities.parts[person]);
        let speed = plan.jump * plan.stance(parts).jump;
        let alive = parts.alive(plan);
        let body = &mut self.entities.bodies[person];
        if alive && !body.in_air() && speed > 0.0 {
            body.rise = speed;
        }
    }

    pub fn alive(&self, person: Entity) -> bool {
        let entities = &self.entities;
        match (entities.parts.get(person), entities.anatomies.get(person)) {
            (Some(parts), Some(plan)) => entities.bodies.has(person) && parts.alive(plan),
            _ => false,
        }
    }

    /// Metres per second.
    pub fn speed(&self, person: Entity) -> f32 {
        let (plan, parts) = (&self.entities.anatomies[person], &self.entities.parts[person]);
        let crouch = self.entities.bodies[person].crouching && parts.count(plan, Role::Leg) > 0;
        plan.speed * plan.stance(parts).speed * if crouch { plan.crouch.speed } else { 1.0 }
    }

    /// Hurts one part of someone. It comes off if there is nothing left of it, and flies away with
    /// the velocity of `push`.
    pub fn hurt(&mut self, person: Entity, part: usize, damage: f32, push: Vec2) {
        let Some(health) = self.entities.parts[person].0.get_mut(part).and_then(Option::as_mut)
        else {
            return;
        };
        *health = (*health - damage).max(0.0);
        if *health <= 0.0 && part != 0 {
            self.sever(person, part, push);
        }
    }

    /// Takes a part off, with everything attached to it.
    pub fn sever(&mut self, person: Entity, part: usize, push: Vec2) -> Option<Entity> {
        if part == 0 || !self.entities.parts[person].has(part) {
            return None;
        }
        let limbs = self
            .pose(person, 0.0)
            .limbs(&self.entities.anatomies[person], &self.entities.parts[person]);
        let points = &limbs.iter().find(|limb| limb.part == part)?.points;
        let ends = [points[0], points[points.len() - 1]];
        let (middle, along) = (ends[0].midpoint(ends[1]), ends[1] - ends[0]);

        let entities = &mut self.entities;
        let anatomy = entities.anatomies[person].clone();
        let parts = &mut entities.parts[person];
        let mut off = Parts(vec![None; parts.0.len()]);
        for i in anatomy.branch(part) {
            off.0[i] = parts.0[i].take();
        }
        // The same way as it is now, so that it doesn't jump.
        let yaw = Quat::from_rotation_z(entities.bodies[person].facing);
        let plan = &anatomy.parts[part];
        let rest = (yaw * (plan.tip - plan.joint)).normalize_or(Vec3::X);
        let turn = Quat::from_rotation_arc(rest, along.normalize_or(rest)) * yaw;
        let turn = turn * Piece::level(&anatomy, part).inverse();
        let from = entities.places[person];
        let floor = entities.structures[from.on].nav.height(from.point());
        let body = &entities.bodies[person];
        let piece = Piece {
            root: part,
            // Falls over forwards if it was upright.
            facing: if along.truncate().length() > 0.5 * along.length() {
                along.truncate().to_angle()
            } else {
                body.facing
            },
            turn,
            // Also a little away from the body, so that it doesn't land under it.
            vel: body.vel * 0.5 + push + (middle.truncate() - from.pos).normalize_or_zero(),
            since: self.tick,
            drop: (middle.z - floor).max(0.0),
            player: entities.crews.get(person).map(|crew| crew.player),
        };
        let place = self.walk(from, middle.truncate() - from.pos);
        let facing_change =
            self.entities.frames[from.on].heading - self.entities.frames[place.on].heading;
        let entity = self.entities.spawn();
        self.entities.insert(entity, place);
        self.entities.insert(entity, anatomy);
        self.entities.insert(entity, off);
        let turn = Quat::from_rotation_z(facing_change) * piece.turn;
        let facing = piece.facing + facing_change;
        self.entities.insert(entity, Piece { facing, turn, ..piece });
        self.tidy_pieces();
        Some(entity)
    }

    fn tidy_pieces(&mut self) {
        let lying: Vec<Entity> =
            self.entities.pieces.entities().filter(|e| self.entities.places.has(*e)).collect();
        for entity in lying.iter().take(lying.len().saturating_sub(MAX_PIECES)) {
            self.entities.despawn(*entity);
        }
    }

    /// Which part of someone a piece could be, if they are missing one.
    pub fn fits(&self, piece: Entity, person: Entity) -> Option<usize> {
        if !self.alive(person) {
            return None;
        }
        let entities = &self.entities;
        let root = entities.pieces.get(piece)?.root;
        let (plan, theirs) = (&entities.anatomies[piece], &entities.anatomies[person]);
        if plan != theirs {
            return None;
        }
        let parts = &entities.parts[person];
        let fits = |i: &usize| {
            let part = &plan.parts[*i];
            !parts.has(*i)
                && part.kind == plan.parts[root].kind
                && part.parent.is_some_and(|parent| parts.has(parent))
                && plan.branch(*i).len() == plan.branch(root).len()
        };
        // Rather where it came from.
        Some(root).filter(fits).or_else(|| (0..plan.parts.len()).find(fits))
    }

    /// Puts a piece back on. It is still damaged.
    pub fn attach(&mut self, piece: Entity, person: Entity) -> bool {
        let Some(part) = self.fits(piece, person) else { return false };
        let entities = &mut self.entities;
        let (plan, off) = (&entities.anatomies[piece], entities.parts[piece].clone());
        let root = entities.pieces[piece].root;
        let parts = &mut entities.parts[person];
        for (to, from) in plan.branch(part).into_iter().zip(plan.branch(root)) {
            let health = plan.parts[to].health;
            parts.0[to] = off.0[from].map(|now| now.max(health * REATTACHED));
        }
        entities.despawn(piece);
        for crew in entities.crews.values_mut() {
            crew.carrying.take_if(|carried| *carried == piece);
        }
        true
    }

    /// Lets go of whatever someone is carrying.
    pub fn drop_carried(&mut self, person: Entity) {
        let Some(crew) = self.entities.crews.get_mut(person) else { return };
        let Some(piece) = crew.carrying.take() else { return };
        let from = self.entities.places[person];
        let Body { facing, vel, .. } = self.entities.bodies[person];
        let ahead = Vec2::from_angle(facing);
        let hold = self.pose(person, 0.0);
        let place: Place = from.at(self.entities.structures[from.on].nav.walk(
            from.point(),
            ahead * 0.5,
            self.gates(from.on),
        ));
        let since = self.tick;
        if let Some(piece) = self.entities.pieces.get_mut(piece) {
            piece.facing = facing + std::f32::consts::FRAC_PI_2;
            piece.turn = Quat::from_rotation_z(piece.facing);
            piece.vel = vel * 0.5;
            piece.since = since;
            piece.drop = (hold.hold.z - hold.floor).max(0.0);
        }
        self.entities.insert(piece, place);
    }
}
