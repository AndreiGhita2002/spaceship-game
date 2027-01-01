//! Safety gear: a rope, with hooks that climbers leave behind on the hull. Nobody has to think about it once
//! they are tied in: hooks are placed and collected by themselves.

use engine::Entity;
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::{
    DECK_HEIGHT, DT, HANGING, Layout, Place, PlayerInput, Role, WALL_THICKNESS, World,
    climb::{self, deck_at},
};

/// Of the whole rope, in metres.
const LENGTH: f32 = 30.0;
/// Between hooks, in metres. Climbers fall about twice as far as they are away from the last one.
const SPACING: f32 = 2.5;
/// How much closer to the hook before people have to be to collect the last one, in metres.
const COLLECTING: f32 = 0.3;
/// Where walls turn more than this, there is another hook, so that the rope doesn't go through the ship. The cosine
/// of the angle.
const CORNER: f32 = 0.7;
/// Where the rope is tied to people, above their feet, in metres.
const HARNESS: f32 = 1.0;
/// Nobody hangs closer to a hook than this, in metres.
const SHORTEST: f32 = 0.6;
/// How far down people can let themselves go, in metres.
const LOWEST: f32 = 12.0;
/// Even if hooks came out, in metres. Before anyone gets lost in the abyss.
const LONGEST: f32 = 24.0;
/// Metres per second, with all arms and without any.
const WINCHING: [f32; 2] = [1.0, 0.4];
/// How fast people let themselves down, in metres per second.
const LOWERING: f32 = 1.5;
/// How hard people can swing along the wall, in metres per second squared.
const SWINGING: f32 = 2.5;
/// How much of their speed those on a taut rope lose, per second.
const CALMING: f32 = 0.8;
/// What is left of the speed after hitting the hull.
const BOUNCE: f32 = 0.25;
/// Seconds until people can hold on again after the rope caught them.
const STARTLED: f32 = 0.6;
/// How fast those who fell out of a hole are pushed clear of the hull, in metres per second.
const CLEARING: f32 = 6.0;

/// Someone who has this is tied in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rope {
    /// What the hooks are on.
    pub on: Entity,
    /// From the first to the last. There are none while someone stands on a floor.
    pub hooks: Vec<Hook>,
    /// When it catches someone.
    pub caught: Option<Caught>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hook {
    /// In the frame of `Rope::on`.
    pub at: Vec3,
    /// Away from the wall. Zero for those on a roof.
    pub out: Vec2,
    /// Which segment of wall it is in, as in `Target::Segment`. It comes out when that is destroyed.
    pub segment: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Caught {
    /// Of the rope below the last hook, in metres.
    pub length: f32,
    /// The tick when it happened.
    pub since: u64,
}

impl Rope {
    /// Metres that are left for someone tied in at `at`.
    fn left(&self, at: Vec3) -> f32 {
        let between = self.hooks.windows(2).map(|pair| pair[0].at.distance(pair[1].at));
        let last = self.hooks.last().map_or(0.0, |hook| hook.at.distance(at));
        LENGTH - between.sum::<f32>() - last
    }
}

impl World {
    /// Does someone have safety gear? TODO: everyone in the crew does, until it is an item.
    pub fn has_gear(&self, person: Entity) -> bool {
        self.entities.crews.get(person).is_some_and(|crew| crew.player.is_some())
    }

    /// Where the rope is tied to someone, in the space of what they are on.
    pub fn harness(&self, person: Entity) -> Vec3 {
        self.entities.places[person].pos.extend(self.feet_z(person) + HARNESS)
    }

    /// How much rope someone has left, in metres, if they are tied in.
    pub fn rope_left(&self, person: Entity) -> Option<f32> {
        let rope = self.entities.ropes.get(person)?;
        Some(rope.left(self.harness(person)).max(0.0))
    }

    /// Hanging on the rope, without holding on to anything.
    pub fn is_dangling(&self, person: Entity) -> bool {
        self.entities.ropes.get(person).is_some_and(|rope| rope.caught.is_some())
    }

    /// Away from the hull that someone climbs on, or hangs beside.
    pub fn wall_beside(&self, person: Entity) -> Option<Vec2> {
        let body = self.entities.bodies.get(person)?;
        // Not those who only climb over something on the roof.
        let climb = body.climb.filter(|climb| !climb.inside && !self.is_on_roof(person));
        let climb = climb.map(|climb| climb.out);
        let rope = self.entities.ropes.get(person).filter(|rope| rope.caught.is_some());
        climb.or_else(|| Some(rope?.hooks.last()?.out))
    }

    /// Puts the gear on, or takes it off again. Not while it is all that keeps them from falling.
    pub(crate) fn tie(&mut self, person: Entity) {
        if self.entities.ropes.get(person).is_some() {
            if self.entities.bodies[person].is_lost() {
                return;
            }
            self.entities.ropes.remove(person);
        } else if self.has_gear(person) {
            let on = self.entities.places[person].on;
            self.entities.insert(person, Rope { on, hooks: Vec::new(), caught: None });
        }
    }

    /// Can someone hold on again, who hangs on their rope?
    pub(crate) fn has_recovered(&self, person: Entity) -> bool {
        let caught = self.entities.ropes.get(person).and_then(|rope| rope.caught);
        caught.is_some_and(|caught| self.tick.saturating_sub(caught.since) as f32 * DT > STARTLED)
    }

    /// A hook beside a point, in the closest wall that still stands.
    fn hook(&self, on: Entity, at: Vec3) -> Hook {
        let structure = &self.entities.structures[on];
        let layout = &structure.layout;
        let deck = deck_at(layout, at.z);
        let hold = climb::hang(structure, deck, at.truncate(), None);
        let pos = hold.pos - hold.out * HANGING;
        let walls = layout.segments().zip(&self.entities.walls[on].0).enumerate();
        let segment = walls
            .filter(|(_, ((level, segment), health))| {
                *level == deck && segment.hull && **health > 0
            })
            .map(|(number, ((_, segment), _))| {
                let [a, b] = segment.ends;
                let along = (pos - a).dot(b - a) / a.distance_squared(b).max(1e-6);
                let near = a.lerp(b, along.clamp(0.08, 0.92));
                (number, pos.distance(near), near)
            })
            // Machines that stick out hold hooks as well.
            .filter(|(_, distance, _)| *distance < 1.0)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        // Not in the middle of a hole.
        let beside = segment.filter(|(_, distance, _)| *distance > WALL_THICKNESS);
        let pos = beside.map_or(pos, |(_, _, near)| near + hold.out * WALL_THICKNESS * 0.5);
        Hook { at: pos.extend(at.z), out: hold.out, segment: segment.map(|(number, ..)| number) }
    }
}

/// Places and collects hooks, and catches those who fall.
pub(crate) fn run(world: &mut World) {
    let all: Vec<Entity> = world.entities.ropes.entities().collect();
    for person in all {
        let (Some(place), Some(body)) = (
            world.entities.places.get(person).copied(),
            world.entities.bodies.get(person).cloned(),
        ) else {
            continue;
        };
        let mut rope = world.entities.ropes[person].clone();
        // Others keep their hooks when they land somewhere else.
        if rope.on != place.on {
            rope = Rope { on: place.on, hooks: Vec::new(), caught: None };
        }
        lose_hooks(world, &mut rope);
        if body.climb.is_some() || place.deck == Layout::ROOF && !body.is_lost() {
            rope.caught = None;
            follow(world, person, &mut rope);
        } else if body.is_lost() {
            let falling = body.tumble.map_or(0, |tumble| world.tick.saturating_sub(tumble.since));
            // From the roof, the rope goes over its rim.
            let from_roof = rope.hooks.last().is_none_or(|last| last.out == Vec2::ZERO);
            if from_roof && falling <= 1 {
                // The one at the edge that they fell from.
                let feet = world.harness(person).z - HARNESS * 0.9;
                let at = world.harness(person).with_z(feet.min(DECK_HEIGHT));
                let hook = world.hook(rope.on, at);
                rope.hooks.push(hook);
            }
            catch(world, person, &mut rope);
        } else {
            rope.hooks.clear();
            rope.caught = None;
        }
        if world.entities.ropes[person] != rope {
            world.entities.ropes[person] = rope;
        }
    }
}

/// Hooks come out of walls that are destroyed. Then the one before has to do.
fn lose_hooks(world: &World, rope: &mut Rope) {
    let Some(walls) = world.entities.walls.get(rope.on) else { return };
    let before = rope.hooks.last().copied();
    rope.hooks.retain(|hook| hook.segment.is_none_or(|number| walls.0[number] > 0));
    let last = rope.hooks.last().copied();
    if let (Some(before), Some(caught)) = (before, &mut rope.caught)
        && before != last.unwrap_or(before)
    {
        // The rope in between is loose now.
        let more = before.at.distance(last.map_or(before.at, |last| last.at));
        caught.length = (caught.length + more).min(LONGEST);
    }
}

/// Leaves hooks behind while someone climbs, and collects them on the way back.
fn follow(world: &World, person: Entity, rope: &mut Rope) {
    let at = world.harness(person);
    let on_roof = world.is_on_roof(person);
    let here = || match on_roof {
        true => Hook { at: at - Vec3::Z * HARNESS, out: Vec2::ZERO, segment: None },
        false => world.hook(rope.on, at + Vec3::Z * 0.3),
    };
    let out = world.wall_beside(person).unwrap_or(Vec2::ZERO);
    // Between the wall and the roof there is a corner, too.
    let same_side = |other: Vec2| match on_roof {
        true => other == Vec2::ZERO,
        false => out.dot(other) >= CORNER,
    };
    if let [.., before, last] = rope.hooks[..]
        && at.distance(before.at) < at.distance(last.at) - COLLECTING
        && same_side(before.out)
    {
        rope.hooks.pop();
        return;
    }
    let far =
        rope.hooks.last().is_none_or(|last| at.distance(last.at) > SPACING || !same_side(last.out));
    if far {
        let hook = here();
        // Corners that are round need no more than one.
        if rope.hooks.last().is_none_or(|last| last.at.distance(hook.at) > 0.3) {
            rope.hooks.push(hook);
        }
    }
    // At the end of the rope it moves along, by pulling out the oldest ones.
    while rope.hooks.len() > 1 && rope.left(at) < 0.0 {
        rope.hooks.remove(0);
    }
}

/// Keeps someone who falls within the length of the rope, and out of the hull.
fn catch(world: &mut World, person: Entity, rope: &mut Rope) {
    let Some(hook) = rope.hooks.last().copied() else {
        rope.caught = None;
        return;
    };
    let mut at = world.harness(person);
    let caught = rope
        .caught
        .get_or_insert(Caught { length: at.distance(hook.at).max(SHORTEST), since: world.tick });
    let body = &world.entities.bodies[person];
    let mut vel = body.vel.extend(body.rise);

    let off = at - hook.at;
    if off.length() > caught.length {
        let out = off.normalize();
        at = hook.at + out * caught.length;
        vel -= out * vel.dot(out).max(0.0);
        vel *= 1.0 - CALMING * DT;
    }

    let feet = at.z - HARNESS;
    let place = world.entities.places[person];
    let structure = &world.entities.structures[place.on];
    let layout = &structure.layout;
    let deck = deck_at(layout, feet);
    let beside = feet < structure.way_up(at.truncate()).0 && at.z + 0.5 > climb::bottom(layout);
    if let Some(hold) = climb::outside(structure, deck, at.truncate()).filter(|_| beside) {
        let push = (hold.pos - at.truncate()).clamp_length_max(CLEARING * DT);
        at += push.extend(0.0);
        let into = vel.truncate().dot(hold.out).min(0.0);
        vel -= (hold.out * into * (1.0 + BOUNCE)).extend(0.0);
    }
    world.hover(person, Place { deck, pos: at.truncate(), ..place }, feet);
    let body = &mut world.entities.bodies[person];
    (body.vel, body.rise) = (vel.truncate(), vel.z);
}

/// What someone who hangs on their rope does: swing, go up and down, and hold on again.
pub(crate) fn dangle(world: &mut World, person: Entity, input: &PlayerInput) {
    if !world.is_dangling(person) || !world.entities.bodies[person].is_lost() {
        return;
    }
    let keys = input.climb.clamp_length_max(1.0);
    let at = world.harness(person);
    if keys.y > 0.0 && world.has_recovered(person) && world.grab(person, at - Vec3::Z * HARNESS) {
        return;
    }
    let (plan, parts) = (&world.entities.anatomies[person], &world.entities.parts[person]);
    let arms = || plan.parts.iter().enumerate().filter(|(_, part)| part.role == Role::Arm);
    let whole = arms().filter(|(i, _)| parts.has(*i)).count();
    let strength = whole as f32 / arms().count().max(1) as f32;
    let left = world.rope_left(person).unwrap_or(0.0);
    let rope = &mut world.entities.ropes[person];
    let (Some(hook), Some(caught)) = (rope.hooks.last().copied(), rope.caught.as_mut()) else {
        return;
    };
    let [strong, weak] = WINCHING;
    if keys.y > 0.0 {
        let winched = keys.y * (weak + (strong - weak) * strength) * DT;
        // Slack goes first.
        caught.length = caught.length.min(at.distance(hook.at) + 0.05);
        caught.length = (caught.length - winched).max(SHORTEST.min(caught.length));
    } else if keys.y < 0.0 && caught.length < LOWEST {
        caught.length += (-keys.y * LOWERING * DT).min(left);
    }
    let side = hook.out.perp();
    let body = &mut world.entities.bodies[person];
    body.vel += side * keys.x * SWINGING * DT;
    // They look at the wall.
    let turn = Vec2::from_angle(body.facing).angle_to(-hook.out);
    body.facing += turn.clamp(-3.0 * DT, 3.0 * DT);
    body.hips = body.facing;
}
