//! Walking around in Maintenance Access.

use std::{collections::BTreeMap, f32::consts::TAU, time::Instant};

use glam::{Vec2, vec2, vec3};
use sim::*;

const P1: PlayerId = PlayerId(1);
/// Above the floor.
const EYES: f32 = 1.2;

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
    let (mut world, me, _) = at_dock(seed);
    // The largest network, for the longest ways.
    let streets = world.surfaces().max_by_key(|on| burrow(&world, *on).floors.len()).unwrap();
    world.entities.places[me] = Place { on: streets, deck: 0, pos: Vec2::ZERO };
    let nav = world.entities.structures[streets].nav.clone();
    let point = |pos: Vec2| nav.nearest(NavPoint { deck: 0, pos });
    let length = |path: &[NavPoint]| {
        path.windows(2).map(|ends| ends[0].pos.distance(ends[1].pos)).sum::<f32>()
    };
    // Rooms are the only wide floors.
    let rooms = burrow(&world, streets).floors.iter().filter(|floor| floor.half.y > 1.1);
    let ways = rooms.map(|room| nav.path(point(Vec2::ZERO), point(room.middle), &Gates::CLOSED));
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
            let end = (0..PARTS).fold(from, |at, _| nav.walk(at, step, &Gates::CLOSED));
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
        let space = world.space(&world.entities.frames[streets]);
        let eyes = room.middle.extend(EYES);
        let wall = space.level(eyes, Vec2::from_angle(aim), 1e3, Cover::Low);
        assert!(wall < 60.0, "{wall}");
        for event in events {
            if let Event::Hit { to, .. } = event {
                let dir = (to.truncate() - room.middle).normalize();
                let seen = space.level(eyes, dir, 1e3, Cover::Low);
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
    let space = world.space(&world.entities.frames[streets]);
    let rays = (0..2048).map(|i| Vec2::from_angle(i as f32 / 2048.0 * TAU));
    let sum: f32 = rays.map(|dir| space.level(place.pos.extend(EYES), dir, 1e3, Cover::Low)).sum();
    println!("sight: {:.3} ms ({sum:.0})", start.elapsed().as_secs_f32() * 1e3);
}

/// For tests of what only the streets block.
fn without_ship(seed: u64) -> World {
    let (mut world, _, _) = at_dock(seed);
    let ship = world.entities.ships.entities().next().unwrap();
    world.entities.frames[ship].pos = vec3(5000.0, 5000.0, 0.0);
    world
}

/// All directions, a bit apart.
fn ways(count: usize) -> impl Iterator<Item = Vec2> {
    (0..count).map(move |i| Vec2::from_angle((i as f32 + 0.5) / count as f32 * TAU))
}

#[test]
fn networks_do_not_close_each_others_docks_and_streets() {
    for seed in 1..=12 {
        let world = without_ship(seed);
        let surfaces: Vec<Entity> = world.surfaces().collect();
        assert!(surfaces.len() > 1, "{seed}");
        for on in surfaces {
            let frame = world.entities.frames[on];
            for dock in &burrow(&world, on).platforms {
                let (all, own) = (world.space(&frame), world.space(&frame).only(on));
                let mut into_streets = 0;
                for dir in ways(720) {
                    let sight = |space: &Space| {
                        space.level(dock.middle.extend(EYES), dir, 100.0, Cover::Low)
                    };
                    let (far, alone) = (sight(&all), sight(&own));
                    let at = |distance: f32| dock.middle + dir * distance;
                    let inside = |pos: Vec2| {
                        burrow(&world, on).floors.iter().any(|floor| floor.contains(pos))
                    };
                    if inside(at(alone - 0.1)) {
                        assert!((far - alone).abs() < 0.01, "{seed}: closed at {}", at(far));
                        into_streets += 1;
                    }
                }
                assert!(into_streets > 0, "{seed}: nobody sees into the street of a dock");
            }
        }
    }
}

#[test]
fn nobody_sees_into_solid_matter_from_the_void() {
    for seed in 1..=12 {
        let world = without_ship(seed);
        let map = Passages::new(world.sector());
        let space = world.space(&Frame::default());
        let surfaces: Vec<Entity> = world.surfaces().collect();
        let on_floor = |pos: Vec2| {
            surfaces.iter().any(|on| {
                let pos = world.entities.frames[*on].to_local(pos.extend(0.0)).truncate();
                burrow(&world, *on).all_floors().any(|floor| floor.grow(0.1).contains(pos))
            })
        };
        let turning = map.streets.docks.iter().map(|dock| dock.ship);
        for from in turning.chain([map.entrance]) {
            for dir in ways(180) {
                let far = space.level(from.extend(EYES - 2.6), dir, 300.0, Cover::Low);
                for step in 0..(far / 1.5) as usize {
                    let pos = from + dir * step as f32 * 1.5;
                    // Beyond the edge of the map there is nothing.
                    if !map.bounds.grow(-1.0).contains(pos) {
                        break;
                    }
                    let solid = map.cells.at(pos) == Cell::Solid;
                    assert!(!solid || on_floor(pos), "{seed}: from {from} into {pos}");
                }
            }
        }
    }
}

#[test]
fn people_can_walk_in_every_network() {
    for seed in 1..=3 {
        let (mut world, me, _) = at_dock(seed);
        for on in world.surfaces().collect::<Vec<_>>() {
            let nav = world.entities.structures[on].nav.clone();
            // From the platform towards the middle of a street.
            let dock = burrow(&world, on).platforms[0];
            let point = |pos: Vec2| nav.nearest(NavPoint { deck: 0, pos });
            let floors = burrow(&world, on).floors.iter().map(|floor| floor.middle);
            let far = floors.max_by(|a, b| a.length().total_cmp(&b.length())).unwrap();
            let way = nav.path(point(dock.middle), point(far), &Gates::CLOSED).expect("connected");
            world.entities.places[me] = Place { on, deck: 0, pos: dock.middle };
            let mut next = way.iter().peekable();
            for _ in 0..600 {
                let pos = world.entities.places[me].pos;
                next.next_if(|to| to.pos.distance(pos) < 0.15);
                let Some(to) = next.peek() else { break };
                let to = to.pos - pos;
                let movement = to.normalize_or_zero() * (to.length() * 2.0).min(1.0);
                run(&mut world, 1, PlayerInput { movement, ..Default::default() });
                assert_eq!(world.entities.places[me].on, on, "{seed}");
            }
            let walked = world.entities.places[me].pos.distance(dock.middle);
            assert!(walked > 5.0 || next.peek().is_none(), "{seed}: only {walked} m");
        }
    }
}

/// Streets are dug into solid things, which must not be in the way of those who are in them.
#[test]
fn sight_and_bullets_get_along_streets_but_not_through_what_they_are_dug_into() {
    for seed in 1..=6 {
        let world = without_ship(seed);
        let mut looked = 0;
        for on in world.surfaces() {
            let space = world.space(&world.entities.frames[on]);
            let b = burrow(&world, on);
            for floor in b.floors.iter().filter(|floor| floor.half.x > 1.0) {
                let end = floor.along * (floor.half.x - 0.3);
                let [from, to] = [-end, end].map(|off| (floor.middle + off).extend(EYES));
                for line in [Line::Sight(Cover::Low), Line::Shot { past: None }] {
                    assert!(space.is_clear(from, to, line), "{seed}: {from} to {to}, {line:?}");
                    for up in [50.0, -50.0] {
                        let out = from.with_z(up);
                        assert!(!space.is_clear(from, out, line), "{seed}: {from} to {out}");
                        assert!(!space.is_clear(out, from, line), "{seed}: {out} to {from}");
                    }
                    looked += 1;
                }
                // The cursor gets to the floor from above, as nothing is drawn there.
                let above = floor.middle.extend(40.0);
                let met = space.cast(above, glam::Vec3::NEG_Z, 100.0, Line::Point { open: None });
                let met = met.expect("the floor");
                assert!(met.what == Thing::Floor && (met.distance - 40.0).abs() < 0.01, "{met:?}");
            }
            // From the void into the street behind a dock, and nowhere else.
            for dock in &b.platforms {
                let from = (dock.middle + dock.along.perp() * (dock.half.y + 4.0)).extend(EYES);
                for dir in ways(360) {
                    let line = Line::Shot { past: None };
                    let Some(met) = space.cast(from, dir.extend(0.0), 300.0, line) else {
                        continue;
                    };
                    let sight = space.cast(from, dir.extend(0.0), 300.0, Line::Sight(Cover::Low));
                    assert_eq!(sight.map(|met| met.distance), Some(met.distance));
                }
            }
        }
        assert!(looked > 50, "{seed}: {looked}");
    }
}

/// Also where there is no floor under the cursor: over the void, and over what streets are dug into.
#[test]
fn people_look_towards_the_cursor_wherever_it_is() {
    for seed in 1..=4 {
        let (mut world, me, streets) = at_dock(seed);
        let b = burrow(&world, streets).clone();
        for floor in b.all_floors().step_by(5) {
            world.entities.places[me].pos = floor.middle;
            let gun = world.aim(me, None, 0.0, 0.0).from;
            // As the camera looks, from every side.
            for turn in ways(8) {
                let dir = (turn * 0.64).extend(-0.77).normalize();
                for way in ways(24) {
                    for far in [3.0, 8.0, 20.0] {
                        let at = gun + (way * far).extend(0.0);
                        let sight = Sight { from: at - dir * 30.0, dir };
                        let aim = world.aim(me, Some(sight), 0.0, 0.0);
                        let off = (aim.center - gun).truncate();
                        assert!(off.length() < far + 3.0, "{seed}: {off} for {}", way * far);
                        let towards = off.normalize_or_zero().dot(way);
                        assert!(far < 8.0 || towards > 0.9, "{seed}: {off} for {}", way * far);
                    }
                }
            }
        }
    }
}
