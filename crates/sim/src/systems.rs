//! What happens in a tick. Each system goes over the entities that have the components it needs.

use std::collections::BTreeMap;

use engine::{Entity, Join, PlayerId};
use glam::Vec2;

use crate::{
    DT, Debris, DoorKind, FlightMode, INVENTORY_SLOTS, Layout, Mood, Place, RadarMode, StationKind,
    Usable, World, captains, climb,
    doors::AUTOMATIC_BLOCKED,
    duties, guns,
    input::{Event, PlayerInput},
    limbs, minds, rope,
    ship::Hull,
    stations,
    surroundings::Surroundings,
    thrusters::{Power, Steering},
    ways::{Otherwise, SLOWING, Ways},
};

const NOCLIP_SPEEDUP: f32 = 2.5;
/// How fast NPCs turn, in radians per second.
const NPC_TURNING: f32 = 7.0;
/// The same while they rest and look around.
const NPC_LOOKING: f32 = 1.1;
/// For debugging, like a blast close by.
const KNOCK_SPEED: f32 = 4.0;

/// What the pilots want, for each ship with one.
/// How far to the side those get at once who are thrown off something on a roof, in metres.
const ROOF_DROP: f32 = 1.2;

pub(crate) type Controls = BTreeMap<Entity, Steering>;

pub(crate) fn run(world: &mut World, inputs: &BTreeMap<PlayerId, PlayerInput>) -> Vec<Event> {
    let mut events = Vec::new();
    free_stations(world);
    climb::dead_let_go(world);
    let mut speeds = BTreeMap::new();
    for (person, body) in world.entities.bodies.iter_mut() {
        if body.tumble.is_none() {
            speeds.insert(person, std::mem::take(&mut body.vel)); // until they move
        }
    }
    let mut controls = players(world, inputs, &speeds, &mut events);
    let ways = Ways::default();
    npcs(world, &ways);
    events.extend(minds::act(world, &speeds, &ways));
    captains::run(world);
    events.extend(duties::run(world, &speeds, &ways, &mut controls));
    for (person, vel) in limbs::tumbles(world) {
        go(world, person, vel * DT);
    }
    events.extend(limbs::jumps(world));
    rope::run(world);
    events.extend(guns::steady(world));
    events.extend(guns::bullets(world));
    limbs::steps(world);
    limbs::pieces(world);
    minds::listen(world, &events);
    automatic_doors(world, &mut events);
    doors(world);
    stations::printers(world);
    stations::air(world);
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
        let Some(input) = inputs.get(&player).cloned().map(PlayerInput::sanitised) else {
            continue;
        };
        if let Some(part) = input.toggle_part {
            toggle_part(world, person, part.into());
        }
        if input.respawn {
            world.respawn(player);
            continue;
        }
        if !world.alive(person) {
            continue;
        }
        if world.entities.crews[person].unnoticed != input.unnoticed {
            world.entities.crews[person].unnoticed = input.unnoticed;
        }
        if let Some(biome) = input.biome {
            world.change_biome(biome);
        }
        if let Some(layout) = &input.new_ship
            && let Some(frame) = world.place_for(layout, world.entities.places[person].on)
        {
            world.add_ship((**layout).clone(), frame);
        }
        if let Some(angle) = input.knock.filter(|angle| angle.is_finite()) {
            let push = Vec2::from_angle(world.entities.bodies[person].facing + angle);
            world.knock_down(person, push * KNOCK_SPEED, 2.5);
        }
        if let Some(damage) = input.wreck.filter(|damage| damage.is_finite()) {
            events.extend(world.wreck(person, damage));
        }
        if let Some(number) = input.blind {
            events.extend(world.blind(person, number));
        }
        if input.tie {
            world.tie(person);
        }
        climb::last_chances(world, person, &input);
        rope::dangle(world, person, &input);
        if !world.in_control(person) {
            continue;
        }
        if input.interact {
            interact(world, person);
        }
        if world.is_climbing(person) {
            climb::step(world, person, &input);
            events.extend(handle_items(world, person, &input));
            continue;
        }
        world.entities.bodies[person].facing = input.aim;
        if let Some((station, kind)) = world.station_used_by(person) {
            // Hands are busy, so no walking or shooting.
            events.extend(operate(world, person, (station, kind), &input, &mut controls));
            world.entities.bodies[person].crouching = false;
            continue;
        }
        if input.jump && !world.climb_up(person, input.movement) {
            world.jump(person);
        }
        let crouched = &mut world.entities.bodies[person].crouching;
        let before = std::mem::replace(crouched, input.crouch);
        if input.crouch && !before && world.entities.bodies[person].in_air() {
            world.lunge(person);
            continue;
        }
        walk(world, person, &input, speeds.get(&person).copied().unwrap_or_default(), false);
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
    if world.climb_in(person) {
        return;
    }
    match world.in_reach(person) {
        Some((entity, Usable::Station(_))) => {
            if world.may_use(person, entity) {
                world.entities.stations[entity].user.get_or_insert(person);
            }
        }
        Some((entity, Usable::Door)) => {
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
        let player = world.entities.crews.get(person).and_then(|crew| crew.player);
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

/// What someone at a station does with it. For players and NPCs.
pub(crate) fn operate(
    world: &mut World,
    person: Entity,
    (station, kind): (Entity, StationKind),
    input: &PlayerInput,
    controls: &mut Controls,
) -> Option<Event> {
    let mode = input.slot;
    let place = world.entities.places[station];
    let ship = place.on;
    match kind {
        StationKind::Helm => {
            controls.entry(ship).or_default().add(input);
            let ship = world.entities.ships.get_mut(ship)?;
            match mode {
                Some(0) => ship.mode = FlightMode::Fine,
                Some(1) => ship.mode = FlightMode::Cruise,
                _ => {}
            }
        }
        StationKind::Radar => {
            let radar = world.entities.radars.get_mut(ship)?;
            radar.aim = input.aim;
            match mode {
                Some(0) => radar.mode = RadarMode::Auto,
                Some(1) => radar.mode = RadarMode::Manual,
                Some(2) => radar.mode = RadarMode::Off,
                _ => {}
            }
        }
        StationKind::Turret(number) => {
            return stations::turret(world, person, ship, number, input);
        }
        StationKind::Healer => match stations::step_in(world.entities.places[person], place) {
            Some(step) => go(world, person, step),
            None => stations::heal(world, person),
        },
        StationKind::Printer => {
            if let (Some(suit), Some(crew)) = (mode, world.entities.crews.get_mut(person)) {
                crew.suit = suit.min(INVENTORY_SLOTS - 1) as u8;
            }
        }
        StationKind::Locker => {
            if let Some(slot) = mode {
                stations::swap(world, person, station, slot);
            }
        }
    }
    None
}

/// `careful` people don't fall over edges.
pub(crate) fn walk(
    world: &mut World,
    person: Entity,
    input: &PlayerInput,
    vel: Vec2,
    careful: bool,
) {
    let from = world.entities.places[person];
    let quicker = if input.noclip { NOCLIP_SPEEDUP } else { 1.0 };
    let (surge, grip) = if input.noclip { (1.0, 1.0) } else { world.footing(person) };
    let wanted = input.movement.clamp_length_max(1.0) * world.speed(person) * quicker * surge;
    let change = world.entities.anatomies[person].accel * quicker * grip * DT;
    let mut step = (vel + (wanted - vel).clamp_length_max(change)) * DT;
    let on = &world.entities.structures[from.on].layout;
    if let Some(stairs) = on.stairs_at(from.deck, from.pos)
        && !world.entities.bodies[person].in_air()
    {
        step = step.clamp_length_max(stairs.fastest() * DT);
    }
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
    } else if careful {
        move_to(world, person, world.walk(from, step));
    } else {
        go(world, person, step);
    }
}

/// Moves someone along the floor, or over its edge.
fn go(world: &mut World, person: Entity, step: Vec2) {
    let from = world.entities.places[person];
    let (mut to, mut fall) = world.advance(person, step);
    if matches!(fall, limbs::Fall::Out(_)) && world.is_held_by_railing(person) {
        (to, fall) = (world.walk(from, step), limbs::Fall::None);
    }
    // Whoever starts right at the edge of something has no speed yet to get over it.
    let blocked = to.pos.distance(from.pos + step) > step.length() * 0.3 && step.length() > 1e-4;
    let crouching = world.entities.bodies[person].crouching;
    if blocked && fall == limbs::Fall::None && world.in_control(person) {
        let further = world.advance(person, step.normalize() * 0.1);
        let down = from.deck == Layout::ROOF && matches!(further.1, limbs::Fall::Onto(_));
        let over_railing = world.entities.bodies[person].in_air()
            && world.entities.structures[from.on].is_on_outer_stairs(from);
        if down || (crouching || over_railing) && matches!(further.1, limbs::Fall::Out(_)) {
            (to, fall) = further;
        }
    }
    if world.grab_ladder(person, step, to, fall) || world.grab_from_floor(person, step, to, fall) {
        return;
    }
    let on_roof = from.deck == Layout::ROOF && to.deck == Layout::ROOF;
    if on_roof && matches!(fall, limbs::Fall::Onto(_)) {
        if world.in_control(person) {
            world.scramble(person, to);
            return;
        }
        // Whoever is thrown stays above steep slopes.
        if to.pos.distance(from.pos) > ROOF_DROP {
            return;
        }
    }
    let before = world.floor_z(from);
    move_to(world, person, to);
    if from.deck == Layout::ROOF && to.on == from.on {
        // They got there at once, but aren't that fast.
        let vel = &mut world.entities.bodies[person].vel;
        *vel = vel.clamp_length_max(step.length() / DT);
    }
    world.drop_off(person, fall);
    if to.on == from.on && matches!(fall, limbs::Fall::None) {
        // Sloping floors don't take those along who are in the air.
        let up = world.floor_z(to) - before;
        let body = &mut world.entities.bodies[person];
        if body.is_lost() {
            body.height -= up;
        } else if body.in_air() && up.abs() > 1e-4 {
            body.height -= up;
            if body.height <= 0.0 {
                (body.height, body.rise) = (0.0, body.rise.max(0.0));
            }
        }
    }
}

/// Also turns people who step into another frame, so that they keep facing the same way.
pub(crate) fn move_to(world: &mut World, person: Entity, to: Place) {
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

pub(crate) fn handle_items(world: &mut World, person: Entity, input: &PlayerInput) -> Vec<Event> {
    let Some(crew) = world.entities.crews.get_mut(person) else { return Vec::new() };
    let before = crew.selected;
    if let Some(slot) = input.slot.filter(|slot| *slot < INVENTORY_SLOTS) {
        crew.selected = slot;
    }
    if crew.selected != before {
        crew.shooting.reloading = None;
    }
    guns::handle(world, person, input)
}

fn npcs(world: &mut World, ways: &Ways) {
    let all: Vec<Entity> = world.entities.npcs.entities().collect();
    for entity in all {
        let busy = world.entities.minds.get(entity).is_some_and(|mind| mind.mood != Mood::Calm);
        if busy || !world.in_control(entity) {
            continue;
        }
        let here = world.entities.places[entity];
        let mut npc = world.entities.npcs[entity].clone();
        if world.tick < npc.rests_until {
            world.entities.bodies[entity].facing += NPC_LOOKING * DT;
            continue;
        }
        if npc.patrol.iter().any(|place| !world.entities.structures.has(place.on)) {
            npc.patrol = [here, world.somewhere(entity, ways)];
        }
        let target = npc.patrol[npc.target];
        let way = world.way(entity, target, &mut npc.route, npc.pace, Otherwise::Stroll, ways);
        if let Some(way) = way {
            let mut stride = world.speed(entity) * npc.pace * world.footing(entity).0 * DT;
            let on = &world.entities.structures[here.on].layout;
            if let Some(stairs) = on.stairs_at(here.deck, here.pos) {
                stride = stride.min(stairs.fastest() * DT);
            }
            if way != Vec2::ZERO {
                let facing = &mut world.entities.bodies[entity].facing;
                let turn = Vec2::from_angle(*facing).angle_to(way);
                *facing += turn.clamp(-NPC_TURNING * DT, NPC_TURNING * DT);
            }
            let step = (way * SLOWING).clamp_length_max(stride);
            let to = match npc.route.corners[..] {
                // Exactly there, without tiny steps at the end.
                [end] if end.on == here.on && end.pos.distance(here.pos) < stride + 2e-3 => end,
                _ => world.walk(here, step),
            };
            move_to(world, entity, to);
        } else {
            let mut rest = npc.rest;
            if npc.route.whole || world.is_near(here, target, 0.1) {
                npc.target = 1 - npc.target;
            } else {
                // Not all the time, if there is nowhere to go.
                rest = rest.max(1.0);
            }
            npc.route = Default::default();
            npc.rests_until = world.tick + (rest / DT) as u64;
        }
        world.entities.npcs[entity] = npc;
    }
}

fn doors(world: &mut World) {
    let all: Vec<Entity> = world.entities.doors.entities().collect();
    for entity in all {
        let door = &world.entities.doors[entity];
        if door.open == f32::from(door.opening) {
            // Most of them, and there can be hundreds.
            continue;
        }
        let blocked = world.is_blocked(entity);
        let step = DT / door.kind.time();
        let open = match door.opening || (blocked && door.lets_through()) {
            true => (door.open + step).min(1.0),
            false => (door.open - step).max(0.0),
        };
        if !world.swings_into_someone(entity, open) {
            world.entities.doors[entity].open = open;
        }
    }
}

/// Opens them for everyone who is close, and closes them again. `doors` moves them like all others.
fn automatic_doors(world: &mut World, events: &mut Vec<Event>) {
    let entities = &world.entities;
    let bodies = (&entities.bodies, &entities.places).join();
    // They are for everyone, but not for those on the outside of the hull.
    let inside = bodies.filter(|(_, (body, _))| !body.is_overboard());
    let bodies: Vec<(Entity, Place, bool)> =
        inside.map(|(who, (_, place))| (who, *place, world.alive(who))).collect();
    let pieces = (&entities.pieces, &entities.places).join();
    let pieces: Vec<Place> = pieces.map(|(_, (_, place))| *place).collect();
    let entities = &mut world.entities;
    for (_, (door, here)) in (&mut entities.doors, &entities.places).join() {
        let DoorKind::Automatic(shape) = door.kind else { continue };
        let away = |place: &Place| {
            let same = (place.on, place.deck) == (here.on, here.deck);
            same.then(|| shape.distance(place.pos))
        };
        // Once open, they wait until people are further away.
        let range = door.kind.range() + if door.opening { 0.4 } else { 0.0 };
        let people = bodies.iter().filter(|(.., alive)| *alive);
        let people = people.filter_map(|(who, place, _)| Some((*who, away(place)?)));
        let people = people.filter(|(_, away)| *away < range);
        let person = people.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(who, _)| who);
        let mut things = bodies.iter().map(|(_, place, _)| place).chain(&pieces);
        let blocked = door.open > 0.0
            && things.any(|place| away(place).is_some_and(|away| away < AUTOMATIC_BLOCKED));
        let opens = person.is_some() || blocked;
        if opens != door.opening {
            door.opening = opens;
            let at = shape.middle.extend(Layout::deck_z(here.deck) + 1.0);
            events.push(Event::Door { on: here.on, deck: here.deck, at, opens, by: person });
        }
    }
}

fn ships(
    world: &mut World,
    controls: &Controls,
    surroundings: &Surroundings,
    events: &mut Vec<Event>,
) {
    let steering = |ship| controls.get(&ship).copied().unwrap_or_default();
    let ids = world.entities.ships.entities();
    let powers: Vec<Power> = ids.map(|ship| world.power(ship, &steering(ship))).collect();
    let mut hits = Vec::new();
    let biome = world.biome;
    let entities = &mut world.entities;
    let all = (&mut entities.ships, &mut entities.frames, &entities.structures).join();
    for ((id, (ship, frame, structure)), power) in all.zip(powers) {
        let mut hull = Hull { ship, frame, shell: &structure.shell };
        hull.step(steering(id), power);
        let pull = biome.pull(hull.frame.pos.truncate());
        hull.frame.vel += pull.extend(0.0) * DT;
        hull.frame.step();
        let mut hit = |hit: Option<(Vec2, f32)>| hits.extend(hit.map(|hit| (id, hit)));
        surroundings.columns.iter().for_each(|column| hit(hull.collide(column)));
        hit(surroundings.wall.and_then(|wall| hull.collide_wall(wall)));
        surroundings.slabs.iter().for_each(|slab| hit(hull.collide_slab(slab)));
    }
    crashes(world, hits, events);
}

/// Ships that hit something: where, and how badly.
fn crashes(world: &mut World, hits: Vec<(Entity, (Vec2, f32))>, events: &mut Vec<Event>) {
    for (ship, (pos, severity)) in hits {
        events.push(Event::Impact { ship, pos, severity });
        events.extend(world.crash(ship, pos, severity));
        world.shake_off(ship, pos, severity);
    }
}

fn debris(world: &mut World, surroundings: &Surroundings, events: &mut Vec<Event>) {
    let entities = &mut world.entities;
    // It stays around the first ship.
    let Some(middle) = entities.ships.entities().next().map(|ship| entities.frames[ship].pos)
    else {
        return;
    };
    let mut hits = Vec::new();
    for debris in entities.debris.values_mut() {
        debris.step(middle.truncate(), surroundings);
        for (id, (ship, frame, structure)) in
            (&mut entities.ships, &mut entities.frames, &entities.structures).join()
        {
            let mut hull = Hull { ship, frame, shell: &structure.shell };
            hits.extend(hull.hit_debris(debris).map(|hit| (id, hit)));
        }
    }
    crashes(world, hits, events);
}

fn radars(world: &mut World, surroundings: &Surroundings) {
    let entities = &mut world.entities;
    let debris: Vec<Debris> = entities.debris.values().copied().collect();
    for (_, (radar, frame)) in (&mut entities.radars, &entities.frames).join() {
        radar.step(world.tick, frame, surroundings, &debris);
    }
    stations::turret_radars(world, surroundings, &debris);
}
