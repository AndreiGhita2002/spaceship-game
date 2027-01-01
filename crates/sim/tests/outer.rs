//! Rungs and stairs on the outside of ships.

use std::collections::BTreeMap;

use glam::{Vec2, vec2};
use sim::*;

const P1: PlayerId = PlayerId(1);

/// Alone on the freighter, with its hatch open.
fn freighter() -> (World, Entity) {
    let mut world = World::demo(7);
    world.entities.debris = Store::default();
    let platform = world.surfaces().next().unwrap();
    for thing in [platform, world.spawn.on] {
        world.remove(thing);
    }
    let ship = world.add_ship(Floorplan::demo().build(1).unwrap(), Frame::default());
    world.spawn = Place { on: ship, deck: 1, pos: vec2(5.0, 2.5) };
    for door in world.entities.doors.values_mut() {
        (door.opening, door.open) = (true, 1.0);
    }
    world.join(P1);
    let me = world.player(P1).unwrap();
    (world, me)
}

fn put(world: &mut World, me: Entity, deck: usize, x: f32, y: f32) {
    let place = &mut world.entities.places[me];
    (place.deck, place.pos) = (deck, vec2(x, y));
}

fn run(world: &mut World, seconds: f32, input: &PlayerInput) {
    let inputs = BTreeMap::from([(P1, input.clone())]);
    for _ in 0..(seconds * TICK_RATE as f32).ceil() as u32 {
        world.step(&inputs);
    }
}

fn walk(x: f32, y: f32) -> PlayerInput {
    PlayerInput { movement: vec2(x, y), aim: vec2(x, y).to_angle(), ..Default::default() }
}

fn climb(right: f32, up: f32) -> PlayerInput {
    PlayerInput { climb: vec2(right, up), ..Default::default() }
}

fn walk_to(world: &mut World, me: Entity, to: Vec2) {
    for _ in 0..1000 {
        let way = to - world.entities.places[me].pos;
        if way.length() < 0.1 {
            return;
        }
        let way = way.normalize();
        run(world, 0.01, &walk(way.x, way.y));
        assert!(world.in_control(me), "fell at {:?}", world.entities.places[me]);
    }
    panic!("stuck at {:?}, not at {to}", world.entities.places[me]);
}

#[test]
fn stairs_lead_from_the_hatch_to_the_roof_and_back() {
    let (mut world, me) = freighter();
    walk_to(&mut world, me, vec2(7.8, 2.5));
    assert!(!world.is_outside_ship(me), "the ramp counts as the ship");
    let mut last = world.feet_z(me);
    for y in [1.0, 0.0, -1.0, -2.0, -4.0, -5.0, -6.0, -7.5] {
        walk_to(&mut world, me, vec2(7.8, y));
        let feet = world.feet_z(me);
        assert!(feet > last - 0.01 && world.is_outside_ship(me), "{y}: {feet}");
        last = feet;
    }
    assert!((last - 2.5).abs() < 0.01 && world.is_on_roof(me));
    walk_to(&mut world, me, vec2(5.0, -7.0));
    assert!(world.feet_z(me) > 2.7, "up on the roof");
    walk_to(&mut world, me, vec2(7.7, -7.6));
    walk_to(&mut world, me, vec2(7.7, 1.0));
    walk_to(&mut world, me, vec2(7.8, 2.5));
    walk_to(&mut world, me, vec2(5.0, 2.5));
    assert_eq!(world.entities.places[me].deck, 1);
}

#[test]
fn walls_and_railings_are_beside_the_stairs() {
    let (mut world, me) = freighter();
    for y in [0.5, -1.0, -2.8, -5.0, -6.5] {
        let deck = if y > -0.15 {
            1
        } else if y > -5.9 {
            0
        } else {
            Layout::ROOF
        };
        put(&mut world, me, deck, 7.8, y);
        world.entities.bodies[me].tumble = None;
        world.entities.bodies[me].height = 0.0;
        run(&mut world, 0.6, &walk(-1.0, 0.0));
        let place = world.entities.places[me];
        assert!(world.in_control(me) && place.pos.x > 7.44, "{y}: {place:?}");
        run(&mut world, 0.8, &walk(1.0, 0.0));
        let place = world.entities.places[me];
        assert!(world.in_control(me) && place.pos.x < 8.4, "{y}: {place:?}");
        // Over the railing.
        run(&mut world, 0.01, &PlayerInput { jump: true, ..walk(1.0, 0.0) });
        run(&mut world, 0.4, &walk(1.0, 0.0));
        assert!(world.entities.bodies[me].is_lost(), "{y}: {:?}", world.entities.places[me]);
    }
}

#[test]
fn people_get_from_the_hull_to_the_stairs_and_back() {
    let (mut world, me) = freighter();
    put(&mut world, me, 0, 7.8, -2.5);
    let out = PlayerInput { crouch: true, ..walk(-1.0, 0.0) };
    run(&mut world, 1.0, &out);
    assert!(world.is_climbing(me), "{:?}", world.entities.places[me]);
    run(&mut world, 0.6, &climb(0.0, 1.0));
    assert!(world.is_climbing(me) && world.feet_z(me) > 0.4);
    run(&mut world, 2.0, &climb(0.0, -1.0));
    assert!(!world.is_climbing(me) && world.is_outside_ship(me));
    assert!(world.feet_z(me).abs() < 0.01, "{:?} {}", world.entities.places[me], world.feet_z(me));
}

/// Seconds to climb up by a metre there, and whether they are still there after a crash of this severity.
fn climber(y: f32, severity: f32) -> (f32, bool) {
    let mut world = World::demo(7);
    world.entities.debris = Store::default();
    let platform = world.surfaces().next().unwrap();
    world.remove(platform);
    world.join(P1);
    let me = world.player(P1).unwrap();
    put(&mut world, me, Layout::ROOF, 5.8, y);
    run(&mut world, 0.5, &PlayerInput { crouch: true, ..walk(1.0, 0.0) });
    run(&mut world, 2.0, &PlayerInput::default());
    assert!(world.is_climbing(me));
    while world.feet_z(me) > -1.0 {
        run(&mut world, 0.01, &climb(0.0, -1.0));
    }
    let mut time = 0.0;
    while world.feet_z(me) < 0.0 {
        run(&mut world, 0.01, &climb(0.0, 1.0));
        time += DT;
    }
    // Into a column, on the same side.
    let ship = world.spawn.on;
    world.entities.columns = Store::default();
    let column = world.entities.spawn();
    world.entities.insert(column, Column { pos: vec2(16.0, 0.0), radius: 4.0 });
    world.entities.frames[ship].pos.x = 5.0;
    world.entities.frames[ship].vel.x = severity;
    run(&mut world, 1.0, &PlayerInput::default());
    (time, world.is_climbing(me))
}

#[test]
fn rungs_are_faster_and_safer() {
    let (on_hull, stayed) = climber(-1.0, 6.0);
    assert!(!stayed);
    let (on_rungs, stayed) = climber(-4.0, 6.0);
    assert!(stayed);
    assert!(on_rungs < on_hull * 0.8 && (0.5..0.8).contains(&on_rungs), "{on_rungs} {on_hull}");
    assert!(!climber(-4.0, 30.0).1, "the worst crashes still throw them off");
}

#[test]
fn stairs_can_stand_alone_or_in_other_places() {
    let mut plan = Floorplan::demo();
    // To port, where there is no hatch.
    let at = vec2(-7.0, -0.9);
    let stairs = OuterWay { kind: OuterKind::Stairs, upper_deck: Some(0), at, clockwise: false };
    for clockwise in [false, true] {
        plan.outer_ways = vec![OuterWay { clockwise, ..stairs }];
        plan.decks[1].openings.retain(|opening| opening.at.x > -6.9);
        assert_eq!(plan.outer_problems(), vec![]);
        let layout = plan.build(3).unwrap();
        let shape = layout.outer_shapes()[0];
        assert_eq!(shape.out, vec2(-1.0, 0.0));
        assert_eq!(shape.up.y > 0.0, clockwise);
        // It also works for ships without a roof.
        let structure = Structure::new(Layout { roof: None, ..layout });
        let pos = shape.at(0.7, 0.7);
        let height = structure.nav.height(NavPoint { deck: 0, pos });
        assert!((height + 0.625).abs() < 0.01, "{height}");
    }
}

#[test]
fn what_is_in_the_way_of_outer_ways_is_found() {
    let with = |way: OuterWay| {
        let mut plan = Floorplan::demo();
        plan.outer_ways = vec![way];
        let found = plan.outer_problems();
        assert_eq!(plan.build(1).is_err(), !found.is_empty());
        Vec::from_iter(found.into_iter().map(|(_, text)| text)).join(", ")
    };
    let way =
        |kind, upper_deck, x, y| OuterWay { kind, upper_deck, at: vec2(x, y), clockwise: false };
    use OuterKind::*;
    assert!(with(way(Rungs, Some(0), -3.0, -12.0)).contains("engine"));
    assert!(with(way(Rungs, None, 7.0, 3.4)).contains("turret"));
    assert!(with(way(Rungs, None, 7.0, -3.0)).contains("window"));
    assert!(with(way(Stairs, Some(0), 7.0, 2.0)).contains("hatch"));
    assert!(with(way(Stairs, None, 6.0, 9.0)).contains("straight"));
    assert!(with(way(Rungs, Some(1), 7.0, -6.0)).contains("deck below"));
    assert_eq!(with(way(Rungs, None, 7.0, -6.0)), "");
    let mut plan = Floorplan::demo();
    plan.outer_ways.push(plan.outer_ways[0]);
    assert!(plan.outer_problems()[0].1.contains("outer way 0"));
}

#[test]
fn ships_with_stairs_can_still_be_left_over_the_ramp() {
    let mut world = World::with_ship(7, Floorplan::demo().build(1).unwrap());
    world.entities.debris = Store::default();
    let ship = world.spawn.on;
    world.spawn = Place { on: ship, deck: 1, pos: vec2(6.2, 2.5) };
    for door in world.entities.doors.values_mut() {
        (door.opening, door.open) = (true, 1.0);
    }
    let walls = world.entities.walls[ship].clone();
    world.join(P1);
    let me = world.player(P1).unwrap();
    // The platform starts right at the hull, so the stairs keep the ship a little away from it.
    run(&mut world, 3.0, &PlayerInput::default());
    assert_eq!(world.entities.walls[ship].0, walls.0);
    let still = world.entities.frames[ship].pos;
    run(&mut world, 1.0, &walk(1.0, 0.0));
    assert!(world.entities.frames[ship].pos.distance(still) < 0.01);
    let place = world.entities.places[me];
    assert!(place.on != ship && world.in_control(me), "{place:?}");
}

/// Beside the usual ship, whose rungs are at 6, -4, on the platform. `x` and `y` are relative to the ship.
fn on_platform(x: f32, y: f32) -> (World, Entity) {
    let mut world = World::demo(7);
    world.entities.debris = Store::default();
    let platform = world.surfaces().next().unwrap();
    world.join(P1);
    let me = world.player(P1).unwrap();
    let pos = vec2(x, y) - world.entities.frames[platform].pos.truncate();
    world.entities.places[me] = Place { on: platform, deck: 0, pos };
    (world, me)
}

fn jump_to(x: f32, y: f32) -> PlayerInput {
    PlayerInput { jump: true, ..walk(x, y) }
}

#[test]
fn people_grab_rungs_by_walking_or_jumping_at_them() {
    // Walking over the gap between the platform and the ship.
    for (y, holds) in [(-4.0, true), (-4.5, true), (-6.0, false), (-1.0, false)] {
        let (mut world, me) = on_platform(7.6, y);
        run(&mut world, 1.0, &walk(-1.0, 0.0));
        assert_eq!(world.is_climbing(me), holds, "walking at {y}");
    }
    // Jumping reaches further.
    for (y, holds) in [(-4.0, true), (-5.1, true), (-2.9, true), (-6.0, false), (-1.0, false)] {
        let (mut world, me) = on_platform(8.0, y);
        run(&mut world, 0.01, &jump_to(-1.0, 0.0));
        run(&mut world, 1.0, &walk(-1.0, 0.0));
        assert_eq!(world.is_climbing(me), holds, "jumping at {y}");
        if holds {
            // They end up on the rungs, on the way up.
            run(&mut world, 1.0, &climb(0.0, 1.0));
            assert!(world.is_on_rungs(me), "{y}");
            let place = world.entities.places[me];
            assert!((place.pos.y + 4.0).abs() < 0.1, "{y}: {place:?}");
        }
    }
    // Neither does anything for those who go past or away.
    let (mut world, me) = on_platform(7.6, -6.0);
    run(&mut world, 1.0, &walk(0.0, 1.0));
    assert!(!world.is_climbing(me) && world.in_control(me));
    let (mut world, me) = on_platform(7.6, -4.0);
    run(&mut world, 0.01, &jump_to(1.0, 0.0));
    run(&mut world, 0.5, &walk(1.0, 0.0));
    assert!(!world.is_climbing(me));
}

#[test]
fn rungs_can_be_left_by_jumping() {
    let (mut world, me) = on_platform(7.6, -4.0);
    run(&mut world, 1.0, &walk(-1.0, 0.0));
    run(&mut world, 0.5, &climb(0.0, 1.0));
    assert!(world.is_on_rungs(me));
    run(&mut world, 0.01, &PlayerInput { jump: true, ..climb(0.0, 1.0) });
    for _ in 0..30 {
        run(&mut world, 0.02, &climb(0.0, 1.0));
        assert!(!world.is_climbing(me), "they let go");
    }
}

#[test]
fn people_who_walk_off_the_roof_at_rungs_hold_on_to_them() {
    for (y, holds) in [(-6.2, true), (-5.8, true), (-1.0, false)] {
        let (mut world, me) = freighter();
        put(&mut world, me, Layout::ROOF, -5.5, y);
        for _ in 0..100 {
            run(&mut world, 0.02, &walk(-1.0, 0.0));
            if world.entities.bodies[me].is_overboard() {
                break;
            }
        }
        assert_eq!(world.is_climbing(me), holds, "{y}");
    }
    // Jumping off is still possible.
    let (mut world, me) = freighter();
    put(&mut world, me, Layout::ROOF, -6.3, -6.2);
    run(&mut world, 0.01, &jump_to(-1.0, 0.0));
    run(&mut world, 0.6, &walk(-1.0, 0.0));
    assert!(!world.is_climbing(me) && world.entities.bodies[me].is_lost());
}

#[test]
fn people_grab_ladders_inside_from_every_side() {
    let (world, _) = freighter();
    let layout = &world.entities.structures[world.spawn.on].layout;
    let ladder = *layout.stairs.iter().find(|s| s.kind == StairsKind::Ladder).unwrap();
    let middle = ladder.rect.center();
    for deck in [0, 1] {
        for (way, far) in
            [(ladder.down, 0.3), (-ladder.down, 0.3), (Vec2::X, 0.45), (Vec2::NEG_X, 0.45)]
        {
            for jumps in [false, true] {
                let (mut world, me) = freighter();
                let back = far + if jumps { 1.1 } else { 0.7 };
                let start = middle - way * back;
                let nav = &world.entities.structures[world.spawn.on].nav;
                let at = NavPoint { deck, pos: start };
                // There may be a wall.
                if nav.nearest(at).pos.distance(start) > 0.01 {
                    continue;
                }
                put(&mut world, me, deck, start.x, start.y);
                if jumps {
                    run(&mut world, 0.01, &jump_to(way.x, way.y));
                }
                let mut grabbed = false;
                let mut last = world.feet_z(me);
                for _ in 0..50 {
                    run(&mut world, 0.01, &walk(way.x, way.y));
                    let (place, feet) = (world.entities.places[me], world.feet_z(me));
                    assert!(world.in_control(me) && (feet - last).abs() < 0.25, "{last} to {feet}");
                    assert!(
                        !world.is_outside_ship(me) && !world.entities.bodies[me].is_overboard()
                    );
                    last = feet;
                    grabbed |= layout_has(&world, place);
                }
                println!("{deck} {way} {jumps}: {last}");
                assert!(
                    grabbed,
                    "deck {deck}, {way}, jumps: {jumps}, {:?}",
                    world.entities.places[me]
                );
                // Nobody fell to the floor below.
                assert!(deck == 1 || last > -2.4, "{way} {jumps}: {last}");
            }
        }
    }
}

/// On a ladder?
fn layout_has(world: &World, place: Place) -> bool {
    let layout = &world.entities.structures[place.on].layout;
    layout.stairs_at(place.deck, place.pos).is_some_and(|s| s.kind == StairsKind::Ladder)
}
