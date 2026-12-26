use std::{collections::BTreeMap, f32::consts::FRAC_PI_2};

use glam::{Vec2, vec2};
use sim::*;

const P1: PlayerId = PlayerId(1);
const NPC: EntityId = EntityId(0);

/// Without debris, so nothing happens by chance.
fn world() -> (World, EntityId) {
    let mut world = World::demo(7);
    world.debris.clear();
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
    npc.kind = EntityKind::Npc(Npc {
        patrol: [NavPoint { deck: 0, pos: vec2(0.0, 4.0) }; 2],
        target: 0,
        path: Vec::new(),
    });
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
fn npc_finds_its_way_to_another_deck_and_back() {
    let (mut world, _) = world();
    let patrol =
        [(0, vec2(-3.0, 7.0)), (1, vec2(4.5, -9.0))].map(|(deck, pos)| NavPoint { deck, pos });
    world.entities.get_mut(&NPC).unwrap().kind =
        EntityKind::Npc(Npc { patrol, target: 1, path: Vec::new() });
    let mut reached = |goal: NavPoint| {
        (0..3000).any(|_| {
            world.step(&BTreeMap::new());
            world.entities[&NPC].place() == world.nav.nearest(goal)
        })
    };
    assert!(reached(patrol[1]) && reached(patrol[0]));
}

#[test]
fn helm_moves_ship_not_player() {
    let (mut world, me) = world();
    run(&mut world, 30, walk(0.0, 1.0));
    assert_eq!(world.ship.pos.y, 0.0);
    let seat = world.entities[&me].pos;

    run(&mut world, 1, interact());
    assert_eq!(world.operators.get(&StationKind::Helm), Some(&me));
    run(&mut world, 60, walk(0.0, 1.0));
    assert_eq!(world.entities[&me].pos, seat);
    assert!(world.ship.pos.y > 1.0);
    run(&mut world, 60, walk(1.0, 0.0));
    assert!(world.ship.heading < 0.0, "D should turn right (clockwise)");
    assert_eq!(world.ship.pos.z, 0.0);

    run(&mut world, 1, interact());
    assert_eq!(world.operators.get(&StationKind::Helm), None);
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
    assert_eq!(world.operators.get(&StationKind::Helm), Some(&me));
}

#[test]
fn saved_world_resumes_identically() {
    let mut original = World::demo(7);
    original.add_player(P1);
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
    let floor = |w: &World| w.nav.height(w.entities[&me].place());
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

fn mode(number: usize) -> PlayerInput {
    PlayerInput { slot: Some(SlotChange::Select(number - 1)), ..Default::default() }
}

/// A world with the player using a station.
fn at_station(kind: StationKind) -> (World, EntityId) {
    let (mut world, me) = world();
    let station = world.layout.decks[0].stations.iter().find(|s| s.kind == kind).unwrap();
    world.entities.get_mut(&me).unwrap().pos = station.pos;
    run(&mut world, 1, interact());
    assert_eq!(world.station_used_by(me), Some(kind));
    (world, me)
}

#[test]
fn fine_mode_stops_when_the_pilot_leaves_but_cruise_keeps_going() {
    let speed_after_leaving = |flight_mode| {
        let (mut world, _) = at_station(StationKind::Helm);
        world.columns.clear();
        run(&mut world, 1, mode(flight_mode));
        run(&mut world, 180, walk(0.0, 1.0));
        run(&mut world, 1, interact());
        run(&mut world, 1200, PlayerInput::default());
        world.ship.vel.length()
    };
    assert!(speed_after_leaving(1) < 0.1);
    let cruising = speed_after_leaving(2);
    assert!(cruising > FlightMode::Fine.top_speed() * 2.0, "cruise only reached {cruising}");
}

#[test]
fn station_modes_do_not_change_the_held_item() {
    let (mut world, me) = at_station(StationKind::Radar);
    run(&mut world, 1, mode(2));
    assert_eq!(world.radar.mode, RadarMode::Manual);
    let EntityKind::Crew(crew) = &world.entities[&me].kind else { unreachable!() };
    assert_eq!(crew.selected, None);
}

#[test]
fn unattended_radar_finds_the_column() {
    let (mut world, _) = world();
    run(&mut world, 5 * TICK_RATE, PlayerInput::default());
    let column = world.columns[0];
    let echoes: Vec<_> = world.radar.echoes().collect();
    assert!(!echoes.is_empty());
    for echo in echoes {
        let error = (echo.pos.distance(column.pos) - column.radius).abs();
        assert!(error <= Radar::CELL, "echo at {echo:?} is {error} m off the surface");
    }
}

#[test]
fn radar_sees_nothing_when_off() {
    let (mut world, _) = at_station(StationKind::Radar);
    world.radar = Radar::default();
    run(&mut world, 1, mode(3));
    assert_eq!(world.radar.mode, RadarMode::Off);
    run(&mut world, 5 * TICK_RATE, PlayerInput::default());
    assert_eq!(world.radar.echoes().count(), 0);
}

#[test]
fn manual_radar_reaches_further_but_only_where_aimed() {
    let scan = |radar_mode, aim| {
        let (mut world, _) = at_station(StationKind::Radar);
        world.columns[0].pos = vec2(0.0, 140.0);
        run(&mut world, 1, mode(radar_mode));
        run(&mut world, 5 * TICK_RATE, PlayerInput { aim, ..Default::default() });
        world.radar.echoes().count()
    };
    assert_eq!(scan(1, FRAC_PI_2), 0, "out of automatic range");
    assert!(scan(2, FRAC_PI_2) > 0);
    assert_eq!(scan(2, -FRAC_PI_2), 0, "pointed the wrong way");
}

#[test]
fn ramming_the_column_stops_and_dents_the_ship() {
    let (mut world, _) = at_station(StationKind::Helm);
    world.columns[0].pos = vec2(0.0, 60.0);
    run(&mut world, 1, mode(2));
    let events = run(&mut world, 600, walk(0.0, 1.0));
    assert!(events.iter().any(|e| matches!(e, Event::Impact { .. })));

    let hull = world.layout.hull;
    let column = world.columns[0];
    assert!(world.ship.pos.y + hull.max.y <= column.pos.y - column.radius + 0.01);
    let hit = world.ship.damage[0];
    assert_eq!(hit.pos.y, hull.max.y, "the bow was hit");
    assert!(hit.severity > 0.0 && hit.severity <= 1.0);
}

#[test]
fn gentle_contact_is_harmless() {
    let (mut world, _) = world();
    let column = world.columns[0];
    world.ship.pos = (column.pos - Vec2::Y * (column.radius + 10.5)).extend(0.0);
    world.ship.vel = glam::vec3(0.0, 1.5, 0.0);
    let events = run(&mut world, 120, PlayerInput::default());
    assert!(events.is_empty() && world.ship.damage.is_empty());
}

#[test]
fn a_dead_pilot_frees_the_seat() {
    let (mut world, me) = at_station(StationKind::Helm);
    world.entities.get_mut(&me).unwrap().health = 0.0;
    run(&mut world, 1, PlayerInput::default());
    assert!(world.operators.is_empty());
}

fn rock(pos: Vec2, vel: Vec2, radius: f32) -> Debris {
    Debris { pos, vel, radius, spin: glam::Vec3::ZERO, ..World::demo(7).debris[0] }
}

#[test]
fn debris_follows_the_ship_and_avoids_columns() {
    let mut world = World::demo(7);
    let count = world.debris.len();
    assert!(count > 0);
    world.ship.vel = glam::vec3(40.0, 0.0, 0.0);
    for _ in 0..60 * TICK_RATE {
        world.ship.vel.x = 40.0;
        world.step(&BTreeMap::new());
        for debris in &world.debris {
            let offset = (debris.pos - world.ship.pos.truncate()).abs().max_element();
            assert!(debris.pos.is_finite() && offset < 180.0, "{offset} m away");
            for column in &world.columns {
                let gap = debris.pos.distance(column.pos) - column.radius - debris.radius;
                // Being hit by the ship can push it in a little until the next tick.
                assert!(gap > -1.0, "{gap}");
            }
        }
    }
    assert_eq!(world.debris.len(), count);
}

#[test]
fn drifting_debris_bounces_off_a_parked_ship() {
    let (mut world, _) = world();
    world.debris.push(rock(vec2(20.0, 0.0), vec2(-8.0, 0.0), 2.0));
    let events = run(&mut world, 3 * TICK_RATE, PlayerInput::default());
    assert_eq!(events.len(), 1, "one hit, not one per tick");
    assert!(world.debris[0].vel.x > 0.0, "it came back");
    assert!(world.ship.vel.x < 0.0, "the ship was nudged");
    assert_eq!(world.ship.damage[0].pos.x, world.layout.hull.max.x);
}

#[test]
fn bigger_debris_does_more_damage() {
    let damage = |radius| {
        let (mut world, _) = world();
        world.debris.push(rock(vec2(0.0, 20.0), Vec2::ZERO, radius));
        world.ship.vel.y = 20.0;
        run(&mut world, TICK_RATE, PlayerInput::default());
        world.ship.damage[0].severity
    };
    assert!(damage(3.0) > damage(1.0) * 2.0);
}

#[test]
fn debris_never_ends_up_inside_a_turning_ship() {
    let (mut world, _) = world();
    world.debris.push(rock(vec2(7.5, 9.0), Vec2::ZERO, 1.0));
    world.ship.turn_rate = -1.5;
    for _ in 0..TICK_RATE {
        world.step(&BTreeMap::new());
        let local = world.ship.to_local(world.debris[0].pos.extend(0.0)).truncate();
        assert!(!world.layout.hull.contains(local));
    }
    assert!(world.debris[0].vel.length() > 1.0, "it was swatted away");
}

#[test]
fn radar_forgets_moving_things_but_not_columns() {
    let (mut world, _) = world();
    world.debris.push(rock(vec2(-50.0, 0.0), Vec2::ZERO, 3.0));
    run(&mut world, 5 * TICK_RATE, PlayerInput::default());
    let contacts: Vec<_> = world.radar.contacts(world.tick).collect();
    for level in 0..Radar::HEIGHTS.len() {
        assert!(contacts.iter().any(|blip| blip.level == level), "nothing at level {level}");
    }
    for blip in contacts {
        let height = Radar::HEIGHTS[blip.level];
        let point = (blip.pos - world.debris[0].pos).extend(height);
        // Distance to the nearest box face, for a point that is not outside every box.
        let off_surface = |part: &DebrisPart| {
            let local = part.rotation.inverse() * (point - part.center);
            (local.abs() - part.size * 0.5).max_element().abs()
        };
        let error = world.debris[0].parts().iter().map(off_surface).fold(f32::MAX, f32::min);
        assert!(error < 0.01, "{error} m off the surface");
    }
    let echoes = world.radar.echoes().count();
    assert!(echoes > 0);

    world.debris.clear();
    world.columns.clear();
    run(&mut world, 7 * TICK_RATE, PlayerInput::default());
    assert_eq!(world.radar.contacts(world.tick).count(), 0);
    assert_eq!(world.radar.echoes().count(), echoes);
}

#[test]
fn radar_tracks_moving_things_without_leaving_a_trail() {
    let (mut world, _) = world();
    world.columns.clear();
    world.debris.push(rock(vec2(-40.0, -30.0), vec2(0.0, 3.0), 2.0));
    run(&mut world, 5 * TICK_RATE, PlayerInput::default());
    let mut last_seen = 0;
    for tick in 0..5 * TICK_RATE {
        run(&mut world, 1, PlayerInput::default());
        for blip in world.radar.contacts(world.tick) {
            last_seen = tick;
            // At most one turn of the beam behind.
            let lag = blip.pos.distance(world.debris[0].pos) - 2.0;
            assert!(lag < 3.0 * 2.7, "{lag} m behind");
        }
        // The beam can erase the old position just before it finds the new one.
        assert!(tick - last_seen < 10);
    }
}

#[test]
fn debris_parts_fit_inside_its_collision_circle() {
    for debris in &World::demo(7).debris {
        for part in debris.parts() {
            assert!(part.center.length() + part.size.length() * 0.5 <= debris.radius);
        }
    }
}

#[test]
fn noclip_passes_walls_and_turning_it_off_comes_back_aboard() {
    let (mut world, me) = world();
    run(&mut world, 120, PlayerInput { noclip: true, ..walk(0.0, 1.0) });
    assert!(!world.layout.hull.contains(world.entities[&me].pos));
    run(&mut world, 1, PlayerInput::default());
    let (pos, hull) = (world.entities[&me].pos, world.layout.hull);
    assert!(pos.cmpgt(hull.min).all() && pos.cmplt(hull.max).all(), "left at {pos}");
}

#[test]
fn ceiling_lights_are_not_inside_walls() {
    for deck in ShipLayout::demo().decks {
        assert!(!deck.lights.is_empty());
        for light in &deck.lights {
            let inside = |b: &&Block| b.kind.blocks_sight() && b.rect.contains(*light);
            assert!(deck.blocks.iter().find(inside).is_none(), "{light}");
        }
    }
}

#[test]
fn switching_biome_changes_only_the_surroundings() {
    let mut world = World::demo(7);
    world.add_player(P1);
    let mut switched = world.clone();
    run(&mut world, 1, PlayerInput::default());
    run(&mut switched, 1, PlayerInput { biome: Some(Biome::Concrete), ..Default::default() });
    assert_eq!(switched.biome, Biome::Concrete);
    assert!(switched.columns.is_empty(), "the column belongs to the towers");
    switched.biome = world.biome;
    switched.columns = world.columns.clone();
    assert_eq!(switched, world);
}

#[test]
fn the_wall_in_space_stops_the_ship_and_debris_and_shows_on_the_radar() {
    let mut world = World::demo(7);
    world.add_player(P1);
    run(&mut world, 1, PlayerInput { biome: Some(Biome::Space), ..Default::default() });
    let wall = world.biome.wall().unwrap();
    let start_inside: Vec<bool> = world.debris.iter().map(|d| d.pos.x > wall).collect();
    for _ in 0..600 {
        world.ship.vel.x = 20.0;
        run(&mut world, 1, PlayerInput::default());
        assert!(world.ship.pos.x + world.layout.hull.max.x < wall + 0.5);
    }
    assert!(!world.ship.damage.is_empty());
    assert!(start_inside.contains(&true) && start_inside.contains(&false));
    assert!(world.debris.iter().all(|d| (d.pos.x - wall).abs() > d.radius - 0.1));
    let on_wall = world.radar.echoes().filter(|echo| (echo.pos.x - wall).abs() < 0.6).count();
    assert!(on_wall > 100, "{on_wall}");
}
