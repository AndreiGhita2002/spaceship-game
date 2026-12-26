//! What happens in a tick. Each system goes over the entities that have the components it needs.

use std::collections::BTreeMap;

use engine::{Entity, Join, PlayerId};
use glam::Vec2;

use crate::{
    DT, Debris, FlightMode, INVENTORY_SLOTS, Item, Place, RadarMode, SlotChange, StationKind,
    Usable, World,
    geom::ray_circle,
    input::{Event, PlayerInput},
    ship::Hull,
    surroundings::Surroundings,
};

const WALK_SPEED: f32 = 4.0;
const NOCLIP_SPEEDUP: f32 = 2.5;
const NPC_SPEED: f32 = 1.5;
const GUN_DAMAGE: f32 = 20.0;
const GUN_RANGE: f32 = 60.0;
const GUN_COOLDOWN_TICKS: u64 = 12;
/// Seconds for a hatch to open or close.
const HATCH_TIME: f32 = 1.2;

/// What the pilots want, for each ship with one.
type Controls = BTreeMap<Entity, Vec2>;

pub(crate) fn run(world: &mut World, inputs: &BTreeMap<PlayerId, PlayerInput>) -> Vec<Event> {
    let mut events = Vec::new();
    free_stations(world);
    let controls = players(world, inputs, &mut events);
    npcs(world);
    hatches(world);
    let surroundings = world.surroundings();
    ships(world, &controls, &surroundings, &mut events);
    debris(world, &surroundings, &mut events);
    radars(world, &surroundings);
    world.tick += 1;
    events
}

/// The dead let go of their controls.
fn free_stations(world: &mut World) {
    let healths = &world.entities.healths;
    for station in world.entities.stations.values_mut() {
        station.user.take_if(|user| healths.get(*user).is_none_or(|health| !health.alive()));
    }
}

fn players(
    world: &mut World,
    inputs: &BTreeMap<PlayerId, PlayerInput>,
    events: &mut Vec<Event>,
) -> Controls {
    let mut controls = Controls::new();
    for (player, person) in world.players.clone() {
        let Some(input) = inputs.get(&player).map(|input| input.sanitised()) else { continue };
        if !world.entities.healths[person].alive() {
            continue;
        }
        if let Some(biome) = input.biome {
            world.change_biome(biome);
        }
        if input.interact {
            interact(world, person);
        }
        world.entities.bodies[person].facing = input.aim;
        if let Some((station, kind)) = world.station_used_by(person) {
            // Hands are busy, so no walking or shooting.
            let ship = world.entities.places[station].on;
            operate(world, ship, kind, &input, &mut controls);
            continue;
        }
        walk(world, person, &input);
        events.extend(handle_items(world, person, &input));
    }
    controls
}

fn interact(world: &mut World, person: Entity) {
    if let Some((station, _)) = world.station_used_by(person) {
        world.entities.stations[station].user = None;
        return;
    }
    match world.in_reach(person) {
        Some((entity, Usable::Station(_))) => {
            world.entities.stations[entity].user.get_or_insert(person);
        }
        Some((entity, Usable::Hatch)) => {
            let door = &mut world.entities.doors[entity];
            door.opening = !door.opening;
        }
        None => {}
    }
}

fn operate(
    world: &mut World,
    ship: Entity,
    kind: StationKind,
    input: &PlayerInput,
    controls: &mut Controls,
) {
    let mode = input.slot.and_then(SlotChange::number);
    match kind {
        StationKind::Helm => {
            controls.insert(ship, input.movement.clamp(Vec2::NEG_ONE, Vec2::ONE));
            let Some(ship) = world.entities.ships.get_mut(ship) else { return };
            match mode {
                Some(0) => ship.mode = FlightMode::Fine,
                Some(1) => ship.mode = FlightMode::Cruise,
                _ => {}
            }
        }
        StationKind::Radar => {
            let Some(radar) = world.entities.radars.get_mut(ship) else { return };
            radar.aim = input.aim;
            match mode {
                Some(0) => radar.mode = RadarMode::Auto,
                Some(1) => radar.mode = RadarMode::Manual,
                Some(2) => radar.mode = RadarMode::Off,
                _ => {}
            }
        }
    }
}

fn walk(world: &mut World, person: Entity, input: &PlayerInput) {
    let from = world.entities.places[person];
    let step = input.movement.clamp_length_max(1.0) * WALK_SPEED * DT;
    if input.noclip {
        let step = step * NOCLIP_SPEEDUP;
        let mut to = Place { pos: from.pos + step, ..from };
        // Stairs and stepping onto other things still work.
        let walked = world.walk(from, step);
        if walked.on != from.on {
            to = walked;
        } else if walked.pos.distance(to.pos) < 1e-3 {
            to.deck = walked.deck;
        }
        move_to(world, person, to);
    } else {
        move_to(world, person, world.walk(from, step));
    }
}

/// Also turns people who step into another frame, so that they keep facing the same way.
fn move_to(world: &mut World, person: Entity, to: Place) {
    let from = std::mem::replace(&mut world.entities.places[person], to);
    if from.on != to.on {
        let frames = &world.entities.frames;
        world.entities.bodies[person].facing += frames[from.on].heading - frames[to.on].heading;
    }
}

fn handle_items(world: &mut World, person: Entity, input: &PlayerInput) -> Option<Event> {
    let crew = world.entities.crews.get_mut(person)?;
    match input.slot {
        Some(SlotChange::Select(slot)) if slot < INVENTORY_SLOTS => crew.selected = Some(slot),
        Some(SlotChange::Deselect) => crew.selected = None,
        _ => {}
    }
    let can_fire = crew.held() == Some(Item::Gun) && world.tick >= crew.gun_ready_at;
    if !input.fire || !can_fire {
        return None;
    }
    crew.gun_ready_at = world.tick + GUN_COOLDOWN_TICKS;
    Some(shoot(world, person))
}

fn shoot(world: &mut World, shooter: Entity) -> Event {
    let place = world.entities.places[shooter];
    let (on, from) = (place.on, place.pos);
    let dir = Vec2::from_angle(world.entities.bodies[shooter].facing);
    let base = world.entities.frames[on];
    let wall = world.level(place, &base).raycast(from, dir, GUN_RANGE, |k| k.blocks_shots());

    let target = (&world.entities.bodies, &world.entities.places, &world.entities.healths)
        .join()
        .filter(|(target, (_, at, health))| {
            *target != shooter && health.alive() && world.same_level(place, **at)
        })
        .filter_map(|(target, (body, at, _))| {
            let pos = base.to_local(world.entities.frames[at.on].to_world(at.pos.extend(0.0)));
            Some((ray_circle(from, dir, pos.truncate(), body.radius)?, target))
        })
        .filter(|(distance, _)| *distance < wall)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, target)) = target {
        let health = &mut world.entities.healths[target];
        health.now = (health.now - GUN_DAMAGE).max(0.0);
    }
    let reach = target.map_or(wall, |(distance, _)| distance);
    let hit = target.map(|(_, target)| target);
    Event::Shot { shooter, on, deck: place.deck, from, to: from + dir * reach, hit }
}

fn npcs(world: &mut World) {
    let all: Vec<Entity> = world.entities.npcs.entities().collect();
    for entity in all {
        if !world.entities.healths[entity].alive() {
            continue;
        }
        let here = world.entities.places[entity];
        let mut npc = world.entities.npcs[entity].clone();
        if npc.path.is_empty() {
            let nav = &world.entities.structures[here.on].nav;
            let goal = npc.patrol[npc.target];
            npc.path = nav.path(here.point(), goal, world.gates(here.on)).unwrap_or_default();
        }
        let Some(corner) = npc.path.first().copied() else { continue };
        let to_corner = corner.pos - here.pos;
        let stride = NPC_SPEED * DT;
        if to_corner.length() > stride {
            world.entities.bodies[entity].facing = to_corner.to_angle();
            let to = world.walk(here, to_corner.normalize() * stride);
            move_to(world, entity, to);
        } else {
            npc.path.remove(0);
            if npc.path.is_empty() {
                npc.target = 1 - npc.target;
            }
            world.entities.places[entity] = here.at(corner);
        }
        world.entities.npcs[entity] = npc;
    }
}

fn hatches(world: &mut World) {
    let all: Vec<Entity> = world.entities.doors.entities().collect();
    for entity in all {
        let blocked = world.is_blocked(entity);
        let door = &mut world.entities.doors[entity];
        let step = DT / HATCH_TIME;
        door.open = match door.opening || (blocked && door.lets_through()) {
            true => (door.open + step).min(1.0),
            false => (door.open - step).max(0.0),
        };
    }
}

fn ships(
    world: &mut World,
    controls: &Controls,
    surroundings: &Surroundings,
    events: &mut Vec<Event>,
) {
    let entities = &mut world.entities;
    for (id, (ship, frame, structure)) in
        (&mut entities.ships, &mut entities.frames, &entities.structures).join()
    {
        let mut hull = Hull { ship, frame, rect: structure.layout.hull };
        hull.step(controls.get(&id).copied().unwrap_or_default());
        hull.frame.step();
        let mut hits = Vec::new();
        hits.extend(surroundings.columns.iter().filter_map(|column| hull.collide(column)));
        hits.extend(surroundings.wall.and_then(|wall| hull.collide_wall(wall)));
        hits.extend(surroundings.slabs.iter().filter_map(|slab| hull.collide_slab(slab)));
        events.extend(hits.into_iter().map(|(pos, severity)| Event::Impact {
            ship: id,
            pos,
            severity,
        }));
    }
}

fn debris(world: &mut World, surroundings: &Surroundings, events: &mut Vec<Event>) {
    let entities = &mut world.entities;
    // It stays around the first ship.
    let Some(middle) = entities.ships.entities().next().map(|ship| entities.frames[ship].pos)
    else {
        return;
    };
    for debris in entities.debris.values_mut() {
        debris.step(middle.truncate(), surroundings);
        for (id, (ship, frame, structure)) in
            (&mut entities.ships, &mut entities.frames, &entities.structures).join()
        {
            let mut hull = Hull { ship, frame, rect: structure.layout.hull };
            if let Some((pos, severity)) = hull.hit_debris(debris) {
                events.push(Event::Impact { ship: id, pos, severity });
            }
        }
    }
}

fn radars(world: &mut World, surroundings: &Surroundings) {
    let entities = &mut world.entities;
    let debris: Vec<Debris> = entities.debris.values().copied().collect();
    for (_, (radar, frame)) in (&mut entities.radars, &entities.frames).join() {
        radar.step(world.tick, frame, surroundings, &debris);
    }
}
