//! What those who guard a place see, hear, think and do.

use std::{collections::BTreeMap, f32::consts::PI};

use glam::{Vec2, Vec3, vec2};
use sim::*;

const P1: PlayerId = PlayerId(1);

struct Arena {
    world: World,
    floor: Entity,
    me: Entity,
}

impl Arena {
    /// A large floor with nothing but these walls, and a player at `pos`.
    fn new(pos: Vec2, walls: &[(Vec2, Vec2, BlockKind)]) -> Self {
        let mut world = World::demo(7);
        world.entities.debris = Store::default();
        for surface in world.surfaces().collect::<Vec<_>>() {
            world.remove(surface);
        }
        let hull = Rect::new(Vec2::splat(-20.0), Vec2::splat(20.0));
        let mut deck = Deck::default();
        for (a, b, kind) in walls {
            let ends = [*a, *b];
            let segment = Segment {
                ends,
                bend: 0.0,
                past: [0.0; 2],
                kind: *kind,
                hull: false,
                wall: sim::WallKind::Standard,
                wear: 0.5,
                materials: [None; 2],
            };
            deck.segments.push(segment);
        }
        let outline = hull.corners().to_vec();
        let layout = Layout {
            seed: 0,
            outline,
            hull,
            decks: vec![deck],
            stairs: Vec::new(),
            outer_ways: Vec::new(),
            roof: None,
            burrow: None,
        };
        let floor = world.entities.spawn();
        world.entities.insert(floor, Frame::at(Vec3::new(200.0, 0.0, -2.6)));
        world.entities.insert(floor, Walls::whole(&layout));
        world.entities.insert(floor, Structure::new(layout));
        world.spawn = Place { on: floor, deck: 0, pos };
        world.join(P1);
        let me = world.player(P1).unwrap();
        world.entities.places[me].pos = pos;
        Self { world, floor, me }
    }

    /// Stands still, and looks along +X.
    fn guard(&mut self, pos: Vec2, gun: Item) -> Entity {
        let at = NavPoint { deck: 0, pos };
        let guard = self.world.add_guard(creatures::human(), self.floor, [at, at], gun);
        self.world.entities.npcs.remove(guard);
        guard
    }

    fn run(&mut self, seconds: f32, input: PlayerInput) -> Vec<Event> {
        let inputs = BTreeMap::from([(P1, input)]);
        (0..(seconds / DT) as u32).flat_map(|_| self.world.step(&inputs)).collect()
    }

    fn mood(&self, guard: Entity) -> Mood {
        self.world.entities.minds[guard].mood
    }
}

fn go(x: f32, y: f32) -> PlayerInput {
    PlayerInput { movement: vec2(x, y), ..Default::default() }
}

fn still() -> PlayerInput {
    PlayerInput::default()
}

fn crouched(input: PlayerInput) -> PlayerInput {
    PlayerInput { crouch: true, ..input }
}

#[test]
fn nobody_notices_what_is_behind_them_unless_they_hear_it() {
    let sneak = |input: PlayerInput, seconds: f32| {
        let mut arena = Arena::new(vec2(-9.0, 0.0), &[]);
        let guard = arena.guard(Vec2::ZERO, Item::Pistol);
        arena.run(seconds, input);
        let distance = arena.world.entities.places[arena.me].pos.x.abs();
        (arena.mood(guard), distance)
    };
    let (mood, distance) = sneak(crouched(go(1.0, 0.0)), 3.7);
    assert!(mood == Mood::Calm && distance < 2.0, "{mood:?} at {distance}");
    let (mood, distance) = sneak(go(1.0, 0.0), 1.0);
    assert!(mood != Mood::Calm && distance > 4.0, "{mood:?} at {distance}");
    assert_eq!(sneak(still(), 5.0).0, Mood::Calm);
}

#[test]
fn enemies_attack_whom_they_see() {
    for gun in [Item::Pistol, Item::Rifle, Item::Shotgun] {
        let mut arena = Arena::new(vec2(8.0, 0.0), &[]);
        let guard = arena.guard(Vec2::ZERO, gun);
        let events = arena.run(0.3, still());
        assert!(!events.iter().any(|event| matches!(event, Event::Shot { .. })), "not at once");
        let events = arena.run(6.0, still());
        assert_eq!(
            arena.mood(guard),
            if arena.world.alive(arena.me) { Mood::Fighting(arena.me) } else { arena.mood(guard) }
        );
        let hits = events.iter().filter(
            |event| matches!(event, Event::Hit { hit: Some((who, _)), .. } if *who == arena.me),
        );
        assert!(hits.count() > 0, "{gun:?}");
        assert!(arena.world.caused_by(&events[0]).is_none());
    }
}

#[test]
fn someone_crouching_behind_a_low_wall_is_hidden_and_can_be_shot_over_it() {
    let cover = (vec2(6.0, -2.0), vec2(6.0, 2.0), BlockKind::Cover);
    let mut arena = Arena::new(vec2(7.0, 0.0), &[cover]);
    let guard = arena.guard(Vec2::ZERO, Item::Rifle);
    arena.run(4.0, crouched(still()));
    assert_eq!(arena.mood(guard), Mood::Calm);
    // Standing up, both can shoot each other.
    let shoot = PlayerInput { aim: PI, slot: Some(2), fire: true, ..Default::default() };
    let events = arena.run(1.0, shoot);
    assert_ne!(arena.mood(guard), Mood::Calm);
    let hit = |who: Entity| {
        events
            .iter()
            .any(|event| matches!(event, Event::Hit { hit: Some((hit, _)), .. } if *hit == who))
    };
    assert!(hit(guard));
    // Crouching without anything in between does not help.
    let mut arena = Arena::new(vec2(7.0, 0.0), &[]);
    let guard = arena.guard(Vec2::ZERO, Item::Rifle);
    arena.run(1.5, crouched(still()));
    assert_eq!(arena.mood(guard), Mood::Fighting(arena.me));
}

/// The player runs behind a wall while an enemy looks, and then does something else.
fn disappears(then: PlayerInput) -> (Arena, Entity) {
    let wall = |from: f32| (vec2(from, 3.0), vec2(from + 4.0, 3.0), BlockKind::Wall);
    let post = |x: f32| (vec2(x, 11.0), vec2(x, 14.0), BlockKind::Wall);
    let mut arena =
        Arena::new(vec2(9.0, -1.0), &[wall(6.0), wall(2.0), wall(10.0), post(11.5), post(17.5)]);
    arena.world.entities.places[arena.me].pos = vec2(14.6, 0.5);
    let guard = arena.guard(vec2(3.0, 0.0), Item::Pistol);
    arena.run(1.0, still());
    assert_eq!(arena.mood(guard), Mood::Fighting(arena.me));
    arena.run(1.1, go(0.0, 1.0));
    assert!(arena.world.sees(guard, arena.me).is_none());
    arena.run(1.2, then);
    (arena, guard)
}

#[test]
fn enemies_guess_where_someone_went_from_what_they_saw() {
    let (arena, guard) = disappears(crouched(still()));
    let mind = &arena.world.entities.minds[guard];
    let guess = mind.suspect.unwrap().pos;
    assert!(guess.y > 4.5, "further on than where they were seen last: {guess}");

    // They can't know what the player really does there, if it is silent.
    let (other, guard) = disappears(crouched(go(-1.0, 0.0)));
    assert_eq!(other.world.entities.minds[guard].suspect.unwrap().pos, guess);
    assert_ne!(
        other.world.entities.places[other.me].pos,
        arena.world.entities.places[arena.me].pos
    );
    // But they hear someone run.
    let (other, guard) = disappears(go(-1.0, 0.0));
    let heard = other.world.entities.minds[guard].suspect.unwrap().pos;
    assert!(heard.distance(guess) > 0.5, "{heard}");
}

#[test]
fn enemies_search_and_calm_down_again() {
    let (mut arena, guard) = disappears(crouched(still()));
    let place = arena.world.entities.places[arena.me].on;
    arena.world.entities.places[arena.me] = Place { on: place, deck: 0, pos: vec2(-19.0, -19.0) };
    let mut looked_at = Vec::new();
    for _ in 0..60 {
        arena.run(1.0, crouched(still()));
        if let Some(suspect) = arena.world.entities.minds[guard].suspect {
            looked_at.push(suspect.pos);
        }
        looked_at.dedup();
    }
    assert!(looked_at.len() > 1, "{looked_at:?}");
    assert_eq!(arena.mood(guard), Mood::Calm, "{:?}", arena.world.entities.minds[guard]);
}

#[test]
fn enemies_wander_while_they_search_and_then_return_to_their_posts() {
    for seed in 0..8 {
        let mut world = World::demo(seed);
        world.entities.debris = Store::default();
        let on = world.surfaces().next().unwrap();
        let guards: Vec<Entity> = world.enemies().map(|(who, ..)| who).collect();
        // They all heard something at the way in.
        let suspect = Some(Place { on, deck: 0, pos: vec2(-4.75, -18.5) });
        for mind in world.entities.minds.values_mut() {
            *mind = Mind { mood: Mood::Searching, suspect, ..Default::default() };
        }
        let place = |world: &World, guard: Entity| world.entities.places[guard].pos;
        let mut walked = vec![0.0; guards.len()];
        let mut back = vec![false; guards.len()];
        for tick in 0..60 * 75 {
            let before: Vec<Vec2> = guards.iter().map(|guard| place(&world, *guard)).collect();
            world.step(&BTreeMap::new());
            for (i, guard) in guards.iter().enumerate() {
                let (now, mind) = (place(&world, *guard), &world.entities.minds[*guard]);
                let npc = &world.entities.npcs[*guard];
                if mind.mood == Mood::Searching && mind.tries > 0 {
                    walked[i] += now.distance(before[i]);
                }
                let post = |post: &Place| post.pos.distance(now) < 0.3;
                back[i] |= mind.mood == Mood::Calm && npc.patrol.iter().any(post);
                assert!(mind.mood == Mood::Calm || tick < 60 * 50, "seed {seed}: still searching");
            }
        }
        assert!(walked.iter().all(|way| *way > 8.0), "seed {seed}: {walked:?}");
        assert!(back.iter().all(|back| *back), "seed {seed}: {back:?}");
    }
}

#[test]
fn shots_bring_everyone_who_hears_them() {
    let mut arena = Arena::new(vec2(-15.0, 0.0), &[]);
    let guard = arena.guard(Vec2::ZERO, Item::Rifle);
    let far = arena.guard(vec2(19.0, 19.0), Item::Rifle);
    arena.run(0.1, PlayerInput { aim: PI, slot: Some(1), ..Default::default() });
    arena.run(0.1, PlayerInput { aim: PI, fire: true, ..Default::default() });
    assert_eq!(arena.mood(guard), Mood::Searching);
    assert_eq!(arena.mood(far), Mood::Calm);
    arena.run(6.0, still());
    assert_eq!(arena.mood(guard), Mood::Fighting(arena.me), "it found who it was");
}

#[test]
fn enemies_do_not_shoot_through_their_friends() {
    let (mut hits, mut mistakes) = (0, 0);
    for seed in 0..60 {
        let mut arena = Arena::new(vec2(9.0, 0.0), &[]);
        (arena.world.seed, arena.world.tick) = (seed, seed * 37);
        let guns = [Item::Pistol, Item::Rifle, Item::Shotgun];
        let guards = [0, 1, 2]
            .map(|i| arena.guard(vec2(i as f32 * 1.5, 0.0), guns[(i + seed as usize) % 3]));
        for event in arena.run(5.0, still()) {
            if let Event::Hit { hit: Some((who, _)), .. } = event {
                hits += 1;
                mistakes += u32::from(guards.contains(&who));
            }
        }
    }
    // About one of 1000 hits a friend who steps in the way. Which ones depends on the numbers of the
    // entities, so anything new on ships changes it.
    assert!(hits > 200 && mistakes * 200 < hits, "{mistakes} of {hits}");
}

#[test]
fn guards_walk_their_mazes_without_getting_stuck_or_falling() {
    for seed in 0..12 {
        let mut world = World::demo(seed);
        world.entities.debris = Store::default();
        let guards: Vec<Entity> = world.enemies().map(|(who, ..)| who).collect();
        assert_eq!(guards.len(), 5);
        let mut targets = vec![1; guards.len()];
        let mut turns = vec![0; guards.len()];
        for _ in 0..60 * 60 {
            world.step(&BTreeMap::new());
            for (i, guard) in guards.iter().enumerate() {
                let target = world.entities.npcs[*guard].target;
                turns[i] += u32::from(target != targets[i]);
                targets[i] = target;
            }
        }
        assert!(turns.iter().all(|turns| *turns > 0), "seed {seed}: {turns:?}");
        assert!(guards.iter().all(|guard| world.alive(*guard)));
    }
}

#[test]
fn enemies_get_around_corners_without_stopping() {
    for seed in 0..25 {
        let mut world = World::demo(seed);
        world.entities.debris = Store::default();
        let on = world.surfaces().next().unwrap();
        let suspect = Some(Place { on, deck: 0, pos: vec2(4.0, -8.0) });
        for mind in world.entities.minds.values_mut() {
            *mind = Mind { mood: Mood::Searching, suspect, tries: 3, ..Default::default() };
        }
        let guards: Vec<Entity> = world.enemies().map(|(who, ..)| who).collect();
        let mut stopped = vec![0; guards.len()];
        for tick in 0..60 * 14 {
            world.step(&BTreeMap::new());
            for (guard, stopped) in guards.iter().zip(&mut stopped).filter(|_| tick > 45) {
                let going = world.entities.minds[*guard].arrived.is_none()
                    && world.entities.minds[*guard].mood == Mood::Searching;
                let slow = world.entities.bodies[*guard].vel.length() < 0.3;
                *stopped = if going && slow { *stopped + 1 } else { 0 };
                let at = world.entities.places[*guard].pos;
                assert!(*stopped < 15, "seed {seed}: {guard:?} is stuck at {at}");
            }
        }
        let close = guards.iter().filter(|guard| world.entities.places[**guard].pos.y > -17.0);
        assert!(close.count() > 0, "nobody came");
    }
}

#[test]
fn someone_can_walk_from_the_hut_into_every_maze() {
    for seed in 0..40 {
        let world = World::demo(seed);
        let platform = world.surfaces().next().unwrap();
        let nav = &world.entities.structures[platform].nav;
        let from = NavPoint { deck: 0, pos: Vec2::ZERO };
        for (_, _, place) in world.enemies() {
            let path = nav.path(from, place.point(), &Gates::CLOSED);
            assert!(path.is_some_and(|path| path.last().unwrap().pos.distance(place.pos) < 0.1));
        }
    }
}

#[test]
#[ignore = "prints how dangerous enemies are"]
fn how_long_players_survive() {
    for gun in [Item::Pistol, Item::Rifle, Item::Shotgun] {
        for distance in [4.0, 8.0, 12.0] {
            for (name, strafe) in [("still", 0.0), ("strafing", 1.0)] {
                let mut times = Vec::new();
                for seed in 0..12 {
                    let mut arena = Arena::new(vec2(distance, 0.0), &[]);
                    arena.world.seed = seed;
                    arena.world.tick = seed * 100;
                    arena.guard(Vec2::ZERO, gun);
                    let mut time = 0.0;
                    while arena.world.alive(arena.me) && time < 40.0 {
                        let side = if ((time / 0.8) as u32).is_multiple_of(2) { 1.0 } else { -1.0 };
                        arena.run(0.1, go(0.0, side * strafe));
                        time += 0.1;
                    }
                    times.push(time);
                }
                times.sort_by(f32::total_cmp);
                println!(
                    "{gun:?} {distance} m {name}: {:.1} {:.1} {:.1}",
                    times[1], times[6], times[10]
                );
            }
        }
    }
}

/// Prints the slowest of all ticks, in the fastest of some tries, as computers do other things too.
#[test]
#[ignore = "prints how long ticks take"]
fn how_long_ticks_take() {
    let start = |suspect: Vec2| {
        let mut world = World::demo(3);
        world.entities.debris = Store::default();
        let on = world.surfaces().next().unwrap();
        let suspect = Some(Place { on, deck: 0, pos: suspect });
        for mind in world.entities.minds.values_mut() {
            *mind = Mind { mood: Mood::Searching, suspect, ..Default::default() };
        }
        world
    };
    for (name, suspect) in [("at the entrance", vec2(-4.75, -18.5)), ("far away", vec2(8.0, 16.0))]
    {
        let mut times = vec![f32::INFINITY; 60 * 40];
        for _ in 0..9 {
            let mut world = start(suspect);
            for time in &mut times {
                let begin = std::time::Instant::now();
                world.step(&BTreeMap::new());
                *time = time.min(begin.elapsed().as_secs_f32() * 1000.0);
            }
        }
        let mean = times.iter().sum::<f32>() / times.len() as f32;
        times.sort_by(f32::total_cmp);
        let slow = times[times.len() * 99 / 100];
        println!(
            "{name}: {mean:.3} ms, 1 of 100 {slow:.3} ms, slowest {:.3} ms",
            times.last().unwrap()
        );
    }
}

#[test]
fn nobody_notices_players_who_turned_that_off() {
    let mut arena = Arena::new(vec2(6.0, 0.0), &[]);
    let guard = arena.guard(Vec2::ZERO, Item::Pistol);
    let unnoticed = PlayerInput { unnoticed: true, ..Default::default() };
    // Right in front of them, loud, and even while shooting at them.
    let loud = PlayerInput { fire: true, slot: Some(1), aim: PI, ..unnoticed.clone() };
    for input in [unnoticed.clone(), loud] {
        arena.run(3.0, input);
        assert_eq!(arena.mood(guard), Mood::Calm);
    }
    arena.world.entities.parts[guard] = Parts::whole(&arena.world.entities.anatomies[guard]);
    arena.run(3.0, PlayerInput::default());
    assert!(matches!(arena.mood(guard), Mood::Fighting(_)));
    // And they lose whoever turns it on later.
    arena.run(60.0, unnoticed);
    assert_eq!(arena.mood(guard), Mood::Calm);
}
