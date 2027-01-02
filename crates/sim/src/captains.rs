//! Ships with a crew of NPCs. A `Captain` is no person, but what the crew of a ship agreed on: its goals, and who
//! does what about them. What people then do is in `duties.rs`, and how they steer in `autopilot.rs`.
//!
//! Goals become jobs, the more important ones first, and each job goes to whoever fits best. So ships get worse
//! at everything when people are missing or busy, and nothing here has to know why.

use std::cell::OnceCell;

use engine::{Entity, Join};
use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::{
    Body, Crew, DT, Faction, Feet, Frame, HANDS, Item, Layout, Mind, Mood, Place, Rng, Shooting,
    StationKind, TICK_RATE, Target, World, autopilot::Course, creatures, duties::Duty,
    surroundings::Surroundings,
};

/// Ticks between two looks at the goals and jobs, at different times for each ship.
const REVIEW: u64 = TICK_RATE as u64 / 2;
/// Seconds without news until nobody looks for intruders any more.
const ALARM: f32 = 30.0;
/// Seconds until someone tries again what they couldn't get to.
const GIVEN_UP: f32 = 20.0;

// How important jobs are. Only the differences matter.
/// Looking for intruders: for the first ones who do, and for all others. Not everyone leaves their station.
const REPEL: [f32; 2] = [90.0, 45.0];
const FIRST: usize = 2;
const STEER: f32 = 70.0;
const SHOOT: f32 = 60.0;
/// Repairs: for what is only scratched and for what is destroyed, and how much more for machines.
const REPAIR: [f32; 2] = [25.0, 50.0];
const MACHINE: f32 = 12.0;
/// Of all damaged things, only the worst ones are looked at.
const MOST_REPAIRS: usize = 12;
/// Going to the healing tube: for those who are hurt a bit, and badly.
const HEAL: [f32; 2] = [40.0, 80.0];
/// Nobody starts to heal who is healthier than this, 0..1, and they stay until they are as good as new.
const HURT: f32 = 0.6;
/// What each metre to walk takes away, and how many metres a deck counts for.
const WALK: f32 = 0.5;
const STAIRS: f32 = 10.0;
/// For whoever already does it, or people would swap all the time.
const STAYS: f32 = 10.0;
/// Those at stations only look for intruders if nobody else can.
const LEAVES: f32 = 5.0;

/// Crews that no player is close to move in large steps, see `duties.rs`. This is how close, in metres from the
/// hull, and how far away they have to be again. Further than players see.
const NEAR: f32 = 90.0;
const FAR: f32 = 110.0;

/// Something that a ship wants. Each goal claims what it needs, and the first one gets it. So a ship with `GoTo`
/// before `Fight` defends itself while it travels, and the other way round it hunts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Goal {
    /// Somewhere in the world. Over once it is there.
    GoTo { to: Vec2, within: f32 },
    /// From one place to the next, forever.
    Patrol { places: Vec<Vec2>, next: usize },
    /// TODO: so far it only stays close, with people at the guns who do nothing. Guns will change soon.
    Fight(Entity),
    /// TODO: so far it only stops beside it. Someone should go over and take things.
    Scavenge(Entity),
    /// Something aboard is damaged. Ships have this goal by themselves.
    Repair,
    /// There are intruders. Ships have this goal by themselves.
    Repel,
}

/// How close they get to what they fight and scavenge, in metres.
const FIGHTING: f32 = 60.0;
const BESIDE: f32 = 30.0;
/// The same for the places of a patrol.
const PASSED: f32 = 15.0;

/// What one person can do for a goal.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Job {
    /// Use a station.
    Man(Entity),
    /// Lie in this healing tube.
    Heal(Entity),
    Repair(Target),
    /// Look for the intruders.
    Repel,
}

/// Where intruders are, as far as anyone aboard knows, and the tick when they learned that.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Alarm {
    pub place: Place,
    pub news: u64,
}

/// Makes a ship do things by itself, if it has a crew with a `Duty`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Captain {
    /// What the ship is there for. The first one is the most important.
    pub orders: Vec<Goal>,
    /// The crew talks by radio, so all of them know at once.
    pub alarm: Option<Alarm>,
    /// Where whoever is at the helm should steer.
    pub course: Option<Course>,
    /// Is nobody there to see how the crew walks?
    pub is_coarse: bool,
    /// What nobody got to, and until which tick nobody tries again.
    pub(crate) given_up: Vec<(Job, u64)>,
}

impl World {
    /// A ship with so many people aboard, who follow these orders.
    pub fn add_crewed_ship(
        &mut self,
        layout: Layout,
        frame: Frame,
        faction: Faction,
        crew: usize,
        orders: Vec<Goal>,
    ) -> Entity {
        let ship = self.add_ship(layout, frame);
        self.entities.insert(ship, faction);
        self.entities.insert(ship, Captain { orders, ..Default::default() });
        let mut rng = Rng(self.seed ^ (u64::from(ship.0) << 32));
        for _ in 0..crew {
            if let Some(at) = self.somewhere_aboard(ship, &mut rng) {
                self.add_crewman(ship, Place { on: ship, deck: at.deck, pos: at.pos }, faction);
            }
        }
        ship
    }

    /// Someone who works on a ship with a `Captain`.
    pub fn add_crewman(&mut self, ship: Entity, place: Place, faction: Faction) -> Entity {
        let person = self.add_body(creatures::human(), place, 0.0);
        // The pistol is the only gun that is safe indoors.
        let inventory = [None, Some(Item::Pistol), None, None, Some(Item::Wrench)];
        let shooting = Shooting::full(&inventory);
        let (selected, carrying) = (HANDS, None);
        let crew = Crew {
            player: None,
            suit: 0,
            inventory,
            selected,
            carrying,
            shooting,
            unnoticed: false,
        };
        self.entities.insert(person, crew);
        self.entities.insert(person, faction);
        self.entities.insert(person, Mind::default());
        self.entities.insert(person, Duty::on(ship));
        person
    }

    /// Everyone who belongs to a ship, also those who are dead or somewhere else.
    pub fn crew_of(&self, ship: Entity) -> impl Iterator<Item = Entity> + '_ {
        self.entities.duties.iter().filter(move |(_, duty)| duty.ship == ship).map(|(who, _)| who)
    }

    /// What a ship wants now, the most important first: its orders, and what follows from how things are.
    pub fn goals(&self, ship: Entity) -> Vec<Goal> {
        let Some(captain) = self.entities.captains.get(ship) else { return Vec::new() };
        let repel = captain.alarm.map(|_| Goal::Repel);
        let repair = (!self.damages(ship).is_empty()).then_some(Goal::Repair);
        // TODO: whoever shoots at the ship should get a `Fight` here. That needs ships on radars, which don't
        // show them yet, as captains may only use what someone aboard could know.
        repel.into_iter().chain(captain.orders.iter().cloned()).chain(repair).collect()
    }

    /// Everything that is damaged on a ship, the worst first, and how important it is to repair it.
    fn damages(&self, ship: Entity) -> Vec<(Target, f32)> {
        let entities = &self.entities;
        let worth = |state: f32| REPAIR[1] + (REPAIR[0] - REPAIR[1]) * state;
        let (layout, walls) = (&entities.structures[ship].layout, &entities.walls[ship].0);
        let segments = layout.segments().zip(walls).enumerate();
        let segments = segments.map(|(i, ((_, segment), health))| {
            (Target::Segment(ship, i), f32::from(*health) / segment.toughness().health, 0.0)
        });
        let machines = (&entities.machines, &entities.places).join();
        let machines = machines.filter(|(_, (_, place))| place.on == ship);
        let machines =
            machines.map(|(id, (machine, _))| (Target::Machine(id), machine.state(), MACHINE));
        let damaged = segments.chain(machines).filter(|(_, state, _)| *state < 1.0);
        let mut all: Vec<_> =
            damaged.map(|(target, state, more)| (target, worth(state) + more)).collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1));
        all.truncate(MOST_REPAIRS);
        all
    }

    /// Where a goal leads, and how close is close enough. `None` if that is over or doesn't lead anywhere.
    fn destination(&self, goal: &Goal) -> Option<(Vec2, f32)> {
        let ship = |ship: &Entity| {
            let there = self.entities.frames.get(*ship).filter(|_| self.entities.ships.has(*ship));
            there.map(|frame| frame.pos.truncate())
        };
        match goal {
            Goal::GoTo { to, within } => Some((*to, *within)),
            Goal::Patrol { places, next } => Some((*places.get(*next)?, PASSED)),
            Goal::Fight(other) => Some((ship(other)?, FIGHTING)),
            Goal::Scavenge(other) => Some((ship(other)?, BESIDE)),
            Goal::Repair | Goal::Repel => None,
        }
    }

    /// Stations of a ship that its own crew could use now.
    fn free_stations(&self, ship: Entity) -> impl Iterator<Item = (Entity, StationKind)> + '_ {
        let all = (&self.entities.stations, &self.entities.places).join();
        let own = all.filter(move |(_, (_, place))| place.on == ship);
        own.filter(move |(_, (station, _))| {
            let duties = &self.entities.duties;
            station.user.is_none_or(|who| duties.get(who).is_some_and(|duty| duty.ship == ship))
        })
        .map(|(id, (station, _))| (id, station.kind))
    }

    /// Everything that could be done on a ship, and how important it is. The same job can be there several times.
    fn jobs(&self, ship: Entity, goals: &[Goal], crew: usize) -> Vec<(Job, f32)> {
        let captain = &self.entities.captains[ship];
        let mut jobs = Vec::new();
        if captain.course.is_some() {
            // One is enough, and rather the one where someone already is.
            let helms = self.free_stations(ship).filter(|(_, kind)| *kind == StationKind::Helm);
            let free = |(id, _): &(Entity, StationKind)| {
                let is_manned = |duty: &Duty| duty.job == Some(Job::Man(*id));
                !self.entities.duties.values().any(is_manned)
            };
            jobs.extend(helms.min_by_key(free).map(|(helm, _)| (Job::Man(helm), STEER)));
        }
        for goal in goals {
            match goal {
                Goal::Fight(_) => {
                    let turrets = self.free_stations(ship);
                    let turrets = turrets.filter(|(_, k)| matches!(k, StationKind::Turret(_)));
                    jobs.extend(turrets.map(|(seat, _)| (Job::Man(seat), SHOOT)));
                }
                Goal::Repair => {
                    let all = self.damages(ship).into_iter();
                    jobs.extend(all.map(|(target, worth)| (Job::Repair(target), worth)));
                }
                Goal::Repel => {
                    jobs.extend((0..crew).map(|i| (Job::Repel, REPEL[usize::from(i >= FIRST)])))
                }
                // Somebody has to steer, and that is all for now.
                Goal::GoTo { .. } | Goal::Patrol { .. } | Goal::Scavenge(_) => {}
            }
        }
        jobs.retain(|(job, _)| !captain.given_up.iter().any(|(other, _)| other == job));
        jobs
    }

    /// Where someone would have to go for a job.
    fn job_place(&self, job: Job) -> Option<Place> {
        match job {
            Job::Man(station) | Job::Heal(station) => self.entities.places.get(station).copied(),
            Job::Repair(target) => {
                let (on, deck, at) = self.whereabouts(target);
                Some(Place { on, deck, pos: at.truncate() })
            }
            Job::Repel => None,
        }
    }

    /// Who should do what. Returns everyone who can work, with their new job.
    fn assign(&self, ship: Entity, goals: &[Goal]) -> Vec<(Entity, Option<Job>)> {
        let entities = &self.entities;
        let aboard = |who: &Entity| {
            entities.places[*who].on == ship && !entities.bodies[*who].is_overboard()
        };
        let calm = |who: Entity| entities.minds.get(who).is_none_or(|m| m.mood == Mood::Calm);
        let (crew, busy): (Vec<Entity>, Vec<Entity>) =
            self.crew_of(ship).filter(|who| self.in_control(*who)).partition(|who| calm(*who));
        let (crew, away): (Vec<Entity>, Vec<Entity>) = crew.into_iter().partition(aboard);

        let mut jobs = self.jobs(ship, goals, crew.len() + busy.len());
        let mut result: Vec<(Entity, Option<Job>)> = Vec::new();
        for who in busy {
            // They already do that, so fewer others have to.
            let job = jobs.iter().position(|(job, _)| *job == Job::Repel);
            result.push((who, job.map(|i| jobs.remove(i).0)));
        }
        result.extend(away.into_iter().map(|who| (who, None)));

        let tubes: Vec<Entity> = self
            .free_stations(ship)
            .filter(|(_, kind)| *kind == StationKind::Healer)
            .map(|(tube, _)| tube)
            .filter(|tube| {
                !entities.captains[ship].given_up.iter().any(|(job, _)| *job == Job::Heal(*tube))
            })
            .collect();
        let heal = |who: Entity| {
            let health = self.health(who);
            let healing = matches!(entities.duties[who].job, Some(Job::Heal(_)));
            let needed = health < if healing { 1.0 } else { HURT };
            let worth = HEAL[1] + (HEAL[0] - HEAL[1]) * health;
            tubes.iter().filter(move |_| needed).map(move |tube| (Job::Heal(*tube), worth))
        };
        let score = |who: Entity, job: Job, worth: f32| {
            let here = entities.places[who];
            let far = self.job_place(job).map_or(0.0, |there| {
                here.pos.distance(there.pos) + STAIRS * here.deck.abs_diff(there.deck) as f32
            });
            let stays = if entities.duties[who].job == Some(job) { STAYS } else { 0.0 };
            let is_at_station = matches!(entities.duties[who].job, Some(Job::Man(_)));
            let leaves = if job == Job::Repel && is_at_station { LEAVES } else { 0.0 };
            worth - far * WALK + stays - leaves
        };
        // (score, who, job, number of the job if only one person can take it)
        let mut pairs = Vec::new();
        for (i, who) in crew.iter().enumerate() {
            let has_wrench = self.slot_of(*who, |item| item == Item::Wrench).is_some();
            for (number, (job, worth)) in jobs.iter().enumerate() {
                if has_wrench || !matches!(job, Job::Repair(_)) {
                    pairs.push((score(*who, *job, *worth), i, *job, Some(number)));
                }
            }
            pairs.extend(heal(*who).map(|(job, worth)| (score(*who, job, worth), i, job, None)));
        }
        // The best first. The order of the same ones stays, so that it is the same everywhere.
        pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut chosen: Vec<Option<Job>> = vec![None; crew.len()];
        let mut taken = vec![false; jobs.len()];
        for (_, i, job, number) in pairs {
            let is_taken = match number {
                Some(number) => taken[number],
                None => chosen.contains(&Some(job)),
            };
            if chosen[i].is_none() && !is_taken {
                chosen[i] = Some(job);
                number.into_iter().for_each(|number| taken[number] = true);
            }
        }
        result.extend(crew.into_iter().zip(chosen));
        result
    }

    /// 0..1, how healthy the worst part of someone is that is still attached. That is what tubes can heal.
    fn health(&self, person: Entity) -> f32 {
        let (plan, parts) = (&self.entities.anatomies[person], &self.entities.parts[person]);
        let all = plan.parts.iter().zip(&parts.0);
        all.filter_map(|(part, now)| Some((*now)? / part.health)).fold(1.0, f32::min)
    }

    /// Is this someone who moves in large steps, as nobody can see it?
    pub fn is_coarse(&self, person: Entity) -> bool {
        let Some(duty) = self.entities.duties.get(person) else { return false };
        self.entities.places.get(person).is_some_and(|place| place.on == duty.ship)
            && self.entities.captains.get(duty.ship).is_some_and(|captain| captain.is_coarse)
    }

    /// Could a player see what the crew does, or does something happen that should be done properly?
    /// TODO: fights between crews that no player sees could be decided by dice.
    fn needs_detail(&self, ship: Entity, captain: &Captain) -> bool {
        let entities = &self.entities;
        let reach = entities.structures[ship].layout.hull.size().length() * 0.5
            + if captain.is_coarse { NEAR } else { FAR };
        let middle = entities.frames[ship].pos.truncate();
        let close = |who: &Entity| {
            let Some(place) = entities.places.get(*who) else { return false };
            let on = entities.frames[place.on];
            place.on == ship
                || on.to_world(place.pos.extend(0.0)).truncate().distance(middle) < reach
        };
        let calm = |who: Entity| entities.minds.get(who).is_none_or(|m| m.mood == Mood::Calm);
        captain.alarm.is_some()
            || self.players.values().any(close)
            || self.crew_of(ship).any(|who| self.alive(who) && !calm(who))
    }

    /// The latest that anyone in the crew knows about intruders.
    fn raise_alarm(&self, ship: Entity, before: Option<Alarm>) -> Option<Alarm> {
        let minds = self.crew_of(ship).filter(|who| self.alive(*who));
        let minds = minds.filter_map(|who| self.entities.minds.get(who));
        let known = minds.filter(|mind| mind.mood != Mood::Calm).filter_map(|mind| {
            let place = mind.suspect.filter(|place| place.on == ship)?;
            Some(Alarm { place, news: mind.news })
        });
        let latest = known.chain(before).max_by_key(|alarm| alarm.news)?;
        let age = self.tick.saturating_sub(latest.news) as f32 * DT;
        (age < ALARM).then_some(latest)
    }
}

/// Everyone in the crew who looks for intruders learns where they are.
fn spread_alarm(world: &mut World, ship: Entity, alarm: Alarm) {
    let crew: Vec<Entity> = world.crew_of(ship).filter(|who| world.in_control(*who)).collect();
    let tick = world.tick;
    for who in crew {
        if world.entities.duties[who].job != Some(Job::Repel) {
            continue;
        }
        let Some(mind) = world.entities.minds.get_mut(who) else { continue };
        if mind.news >= alarm.news || matches!(mind.mood, Mood::Fighting(_)) {
            continue;
        }
        if mind.mood == Mood::Calm {
            mind.change(Mood::Searching, tick);
        }
        mind.learn(alarm.place, Vec2::ZERO, alarm.news);
    }
}

pub(crate) fn run(world: &mut World) {
    let tick = world.tick;
    let all: Vec<Entity> = world.entities.captains.entities().collect();
    let surroundings: OnceCell<Surroundings> = OnceCell::new();
    for ship in all {
        if !(tick + u64::from(ship.0)).is_multiple_of(REVIEW) || !world.entities.ships.has(ship) {
            continue;
        }
        let mut captain = world.entities.captains[ship].clone();
        captain.given_up.retain(|(_, until)| *until > tick);
        captain.alarm = world.raise_alarm(ship, captain.alarm);

        let (here, speed) = {
            let frame = &world.entities.frames[ship];
            (frame.pos.truncate(), frame.vel.truncate().length())
        };
        captain.orders.retain_mut(|goal| {
            let there = world.destination(goal);
            let arrived = there.is_some_and(|(to, within)| to.distance(here) <= within);
            match goal {
                Goal::GoTo { .. } => !(arrived && speed < 1.0),
                Goal::Patrol { places, next } => {
                    if arrived {
                        *next = (*next + 1) % places.len();
                    }
                    !places.is_empty()
                }
                Goal::Fight(_) | Goal::Scavenge(_) => there.is_some(),
                // They have these by themselves.
                Goal::Repair | Goal::Repel => false,
            }
        });
        let goal = captain.orders.iter().find_map(|goal| world.destination(goal));
        captain.course = match goal {
            Some((to, within)) => {
                let around = surroundings.get_or_init(|| world.surroundings());
                Some(world.plot(ship, to, within, around))
            }
            // Ships don't stop by themselves in cruise mode.
            None => (speed > 1.0).then_some(Course { to: here, within: 0.0 }),
        };
        captain.is_coarse = !world.needs_detail(ship, &captain);
        let becomes_coarse = captain.is_coarse && !world.entities.captains[ship].is_coarse;
        let alarm = captain.alarm;
        if world.entities.captains[ship] != captain {
            world.entities.captains[ship] = captain;
        }

        let goals = world.goals(ship);
        for (who, job) in world.assign(ship, &goals) {
            if world.entities.duties[who].job != job {
                world.leave_station(who);
                world.entities.duties[who] = Duty { job, ..Duty::on(ship) };
            }
        }
        if let Some(alarm) = alarm {
            spread_alarm(world, ship, alarm);
        }
        if becomes_coarse {
            let crew: Vec<Entity> = world.crew_of(ship).collect();
            for who in crew {
                if let Some(Feet(feet)) = world.entities.feet.get_mut(who) {
                    feet.fill(None);
                }
                if let Some(Body { cycle, .. }) = world.entities.bodies.get_mut(who) {
                    *cycle = None;
                }
            }
        }
    }
}

impl World {
    /// Does someone in a crew have to stay where they are, even if they hear something?
    pub(crate) fn stays_at_station(&self, person: Entity) -> bool {
        let job = self.entities.duties.get(person).and_then(|duty| duty.job);
        let calm = self.entities.minds.get(person).is_some_and(|mind| mind.mood == Mood::Calm);
        calm && matches!(job, Some(Job::Man(_)))
    }

    /// Tells the whole crew about an intruder.
    pub(crate) fn report(&mut self, person: Entity, place: Place) {
        let Some(ship) = self.entities.duties.get(person).map(|duty| duty.ship) else { return };
        let news = self.tick;
        if let Some(captain) = self.entities.captains.get_mut(ship).filter(|_| place.on == ship) {
            captain.alarm = Some(Alarm { place, news });
        }
    }

    /// Nobody tries this for a while.
    pub(crate) fn give_up(&mut self, ship: Entity, job: Job) {
        let until = self.tick + (GIVEN_UP * TICK_RATE as f32) as u64;
        if let Some(captain) = self.entities.captains.get_mut(ship) {
            captain.given_up.push((job, until));
        }
    }
}
