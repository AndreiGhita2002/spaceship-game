//! Personal weapons: how steady someone aims, where that makes shots go, and bullets flying there.

use std::f32::consts::TAU;

use engine::Entity;
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::{
    Cover, DECK_HEIGHT, DT, INVENTORY_SLOTS, Item, Line, PlayerInput, Rng, Role, Space, TICK_RATE,
    Thing, World,
    input::{Event, GunNoise},
};

/// How far bullets fly, in metres.
const RANGE: f32 = 150.0;
/// How quickly aim gets worse up to what walking allows, per second. See `Shooting::unsteady`.
const SHAKING: f32 = 5.0;
/// How much faster aim recovers for those who crouch and stand still.
const CROUCHED_RECOVERY: f32 = 2.2;
/// Slower than this is standing still, in metres per second.
const STANDING: f32 = 0.2;
/// For each missing hand: how much wider shots go at least, how far the gun wobbles around where they
/// aim, both in radians, and how much longer everything takes.
const CLUMSY_SPREAD: f32 = 0.08;
const WOBBLE: f32 = 0.07;
/// How fast it wobbles, in radians per second.
const WOBBLING: f32 = 1.1;
const CLUMSY_TIME: f32 = 0.8;
/// Seconds between hits with a wrench, and how much health each gives back.
const SWING: f32 = 0.4;
const REPAIR: f32 = 12.0;
/// Floors this far below someone's feet are other floors, in metres.
const DOWNSTAIRS: f32 = 0.8;
/// The cursor doesn't aim at anything that is more floors than this above or below someone's feet. Then they aim level.
const FAR_FLOORS: f32 = 3.0;
/// Aiming at something closer than this shoots straight ahead instead, in metres.
const TOO_CLOSE: f32 = 0.5;

/// What makes one gun different from another. Angles are in radians and times in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gun {
    /// For each bullet, before armour. The pistol is weaker than the armour of anything on ships, so
    /// that it is safe to use there.
    pub damage: f32,
    /// How many leave at once.
    pub bullets: u32,
    /// Metres per second.
    pub speed: f32,
    /// Keeps shooting while the trigger is held.
    pub automatic: bool,
    /// Between shots.
    pub pause: f32,
    /// How many shots fit.
    pub magazine: u8,
    pub reload: f32,
    /// Loads one shot at a time, and each takes `reload`.
    pub shells: bool,
    /// How far shots can be off at best and at worst, to any side.
    pub spread: [f32; 2],
    /// How unsteady walking at full speed makes someone. 0 is steady and 1 is the worst.
    pub walking: f32,
    /// How much each shot adds to that.
    pub kick: f32,
    /// How much of that goes away each second.
    pub recovery: f32,
    /// How fast parts fly off when shot, in metres per second.
    pub push: f32,
    /// How far away others hear it, in metres.
    pub heard: f32,
    /// How far away from their target those want to be who aren't players, in metres.
    pub comfort: [f32; 2],
}

const PISTOL: Gun = Gun {
    damage: 14.0,
    bullets: 1,
    speed: 110.0,
    automatic: false,
    pause: 0.16,
    magazine: 12,
    reload: 1.3,
    shells: false,
    spread: [0.013, 0.13],
    // Accurate on the move, which is what it has over the other guns.
    walking: 0.04,
    kick: 0.2,
    recovery: 0.8,
    push: 3.0,
    heard: 24.0,
    comfort: [4.0, 9.0],
};

const RIFLE: Gun = Gun {
    damage: 20.0,
    bullets: 1,
    speed: 190.0,
    automatic: true,
    pause: 0.1,
    magazine: 30,
    reload: 2.1,
    shells: false,
    spread: [0.008, 0.16],
    walking: 0.65,
    kick: 0.14,
    recovery: 0.6,
    push: 4.0,
    heard: 34.0,
    comfort: [5.0, 12.0],
};

const SHOTGUN: Gun = Gun {
    damage: 24.0,
    bullets: 5,
    speed: 90.0,
    automatic: false,
    pause: 0.75,
    magazine: 6,
    reload: 0.55,
    shells: true,
    spread: [0.06, 0.17],
    walking: 0.5,
    kick: 0.55,
    recovery: 0.7,
    push: 5.0,
    heard: 38.0,
    comfort: [2.0, 5.0],
};

/// The turrets on the hull. What it takes to aim them is in `stations.rs`, so only some of this
/// matters. It is loaded by itself.
const TURRET: Gun = Gun {
    damage: 90.0,
    bullets: 1,
    speed: 120.0,
    automatic: true,
    pause: 0.8,
    magazine: 1,
    reload: 0.0,
    shells: false,
    spread: [0.0, 0.0],
    walking: 0.0,
    kick: 0.6,
    recovery: 1.0,
    push: 9.0,
    heard: 50.0,
    comfort: [0.0, 0.0],
};

impl Item {
    pub fn gun(self) -> Option<&'static Gun> {
        match self {
            Self::Pistol => Some(&PISTOL),
            Self::Rifle => Some(&RIFLE),
            Self::Shotgun => Some(&SHOTGUN),
            Self::Turret => Some(&TURRET),
            Self::Wrench => None,
        }
    }
}

/// Someone's guns, and how well they can aim right now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shooting {
    /// Shots left in what is in each slot.
    pub loaded: [u8; INVENTORY_SLOTS],
    /// 0 is as steady as possible and 1 is the worst. Walking, jumping and shooting increase it, and
    /// it goes away gradually.
    pub unsteady: f32,
    /// First tick at which they can shoot again.
    pub ready_at: u64,
    /// Where a gun is in its wobbling, 0..TAU. Not from the tick, so that clients predict it.
    pub wobble: f32,
    /// When they started reloading, and when they will be done.
    pub reloading: Option<(u64, u64)>,
    /// The trigger did its job and has to be let go first.
    pub(crate) pulled: bool,
    /// How many times they shot. Makes every shot different, but the same on all machines.
    pub(crate) shots: u32,
}

impl Shooting {
    pub fn full(inventory: &[Option<Item>; INVENTORY_SLOTS]) -> Self {
        let loaded = inventory.map(|item| item.and_then(Item::gun).map_or(0, |gun| gun.magazine));
        Self { loaded, ..Default::default() }
    }
}

/// How a player looks at the world: the line that the cursor covers. It is relative to the frame
/// they are on.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sight {
    pub from: Vec3,
    pub dir: Vec3,
}

impl Sight {
    /// It may come from another machine.
    pub(crate) fn sanitised(self) -> Option<Self> {
        let dir = self.dir.try_normalize()?;
        (self.from.is_finite() && self.from.length() < 5000.0).then_some(Self { dir, ..self })
    }
}

/// Where someone aims. Shots go to a random place in this circle, which faces whoever looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aim {
    /// Relative to the frame they are on, like everything here.
    pub center: Vec3,
    /// In metres. 0 without a gun.
    pub radius: f32,
    /// The part in the middle of the circle.
    pub target: Option<(Entity, usize)>,
    /// Where bullets start.
    pub from: Vec3,
    pub sight: Sight,
}

/// It flies straight, so where it is follows from this, and nothing has to be sent on the way.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bullet {
    pub shooter: Entity,
    pub gun: Item,
    /// It is relative to the frame of this, on this deck.
    pub on: Entity,
    pub deck: usize,
    pub from: Vec3,
    pub vel: Vec3,
    /// The tick in which it was shot.
    pub since: u64,
}

impl Bullet {
    /// `now` is how many ticks after the last one, and may be negative.
    pub fn at(&self, tick: u64, now: f32) -> Vec3 {
        let ticks = tick.saturating_sub(self.since) as f32 + now;
        self.from + self.vel * ticks.max(0.0) * DT
    }
}

fn ticks(seconds: f32) -> u64 {
    (seconds * TICK_RATE as f32).round() as u64
}

impl World {
    /// The gun someone holds, and in which slot it is.
    pub fn held_gun(&self, person: Entity) -> Option<(&'static Gun, usize)> {
        let crew = self.entities.crews.get(person)?;
        Some((crew.held()?.gun()?, crew.selected))
    }

    fn clumsiness(&self, person: Entity) -> usize {
        let needed = self.entities.crews.get(person).map_or(0, |crew| crew.hands_needed());
        let arms = self.entities.parts[person].count(&self.entities.anatomies[person], Role::Arm);
        needed.saturating_sub(arms)
    }

    /// How far off shots can go right now, in radians.
    pub fn spread(&self, person: Entity) -> f32 {
        let Some((gun, _)) = self.held_gun(person) else { return 0.0 };
        let [best, worst] = gun.spread;
        let unsteady = self.entities.crews[person].shooting.unsteady;
        best + (worst - best) * unsteady + CLUMSY_SPREAD * self.clumsiness(person) as f32
    }

    /// What someone aims at. Without a `sight` that is straight ahead: along `facing`, with a slope.
    /// `now` is as in `pose`.
    pub fn aim(&self, person: Entity, sight: Option<Sight>, slope: f32, now: f32) -> Aim {
        let place = self.entities.places[person];
        let from = place.pos.extend(self.pose(person, now).hold.z);
        let ahead = Vec2::from_angle(self.entities.bodies[person].facing);
        let straight = |slope: f32| Sight { from, dir: ahead.extend(slope).normalize() };
        let space = self.space(&self.entities.frames[place.on]);
        let sight = sight.and_then(Sight::sanitised).unwrap_or_else(|| straight(slope));
        let (mut center, mut target) = self.look_along(&space, person, sight, from, now);
        let mut sight = sight;
        let wobble = self.wobble(person);
        if wobble != Vec2::ZERO {
            let (side, up) = sight.dir.any_orthonormal_pair();
            let point = center + (side * wobble.x + up * wobble.y) * center.distance(from);
            sight.dir = (point - sight.from).normalize_or(sight.dir);
            (center, target) = self.look_along(&space, person, sight, from, now);
        }
        if center.distance(from) < TOO_CLOSE {
            sight = straight(0.0);
            center = from + sight.dir * TOO_CLOSE;
        }
        let radius = self.spread(person).tan() * center.distance(from);
        Aim { center, radius, target, from, sight }
    }

    /// How far a gun is from where they aim, in radians, sideways and up, because it needs more hands.
    pub fn wobble(&self, person: Entity) -> Vec2 {
        let missing = self.clumsiness(person) as f32;
        let phase = self.entities.crews.get(person).map_or(0.0, |crew| crew.shooting.wobble);
        // Whole numbers, so that it starts over without a jump.
        let side = (phase * 2.0).sin() * 0.65 + (phase * 5.0).sin() * 0.35;
        let up = (phase * 3.0).cos() * 0.65 + (phase * 7.0).sin() * 0.35;
        Vec2::new(side, up) * WOBBLE * missing
    }

    /// What is under the cursor: a body that they can see, something solid, or else as high above the floor there as
    /// they hold their gun above their own. So on the same floor they shoot level, and from a roof down at
    /// people, not at their feet. Where there is no floor, that is the height of their gun.
    /// What is more than `FAR_FLOORS` up or down doesn't count either, unless it is a body.
    /// Inside, floors further down that their gun can't reach don't count, so that pointing past a wall isn't pointing down.
    fn look_along(
        &self,
        space: &Space,
        person: Entity,
        sight: Sight,
        gun: Vec3,
        now: f32,
    ) -> (Vec3, Option<(Entity, usize)>) {
        let Sight { from, dir } = sight;
        let line = Line::Point { open: self.open_deck(person) };
        let solid = space.cast(from, dir, f32::MAX, line);
        // From above, nothing is further than the floor, and without one this is it.
        let level = (from.z > gun.z && dir.z < 0.0).then(|| (gun.z - from.z) / dir.z);
        let mut reach = solid.map(|met| met.distance).or(level).unwrap_or(RANGE);

        let on = self.entities.places[person].on;
        let mut around = None;
        let hit = self.raycast_bodies(on, from, dir, reach, now, |other| {
            other != person
                && self.alive(other)
                && self.has_in_sight(person, other, Cover::Low, &mut around)
        });
        if let Some((distance, who, part)) = hit {
            // Just below the skin.
            return (from + dir * (distance + 0.05), Some((who, part)));
        }
        // Too far up or down to mean it, or a mistake in what is there.
        let up = from.z + dir.z * reach - self.feet_z(person);
        if let Some(level) = level.filter(|_| up.abs() > FAR_FLOORS * DECK_HEIGHT + 0.1) {
            return (from + dir * level, None);
        }
        if let Some(level) = level
            && solid.is_some_and(|met| matches!(met.what, Thing::Floor | Thing::Roof))
        {
            let feet = self.feet_z(person);
            let down = feet - (from.z + dir.z * reach);
            reach = (reach + (gun.z - feet) / dir.z).max(0.0);
            let inside = self.open_deck(person).is_some();
            let blocked = || !space.is_clear(gun, from + dir * reach, Line::Shot { past: None });
            if inside && down > DOWNSTAIRS && blocked() {
                reach = level;
            }
        }
        (from + dir * reach, None)
    }
}

/// How steady everyone aims, and reloading.
pub(crate) fn steady(world: &mut World) -> Vec<Event> {
    let mut events = Vec::new();
    let all: Vec<Entity> = world.entities.crews.entities().collect();
    for person in all {
        let mut shooting = world.entities.crews[person].shooting;
        let held = world.held_gun(person);
        let clumsy = world.clumsiness(person);
        let body = &world.entities.bodies[person];
        let speed = body.vel.length();
        let in_control = world.in_control(person);
        if !in_control || body.in_air() {
            shooting.unsteady = 1.0;
        } else {
            let (walking, recovery) =
                held.map_or((0.5, 0.7), |(gun, _)| (gun.walking, gun.recovery));
            let still = speed < STANDING;
            let top = world.entities.anatomies[person].speed;
            let goal = if still { 0.0 } else { walking * (speed / top).min(1.0) };
            let faster = if still && body.crouching { CROUCHED_RECOVERY } else { 1.0 };
            shooting.unsteady = if shooting.unsteady < goal {
                (shooting.unsteady + SHAKING * DT).min(goal)
            } else {
                (shooting.unsteady - recovery * faster * DT).max(goal)
            };
        }

        if clumsy > 0 {
            shooting.wobble = (shooting.wobble + WOBBLING * DT).rem_euclid(TAU);
        }

        if let Some((_, done)) = shooting.reloading {
            match held {
                Some((gun, slot)) if in_control => {
                    if world.tick >= done {
                        let left = &mut shooting.loaded[slot];
                        *left = if gun.shells { *left + 1 } else { gun.magazine };
                        let more = *left < gun.magazine;
                        shooting.reloading = more.then(|| reload(world.tick, gun, clumsy));
                        let noise = if more { GunNoise::Shell } else { GunNoise::Loaded };
                        events.push(Event::Gun { person, noise });
                    }
                }
                _ => shooting.reloading = None,
            }
        }
        if world.entities.crews[person].shooting != shooting {
            world.entities.crews[person].shooting = shooting;
        }
    }
    events
}

/// From when to when.
fn reload(tick: u64, gun: &Gun, clumsy: usize) -> (u64, u64) {
    (tick, tick + ticks(gun.reload * (1.0 + CLUMSY_TIME * clumsy as f32)))
}

/// Trigger and reloading of someone who is free to do so.
pub(crate) fn handle(world: &mut World, person: Entity, input: &PlayerInput) -> Vec<Event> {
    if world.entities.crews.get(person).and_then(|crew| crew.held()) == Some(Item::Wrench) {
        return Vec::from_iter(repair(world, person, input));
    }
    let held = world.held_gun(person);
    let clumsy = world.clumsiness(person);
    let tick = world.tick;
    let Some(crew) = world.entities.crews.get_mut(person) else { return Vec::new() };
    let shooting = &mut crew.shooting;
    if !input.fire {
        shooting.pulled = false;
    }
    let (Some((gun, slot)), Some(item)) = (held, crew.inventory[crew.selected]) else {
        return Vec::new();
    };
    let loaded = shooting.loaded[slot];
    if input.reload && loaded < gun.magazine && shooting.reloading.is_none() {
        shooting.reloading = Some(reload(tick, gun, clumsy));
        return vec![Event::Gun { person, noise: GunNoise::Reload }];
    }
    // Shells can be interrupted.
    let busy = shooting.reloading.is_some() && !(gun.shells && loaded > 0);
    if !input.fire || busy || tick < shooting.ready_at || (shooting.pulled && !gun.automatic) {
        return Vec::new();
    }
    if loaded == 0 {
        let first = !std::mem::replace(&mut shooting.pulled, true);
        return Vec::from_iter(first.then_some(Event::Gun { person, noise: GunNoise::Empty }));
    }
    shooting.pulled = true;
    shooting.reloading = None;
    shooting.loaded[slot] -= 1;
    shooting.ready_at = tick + ticks(gun.pause * (1.0 + CLUMSY_TIME * clumsy as f32));
    shooting.shots = shooting.shots.wrapping_add(1);
    let shots = shooting.shots;

    let aim = world.aim(person, input.sight, input.slope, 0.0);
    let place = world.entities.places[person];
    // Not the tick: that can be another one on the server.
    let mut rng = Rng(world.seed ^ (u64::from(shots) << 32) ^ u64::from(person.0));
    let space = world.space(&world.entities.frames[place.on]);
    let (side, up) = aim.sight.dir.any_orthonormal_pair();
    let shot = |_| {
        // Anywhere in the circle is as likely.
        let (angle, out) = (rng.range(0.0, TAU), rng.unit().sqrt() * aim.radius);
        let point = aim.center + side * (angle.cos() * out) + up * (angle.sin() * out);
        let sight = Sight { dir: (point - aim.sight.from).normalize(), ..aim.sight };
        let (goal, _) = world.look_along(&space, person, sight, aim.from, 0.0);
        let mut dir = (goal - aim.from).normalize_or(aim.sight.dir);
        if goal.distance(aim.from) < TOO_CLOSE {
            dir = (point - aim.from).normalize_or(aim.sight.dir);
        }
        dir
    };
    let dirs: Vec<Vec3> = (0..gun.bullets).map(shot).collect();
    let (on, deck, from) = (place.on, place.deck, aim.from);
    for dir in &dirs {
        let bullet = world.entities.spawn();
        world.entities.insert(
            bullet,
            Bullet {
                shooter: person,
                gun: item,
                on,
                deck,
                from,
                vel: *dir * gun.speed,
                since: tick,
            },
        );
    }
    let shooting = &mut world.entities.crews[person].shooting;
    shooting.unsteady = (shooting.unsteady + gun.kick).min(1.0);
    let first = dirs.first().map(|dir| Event::Shot {
        shooter: person,
        gun: item,
        on,
        deck,
        from,
        dir: *dir,
    });
    Vec::from_iter(first)
}

/// Hits what is broken with a wrench, as long as the trigger is held.
fn repair(world: &mut World, person: Entity, input: &PlayerInput) -> Option<Event> {
    if !input.fire || world.tick < world.entities.crews[person].shooting.ready_at {
        return None;
    }
    let goal = world.aim(person, input.sight, input.slope, 0.0).center.truncate();
    mend(world, person, goal).ok().flatten()
}

/// There is nothing to repair in reach.
pub(crate) struct OutOfReach;

/// Hits what is broken and closest to `goal`, which is relative to what they are on. Does nothing while the wrench is
/// still swinging.
pub(crate) fn mend(
    world: &mut World,
    person: Entity,
    goal: Vec2,
) -> Result<Option<Event>, OutOfReach> {
    let (tick, clumsy) = (world.tick, world.clumsiness(person));
    if tick < world.entities.crews[person].shooting.ready_at {
        return Ok(None);
    }
    let target = world.repairable(person, goal).ok_or(OutOfReach)?;
    let pause = ticks(SWING * (1.0 + CLUMSY_TIME * clumsy as f32));
    world.entities.crews[person].shooting.ready_at = tick + pause;
    let done = world.repair(target, REPAIR);
    let (on, deck, middle) = world.whereabouts(target);
    // Where it is closest to them.
    let place = world.entities.places[person];
    let frames = &world.entities.frames;
    let body = frames[on].to_local(frames[place.on].to_world(place.pos.extend(0.0))).truncate();
    let at = world.shape(target).closest(body).extend(middle.z);
    Ok(Some(Event::Repair { person, on, deck, at, done }))
}

/// Bullets fly on, and hit what is in the way by then.
pub(crate) fn bullets(world: &mut World) -> Vec<Event> {
    let mut events = Vec::new();
    let all: Vec<(Entity, Bullet)> = world.entities.bullets.iter().map(|(e, b)| (e, *b)).collect();
    if all.is_empty() {
        return events;
    }
    for (entity, bullet) in all {
        let Some(gun) = bullet.gun.gun().filter(|_| world.entities.structures.has(bullet.on))
        else {
            world.entities.despawn(entity);
            continue;
        };
        let base = world.entities.frames[bullet.on];
        let (start, end) = (bullet.at(world.tick, 0.0), bullet.at(world.tick, 1.0));
        let (dir, length) = (end - start).normalize_and_length();
        // Turrets shoot over everything on their own ship.
        let past = (bullet.gun == Item::Turret).then_some(bullet.on);
        let solid = world.space(&base).cast(start, dir, length, Line::Shot { past });
        let reach = solid.map_or(length, |met| met.distance);
        let body = world.raycast_bodies(bullet.on, start, dir, reach, 0.0, |target| {
            target != bullet.shooter && world.alive(target)
        });
        let far = body.map_or(reach, |(distance, ..)| distance);
        // What it hit, and the deck there.
        let (on, deck) = match (body, solid) {
            (Some((_, who, _)), _) => {
                let place = world.entities.places[who];
                (place.on, place.deck)
            }
            (None, Some(met)) => met.on.map_or((bullet.on, bullet.deck), |on| (on, met.deck)),
            (None, None) => {
                if end.distance(bullet.from) > RANGE {
                    world.entities.despawn(entity);
                }
                continue;
            }
        };
        let frame = world.entities.frames[on];
        let [from, to] =
            [bullet.from, start + dir * far].map(|at| frame.to_local(base.to_world(at)));
        let mut broke = None;
        if let Some((_, who, part)) = body {
            let across = dir.truncate().normalize_or_zero();
            let push = frame.turn_to_local(base.turn_to_world(across));
            world.hurt(who, part, gun.damage, push * gun.push);
        } else if let Some(target) = world.struck(on, deck, solid.map(|met| met.what)) {
            broke = world.damage(target, gun.damage, Some(bullet.shooter));
        }
        events.push(Event::Hit {
            shooter: bullet.shooter,
            gun: bullet.gun,
            on,
            deck,
            from,
            to,
            hit: body.map(|(_, who, part)| (who, part)),
        });
        events.extend(broke);
        world.entities.despawn(entity);
    }
    events
}
