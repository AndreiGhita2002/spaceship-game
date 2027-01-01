//! Climbing on the outside of ships: getting out onto the hull, along it, and back in.

use engine::{Entity, Join};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::{
    DECK_HEIGHT, DT, Gates, HANDS, Layout, Line, MachineKind, Phase, Place, PlayerInput, Rect,
    Role, Slat, Stairs, StairsKind, Tumble, WALL_THICKNESS, World,
    entities::Plan,
    layout::CLIMBING,
    limbs::Fall,
    shapes::{self, Shape},
    systems::move_to,
};

/// From the middle of someone to the surface that they hang on, in metres.
pub const HANGING: f32 = 0.35;
/// How far away from the middle of someone the hull may be for them to grab it, in metres.
const REACH: f32 = 1.3;
/// The same for rungs, for those who jump at them.
const FAR_REACH: f32 = 1.9;
/// How far beside rungs people get hold of them, walking and jumping, in metres.
const BESIDE_RUNGS: [f32; 2] = [0.6, 1.3];
/// Whoever walks over an edge beside rungs takes them if it is further down than this, in metres.
const DEEP: f32 = 0.5;
/// How far away ladders inside can be, for those who walk against them and those who jump, in metres.
const LADDER_REACH: [f32; 2] = [0.6, 1.3];
/// Nobody gets onto the very ends of a ladder that way. 0 is the top and 1 the bottom.
const LADDER_ENDS: [f32; 2] = [0.08, 0.92];
/// How fast people pull themselves to where they hang, and through holes, in metres per second.
const PULLING: f32 = 2.6;
/// Of the chest above the feet. The deck beside it is the one that they are at.
const CHEST: f32 = 0.9;
/// How far below the end of the wall the feet stay, so that the hands hold on to its edge, in metres.
const BELOW_TOP: f32 = 1.35;
/// How far below the hull the feet of someone who falls can be for them to still get hold of it.
const LAST_CHANCE: f32 = 1.8;
/// People climb over what sticks out no further than this, in metres, like thrusters and turrets. They have to go around
/// larger things.
const OVERHANG: f32 = 0.85;
/// How far into the hull machines go on for climbers, in metres.
const ROOT: f32 = 2.0;
/// How far beside small things people start to climb over them, in metres.
const SLOPE: f32 = 0.6;
/// Of the speed that is left without any limbs. Nobody is ever stuck.
const WORST: f32 = 0.2;
/// Compared to climbing normally.
const BRACED: f32 = 0.35;
/// How high or low a floor may be for people to get in there, in metres.
const SILL: f32 = 1.7;
/// How fast people turn towards the wall, in radians per second.
const TURNING: f32 = 9.0;

/// Holding on to the hull of what the `Place` is on. `Place::pos` is outside of it, and
/// `Place::deck` is the closest one. `Body::height` follows from `z`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Climb {
    /// Of the feet, in the frame.
    pub z: f32,
    /// Away from the hull.
    pub out: Vec2,
    /// On the way back in, to this floor, or over something to this place on the roof.
    pub into: Option<Place>,
    /// On the way onto a ladder inside, so they were never out on the hull.
    pub inside: bool,
}

/// A place to hang on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hold {
    pub pos: Vec2,
    pub out: Vec2,
}

/// What people can climb on beside a deck, and how far its surface is from that shape: the hull, and what
/// sticks out of it.
fn faces(plan: &Plan, deck: usize) -> Vec<(Shape, f32)> {
    let hull = (plan.layout.outline.clone(), WALL_THICKNESS * 0.5);
    let machines = plan.layout.bulky(deck);
    // They go on into the hull, so that nobody ends up between it and them.
    let rooted = |shape: &Slat| {
        let out = shapes::nearest(&plan.layout.outline, shape.middle).normal;
        let inner = |corner: Vec2| (corner - shape.middle).dot(out) < 0.0;
        let root = |corner: Vec2| if inner(corner) { corner - out * ROOT } else { corner };
        shape.corners().map(root).to_vec()
    };
    [hull].into_iter().chain(machines.map(|spot| (rooted(&spot.shape), 0.0))).collect()
}

/// How far below z = 0 the hull goes.
pub(crate) fn bottom(layout: &Layout) -> f32 {
    Layout::deck_z(layout.decks.len().saturating_sub(1))
}

/// The deck beside the chest of someone.
pub(crate) fn deck_at(layout: &Layout, z: f32) -> usize {
    let below = (-(z + CHEST) / DECK_HEIGHT).ceil().max(0.0) as usize;
    below.min(layout.decks.len().saturating_sub(1))
}

/// Where someone at `pos` hangs, who holds on to the side that faces `out` so far, if any. It goes around
/// corners, and changes to whatever else gets in the way.
pub(crate) fn hang(plan: &Plan, deck: usize, pos: Vec2, out: Option<Vec2>) -> Hold {
    let faces = faces(plan, deck);
    let off = |pos: Vec2| {
        faces.iter().map(move |(shape, skin)| {
            let near = shapes::nearest(shape, pos);
            (near.distance - skin - HANGING, near.normal)
        })
    };
    // Rather what it is already.
    let effort =
        |(away, normal): (f32, Vec2)| away.abs() - out.map_or(0.0, |out| normal.dot(out) * 0.5);
    let closest = off(pos).min_by(|a, b| effort(*a).total_cmp(&effort(*b)));
    let (away, mut out) = closest.expect("there is a hull");
    let mut to = pos - out * away;
    // Not inside of anything else.
    for _ in 0..3 {
        let deepest = off(to).min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((away, normal)) = deepest.filter(|(away, _)| *away < -0.004) else { break };
        to -= normal * away;
        out = normal;
    }
    Hold { pos: to, out }
}

/// Like `hang`, and further out where something small is in the way, like a thruster. People climb over it and
/// still face the hull, instead of going around it.
pub(crate) fn hold(plan: &Plan, deck: usize, pos: Vec2, out: Option<Vec2>) -> Hold {
    let Hold { pos, out } = hang(plan, deck, pos, out);
    let small = plan.layout.outside(deck).filter(|spot| match spot.kind {
        MachineKind::Turret(_) | MachineKind::Thruster => true,
        // Engines are walls of their own, and people reach over cameras.
        _ => false,
    });
    let height = |Slat { middle, along, half }: Slat| {
        let off = pos - middle;
        let near = off.length() < half.length() + HANGING + SLOPE;
        let beside = (off.dot(along).abs() - half.x) / SLOPE;
        let t = (1.0 - beside).clamp(0.0, 1.0);
        if near { 2.0 * half.y * t * t * (3.0 - 2.0 * t) } else { 0.0 }
    };
    let lift = small.map(|spot| height(spot.shape)).fold(0.0, f32::max);
    Hold { pos: pos + out * lift, out }
}

/// Where someone inside of the hull, or too close to it, has to go to be outside of it.
pub(crate) fn outside(plan: &Plan, deck: usize, pos: Vec2) -> Option<Hold> {
    let hold = hold(plan, deck, pos, None);
    ((pos - hold.pos).dot(hold.out) < 0.0).then_some(hold)
}

impl World {
    /// Holding on to a hull, and able to climb.
    pub fn is_climbing(&self, person: Entity) -> bool {
        self.entities.bodies.get(person).is_some_and(|body| body.climb.is_some())
    }

    /// Metres per second, along the wall or up.
    pub fn climbing_speed(&self, person: Entity) -> f32 {
        if self.hands_full(person) {
            return 0.0;
        }
        let (plan, parts) = (&self.entities.anatomies[person], &self.entities.parts[person]);
        // Arms matter most.
        let busy = self.holding_arms(person);
        let (mut all, mut left) = (0.0, 0.0);
        for (i, part) in plan.parts.iter().enumerate() {
            let weight = match part.role {
                Role::Arm => 2.0,
                Role::Leg => 1.0,
                Role::Rigid => continue,
            };
            all += weight;
            left += if parts.has(i) && !busy.contains(&i) { weight } else { 0.0 };
        }
        let limbs = WORST + (1.0 - WORST) * left / f32::max(all, 1.0);
        let braced = if self.entities.bodies[person].crouching { BRACED } else { 1.0 };
        // As fast as on ladders.
        let speed = plan.climbing.speed;
        let speed = if self.is_on_rungs(person) { speed.max(CLIMBING) } else { speed };
        speed * limbs * braced
    }

    /// Height of someone's feet, relative to what they are on.
    pub fn feet_z(&self, person: Entity) -> f32 {
        let place = self.entities.places[person];
        let floor = self.entities.structures[place.on].nav.height(place.point());
        floor + self.entities.bodies[person].height
    }

    /// Moves someone who isn't on a floor. Their height is that above the closest one.
    pub(crate) fn hover(&mut self, person: Entity, place: Place, z: f32) {
        move_to(self, person, place);
        let floor = self.entities.structures[place.on].nav.height(place.point());
        self.entities.bodies[person].height = z - floor;
    }

    /// The hull of a ship close to a point in the space of `on`, and where that is in the space of the ship.
    /// Only from outside.
    fn hull_near(&self, on: Entity, at: Vec3, reach: f32) -> Option<(Entity, Vec3)> {
        let entities = &self.entities;
        let at = entities.frames[on].to_world(at);
        let ships = (&entities.ships, &entities.frames, &entities.structures).join();
        let near = ships.filter_map(|(ship, (_, frame, structure))| {
            let local = frame.to_local(at);
            let layout = &structure.layout;
            let (rim, _) = structure.way_up(local.truncate());
            // Also from the roof.
            let above = if structure.roof.is_some() { 0.3 } else { -0.4 };
            let height = bottom(layout) - LAST_CHANCE..rim + above;
            let away = shapes::nearest(&layout.outline, local.truncate()).distance;
            // Those in a hole of the hull are just outside of its middle.
            let close = (-0.01..reach + WALL_THICKNESS * 0.5).contains(&away);
            (close && height.contains(&local.z)).then_some((away, ship, local))
        });
        near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, ship, at)| (ship, at))
    }

    /// Holds on to the hull at this place, if there is one. `at` is relative to what they are on.
    pub(crate) fn grab(&mut self, person: Entity, at: Vec3) -> bool {
        self.grab_within(person, at, REACH)
    }

    fn grab_within(&mut self, person: Entity, at: Vec3, reach: f32) -> bool {
        let Some((ship, at)) = self.hull_near(self.entities.places[person].on, at, reach) else {
            return false;
        };
        let structure = &self.entities.structures[ship];
        let deck = deck_at(&structure.layout, at.z);
        let hold = hold(structure, deck, at.truncate(), None);
        self.free_a_hand(person);
        let body = &mut self.entities.bodies[person];
        body.climb = Some(Climb { z: at.z, out: hold.out, into: None, inside: false });
        (body.tumble, body.rise, body.cycle) = (None, 0.0, None);
        self.hover(person, Place { on: ship, deck, pos: at.truncate() }, at.z);
        self.entities.bodies[person].vel = Vec2::ZERO;
        true
    }

    /// Puts away whatever keeps someone from holding on.
    pub(crate) fn free_a_hand(&mut self, person: Entity) {
        self.drop_carried(person);
        if self.hands_full(person)
            && let Some(crew) = self.entities.crews.get_mut(person)
        {
            crew.selected = HANDS;
            crew.shooting.reloading = None;
        }
    }

    /// Crouching people hold on to the hull instead of falling over the edge of a floor, and get on it
    /// when they walk against it from outside.
    pub(crate) fn grab_from_floor(
        &mut self,
        person: Entity,
        step: Vec2,
        to: Place,
        fall: Fall,
    ) -> bool {
        let body = &self.entities.bodies[person];
        if !self.in_control(person) || body.climb.is_some() {
            return false;
        }
        let from = self.entities.places[person];
        let z = self.feet_z(person);
        if self.is_at_rungs(person, step, to, fall) {
            let at = if fall == Fall::None { from } else { to };
            return self.grab_within(person, at.pos.extend(z), FAR_REACH);
        }
        if !body.crouching {
            return false;
        }
        match fall {
            Fall::Out(_) => self.grab(person, to.pos.extend(z)),
            Fall::None if to.on == from.on && step.length() > 1e-3 => {
                let ahead = step.normalize();
                let blocked = (to.pos - from.pos).dot(ahead) < step.length() * 0.3;
                let against =
                    self.hull_near(from.on, from.pos.extend(z), REACH).is_some_and(|(ship, at)| {
                        let entities = &self.entities;
                        let near = shapes::nearest(
                            &entities.structures[ship].layout.outline,
                            at.truncate(),
                        );
                        let [ours, theirs] = [from.on, ship].map(|on| entities.frames[on]);
                        let ahead = theirs.turn_to_local(ours.turn_to_world(ahead));
                        near.distance > WALL_THICKNESS * 0.5 && ahead.dot(near.normal) < -0.5
                    });
                blocked && against && self.grab(person, from.pos.extend(z))
            }
            _ => false,
        }
    }

    /// Does this step take someone to rungs on the outside of a ship: against them, over an edge beside them, or
    /// anywhere close in a jump?
    fn is_at_rungs(&self, person: Entity, step: Vec2, to: Place, fall: Fall) -> bool {
        let from = self.entities.places[person];
        let jumps = self.entities.bodies[person].in_air();
        let Some(ahead) = step.try_normalize() else { return false };
        let (at, least) = match fall {
            Fall::None if jumps => (from.pos, 0.3),
            Fall::None if (to.pos - from.pos).dot(ahead) < step.length() * 0.3 => (from.pos, 0.5),
            Fall::None => return false,
            Fall::Onto(drop) if drop < DEEP => return false,
            // Those who jump away from the ship want to get away.
            Fall::Onto(_) | Fall::Out(_) => (to.pos, if jumps { -0.3 } else { -1.1 }),
        };
        self.towards_rungs(person, at, ahead, jumps).is_some_and(|towards| towards > least)
    }

    /// How directly someone at `at` moves towards the hull, from -1 to 1, if there are rungs that they can reach.
    fn towards_rungs(&self, person: Entity, at: Vec2, ahead: Vec2, jumps: bool) -> Option<f32> {
        let on = self.entities.places[person].on;
        let z = self.feet_z(person);
        let reach = if jumps { FAR_REACH } else { REACH };
        let (ship, at) = self.hull_near(on, at.extend(z), reach)?;
        let structure = &self.entities.structures[ship];
        let beside = BESIDE_RUNGS[usize::from(jumps)];
        structure.rungs_beside(at.truncate(), at.z, beside)?;
        let out = shapes::nearest(&structure.layout.outline, at.truncate()).normal;
        let [ours, theirs] = [on, ship].map(|on| self.entities.frames[on]);
        Some(-theirs.turn_to_local(ours.turn_to_world(ahead)).dot(out))
    }

    /// Gets hold of a ladder inside that someone walks against, jumps at, or would fall down beside. Walking up to
    /// its ends works without this, as it is a floor.
    pub(crate) fn grab_ladder(
        &mut self,
        person: Entity,
        step: Vec2,
        to: Place,
        fall: Fall,
    ) -> bool {
        let (from, body) = (self.entities.places[person], &self.entities.bodies[person]);
        let Some(ahead) = step.try_normalize() else { return false };
        let layout = &self.entities.structures[from.on].layout;
        if !self.in_control(person)
            || body.climb.is_some()
            || layout.stairs_at(from.deck, from.pos).is_some()
        {
            return false;
        }
        let jumps = body.in_air();
        let falls = matches!(fall, Fall::Onto(_));
        let stuck = (to.pos - from.pos).dot(ahead) < step.length() * 0.3;
        if !jumps && !falls && !stuck {
            return false;
        }
        let z = self.feet_z(person);
        let here = |ladder: &&Stairs| {
            let Rect { min, max } = ladder.rect;
            let way = from.pos.clamp(min, max) - from.pos;
            ladder.kind == StairsKind::Ladder
                && (ladder.upper_deck == from.deck || ladder.upper_deck + 1 == from.deck)
                && way.length() < LADDER_REACH[usize::from(jumps)]
                && way.normalize_or(ahead).dot(ahead) > if jumps { 0.3 } else { 0.6 }
                && (!falls || jumps || ladder.rect.grow(0.05).contains(to.pos))
        };
        let Some(ladder) = layout.stairs.iter().find(here) else { return false };
        // At the height that they are at.
        let top = Layout::deck_z(ladder.upper_deck);
        let progress = ((top - z) / DECK_HEIGHT).clamp(LADDER_ENDS[0], LADDER_ENDS[1]);
        let length = ladder.rect.size().dot(ladder.down.abs());
        let pos = ladder.rect.center() + ladder.down * (progress - 0.5) * length;
        let deck = ladder.upper_deck + usize::from(progress > 0.5);
        let into = Place { deck, pos, ..from };
        // Not through walls.
        let chest = |pos: Vec2, z: f32| pos.extend(z + CHEST);
        let goal = chest(pos, top - progress * DECK_HEIGHT);
        let space = self.space(&self.entities.frames[from.on]);
        if !space.is_clear(chest(from.pos, z), goal, Line::Shot { past: None }) {
            return false;
        }
        let body = &mut self.entities.bodies[person];
        body.climb = Some(Climb { z, out: -ahead, into: Some(into), inside: true });
        (body.rise, body.vel) = (0.0, Vec2::ZERO);
        true
    }

    /// Would someone who falls get hold of the hull now?
    pub fn can_grab(&self, person: Entity) -> bool {
        let place = self.entities.places[person];
        self.entities.bodies[person].is_lost()
            && self.hull_near(place.on, place.pos.extend(self.feet_z(person)), REACH).is_some()
    }

    /// Would someone get out onto the hull if they crouched and went over the edge beside them?
    pub fn can_climb_out(&self, person: Entity) -> bool {
        const LOOK: f32 = 0.7;
        let from = self.entities.places[person];
        if !self.in_control(person)
            || self.is_climbing(person)
            || self.entities.bodies[person].in_air()
        {
            return false;
        }
        (0..8).any(|i| {
            let step = Vec2::from_angle(i as f32 * std::f32::consts::FRAC_PI_4) * LOOK;
            let (to, fall) = self.advance(person, step);
            matches!(fall, Fall::Out(_))
                && self.hull_near(from.on, to.pos.extend(self.feet_z(person)), REACH).is_some()
        })
    }

    /// Lets go of the hull, or is torn from it.
    pub(crate) fn fall_off(&mut self, person: Entity, push: Vec2, up: f32) {
        let since = self.tick;
        let body = &mut self.entities.bodies[person];
        body.climb = None;
        let back = push.dot(Vec2::from_angle(body.facing)) < 0.0;
        body.tumble = Some(Tumble { phase: Phase::Lost, since, back });
        (body.vel, body.rise) = (push, up);
        // They have to press it again to get hold of something.
        body.crouching = true;
    }

    /// The floor behind a hole in the hull in front of someone who climbs, or behind an open hatch.
    pub fn way_in(&self, person: Entity) -> Option<Place> {
        let climb = self.entities.bodies.get(person)?.climb.filter(|climb| climb.into.is_none())?;
        let place = self.entities.places[person];
        let structure = &self.entities.structures[place.on];
        let gates = self.gates(place.on);
        let mut decks: Vec<usize> = (0..structure.layout.decks.len()).collect();
        let away = |deck: &usize| (Layout::deck_z(*deck) - climb.z).abs();
        decks.retain(|deck| away(deck) < SILL);
        decks.sort_by(|a, b| away(a).total_cmp(&away(b)));
        let side = climb.out.perp();
        let beside = [0.0, 0.2, -0.2, 0.4, -0.4, 0.6, -0.6, 0.8, -0.8];
        let spots = decks.into_iter().flat_map(|deck| beside.map(move |off| (deck, off)));
        spots.into_iter().find_map(|(deck, off)| {
            let near = shapes::nearest(&structure.layout.outline, place.pos + side * off);
            let floor = |depth: f32, gates: &Gates| {
                let at = near.at - near.normal * depth;
                structure.nav.floor_at(at.extend(Layout::deck_z(deck)), 0.3, gates)
            };
            // Walls that are still there have no floor in them.
            floor(0.05, &gates)?;
            let inside =
                [0.7, 0.5, 0.3, 0.05].into_iter().find_map(|depth| floor(depth, &gates))?;
            Some(place.at(inside))
        })
    }

    /// Goes in through the hole in front of them.
    pub(crate) fn climb_in(&mut self, person: Entity) -> bool {
        let into = self.way_in(person);
        if let Some(climb) = self.entities.bodies[person].climb.as_mut().filter(|_| into.is_some())
        {
            climb.into = into;
        }
        into.is_some()
    }

    /// Gets someone over the edge at the top of the wall, onto the roof. Not where something on it is in the way.
    fn climb_over(&mut self, person: Entity) {
        let place = self.entities.places[person];
        let (_, up) = self.entities.structures[place.on].way_up(place.pos);
        if let (Some(point), Some(climb)) = (up, &mut self.entities.bodies[person].climb) {
            climb.into = Some(place.at(point));
        }
    }
}

/// One tick of climbing.
pub(crate) fn step(world: &mut World, person: Entity, input: &PlayerInput) {
    let Some(climb) = world.entities.bodies[person].climb else { return };
    let from = world.entities.places[person];
    let turn = Vec2::from_angle(world.entities.bodies[person].facing).angle_to(-climb.out);
    let body = &mut world.entities.bodies[person];
    body.facing += turn.clamp(-TURNING * DT, TURNING * DT);
    body.hips = body.facing;
    if let Some(to) = climb.into {
        return go_in(world, person, climb, to);
    }
    body.crouching = input.crouch;
    if input.jump {
        world.fall_off(person, climb.out * LETTING_GO, 0.0);
        return;
    }

    let speed = world.climbing_speed(person) * DT;
    let wanted = input.climb.clamp_length_max(1.0) * speed;
    let structure = &world.entities.structures[from.on];
    let layout = &structure.layout;
    // Feet stay below the edge that hands hold on to.
    let (lowest, highest) = (bottom(layout), structure.way_up(from.pos).0 - BELOW_TOP);
    // Those who got hold of it further up or down pull themselves to where they can hang.
    let mut z = climb.z + wanted.y;
    let within = z.clamp(lowest.min(climb.z), highest.max(climb.z));
    let settled = within.clamp(lowest, highest);
    z = within + (settled - within).clamp(-PULLING * DT, PULLING * DT);

    let mut to = from.pos + climb.out.perp() * wanted.x;
    if wanted.x == 0.0
        && wanted.y != 0.0
        && let Some(off) = structure.rungs_beside(from.pos, climb.z, BESIDE_RUNGS[1])
    {
        // Onto the rungs, for those who only just got hold of the hull beside them.
        to -= off.clamp_length_max(speed);
    }
    let mut deck = deck_at(layout, z);
    let mut hold = hold(structure, deck, to, Some(climb.out));
    if deck != from.deck && hold.pos.distance(to) > OVERHANG {
        // Something above or below sticks out.
        (z, deck) = (climb.z, from.deck);
        hold = self::hold(structure, deck, to, Some(climb.out));
    }
    let pos = to + (hold.pos - to).clamp_length_max(PULLING * DT);
    let at_top = wanted.y > 0.0 && z >= highest - 1e-3;

    let before = world.entities.bodies[person].height;
    world.hover(person, Place { deck, pos, ..from }, z);
    let body = &mut world.entities.bodies[person];
    body.climb = Some(Climb { z, out: hold.out, into: None, inside: false });
    if at_top {
        world.climb_over(person);
    }
    // Onto a floor below, like that of a ramp.
    if wanted.y < 0.0 {
        let now = world.entities.bodies[person].height;
        world.land(person, before.max(now), now - 0.03);
    }
}

/// How fast the worst crash throws people, in metres per second.
const WORST_THROW: f32 = 8.0;
/// For how bad a crash is, as in `Event::Impact`. Slower ones than the worst already reach `WORST_THROW`.
const THROW: f32 = 13.0;
/// What is left of that at the far end of the ship.
const FAR_THROW: f32 = 0.4;
/// Those who hold on to a wall at right angles to the one that was hit are pulled along it, which is easier to resist.
const SIDEWAYS: f32 = 0.5;
/// People are thrown off by more than this, in metres per second, and braced ones by more than that.
const GRIP: [f32; 2] = [1.5, 4.2];
/// The same for those on rungs.
const RUNG_GRIP: [f32; 2] = [4.5, 6.5];
/// How much of the push those get who hang on a rope.
const SWUNG: f32 = 0.5;
/// Seconds of being pulled that people slip down by if they manage to hold on.
const SLIP: f32 = 0.04;

impl World {
    /// Throws people off the hull of a ship that hit something at `pos`. The ship stops and they don't, so they
    /// fly towards the side that was hit. Those on the other side are only pressed against it.
    pub(crate) fn shake_off(&mut self, ship: Entity, pos: Vec2, severity: f32) {
        let layout = &self.entities.structures[ship].layout;
        let near = shapes::nearest(&layout.outline, pos);
        let (towards, size) = (near.normal, layout.hull.size().length());
        let push_at = |at: Vec2| {
            let far = (at.distance(pos) / size).min(1.0);
            (THROW * severity).min(WORST_THROW) * (1.0 - (1.0 - FAR_THROW) * far)
        };
        let holding = (&self.entities.bodies, &self.entities.places).join();
        let holding: Vec<(Entity, Climb, f32, bool, bool)> = holding
            .filter(|(_, (_, place))| place.on == ship)
            .filter_map(|(person, (body, place))| {
                let rungs = self.is_on_rungs(person);
                Some((person, body.climb?, push_at(place.pos), body.crouching, rungs))
            })
            .collect();
        // Those who hang on ropes swing.
        for (person, (body, place)) in (&mut self.entities.bodies, &self.entities.places).join() {
            let rope = self.entities.ropes.get(person);
            if place.on == ship && rope.is_some_and(|rope| rope.caught.is_some()) {
                body.vel += towards * (THROW * severity).min(WORST_THROW) * SWUNG;
            }
        }
        self.shake_roof(ship, |at| towards * push_at(at));
        for (person, climb, push, braced, rungs) in holding {
            let outwards = climb.out.dot(towards);
            let pull = push * outwards.max(SIDEWAYS * (1.0 - outwards.abs()));
            let grip = if rungs { RUNG_GRIP } else { GRIP };
            if pull > grip[usize::from(braced)] {
                // Never into the hull.
                let off = towards * push + climb.out * (0.8 - outwards * push).max(0.0);
                self.fall_off(person, off, 0.15 * push);
            } else if !braced && !rungs && climb.into.is_none() {
                let lowest = bottom(&self.entities.structures[ship].layout);
                let slipped = Climb { z: (climb.z - push * SLIP).max(lowest), ..climb };
                self.entities.bodies[person].climb = Some(slipped);
            }
        }
    }
}

/// How fast people push themselves away from the hull, in metres per second.
const LETTING_GO: f32 = 2.2;

/// Pulls someone through a hole.
fn go_in(world: &mut World, person: Entity, climb: Climb, to: Place) {
    let from = world.entities.places[person];
    if to.deck == Layout::ROOF {
        world.go_over(person, climb, to, PULLING * DT);
        return;
    }
    // It could have closed in the meantime.
    let structure = &world.entities.structures[to.on];
    let floor = structure.nav.height(to.point());
    if structure.nav.floor_at(to.pos.extend(floor), 0.1, &world.gates(to.on)).is_none() {
        let out = Climb { into: None, ..climb };
        world.entities.bodies[person].climb = (!climb.inside).then_some(out);
        return;
    }
    let way = to.pos.extend(floor) - from.pos.extend(climb.z);
    let step = way.clamp_length_max(PULLING * DT);
    if step == way {
        move_to(world, person, to);
        let body = &mut world.entities.bodies[person];
        (body.climb, body.height, body.rise, body.vel) = (None, 0.0, 0.0, Vec2::ZERO);
        return;
    }
    let z = climb.z + step.z;
    world.hover(person, Place { pos: from.pos + step.truncate(), ..from }, z);
    world.entities.bodies[person].climb = Some(Climb { z, ..climb });
}

/// Those who fall outside can still get hold of the hull, by crouching. The dead can't hold on.
pub(crate) fn last_chances(world: &mut World, person: Entity, input: &PlayerInput) {
    let body = &mut world.entities.bodies[person];
    if !body.is_lost() {
        return;
    }
    if !input.crouch {
        body.crouching = false;
    } else if !body.crouching && (!world.is_dangling(person) || world.has_recovered(person)) {
        let at = world.entities.places[person].pos.extend(world.feet_z(person));
        world.grab(person, at);
        return;
    }
    // Rungs are easy to get hold of, for those who fly towards them.
    let (at, vel) = (world.entities.places[person].pos, world.entities.bodies[person].vel);
    if world.alive(person)
        && !world.is_dangling(person)
        && let Some(ahead) = vel.try_normalize()
        && world.towards_rungs(person, at, ahead, true).is_some_and(|towards| towards > 0.2)
    {
        world.grab_within(person, at.extend(world.feet_z(person)), FAR_REACH);
    }
}

pub(crate) fn dead_let_go(world: &mut World) {
    let bodies = world.entities.bodies.iter();
    let holding: Vec<(Entity, Vec2)> =
        bodies.filter_map(|(person, body)| Some((person, body.climb?.out))).collect();
    for (person, out) in holding {
        if !world.alive(person) {
            world.fall_off(person, out, 0.0);
        }
    }
}
