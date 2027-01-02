//! Those who guard a place: what they see and hear, and what they do about it. They only know about
//! their enemies from that, who are players or people of other factions (`Faction`). What they decide is a `PlayerInput`, so they walk and shoot by the same rules.
//! How well a kind of body sees and hears is in its `Senses`, and how to use a gun in its `Gun`.

use std::f32::consts::{PI, TAU};

use engine::{Entity, Join};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::{
    COVER_HEIGHT, Cover, DT, Faction, Line, NoiseKind, Place, Rng, Route, Space, TICK_RATE, World,
    input::{Event, PlayerInput},
    systems,
    ways::{Otherwise, Ways},
};

// How dangerous they are. Also see `Gun::comfort` in `guns.rs`, `Senses` in `creatures.rs`, and how
// many there are in `maze.rs`. The ignored test `how_long_players_survive` shows what changes do.

/// Seconds that someone has to be in sight to be noticed: right in front of them, and as far away as
/// they can see.
const NOTICE: [f32; 2] = [0.2, 1.3];
/// Someone right above or below them seems this many times further away, on top of the real distance.
const STEEP: f32 = 0.8;
/// How far up and down they look, in radians.
const UP_AND_DOWN: f32 = 1.3;
/// How much faster that goes for those who are already searching.
const ALERT: f32 = 2.0;
/// For those who are fighting. It is also how long they take to shoot at someone who comes back.
const REACT: f32 = 0.35;
/// How fast they turn, in radians per second: looking around, searching and fighting.
const TURNING: [f32; 3] = [1.6, 4.0, 5.5];
/// How far off they aim, in radians: always, and how much more at first.
const UNSURE: [f32; 2] = [0.03, 0.12];
/// They shoot when they face the target up to this angle.
const ON_TARGET: f32 = 0.14;
/// They don't shoot when a friend is this close to the line of fire, in metres, and how much more for each
/// metre of distance.
const CLEARANCE: [f32; 2] = [0.55, 0.06];
/// Half the height of a friend, in metres.
const BELLY: f32 = 0.9;
/// Seconds that they hold the trigger of automatic guns, and wait after that.
const BURST: [f32; 2] = [0.35, 0.95];
/// Seconds that they wait between shots with other guns, besides what the gun needs.
const SINGLE: f32 = 0.6;
/// Seconds until they may change which way they step aside.
const STRAFE_TIME: f32 = 1.1;

// What they hear. How far noises reach is in `noises.rs`.

/// How far off they are about where a noise came from, for each metre of distance.
const VAGUE: f32 = 0.15;

/// How long it takes to forget what they saw.
const FORGET: f32 = 2.5;
/// They stop and look when they are this sure.
const CURIOUS: f32 = 0.35;
/// Seconds that they keep aiming at where someone disappeared.
const FOLLOW: f32 = 0.4;
/// Seconds for which they imagine that someone who disappeared moves on.
const IMAGINE: f32 = 2.5;
/// Those they imagine turn into another way if they get this far there, in metres.
const TURN_OFF: f32 = 1.5;
/// When nobody is where they thought, they wander around for this long, in seconds since they last noticed
/// something, and look at least at so many places. Then they go back to their posts.
const WANDER: f32 = 30.0;
const TRIES: u8 = 3;
/// How far it is from each of those places to the next, in metres.
const HIDEOUT: [f32; 2] = [2.0, 7.0];
/// Seconds that they listen before they go and look.
const LISTEN: f32 = 0.6;
/// Seconds that they look around in each place, and until they stop looking for a way there.
const GLANCE: f32 = 1.4;
const GIVE_UP: f32 = 14.0;

/// Compared to how fast their body can go.
const SEARCH_PACE: f32 = 0.55;
const CHASE_PACE: f32 = 0.85;
const STRAFE_PACE: f32 = 0.45;
/// While they wander, they look this far to both sides, in radians, and so many times per second.
const SWEEP: (f32, f32) = (0.7, 0.35);

/// What someone sees and hears with.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Senses {
    /// How far they see, in metres.
    pub sight: f32,
    /// How far to each side, in radians.
    pub cone: f32,
    /// 1 is normal, and 2 hears everything from twice as far away.
    pub hearing: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mood {
    /// Does what an `Npc` does.
    #[default]
    Calm,
    /// Saw or heard something, and goes to look.
    Searching,
    Fighting(Entity),
}

/// Makes someone notice and fight those who are hostile to their `Faction`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Mind {
    pub mood: Mood,
    /// The tick at which the mood began.
    pub since: u64,
    /// 0..1, how sure they are that they see someone.
    pub notice: f32,
    /// Where they think someone is, and the tick at which they last saw or heard something of them.
    pub suspect: Option<Place>,
    pub news: u64,
    /// Which way they think that someone is going, in metres per second, relative to what the place is on.
    pub heading: Vec2,
    /// How many places they have looked at since.
    pub tries: u8,
    /// The tick at which they got there.
    pub arrived: Option<u64>,
    /// The way there.
    pub route: Route,
    /// Where they think someone is who they can't get to, but could see from where they go.
    pub watched: Option<Place>,
}

impl Mind {
    pub(crate) fn change(&mut self, mood: Mood, tick: u64) {
        (self.mood, self.since, self.arrived) = (mood, tick, None);
        self.route = Route::default();
    }

    pub(crate) fn learn(&mut self, place: Place, heading: Vec2, tick: u64) {
        (self.suspect, self.news, self.arrived) = (Some(place), tick, None);
        (self.heading, self.tries, self.watched) = (heading, 0, None);
    }
}

fn seconds(from: u64, to: u64) -> f32 {
    to.saturating_sub(from) as f32 * DT
}

fn wrap(angle: f32) -> f32 {
    (angle + PI).rem_euclid(TAU) - PI
}

/// Everyone with a mind does something, unless they are calm.
pub(crate) fn act(
    world: &mut World,
    speeds: &std::collections::BTreeMap<Entity, Vec2>,
    ways: &Ways,
) -> Vec<Event> {
    let mut events = Vec::new();
    let all: Vec<Entity> = world.entities.minds.entities().collect();
    for person in all {
        if !world.in_control(person) {
            continue;
        }
        let (mind, input) = world.think(person, ways);
        let calm = mind.mood == Mood::Calm;
        if world.entities.minds[person] != mind {
            if calm && let Some(npc) = world.entities.npcs.get_mut(person) {
                npc.route = Route::default(); // it is somewhere else now
            }
            world.entities.minds[person] = mind;
        }
        if !calm {
            world.leave_station(person);
            world.entities.bodies[person].facing = input.aim;
            let vel = speeds.get(&person).copied().unwrap_or_default();
            systems::walk(world, person, &input, vel, true);
        }
        events.extend(systems::handle_items(world, person, &input));
    }
    events
}

/// `low` people are hidden by low walls.
fn cover(low: bool) -> Cover {
    if low { Cover::Hiding } else { Cover::Real }
}

/// Who made a noise, where, how high above that, how far it reaches, and what friends know from it.
type Heard = (Entity, Place, f32, f32, Option<(Place, f32)>);

/// Everyone with a mind hears what happened in this tick.
pub(crate) fn listen(world: &mut World, events: &[Event]) {
    if world.entities.minds.entities().next().is_none() {
        return;
    }
    let tick = world.tick;
    let all = events.iter().filter_map(|event| world.noise_of(event)).chain(world.steps(tick));
    let noises: Vec<Heard> = all
        .filter_map(|noise| {
            let by = noise.by.filter(|by| !world.is_unnoticed(*by))?;
            let told = || {
                let mind = world.entities.minds.get(by)?;
                let at = mind.suspect.filter(|_| matches!(noise.kind, NoiseKind::Shot(_)))?;
                Some((at, world.entities.structures.get(at.on)?.nav.height(at.point()) + 1.0))
            };
            Some((by, noise.at, noise.height, noise.reach, told()))
        })
        .collect();
    let shot: Vec<(Entity, Place)> = events
        .iter()
        .filter_map(|event| match *event {
            Event::Hit { shooter, on, from, hit: Some((who, _)), .. }
                if world.is_hostile(who, shooter) && !world.is_unnoticed(shooter) =>
            {
                // Not always on what they are on.
                let (frames, there) = (&world.entities.frames, world.entities.places.get(shooter)?);
                let pos = frames[there.on].to_local(frames[on].to_world(from)).truncate();
                Some((who, Place { pos, ..*there }))
            }
            _ => None,
        })
        .collect();
    if noises.is_empty() && shot.is_empty() {
        return;
    }

    let all: Vec<Entity> = world.entities.minds.entities().collect();
    for person in all {
        if !world.alive(person) {
            continue;
        }
        // That hurt, and it is clear where it came from.
        let hurt = shot.iter().find(|(who, _)| *who == person).map(|(_, from)| *from);
        let mut space = None;
        let others = noises.iter().filter(|(by, ..)| *by != person);
        let heard = others.filter_map(|(by, at, height, reach, told)| {
            let (at, height) = match world.is_hostile(person, *by) {
                true => (*at, *height),
                // Friends know what it means.
                false => told.filter(|_| world.is_friend(person, *by))?,
            };
            let left = world.hears(person, at, height, *reach, &mut space)?;
            Some((left, at))
        });
        let news = hurt.or_else(|| {
            let (_, at) = heard.max_by(|a, b| a.0.total_cmp(&b.0))?;
            Some(world.somewhere_near(person, at))
        });
        let Some(place) = news else { continue };
        if hurt.is_none() && world.stays_at_station(person) {
            // Others can go and look.
            world.report(person, place);
            continue;
        }
        let mind = &mut world.entities.minds[person];
        match mind.mood {
            // Seeing is better.
            Mood::Fighting(_) if seconds(mind.news, tick) < FOLLOW => continue,
            Mood::Calm => mind.change(Mood::Searching, tick),
            _ => {}
        }
        mind.learn(place, Vec2::ZERO, tick);
        if hurt.is_some() {
            mind.notice = mind.notice.max(0.7);
        }
    }
}

impl World {
    /// How far someone sees in `rays` directions, from one side of their cone to the other. That is
    /// less for things that are `low`.
    pub fn sight_area(&self, person: Entity, low: bool, rays: usize) -> Vec<(Vec2, f32)> {
        let low = low || self.is_low(person);
        let senses = self.entities.anatomies[person].senses;
        let facing = self.entities.bodies[person].facing;
        let on = self.entities.places[person].on;
        let (space, eyes) = (self.space(&self.entities.frames[on]), self.eyes(person));
        (0..rays)
            .map(|i| {
                let side = i as f32 / (rays - 1).max(1) as f32 * 2.0 - 1.0;
                let dir = Vec2::from_angle(facing + side * senses.cone);
                (dir, space.level(eyes, dir, senses.sight, cover(low)))
            })
            .collect()
    }

    /// Where a place is, relative to what someone is on.
    fn beside(&self, person: Entity, place: Place) -> Vec2 {
        let here = self.entities.places[person].on;
        if here == place.on {
            return place.pos;
        }
        let frames = &self.entities.frames;
        frames[here].to_local(frames[place.on].to_world(place.pos.extend(0.0))).truncate()
    }

    /// Can't someone be seen behind low walls?
    pub fn is_low(&self, person: Entity) -> bool {
        let (plan, pose) = (&self.entities.anatomies[person], self.pose(person, 0.0));
        pose.at(plan, plan.root().tip).z.max(pose.pivot.z) - pose.floor < COVER_HEIGHT + 0.1
    }

    /// Is there nothing between someone and a place that blocks sight? `low` things are also hidden by low walls.
    /// `space` is made when it is needed.
    pub(crate) fn clear<'a>(
        &'a self,
        person: Entity,
        place: Place,
        low: bool,
        space: &mut Option<Space<'a>>,
    ) -> bool {
        const MIDDLE: f32 = 0.6;
        let base = &self.entities.frames[self.entities.places[person].on];
        let space = space.get_or_insert_with(|| self.space(base));
        let at = base.to_local(self.position(place)) + Vec3::Z * MIDDLE;
        space.is_clear(self.eyes(person), at, Line::Sight(cover(low)))
    }

    /// Does someone see this player? Returns how far away they seem to be: a bit further if it is up or down.
    pub fn sees(&self, person: Entity, player: Entity) -> Option<f32> {
        self.spots(person, player, &mut None)
    }

    fn spots<'a>(
        &'a self,
        person: Entity,
        player: Entity,
        space: &mut Option<Space<'a>>,
    ) -> Option<f32> {
        let here = self.entities.places[person];
        let there = *self.entities.places.get(player)?;
        if !self.alive(player) || self.entities.bodies[player].is_lost() {
            return None;
        }
        let senses = self.entities.anatomies[person].senses;
        let to = self.beside(person, there) - here.pos;
        let facing = self.entities.bodies[person].facing;
        if to.length() > senses.sight || wrap(to.to_angle() - facing).abs() > senses.cone {
            return None;
        }
        let frames = &self.entities.frames;
        let feet = |who: Entity, on: Entity| frames[on].pos.z + self.feet_z(who);
        let up = feet(player, there.on) - feet(person, here.on);
        let steep = up.abs().atan2(to.length());
        let far = to.length().hypot(up);
        let low = || self.is_low(player) || self.is_low(person);
        let sees = steep <= UP_AND_DOWN
            && far <= senses.sight
            && self.has_in_sight(person, player, Cover::Real, space)
            && (!low() || self.has_in_sight(person, player, Cover::Hiding, space));
        // That makes it take longer to notice them, but not impossible.
        sees.then_some(far * (1.0 + STEEP * steep.sin().powi(2)))
    }

    /// Nobody can tell exactly where a noise came from.
    fn somewhere_near(&self, person: Entity, at: Place) -> Place {
        let mut rng = Rng(self.seed ^ self.tick ^ (u64::from(person.0) << 32));
        let distance = self.position(self.entities.places[person]).distance(self.position(at));
        let off = Vec2::from_angle(rng.range(0.0, TAU)) * rng.unit() * distance * VAGUE;
        let nav = &self.entities.structures[at.on].nav;
        // Not on the other side of a wall.
        at.at(nav.walk(at.point(), off, &self.gates(at.on)))
    }

    /// What someone makes of all that. The input doesn't matter for where they go if they are calm.
    fn think(&self, person: Entity, ways: &Ways) -> (Mind, PlayerInput) {
        let tick = self.tick;
        let mut mind = self.entities.minds[person].clone();
        let seen = self.look(person, &mut mind);
        let facing = self.entities.bodies[person].facing;
        let mut input = PlayerInput { aim: facing, ..Default::default() };
        let mut target = None;
        if let Mood::Fighting(who) = mind.mood {
            target = Some(who).filter(|who| self.alive(*who) && self.entities.places.has(*who));
            if target.is_none() {
                mind.change(Mood::Searching, tick);
                mind.arrived = Some(tick);
            }
        }
        match (mind.mood, target) {
            (Mood::Calm, _) => {}
            (_, Some(target)) => self.fight(person, target, seen, &mut mind, &mut input, ways),
            _ => self.search(person, seen, &mut mind, &mut input, ways),
        }
        if let Some((gun, slot)) = self.held_gun(person) {
            let loaded = self.entities.crews[person].shooting.loaded[slot];
            input.reload = loaded == 0 || (!seen && loaded <= gun.magazine / 2);
        } else if mind.mood != Mood::Calm {
            // They were holding something else.
            input.slot = self.slot_of(person, |item| item.gun().is_some());
        }
        (mind, input)
    }

    /// Notices enemies in sight. Returns whether there is one.
    fn look(&self, person: Entity, mind: &mut Mind) -> bool {
        let (tick, mut space) = (self.tick, None);
        let in_sight =
            self.foes(person).filter_map(|who| Some((self.spots(person, who, &mut space)?, who)));
        // Rather the one they are fighting already.
        let known = |who: Entity| mind.mood == Mood::Fighting(who);
        let closest = in_sight.min_by(|a, b| known(b.1).cmp(&known(a.1)).then(a.0.total_cmp(&b.0)));
        let Some((distance, who)) = closest else {
            mind.notice = (mind.notice - DT / FORGET).max(0.0);
            self.imagine(mind);
            return false;
        };
        let far = distance / self.entities.anatomies[person].senses.sight;
        let time = match mind.mood {
            Mood::Fighting(_) => REACT,
            Mood::Searching => (NOTICE[0] + (NOTICE[1] - NOTICE[0]) * far) / ALERT,
            Mood::Calm => NOTICE[0] + (NOTICE[1] - NOTICE[0]) * far,
        };
        mind.notice = (mind.notice + DT / time).min(1.0);
        if mind.notice >= 1.0 && !matches!(mind.mood, Mood::Fighting(_)) {
            mind.change(Mood::Fighting(who), tick);
        } else if mind.notice >= CURIOUS && mind.mood == Mood::Calm {
            mind.change(Mood::Searching, tick);
        }
        if let Mood::Fighting(other) = &mut mind.mood {
            *other = who;
        }
        if mind.mood != Mood::Calm {
            mind.learn(self.entities.places[who], self.entities.bodies[who].vel, tick);
        }
        true
    }

    /// Someone who is out of sight probably goes on the same way, and around corners. This only uses
    /// what was seen of them.
    fn imagine(&self, mind: &mut Mind) {
        let Some(place) = mind.suspect.filter(|at| self.entities.structures.has(at.on)) else {
            return;
        };
        let speed = mind.heading.length();
        if speed < 0.5 || seconds(mind.news, self.tick) > IMAGINE {
            mind.heading = Vec2::ZERO;
            return;
        }
        let next = self.walk(place, mind.heading * DT);
        let went = self.position(next).distance(self.position(place));
        if went < speed * DT * 0.5 {
            let (nav, gates) = (&self.entities.structures[place.on].nav, &self.gates(place.on));
            // The end of the way, so they went to one of the sides.
            let ahead = mind.heading / speed;
            let room =
                |dir: Vec2| nav.walk(place.point(), dir * 4.0, gates).pos.distance(place.pos);
            let (left, right) = (room(ahead.perp()), room(-ahead.perp()));
            mind.heading = match left.max(right) {
                ..TURN_OFF => Vec2::ZERO,
                _ if left > right => ahead.perp() * speed,
                _ => -ahead.perp() * speed,
            };
        }
        // From then on they move with that.
        let frames = &self.entities.frames;
        mind.heading = frames[next.on].turn_to_local(frames[place.on].turn_to_world(mind.heading));
        mind.suspect = Some(next);
    }

    /// Where else someone could be who isn't where they were expected: not far, and out of sight if
    /// there is such a place. Those who watch a place that they can't get to rather go where they would see it.
    fn hideout(&self, person: Entity, mind: &Mind) -> Option<Place> {
        let here = self.entities.places[person];
        // Those who couldn't get there look around where they are.
        let from = mind.suspect.filter(|_| !mind.route.falls_short()).unwrap_or(here);
        let (nav, gates) = (&self.entities.structures[from.on].nav, &self.gates(from.on));
        let seed =
            self.seed ^ mind.news ^ (u64::from(person.0) << 32) ^ (u64::from(mind.tries) << 24);
        let (mut rng, mut space) = (Rng(seed), None);
        let mut open = None;
        let watched = mind.watched.filter(|place| self.entities.structures.has(place.on));
        let hidden = (0..16).find_map(|_| {
            // Around one corner.
            let mut at = from.point();
            for _ in 0..2 {
                let way = Vec2::from_angle(rng.range(0.0, TAU)) * rng.range(HIDEOUT[0], HIDEOUT[1]);
                at = nav.walk(at, way, gates);
            }
            let place = from.at(at);
            let distance = at.pos.distance(from.pos);
            if !(HIDEOUT[0]..HIDEOUT[1]).contains(&distance) {
                return None;
            }
            open = open.or(Some(place));
            let is_good = match watched {
                Some(watched) => {
                    let base = &self.entities.frames[here.on];
                    self.would_see(
                        person,
                        place,
                        watched,
                        space.get_or_insert_with(|| self.space(base)),
                    )
                }
                None => !self.clear(person, place, true, &mut space),
            };
            is_good.then_some(place)
        });
        hidden.or(open)
    }

    fn turned(&self, person: Entity, towards: f32, speed: f32) -> f32 {
        let facing = self.entities.bodies[person].facing;
        facing + wrap(towards - facing).clamp(-speed * DT, speed * DT)
    }

    /// Goes to where something was, and then wanders around for a while.
    fn search(
        &self,
        person: Entity,
        seen: bool,
        mind: &mut Mind,
        input: &mut PlayerInput,
        ways: &Ways,
    ) {
        let tick = self.tick;
        let here = self.entities.places[person];
        let suspect = mind.suspect.filter(|place| self.entities.structures.has(place.on));
        let Some(suspect) = suspect else { return mind.change(Mood::Calm, tick) };
        let to = self.beside(person, suspect) - here.pos;
        if !seen && mind.tries >= TRIES && seconds(mind.news, tick) > WANDER {
            (mind.suspect, mind.watched) = (None, None);
            return mind.change(Mood::Calm, tick);
        }
        if let Some(arrived) = mind.arrived {
            // Not all of them turn the same way.
            let side = if person.0.is_multiple_of(2) { 1.0 } else { -1.0 };
            input.aim += side * TURNING[0] * DT;
            if mind.tries == 0 && mind.route.falls_short() {
                mind.watched = Some(suspect);
            }
            let watched = mind.watched.filter(|place| self.entities.structures.has(place.on));
            if let Some(watched) = watched {
                // They only came to look from here.
                let to = self.beside(person, watched) - here.pos;
                input.aim = self.turned(person, to.to_angle(), TURNING[1]);
            }
            if seen {
                mind.arrived = None;
            } else if seconds(arrived, tick) > GLANCE {
                // If there is nowhere to go, they keep looking around here.
                let next = self.hideout(person, mind);
                mind.arrived = next.is_none().then_some(tick);
                mind.suspect = next.or(mind.suspect);
                mind.tries = mind.tries.saturating_add(1);
            }
        } else if seen || seconds(mind.since, tick) < LISTEN {
            input.aim = self.turned(person, to.to_angle(), TURNING[1]);
        } else {
            let way =
                self.way(person, suspect, &mut mind.route, SEARCH_PACE, Otherwise::Look, ways);
            let patience = GIVE_UP * (1 + mind.tries) as f32;
            let on_time = seconds(mind.news, tick) < patience || tick < mind.route.end_by;
            match way.filter(|_| on_time) {
                Some(way) => {
                    input.movement = way * SEARCH_PACE;
                    let sweep = (seconds(mind.since, tick) * SWEEP.1 * TAU).sin() * SWEEP.0;
                    let aside = if mind.tries > 0 { sweep } else { 0.0 };
                    if way != Vec2::ZERO {
                        input.aim = self.turned(person, way.to_angle() + aside, TURNING[1]);
                    }
                }
                None => mind.arrived = Some(tick),
            }
        }
    }

    fn fight(
        &self,
        person: Entity,
        target: Entity,
        seen: bool,
        mind: &mut Mind,
        input: &mut PlayerInput,
        ways: &Ways,
    ) {
        let tick = self.tick;
        let Some(suspect) = mind.suspect.filter(|at| self.entities.structures.has(at.on)) else {
            return mind.change(Mood::Searching, tick);
        };
        if !seen && seconds(mind.news, tick) > FOLLOW {
            let way = self.way(person, suspect, &mut mind.route, CHASE_PACE, Otherwise::Look, ways);
            let on_time = seconds(mind.news, tick) < GIVE_UP || tick < mind.route.end_by;
            match way.filter(|_| on_time) {
                Some(way) => {
                    input.movement = way * CHASE_PACE;
                    if way != Vec2::ZERO {
                        input.aim = self.turned(person, way.to_angle(), TURNING[2]);
                    }
                }
                None => {
                    let route = std::mem::take(&mut mind.route);
                    mind.change(Mood::Searching, tick);
                    (mind.route, mind.arrived) = (route, Some(tick));
                }
            }
            return;
        }

        let here = self.entities.places[person];
        let frames = &self.entities.frames;
        let plan = &self.entities.anatomies[target];
        let pose = self.pose(target, 0.0);
        let chest = pose.at(plan, plan.root().joint.midpoint(plan.root().tip));
        let there = self.entities.places[target].on;
        let hold = here.pos.extend(self.pose(person, 0.0).hold.z);
        // Out of sight, they only know where they think that it is.
        let chest = match seen {
            true => frames[here.on].to_local(frames[there].to_world(chest)),
            false => {
                let floor = frames[here.on].to_local(self.position(suspect)).z;
                self.beside(person, suspect).extend(hold.z + floor - self.feet_z(person))
            }
        };
        let to = chest - hold;
        let distance = to.truncate().length().max(0.1);

        let phase = (tick % (600 * u64::from(TICK_RATE))) as f32 * DT + person.0 as f32;
        let unsure = UNSURE[0] + UNSURE[1] * (-seconds(mind.since, tick) / 1.2).exp();
        // Whole periods in ten minutes, so that it starts over without a jump.
        let off = (phase * TAU * 0.35).sin() * unsure;
        let wanted = to.truncate().to_angle();
        input.aim = self.turned(person, wanted + off, TURNING[2]);
        input.slope = to.z / distance;

        let Some((gun, _)) = self.held_gun(person) else { return };
        let ahead = Vec2::from_angle(input.aim);
        let friend =
            |other: Entity| other != person && !self.is_hostile(person, other) && self.alive(other);
        let ready = seen && mind.notice >= 1.0 && wrap(input.aim - wanted).abs() < ON_TARGET;
        // Short bursts, or one shot at a time.
        let beat = tick + u64::from(person.0) * 29;
        let ticks = |seconds: f32| (seconds * TICK_RATE as f32) as u64;
        let pull = match gun.automatic {
            true => beat % ticks(BURST[0] + BURST[1]) < ticks(BURST[0]),
            false => beat % ticks(SINGLE + gun.pause) < 4,
        };
        // With room for bullets that stray, and for friends who step aside.
        let in_the_way = |other: Entity| {
            let place = self.entities.places[other];
            let off = self.beside(person, place) - here.pos;
            let (along, side) = (off.dot(ahead), off.perp_dot(ahead).abs());
            // How far above or below their middle the bullets go past.
            let feet = frames[here.on].to_local(self.position(place)).z;
            let up = (hold.z + input.slope * along.max(0.0) - feet - BELLY).abs();
            up < BELLY + CLEARANCE[0] + CLEARANCE[1] * along.max(0.0)
                && (-CLEARANCE[0]..distance + 1.0).contains(&along)
                && side < CLEARANCE[0] + CLEARANCE[1] * along.max(0.0)
        };
        let blocked = ready
            && pull
            && self.entities.bodies.entities().any(|other| friend(other) && in_the_way(other));
        input.fire = ready && pull && !blocked;

        let [near, far] = gun.comfort;
        let mut dice = Rng(self.seed ^ (beat / ticks(STRAFE_TIME)) ^ (u64::from(person.0) << 32));
        let aside = [-1.0, 1.0, 0.0][(dice.unit() * 3.0) as usize % 3];
        let towards = to.truncate() / distance;
        let closer = (distance > far)
            .then(|| self.way(person, suspect, &mut mind.route, CHASE_PACE, Otherwise::Look, ways))
            // Those who can't get there already see them from here.
            .filter(|_| mind.route.whole);
        input.movement = if let Some(way) = closer {
            way.unwrap_or_default() * CHASE_PACE
        } else {
            let back = if distance < near { -towards } else { Vec2::ZERO };
            (back + towards.perp() * aside).clamp_length_max(1.0) * STRAFE_PACE
        };
    }

    /// The mark over the head of those who know that something is wrong: how sure they are, 0..1, and
    /// whether they are fighting.
    pub fn alarm(&self, person: Entity) -> Option<(f32, bool)> {
        let mind = self.entities.minds.get(person).filter(|_| self.alive(person))?;
        match mind.mood {
            Mood::Calm => None,
            Mood::Searching => Some((mind.notice, false)),
            Mood::Fighting(_) => Some((1.0, true)),
        }
    }

    /// All enemies of the players.
    pub fn enemies(&self) -> impl Iterator<Item = (Entity, &Mind, Place)> {
        let entities = &self.entities;
        let all = (&entities.minds, &entities.places, &entities.factions).join();
        all.filter(|(who, (.., faction))| {
            faction.is_hostile_to(Faction::Players) && self.alive(*who)
        })
        .map(|(who, (mind, place, _))| (who, mind, *place))
    }
}
