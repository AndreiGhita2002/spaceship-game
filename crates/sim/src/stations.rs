//! Stations besides the helm and the radar: turrets, the healing tube, the clone printer and lockers.
//! Also the air on ships, which life support makes. All numbers are placeholders.

use std::f32::consts::FRAC_PI_2;

use engine::{Entity, Join, PlayerId};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::{
    Bullet, Condition, DT, Debris, DoorKind, Frame, HANDS, INVENTORY_SLOTS, Item, Layout,
    MachineKind, Place, PlayerInput, RadarMode, Sight, TICK_RATE, World, input::Event,
    surroundings::Surroundings,
};

/// Turrets are mounted this high above the floor of their deck, in metres. Shells have to pass over
/// the machines on the hull.
pub const TURRET_HEIGHT: f32 = 1.25;
/// From the middle of a turret to where shells come out, in metres.
pub const TURRET_BARREL: f32 = 1.1;
/// How far turrets turn to each side, and how fast, in radians. They can't hit their own hull.
const TURRET_ARC: f32 = 1.3;
const TURRET_TURNING: f32 = 1.6;
/// How much longer damaged turrets need between shots, at worst.
const TURRET_SLOWEST: f32 = 3.0;

/// Seconds for the healing tube to bring back a part that has almost no health left.
const HEAL_TIME: f32 = 20.0;
/// How close to the middle of the tube someone has to be, in metres, and how fast they get there.
const IN_TUBE: f32 = 0.15;
const STEP_IN: f32 = 2.0;

/// Seconds to print someone.
const PRINT_TIME: f32 = 10.0;
/// Of players, and the same number of NPCs. When there are more, the oldest disappear.
const MAX_CORPSES: usize = 8;

/// How much of a ship's air life support makes each second, how much is lost through each hole when
/// there is none outside, and how much each person breathes.
const AIR_SUPPLY: f32 = 1.0 / 40.0;
const AIR_LEAK: f32 = 1.0 / 60.0;
const AIR_BREATHED: f32 = 1.0 / 900.0;
/// Holes in walls that are damaged, but not gone, compared to those that are.
const SMALL_HOLE: f32 = 0.3;
/// People get slower when there is less air than this, down to `BREATHLESS` of their speed. It
/// never kills, and never stops anyone from repairing things.
const THIN_AIR: f32 = 0.3;
const BREATHLESS: f32 = 0.5;

/// On the hull, together with a `Machine`. It looks to the left of the `along` of its shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Turret {
    /// How far it is turned to the left from looking straight outwards, in radians.
    pub turn: f32,
    /// First tick at which it can shoot again.
    pub(crate) ready_at: u64,
}

/// Who gets a new body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Printed {
    Player(PlayerId),
    /// An NPC in the crew of the ship, by their old body.
    Crew(Entity),
}

/// Prints new bodies for dead players and the crew of NPC ships, one after the other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Printer {
    /// Who is next, and how far it is, 0..1.
    pub printing: Option<(Printed, f32)>,
}

/// Keeps items, with the shots that are left in them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Locker {
    pub items: [Option<(Item, u8)>; INVENTORY_SLOTS],
}

impl World {
    /// The turret that a gunner's seat on a ship belongs to.
    pub fn turret(&self, ship: Entity, number: u8) -> Option<Entity> {
        let entities = &self.entities;
        let mut turrets = (&entities.turrets, &entities.machines, &entities.places).join();
        turrets
            .find(|(_, (_, machine, place))| {
                place.on == ship && machine.kind == MachineKind::Turret(number)
            })
            .map(|(entity, _)| entity)
    }

    /// Which way a turret points, relative to its ship.
    pub fn turret_aim(&self, turret: Entity) -> f32 {
        let outwards = self.entities.machines[turret].shape.along.to_angle() + FRAC_PI_2;
        outwards + self.entities.turrets[turret].turn
    }

    /// How fast someone can be with the air there is, 0..1.
    pub(crate) fn breath(&self, person: Entity) -> f32 {
        let entities = &self.entities;
        let on = entities.places.get(person).and_then(|place| entities.ships.get(place.on));
        let Some(ship) =
            on.filter(|_| !entities.bodies[person].is_overboard() && !self.is_outside_ship(person))
        else {
            return 1.0;
        };
        BREATHLESS + (1.0 - BREATHLESS) * (ship.air / THIN_AIR).clamp(0.0, 1.0)
    }

    /// How far the new body of a dead player is, 0..1, if one is being printed.
    pub fn printed(&self, player: PlayerId) -> Option<f32> {
        let mut jobs = self.entities.printers.values().filter_map(|printer| printer.printing);
        jobs.find(|(who, _)| *who == Printed::Player(player)).map(|(_, progress)| progress)
    }
}

/// Turns towards what the gunner points at, and shoots while the trigger is held.
pub(crate) fn turret(
    world: &mut World,
    gunner: Entity,
    ship: Entity,
    number: u8,
    input: &PlayerInput,
) -> Option<Event> {
    let entity = world.turret(ship, number)?;
    let place = world.entities.places[entity];
    let machine = world.entities.machines[entity];
    let state = machine.state();
    if Condition::of(state) == Condition::Destroyed {
        return None;
    }
    let height = Layout::deck_z(place.deck) + TURRET_HEIGHT;
    // The turret isn't where the gunner sits, so the same point is in another direction.
    let goal = input.sight.and_then(|sight| point_at(sight, height));
    let goal = goal.and_then(|goal| (goal - place.pos).try_normalize());
    let goal = goal.unwrap_or(Vec2::from_angle(input.aim));
    let goal = machine.shape.along.perp().angle_to(goal).clamp(-TURRET_ARC, TURRET_ARC);
    let most = TURRET_TURNING * DT;
    let tick = world.tick;
    let turret = &mut world.entities.turrets[entity];
    turret.turn += (goal - turret.turn).clamp(-most, most);

    let item = Item::Turret;
    let gun = item.gun()?;
    if !input.fire || tick < turret.ready_at {
        return None;
    }
    let pause = gun.pause * (TURRET_SLOWEST + (1.0 - TURRET_SLOWEST) * state);
    turret.ready_at = tick + (pause * TICK_RATE as f32).round() as u64;
    let dir = Vec2::from_angle(world.turret_aim(entity)).extend(0.0);
    let from = place.pos.extend(height) + dir * TURRET_BARREL;
    let (on, deck) = (place.on, place.deck);
    let bullet = world.entities.spawn();
    let vel = dir * gun.speed;
    world
        .entities
        .insert(bullet, Bullet { shooter: gunner, gun: item, on, deck, from, vel, since: tick });
    Some(Event::Shot { shooter: gunner, gun: item, on, deck, from, dir })
}

/// They look where the barrels point, so gunners control both at once. Destroyed turrets see nothing.
pub(crate) fn turret_radars(world: &mut World, surroundings: &Surroundings, debris: &[Debris]) {
    let all: Vec<Entity> = world.entities.turrets.entities().collect();
    for turret in all {
        let works = world.entities.machines[turret].state() > 0.0;
        let (aim, place) = (world.turret_aim(turret), world.entities.places[turret]);
        let frame = world.entities.frames[place.on];
        let frame = Frame { pos: frame.to_world(place.pos.extend(0.0)), ..frame };
        let Some(radar) = world.entities.radars.get_mut(turret) else { continue };
        radar.mode = if works { RadarMode::Directed } else { RadarMode::Off };
        radar.aim = aim;
        radar.step(world.tick, &frame, surroundings, debris);
    }
}

/// Where someone who looks down points at, at some height.
fn point_at(sight: Sight, height: f32) -> Option<Vec2> {
    let Sight { from, dir } = sight;
    let distance = (height - from.z) / dir.z;
    let at: Vec3 = from + dir * distance;
    (dir.z < 0.0 && distance > 0.0 && at.is_finite()).then_some(at.truncate())
}

/// Which way someone still has to go to stand in the tube, or `None` if they are there.
pub(crate) fn step_in(person: Place, tube: Place) -> Option<Vec2> {
    let way = tube.pos - person.pos;
    // Seats are used through ramps and gaps, but this one has to be entered.
    let same = person.on == tube.on && person.deck == tube.deck;
    (!same || way.length() > IN_TUBE).then(|| match same {
        true => way.clamp_length_max(STEP_IN * DT),
        false => Vec2::ZERO,
    })
}

/// Only what is still attached: lost parts have to be put back on.
pub(crate) fn heal(world: &mut World, person: Entity) {
    let plan = world.entities.anatomies[person].clone();
    let parts = &world.entities.parts[person].0;
    let hurt = |(health, part): (&Option<f32>, &crate::PartPlan)| {
        health.is_some_and(|health| health < part.health)
    };
    if !parts.iter().zip(&plan.parts).any(hurt) {
        return;
    }
    for (health, part) in world.entities.parts[person].0.iter_mut().zip(&plan.parts) {
        if let Some(health) = health {
            *health = (*health + part.health * DT / HEAL_TIME).min(part.health);
        }
    }
}

/// Swaps what someone has in a slot with what the locker has in the same one.
pub(crate) fn swap(world: &mut World, person: Entity, locker: Entity, slot: usize) {
    let (Some(crew), Some(locker)) =
        (world.entities.crews.get_mut(person), world.entities.lockers.get_mut(locker))
    else {
        return;
    };
    if slot == HANDS || slot >= INVENTORY_SLOTS {
        return;
    }
    let loaded = &mut crew.shooting.loaded[slot];
    let theirs = crew.inventory[slot].map(|item| (item, *loaded));
    let kept = std::mem::replace(&mut locker.items[slot], theirs);
    crew.inventory[slot] = kept.map(|(item, _)| item);
    *loaded = kept.map_or(0, |(_, loaded)| loaded);
    crew.shooting.reloading = None;
}

impl World {
    /// Can this printer make a new body for someone: are they dead, and do they belong to the ship?
    fn is_printable(&self, who: Printed, ship: Entity) -> bool {
        match who {
            Printed::Player(player) => self
                .player(player)
                .is_some_and(|person| !self.alive(person) && self.is_at_home(person, ship)),
            Printed::Crew(person) => {
                let duty = self.entities.duties.get(person);
                duty.is_some_and(|duty| duty.ship == ship) && !self.alive(person)
            }
        }
    }
}

/// The dead get new bodies, if their ship has a printer. The old ones stay where they are.
pub(crate) fn printers(world: &mut World) {
    let all: Vec<Entity> = world.entities.printers.entities().collect();
    for entity in all {
        let before = world.entities.printers[entity].printing;
        let ship = world.entities.places[entity].on;
        // They may have left, or started again without this.
        let job = before.filter(|(who, _)| world.is_printable(*who, ship)).or_else(|| {
            let players = world.players.keys().map(|player| Printed::Player(*player));
            let mut waiting = players.chain(world.crew_of(ship).map(Printed::Crew));
            let is_next = |who: &Printed| {
                let mut jobs = world.entities.printers.values().filter_map(|other| other.printing);
                world.is_printable(*who, ship) && !jobs.any(|(other, _)| other == *who)
            };
            waiting.find(is_next).map(|who| (who, 0.0))
        });
        let job = job.map(|(who, progress)| (who, progress + DT / PRINT_TIME));
        let done = job.filter(|(_, progress)| *progress >= 1.0);
        let printing = job.filter(|_| done.is_none());
        if printing != before {
            world.entities.printers[entity].printing = printing;
        }
        let place = world.entities.places[entity];
        match done {
            Some((Printed::Player(player), _)) => print(world, player, place),
            Some((Printed::Crew(person), _)) => print_crew(world, person, place),
            None => {}
        }
    }
}

fn print(world: &mut World, player: PlayerId, place: Place) {
    let Some(old) = world.player(player) else { return };
    let suit = world.entities.crews[old].suit;
    world.drop_carried(old);
    world.add_crew(player, place, suit);
    // Nothing is left of those who fell into the abyss.
    if world.entities.bodies[old].is_lost() {
        world.entities.despawn(old);
    }
    let current: Vec<Entity> = world.players.values().copied().collect();
    // Others have crews too, like guards.
    let bodies = world.entities.crews.iter().filter(|(_, crew)| crew.player.is_some());
    let corpses: Vec<Entity> =
        bodies.map(|(person, _)| person).filter(|person| !current.contains(person)).collect();
    clear(world, &corpses);
}

/// The same for someone in the crew of an NPC ship.
fn print_crew(world: &mut World, old: Entity, place: Place) {
    let entities = &mut world.entities;
    let (Some(duty), Some(faction)) = (entities.duties.remove(old), entities.factions.get(old))
    else {
        return;
    };
    let (faction, suit) = (*faction, entities.crews.get(old).map_or(0, |crew| crew.suit));
    entities.minds.remove(old);
    world.drop_carried(old);
    let new = world.add_crewman(duty.ship, place, faction);
    world.entities.crews[new].suit = suit;
    if world.entities.bodies[old].is_lost() {
        world.entities.despawn(old);
    }
    // Nobody else has neither a player nor a mind.
    let entities = &world.entities;
    let bodies = entities.crews.iter().filter(|(who, crew)| {
        crew.player.is_none() && !entities.minds.has(*who) && !entities.duties.has(*who)
    });
    let corpses: Vec<Entity> =
        bodies.map(|(who, _)| who).filter(|who| !world.alive(*who)).collect();
    clear(world, &corpses);
}

/// Only the latest ones stay.
fn clear(world: &mut World, corpses: &[Entity]) {
    for corpse in corpses.iter().take(corpses.len().saturating_sub(MAX_CORPSES)) {
        world.entities.despawn(*corpse);
    }
}

/// Life support fills ships with air, and it gets out through holes if there is none outside.
pub(crate) fn air(world: &mut World) {
    let ships: Vec<Entity> = world.entities.ships.entities().collect();
    for ship in ships {
        let mut change = world.working(ship, MachineKind::LifeSupport) * AIR_SUPPLY;
        let entities = &world.entities;
        if world.biome.rules().breathable {
            // It comes in by itself.
            change += AIR_SUPPLY;
        } else {
            let layout = &entities.structures[ship].layout;
            let walls = layout.segments().zip(entities.walls[ship].conditions(layout));
            let holes =
                walls.filter(|((_, segment), _)| segment.hull).map(
                    |(_, condition)| match condition {
                        Condition::Whole => 0.0,
                        Condition::Damaged => SMALL_HOLE,
                        Condition::Destroyed => 1.0,
                    },
                );
            let doors = (&entities.doors, &entities.places).join();
            let open = doors.filter(|(_, (door, place))| {
                place.on == ship && door.open > 0.0 && matches!(door.kind, DoorKind::Hatch(_))
            });
            change -= (holes.sum::<f32>() + open.count() as f32) * AIR_LEAK;
        }
        let aboard = (&entities.bodies, &entities.places).join();
        let aboard = aboard.filter(|(who, (body, place))| {
            place.on == ship && !body.is_overboard() && world.alive(*who)
        });
        change -= aboard.count() as f32 * AIR_BREATHED;
        let air = &mut world.entities.ships[ship].air;
        *air = (*air + change * DT).clamp(0.0, 1.0);
    }
}
