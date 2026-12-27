//! What happens in a tick. Each system goes over the entities that have the components it needs.

use std::collections::BTreeMap;

use engine::{Entity, Join, PlayerId};
use glam::{Vec2, Vec3};

use crate::{
    DT, Debris, FlightMode, INVENTORY_SLOTS, Item, Place, RadarMode, Rng, Role, SlotChange,
    StationKind, Usable, World,
    input::{Event, PlayerInput},
    limbs,
    ship::Hull,
    surroundings::Surroundings,
};

const NOCLIP_SPEEDUP: f32 = 2.5;
/// How fast NPCs turn, in radians per second.
const NPC_TURNING: f32 = 7.0;
const GUN_DAMAGE: f32 = 20.0;
const GUN_RANGE: f32 = 60.0;
const GUN_COOLDOWN_TICKS: u64 = 12;
/// For each missing hand: how much longer until it can fire again, and how far off it may shoot, in
/// radians.
const CLUMSY_COOLDOWN: u64 = 10;
const CLUMSY_SPREAD: f32 = 0.06;
/// How fast parts fly off when shot.
const SEVER_SPEED: f32 = 3.0;
/// For debugging, like a blast close by.
const KNOCK_SPEED: f32 = 4.0;
/// Seconds for a hatch to open or close.
const HATCH_TIME: f32 = 1.2;

/// What the pilots want, for each ship with one.
type Controls = BTreeMap<Entity, Vec2>;

pub(crate) fn run(world: &mut World, inputs: &BTreeMap<PlayerId, PlayerInput>) -> Vec<Event> {
    let mut events = Vec::new();
    free_stations(world);
    let mut speeds = BTreeMap::new();
    for (person, body) in world.entities.bodies.iter_mut() {
        if body.tumble.is_none() {
            speeds.insert(person, std::mem::take(&mut body.vel)); // until they move
        }
    }
    let controls = players(world, inputs, &speeds, &mut events);
    npcs(world);
    for (person, vel) in limbs::tumbles(world) {
        let place = world.entities.places[person];
        move_to(world, person, world.walk(place, vel * DT));
    }
    limbs::jumps(world);
    limbs::steps(world);
    limbs::pieces(world);
    hatches(world);
    let surroundings = world.surroundings();
    ships(world, &controls, &surroundings, &mut events);
    debris(world, &surroundings, &mut events);
    radars(world, &surroundings);
    world.tick += 1;
    events
}

/// The dead let go of their controls, and of what they carry.
fn free_stations(world: &mut World) {
    let used = world.entities.stations.iter().filter_map(|(e, station)| Some((e, station.user?)));
    let left: Vec<Entity> = used.filter(|(_, user)| !world.alive(*user)).map(|(e, _)| e).collect();
    for station in left {
        world.entities.stations[station].user = None;
    }
    let carriers = world.entities.crews.iter().filter(|(_, crew)| crew.carrying.is_some());
    let dead: Vec<Entity> = carriers.map(|(e, _)| e).filter(|e| !world.alive(*e)).collect();
    for person in dead {
        world.drop_carried(person);
    }
}

fn players(
    world: &mut World,
    inputs: &BTreeMap<PlayerId, PlayerInput>,
    speeds: &BTreeMap<Entity, Vec2>,
    events: &mut Vec<Event>,
) -> Controls {
    let mut controls = Controls::new();
    for (player, person) in world.players.clone() {
        let Some(input) = inputs.get(&player).map(|input| input.sanitised()) else { continue };
        if let Some(part) = input.toggle_part {
            toggle_part(world, person, part.into());
        }
        if !world.alive(person) {
            continue;
        }
        if let Some(biome) = input.biome {
            world.change_biome(biome);
        }
        if let Some(angle) = input.knock.filter(|angle| angle.is_finite()) {
            let push = Vec2::from_angle(world.entities.bodies[person].facing + angle);
            world.knock_down(person, push * KNOCK_SPEED, 2.5);
        }
        if !world.in_control(person) {
            continue;
        }
        if input.interact {
            interact(world, person);
        }
        world.entities.bodies[person].facing = input.aim;
        if let Some((station, kind)) = world.station_used_by(person) {
            // Hands are busy, so no walking or shooting.
            let ship = world.entities.places[station].on;
            operate(world, ship, kind, &input, &mut controls);
            world.entities.bodies[person].crouching = false;
            continue;
        }
        if input.jump {
            world.jump(person);
        }
        let crouched = &mut world.entities.bodies[person].crouching;
        let before = std::mem::replace(crouched, input.crouch);
        if input.crouch && !before && world.entities.bodies[person].in_air() {
            world.lunge(person);
            continue;
        }
        walk(world, person, &input, speeds.get(&person).copied().unwrap_or_default());
        events.extend(handle_items(world, person, &input));
    }
    controls
}

fn interact(world: &mut World, person: Entity) {
    if let Some((station, _)) = world.station_used_by(person) {
        world.entities.stations[station].user = None;
        return;
    }
    if let Some(piece) = world.entities.crews.get(person).and_then(|crew| crew.carrying) {
        match world.patient(person) {
            Some(patient) => drop(world.attach(piece, patient)),
            None => world.drop_carried(person),
        }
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
        Some((entity, Usable::Piece)) => {
            if let Some(crew) = world.entities.crews.get_mut(person) {
                crew.carrying = Some(entity);
                world.entities.places.remove(entity);
            }
        }
        None => {}
    }
}

fn toggle_part(world: &mut World, person: Entity, part: usize) {
    if world.entities.parts[person].has(part) {
        world.sever(person, part, Vec2::ZERO);
    } else if let Some(plan) = world.entities.anatomies.get(person).cloned()
        && part < plan.parts.len()
    {
        // The same one again, if it is still around.
        let player = world.entities.crews.get(person).map(|crew| crew.player);
        let mut pieces = world.entities.pieces.iter();
        let lost = pieces.find(|(_, piece)| piece.root == part && piece.player == player);
        if let Some(lost) = lost.map(|(entity, _)| entity) {
            world.attach(lost, person);
        }
        for i in plan.branch(part) {
            world.entities.parts[person].0[i] = Some(plan.parts[i].health);
        }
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

fn walk(world: &mut World, person: Entity, input: &PlayerInput, vel: Vec2) {
    let from = world.entities.places[person];
    let quicker = if input.noclip { NOCLIP_SPEEDUP } else { 1.0 };
    let (surge, grip) = if input.noclip { (1.0, 1.0) } else { world.footing(person) };
    let wanted = input.movement.clamp_length_max(1.0) * world.speed(person) * quicker * surge;
    let change = world.entities.anatomies[person].accel * quicker * grip * DT;
    let step = (vel + (wanted - vel).clamp_length_max(change)) * DT;
    if input.noclip {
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
    let mut start = from.pos;
    if from.on != to.on {
        let frames = &world.entities.frames;
        let (old, new) = (frames[from.on], frames[to.on]);
        start = new.to_local(old.to_world(start.extend(0.0))).truncate();
        let body = &mut world.entities.bodies[person];
        body.facing += old.heading - new.heading;
        body.hips += old.heading - new.heading;
        limbs::change_frame(&mut world.entities.feet[person], &old, &new);
    }
    world.entities.bodies[person].vel = (to.pos - start) / DT;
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
    let arms = world.entities.parts[person].count(&world.entities.anatomies[person], Role::Arm);
    let clumsy = Item::Gun.hands().saturating_sub(arms);
    crew.gun_ready_at = world.tick + GUN_COOLDOWN_TICKS + CLUMSY_COOLDOWN * clumsy as u64;
    Some(shoot(world, person, input.slope, clumsy as f32 * CLUMSY_SPREAD))
}

fn shoot(world: &mut World, shooter: Entity, slope: f32, spread: f32) -> Event {
    let place = world.entities.places[shooter];
    let base = world.entities.frames[place.on];
    let pose = world.pose(shooter, 0.0);
    let from = place.pos.extend(pose.hold.z);
    // Not random, so that everyone predicts the same.
    let mut rng = Rng(world.seed ^ (world.tick << 16) ^ u64::from(shooter.0));
    let mut off = || rng.range(-spread, spread);
    let angle = world.entities.bodies[shooter].facing + off();
    let across = Vec2::from_angle(angle);
    let slope = slope + off();
    let wall =
        world.level(place, &base).raycast(place.pos, across, GUN_RANGE, |k| k.blocks_shots());
    // Metres along the shot for each metre across.
    let steepness = (1.0 + slope * slope).sqrt();
    let dir = across.extend(slope) / steepness;
    let mut reach = wall * steepness;
    if slope < 0.0 {
        reach = reach.min((from.z - pose.floor) / -dir.z);
    }

    let target = world
        .raycast_bodies(place.on, from, dir, 0.0, |target| {
            target != shooter
                && world.alive(target)
                && world.same_level(place, world.entities.places[target])
        })
        .filter(|(distance, ..)| *distance < reach);
    if let Some((distance, target, part)) = target {
        reach = distance;
        let on = world.entities.places[target].on;
        let push = world.entities.frames[on].turn_to_local(base.turn_to_world(across));
        world.hurt(target, part, GUN_DAMAGE, push * SEVER_SPEED);
    }
    let hit = target.map(|(_, target, part)| (target, part));
    let to: Vec3 = from + dir * reach;
    Event::Shot { shooter, on: place.on, deck: place.deck, from, to, hit }
}

fn npcs(world: &mut World) {
    let all: Vec<Entity> = world.entities.npcs.entities().collect();
    for entity in all {
        if !world.in_control(entity) {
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
        let stride = world.speed(entity) * npc.pace * world.footing(entity).0 * DT;
        if to_corner.length() > stride {
            let facing = &mut world.entities.bodies[entity].facing;
            let turn = Vec2::from_angle(*facing).angle_to(to_corner);
            *facing += turn.clamp(-NPC_TURNING * DT, NPC_TURNING * DT);
            let to = world.walk(here, to_corner.normalize() * stride);
            move_to(world, entity, to);
        } else {
            npc.path.remove(0);
            if npc.path.is_empty() {
                npc.target = 1 - npc.target;
            }
            move_to(world, entity, here.at(corner));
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
