//! Moving bodies: stepping, jumping, and parts coming off and being put back.

use std::{
    collections::BTreeSet,
    f32::consts::{PI, TAU},
};

use engine::{Entity, Join};
use glam::{Quat, Vec2, Vec3};

use crate::{
    AGENT_RADIUS, Body, DT, Event, Feet, Foot, Frame, GRAVITY, Layout, Line, Parts, Phase, Piece,
    Place, Role, Tumble, World, after_armour, systems,
};

/// Things on the floor that are higher than this keep people from stepping off an edge, in metres.
const ANKLES: f32 = 0.3;
/// How quickly pieces on the floor stop sliding, in metres per second squared.
const FRICTION: f32 = 9.0;
/// How far from where it belongs a limb may be before it is put there without a step.
const LOST: f32 = 2.0;
/// How much further behind than planned a limb may be before it steps early, in metres.
const LATE: f32 = 0.08;
/// Slower than this is standing, in metres per second.
const STANDING: f32 = 0.2;
/// How fast hips turn, in radians per second.
const HIPS: f32 = 12.0;
/// The middle of where crawling arms reach, ahead of the shoulders.
const ARM_REACH: f32 = 0.03;
/// How much of someone's speed is added to their lunge, and how fast they go up at least.
const LUNGE_RUN_UP: f32 = 0.3;
const LUNGE_RISE: f32 = 1.8;
/// How quickly people stop who slide over the floor, in metres per second squared.
const SLIDING: f32 = 16.0;
/// Seconds that someone lies still before getting up.
const DAZED: f32 = 0.2;
/// How much faster pushing off makes someone at most.
const SURGE: f32 = 0.25;
/// Of the health of a part, after putting it back on.
const REATTACHED: f32 = 0.5;
/// People who fall further than this don't land on their feet, in metres.
const HARD_LANDING: f32 = 1.0;
/// How fast people get away from the hull at least when they fall off, in metres per second.
const CLEAR: f32 = 2.2;
/// Those who move over an edge slower than this don't fall, in metres per tick. So nobody falls by
/// walking along it.
const CARELESS: f32 = 0.01;
/// Falling this far into the abyss is deadly.
const ABYSS: f32 = 30.0;
/// And there is no need to follow the corpse any further than this.
const FORGOTTEN: f32 = 60.0;
/// The oldest ones disappear.
const MAX_PIECES: usize = 40;

/// What happens to someone who goes over an edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Fall {
    None,
    /// How far below the floor is, in metres.
    Onto(f32),
    /// Out into the open, this way. There may be a floor somewhere below, or only the abyss.
    Out(Vec2),
}

/// Jumps that have started, and falling.
pub(crate) fn jumps(world: &mut World) -> Vec<Event> {
    let mut landed = Vec::new();
    let mut dying = Vec::new();
    let mut flying = Vec::new();
    for (person, body) in world.entities.bodies.iter_mut().filter(|(_, body)| body.in_air()) {
        if body.height < -FORGOTTEN {
            continue;
        }
        body.rise -= GRAVITY * DT;
        body.height += body.rise * DT;
        if body.is_lost() {
            flying.push((person, body.height - body.rise * DT, body.height));
            if body.height < -ABYSS {
                dying.push(person);
            }
        } else if body.height <= 0.0 {
            (body.height, body.rise) = (0.0, 0.0);
            landed.push(person);
        }
    }
    for person in dying {
        // The root is always vital.
        world.entities.parts[person].0[0] = Some(0.0);
    }
    for (person, before, now) in flying {
        if world.land(person, before, now) {
            landed.push(person);
        }
    }
    landed.into_iter().map(|person| Event::Landed { person }).collect()
}

/// How fast those who were knocked down move, and what they do next.
pub(crate) fn tumbles(world: &mut World) -> Vec<(Entity, Vec2)> {
    let mut moving = Vec::new();
    let all: Vec<Entity> = world.entities.bodies.entities().collect();
    for person in all {
        let Some(tumble) = world.entities.bodies[person].tumble else { continue };
        let seconds = world.tick.saturating_sub(tumble.since) as f32 * DT;
        let rise_time = world.rise_time(person);
        let (alive, plan) = (world.alive(person), &world.entities.anatomies[person]);
        let stands = plan.stance(&world.entities.parts[person]).legs > 0;
        let body = &mut world.entities.bodies[person];
        let phase = |phase| Some(Tumble { phase, since: world.tick, ..tumble });
        match tumble.phase {
            Phase::Lost => {}
            _ if !alive => body.tumble = None,
            Phase::Falling if body.in_air() => {}
            Phase::Falling => body.tumble = phase(Phase::Lying),
            Phase::Lying => {
                let slower = (body.vel.length() - SLIDING * DT).max(0.0);
                body.vel = body.vel.clamp_length_max(slower);
                if slower == 0.0 && seconds >= DAZED {
                    // Those without legs only crawl.
                    body.tumble = phase(Phase::Rising).filter(|_| stands);
                }
            }
            Phase::Rising if seconds >= rise_time || !stands => body.tumble = None,
            Phase::Rising => {}
        }
        if body.tumble.is_none() {
            body.vel = Vec2::ZERO;
            body.hips = body.facing;
        }
        moving.push((person, body.vel));
    }
    moving
}

/// Decides which limbs take a step, and to where.
pub(crate) fn steps(world: &mut World) {
    let all: Vec<Entity> = world.entities.bodies.entities().collect();
    for person in all {
        if world.is_coarse(person) {
            continue;
        }
        turn_hips(world, person);
        let (feet, cycle) = step(world, person);
        world.entities.bodies[person].cycle = cycle;
        if world.entities.feet[person] != feet {
            world.entities.feet[person] = feet;
        }
    }
}

/// Legs point to where they walk, forwards or backwards, as far as the body can twist.
fn turn_hips(world: &mut World, person: Entity) {
    let plan = &world.entities.anatomies[person];
    let twist = if plan.stance(&world.entities.parts[person]).legs > 0 { plan.twist } else { 0.0 };
    let body = &mut world.entities.bodies[person];
    let wrap = |angle: f32| (angle + PI).rem_euclid(TAU) - PI;
    let now = wrap(body.hips - body.facing);
    let mut goal = 0.0;
    if body.vel.length() > STANDING {
        let ahead = wrap(body.vel.to_angle() - body.facing);
        let back = wrap(ahead + PI);
        // Forwards is easier, and so is not turning them all the way around.
        let effort = |way: f32| way.abs() + (way.clamp(-twist, twist) - now).abs() * 0.3;
        goal = if effort(ahead) < effort(back) + 0.3 { ahead } else { back };
    }
    let turn = (goal.clamp(-twist, twist) - now).clamp(-HIPS * DT, HIPS * DT);
    body.hips = body.facing + (now + turn).clamp(-twist, twist);
}

/// Where the limbs are, and `Body::cycle`.
fn step(world: &World, person: Entity) -> (Feet, Option<f32>) {
    let entities = &world.entities;
    let (plan, parts) = (&entities.anatomies[person], &entities.parts[person]);
    let (body, place) = (&entities.bodies[person], entities.places[person]);
    let mut feet = entities.feet[person].clone();
    let stance = plan.stance(parts);
    let standing =
        parts.alive(plan) && !body.in_air() && body.tumble.is_none() && body.climb.is_none();
    let holding = world.holding_arms(person);
    let walks = |i: usize| {
        standing && parts.has(i) && plan.parts[i].role == stance.limbs && !holding.contains(&i)
    };
    let walking: Vec<usize> = (0..plan.parts.len()).filter(|i| walks(*i)).collect();
    for i in (0..feet.0.len()).filter(|i| !walking.contains(i)) {
        feet.0[i] = None;
    }
    if walking.is_empty() {
        return (feet, None);
    }

    let home = |i: usize| {
        let part = &plan.parts[i];
        let at = match part.role {
            Role::Leg => return Vec2::from_angle(body.hips).rotate(part.tip.truncate()),
            // Crawling: from ahead of the shoulders to behind them.
            _ => {
                let up = part.joint.z - plan.root().joint.z;
                let (sin, _) = stance.posture.pitch.sin_cos();
                Vec2::new(up * sin + ARM_REACH, part.joint.y * 1.4)
            }
        };
        Vec2::from_angle(body.facing).rotate(at)
    };
    let gates = world.gates(place.on);
    let nav = &entities.structures[place.on].nav;
    // Not into walls or over edges.
    let reachable = |step: Vec2| nav.walk(place.point(), step, &gates).pos;

    let speed = body.vel.length();
    let moving = speed > STANDING;
    let air = ((stance.step_time / DT).round() as u8).max(2);
    // Smaller steps when slower.
    let stride = stance.stride * (speed / (plan.speed * stance.speed)).min(1.0).sqrt();
    // Half of what it moves while they stand.
    let reach = body.vel.normalize_or_zero() * stride * 0.5;
    let goal = |i: usize, ticks_left: f32| home(i) + body.vel * ticks_left * DT + reach;

    let mut in_air = false;
    for &i in &walking {
        let lost = |foot: &Foot| foot.to.distance(place.pos) > LOST + speed * stance.step_time;
        let Some(foot) = feet.0[i].filter(|foot| !lost(foot)) else {
            let at = reachable(home(i));
            feet.0[i] = Some(Foot { from: at, to: at, since: 0, ticks: 0 });
            continue;
        };
        let since = world.tick.saturating_sub(foot.since);
        if since >= u64::from(foot.ticks) {
            continue;
        }
        in_air = true;
        // Keep aiming for where it should land. It stays where it is now.
        let done = Foot::ease(foot.progress(world.tick, 0.0));
        let goal = goal(i, (u64::from(foot.ticks) - since) as f32);
        if done < 0.9 && foot.to.distance(place.pos + goal) > 0.02 {
            let to = reachable(goal);
            let now = foot.from.lerp(foot.to, done);
            feet.0[i] = Some(Foot { from: (now - to * done) / (1.0 - done), to, ..foot });
        }
    }

    // How far those on the floor are from where they belong.
    let off = |i: usize| {
        let foot = feet.0[i].filter(|foot| foot.stands(world.tick))?;
        Some(foot.to - place.pos - home(i))
    };
    let groups: BTreeSet<u8> = walking.iter().map(|i| plan.parts[*i].group).collect();
    let members =
        |group: u8| walking.iter().copied().filter(move |i| plan.parts[*i].group == group);
    let mut cycle = body.cycle;
    let mut lifted = None;
    if moving {
        let ahead = body.vel / speed;
        let behind = |group: u8| {
            let all = members(group).filter_map(off).map(|off| -off.dot(ahead));
            all.fold(f32::MIN, f32::max)
        };
        let share = 1.0 / groups.len() as f32;
        let before = cycle;
        let mut now = before.unwrap_or(0.0) + DT / (f32::from(air) * DT + stride / speed);
        // Whoever is furthest behind starts, or steps before its turn.
        let order = || groups.iter().copied().enumerate();
        let furthest = order().max_by(|a, b| behind(a.1).total_cmp(&behind(b.1)));
        let late =
            |(_, group): &(usize, u8)| before.is_none() || behind(*group) > stride * 0.5 + LATE;
        if let Some((turn, group)) = furthest.filter(late) {
            lifted = Some(group);
            now = turn as f32 * share;
        } else {
            let turns = |cycle: f32| (cycle / share).floor() as usize;
            if turns(now) != turns(before.unwrap_or(0.0)) {
                lifted = order().find(|(turn, _)| *turn == turns(now) % groups.len()).map(|g| g.1);
            }
        }
        cycle = Some(now.rem_euclid(1.0));
    } else {
        cycle = None;
        // Put them where they belong, one group after another.
        let worst = walking.iter().filter_map(|i| Some((off(*i)?.length(), *i)));
        let worst = worst.max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, worst)) = worst.filter(|(off, _)| !in_air && *off > stance.slack) {
            lifted = Some(plan.parts[worst].group);
        }
    }

    let Some(group) = lifted else { return (feet, cycle) };
    let ready: Vec<usize> = members(group)
        .filter(|i| off(*i).is_some_and(|off| moving || off.length() > stance.slack * 0.5))
        .collect();
    for i in ready {
        let from = feet.0[i].map_or(place.pos, |foot| foot.to);
        let to = reachable(goal(i, f32::from(air)));
        feet.0[i] = Some(Foot { from, to, since: world.tick, ticks: air });
    }
    (feet, cycle)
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
        let control = self.in_control(person);
        let body = &mut self.entities.bodies[person];
        if control && !body.in_air() && body.climb.is_none() && speed > 0.0 {
            body.rise = speed;
        }
    }

    /// What steps do to someone's speed, and to how quickly they can change it. 1 is nothing.
    pub(crate) fn footing(&self, person: Entity) -> (f32, f32) {
        let entities = &self.entities;
        let (plan, parts) = (&entities.anatomies[person], &entities.parts[person]);
        let (body, stance) = (&entities.bodies[person], plan.stance(parts));
        let Some(cycle) = body.cycle.filter(|_| !body.in_air()) else { return (1.0, 1.0) };
        let feet = || plan.parts.iter().zip(&entities.feet[person].0);
        let groups: BTreeSet<u8> =
            feet().filter(|(_, foot)| foot.is_some()).map(|(part, _)| part.group).collect();
        // Every group pushes off once in each cycle. On average it doesn't change the speed.
        let speed = 1.0 + SURGE * stance.push * (cycle * groups.len() as f32 * TAU).cos();
        let on_floor = feet().filter_map(|(_, foot)| *foot).any(|foot| foot.stands(self.tick));
        (speed, if on_floor { 1.0 } else { 1.0 - stance.push })
    }

    /// Out of a jump, towards where someone looks. They land on their belly.
    pub fn lunge(&mut self, person: Entity) {
        let (plan, parts) = (&self.entities.anatomies[person], &self.entities.parts[person]);
        let strength = plan.stance(parts).jump;
        let body = &self.entities.bodies[person];
        if !self.in_control(person) || !body.in_air() || strength <= 0.0 {
            return;
        }
        let ahead = Vec2::from_angle(body.facing);
        let running = body.vel.dot(ahead).max(0.0) * LUNGE_RUN_UP;
        let push = ahead * (plan.lunge * strength + running);
        self.knock_down(person, push, body.rise.max(LUNGE_RISE * strength));
    }

    /// Throws someone to the floor, for example because of a blast. They fly off with this
    /// velocity, land on their back if it comes from ahead, and get up by themselves.
    pub fn knock_down(&mut self, person: Entity, push: Vec2, up: f32) {
        if !self.alive(person) {
            return;
        }
        for station in self.entities.stations.values_mut() {
            station.user.take_if(|user| *user == person);
        }
        if self.entities.bodies[person].is_overboard() {
            self.fall_off(person, push, up);
            return;
        }
        let since = self.tick;
        let body = &mut self.entities.bodies[person];
        let back = push.dot(Vec2::from_angle(body.facing)) < 0.0;
        body.tumble = Some(Tumble { phase: Phase::Falling, since, back });
        (body.vel, body.rise, body.crouching) = (push, up, false);
        body.climb = None;
    }

    /// Moves someone who may fall over an edge.
    pub(crate) fn advance(&self, person: Entity, step: Vec2) -> (Place, Fall) {
        let (body, from) = (&self.entities.bodies[person], self.entities.places[person]);
        let goal = Place { pos: from.pos + step, ..from };
        if body.is_lost() {
            return (goal, Fall::None);
        }
        let to = self.walk(from, step);
        if to.on == from.on
            && to.pos.distance(goal.pos) > CARELESS
            && let Some(below) = self.fall(to, goal)
        {
            return below;
        }
        (to, Fall::None)
    }

    /// What happens to someone at `edge` who moves on to `goal`, where there is no floor.
    fn fall(&self, edge: Place, goal: Place) -> Option<(Place, Fall)> {
        let (frames, structures) = (&self.entities.frames, &self.entities.structures);
        let (frame, nav) = (&frames[edge.on], &structures[edge.on].nav);
        // Something else may be in the way, like the hull of a ship.
        let ahead = (goal.pos - edge.pos).normalize_or_zero();
        let room = AGENT_RADIUS * 0.95;
        let low = edge.pos.extend(nav.height(edge.point()) + ANKLES);
        let solid = Line::Shot { past: None };
        if self.space(frame).cast(low, ahead.extend(0.0), room, solid).is_some() {
            return None;
        }
        let on_stairs = structures[edge.on].is_on_outer_stairs(edge);
        if on_stairs && structures[edge.on].is_beside_wall(goal.pos) {
            return None;
        }
        let (outside, goal) = if edge.deck == Layout::ROOF {
            match self.over_roof_edge(edge, goal.pos)? {
                (rim, Fall::Out(_)) => (true, rim),
                below => return Some(below),
            }
        } else if on_stairs {
            (true, goal)
        } else {
            let height = nav.height(edge.point());
            (nav.ledge_at(goal.point(), height, &self.gates(edge.on))?.outside, goal)
        };
        let height = self.floor_z(edge);
        let at = frame.to_world(goal.pos.extend(0.0)).truncate().extend(height);
        let below = (frames, structures).join().filter_map(|(on, (frame, structure))| {
            let (point, z) = structure.floor_below(frame.to_local(at), &self.gates(on))?;
            Some((Place { on, deck: point.deck, pos: point.pos }, height - z - frame.pos.z))
        });
        match below.min_by(|a, b| a.1.total_cmp(&b.1)) {
            // Outside they could still get past what is right below.
            Some((place, drop)) if !outside || drop <= HARD_LANDING => {
                Some((place, Fall::Onto(drop)))
            }
            _ => outside.then_some((goal, Fall::Out(ahead))),
        }
    }

    /// Someone falling outside moved between two heights, relative to the floor they left. Is there
    /// another floor between them? Then they land there.
    pub(crate) fn land(&mut self, person: Entity, before: f32, now: f32) -> bool {
        let from = self.entities.places[person];
        let floor = self.floor_z(from);
        let at = self.entities.frames[from.on].to_world(from.pos.extend(0.0)).truncate();
        // A bit above, to not miss a floor they are just touching.
        let start = at.extend(floor + before + 0.1);
        let all = (&self.entities.frames, &self.entities.structures).join();
        let floors = all.filter_map(|(on, (frame, structure))| {
            let below = structure.floor_below(frame.to_local(start), &self.gates(on));
            let (point, z) = below?;
            Some((Place { on, deck: point.deck, pos: point.pos }, z + frame.pos.z))
        });
        let highest = floors.max_by(|a, b| a.1.total_cmp(&b.1));
        let Some((place, _)) = highest.filter(|(_, z)| *z >= floor + now) else { return false };
        let since = self.tick;
        let turn = self.entities.frames[from.on].heading - self.entities.frames[place.on].heading;
        let vel = Vec2::from_angle(turn).rotate(self.entities.bodies[person].vel);
        systems::move_to(self, person, place);
        let body = &mut self.entities.bodies[person];
        body.vel = vel;
        (body.height, body.rise, body.climb) = (0.0, 0.0, None);
        body.tumble = body.tumble.map(|tumble| Tumble { phase: Phase::Lying, since, ..tumble });
        true
    }

    /// Lets go of someone who went over an edge.
    pub(crate) fn drop_off(&mut self, person: Entity, fall: Fall) {
        let body = &mut self.entities.bodies[person];
        let (vel, rise, tumbles) = (body.vel, body.rise, body.tumble.is_some());
        let Fall::Onto(drop) = fall else {
            if let Fall::Out(ahead) = fall {
                // Clear of the hull below.
                let slow = (CLEAR - vel.dot(ahead)).max(0.0);
                self.knock_down(person, vel + ahead * slow, rise);
                if let Some(tumble) = &mut self.entities.bodies[person].tumble {
                    tumble.phase = Phase::Lost;
                }
            }
            return;
        };
        body.height += drop;
        if tumbles {
            let tumble = Tumble { phase: Phase::Falling, since: self.tick, back: false };
            body.tumble = body.tumble.map(|now| match now.phase {
                Phase::Falling => now,
                _ => Tumble { back: now.back, ..tumble },
            });
        } else if drop > HARD_LANDING {
            self.knock_down(person, vel, rise);
        }
    }

    /// Alive, and not flying, lying down or getting up.
    pub fn in_control(&self, person: Entity) -> bool {
        self.alive(person) && self.entities.bodies[person].tumble.is_none()
    }

    /// Seconds that someone needs to get up. More without all legs.
    pub(crate) fn rise_time(&self, person: Entity) -> f32 {
        let (plan, parts) = (&self.entities.anatomies[person], &self.entities.parts[person]);
        plan.rise_time / plan.stance(parts).speed.max(0.1).sqrt()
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
        if self.is_climbing(person) {
            return self.climbing_speed(person);
        }
        let (plan, parts) = (&self.entities.anatomies[person], &self.entities.parts[person]);
        if plan.stance(parts).limbs == Role::Arm && self.hands_full(person) {
            return 0.0;
        }
        let crouch = self.entities.bodies[person].crouching && parts.count(plan, Role::Leg) > 0;
        let crouch = if crouch { plan.crouch.speed } else { 1.0 };
        plan.speed * plan.stance(parts).speed * crouch * self.breath(person)
    }

    /// Hurts one part of someone. It comes off if there is nothing left of it, and flies away with
    /// the velocity of `push`.
    pub fn hurt(&mut self, person: Entity, part: usize, damage: f32, push: Vec2) {
        let Some(health) = self.entities.parts[person].0.get_mut(part).and_then(Option::as_mut)
        else {
            return;
        };
        let armour = self.entities.anatomies[person].parts[part].armour;
        *health = (*health - after_armour(damage, armour)).max(0.0);
        if *health <= 0.0 && part != 0 {
            self.sever(person, part, push);
        }
    }

    /// Takes a part off, with everything attached to it. Nothing is left of it in the abyss.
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
        if entities.bodies[person].is_overboard() {
            return None;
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
            player: entities.crews.get(person).and_then(|crew| crew.player),
            suit: (entities.crews.get(person))
                .filter(|crew| crew.player.is_some())
                .map(|crew| crew.suit),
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

    /// Lets go of whatever someone is carrying. In the abyss it is gone.
    pub fn drop_carried(&mut self, person: Entity) {
        let Some(crew) = self.entities.crews.get_mut(person) else { return };
        let Some(piece) = crew.carrying.take() else { return };
        if self.entities.bodies[person].is_overboard() {
            self.entities.despawn(piece);
            return;
        }
        let from = self.entities.places[person];
        let Body { facing, vel, .. } = self.entities.bodies[person];
        let ahead = Vec2::from_angle(facing);
        let hold = self.pose(person, 0.0);
        let place: Place = from.at(self.entities.structures[from.on].nav.walk(
            from.point(),
            ahead * 0.5,
            &self.gates(from.on),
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
