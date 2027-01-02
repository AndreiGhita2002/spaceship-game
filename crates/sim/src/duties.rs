//! What the crew of NPC ships does about the job that their `Captain` gave them. They walk to it, use stations and
//! swing wrenches in the same way as players. Seeing or hearing an enemy comes first: then `minds.rs` takes over.
//!
//! Nobody has to see how they walk when no player is close (`Captain::is_coarse`). Then they move twice a second
//! along the same route, as far as they would have got by then, without taking any steps. So they arrive at the same
//! time, and can go on normally from any place. What they do once they are there never changes.

use std::collections::BTreeMap;

use engine::Entity;
use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::{
    Captain, DT, HANDS, Item, Job, Mood, Place, PlayerInput, Rng, Route, StationKind, TICK_RATE,
    World, guns,
    input::Event,
    systems::{self, Controls},
    ways::{Otherwise, Ways},
};

/// How close is close enough, in metres.
const THERE: f32 = 0.25;
/// The same for repairs, as wrenches may only just reach.
const IN_REACH: f32 = 0.04;
/// Ticks between two moves of those whom nobody sees. `World::way` only plans at every third tick.
const LEAP: u64 = 30;
/// Compared to how fast their body can go: to do something, and without anything to do.
const WORKING: f32 = 0.7;
const STROLLING: f32 = 0.35;
/// Seconds between strolls.
const REST: [f32; 2] = [4.0, 14.0];
/// How fast they turn, in radians per second.
const TURNING: f32 = 7.0;

/// Makes someone part of the crew of a ship with a `Captain`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Duty {
    pub ship: Entity,
    /// Without one, they walk around.
    pub job: Option<Job>,
    /// Where they are going. `None` until they thought about it.
    pub spot: Option<Place>,
    pub route: Route,
    pub rests_until: u64,
}

impl Duty {
    pub(crate) fn on(ship: Entity) -> Self {
        Self { ship, job: None, spot: None, route: Route::default(), rests_until: 0 }
    }
}

impl World {
    /// The first slot of someone with an item like this.
    pub(crate) fn slot_of(&self, person: Entity, wanted: impl Fn(Item) -> bool) -> Option<usize> {
        let inventory = &self.entities.crews.get(person)?.inventory;
        inventory.iter().position(|item| item.is_some_and(&wanted))
    }

    pub(crate) fn leave_station(&mut self, person: Entity) {
        for station in self.entities.stations.values_mut() {
            station.user.take_if(|user| *user == person);
        }
    }

    /// Where to stand for the job of someone.
    fn choose_spot(&self, person: Entity, duty: &Duty) -> Option<Place> {
        let ship = duty.ship;
        match duty.job {
            Some(Job::Man(station) | Job::Heal(station)) => {
                self.entities.places.get(station).copied()
            }
            Some(Job::Repair(target)) => {
                // Inside, as they never climb. Wrenches reach through walls.
                let (on, deck, _) = self.whereabouts(target);
                let (structure, shape) = (&self.entities.structures[on], self.shape(target));
                let gates = self.gates(on);
                let polygons = structure.nav.polygons.iter().filter(|polygon| {
                    polygon.deck == deck
                        && gates.lets_into(polygon)
                        && structure.layout.covers(polygon.middle())
                });
                let spots = polygons.map(|polygon| polygon.closest(shape.middle));
                let pos = spots.min_by(|a, b| shape.distance(*a).total_cmp(&shape.distance(*b)))?;
                Some(Place { on, deck, pos })
            }
            // They wait for news.
            Some(Job::Repel) | None => {
                let mut rng = Rng(self.seed ^ self.tick ^ (u64::from(person.0) << 32));
                let at = self.somewhere_aboard(ship, &mut rng)?;
                Some(Place { on: ship, deck: at.deck, pos: at.pos })
            }
        }
    }
}

pub(crate) fn run(
    world: &mut World,
    speeds: &BTreeMap<Entity, Vec2>,
    ways: &Ways,
    controls: &mut Controls,
) -> Vec<Event> {
    let mut events = Vec::new();
    let all: Vec<Entity> = world.entities.duties.entities().collect();
    for person in all {
        let mut duty = world.entities.duties[person].clone();
        let calm = world.entities.minds.get(person).is_none_or(|mind| mind.mood == Mood::Calm);
        // Without the ship they have nowhere to go.
        if !world.in_control(person) || !world.entities.ships.has(duty.ship) {
            continue;
        }
        if calm {
            let vel = speeds.get(&person).copied().unwrap_or_default();
            events.extend(work(world, person, &mut duty, vel, ways, controls));
        } else {
            (duty.spot, duty.route) = (None, Route::default());
        }
        if world.entities.duties[person] != duty {
            world.entities.duties[person] = duty;
        }
    }
    events
}

fn work(
    world: &mut World,
    person: Entity,
    duty: &mut Duty,
    vel: Vec2,
    ways: &Ways,
    controls: &mut Controls,
) -> Vec<Event> {
    if let Some(station) = world.station_used_by(person) {
        let input = at_station(world, duty.ship, station.1);
        return Vec::from_iter(systems::operate(world, person, station, &input, controls));
    }
    let tick = world.tick;
    if tick < duty.rests_until {
        return Vec::new();
    }
    if duty.spot.is_none_or(|spot| !world.entities.structures.has(spot.on)) {
        duty.spot = world.choose_spot(person, duty);
        duty.route = Route::default();
    }
    let Some(spot) = duty.spot else {
        fail(world, duty);
        return Vec::new();
    };
    let there = if matches!(duty.job, Some(Job::Repair(_))) { IN_REACH } else { THERE };
    if world.is_near(world.entities.places[person], spot, there) {
        return arrive(world, person, duty);
    }

    let pace = if duty.job.is_some() { WORKING } else { STROLLING };
    let coarse = world.is_coarse(person);
    if coarse && !(tick + u64::from(person.0)).is_multiple_of(LEAP) {
        return Vec::new();
    }
    let way = world.way(person, spot, &mut duty.route, pace, Otherwise::Stroll, ways);
    if duty.route.falls_short() {
        fail(world, duty);
        return Vec::new();
    }
    if coarse {
        let from = world.entities.places[person];
        let to = world.leap(person, &mut duty.route, pace, LEAP as f32 * DT);
        world.entities.places[person] = to;
        if let Some(dir) = (to.pos - from.pos).try_normalize() {
            let body = &mut world.entities.bodies[person];
            (body.facing, body.hips) = (dir.to_angle(), dir.to_angle());
        }
        return Vec::new();
    }
    let way = way.unwrap_or_default();
    let facing = &mut world.entities.bodies[person].facing;
    if way != Vec2::ZERO {
        let turn = Vec2::from_angle(*facing).angle_to(way);
        *facing += turn.clamp(-TURNING * DT, TURNING * DT);
    }
    let input = PlayerInput { movement: way * pace, aim: *facing, ..Default::default() };
    systems::walk(world, person, &input, vel, true);
    // With empty hands.
    let input = PlayerInput { slot: Some(HANDS), ..input };
    systems::handle_items(world, person, &input)
}

/// They can't get there, or it doesn't work from there.
fn fail(world: &mut World, duty: &mut Duty) {
    // Those who look for intruders only went for a walk.
    if let Some(job) = duty.job.filter(|job| *job != Job::Repel) {
        world.give_up(duty.ship, job);
    }
    let rests_until = world.tick + u64::from(TICK_RATE);
    *duty = Duty { rests_until, ..Duty::on(duty.ship) };
}

/// They are where they wanted to go.
fn arrive(world: &mut World, person: Entity, duty: &mut Duty) -> Vec<Event> {
    match duty.job {
        Some(Job::Man(station) | Job::Heal(station)) => {
            if world.may_use(person, station)
                && let Some(station) = world.entities.stations.get_mut(station)
            {
                // Otherwise they wait until it is free, or for another job.
                station.user.get_or_insert(person);
            }
            Vec::new()
        }
        Some(Job::Repair(target)) => {
            if world.state(target) >= 1.0 {
                *duty = Duty::on(duty.ship);
                return Vec::new();
            }
            let at = world.shape(target).middle;
            let here = world.entities.places[person].pos;
            world.entities.bodies[person].facing = (at - here).to_angle();
            let slot = world.slot_of(person, |item| item == Item::Wrench);
            let input = PlayerInput { slot, ..Default::default() };
            let mut events = systems::handle_items(world, person, &input);
            match guns::mend(world, person, at) {
                Ok(event) => events.extend(event),
                Err(guns::OutOfReach) => fail(world, duty),
            }
            events
        }
        Some(Job::Repel) | None => {
            let mut rng = Rng(world.seed ^ world.tick ^ (u64::from(person.0) << 32));
            duty.rests_until = world.tick + (rng.range(REST[0], REST[1]) / DT) as u64;
            (duty.spot, duty.route) = (None, Route::default());
            Vec::new()
        }
    }
}

/// What someone does at a station. New ones need something here to be of any use to NPCs.
fn at_station(world: &World, ship: Entity, kind: StationKind) -> PlayerInput {
    let course = world.entities.captains.get(ship).and_then(|Captain { course, .. }| *course);
    match kind {
        StationKind::Helm => course.map(|to| world.steer(ship, to)).unwrap_or_default(),
        // TODO: aim and shoot at what the ship fights, once the guns of ships are finished. They keep the barrel
        // where it is, and never shoot.
        StationKind::Turret(number) => {
            let aim = world.turret(ship, number).map(|turret| world.turret_aim(turret));
            PlayerInput { aim: aim.unwrap_or_default(), ..Default::default() }
        }
        // Lying in it is enough.
        StationKind::Healer => PlayerInput::default(),
        // Nobody gets a job there yet. The radar and the printer work by themselves.
        StationKind::Radar | StationKind::Printer | StationKind::Locker => PlayerInput::default(),
    }
}
