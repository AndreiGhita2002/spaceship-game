//! Walking around in Maintenance Access.

use std::{
    collections::BTreeMap,
    f32::consts::{PI, TAU},
    time::Instant,
};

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
fn people_walk_far_through_streets_but_never_into_walls() {
    // All at the same time.
    std::thread::scope(|scope| {
        (1..=4).for_each(|seed| drop(scope.spawn(move || wander(seed))));
    });
}

fn wander(seed: u64) {
    let (mut world, me, streets) = at_dock(seed);
    let mut rng = Rng::of(seed, 99);
    let mut furthest = 0.0_f32;
    let mut heading = 0.0;
    let mut last = Vec2::ZERO;
    for tick in 0..7200 {
        let place = world.entities.places[me];
        assert_eq!(place.on, streets, "{seed}: they left at {last}");
        // On, unless they are stuck, and sometimes around a corner. Not back out to the edge of a dock.
        if tick % 20 == 0 {
            let far = |angle: &f32| {
                let to = place.pos + Vec2::from_angle(*angle) * 1.5;
                let from = NavPoint { deck: 0, pos: place.pos };
                let nav = &world.entities.structures[streets].nav;
                nav.walk(from, to - place.pos, Gates::CLOSED).pos.distance(place.pos)
            };
            if place.pos.distance(last) < 0.5 || rng.unit() < 0.1 {
                let ways = (0..16).map(|i| i as f32 / 16.0 * TAU + rng.range(-0.1, 0.1));
                let ways: Vec<f32> = ways.filter(|way| far(way) > 1.0).collect();
                if !ways.is_empty() {
                    heading = ways[rng.below(ways.len() as u32) as usize];
                }
            }
            last = place.pos;
        }
        let on_dock = |pos: Vec2| {
            burrow(&world, streets).platforms.iter().any(|dock| dock.grow(-0.8).contains(pos))
        };
        // Back into the street before they fall.
        let ahead = place.pos + Vec2::from_angle(heading) * 1.2;
        if burrow(&world, streets).open.iter().any(|open| open.contains(ahead)) && !on_dock(ahead) {
            heading += PI;
        }
        run(
            &mut world,
            1,
            PlayerInput { movement: Vec2::from_angle(heading), ..Default::default() },
        );
        let pos = world.entities.places[me].pos;
        let b = burrow(&world, streets);
        let on_floor = b.all_floors().any(|floor| floor.grow(0.01).contains(pos));
        assert!(on_floor, "{seed}: inside a wall at {pos}, of {}", b.floors.len());
        furthest = furthest.max(pos.length());
    }
    assert!(furthest > 20.0, "{seed}: only {furthest} m");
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
