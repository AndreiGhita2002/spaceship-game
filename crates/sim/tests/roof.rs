//! People on the roofs of ships.

use std::collections::BTreeMap;

use glam::{Vec2, Vec3, vec2, vec3};
use sim::*;

const P1: PlayerId = PlayerId(1);

fn corners(points: &[(f32, f32)]) -> Vec<Corner> {
    points.iter().map(|(x, y)| Corner { at: vec2(*x, *y), bend: 0.0 }).collect()
}

fn part(min: (f32, f32), max: (f32, f32), height: f32, edge: RoofEdge) -> RoofPart {
    let outline = corners(&[min, (max.0, min.1), max, (min.0, max.1)]);
    RoofPart { outline, height, edge, material: None }
}

/// Alone on the ship with this roof.
fn aboard(roof: Roof) -> (World, Entity) {
    let mut world = World::demo(7);
    world.entities.debris = Store::default();
    let platform = world.surfaces().next().unwrap();
    world.remove(platform);
    let ship = world.spawn.on;
    let structure = world.entities.structures[ship].with_roof(Some(roof));
    world.entities.structures[ship] = structure;
    world.join(P1);
    let me = world.player(P1).unwrap();
    (world, me)
}

fn put(world: &mut World, me: Entity, x: f32, y: f32) {
    let place = &mut world.entities.places[me];
    (place.deck, place.pos) = (Layout::ROOF, vec2(x, y));
}

/// One with many things on it: at the rim, on top of each other, low ones, and steep ones.
fn crowded() -> Roof {
    let slope = |height, width| RoofEdge::Slope { height, width };
    let item = |kind, at, turn, size| RoofItem { kind, at, turn, size };
    Roof {
        parts: vec![
            part((-6.0, -4.0), (-3.0, 2.0), 1.6, RoofEdge::Flat),
            part((-5.4, -2.0), (-3.6, 1.0), 0.8, slope(0.3, 0.3)),
            part((-1.0, 0.0), (2.0, 3.0), 1.8, slope(1.2, 0.3)),
            part((3.0, -3.0), (4.6, -1.0), 0.1, RoofEdge::Flat),
            part((5.7, -9.0), (5.95, -6.0), 0.8, RoofEdge::Flat),
        ],
        items: vec![
            item(RoofItemKind::Dome, vec2(0.0, -4.0), 0.3, vec3(2.0, 2.0, 1.0)),
            item(RoofItemKind::Pipe, vec2(2.0, -6.5), 1.2, vec3(5.0, 0.4, 0.5)),
            item(RoofItemKind::Spire, vec2(-2.4, -1.0), 0.0, vec3(0.4, 0.4, 4.0)),
        ],
        ..Roof::default()
    }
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

fn jump(way: PlayerInput) -> PlayerInput {
    PlayerInput { jump: true, ..way }
}

fn crouch(way: PlayerInput) -> PlayerInput {
    PlayerInput { crouch: true, ..way }
}

fn tie() -> PlayerInput {
    PlayerInput { tie: true, ..Default::default() }
}

fn at(world: &World, me: Entity) -> Vec3 {
    world.entities.places[me].pos.extend(world.feet_z(me))
}

/// Climbing just below the rim, beside this place.
fn on_wall(world: &mut World, me: Entity, x: f32, y: f32) {
    put(world, me, x * 0.98, y * 0.98);
    let out = vec2(x, y).normalize();
    for _ in 0..200 {
        run(world, 0.01, &crouch(walk(out.x, out.y)));
        if world.is_climbing(me) {
            run(world, 0.8, &PlayerInput::default());
            return;
        }
    }
    panic!("never got to the wall from {:?}", world.entities.places[me]);
}

#[test]
fn people_get_up_from_the_wall_and_back_down() {
    let (mut world, me) = aboard(Roof::default());
    for (x, y) in [(6.0, -5.0), (-6.0, 3.0), (0.5, 10.0), (4.9, 8.9), (1.0, -10.0)] {
        on_wall(&mut world, me, x, y);
        let feet = world.feet_z(me);
        assert!((feet - 1.15).abs() < 0.02, "{feet}");
        let mut last = at(&world, me);
        for _ in 0..90 {
            run(&mut world, 0.01, &climb(0.0, 1.0));
            assert!(at(&world, me).distance(last) < 0.12, "from {last} to {}", at(&world, me));
            last = at(&world, me);
        }
        assert!(world.is_on_roof(me) && world.in_control(me) && !world.is_climbing(me));
        assert!((2.4..3.4).contains(&world.feet_z(me)), "{}", world.feet_z(me));
        run(&mut world, 1.0, &walk(-x, -y));
        assert!(world.is_on_roof(me));
    }
}

#[test]
fn whoever_walks_over_the_rim_falls_and_a_rope_catches_them() {
    for tied in [false, true] {
        let (mut world, me) = aboard(Roof::default());
        put(&mut world, me, 3.0, -5.0);
        if tied {
            run(&mut world, 0.01, &tie());
        }
        run(&mut world, 1.6, &walk(1.0, 0.0));
        assert!(world.entities.bodies[me].is_lost(), "{:?}", world.entities.places[me]);
        run(&mut world, 5.0, &PlayerInput::default());
        assert_eq!((world.alive(me), world.is_dangling(me)), (tied, tied));
        if tied {
            let hooks = &world.entities.ropes[me].hooks;
            assert!(hooks.len() > 1 && hooks[0].out == Vec2::ZERO);
            let rim = hooks.last().unwrap();
            assert!(rim.out.x > 0.9 && (rim.at.z - 2.5).abs() < 0.2, "{rim:?}");
            // All the way back.
            run(&mut world, 10.0, &climb(0.0, 1.0));
            assert!(world.is_on_roof(me) && world.in_control(me));
        }
    }
}

#[test]
fn hooks_are_left_behind_and_collected_on_the_roof() {
    let (mut world, me) = aboard(Roof::default());
    put(&mut world, me, 0.0, -8.0);
    run(&mut world, 0.01, &tie());
    run(&mut world, 2.5, &walk(0.0, 1.0));
    let hooks = world.entities.ropes[me].hooks.clone();
    assert!(hooks.len() >= 3, "{hooks:?}");
    let shape = world.entities.structures[world.spawn.on].roof.clone().unwrap();
    for hook in &hooks {
        assert!((shape.at(hook.at.truncate()).unwrap().0 - hook.at.z).abs() < 0.05, "{hook:?}");
    }
    run(&mut world, 2.5, &walk(0.0, -1.0));
    assert!(world.entities.ropes[me].hooks.len() <= 2);
    // None are left inside.
    let spawn = world.spawn;
    world.entities.places[me] = spawn;
    run(&mut world, 0.05, &PlayerInput::default());
    assert!(world.entities.ropes[me].hooks.is_empty());
}

#[test]
fn those_who_fall_onto_a_ship_land_on_its_roof() {
    let (mut world, me) = aboard(crowded());
    let shape = world.entities.structures[world.spawn.on].roof.clone().unwrap();
    let mut rng = Rng(5);
    for _ in 0..300 {
        let pos = vec2(rng.range(-5.9, 5.9), rng.range(-9.9, 5.0));
        put(&mut world, me, 0.0, -8.5);
        let since = world.tick;
        let body = &mut world.entities.bodies[me];
        body.climb = None;
        body.tumble = Some(Tumble { phase: Phase::Lost, since, back: false });
        world.entities.places[me].pos = pos;
        let nav = &world.entities.structures[world.spawn.on].nav;
        let floor = nav.height(NavPoint { deck: Layout::ROOF, pos });
        let body = &mut world.entities.bodies[me];
        (body.height, body.rise, body.vel) = (9.0 - floor, -1.0, Vec2::ZERO);
        run(&mut world, 3.5, &PlayerInput::default());
        assert!(
            world.is_on_roof(me) && world.in_control(me),
            "{pos}: {:?}",
            world.entities.places[me]
        );
        let place = world.entities.places[me];
        let (height, _) = shape.at(place.pos).unwrap();
        assert!((world.feet_z(me) - height).abs() < 0.02, "{place:?}");
    }
}

#[test]
fn people_stay_out_of_what_stands_on_the_roof_and_get_over_it() {
    let (mut world, me) = aboard(crowded());
    let shape = world.entities.structures[world.spawn.on].roof.clone().unwrap();
    let mut rng = Rng(8);
    put(&mut world, me, 0.0, -8.5);
    let mut way = Vec2::X;
    let mut visited = [false; 5];
    let mut last = at(&world, me);
    for i in 0..60_000 {
        if i % 45 == 0 {
            way = Vec2::from_angle(rng.range(0.0, std::f32::consts::TAU));
        }
        let mut input = walk(way.x, way.y);
        input.jump = i % 30 == 0;
        // Not over the rim.
        let ahead = world.entities.places[me].pos + way * 0.6;
        if shape.at(ahead).is_none() && !world.is_climbing(me) {
            way = -world.entities.places[me].pos.normalize();
            continue;
        }
        run(&mut world, 0.01, &input);
        let place = world.entities.places[me];
        let now = at(&world, me);
        assert!(world.is_on_roof(me), "{place:?} after {i}");
        assert!(now.distance(last) < 0.2, "from {last} to {now}");
        last = now;
        if world.is_climbing(me) || world.entities.bodies[me].in_air() {
            continue;
        }
        for item in shape.items().iter().filter(|item| item.top > now.z + 0.15) {
            assert!(item.shape.distance(place.pos) > 0.39, "in {item:?} at {now}");
        }
        for (number, part) in crowded().parts.iter().enumerate() {
            let [min, max] = [0, 2].map(|i| part.outline[i].at);
            let inside = place.pos.cmpgt(min).all() && place.pos.cmplt(max).all();
            visited[number] |= inside;
            let near = place.pos.clamp(min, max);
            let top = shape.at((near).lerp((min + max) * 0.5, 0.01)).unwrap().0;
            assert!(
                inside || top < now.z + 0.25 || near.distance(place.pos) > 0.39,
                "{number}: {now}"
            );
        }
    }
    // The last one is too narrow to stand on beside the rim.
    assert_eq!(visited[..4], [true; 4]);
}

#[test]
fn nobody_is_stuck_on_suggested_roofs() {
    // From everywhere on the wall to the roof, and from everywhere on the roof to the rim.
    let (mut blocked, mut fell) = (0, 0);
    for seed in 0..25 {
        let mut plan = Floorplan::demo();
        plan.suggest_roof(seed);
        let (mut world, me) = aboard(Roof::default());
        let layout = Layout { roof: Some(plan.roof.clone()), ..plan.build(1).unwrap() };
        let ship = world.spawn.on;
        world.remove(ship);
        let ship = world.add_ship(layout, Frame::default());
        let nav = world.entities.structures[ship].nav.clone();
        let mut rng = Rng(seed);
        for _ in 0..12 {
            let pos = vec2(rng.range(-9.0, 9.0), rng.range(-14.0, 14.0));
            let start = nav.nearest(NavPoint { deck: Layout::ROOF, pos });
            world.entities.places[me] = Place { on: ship, deck: Layout::ROOF, pos: start.pos };
            world.entities.bodies[me].climb = None;
            world.entities.bodies[me].tumble = None;
            world.entities.bodies[me].height = 0.0;
            // Over whatever is there, until that doesn't work. Large things can stand right at the rim.
            let mut way = Vec2::from_angle(rng.range(0.0, std::f32::consts::TAU));
            let mut there = false;
            let mut last = Vec2::MAX;
            for i in 0..3000 {
                if i % 400 == 399 {
                    way = Vec2::from_angle(rng.range(0.0, std::f32::consts::TAU));
                }
                // They only jump when something is in the way.
                let pos = world.entities.places[me].pos;
                let input = match i % 30 == 29 && pos.distance(last) < 0.1 {
                    true => jump(walk(way.x, way.y)),
                    // That would be a lunge.
                    false if world.entities.bodies[me].in_air() => walk(way.x, way.y),
                    false => crouch(walk(way.x, way.y)),
                };
                if i % 30 == 29 {
                    last = pos;
                }
                run(&mut world, 0.01, &input);
                there = world.is_climbing(me) && !world.is_on_roof(me);
                if there || world.entities.bodies[me].is_lost() {
                    break;
                }
            }
            // Some jump too far.
            if world.entities.bodies[me].is_lost() {
                fell += 1;
                continue;
            }
            assert!(there, "seed {seed}: from {start:?} {way} to {:?}", world.entities.places[me]);
            // And up again, if need be further along.
            let mut back = false;
            for i in 0..12 {
                run(&mut world, 1.0, &climb(0.0, 1.0));
                run(&mut world, 1.2, &climb(0.0, 1.0));
                back = world.is_on_roof(me);
                if back {
                    break;
                }
                blocked += i32::from(i == 0);
                run(&mut world, 0.6, &climb(1.0, 0.0));
            }
            assert!(back, "seed {seed}: {:?}", world.entities.places[me]);
        }
    }
    println!("{blocked} of 300 had to go further, and {fell} fell");
    assert!(fell < 60);
}

#[test]
fn crashes_knock_people_down_and_over_the_rim() {
    let crash = |x: f32, y: f32, severity: f32, crouching: bool| {
        let (mut world, me) = aboard(Roof::default());
        put(&mut world, me, x, y);
        run(&mut world, 0.05, &if crouching { crouch(walk(0.0, 0.0)) } else { walk(0.0, 0.0) });
        let ship = world.spawn.on;
        // From the side, at full speed.
        world.entities.columns = Store::default();
        let column = world.entities.spawn();
        world.entities.insert(column, Column { pos: vec2(16.0, 0.0), radius: 4.0 });
        world.entities.frames[ship].pos.x = 5.0;
        world.entities.frames[ship].vel.x = severity;
        for _ in 0..200 {
            run(&mut world, 0.01, &if crouching { crouch(walk(0.0, 0.0)) } else { walk(0.0, 0.0) });
            if world.entities.bodies[me].tumble.is_some() {
                break;
            }
        }
        let fell = world.entities.bodies[me].tumble.is_some();
        run(&mut world, 1.5, &PlayerInput::default());
        (fell, world.entities.bodies[me].is_lost() || !world.alive(me))
    };
    assert_eq!(crash(5.0, 0.0, 12.0, false), (true, true), "over the rim");
    assert!(crash(-5.0, 0.0, 12.0, false).0);
    assert!(!crash(-4.0, 0.0, 12.0, false).1, "it is far to the other side");
    assert!(!crash(4.0, 0.0, 0.5, false).0, "hardly noticed");
}

#[test]
fn people_inside_are_not_knocked_down() {
    let (mut world, me) = aboard(Roof::default());
    let ship = world.spawn.on;
    let column = world.entities.spawn();
    world.entities.insert(column, Column { pos: vec2(16.0, 0.0), radius: 4.0 });
    world.entities.frames[ship].pos.x = 5.0;
    world.entities.frames[ship].vel.x = 12.0;
    run(&mut world, 1.0, &PlayerInput::default());
    assert!(world.in_control(me));
}

#[test]
fn wrenches_reach_over_the_rim_and_through_no_roof() {
    let (mut world, me) = aboard(Roof::default());
    let ship = world.spawn.on;
    world.entities.walls[ship].0.iter_mut().for_each(|health| *health = 1);
    world.entities.machines.values_mut().for_each(|machine| machine.health = 1.0);
    put(&mut world, me, 5.9, 0.0);
    let target = world.repairable(me, vec2(6.0, 0.0));
    let Some(Target::Segment(_, number)) = target else { panic!("{target:?}") };
    let layout = &world.entities.structures[ship].layout;
    let (deck, segment) = layout.segments().nth(number).unwrap();
    assert!(deck == 0 && segment.hull);
    // Above the battery and inner walls.
    put(&mut world, me, -2.3, -7.0);
    assert_eq!(world.repairable(me, vec2(-2.3, -7.0)), None);
}

#[test]
fn shots_hit_the_roof_and_what_is_on_it() {
    let (world, me) = {
        let (mut world, me) = aboard(crowded());
        put(&mut world, me, 0.0, -8.0);
        (world, me)
    };
    let place = world.entities.places[me];
    let space = world.space(&world.entities.frames[place.on]).only(place.on);
    let shot = |from: Vec3, dir: Vec3| {
        let met = space.cast(from, dir, 50.0, Line::Shot { past: None });
        assert!(met.is_none_or(
            |met| matches!(met.what, Thing::Roof | Thing::OnRoof) && met.deck == Layout::ROOF
        ));
        met.map_or(50.0, |met| met.distance)
    };
    let from = vec3(0.0, -8.0, 4.0);
    // The dome is a box, turned a little.
    let hit = shot(from, Vec3::Y);
    assert!((2.6..3.1).contains(&hit), "{hit}");
    let down = shot(from, Vec3::NEG_Z);
    assert!((down - 0.7).abs() < 0.02, "{down}");
    let over = shot(vec3(0.0, -8.0, 9.0), Vec3::Y);
    assert_eq!(over, 50.0);
    // They see over low things, and not through high ones.
    let sees = |dir: Vec2| space.level(world.eyes(me), dir, 50.0, Cover::Low);
    assert_eq!(sees(vec2(1.0, 0.0)), 50.0);
    assert!(sees((vec2(-4.5, 0.0) - place.pos).normalize()) < 6.5);
}

#[test]
fn climbing_over_things_survives_saving() {
    let (mut world, me) = aboard(crowded());
    put(&mut world, me, -2.5, -3.0);
    run(&mut world, 0.01, &tie());
    run(&mut world, 0.3, &walk(-1.0, 0.0));
    run(&mut world, 0.2, &jump(walk(-1.0, 0.0)));
    assert!(world.is_climbing(me));
    let saved = serde_json::to_string(&world).unwrap();
    let mut loaded: World = serde_json::from_str(&saved).unwrap();
    assert_eq!(loaded, world);
    for world in [&mut world, &mut loaded] {
        run(world, 4.0, &PlayerInput::default());
    }
    assert!(
        loaded == world && !world.is_climbing(me) && world.feet_z(me) > 3.9,
        "{}",
        world.feet_z(me)
    );
}

/// They hear steps through the roof, but only see and shoot those whom nothing hides.
#[test]
fn enemies_inside_hear_people_on_the_roof_but_do_not_see_them() {
    let (mut world, me) = aboard(Roof::default());
    let spawn = world.spawn;
    let guard = world.add_guard(creatures::human(), spawn.on, [spawn.point(); 2], Item::Rifle);
    put(&mut world, me, spawn.pos.x, spawn.pos.y);
    let full = world.entities.crews[guard].shooting.loaded;
    let mut heard = false;
    for i in 0..20 {
        let way = if i % 2 == 0 { walk(0.0, 1.0) } else { walk(0.0, -1.0) };
        run(&mut world, 0.7, &way);
        assert!(world.sees(guard, me).is_none());
        // The hatches are closed.
        assert_ne!(world.entities.places[guard].deck, Layout::ROOF);
        heard |= world.entities.minds[guard].mood == Mood::Searching;
    }
    assert!(heard);
    assert_eq!(world.entities.crews[guard].shooting.loaded, full);
    // Up there they fight like anywhere.
    let place = world.entities.places[me];
    world.entities.places[guard] = Place { pos: place.pos + vec2(0.0, 5.0), ..place };
    world.entities.bodies[guard].facing = -std::f32::consts::FRAC_PI_2;
    run(&mut world, 3.0, &PlayerInput::default());
    assert_eq!(world.entities.minds[guard].mood, Mood::Fighting(me));
    assert_ne!(world.entities.crews[guard].shooting.loaded, full);
}
