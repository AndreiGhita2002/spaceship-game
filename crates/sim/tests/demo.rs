use std::{collections::BTreeMap, f32::consts::FRAC_PI_2};

use glam::{Vec2, vec2};
use sim::*;

const P1: PlayerId = PlayerId(1);
const NPC: EntityId = EntityId(0);

fn world() -> (World, EntityId) {
    let mut world = World::demo(7);
    let me = world.add_player(P1);
    (world, me)
}

fn run(world: &mut World, ticks: u32, input: PlayerInput) -> Vec<Event> {
    let inputs = BTreeMap::from([(P1, input)]);
    (0..ticks).flat_map(|_| world.step(&inputs)).collect()
}

fn walk(x: f32, y: f32) -> PlayerInput {
    PlayerInput { movement: vec2(x, y), ..Default::default() }
}

fn interact() -> PlayerInput {
    PlayerInput { interact: true, ..Default::default() }
}

fn gun() -> PlayerInput {
    PlayerInput { slot: Some(SlotChange::Select(1)), ..Default::default() }
}

#[test]
fn walls_and_windows_stop_walking() {
    for dir in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(1.0, 1.0)] {
        let (mut world, me) = world();
        run(&mut world, 600, walk(dir.x, dir.y));
        let (pos, hull) = (world.entities[&me].pos, world.layout.hull);
        assert!(pos.cmpgt(hull.min).all() && pos.cmplt(hull.max).all(), "escaped to {pos}");
    }
}

#[test]
fn doorway_is_passable() {
    let (mut world, me) = world();
    world.entities.get_mut(&me).unwrap().pos = vec2(1.9, 6.0);
    run(&mut world, 60, walk(0.0, -1.0));
    assert!(world.entities[&me].pos.y < 4.0);
}

#[test]
fn sight_passes_windows_but_not_walls() {
    let layout = ShipLayout::demo();
    let see = |from, dir| layout.decks[0].raycast(from, dir, 100.0, BlockKind::blocks_sight);
    assert_eq!(see(vec2(0.0, 6.0), Vec2::Y), 100.0);
    assert!(see(vec2(0.0, 6.0), Vec2::NEG_Y) < 1.0);
}

#[test]
fn slots_select_and_deselect() {
    let (mut world, me) = world();
    let held = |w: &World| match &w.entities[&me].kind {
        EntityKind::Crew(crew) => crew.held(),
        _ => unreachable!(),
    };
    run(&mut world, 1, gun());
    assert_eq!(held(&world), Some(Item::Gun));
    let deselect = PlayerInput { slot: Some(SlotChange::Deselect), ..Default::default() };
    run(&mut world, 1, deselect);
    assert_eq!(held(&world), None);
}

#[test]
fn gun_kills_npc_and_leaves_corpse() {
    let (mut world, me) = world();
    world.entities.get_mut(&me).unwrap().pos = vec2(2.6, 4.2);
    let fire = PlayerInput { aim: -FRAC_PI_2, fire: true, ..Default::default() };
    assert!(run(&mut world, 5, fire).is_empty(), "fired without holding the gun");

    run(&mut world, 1, gun());
    let shots = run(&mut world, 1, fire);
    assert!(matches!(shots[..], [Event::Shot { hit: Some(NPC), .. }]));
    assert_eq!(world.entities[&NPC].health, 80.0);

    run(&mut world, 120, fire);
    let corpse = world.entities[&NPC].clone();
    assert!(!corpse.alive());
    run(&mut world, 60, walk(0.0, 0.0));
    assert_eq!(world.entities[&NPC], corpse);
}

#[test]
fn walls_stop_shots() {
    let (mut world, _) = world();
    // From the bridge straight at the bulkhead, with the NPC moved right behind it.
    let npc = world.entities.get_mut(&NPC).unwrap();
    npc.pos = vec2(0.0, 4.0);
    npc.kind = EntityKind::Npc(Npc { patrol: [vec2(0.0, 4.0); 2], target: 0 });
    run(&mut world, 1, gun());
    let shots =
        run(&mut world, 1, PlayerInput { aim: -FRAC_PI_2, fire: true, ..Default::default() });
    assert!(matches!(shots[..], [Event::Shot { hit: None, .. }]));
}

#[test]
fn npc_patrols_both_ends() {
    let (mut world, _) = world();
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for _ in 0..900 {
        world.step(&BTreeMap::new());
        let y = world.entities[&NPC].pos.y;
        (lo, hi) = (lo.min(y), hi.max(y));
    }
    assert_eq!((lo, hi), (-3.0, 3.6));
}

#[test]
fn helm_moves_ship_not_player() {
    let (mut world, me) = world();
    run(&mut world, 30, walk(0.0, 1.0));
    assert_eq!(world.ship.pos.y, 0.0);
    let seat = world.entities[&me].pos;

    run(&mut world, 1, interact());
    assert_eq!(world.pilot, Some(me));
    run(&mut world, 60, walk(0.0, 1.0));
    assert_eq!(world.entities[&me].pos, seat);
    assert!(world.ship.pos.y > 1.0);
    run(&mut world, 60, walk(1.0, 0.0));
    assert!(world.ship.heading < 0.0, "D should turn right (clockwise)");
    assert_eq!(world.ship.pos.z, 0.0);

    run(&mut world, 1, interact());
    assert_eq!(world.pilot, None);
}

#[test]
fn only_one_pilot_at_a_time() {
    let (mut world, me) = world();
    let p2 = PlayerId(2);
    world.add_player(p2);
    for _ in 0..30 {
        world.step(&BTreeMap::from([(P1, walk(0.0, 1.0)), (p2, walk(0.0, 1.0))]));
    }
    world.step(&BTreeMap::from([(P1, interact()), (p2, interact())]));
    assert_eq!(world.pilot, Some(me));
}

#[test]
fn saved_world_resumes_identically() {
    let (mut original, _) = world();
    run(&mut original, 1, gun());
    run(&mut original, 45, walk(0.3, -1.0));
    let json = serde_json::to_string(&original).unwrap();
    let mut loaded: World = serde_json::from_str(&json).unwrap();
    assert_eq!(original, loaded);
    run(&mut original, 200, walk(1.0, -0.5));
    run(&mut loaded, 200, walk(1.0, -0.5));
    assert_eq!(original, loaded);
}

#[test]
fn garbage_input_is_harmless() {
    let (mut world, me) = world();
    let bad = PlayerInput {
        movement: vec2(f32::NAN, f32::INFINITY),
        aim: f32::NAN,
        slot: Some(SlotChange::Select(99)),
        ..Default::default()
    };
    run(&mut world, 5, bad);
    assert!(world.entities[&me].pos.is_finite());
}

#[test]
fn towers_stay_below_flight_plane() {
    let towers: Vec<_> = megastructure::towers_near(7, glam::Vec3::ZERO, 500.0).collect();
    assert!(towers.len() > 100);
    assert!(towers.iter().all(|t| t.top.z < -10.0 && t.size.z > 0.0));
}

/// Puts the player at the top of the demo stairs, facing nothing in particular.
fn at_stairs() -> (World, EntityId, Stairs) {
    let (mut world, me) = world();
    let stairs = world.layout.stairs[0];
    let top = stairs.rect.center() - stairs.down * 2.5;
    world.entities.get_mut(&me).unwrap().pos = top;
    (world, me, stairs)
}

#[test]
fn stairs_lead_down_and_back_up() {
    let (mut world, me, stairs) = at_stairs();
    let floor = |w: &World| w.layout.floor_z(w.entities[&me].deck, w.entities[&me].pos);
    let mut z = floor(&world);
    assert_eq!(z, 0.0);

    for _ in 0..80 {
        run(&mut world, 1, walk(stairs.down.x, stairs.down.y));
        let next = floor(&world);
        assert!((z - 0.1..=z).contains(&next), "the way down should be a slope: {z} to {next}");
        z = next;
    }
    assert_eq!((world.entities[&me].deck, z), (1, -DECK_HEIGHT));

    run(&mut world, 80, walk(-stairs.down.x, -stairs.down.y));
    assert_eq!((world.entities[&me].deck, floor(&world)), (0, 0.0));
}

#[test]
fn stairs_can_only_be_entered_at_their_ends() {
    let (mut world, me, stairs) = at_stairs();
    let center = stairs.rect.center();
    let beyond_bottom = center + stairs.down * 3.0;
    let beyond_top = center - stairs.down * 3.0;
    let port = center - glam::Vec2::X * 2.0;
    for (deck, start) in [(0, beyond_bottom), (1, beyond_top), (0, port), (1, port)] {
        let entity = world.entities.get_mut(&me).unwrap();
        (entity.deck, entity.pos) = (deck, start);
        let dir = (center - start).normalize();
        run(&mut world, 120, walk(dir.x, dir.y));
        let entity = &world.entities[&me];
        assert_eq!(entity.deck, deck);
        assert!(!stairs.rect.contains(entity.pos), "got in from {start} on deck {deck}");
    }
}

#[test]
fn decks_have_their_own_walls() {
    let (mut world, me) = world();
    let hull = world.layout.hull;
    let entity = world.entities.get_mut(&me).unwrap();
    (entity.deck, entity.pos) = (1, vec2(0.0, 6.0));
    // The main deck has a bulkhead at y = 5 here; the cargo bay doesn't.
    run(&mut world, 30, walk(0.0, -1.0));
    assert!(world.entities[&me].pos.y < 4.5);
    run(&mut world, 600, walk(-1.0, 0.0));
    assert!(world.entities[&me].pos.x > hull.min.x);
}

#[test]
fn floors_stop_shots() {
    let (mut world, me) = world();
    let npc = world.entities[&NPC].pos;
    let entity = world.entities.get_mut(&me).unwrap();
    (entity.deck, entity.pos) = (1, npc + Vec2::Y);
    run(&mut world, 1, gun());
    let shots =
        run(&mut world, 1, PlayerInput { aim: -FRAC_PI_2, fire: true, ..Default::default() });
    assert!(matches!(shots[..], [Event::Shot { deck: 1, hit: None, .. }]));
}

#[test]
fn helm_is_out_of_reach_from_the_deck_below() {
    let (mut world, me) = world();
    let helm = world.layout.decks[0].stations[0].pos;
    let entity = world.entities.get_mut(&me).unwrap();
    (entity.deck, entity.pos) = (1, helm);
    assert_eq!(world.station_in_reach(me), None);
}
