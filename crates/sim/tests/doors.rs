//! The sliding doors inside of ships.

use std::collections::BTreeMap;

use engine::Simulation;
use glam::{Vec2, vec2};
use sim::{
    Cover, Door, Entity, Event, Floorplan, Layout, Line, OpeningKind, Place, PlayerId, PlayerInput,
    TICK_RATE, World,
};

const ME: PlayerId = PlayerId(1);
/// On the lower deck, in a wall along X.
const DOOR: Vec2 = vec2(1.9, 2.0);

/// Alone on the lower deck of the usual ship.
fn start(pos: Vec2) -> (World, Entity) {
    let mut world = World::with_ship(1, Layout::demo());
    world.join(ME);
    let me = world.player(ME).unwrap();
    let on = world.spawn.on;
    world.entities.places[me] = Place { on, deck: 1, pos };
    (world, me)
}

fn walk(world: &mut World, y: f32) -> Vec<Event> {
    let input = PlayerInput { movement: vec2(0.0, y), ..Default::default() };
    world.step(&BTreeMap::from([(ME, input)]))
}

fn door(world: &World) -> Entity {
    let doors = world.entities.doors.iter();
    let mut doors = doors.filter(|(door, _)| world.entities.places[*door].deck == 1);
    let found = |door: &Door| door.is_automatic() && door.kind.shape().distance(DOOR) < 0.1;
    doors.find(|(_, door)| found(door)).expect("there is one").0
}

#[test]
fn doors_are_open_before_anyone_gets_there_and_close_again() {
    let (mut world, me) = start(DOOR - Vec2::Y * 3.0);
    let door = door(&world);
    let (mut opened, mut closed) = (0, 0);
    for _ in 0..3 * TICK_RATE {
        for event in walk(&mut world, 1.0) {
            match event {
                Event::Door { opens: true, by, .. } if by == Some(me) => opened += 1,
                Event::Door { opens: false, by: None, .. } => closed += 1,
                Event::Door { .. } => panic!("{event:?}"),
                _ => {}
            }
        }
        let away = (world.entities.places[me].pos.y - DOOR.y).abs();
        let open = world.entities.doors[door].open;
        assert!(away > 0.4 || open == 1.0, "{away} m away it is {open} open");
        assert!(away < 2.0 || open < 1.0 || opened > 0);
    }
    assert!(world.entities.places[me].pos.y > DOOR.y + 3.0, "{:?}", world.entities.places[me]);
    assert_eq!((opened, closed), (1, 1));
    assert_eq!(world.entities.doors[door].open, 0.0);
}

#[test]
fn closed_doors_are_in_the_way_of_sight_and_bullets() {
    let (mut world, me) = start(DOOR - Vec2::Y * 4.0);
    let clear = |world: &World| {
        let at = |y: f32| (DOOR + Vec2::Y * y).extend(Layout::deck_z(1) + 1.2);
        let space = world.space(&world.entities.frames[world.spawn.on]);
        [Line::Sight(Cover::Low), Line::Shot { past: None }, Line::Sound]
            .map(|line| space.is_clear(at(-1.0), at(1.0), line))
    };
    assert_eq!(clear(&world), [false; 3]);
    world.entities.places[me].pos = DOOR - Vec2::Y;
    for _ in 0..TICK_RATE {
        walk(&mut world, 0.0);
    }
    assert_eq!(clear(&world), [true; 3]);
    // Not on people who lie in it, either.
    world.entities.places[me].pos = DOOR;
    world.entities.parts[me].0.iter_mut().for_each(|part| *part = part.map(|_| 0.0));
    assert!(!world.alive(me));
    for _ in 0..TICK_RATE {
        walk(&mut world, 0.0);
    }
    assert_eq!(clear(&world), [true; 3]);
}

#[test]
fn every_door_in_a_floorplan_is_one() {
    for plan in [Floorplan::demo()] {
        let ship = plan.build(1).unwrap();
        for (deck, built) in plan.decks.iter().zip(&ship.decks) {
            let doors = deck.openings.iter().filter(|o| o.kind == OpeningKind::Door);
            for opening in doors.clone() {
                let found = built.doors.iter().filter(|d| d.distance(opening.at) < 0.2).count();
                assert_eq!(found, 1, "{opening:?}");
            }
            assert_eq!(built.doors.len(), doors.count());
        }
    }
    // Also where several pieces of a curve are left out for it.
    let mut plan = Floorplan::demo();
    let at = vec2(-5.7, 8.3);
    plan.decks[0].openings.retain(|o| o.at.distance(at) > 4.0);
    let before = plan.build(1).unwrap();
    plan.decks[0].openings.push(sim::Opening { kind: OpeningKind::Door, at, width: 2.0 });
    let ship = plan.build(1).unwrap();
    assert!(ship.decks[0].segments.len() + 1 < before.decks[0].segments.len());
    assert_eq!(ship.decks[0].doors.len(), before.decks[0].doors.len() + 1);
}
