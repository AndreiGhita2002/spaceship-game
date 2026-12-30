//! Personal weapons: how steady someone aims, where that makes shots go, and bullets flying there.

use std::{collections::BTreeMap, f32::consts::TAU};

use engine::{Entity, Join};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::{
    DT, Frame, INVENTORY_SLOTS, Item, Layout, Level, NavPoint, Place, PlayerInput, Rng, Role,
    TICK_RATE, World,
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
    walking: 0.5,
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

/// What a line hits first.
enum Struck {
    Body(Entity, usize),
    Solid(Vec3),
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
        let level = self.level(place, &self.entities.frames[place.on]);
        let sight = sight.and_then(Sight::sanitised).unwrap_or_else(|| straight(slope));
        let (mut center, mut target) = self.look_along(&level, person, sight, from.z, now);
        let mut sight = sight;
        let wobble = self.wobble(person);
        if wobble != Vec2::ZERO {
            let (side, up) = sight.dir.any_orthonormal_pair();
            let point = center + (side * wobble.x + up * wobble.y) * center.distance(from);
            sight.dir = (point - sight.from).normalize_or(sight.dir);
            (center, target) = self.look_along(&level, person, sight, from.z, now);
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

    /// What is under the cursor: a body that they can see, something solid, or else thin air at the
    /// height of their gun.
    fn look_along(
        &self,
        level: &Level,
        person: Entity,
        sight: Sight,
        gun_z: f32,
        now: f32,
    ) -> (Vec3, Option<(Entity, usize)>) {
        let Sight { from, dir } = sight;
        let place = self.entities.places[person];
        let mut far = RANGE;
        if from.z > gun_z && dir.z < 0.0 {
            // From above, so nothing is further than the floor, and without one this is it.
            far = (gun_z - from.z) / dir.z;
        }
        let solid = level.raycast_solid(from, dir, f32::MAX, |kind| kind.shown_height());
        let floor = self.floor_along(place, from, dir);
        let solid = [Some(solid).filter(|d| *d < f32::MAX), floor].into_iter().flatten();
        let reach = solid.min_by(f32::total_cmp).unwrap_or(far);

        let base = &self.entities.frames[place.on];
        let visible = |other: Entity| {
            let there = self.entities.places[other];
            let at = there.pos.extend(0.0);
            let at = base.to_local(self.entities.frames[there.on].to_world(at)).truncate();
            let (dir, distance) = (at - place.pos).normalize_and_length();
            level.raycast(place.pos, dir, distance, |k| k.blocks_sight()) >= distance
        };
        let hit = self
            .raycast_bodies(place.on, from, dir, now, |other| {
                self.can_be_shot(person, place, other) && visible(other)
            })
            .filter(|(distance, ..)| *distance < reach);
        match hit {
            // Just below the skin.
            Some((distance, who, part)) => (from + dir * (distance + 0.05), Some((who, part))),
            None => (from + dir * reach, None),
        }
    }

    fn can_be_shot(&self, shooter: Entity, from: Place, target: Entity) -> bool {
        target != shooter
            && self.alive(target)
            && self.same_level(from, self.entities.places[target])
    }

    /// Distance along a line, relative to what `place` is on, to a floor at the same level.
    fn floor_along(&self, place: Place, from: Vec3, dir: Vec3) -> Option<f32> {
        if dir.z >= -1e-4 {
            return None;
        }
        let base = &self.entities.frames[place.on];
        let mut closest: Option<f32> = None;
        for (on, (frame, structure)) in (&self.entities.frames, &self.entities.structures).join() {
            let layout = &structure.layout;
            let frame = frame.seen_from(base);
            for deck in 0..layout.decks.len() {
                if !self.same_level(Place { on, deck, pos: Vec2::ZERO }, place) {
                    continue;
                }
                let flat = frame.pos.z + Layout::deck_z(deck);
                let mut distance = (flat - from.z) / dir.z;
                // Stairs are not level.
                for _ in 0..4 {
                    let pos = frame.to_local(from + dir * distance).truncate();
                    let Some(stairs) = layout.stairs_at(deck, pos) else { break };
                    let deck = if stairs.upper_deck == deck { deck } else { stairs.upper_deck };
                    let height = structure.nav.height(NavPoint { deck, pos });
                    distance = (frame.pos.z + height - from.z) / dir.z;
                }
                let pos = frame.to_local(from + dir * distance).truncate();
                if distance >= 0.0 && layout.covers(pos) {
                    closest = Some(closest.map_or(distance, |best| best.min(distance)));
                }
            }
        }
        closest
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
    let level = world.level(place, &world.entities.frames[place.on]);
    let (side, up) = aim.sight.dir.any_orthonormal_pair();
    let mut events = Vec::new();
    for _ in 0..gun.bullets {
        // Anywhere in the circle is as likely.
        let (angle, out) = (rng.range(0.0, TAU), rng.unit().sqrt() * aim.radius);
        let point = aim.center + side * (angle.cos() * out) + up * (angle.sin() * out);
        let sight = Sight { dir: (point - aim.sight.from).normalize(), ..aim.sight };
        let (goal, _) = world.look_along(&level, person, sight, aim.from.z, 0.0);
        let mut dir = (goal - aim.from).normalize_or(aim.sight.dir);
        if goal.distance(aim.from) < TOO_CLOSE {
            dir = (point - aim.from).normalize_or(aim.sight.dir);
        }
        if events.is_empty() {
            events.push(Event::Shot {
                shooter: person,
                gun: item,
                on: place.on,
                deck: place.deck,
                from: aim.from,
                dir,
            });
        }
        let bullet = world.entities.spawn();
        world.entities.insert(
            bullet,
            Bullet {
                shooter: person,
                gun: item,
                on: place.on,
                deck: place.deck,
                from: aim.from,
                vel: dir * gun.speed,
                since: tick,
            },
        );
    }
    let shooting = &mut world.entities.crews[person].shooting;
    shooting.unsteady = (shooting.unsteady + gun.kick).min(1.0);
    events
}

/// Hits what is broken with a wrench, as long as the trigger is held.
fn repair(world: &mut World, person: Entity, input: &PlayerInput) -> Option<Event> {
    let (tick, clumsy) = (world.tick, world.clumsiness(person));
    if !input.fire || tick < world.entities.crews[person].shooting.ready_at {
        return None;
    }
    let goal = world.aim(person, input.sight, input.slope, 0.0).center.truncate();
    let target = world.repairable(person, goal)?;
    let pause = ticks(SWING * (1.0 + CLUMSY_TIME * clumsy as f32));
    world.entities.crews[person].shooting.ready_at = tick + pause;
    let done = world.repair(target, REPAIR);
    let (on, deck, middle) = world.whereabouts(target);
    // Where it is closest to them.
    let place = world.entities.places[person];
    let frames = &world.entities.frames;
    let body = frames[on].to_local(frames[place.on].to_world(place.pos.extend(0.0))).truncate();
    let at = world.shape(target).closest(body).extend(middle.z);
    Some(Event::Repair { person, on, deck, at, done })
}

/// Bullets fly on, and hit what is in the way by then.
pub(crate) fn bullets(world: &mut World) -> Vec<Event> {
    let mut events = Vec::new();
    let all: Vec<(Entity, Bullet)> = world.entities.bullets.iter().map(|(e, b)| (e, *b)).collect();
    if all.is_empty() {
        return events;
    }
    let mut levels: BTreeMap<(Entity, usize), Level> = BTreeMap::new();
    let surroundings = world.surroundings();
    for (entity, bullet) in all {
        let Some(gun) = bullet.gun.gun().filter(|_| world.entities.structures.has(bullet.on))
        else {
            world.entities.despawn(entity);
            continue;
        };
        let place = Place { on: bullet.on, deck: bullet.deck, pos: bullet.from.truncate() };
        let base = world.entities.frames[bullet.on];
        let level =
            levels.entry((bullet.on, bullet.deck)).or_insert_with(|| world.level(place, &base));
        let (start, end) = (bullet.at(world.tick, 0.0), bullet.at(world.tick, 1.0));
        let (dir, length) = (end - start).normalize_and_length();

        let solid = [
            Some(level.raycast_solid(start, dir, f32::MAX, |kind| kind.height())),
            world.floor_along(place, start, dir),
            outside(world, &surroundings, &base, start, dir),
        ];
        let solid = solid.into_iter().flatten().fold(length, f32::min);
        let body = world
            .raycast_bodies(bullet.on, start, dir, 0.0, |target| {
                world.can_be_shot(bullet.shooter, place, target)
            })
            .filter(|(distance, ..)| *distance < solid);
        let struck = match body {
            Some((_, who, part)) => Some(Struck::Body(who, part)),
            None => (solid < length).then(|| Struck::Solid(start + dir * solid)),
        };
        let at = start + dir * body.map_or(solid, |(distance, ..)| distance);
        let Some(struck) = struck else {
            if end.distance(bullet.from) > RANGE {
                world.entities.despawn(entity);
            }
            continue;
        };
        let mut broke = None;
        let (at, hit) = match struck {
            Struck::Body(who, part) => {
                let on = world.entities.places[who].on;
                let across = dir.truncate().normalize_or_zero();
                let push = world.entities.frames[on].turn_to_local(base.turn_to_world(across));
                world.hurt(who, part, gun.damage, push * gun.push);
                (at, Some((who, part)))
            }
            Struck::Solid(at) => {
                if let Some(target) = world.struck(place, at.truncate()) {
                    broke = world.damage(target, gun.damage, Some(bullet.shooter));
                    // Others in this tick may already fly through.
                    levels.clear();
                }
                (at, None)
            }
        };
        events.push(Event::Hit {
            shooter: bullet.shooter,
            gun: bullet.gun,
            on: bullet.on,
            deck: bullet.deck,
            from: bullet.from,
            to: at,
            hit,
        });
        events.extend(broke);
        world.entities.despawn(entity);
    }
    events
}

/// Distance to obstacles and debris out there.
fn outside(
    world: &World,
    surroundings: &crate::surroundings::Surroundings,
    base: &Frame,
    start: Vec3,
    dir: Vec3,
) -> Option<f32> {
    let from = base.to_world(start);
    let across = base.turn_to_world(dir.truncate());
    let flat = across.length();
    let across = across.try_normalize()?;
    // They only know level rays, but bullets are nearly that far from the floor.
    let fixed = surroundings.raycast(from.truncate(), across, from.z);
    let debris = world.entities.debris.values();
    let closest = debris
        .filter_map(|debris| debris.raycast(from.truncate(), across, from.z))
        .fold(fixed, f32::min);
    closest.is_finite().then_some(closest / flat)
}
