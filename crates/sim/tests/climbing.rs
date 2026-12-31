//! On the outside of ships.

use std::collections::BTreeMap;

use glam::{Vec2, vec2, vec3};
use sim::*;

const P1: PlayerId = PlayerId(1);

/// Someone on the ramp of the open hatch, on the starboard side, and nothing else around.
fn on_ramp() -> (World, Entity) {
    let mut world = World::demo(7);
    world.entities.debris = Store::default();
    let platform = world.surfaces().next().unwrap();
    world.remove(platform);
    for door in world.entities.doors.values_mut() {
        (door.opening, door.open) = (true, 1.0);
    }
    world.join(P1);
    let me = world.player(P1).unwrap();
    let place = &mut world.entities.places[me];
    (place.deck, place.pos) = (1, vec2(6.9, 3.6));
    (world, me)
}

fn run(world: &mut World, seconds: f32, input: &PlayerInput) -> Vec<Event> {
    let inputs = BTreeMap::from([(P1, input.clone())]);
    (0..(seconds * TICK_RATE as f32) as u32).flat_map(|_| world.step(&inputs)).collect()
}

fn climb(right: f32, up: f32) -> PlayerInput {
    PlayerInput { climb: vec2(right, up), ..Default::default() }
}

/// Someone who just got out onto the hull, astern of the hatch.
fn on_hull() -> (World, Entity) {
    let (mut world, me) = on_ramp();
    let out = PlayerInput { movement: vec2(0.0, -1.0), crouch: true, ..Default::default() };
    run(&mut world, 1.0, &out);
    assert!(world.is_climbing(me), "{:?}", world.entities.places[me]);
    // Clear of the hatch.
    run(&mut world, 1.5, &climb(-1.0, 0.0));
    (world, me)
}

/// As far up the wall as they get without going over its edge.
fn to_the_top(world: &mut World, me: Entity) {
    for _ in 0..12 * TICK_RATE {
        if world.is_climbing(me) && world.feet_z(me) > 1.1 {
            return;
        }
        run(world, 0.02, &climb(0.0, 1.0));
    }
    panic!("stuck at {}, climbing: {}", world.feet_z(me), world.is_climbing(me));
}

fn away(world: &World, me: Entity) -> f32 {
    let place = world.entities.places[me];
    let outline = &world.entities.structures[place.on].layout.outline;
    let sides = outline.iter().zip(outline.iter().cycle().skip(1));
    let distance = |(a, b): (&Vec2, &Vec2)| {
        let along = (place.pos - *a).dot(*b - *a) / a.distance_squared(*b);
        place.pos.distance(a.lerp(*b, along.clamp(0.0, 1.0)))
    };
    sides.map(distance).fold(f32::MAX, f32::min)
}

/// Without anything in their hands, and with these parts gone.
fn without(world: &mut World, me: Entity, parts: &[&str]) {
    for name in parts {
        let part = world.entities.anatomies[me].part(name).unwrap();
        world.sever(me, part, Vec2::ZERO);
    }
}

#[test]
fn people_climb_out_of_a_hatch_and_all_around_the_ship() {
    let (mut world, me) = on_ramp();
    assert!(world.can_climb_out(me));
    let (mut world, me) = {
        let away = PlayerInput { movement: vec2(0.0, -1.0), ..Default::default() };
        run(&mut world, 1.0, &away);
        assert!(world.entities.bodies[me].is_lost(), "nobody holds on without wanting to");
        on_hull()
    };
    let start = world.entities.places[me].pos;
    let at = |world: &World| world.entities.places[me].pos.extend(world.feet_z(me));
    let mut last = at(&world);
    let mut corners = 0;
    let mut facing = world.entities.bodies[me].facing;
    let mut around = false;
    for _ in 0..80 * TICK_RATE {
        // To the right for whoever faces the wall is towards the bow here.
        run(&mut world, 1.0 / 60.0 + 1e-4, &climb(1.0, 0.0));
        let place = world.entities.places[me];
        assert!(world.is_climbing(me), "{place:?}");
        let now = at(&world);
        assert!(now.distance(last) < 0.06, "from {last} to {now}");
        assert!(away(&world, me) < 2.8 && away(&world, me) > 0.48, "{place:?}");
        last = now;
        let turned = (world.entities.bodies[me].facing - facing).abs();
        if turned > 1e-4 {
            corners += 1;
        }
        facing = world.entities.bodies[me].facing;
        around |= place.pos.x < -6.0;
        if around && place.pos.distance(start) < 0.1 {
            break;
        }
    }
    let end = world.entities.places[me].pos;
    assert!(around && end.distance(start) < 0.1, "{end}, back at {start}");
    assert!(corners > 60, "it turned slowly around the curved corner");
}

#[test]
fn walls_end_and_bodies_stay_off_the_engines() {
    let (mut world, me) = on_hull();
    to_the_top(&mut world, me);
    let high = world.feet_z(me);
    assert!((0.8..1.4).contains(&high), "{high}");
    assert_eq!(world.entities.places[me].deck, 0, "beside the upper deck");
    run(&mut world, 6.0, &climb(0.0, -1.0));
    assert!((world.feet_z(me) + 2.5).abs() < 0.01 && world.is_climbing(me));
    // Above the engines, and then down.
    to_the_top(&mut world, me);
    while world.entities.places[me].pos.y > -10.4 || world.entities.places[me].pos.x > 3.2 {
        run(&mut world, 0.05, &climb(-1.0, 0.0));
    }
    run(&mut world, 6.0, &climb(0.0, -1.0));
    let place = world.entities.places[me];
    assert_eq!(place.deck, 0, "the engine is in the way: {place:?}");
    // Around it that works.
    run(&mut world, 3.0, &climb(-1.0, 0.0));
    run(&mut world, 6.0, &climb(0.0, -1.0));
    assert_eq!(world.entities.places[me].deck, 1);
}

#[test]
fn people_get_back_in_through_hatches_and_holes() {
    let (mut world, me) = on_hull();
    let interact = PlayerInput { interact: true, ..Default::default() };
    assert_eq!(world.way_in(me), None);
    // Towards the hatch.
    while world.way_in(me).is_none() {
        run(&mut world, 0.02, &climb(1.0, 0.0));
    }
    run(&mut world, 0.02, &interact);
    run(&mut world, 1.0, &PlayerInput::default());
    let place = world.entities.places[me];
    assert!(!world.is_climbing(me) && place.pos.x < 6.0, "{place:?}");
    assert_eq!(world.entities.bodies[me].height, 0.0);

    // Out again, up, and through a hole in the upper deck.
    let (mut world, me) = on_hull();
    run(&mut world, 3.0, &climb(0.0, 1.0));
    assert_eq!(world.way_in(me), None);
    let ship = world.entities.places[me].on;
    let at = world.entities.places[me].pos;
    let layout = world.entities.structures[ship].layout.clone();
    let beside = |(_, (deck, segment)): &(usize, (usize, &Segment))| {
        *deck == 0 && segment.hull && segment.middle().distance(at) < 1.0
    };
    let (number, _) = layout.segments().enumerate().find(beside).unwrap();
    world.entities.walls[ship].0[number] = 0;
    run(&mut world, 0.02, &interact);
    run(&mut world, 1.5, &PlayerInput::default());
    let place = world.entities.places[me];
    assert!(!world.is_climbing(me) && place.deck == 0 && place.pos.x < 6.0, "{place:?}");
}

#[test]
fn letting_go_is_deadly_unless_they_catch_the_hull() {
    for catches in [false, true] {
        let (mut world, me) = on_hull();
        run(&mut world, 3.0, &climb(0.0, 1.0));
        let jump = PlayerInput { jump: true, crouch: true, ..Default::default() };
        run(&mut world, 0.02, &jump);
        assert!(world.entities.bodies[me].is_lost());
        // Still holding it doesn't count.
        run(&mut world, 0.1, &PlayerInput { crouch: true, ..Default::default() });
        assert!(world.entities.bodies[me].is_lost());
        run(&mut world, 0.05, &PlayerInput::default());
        run(&mut world, 0.5, &PlayerInput { crouch: catches, ..Default::default() });
        assert_eq!(world.is_climbing(me), catches);
        run(&mut world, 4.0, &PlayerInput::default());
        assert_eq!(world.alive(me), catches);
        if catches {
            assert!((away(&world, me) - 0.5).abs() < 0.02, "pulled themselves to the wall");
        }
    }
}

#[test]
fn missing_and_busy_limbs_slow_climbers_down_but_never_stop_them() {
    let speed = |parts: &[&str], slot: Option<usize>| {
        let (mut world, me) = on_hull();
        without(&mut world, me, parts);
        run(&mut world, 0.02, &PlayerInput { slot, ..Default::default() });
        let from = world.feet_z(me);
        run(&mut world, 1.0, &climb(0.0, 1.0));
        assert!(world.is_climbing(me));
        world.feet_z(me) - from
    };
    let whole = speed(&[], None);
    let one = speed(&["left arm"], None);
    let none = speed(&["left arm", "right arm"], None);
    let nothing = speed(&["left arm", "right arm", "left leg", "right leg"], None);
    assert!(
        whole > one && one > none && none > nothing && nothing > 0.15,
        "{one} {none} {nothing}"
    );
    let wrench = speed(&[], Some(4));
    assert!(wrench < whole && wrench > 0.3, "{wrench}");
    assert_eq!(speed(&[], Some(2)), 0.0, "the rifle needs both hands");
    assert_eq!(speed(&["left arm"], Some(4)), 0.0);

    // Getting hold of the hull takes a hand, so they put it away by themselves.
    let (mut world, me) = on_ramp();
    run(&mut world, 0.02, &PlayerInput { slot: Some(2), ..Default::default() });
    let out = PlayerInput { movement: vec2(0.0, -1.0), crouch: true, ..Default::default() };
    run(&mut world, 1.0, &out);
    assert!(world.is_climbing(me) && world.entities.crews[me].selected == HANDS);
}

#[test]
fn climbers_dont_notice_the_ship_move() {
    let ((mut still, me), (mut moving, _)) = (on_hull(), on_hull());
    let ship = moving.entities.places[me].on;
    for tick in 0..240 {
        let frame = &mut moving.entities.frames[ship];
        *frame = Frame { vel: vec3(0.0, 9.0, 0.0), turn_rate: 0.5, ..*frame };
        let input = climb(1.0, if tick < 120 { 1.0 } else { -0.3 });
        run(&mut still, 1.0 / 60.0 + 1e-4, &input);
        run(&mut moving, 1.0 / 60.0 + 1e-4, &input);
    }
    assert!(moving.entities.frames[ship].heading > 1.0);
    assert_eq!(still.entities.places[me], moving.entities.places[me]);
    assert_eq!(still.entities.bodies[me], moving.entities.bodies[me]);
}

#[test]
fn the_dead_let_go() {
    let (mut world, me) = on_hull();
    world.hurt(me, 0, 1000.0, Vec2::ZERO);
    run(&mut world, 1.0, &climb(1.0, 0.0));
    assert!(!world.is_climbing(me) && world.feet_z(me) < -3.0);
}

#[test]
fn climbers_reach_the_wall_but_not_what_is_behind_it() {
    let (mut world, me) = on_hull();
    let ship = world.entities.places[me].on;
    let hatch = (world.in_reach(me)).filter(|(_, usable)| *usable != Usable::Hatch);
    assert_eq!(hatch, None);
    // From outside too, all the way.
    let wall = world.repairable(me, vec2(6.0, 0.0));
    assert_eq!(wall, None, "nothing is broken");
    let layout = world.entities.structures[ship].layout.clone();
    let at = world.entities.places[me].pos;
    let beside = |(_, (deck, segment)): &(usize, (usize, &Segment))| {
        *deck == 1 && segment.hull && segment.middle().distance(at) < 1.0
    };
    let (number, _) = layout.segments().enumerate().find(beside).unwrap();
    world.entities.walls[ship].0[number] = 40;
    let fix = PlayerInput { fire: true, slot: Some(4), ..Default::default() };
    run(&mut world, 8.0, &fix);
    assert_eq!(world.state(Target::Segment(ship, number)), 1.0);
}

#[test]
fn climbing_survives_saving() {
    let (mut world, me) = on_hull();
    run(&mut world, 0.5, &climb(0.4, 1.0));
    let saved = serde_json::to_string(&world).unwrap();
    let mut loaded: World = serde_json::from_str(&saved).unwrap();
    assert_eq!(loaded, world);
    for world in [&mut world, &mut loaded] {
        run(world, 1.0, &climb(-1.0, 0.3));
    }
    assert!(loaded == world && world.is_climbing(me));
}

#[test]
fn nonsense_from_clients_does_not_move_climbers() {
    let (mut world, me) = on_hull();
    let at = |world: &World| world.entities.places[me].pos.extend(world.feet_z(me));
    let before = at(&world);
    run(&mut world, 0.1, &climb(f32::NAN, f32::INFINITY));
    assert_eq!(at(&world), before);
    run(&mut world, 0.1, &climb(0.0, 1e9));
    assert!(at(&world).distance(before) < 0.3);
}

/// Something hits the ship at this speed, from starboard or port.
fn crash(world: &mut World, side: f32, speed: f32, input: &PlayerInput) {
    let ship = world.entities.ships.entities().next().unwrap();
    let frame = &mut world.entities.frames[ship];
    frame.vel = vec3(side * speed, 0.0, 0.0);
    let column = world.entities.spawn();
    let pos = vec2(side * 8.02, -2.0);
    world.entities.insert(column, Column { pos, radius: 2.0 });
    let events = run(world, 0.1, input);
    assert!(events.iter().any(|event| matches!(event, Event::Impact { .. })));
    world.entities.despawn(column);
    // It doesn't matter for them whether the ship keeps moving.
    world.entities.frames[ship].vel = Default::default();
}

#[test]
fn impacts_throw_people_off_by_how_hard_and_from_where_they_are() {
    let brace = PlayerInput { crouch: true, ..Default::default() };
    let holds = |side: f32, speed: f32, input: &PlayerInput| {
        // They are on the starboard side.
        let (mut world, me) = on_hull();
        let before = world.feet_z(me);
        run(&mut world, 1.0, &climb(0.0, 1.0));
        run(&mut world, 0.1, input);
        crash(&mut world, side, speed, input);
        assert!(world.is_climbing(me) || world.entities.bodies[me].is_lost());
        assert!(world.feet_z(me) >= before - 0.1);
        if !world.is_climbing(me) {
            assert!(world.entities.bodies[me].vel.x > 0.0, "away from the ship");
        }
        world.is_climbing(me)
    };
    let still = PlayerInput::default();
    assert!(holds(1.0, 2.2, &still), "soft bumps don't throw anyone off");
    assert!(!holds(1.0, 4.5, &still));
    assert!(holds(1.0, 4.5, &brace), "bracing is enough for whoever flies slowly");
    assert!(!holds(1.0, 24.0, &brace), "but not for the worst crashes");
    assert!(holds(-1.0, 24.0, &still), "only pressed against the hull");
}

fn tie() -> PlayerInput {
    PlayerInput { tie: true, ..Default::default() }
}

fn hooks(world: &World, me: Entity) -> usize {
    world.entities.ropes[me].hooks.len()
}

/// On the hull and tied in, as high as it goes.
fn tied() -> (World, Entity) {
    let (mut world, me) = on_hull();
    run(&mut world, 0.02, &tie());
    run(&mut world, 3.0, &climb(0.0, 1.0));
    (world, me)
}

#[test]
fn tying_in_takes_nothing_out_of_their_hands() {
    let (mut world, me) = on_ramp();
    run(&mut world, 0.02, &PlayerInput { slot: Some(4), ..Default::default() });
    run(&mut world, 0.02, &tie());
    assert_eq!(world.entities.crews[me].held(), Some(Item::Wrench));
    assert_eq!(hooks(&world, me), 0, "it needs none on a floor");
    assert!(world.rope_left(me).unwrap() > 20.0);
    run(&mut world, 0.02, &tie());
    assert_eq!(world.rope_left(me), None);
}

#[test]
fn hooks_are_placed_and_collected_along_the_way() {
    let (mut world, me) = tied();
    let few = hooks(&world, me);
    let start = world.entities.places[me].pos;
    // Around the curved corner at the bow.
    let mut most = few;
    while world.entities.places[me].pos.x > 1.5 {
        run(&mut world, 0.1, &climb(1.0, 0.0));
        most = most.max(hooks(&world, me));
        let rope = &world.entities.ropes[me];
        let last = rope.hooks.last().unwrap().at;
        assert!(last.distance(world.harness(me)) < 3.2);
    }
    assert!((few + 4..=14).contains(&most), "from {few} to {most}");
    let left = world.rope_left(me).unwrap();
    assert!((3.0..22.0).contains(&left), "{left}");
    // And back.
    while world.entities.places[me].pos.distance(start) > 0.3 {
        run(&mut world, 0.1, &climb(-1.0, 0.0));
    }
    assert!(hooks(&world, me) <= few + 1, "{}", hooks(&world, me));
    // Back on a floor there are none.
    while world.way_in(me).is_none() {
        run(&mut world, 0.02, &climb(0.3, -1.0));
    }
    run(&mut world, 0.02, &PlayerInput { interact: true, ..Default::default() });
    run(&mut world, 1.0, &PlayerInput::default());
    assert_eq!((world.is_climbing(me), hooks(&world, me)), (false, 0));
}

#[test]
fn the_rope_moves_along_all_around_the_ship() {
    let (mut world, me) = tied();
    let first = world.entities.ropes[me].hooks[0];
    for tick in 0..70 * TICK_RATE {
        let before = world.entities.places[me].pos;
        run(&mut world, 1.0 / 60.0 + 1e-4, &climb(-1.0, 0.0));
        assert!(world.entities.places[me].pos != before, "stuck at {before} after {tick}");
        let rope = &world.entities.ropes[me];
        let ends = rope.hooks.windows(2).map(|pair| pair[0].at.distance(pair[1].at));
        let last = rope.hooks.last().unwrap().at.distance(world.harness(me));
        assert!(last < 3.6 && ends.sum::<f32>() + last < 30.01, "{last}");
    }
    assert!(!world.entities.ropes[me].hooks.contains(&first));
    assert!(hooks(&world, me) > 5);
    // It still catches them.
    world.knock_down(me, vec2(1.0, 0.0), 0.0);
    run(&mut world, 5.0, &PlayerInput::default());
    assert!(world.alive(me) && world.is_dangling(me));
}

#[test]
fn nobody_unties_themselves_while_hanging() {
    let (mut world, me) = tied();
    run(&mut world, 0.02, &PlayerInput { jump: true, ..Default::default() });
    for _ in 0..5 {
        run(&mut world, 0.3, &PlayerInput::default());
        run(&mut world, 0.02, &tie());
        assert!(world.is_dangling(me));
    }
    to_the_top(&mut world, me);
    run(&mut world, 0.02, &tie());
    assert_eq!(world.rope_left(me), None, "but it works on the wall");
}

#[test]
fn climbers_get_over_and_past_thrusters() {
    // Next to the one at the stern, and then the one at the bow.
    for (way, target) in [(-1.0, vec2(6.0, -8.5)), (1.0, vec2(5.9, 6.8))] {
        let (mut world, me) = on_hull();
        to_the_top(&mut world, me);
        while (world.entities.places[me].pos.y - target.y) * way < -0.05 {
            run(&mut world, 0.02, &climb(way, 0.0));
        }
        // Down over it.
        run(&mut world, 5.0, &climb(0.0, -1.0));
        assert_eq!(world.entities.places[me].deck, 1);
        assert!(away(&world, me) > 0.9, "in front of it: {}", away(&world, me));
        // Past it.
        run(&mut world, 2.0, &climb(way, 0.0));
        assert!((away(&world, me) - 0.5).abs() < 0.03 && world.is_climbing(me));
        // And over it, back up.
        run(&mut world, 2.0, &climb(-way, 0.0));
        to_the_top(&mut world, me);
        assert_eq!(world.entities.places[me].deck, 0);
    }
}

/// Whether they are in the hull.
fn inside(world: &World, me: Entity) -> bool {
    let place = world.entities.places[me];
    let layout = &world.entities.structures[place.on].layout;
    layout.covers(place.pos) && world.feet_z(me) > -4.0
}

#[test]
fn the_rope_catches_people_who_can_climb_back() {
    let all = ["left arm", "right arm", "left leg", "right leg"];
    for lost in [&all[..0], &all[..1], &all[..2], &all[..]] {
        let (mut world, me) = tied();
        without(&mut world, me, lost);
        world.knock_down(me, vec2(6.0, 1.0), 1.0);
        let mut last = world.harness(me);
        for _ in 0..8 * TICK_RATE {
            run(&mut world, 1.0 / 60.0 + 1e-4, &PlayerInput::default());
            let now = world.harness(me);
            assert!(now.distance(last) < 0.35, "from {last} to {now}");
            last = now;
        }
        assert!(world.alive(me) && world.is_dangling(me) && !inside(&world, me));
        let place = world.entities.places[me];
        assert!(world.entities.bodies[me].vel.length() < 0.5, "it comes to rest");
        let hook = world.entities.ropes[me].hooks.last().unwrap().at;
        assert!(world.harness(me).z < hook.z && hook.z - world.harness(me).z < 4.0, "{place:?}");

        to_the_top(&mut world, me);
    }
}

#[test]
fn people_who_step_over_an_edge_are_caught_there() {
    let (mut world, me) = on_ramp();
    run(&mut world, 0.02, &tie());
    run(&mut world, 1.0, &PlayerInput { movement: vec2(0.0, -1.0), ..Default::default() });
    assert!(world.entities.bodies[me].is_lost());
    run(&mut world, 6.0, &PlayerInput::default());
    assert!(world.alive(me) && world.is_dangling(me) && !inside(&world, me));
    // Further down, and up again.
    let before = world.feet_z(me);
    run(&mut world, 1.0, &climb(0.0, -1.0));
    assert!(world.feet_z(me) < before - 0.7);
    to_the_top(&mut world, me);
}

#[test]
fn when_a_hook_fails_the_one_before_catches() {
    let (mut world, me) = tied();
    run(&mut world, 5.0, &climb(-1.0, 0.0));
    let ship = world.entities.places[me].on;
    world.knock_down(me, vec2(3.0, 0.0), 0.0);
    run(&mut world, 5.0, &PlayerInput::default());
    let (count, before) = (hooks(&world, me), world.feet_z(me));
    assert!(count >= 3 && world.is_dangling(me));
    let fail = |world: &mut World| {
        let segment = world.entities.ropes[me].hooks.last().unwrap().segment.unwrap();
        world.entities.walls[ship].0[segment] = 0;
    };
    fail(&mut world);
    run(&mut world, 5.0, &PlayerInput::default());
    assert!(hooks(&world, me) < count && world.is_dangling(me) && world.alive(me));
    assert!(world.feet_z(me) < before - 0.5, "{} {before}", world.feet_z(me));
    // Until there are none.
    while hooks(&world, me) > 0 {
        fail(&mut world);
        run(&mut world, 0.05, &PlayerInput::default());
    }
    run(&mut world, 6.0, &PlayerInput::default());
    assert!(!world.alive(me));
}

#[test]
fn the_rope_saves_people_from_the_worst_crash() {
    let (mut world, me) = tied();
    crash(&mut world, 1.0, 24.0, &PlayerInput::default());
    assert!(world.entities.bodies[me].is_lost());
    run(&mut world, 1.0, &PlayerInput::default());
    let saved = serde_json::to_string(&world).unwrap();
    let mut loaded: World = serde_json::from_str(&saved).unwrap();
    assert!(loaded == world && world.is_dangling(me));
    // Again while they hang there.
    for world in [&mut world, &mut loaded] {
        crash(world, 1.0, 24.0, &PlayerInput::default());
        run(world, 8.0, &PlayerInput::default());
        assert!(world.alive(me) && world.is_dangling(me) && !inside(world, me));
    }
    assert!(loaded == world);
}

#[test]
fn limbs_hold_on_to_the_wall_and_never_jump() {
    for plan in creatures::ALL {
        let name = plan().name.clone();
        let (mut world, me) = on_ramp();
        world.crew = plan().into();
        world.respawn(P1);
        let me = world.player(P1).unwrap_or(me);
        let place = &mut world.entities.places[me];
        (place.deck, place.pos) = (1, vec2(6.9, 3.6));
        let out = PlayerInput { movement: vec2(0.0, -1.0), crouch: true, ..tie() };
        run(&mut world, 0.02, &out);
        run(&mut world, 1.0, &PlayerInput { tie: false, ..out });
        run(&mut world, 1.0, &climb(-1.0, 0.0));
        assert!(world.is_climbing(me), "{name}");
        let mut last = world.pose(me, 0.0).ends;
        for tick in 0..400 {
            let input = climb(if tick < 200 { 1.0 } else { -0.3 }, (tick as f32 * 0.03).sin());
            run(&mut world, 1.0 / 60.0 + 1e-4, &input);
            let pose = world.pose(me, 0.0);
            let deepest = pose.ends.iter().map(|end| end.x).fold(f32::MAX, f32::min);
            assert!(world.entities.places[me].pos.y > 3.9 || deepest > 6.1, "{name}: {deepest}");
            for (end, before) in pose.ends.iter().zip(&last) {
                assert!(end.distance(*before) < 0.25, "{name}: from {before} to {end}");
            }
            last = pose.ends;
        }
        // Shots hit what is drawn, so there has to be something to draw. Not above the ramp.
        run(&mut world, 4.0, &climb(-1.0, 0.0));
        run(&mut world, 0.02, &PlayerInput { jump: true, ..Default::default() });
        run(&mut world, 1.0, &PlayerInput::default());
        assert!(world.is_dangling(me));
        assert!(world.pose(me, 0.0).ends.iter().all(|end| end.is_finite()));
    }
}
