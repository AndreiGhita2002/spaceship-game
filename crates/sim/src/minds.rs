//! Those who guard a place: what they see and hear, and what they do about it. They only know about
//! players from that. What they decide is a `PlayerInput`, so they walk and shoot by the same rules.
//! How well a kind of body sees and hears is in its `Senses`, and how to use a gun in its `Gun`.

use std::f32::consts::{PI, TAU};

use engine::{Entity, Join};
use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::{
    BlockKind, COVER_HEIGHT, DT, Level, NavPoint, Place, Rng, TICK_RATE, World,
    input::{Event, PlayerInput},
    systems,
};

// How dangerous they are. Also see `Gun::comfort` in `guns.rs`, `Senses` in `creatures.rs`, and how
// many there are in `maze.rs`. The ignored test `how_long_players_survive` shows what changes do.

/// Seconds that someone has to be in sight to be noticed: right in front of them, and as far away as
/// they can see.
const NOTICE: [f32; 2] = [0.2, 1.3];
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
/// Seconds that they hold the trigger of automatic guns, and wait after that.
const BURST: [f32; 2] = [0.35, 0.95];
/// Seconds that they wait between shots with other guns, besides what the gun needs.
const SINGLE: f32 = 0.6;
/// Seconds until they may change which way they step aside.
const STRAFE_TIME: f32 = 1.1;

// What they hear.

/// How far steps at full speed are heard, in metres, and how much of that is left when crouching.
/// Slower steps are quieter, which comes on top.
const STEP: f32 = 9.0;
const CROUCHED: f32 = 0.25;
/// Landing after a jump or a fall, and things that aren't guns.
const LANDING: f32 = 10.0;
const HIT: f32 = 8.0;
const HANDLING: f32 = 4.0;
const WRENCH: f32 = 12.0;
const BREAKING: f32 = 22.0;
/// What is left of a noise behind a wall, and on another floor.
const THROUGH_WALLS: f32 = 0.6;
const THROUGH_FLOORS: f32 = 0.4;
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
/// How many more places they look at when nobody is where they thought, and how far away those are.
const TRIES: u8 = 3;
const HIDEOUT: [f32; 2] = [2.0, 7.0];
/// Seconds that they listen before they go and look.
const LISTEN: f32 = 0.6;
/// Seconds that they look around in the last place, and in those before, and until they stop looking for a way.
const LOOK_AROUND: f32 = 4.5;
const GLANCE: f32 = 1.4;
const GIVE_UP: f32 = 14.0;

/// Compared to how fast their body can go.
const SEARCH_PACE: f32 = 0.55;
const CHASE_PACE: f32 = 0.85;
const STRAFE_PACE: f32 = 0.45;
/// How close is close enough when they walk somewhere, in metres.
const THERE: f32 = 0.6;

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

/// Makes someone hostile to players.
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
    /// Corners left on the way there.
    pub path: Vec<NavPoint>,
}

impl Mind {
    fn change(&mut self, mood: Mood, tick: u64) {
        (self.mood, self.since, self.arrived) = (mood, tick, None);
        self.path.clear();
    }

    fn learn(&mut self, place: Place, heading: Vec2, tick: u64) {
        (self.suspect, self.news, self.arrived) = (Some(place), tick, None);
        (self.heading, self.tries) = (heading, 0);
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
) -> Vec<Event> {
    let mut events = Vec::new();
    let all: Vec<Entity> = world.entities.minds.entities().collect();
    for person in all {
        if !world.in_control(person) {
            continue;
        }
        let (mind, input) = world.think(person);
        let calm = mind.mood == Mood::Calm;
        if world.entities.minds[person] != mind {
            if calm && let Some(npc) = world.entities.npcs.get_mut(person) {
                npc.path.clear(); // it is somewhere else now
            }
            world.entities.minds[person] = mind;
        }
        if !calm {
            world.entities.bodies[person].facing = input.aim;
            let vel = speeds.get(&person).copied().unwrap_or_default();
            systems::walk(world, person, &input, vel, true);
        }
        events.extend(systems::handle_items(world, person, &input));
    }
    events
}

fn hides(kind: BlockKind, low: bool) -> bool {
    kind.blocks_sight() || low && kind == BlockKind::Cover
}

struct Noise {
    by: Entity,
    at: Place,
    /// How far it is heard, in metres.
    reach: f32,
}

/// Everyone with a mind hears what happened in this tick. `landed` are those who came down from a jump.
pub(crate) fn listen(world: &mut World, events: &[Event], landed: &[Entity]) {
    if world.entities.minds.entities().next().is_none() {
        return;
    }
    let tick = world.tick;
    let mut noises = Vec::new();
    let mut shot = Vec::new();
    let is_player = |who: Entity| world.entities.crews.get(who).is_some_and(|c| c.player.is_some());
    let place_of = |who: Entity| world.entities.places.get(who).copied();
    for (person, _) in world.entities.crews.iter().filter(|(_, crew)| crew.player.is_some()) {
        let Some(at) = place_of(person) else { continue };
        let step = world.step_noise(person, tick);
        let landing = landed.contains(&person).then_some(LANDING);
        noises.extend(step.into_iter().chain(landing).map(|reach| Noise { by: person, at, reach }));
    }
    for event in events {
        let noise = match *event {
            Event::Shot { shooter, gun, on, deck, from, .. } => {
                let reach = gun.gun().map_or(0.0, |gun| gun.heard);
                // Friends know what it means.
                let at = match world.entities.minds.get(shooter) {
                    Some(mind) => mind.suspect,
                    None => Some(Place { on, deck, pos: from.truncate() }),
                };
                at.map(|at| Noise { by: shooter, at, reach })
            }
            Event::Hit { shooter, on, deck, from, to, hit, .. } if is_player(shooter) => {
                if let Some((who, _)) = hit {
                    shot.push((who, Place { on, deck, pos: from.truncate() }));
                }
                let at = Place { on, deck, pos: to.truncate() };
                Some(Noise { by: shooter, at, reach: HIT })
            }
            Event::Gun { person, .. } if is_player(person) => {
                place_of(person).map(|at| Noise { by: person, at, reach: HANDLING })
            }
            Event::Repair { person, on, deck, at, .. } => {
                let at = Place { on, deck, pos: at.truncate() };
                Some(Noise { by: person, at, reach: WRENCH })
            }
            Event::Broke { on, deck, at, by: Some(by) } if is_player(by) => {
                let at = Place { on, deck, pos: at.truncate() };
                Some(Noise { by, at, reach: BREAKING })
            }
            _ => None,
        };
        noises.extend(noise);
    }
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
        let mut level = None;
        let heard = noises.iter().filter(|noise| noise.by != person).filter_map(|noise| {
            let left = world.hears(person, noise.at, noise.reach, &mut level)?;
            Some((left, noise))
        });
        let news = hurt.or_else(|| {
            let (_, noise) = heard.max_by(|a, b| a.0.total_cmp(&b.0))?;
            Some(world.somewhere_near(person, noise.at))
        });
        let Some(place) = news else { continue };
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
    /// How far a step is heard that someone finished in this tick, in metres.
    pub fn step_noise(&self, person: Entity, tick: u64) -> Option<f32> {
        let feet = self.entities.feet.get(person)?;
        let landed =
            |foot: &crate::Foot| foot.ticks > 0 && foot.since + u64::from(foot.ticks) == tick;
        feet.0.iter().flatten().any(landed).then_some(())?;
        let speed = self.entities.bodies[person].vel.length();
        Some(self.loudness(person, speed)).filter(|reach| *reach > 0.3)
    }

    /// How far the steps of someone are heard at this speed, in metres.
    fn loudness(&self, person: Entity, speed: f32) -> f32 {
        let top = self.entities.anatomies[person].speed;
        let quiet = if self.entities.bodies[person].crouching { CROUCHED } else { 1.0 };
        STEP * speed / top * quiet
    }

    /// How far steps are heard at most, in metres.
    pub fn running_noise(&self) -> f32 {
        STEP
    }

    /// How far the steps of someone are heard if they walk now, the way they are.
    pub fn walking_noise(&self, person: Entity) -> f32 {
        self.loudness(person, self.speed(person))
    }

    /// Does someone hear a noise that reaches this far? Returns how many metres are left of it.
    pub fn hears(
        &self,
        person: Entity,
        at: Place,
        reach: f32,
        level: &mut Option<Level>,
    ) -> Option<f32> {
        let here = self.entities.places[person];
        let reach = reach * self.entities.anatomies[person].senses.hearing;
        self.entities.structures.get(at.on)?;
        let distance = self.position(here).distance(self.position(at));
        if distance > reach {
            return None;
        }
        let muffled = if !self.same_level(here, at) {
            THROUGH_FLOORS
        } else if !self.clear(person, at, false, level) {
            THROUGH_WALLS
        } else {
            1.0
        };
        Some(reach * muffled - distance).filter(|left| *left >= 0.0)
    }

    /// How far away in each of `rays` directions, starting at 0, someone hears a noise that reaches
    /// this far. Relative to what they are on.
    pub fn hearing_area(&self, person: Entity, reach: f32, rays: usize) -> Vec<f32> {
        let here = self.entities.places[person];
        let reach = reach * self.entities.anatomies[person].senses.hearing;
        let level = self.level(here, &self.entities.frames[here.on]);
        (0..rays)
            .map(|i| {
                let dir = Vec2::from_angle(i as f32 / rays as f32 * TAU);
                let clear = level.raycast(here.pos, dir, reach, BlockKind::blocks_sight);
                clear.max(reach * THROUGH_WALLS)
            })
            .collect()
    }

    /// How far someone sees in `rays` directions, from one side of their cone to the other. That is
    /// less for things that are `low`.
    pub fn sight_area(&self, person: Entity, low: bool, rays: usize) -> Vec<(Vec2, f32)> {
        let low = low || self.is_low(person);
        let here = self.entities.places[person];
        let senses = self.entities.anatomies[person].senses;
        let facing = self.entities.bodies[person].facing;
        let level = self.level(here, &self.entities.frames[here.on]);
        (0..rays)
            .map(|i| {
                let side = i as f32 / (rays - 1).max(1) as f32 * 2.0 - 1.0;
                let dir = Vec2::from_angle(facing + side * senses.cone);
                (dir, level.raycast(here.pos, dir, senses.sight, |kind| hides(kind, low)))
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

    /// Is there nothing between someone and a place on the same level that blocks sight? `low` things
    /// are also hidden by low walls.
    fn clear(&self, person: Entity, place: Place, low: bool, level: &mut Option<Level>) -> bool {
        let here = self.entities.places[person];
        let level = level.get_or_insert_with(|| self.level(here, &self.entities.frames[here.on]));
        let (dir, distance) = (self.beside(person, place) - here.pos).normalize_and_length();
        level.raycast(here.pos, dir, distance, |kind| hides(kind, low)) >= distance
    }

    /// Does someone see this player? Returns the distance.
    pub fn sees(&self, person: Entity, player: Entity) -> Option<f32> {
        self.spots(person, player, &mut None)
    }

    fn spots(&self, person: Entity, player: Entity, level: &mut Option<Level>) -> Option<f32> {
        let here = self.entities.places[person];
        let there = *self.entities.places.get(player)?;
        if !self.alive(player) || self.entities.bodies[player].is_lost() {
            return None;
        }
        let senses = self.entities.anatomies[person].senses;
        let to = self.beside(person, there) - here.pos;
        let facing = self.entities.bodies[person].facing;
        let sees = to.length() <= senses.sight
            && wrap(to.to_angle() - facing).abs() <= senses.cone
            && self.same_level(here, there)
            && self.clear(person, there, self.is_low(player) || self.is_low(person), level);
        sees.then_some(to.length())
    }

    /// Nobody can tell exactly where a noise came from.
    fn somewhere_near(&self, person: Entity, at: Place) -> Place {
        let mut rng = Rng(self.seed ^ self.tick ^ (u64::from(person.0) << 32));
        let distance = self.position(self.entities.places[person]).distance(self.position(at));
        let off = Vec2::from_angle(rng.range(0.0, TAU)) * rng.unit() * distance * VAGUE;
        let nav = &self.entities.structures[at.on].nav;
        // Not on the other side of a wall.
        at.at(nav.walk(at.point(), off, self.gates(at.on)))
    }

    /// What someone makes of all that. The input doesn't matter for where they go if they are calm.
    fn think(&self, person: Entity) -> (Mind, PlayerInput) {
        let tick = self.tick;
        let mut mind = self.entities.minds[person].clone();
        let mut level = None;
        let seen = self.look(person, &mut mind, &mut level);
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
            (_, Some(target)) => self.fight(person, target, seen, &mut mind, &mut input),
            _ => self.search(person, seen, &mut mind, &mut input),
        }
        if let Some((gun, slot)) = self.held_gun(person) {
            let loaded = self.entities.crews[person].shooting.loaded[slot];
            input.reload = loaded == 0 || (!seen && loaded <= gun.magazine / 2);
        }
        (mind, input)
    }

    /// Notices players in sight. Returns whether there is one.
    fn look(&self, person: Entity, mind: &mut Mind, level: &mut Option<Level>) -> bool {
        let tick = self.tick;
        let players = self.players.values().copied();
        let in_sight = players.filter_map(|who| Some((self.spots(person, who, level)?, who)));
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
        let (nav, gates) = (&self.entities.structures[place.on].nav, self.gates(place.on));
        let next = nav.walk(place.point(), mind.heading * DT, gates);
        if next.pos.distance(place.pos) < speed * DT * 0.5 {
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
        mind.suspect = Some(place.at(next));
    }

    /// Where else someone could be who isn't where they were expected: out of sight, and not far.
    fn hideout(&self, person: Entity, mind: &Mind) -> Option<Place> {
        let from = mind.suspect.filter(|at| at.on == self.entities.places[person].on)?;
        let (nav, gates) = (&self.entities.structures[from.on].nav, self.gates(from.on));
        let seed =
            self.seed ^ mind.news ^ (u64::from(person.0) << 32) ^ (u64::from(mind.tries) << 24);
        let (mut rng, mut level) = (Rng(seed), None);
        (0..16).find_map(|_| {
            // Around one corner.
            let mut at = from.point();
            for _ in 0..2 {
                let way = Vec2::from_angle(rng.range(0.0, TAU)) * rng.range(HIDEOUT[0], HIDEOUT[1]);
                at = nav.walk(at, way, gates);
            }
            let place = from.at(at);
            let distance = at.pos.distance(from.pos);
            let hidden = !self.clear(person, place, true, &mut level);
            (hidden && (HIDEOUT[0]..HIDEOUT[1]).contains(&distance)).then_some(place)
        })
    }

    /// Which way to walk to get to a place, or as close as possible. `None` once they are there.
    fn way(&self, person: Entity, to: Place, mind: &mut Mind) -> Option<Vec2> {
        let here = self.entities.places[person];
        let nav = &self.entities.structures[here.on].nav;
        // They don't know the way to other ships and surfaces.
        let deck = if to.on == here.on { to.deck } else { here.deck };
        let goal = nav.nearest(NavPoint { deck, pos: self.beside(person, to) });
        let near =
            |a: NavPoint, b: NavPoint, by: f32| a.deck == b.deck && a.pos.distance(b.pos) < by;
        if near(here.point(), goal, THERE) {
            return None;
        }
        if mind.path.last().is_none_or(|end| !near(*end, goal, 1.0)) {
            mind.path = nav.path(here.point(), goal, self.gates(here.on)).unwrap_or_default();
        }
        // Not before the next corner can be reached in a straight line, or they get stuck at this one.
        while let [corner, next, ..] = mind.path[..]
            && near(here.point(), corner, 0.3)
            && near(nav.walk(here.point(), next.pos - here.pos, self.gates(here.on)), next, 0.02)
        {
            mind.path.remove(0);
        }
        let corner = mind.path.first()?;
        // Slower right before it, to not miss it.
        Some(((corner.pos - here.pos) / 0.15).clamp_length_max(1.0))
    }

    fn turned(&self, person: Entity, towards: f32, speed: f32) -> f32 {
        let facing = self.entities.bodies[person].facing;
        facing + wrap(towards - facing).clamp(-speed * DT, speed * DT)
    }

    /// Goes to where something was, and looks around there.
    fn search(&self, person: Entity, seen: bool, mind: &mut Mind, input: &mut PlayerInput) {
        let tick = self.tick;
        let here = self.entities.places[person];
        let suspect = mind.suspect.filter(|place| self.entities.structures.has(place.on));
        let Some(suspect) = suspect else { return mind.change(Mood::Calm, tick) };
        let to = self.beside(person, suspect) - here.pos;
        if let Some(arrived) = mind.arrived {
            // Not all of them turn the same way.
            let side = if person.0.is_multiple_of(2) { 1.0 } else { -1.0 };
            input.aim += side * TURNING[0] * DT;
            let next = (mind.tries < TRIES).then(|| self.hideout(person, mind)).flatten();
            if seen {
                mind.arrived = None;
            } else if let Some(next) = next {
                if seconds(arrived, tick) > GLANCE {
                    (mind.suspect, mind.arrived) = (Some(next), None);
                    mind.tries += 1;
                }
            } else if seconds(arrived, tick) > LOOK_AROUND {
                mind.suspect = None;
                mind.change(Mood::Calm, tick);
            }
        } else if seen || seconds(mind.since, tick) < LISTEN {
            input.aim = self.turned(person, to.to_angle(), TURNING[1]);
        } else {
            let way = self.way(person, suspect, mind);
            let patience = GIVE_UP * (1 + mind.tries) as f32;
            match way.filter(|_| seconds(mind.news, tick) < patience) {
                Some(way) => {
                    input.movement = way * SEARCH_PACE;
                    input.aim = self.turned(person, way.to_angle(), TURNING[1]);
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
    ) {
        let tick = self.tick;
        let Some(suspect) = mind.suspect.filter(|at| self.entities.structures.has(at.on)) else {
            return mind.change(Mood::Searching, tick);
        };
        if !seen && seconds(mind.news, tick) > FOLLOW {
            let way = self.way(person, suspect, mind);
            match way.filter(|_| seconds(mind.news, tick) < GIVE_UP) {
                Some(way) => {
                    input.movement = way * CHASE_PACE;
                    input.aim = self.turned(person, way.to_angle(), TURNING[2]);
                }
                None => {
                    mind.change(Mood::Searching, tick);
                    mind.arrived = Some(tick);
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
            false => self.beside(person, suspect).extend(hold.z),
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
        let ahead = Vec2::from_angle(input.aim).extend(input.slope).normalize();
        let friend =
            |other: Entity| other != person && self.entities.minds.has(other) && self.alive(other);
        let ready = seen && mind.notice >= 1.0 && wrap(input.aim - wanted).abs() < ON_TARGET;
        // Short bursts, or one shot at a time.
        let beat = tick + u64::from(person.0) * 29;
        let ticks = |seconds: f32| (seconds * TICK_RATE as f32) as u64;
        let pull = match gun.automatic {
            true => beat % ticks(BURST[0] + BURST[1]) < ticks(BURST[0]),
            false => beat % ticks(SINGLE + gun.pause) < 4,
        };
        let blocked = ready
            && pull
            && self
                .raycast_bodies(here.on, hold, ahead, 0.0, friend)
                .is_some_and(|(at, ..)| at < distance + 1.0);
        input.fire = ready && pull && !blocked;

        let [near, far] = gun.comfort;
        let mut dice = Rng(self.seed ^ (beat / ticks(STRAFE_TIME)) ^ (u64::from(person.0) << 32));
        let aside = [-1.0, 1.0, 0.0][(dice.unit() * 3.0) as usize % 3];
        let towards = to.truncate() / distance;
        input.movement = if distance > far {
            self.way(person, suspect, mind).unwrap_or_default() * CHASE_PACE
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
        let all = (&self.entities.minds, &self.entities.places).join();
        all.filter(|(who, _)| self.alive(*who)).map(|(who, (mind, place))| (who, mind, *place))
    }
}
