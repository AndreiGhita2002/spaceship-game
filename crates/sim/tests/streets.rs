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
    open_doors(&mut world);
    (world, me, streets)
}

/// All of them, for tests of something else.
fn open_doors(world: &mut World) {
    for door in world.entities.doors.values_mut() {
        if let DoorKind::Street(_) = door.kind {
            (door.opening, door.open) = (true, 1.0);
        }
    }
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
    let ways = rooms.map(|room| nav.path(point(Vec2::ZERO), point(room.middle), &Gates::OPEN));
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
            && burrow.furniture.iter().all(|piece| piece.shape.distance(pos) > 0.26)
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
            let end = (0..PARTS).fold(from, |at, _| nav.walk(at, step, &Gates::OPEN));
            let goal = start + step * PARTS as f32;
            assert!(end.pos.distance(goal) < 0.002, "{seed}: from {start} to {goal}: {}", end.pos);
            steps += 1;
        }
    }
    assert!(steps > 10_000, "{steps}");
}

/// With all heavy doors shut, nobody gets to the other side of one between two sections.
#[test]
fn sections_are_sealed_by_heavy_doors() {
    let mut count = 0;
    for seed in 1..=12 {
        let mut world = World::demo(seed);
        world.change_biome(Biome::MaintenanceAccess);
        let crossings = Passages::new(world.sector()).streets.crossings;
        for on in world.surfaces() {
            let doors = &burrow(&world, on).doors;
            let nav = &world.entities.structures[on].nav;
            let mut gates = Gates::CLOSED;
            let heavy = |door: &&StreetDoor| door.style == DoorStyle::Heavy;
            let others = (0..).zip(doors).filter(|(_, door)| !heavy(door));
            others.for_each(|(i, _)| gates.open(i));
            let frame = world.entities.frames[on];
            let crosses = |door: &&StreetDoor| {
                let pos = frame.to_world(door.shape.middle.extend(0.0)).truncate();
                crossings.iter().any(|(_, other)| other.shape.middle.distance(pos) < 0.1)
            };
            for StreetDoor { shape, .. } in doors.iter().filter(crosses) {
                let [from, to] = [-0.6, 0.6].map(|off| {
                    let pos = shape.middle + shape.along.perp() * off;
                    nav.nearest(NavPoint { deck: 0, pos })
                });
                let way = nav.path(from, to, &gates);
                assert!(way.is_none(), "{seed}: a way around the door at {}", shape.middle);
                count += 1;
            }
        }
    }
    println!("{count} heavy doors");
    assert!(count > 100);
}

/// Also to where resources could be.
#[test]
fn people_get_everywhere_in_rooms_but_not_through_furniture() {
    let (mut pushed, mut reached) = (0, 0);
    for seed in 1..=4 {
        let (mut world, me, _) = at_dock(seed);
        let map = Passages::new(world.sector());
        for on in world.surfaces().collect::<Vec<_>>() {
            let b = burrow(&world, on).clone();
            let nav = world.entities.structures[on].nav.clone();
            let frame = world.entities.frames[on];
            let point = |pos: Vec2| nav.nearest(NavPoint { deck: 0, pos });
            let is_room = |floor: &&Slat| floor.half.y > 1.1;
            for (n, room) in b.floors.iter().filter(is_room).enumerate() {
                let inside = b.furniture.iter().filter(|piece| room.contains(piece.shape.middle));
                let fronts = inside.clone().map(|Furniture { shape, .. }| {
                    shape.middle + shape.along.perp() * (shape.half.y + 0.3)
                });
                let resources = map.rooms.iter().flat_map(|room| &room.resources);
                let resources = resources.map(|pos| frame.to_local(pos.extend(0.0)).truncate());
                for goal in fronts.chain(resources.filter(|pos| room.contains(*pos))) {
                    let to = point(goal);
                    assert!(to.pos.distance(goal) < 0.1, "{seed}: {goal} is blocked");
                    let way = nav.path(point(room.middle), to, &Gates::OPEN);
                    assert!(way.is_some(), "{seed}: nobody gets to {goal}");
                    reached += 1;
                }
                // Right at it, in some of them.
                for piece in inside.filter(|_| n % 5 == 0).take(2) {
                    let (shape, out) = (piece.shape, piece.shape.along.perp());
                    let pos = shape.middle + out * (shape.half.y + 0.5);
                    world.entities.places[me] = Place { on, deck: 0, pos };
                    run(&mut world, 40, PlayerInput { movement: -out, ..Default::default() });
                    let pos = world.entities.places[me].pos;
                    assert!(shape.distance(pos) > 0.2, "{seed}: inside of {:?}", piece.kind);
                    let space = world.space(&world.entities.frames[on]);
                    let (from, to) = (shape.middle + out * (shape.half.y + 0.4), shape.middle);
                    let through =
                        |up: f32, line: Line| space.is_clear(from.extend(up), to.extend(up), line);
                    let (shot, sight) = (Line::Shot { past: None }, Line::Sight(Cover::Low));
                    let high = piece.kind.height();
                    assert!(!through(high - 0.1, shot) && through(high + 0.1, shot));
                    assert!(through(high - 0.1, sight), "nobody is hidden behind it");
                    pushed += 1;
                }
            }
        }
    }
    println!("{reached} places, and {pushed} pieces were pushed");
    assert!(reached > 500 && pushed > 30, "{reached} {pushed}");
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
    // They walk off the edge.
    let place = world.entities.places[me];
    println!("streets: {:.3} ms", time(&mut world));
    let start = Instant::now();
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
            let way = nav.path(point(dock.middle), point(far), &Gates::OPEN).expect("connected");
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

/// Someone in front of a door that is shut, looking at it. Also which way is through, and what is on the other side.
fn at_door(
    seed: u64,
    network: usize,
    style: DoorStyle,
) -> Option<(World, Entity, Entity, Vec2, Place)> {
    let (mut world, me, _) = at_dock(seed);
    let on = world.surfaces().nth(network)?;
    let door = world.entities.doors.entities().find(|door| {
        let kind = world.entities.doors[*door].kind;
        world.entities.places[*door].on == on
            && matches!(kind, DoorKind::Street(StreetDoor { style: found, .. }) if found == style)
    })?;
    let place = world.entities.places[door];
    (world.entities.doors[door].opening, world.entities.doors[door].open) = (false, 0.0);
    let through = world.entities.doors[door].kind.shape().along.perp();
    world.entities.places[me] = Place { pos: place.pos - through * 0.7, ..place };
    Some((world, me, door, through, Place { pos: place.pos + through * 0.7, ..place }))
}

/// The same in the first network that has such a door.
fn at_any_door(seed: u64, style: DoorStyle) -> (World, Entity, Entity, Vec2, Place) {
    (0..8).find_map(|network| at_door(seed, network, style)).expect("a door of each style")
}

fn sees(world: &World, from: Place, to: Place) -> bool {
    let space = world.space(&world.entities.frames[from.on]);
    space.is_clear(from.pos.extend(EYES), to.pos.extend(EYES), Line::Sight(Cover::Low))
}

#[test]
fn doors_stop_people_sight_and_ways_until_someone_opens_them() {
    std::thread::scope(|scope| {
        for style in DoorStyle::ALL {
            scope.spawn(move || try_doors(style));
        }
    });
}

fn try_doors(style: DoorStyle) {
    let mut slanted = 0;
    for (seed, network) in (1..=6).flat_map(|seed| (0..4).map(move |network| (seed, network))) {
        let Some((mut world, me, door, through, behind)) = at_door(seed, network, style) else {
            continue;
        };
        // In the middle, where no post is in the way.
        let front = world.entities.places[me];
        slanted += usize::from(through.abs().min_element() > 0.1);
        let forwards = PlayerInput { movement: through, ..Default::default() };
        let passed = |world: &World| {
            (world.entities.places[me].pos - world.entities.places[door].pos).dot(through)
        };
        // Also diagonally, to slip past it.
        for turn in [0.0, 0.7, -0.7] {
            let movement = Vec2::from_angle(turn).rotate(through);
            run(&mut world, 60, PlayerInput { movement, ..Default::default() });
            assert!(passed(&world) < -0.3, "{seed}/{network}: through a door that is shut");
        }
        // Beside doors of rooms, the street goes on.
        world.entities.places[me] = front;
        let here = front;
        assert!(!sees(&world, here, behind));
        let direct = |world: &World| {
            let nav = &world.entities.structures[here.on].nav;
            let way = nav.path(front.point(), behind.point(), &world.gates(here.on));
            // It can have a corner between two polygons, but must not go around.
            way.is_some_and(|way| {
                let all: Vec<Vec2> =
                    std::iter::once(front.pos).chain(way.iter().map(|at| at.pos)).collect();
                all.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>() < 2.0
            })
        };
        assert!(!direct(&world), "{seed}/{network}: a way through a door that is shut");

        assert_eq!(world.in_reach(me), Some((door, Usable::Door)));
        run(&mut world, 1, PlayerInput { interact: true, ..Default::default() });
        run(&mut world, TICK_RATE as usize * 5, PlayerInput::default());
        assert!(sees(&world, here, behind), "{seed}/{network}");
        assert!(direct(&world), "{seed}/{network}");
        run(&mut world, 40, forwards);
        assert!(passed(&world) > 0.3, "{seed}/{network}: only {}", passed(&world));
    }
    assert!(slanted > 3, "{slanted}");
}

/// Not only one of each style, like the other tests.
#[test]
fn every_door_can_be_walked_through_once_it_is_open() {
    std::thread::scope(|scope| {
        (1..=4).for_each(|seed| drop(scope.spawn(move || walk_through_all(seed))));
    });
}

fn walk_through_all(seed: u64) {
    let (mut world, me, _) = at_dock(seed);
    let doors: Vec<Entity> = world.entities.doors.entities().collect();
    let (mut count, mut behind_walls) = (0, 0);
    for door in doors {
        let Door { kind: DoorKind::Street(StreetDoor { shape, style }), .. } =
            world.entities.doors[door]
        else {
            continue;
        };
        count += 1;
        let middle = world.entities.places[door];
        let through = shape.along.perp();
        for through in [through, -through] {
            let place = Place { pos: middle.pos - through * 0.7, ..middle };
            let walk = |world: &World| {
                let end = (0..40).fold(place, |at, _| world.walk(at, through * 0.04));
                (end.pos - middle.pos).dot(through)
            };
            world.entities.places[me] = place;
            assert_eq!(world.in_reach(me), Some((door, Usable::Door)), "{seed}: {style:?}");
            (world.entities.doors[door].opening, world.entities.doors[door].open) = (false, 0.0);
            assert!(walk(&world) < -0.3, "{seed}: through {style:?} at {}", middle.pos);
            (world.entities.doors[door].opening, world.entities.doors[door].open) = (true, 1.0);
            let end = walk(&world);
            assert!(end > 0.6, "{seed}: {style:?} at {} stops people at {end}", middle.pos);
        }
        // Nobody should be able to use it from the other side of a wall.
        let nav = world.entities.structures[middle.on].nav.clone();
        for i in 0..24 {
            let pos = middle.pos + Vec2::from_angle(i as f32 / 24.0 * TAU) * 1.5;
            let Some(from) = nav.floor_at(pos.extend(0.0), 0.1, &Gates::OPEN) else { continue };
            let way = nav.path(from, nav.nearest(middle.point()), &Gates::OPEN).unwrap();
            world.entities.places[me] = Place { pos, ..middle };
            if world.in_reach(me) != Some((door, Usable::Door)) {
                continue;
            }
            let length: f32 = way.windows(2).map(|w| w[0].pos.distance(w[1].pos)).sum();
            if length + way[0].pos.distance(pos) < 4.0 {
                continue;
            }
            // Ways can be longer than they have to be, so try to go straight to the front of it.
            let side = (pos - middle.pos).dot(through).signum();
            let goal = middle.pos + through * 0.5 * side;
            let end = (0..50).fold(Place { pos, ..middle }, |at, _| {
                let step = (goal - at.pos).clamp_length_max(0.05);
                world.walk(at, step)
            });
            behind_walls += usize::from(end.pos.distance(goal) > 0.1);
        }
    }
    println!("{seed}: {count} doors, {behind_walls} places behind walls");
    assert!(count > 100, "{count}");
    assert_eq!(behind_walls, 0, "{seed}");
}

#[test]
fn doors_do_not_close_on_people_and_stay_the_way_they_are() {
    DoorStyle::ALL.into_iter().for_each(close_on_someone);
}

fn close_on_someone(style: DoorStyle) {
    let (mut world, me, door, _, _) = at_any_door(2, style);
    let use_it = PlayerInput { interact: true, ..Default::default() };
    run(&mut world, 1, use_it.clone());
    run(&mut world, 600, PlayerInput::default());
    assert_eq!(world.entities.doors[door].open, 1.0, "it closed by itself");
    let before = world.entities.places[me];
    world.entities.places[me] = world.entities.places[door];
    run(&mut world, 1, use_it);
    run(&mut world, 120, PlayerInput::default());
    assert!(world.entities.doors[door].lets_through(), "it closed on someone");
    world.entities.places[me] = before;
    run(&mut world, 260, PlayerInput::default());
    assert_eq!(world.entities.doors[door].open, 0.0);
}

#[test]
fn doors_have_solid_posts_on_both_sides() {
    DoorStyle::ALL.into_iter().for_each(walk_past_posts);
}

fn walk_past_posts(style: DoorStyle) {
    let (mut world, me, door, through, _) = at_any_door(2, style);
    let Door { kind, .. } = world.entities.doors[door];
    let shape = kind.shape();
    (world.entities.doors[door].opening, world.entities.doors[door].open) = (true, 1.0);
    for side in [-1.0, 1.0] {
        // Close to the wall, and straight on.
        let beside = shape.along * (shape.half.x - 0.05) * side;
        let from = shape.middle + beside - through * 0.7;
        let space = world.space(&world.entities.frames[world.entities.places[me].on]);
        assert!(space.level(from.extend(EYES), through, 1.4, Cover::Low) < 0.6);
        // People slide past it, but never into it.
        world.entities.places[me].pos = shape.middle + beside * 0.5 - through * 0.9;
        for _ in 0..90 {
            let movement = (through + shape.along * side * 0.3).normalize();
            run(&mut world, 1, PlayerInput { movement, ..Default::default() });
            let pos = world.entities.places[me].pos;
            let posts = burrow(&world, world.entities.places[me].on).posts();
            posts.for_each(|post| assert!(post.distance(pos) > 0.24, "inside a post at {pos}"));
        }
        assert!((world.entities.places[me].pos - shape.middle).dot(through) > 0.3, "stuck");
    }
}

#[test]
fn heavy_doors_wait_for_people_and_never_go_through_them() {
    let (mut world, me, door, through, behind) = at_any_door(2, DoorStyle::Heavy);
    let close = |world: &World| {
        world.entities.doors[door].leaf().unwrap().distance(world.entities.places[me].pos)
    };
    // Where it swings to.
    world.entities.places[me] = behind;
    run(&mut world, 1, PlayerInput { interact: true, ..Default::default() });
    for _ in 0..300 {
        run(&mut world, 1, PlayerInput::default());
        assert!(close(&world) > 0.2, "it hit someone");
    }
    assert!(!world.entities.doors[door].lets_through(), "nothing stopped it");
    // It goes on as soon as there is space, also if they walk into it again.
    for (movement, ticks) in [(through, 40), (-through, 20), (through, 60), (Vec2::ZERO, 260)] {
        for _ in 0..ticks {
            run(&mut world, 1, PlayerInput { movement, ..Default::default() });
            assert!(close(&world) > 0.2, "someone got into it");
        }
    }
    assert_eq!(world.entities.doors[door].open, 1.0);
    // Open, it is still there, but nobody gets stuck at it on the way through.
    let hinge = -world.entities.doors[door].kind.shape().along;
    for _ in 0..240 {
        let movement = (-through + hinge * 0.4).normalize();
        run(&mut world, 1, PlayerInput { movement, ..Default::default() });
        assert!(close(&world) > 0.2, "someone walked into it");
    }
    let passed = (world.entities.places[me].pos - world.entities.places[door].pos).dot(through);
    assert!(passed < -0.3, "stuck at {passed}");
}

#[test]
fn heavy_doors_rest_between_unlocking_and_swinging() {
    let (mut world, _, door, _, _) = at_any_door(2, DoorStyle::Heavy);
    world.entities.doors[door].opening = true;
    let mut resting = 0;
    let mut ticks = 0;
    while world.entities.doors[door].open < 1.0 {
        run(&mut world, 1, PlayerInput::default());
        let door = &world.entities.doors[door];
        resting += u32::from(door.unlocked() == 1.0 && door.apart() == 0.0);
        ticks += 1;
    }
    assert!((ticks as f32 / TICK_RATE as f32 - 4.0).abs() < 0.05, "{ticks}");
    assert!((15..30).contains(&resting), "{resting}");
}

#[test]
fn the_dead_do_not_block_heavy_doors() {
    let (mut world, me, door, _, behind) = at_any_door(2, DoorStyle::Heavy);
    world.entities.places[me] = behind;
    world.entities.doors[door].opening = true;
    world.entities.parts[me].0.fill(Some(0.0));
    assert!(!world.alive(me));
    for _ in 0..300 {
        world.step(&BTreeMap::new());
    }
    assert_eq!(world.entities.doors[door].open, 1.0);
}

#[test]
fn nobody_sees_past_doors_that_are_shut() {
    for style in DoorStyle::ALL {
        let (mut world, me, door, through, _) = at_any_door(2, style);
        let shape = world.entities.doors[door].kind.shape();
        let on = world.entities.places[me].on;
        world.entities.doors[door].open = 0.0;
        let space = world.space(&world.entities.frames[on]);
        for side in [-1.0, 1.0] {
            for (off, back) in [(-0.3, 0.6), (0.0, 0.6), (0.3, 0.6), (-0.3, 1.0), (0.3, 1.0)] {
                let from = shape.middle + shape.along * off + through * back * side;
                // Everywhere across it, closely.
                for i in 0..2000 {
                    let to = shape.middle + shape.along * shape.half.x * (i as f32 / 1000.0 - 1.0)
                        - through * 0.4 * side;
                    let (dir, far) = (to - from).normalize_and_length();
                    let reach = space.level(from.extend(EYES), dir, far, Cover::Low);
                    assert!(reach < far, "{style:?}: from {from} to {to}");
                }
            }
        }
    }
}
