//! Walking around in Maintenance Access.

use std::{collections::BTreeMap, f32::consts::TAU, time::Instant};

use glam::{Vec2, vec2};
use sim::*;

const P1: PlayerId = PlayerId(1);

/// Someone at the dock closest to the entrance.
fn at_dock(seed: u64) -> (World, Entity, Entity) {
    let mut world = World::demo(seed);
    world.change_biome(Biome::MaintenanceAccess);
    world.join(P1);
    let me = world.player(P1).unwrap();
    let streets = world.surfaces().next().unwrap();
    world.entities.places[me] = Place { on: streets, deck: 0, pos: Vec2::ZERO };
    (world, me, streets)
}

fn run(world: &mut World, ticks: usize, input: PlayerInput) -> Vec<Event> {
    let inputs = BTreeMap::from([(P1, input)]);
    (0..ticks).flat_map(|_| world.step(&inputs)).collect()
}

fn burrow(world: &World, streets: Entity) -> &Burrow {
    world.entities.structures[streets].layout.burrow.as_ref().unwrap()
}

#[test]
fn people_can_walk_to_the_furthest_rooms_and_never_into_walls() {
    // All at the same time.
    std::thread::scope(|scope| {
        (1..=4).for_each(|seed| drop(scope.spawn(move || visit(seed))));
    });
}

fn visit(seed: u64) {
    let (mut world, me, streets) = at_dock(seed);
    let nav = world.entities.structures[streets].nav.clone();
    let point = |pos: Vec2| nav.nearest(NavPoint { deck: 0, pos });
    let length = |path: &[NavPoint]| {
        path.windows(2).map(|ends| ends[0].pos.distance(ends[1].pos)).sum::<f32>()
    };
    // Rooms are the only wide floors.
    let rooms = burrow(&world, streets).floors.iter().filter(|floor| floor.half.y > 1.1);
    let ways = rooms.map(|room| nav.path(point(Vec2::ZERO), point(room.middle), Gates::CLOSED));
    let ways = ways.map(|way| way.expect("they can be reached"));
    let way = ways.max_by(|a, b| length(a).total_cmp(&length(b))).expect("there are rooms");
    assert!(length(&way) > 30.0, "{seed}: only {} m", length(&way));
    for next in &way {
        let start = world.entities.places[me].pos;
        let mut ticks = 0;
        loop {
            let pos = world.entities.places[me].pos;
            let to = next.pos - pos;
            if to.length() < 0.15 {
                break;
            }
            let movement = to.normalize() * (to.length() * 2.0).min(1.0);
            run(&mut world, 1, PlayerInput { movement, ..Default::default() });
            let mut floors = burrow(&world, streets).all_floors();
            assert!(floors.any(|floor| floor.contains(pos)), "{seed}: inside a wall at {pos}");
            ticks += 1;
            let limit = (2.0 + start.distance(next.pos)) * TICK_RATE as f32;
            assert!((ticks as f32) < limit, "{seed}: stuck at {pos} on the way to {}", next.pos);
        }
    }
}

#[test]
fn nothing_stops_people_where_there_is_no_wall() {
    std::thread::scope(|scope| {
        (1..=4).for_each(|seed| drop(scope.spawn(move || step_everywhere(seed))));
    });
}

fn step_everywhere(seed: u64) {
    const PARTS: usize = 12;
    let (world, _, streets) = at_dock(seed);
    let structure = &world.entities.structures[streets];
    let (nav, burrow) = (&structure.nav, burrow(&world, streets));
    let tunnels = structure.tunnels.as_ref().unwrap();
    let is_free = |pos: Vec2| {
        let near = tunnels.near(Rect { min: pos - 1.0, max: pos + 1.0 });
        near.into_iter().all(|wall| tunnels.walls[wall].distance(pos) > 0.26)
            && !burrow.open.iter().any(|open| open.grow(0.3).contains(pos))
    };
    let mut rng = Rng::of(seed, 98);
    let mut steps = 0;
    for _ in 0..100_000 {
        let floor = burrow.floors[rng.below(burrow.floors.len() as u32) as usize];
        let part = vec2(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0));
        let start = floor.middle + floor.along.rotate(part * floor.half);
        let step = Vec2::from_angle(rng.range(0.0, TAU)) * 0.05;
        if (0..=PARTS / 2).all(|i| is_free(start + step * i as f32 * 2.0)) {
            let from = NavPoint { deck: 0, pos: start };
            let end = (0..PARTS).fold(from, |at, _| nav.walk(at, step, Gates::CLOSED));
            let goal = start + step * PARTS as f32;
            assert!(end.pos.distance(goal) < 0.002, "{seed}: from {start} to {goal}: {}", end.pos);
            steps += 1;
        }
    }
    assert!(steps > 10_000, "{steps}");
}

#[test]
fn nobody_shoots_or_sees_through_the_walls_of_streets() {
    let (mut world, me, streets) = at_dock(2002);
    let room = burrow(&world, streets).floors[0];
    world.entities.places[me].pos = room.middle;
    run(&mut world, 1, PlayerInput { slot: Some(2), ..Default::default() });
    let mut hits = 0;
    for i in 0..12 {
        // Straight at the walls, as doors are narrow.
        let aim = i as f32 / 12.0 * TAU;
        let input = PlayerInput { aim, fire: true, ..Default::default() };
        let events = run(&mut world, 30, input);
        let level = world.level(world.entities.places[me], &world.entities.frames[streets]);
        let wall = level.raycast(room.middle, Vec2::from_angle(aim), 1e3, BlockKind::blocks_sight);
        assert!(wall < 60.0, "{wall}");
        for event in events {
            if let Event::Hit { to, .. } = event {
                let seen = level.raycast(
                    room.middle,
                    (to.truncate() - room.middle).normalize(),
                    1e3,
                    |kind| kind == BlockKind::Wall,
                );
                let far = to.truncate().distance(room.middle);
                assert!(far < seen + 0.7, "a bullet got {far} m far, and the wall is at {seen}");
                hits += 1;
            }
        }
    }
    assert!(hits > 10, "{hits}");
}

#[test]
fn people_can_step_off_docks_into_the_void() {
    let (mut world, me, streets) = at_dock(2002);
    let dock = burrow(&world, streets).platforms[0];
    let out = dock.along.perp();
    run(&mut world, 300, PlayerInput { movement: out, ..Default::default() });
    assert!(
        !world.alive(me)
            || !dock.grow(0.5).contains(world.entities.places[me].pos)
            || world.entities.bodies[me].height < -1.0,
        "they stay on it"
    );
}

#[test]
fn ships_only_bump_into_what_is_there_and_not_into_the_area_around_all_streets() {
    let (mut world, _, _) = at_dock(2002);
    let ship = world.entities.ships.entities().next().unwrap();
    let before = world.entities.frames[ship].pos;
    run(&mut world, 120, PlayerInput::default());
    assert!(world.entities.frames[ship].pos.distance(before) < 0.01, "something pushed it");
    let whole = |walls: &Walls| *walls == Walls::whole(&world.entities.structures[ship].layout);
    assert!(whole(&world.entities.walls[ship]));
}

/// `cargo test -p sim --test streets -- --ignored --nocapture`
#[test]
#[ignore = "only prints how long a tick takes"]
fn speed() {
    let time = |world: &mut World| {
        let start = Instant::now();
        let input = PlayerInput { movement: vec2(0.0, 1.0), ..Default::default() };
        run(world, 1200, input);
        start.elapsed().as_secs_f32() / 1.2
    };
    let mut towers = World::demo(2002);
    towers.join(P1);
    println!("Towers, aboard: {:.3} ms", time(&mut towers));
    let start = Instant::now();
    let (mut world, me, streets) = at_dock(2002);
    println!("making the sector: {:.0} ms", start.elapsed().as_secs_f32() * 1e3);
    let structure = &world.entities.structures[streets];
    let (b, walls) = (burrow(&world, streets), &structure.tunnels.as_ref().unwrap().walls);
    println!(
        "{} floors, {} cliffs, {} walls, {} polygons",
        b.floors.len(),
        b.cliffs.len(),
        walls.len(),
        structure.nav.polygons.len()
    );
    println!("streets: {:.3} ms", time(&mut world));
    let start = Instant::now();
    let place = world.entities.places[me];
    let level = world.level(place, &world.entities.frames[streets]);
    let rays = (0..2048).map(|i| Vec2::from_angle(i as f32 / 2048.0 * TAU));
    let sum: f32 =
        rays.map(|dir| level.raycast(place.pos, dir, 1e3, BlockKind::blocks_sight)).sum();
    println!("sight: {:.3} ms ({sum:.0})", start.elapsed().as_secs_f32() * 1e3);
}
