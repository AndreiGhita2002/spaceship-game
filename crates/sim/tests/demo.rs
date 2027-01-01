use std::{
    collections::BTreeMap,
    f32::consts::{FRAC_PI_2, PI, TAU},
};

use glam::{Vec2, Vec3, vec2, vec3};
use sim::*;

const P1: PlayerId = PlayerId(1);

/// Shortcuts for a world with one ship.
trait OneShip {
    fn ship_id(&self) -> Entity;
    fn npc_id(&self) -> Entity;
    fn frame(&self) -> &Frame;
    fn frame_mut(&mut self) -> &mut Frame;
    fn radar(&self) -> &Radar;
    fn structure(&self) -> &Structure;
    fn layout(&self) -> &Layout;
    fn column(&mut self) -> &mut Column;
    fn first_debris(&self) -> Debris;
    fn user(&self, kind: StationKind) -> Option<Entity>;
    fn add_debris(&mut self, debris: Debris);
    fn add_player(&mut self, player: PlayerId) -> Entity;
    fn health(&self, person: Entity) -> f32;
}

impl OneShip for World {
    fn ship_id(&self) -> Entity {
        self.entities.ships.entities().next().unwrap()
    }
    fn npc_id(&self) -> Entity {
        self.entities.npcs.entities().next().unwrap()
    }
    fn frame(&self) -> &Frame {
        &self.entities.frames[self.ship_id()]
    }
    fn frame_mut(&mut self) -> &mut Frame {
        let ship = self.ship_id();
        &mut self.entities.frames[ship]
    }
    fn radar(&self) -> &Radar {
        &self.entities.radars[self.ship_id()]
    }
    fn structure(&self) -> &Structure {
        &self.entities.structures[self.ship_id()]
    }
    fn layout(&self) -> &Layout {
        &self.structure().layout
    }
    fn column(&mut self) -> &mut Column {
        self.entities.columns.values_mut().next().unwrap()
    }
    fn first_debris(&self) -> Debris {
        *self.entities.debris.values().next().unwrap()
    }
    fn user(&self, kind: StationKind) -> Option<Entity> {
        self.entities.stations.values().find(|s| s.kind == kind).unwrap().user
    }
    fn add_debris(&mut self, debris: Debris) {
        let entity = self.entities.spawn();
        self.entities.insert(entity, debris);
    }
    fn add_player(&mut self, player: PlayerId) -> Entity {
        self.join(player);
        self.player(player).unwrap()
    }
    fn health(&self, person: Entity) -> f32 {
        // All of it, in all parts.
        self.entities.parts[person].0.iter().flatten().sum()
    }
}

/// Without debris or a platform beside the ship, so nothing happens by chance. Someone walks around on
/// the upper deck, and a spider too.
fn world() -> (World, Entity) {
    let mut world = World::demo(7);
    world.entities.debris = Store::default();
    let platform = world.surfaces().next().unwrap();
    world.remove(platform);
    let ship = world.ship_id();
    let patrol = |ends: [Vec2; 2]| ends.map(|pos| NavPoint { deck: 0, pos });
    let ends = patrol([vec2(2.6, -3.0), vec2(2.6, 3.6)]);
    world.add_npc(creatures::human(), ship, ends, 0.375);
    let ends = patrol([vec2(-4.6, -8.8), vec2(4.4, -5.2)]);
    world.add_npc(creatures::spider(), ship, ends, 0.6);
    let me = world.add_player(P1);
    (world, me)
}

/// Doors open and close all the time, which has tests of its own.
fn run(world: &mut World, ticks: u32, input: PlayerInput) -> Vec<Event> {
    let inputs = BTreeMap::from([(P1, input)]);
    let events = (0..ticks).flat_map(|_| world.step(&inputs));
    events.filter(|event| !matches!(event, Event::Door { .. })).collect()
}

fn walk(x: f32, y: f32) -> PlayerInput {
    PlayerInput { movement: vec2(x, y), ..Default::default() }
}

fn interact() -> PlayerInput {
    PlayerInput { interact: true, ..Default::default() }
}

/// On the platform, with nobody else around.
fn outside() -> (World, Entity, Entity) {
    let mut world = World::demo(7);
    world.entities.debris = Store::default();
    let enemies: Vec<Entity> = world.enemies().map(|(who, ..)| who).collect();
    enemies.into_iter().for_each(|who| world.entities.despawn(who));
    let me = world.add_player(P1);
    let on = world.surfaces().next().unwrap();
    world.entities.places[me] = Place { on, deck: 0, pos: Vec2::ZERO };
    (world, me, on)
}

/// The pistol.
fn gun() -> PlayerInput {
    pick(Item::Pistol)
}

fn pick(item: Item) -> PlayerInput {
    let (mut world, _) = world();
    let crew = world.entities.crews.values_mut().next().unwrap();
    let slot = crew.inventory.iter().position(|slot| *slot == Some(item)).unwrap();
    PlayerInput { slot: Some(slot), ..Default::default() }
}

/// What bullets hit, in all these events.
fn hits(events: &[Event]) -> Vec<Option<(Entity, usize)>> {
    let hit = |event: &Event| match event {
        Event::Hit { hit, .. } => Some(*hit),
        _ => None,
    };
    events.iter().filter_map(hit).collect()
}

fn shots(events: &[Event]) -> usize {
    events.iter().filter(|event| matches!(event, Event::Shot { .. })).count()
}

/// Pulls the trigger once, and waits for the bullets to arrive.
fn shoot(world: &mut World, input: PlayerInput) -> Vec<Event> {
    let mut events = run(world, 1, PlayerInput { fire: true, ..input.clone() });
    events.extend(run(world, 40, PlayerInput { fire: false, ..input }));
    events
}

#[test]
fn walls_and_windows_stop_walking() {
    for dir in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(1.0, 1.0)] {
        let (mut world, me) = world();
        run(&mut world, 600, walk(dir.x, dir.y));
        let (pos, hull) = (world.entities.places[me].pos, world.layout().hull);
        assert!(pos.cmpgt(hull.min).all() && pos.cmplt(hull.max).all(), "escaped to {pos}");
    }
}

#[test]
fn doorway_is_passable() {
    let (mut world, me) = world();
    world.entities.places[me].pos = vec2(1.9, 6.0);
    run(&mut world, 60, walk(0.0, -1.0));
    assert!(world.entities.places[me].pos.y < 4.0);
}

#[test]
fn sight_passes_windows_but_not_walls() {
    let layout = Layout::demo();
    let see = |from, dir| layout.decks[0].raycast(from, dir, 100.0, BlockKind::blocks_sight);
    assert_eq!(see(vec2(0.0, 6.0), Vec2::Y), 100.0);
    assert!(see(vec2(0.0, 6.0), Vec2::NEG_Y) < 1.0);
}

#[test]
fn slots_select_and_deselect() {
    let (mut world, me) = world();
    let held = |w: &World| w.entities.crews[me].held();
    run(&mut world, 1, gun());
    assert_eq!(held(&world), Some(Item::Pistol));
    let deselect = PlayerInput { slot: Some(HANDS), ..Default::default() };
    run(&mut world, 1, deselect);
    assert_eq!(held(&world), None);
}

#[test]
fn gun_kills_npc_and_leaves_corpse() {
    let (mut world, me) = world();
    let npc = world.npc_id();
    world.entities.places[me].pos = vec2(2.6, 4.2);
    let fire = PlayerInput { aim: -FRAC_PI_2, fire: true, ..Default::default() };
    assert!(run(&mut world, 5, fire.clone()).is_empty(), "fired without holding the gun");

    let whole = world.health(npc);
    run(&mut world, 1, gun());
    let events = shoot(&mut world, fire.clone());
    assert_eq!(shots(&events), 1);
    assert!(matches!(hits(&events)[..], [Some((hit, _))] if hit == npc));
    assert_eq!(world.health(npc), whole - Item::Pistol.gun().unwrap().damage);

    for _ in 0..11 {
        shoot(&mut world, fire.clone());
    }
    assert!(!world.alive(npc));
    let corpse = world.entities.places[npc];
    run(&mut world, 60, walk(0.0, 0.0));
    assert_eq!(world.entities.places[npc], corpse);
}

#[test]
fn walls_stop_shots() {
    let (mut world, _) = world();
    // From the bridge straight at the bulkhead, with the NPC moved right behind it.
    let npc = world.npc_id();
    world.entities.places[npc].pos = vec2(0.0, 4.0);
    let patrol = [Place { on: world.spawn.on, deck: 0, pos: vec2(0.0, 4.0) }; 2];
    world.entities.insert(
        npc,
        Npc { patrol, target: 0, route: Route::default(), pace: 0.4, rest: 0.0, rests_until: 0 },
    );
    run(&mut world, 1, gun());
    let events = shoot(&mut world, PlayerInput { aim: -FRAC_PI_2, ..Default::default() });
    assert_eq!(hits(&events), [None]);
}

#[test]
fn npc_patrols_both_ends() {
    let (mut world, _) = world();
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for _ in 0..900 {
        world.step(&BTreeMap::new());
        let y = world.entities.places[world.npc_id()].pos.y;
        (lo, hi) = (lo.min(y), hi.max(y));
    }
    assert_eq!((lo, hi), (-3.0, 3.6));
}

#[test]
fn npc_finds_its_way_to_another_deck_and_back() {
    let (mut world, _) = world();
    let on = world.spawn.on;
    let patrol =
        [(0, vec2(-3.0, 7.0)), (1, vec2(4.5, -9.0))].map(|(deck, pos)| Place { on, deck, pos });
    let npc = world.npc_id();
    world.entities.insert(
        npc,
        Npc { patrol, target: 1, route: Route::default(), pace: 0.4, rest: 0.0, rests_until: 0 },
    );
    let mut reached = |goal: Place| {
        (0..3000).any(|_| {
            world.step(&BTreeMap::new());
            world.entities.places[npc].point() == world.structure().nav.nearest(goal.point())
        })
    };
    assert!(reached(patrol[1]) && reached(patrol[0]));
}

#[test]
fn helm_moves_ship_not_player() {
    let (mut world, me) = world();
    world.entities.places[me].pos = vec2(-0.75, -2.6);
    run(&mut world, 30, walk(0.0, 1.0));
    assert_eq!(world.frame().pos.y, 0.0);
    let seat = world.entities.places[me].pos;

    run(&mut world, 1, interact());
    assert_eq!(world.user(StationKind::Helm), Some(me));
    run(&mut world, 60, walk(0.0, 1.0));
    assert_eq!(world.entities.places[me].pos, seat);
    assert!(world.frame().pos.y > 1.0);
    run(&mut world, 60, walk(1.0, 0.0));
    assert!(world.frame().pos.x > 0.5 && world.frame().heading == 0.0, "D strafes right");
    run(&mut world, 60, turn(-1.0));
    assert!(world.frame().heading < 0.0, "E turns right, which is clockwise");
    assert_eq!(world.frame().pos.z, 0.0);

    run(&mut world, 1, interact());
    assert_eq!(world.user(StationKind::Helm), None);
}

#[test]
fn only_one_pilot_at_a_time() {
    let (mut world, me) = world();
    let p2 = PlayerId(2);
    let other = world.add_player(p2);
    for person in [me, other] {
        world.entities.places[person].pos = vec2(-0.75, -1.2);
    }
    world.step(&BTreeMap::from([(P1, interact()), (p2, interact())]));
    assert_eq!(world.user(StationKind::Helm), Some(me));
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
        slot: Some(99),
        ..Default::default()
    };
    run(&mut world, 5, bad);
    assert!(world.entities.places[me].pos.is_finite());
}

#[test]
fn towers_stay_below_flight_plane() {
    let towers: Vec<_> = megastructure::towers_near(7, glam::Vec3::ZERO, 500.0).collect();
    assert!(towers.len() > 100);
    assert!(towers.iter().all(|t| t.top.z < -10.0 && t.size.z > 0.0));
}

/// Puts the player at the top of the demo stairs, facing nothing in particular.
fn at_stairs() -> (World, Entity, Stairs) {
    let (mut world, me) = world();
    let stairs = world.layout().stairs[0];
    let top = stairs.rect.center() - stairs.down * 2.5;
    world.entities.places[me].pos = top;
    (world, me, stairs)
}

#[test]
fn stairs_lead_down_and_back_up() {
    let (mut world, me, stairs) = at_stairs();
    let floor = |w: &World| w.floor_z(w.entities.places[me]);
    let mut z = floor(&world);
    assert_eq!(z, 0.0);

    for _ in 0..80 {
        run(&mut world, 1, walk(stairs.down.x, stairs.down.y));
        let next = floor(&world);
        assert!((z - 0.1..=z).contains(&next), "the way down should be a slope: {z} to {next}");
        z = next;
    }
    assert_eq!((world.entities.places[me].deck, z), (1, -DECK_HEIGHT));

    run(&mut world, 90, walk(-stairs.down.x, -stairs.down.y));
    assert_eq!((world.entities.places[me].deck, floor(&world)), (0, 0.0));
}

#[test]
fn stairs_can_only_be_entered_at_their_ends_from_below() {
    let (mut world, me, stairs) = at_stairs();
    let center = stairs.rect.center();
    for start in [center - stairs.down * 3.0, center - glam::Vec2::X * 2.0] {
        let entity = &mut world.entities.places[me];
        (entity.deck, entity.pos) = (1, start);
        let dir = (center - start).normalize();
        run(&mut world, 120, walk(dir.x, dir.y));
        let entity = world.entities.places[me];
        assert_eq!(world.floor_z(entity), Layout::deck_z(1), "went up from {start}");
        assert!(!stairs.rect.contains(entity.pos), "got in from {start}: {}", entity.pos);
    }
}

/// How high someone's feet are in the world, also in the air.
fn feet(world: &World, person: Entity) -> f32 {
    world.floor_z(world.entities.places[person]) + world.entities.bodies[person].height
}

#[test]
fn people_fall_into_the_stairwell_without_jumping_around() {
    let (_, _, stairs) = at_stairs();
    let center = stairs.rect.center();
    let port = center - glam::Vec2::X * 2.0;
    let near_the_top = port - stairs.down * 1.5;
    for (start, knocked) in [(port, false), (near_the_top, false), (port, true)] {
        let (mut world, me, _) = at_stairs();
        world.entities.places[me].pos = start;
        let aim = if knocked { 0.0 } else { (center - start).to_angle() };
        let dir = glam::Vec2::from_angle(aim);
        let push = PlayerInput { knock: Some(0.0), aim, ..Default::default() };
        run(&mut world, 1, PlayerInput { aim, ..Default::default() });
        run(&mut world, 1, if knocked { push } else { walk(dir.x, dir.y) });
        let (mut fell, mut tumbled) = (false, false);
        let place = |w: &World| w.entities.places[me].pos.extend(feet(w, me));
        let mut last = place(&world);
        for _ in 0..240 {
            let input = if fell { PlayerInput::default() } else { walk(dir.x, dir.y) };
            run(&mut world, 1, PlayerInput { aim, ..input });
            let now = place(&world);
            assert!(now.distance(last) < 0.2, "from {start}: jumped from {last} to {now}");
            last = now;
            fell |= now.z < -0.05;
            tumbled |= world.entities.bodies[me].tumble.is_some();
        }
        let place = world.entities.places[me];
        assert!(fell && stairs.rect.contains(place.pos), "from {start}: {}", place.pos);
        assert_eq!(tumbled, start != near_the_top, "only long falls hurt: {start}");
        assert!(world.in_control(me) && !world.entities.bodies[me].in_air());
        let floor = world.floor_z(place);
        // And they can walk on from there.
        run(&mut world, 180, walk(stairs.down.x, stairs.down.y));
        assert_eq!(world.floor_z(world.entities.places[me]), -DECK_HEIGHT, "stuck at {floor}");
    }
}

#[test]
fn walking_along_the_edge_is_safe() {
    let (mut world, me, stairs) = at_stairs();
    let edge = vec2(stairs.rect.min.x, stairs.rect.max.y - 0.5);
    world.entities.places[me].pos = edge;
    for _ in 0..50 {
        run(&mut world, 1, walk(0.1, -1.0));
        assert_eq!(feet(&world, me), 0.0);
    }
}

#[test]
fn the_abyss_kills_and_the_dead_can_start_again() {
    // Off the far side of the platform, and into the gap between it and the ship.
    for (start, dir) in [(vec2(9.0, 0.0), 1.0), (vec2(-9.0, -14.5), -1.0)] {
        let (mut world, me, on) = outside();
        world.entities.printers = Store::default(); // or they would be back on their own
        world.entities.places[me].pos = start;
        run(&mut world, 30, walk(dir, 0.0));
        assert!(world.alive(me) && !world.in_control(me), "still falling from {start}");
        assert!(feet(&world, me) < world.entities.frames[on].pos.z);
        run(&mut world, 5 * TICK_RATE, walk(-dir, 0.0));
        assert!(!world.alive(me));
        let deep = feet(&world, me);
        assert!(deep < -30.0, "stays down there: {deep}");
        run(&mut world, 20 * TICK_RATE, walk(-dir, 0.0));
        assert!(feet(&world, me) > -100.0, "but not forever");

        run(&mut world, 1, PlayerInput { respawn: true, ..Default::default() });
        let me = world.player(P1).unwrap();
        assert!(world.in_control(me));
        assert_eq!(world.entities.places[me].on, world.spawn.on);
        assert_eq!(world.entities.bodies.iter().count(), 1, "the old body is gone");
    }
}

#[test]
fn what_falls_into_the_abyss_does_not_come_back() {
    let (mut world, me, _) = outside();
    let arm = world.entities.anatomies[me].part("left arm").unwrap();
    let carried = world.sever(me, arm, Vec2::ZERO).unwrap();
    world.entities.places.remove(carried);
    world.entities.crews[me].carrying = Some(carried);
    world.entities.places[me].pos = vec2(9.0, 0.0);
    run(&mut world, 60, walk(1.0, 0.0));
    assert!(!world.in_control(me));
    let leg = world.entities.anatomies[me].part("left leg").unwrap();
    world.sever(me, leg, Vec2::ZERO);
    run(&mut world, 5 * TICK_RATE, PlayerInput::default());
    assert!(!world.alive(me));
    assert_eq!(world.entities.pieces.iter().count(), 0, "nothing lies on the platform");
}

#[test]
fn people_on_the_platform_do_not_fall_into_ships_or_huts() {
    let (mut world, me, on) = outside();
    // Right against the hull.
    let gap = 7.0 - 6.1;
    world.entities.frames[on].pos.x -= gap;
    world.entities.places[me].pos = vec2(-9.0, -2.0);
    run(&mut world, 120, walk(-1.0, 0.0));
    assert!(world.in_control(me));
    for dir in [vec2(1.0, 0.0), vec2(0.0, 1.0)] {
        world.entities.places[me].pos = vec2(5.5, 7.0) - dir * 5.0;
        run(&mut world, 180, walk(dir.x, dir.y));
        assert!(world.in_control(me));
    }
}

#[test]
fn decks_have_their_own_walls() {
    let (mut world, me) = world();
    let hull = world.layout().hull;
    let entity = &mut world.entities.places[me];
    (entity.deck, entity.pos) = (1, vec2(0.0, 6.0));
    // The main deck has a bulkhead at y = 5 here; the cargo bay doesn't.
    run(&mut world, 30, walk(0.0, -1.0));
    assert!(world.entities.places[me].pos.y < 4.5);
    run(&mut world, 600, walk(-1.0, 0.0));
    assert!(world.entities.places[me].pos.x > hull.min.x);
}

#[test]
fn floors_stop_shots() {
    let (mut world, me) = world();
    let npc = world.entities.places[world.npc_id()].pos;
    let entity = &mut world.entities.places[me];
    (entity.deck, entity.pos) = (1, npc + Vec2::Y);
    run(&mut world, 1, gun());
    let events = shoot(&mut world, PlayerInput { aim: -FRAC_PI_2, ..Default::default() });
    assert!(matches!(events[..], [Event::Shot { .. }, Event::Hit { deck: 1, hit: None, .. }]));
}

#[test]
fn helm_is_out_of_reach_from_the_deck_below() {
    let (mut world, me) = world();
    let helm = world.layout().decks[0].stations[0].pos;
    let entity = &mut world.entities.places[me];
    (entity.deck, entity.pos) = (1, helm);
    assert_eq!(world.in_reach(me), None);
}

fn mode(number: usize) -> PlayerInput {
    PlayerInput { slot: Some(number - 1), ..Default::default() }
}

/// A world with the player using a station.
fn at_station(kind: StationKind) -> (World, Entity) {
    let (mut world, me) = world();
    let is_kind = |(_, station): &(Entity, &Station)| station.kind == kind;
    let station = world.entities.stations.iter().find(is_kind).unwrap().0;
    world.entities.places[me] = world.entities.places[station];
    run(&mut world, 1, interact());
    assert_eq!(world.station_used_by(me).map(|(_, kind)| kind), Some(kind));
    (world, me)
}

#[test]
fn fine_mode_stops_when_the_pilot_leaves_but_cruise_keeps_going() {
    let speed_after_leaving = |flight_mode| {
        let (mut world, _) = at_station(StationKind::Helm);
        world.entities.columns = Store::default();
        run(&mut world, 1, mode(flight_mode));
        run(&mut world, 180, walk(0.0, 1.0));
        run(&mut world, 1, interact());
        run(&mut world, 1200, PlayerInput::default());
        world.frame().vel.length()
    };
    assert!(speed_after_leaving(1) < 0.1);
    let cruising = speed_after_leaving(2);
    assert!(cruising > FlightMode::Fine.top_speed() * 2.0, "cruise only reached {cruising}");
}

#[test]
fn station_modes_do_not_change_the_held_item() {
    let (mut world, me) = at_station(StationKind::Radar);
    run(&mut world, 1, mode(2));
    assert_eq!(world.radar().mode, RadarMode::Manual);
    assert_eq!(world.entities.crews[me].selected, HANDS);
}

#[test]
fn unattended_radar_finds_the_column() {
    let (mut world, _) = world();
    run(&mut world, 5 * TICK_RATE, PlayerInput::default());
    let column = *world.column();
    let echoes: Vec<_> = world.radar().echoes().collect();
    assert!(!echoes.is_empty());
    for echo in echoes {
        let error = (echo.pos.distance(column.pos) - column.radius).abs();
        assert!(error <= Radar::CELL, "echo at {echo:?} is {error} m off the surface");
    }
}

#[test]
fn radar_sees_nothing_when_off() {
    let (mut world, _) = at_station(StationKind::Radar);
    let ship = world.ship_id();
    world.entities.insert(ship, Radar::default());
    run(&mut world, 1, mode(3));
    assert_eq!(world.radar().mode, RadarMode::Off);
    run(&mut world, 5 * TICK_RATE, PlayerInput::default());
    assert_eq!(world.radar().echoes().count(), 0);
}

#[test]
fn manual_radar_reaches_further_but_only_where_aimed() {
    let scan = |radar_mode, aim| {
        let (mut world, _) = at_station(StationKind::Radar);
        world.column().pos = vec2(0.0, 140.0);
        run(&mut world, 1, mode(radar_mode));
        run(&mut world, 5 * TICK_RATE, PlayerInput { aim, ..Default::default() });
        world.radar().echoes().count()
    };
    assert_eq!(scan(1, FRAC_PI_2), 0, "out of automatic range");
    assert!(scan(2, FRAC_PI_2) > 0);
    assert_eq!(scan(2, -FRAC_PI_2), 0, "pointed the wrong way");
}

#[test]
fn ramming_the_column_stops_and_dents_the_ship() {
    let (mut world, _) = at_station(StationKind::Helm);
    world.column().pos = vec2(0.0, 60.0);
    run(&mut world, 1, mode(2));
    let events = run(&mut world, 600, walk(0.0, 1.0));
    assert!(events.iter().any(|e| matches!(e, Event::Impact { .. })));

    let hull = world.layout().hull;
    let column = *world.column();
    assert!(world.frame().pos.y + hull.max.y <= column.pos.y - column.radius + 0.01);
    let dents = dents(&world);
    assert!(!dents.is_empty());
    let bow = |(pos, _): &(Vec2, f32)| pos.y > hull.max.y - 5.0;
    assert!(dents.iter().all(bow), "the bow was hit: {dents:?}");
}

#[test]
fn gentle_contact_is_harmless() {
    let (mut world, _) = world();
    let column = *world.column();
    world.frame_mut().pos = (column.pos - Vec2::Y * (column.radius + 10.5)).extend(0.0);
    world.frame_mut().vel = glam::vec3(0.0, 1.5, 0.0);
    let events = run(&mut world, 120, PlayerInput::default());
    assert!(events.is_empty() && dents(&world).is_empty());
}

#[test]
fn a_dead_pilot_frees_the_seat() {
    let (mut world, me) = at_station(StationKind::Helm);
    world.hurt(me, 0, 1000.0, Vec2::ZERO);
    run(&mut world, 1, PlayerInput::default());
    assert_eq!(world.user(StationKind::Helm), None);
}

/// Where the walls of the ship are, that are damaged, and how much health they lost.
fn dents(world: &World) -> Vec<(Vec2, f32)> {
    let walls = &world.entities.walls[world.ship_id()];
    let segments = world.layout().segments().zip(&walls.0);
    let lost = segments.map(|((_, segment), health)| {
        (segment.middle(), segment.toughness().health - f32::from(*health))
    });
    lost.filter(|(_, lost)| *lost > 0.0).collect()
}

fn rock(pos: Vec2, vel: Vec2, radius: f32) -> Debris {
    Debris { pos, vel, radius, spin: glam::Vec3::ZERO, ..World::demo(7).first_debris() }
}

#[test]
fn debris_follows_the_ship_and_avoids_columns() {
    let mut world = World::demo(7);
    let count = world.entities.debris.len();
    assert!(count > 0);
    world.frame_mut().vel = glam::vec3(40.0, 0.0, 0.0);
    for _ in 0..60 * TICK_RATE {
        world.frame_mut().vel.x = 40.0;
        world.step(&BTreeMap::new());
        for debris in world.entities.debris.values() {
            let offset = (debris.pos - world.frame().pos.truncate()).abs().max_element();
            assert!(debris.pos.is_finite() && offset < 180.0, "{offset} m away");
            for column in world.entities.columns.values() {
                let gap = debris.pos.distance(column.pos) - column.radius - debris.radius;
                // Being hit by the ship can push it in a little until the next tick.
                assert!(gap > -1.0, "{gap}");
            }
        }
    }
    assert_eq!(world.entities.debris.len(), count);
}

#[test]
fn drifting_debris_bounces_off_a_parked_ship() {
    let (mut world, _) = world();
    world.add_debris(rock(vec2(20.0, 0.0), vec2(-8.0, 0.0), 2.0));
    let events = run(&mut world, 3 * TICK_RATE, PlayerInput::default());
    let impacts = events.iter().filter(|e| matches!(e, Event::Impact { .. })).count();
    assert_eq!(impacts, 1, "one hit, not one per tick");
    assert!(world.first_debris().vel.x > 0.0, "it came back");
    assert!(world.frame().vel.x < 0.0, "the ship was nudged");
    let starboard = world.layout().hull.max.x;
    assert!(dents(&world).iter().any(|(pos, _)| pos.x == starboard));
}

#[test]
fn bigger_debris_does_more_damage() {
    let damage = |radius| {
        let (mut world, _) = world();
        world.add_debris(rock(vec2(0.0, 20.0), Vec2::ZERO, radius));
        world.frame_mut().vel.y = 20.0;
        run(&mut world, TICK_RATE, PlayerInput::default());
        dents(&world).iter().map(|(_, lost)| lost).sum::<f32>()
    };
    assert!(damage(3.0) > damage(1.0) * 2.0);
}

#[test]
fn debris_never_ends_up_inside_a_turning_ship() {
    let (mut world, _) = world();
    world.add_debris(rock(vec2(-7.5, -9.0), Vec2::ZERO, 1.0));
    world.frame_mut().turn_rate = -1.5;
    for _ in 0..TICK_RATE {
        world.step(&BTreeMap::new());
        let local = world.frame().to_local(world.first_debris().pos.extend(0.0)).truncate();
        assert!(!world.layout().hull.contains(local));
    }
    assert!(world.first_debris().vel.length() > 1.0, "it was swatted away");
}

#[test]
fn radar_forgets_moving_things_but_not_columns() {
    let (mut world, _) = world();
    world.add_debris(rock(vec2(-50.0, 0.0), Vec2::ZERO, 6.0));
    run(&mut world, 5 * TICK_RATE, PlayerInput::default());
    let contacts: Vec<_> = world.radar().contacts(world.tick).collect();
    for level in 0..Radar::HEIGHTS.len() {
        assert!(contacts.iter().any(|blip| blip.level == level), "nothing at level {level}");
    }
    for blip in contacts {
        let height = Radar::HEIGHTS[blip.level];
        let point = (blip.pos - world.first_debris().pos).extend(height);
        // Distance to the nearest box face, for a point that is not outside every box.
        let off_surface = |part: &DebrisPart| {
            let local = part.rotation.inverse() * (point - part.center);
            (local.abs() - part.size * 0.5).max_element().abs()
        };
        let error = world.first_debris().parts().iter().map(off_surface).fold(f32::MAX, f32::min);
        assert!(error < 0.01, "{error} m off the surface");
    }
    let echoes = world.radar().echoes().count();
    assert!(echoes > 0);

    world.entities.debris = Store::default();
    world.entities.columns = Store::default();
    run(&mut world, 7 * TICK_RATE, PlayerInput::default());
    assert_eq!(world.radar().contacts(world.tick).count(), 0);
    assert_eq!(world.radar().echoes().count(), echoes);
}

#[test]
fn radar_tracks_moving_things_without_leaving_a_trail() {
    let (mut world, _) = world();
    world.entities.columns = Store::default();
    world.add_debris(rock(vec2(-40.0, -30.0), vec2(0.0, 3.0), 2.0));
    run(&mut world, 5 * TICK_RATE, PlayerInput::default());
    let mut last_seen = 0;
    for tick in 0..5 * TICK_RATE {
        run(&mut world, 1, PlayerInput::default());
        for blip in world.radar().contacts(world.tick) {
            last_seen = tick;
            // At most one turn of the beam behind.
            let lag = blip.pos.distance(world.first_debris().pos) - 2.0;
            assert!(lag < 3.0 * 2.7, "{lag} m behind");
        }
        // The beam can erase the old position just before it finds the new one.
        assert!(tick - last_seen < 10);
    }
}

#[test]
fn debris_parts_fit_inside_its_collision_circle() {
    for debris in World::demo(7).entities.debris.values() {
        for part in debris.parts() {
            assert!(part.center.length() + part.size.length() * 0.5 <= debris.radius);
        }
    }
}

#[test]
fn noclip_passes_walls_and_turning_it_off_comes_back_aboard() {
    let (mut world, me) = world();
    run(&mut world, 120, PlayerInput { noclip: true, ..walk(0.0, 1.0) });
    assert!(!world.layout().hull.contains(world.entities.places[me].pos));
    run(&mut world, 1, PlayerInput::default());
    let (pos, hull) = (world.entities.places[me].pos, world.layout().hull);
    assert!(pos.cmpgt(hull.min).all() && pos.cmplt(hull.max).all(), "left at {pos}");
}

#[test]
fn ceiling_lights_are_not_inside_walls() {
    for deck in Layout::demo().decks {
        assert!(!deck.lights.is_empty());
        for light in &deck.lights {
            let inside = |b: &&Block| b.kind.blocks_sight() && b.shape.contains(*light);
            assert!(deck.blocks().iter().find(inside).is_none(), "{light}");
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
    assert!(switched.entities.columns.is_empty(), "the column belongs to the towers");
    assert_eq!(switched.surfaces().count(), 1);
    // Whoever guards the surroundings is replaced too.
    for world in [&mut world, &mut switched] {
        let platform = world.surfaces().next().unwrap();
        world.remove(platform);
    }
    assert_eq!(switched.frame(), world.frame());
    let (new, old) = (&switched.entities, &world.entities);
    assert_eq!((&new.places, &new.crews, &new.npcs), (&old.places, &old.crews, &old.npcs));
    assert_eq!((&new.debris, &new.ships, &new.doors), (&old.debris, &old.ships, &old.doors));
}

#[test]
fn the_wall_in_space_stops_the_ship_and_debris_and_shows_on_the_radar() {
    let mut world = World::demo(7);
    world.add_player(P1);
    run(&mut world, 1, PlayerInput { biome: Some(Biome::Space), ..Default::default() });
    let wall = world.biome.wall().unwrap();
    let start_inside: Vec<bool> = world.entities.debris.values().map(|d| d.pos.x > wall).collect();
    for _ in 0..600 {
        world.frame_mut().vel.x = 20.0;
        run(&mut world, 1, PlayerInput::default());
        assert!(world.frame().pos.x + world.layout().hull.max.x < wall + 0.5);
    }
    assert!(!dents(&world).is_empty());
    assert!(start_inside.contains(&true) && start_inside.contains(&false));
    assert!(world.entities.debris.values().all(|d| (d.pos.x - wall).abs() > d.radius - 0.1));
    let on_wall = world.radar().echoes().filter(|echo| (echo.pos.x - wall).abs() < 0.6).count();
    assert!(on_wall > 100, "{on_wall}");
}

/// The player just inside the hatch on the lower deck, beside the platform.
fn at_hatch() -> (World, Entity, Entity) {
    let mut world = World::demo(7);
    world.entities.debris = Store::default();
    let me = world.add_player(P1);
    let place = &mut world.entities.places[me];
    (place.deck, place.pos) = (1, vec2(5.0, 4.3));
    let platform = world.surfaces().next().unwrap();
    (world, me, platform)
}

fn open_hatch(world: &mut World) {
    run(world, 1, interact());
    run(world, 2 * TICK_RATE, PlayerInput::default());
}

#[test]
fn the_hatch_leads_onto_the_platform_and_back() {
    let (mut world, me, platform) = at_hatch();
    let ship = world.ship_id();
    run(&mut world, 60, walk(1.0, 0.0));
    assert!(world.entities.places[me].pos.x < 6.0, "it starts closed");

    open_hatch(&mut world);
    let mut last = world.position(world.entities.places[me]);
    for _ in 0..90 {
        run(&mut world, 1, walk(1.0, 0.0));
        let next = world.position(world.entities.places[me]);
        assert!(next.distance(last) < 0.2, "no jumps: {last} to {next}");
        last = next;
    }
    assert_eq!(world.entities.places[me].on, platform);
    run(&mut world, 120, walk(-1.0, 0.0));
    let place = world.entities.places[me];
    assert_eq!((place.on, place.deck), (ship, 1));
}

#[test]
fn an_open_hatch_leads_into_the_abyss_when_the_ship_is_away_from_the_platform() {
    let (mut world, me, _) = at_hatch();
    world.frame_mut().pos.x -= 20.0;
    open_hatch(&mut world);
    run(&mut world, 50, PlayerInput::default());
    let mut last = 0.0;
    while world.in_control(me) && last < 9.0 {
        last = world.entities.places[me].pos.x;
        run(&mut world, 1, walk(1.0, 0.0));
    }
    assert!((7.9..8.2).contains(&last), "falls off the end of the ramp, not at {last}");
    run(&mut world, 5 * TICK_RATE, PlayerInput::default());
    assert!(!world.alive(me));
}

#[test]
fn only_people_aboard_move_with_the_ship() {
    let (mut world, outside, platform) = at_hatch();
    let aboard = world.add_player(PlayerId(2));
    open_hatch(&mut world);
    run(&mut world, 90, walk(1.0, 0.0));
    run(&mut world, 30, PlayerInput::default()); // until they stopped
    assert_eq!(world.entities.places[outside].on, platform);

    let at = |w: &World, e| w.position(w.entities.places[e]);
    let before = (at(&world, outside), at(&world, aboard));
    let seat = world.entities.places[aboard];
    world.frame_mut().vel = glam::vec3(-6.0, 2.0, 0.0);
    world.frame_mut().turn_rate = 0.5;
    run(&mut world, TICK_RATE, PlayerInput::default());
    assert_eq!(at(&world, outside), before.0);
    assert!(at(&world, aboard).distance(before.1) > 2.0);
    assert_eq!(world.entities.places[aboard], seat, "nothing aboard notices");
}

#[test]
fn stepping_across_keeps_the_place_and_direction_in_the_world() {
    // A ship turned the other way, so that its frame differs from the one of the platform.
    let (mut world, me, platform) = at_hatch();
    *world.frame_mut() = Frame { heading: 0.03, ..Frame::at(glam::vec3(-0.5, 0.0, 0.0)) };
    open_hatch(&mut world);
    let aim = 0.4;
    let world_facing = |w: &World| {
        w.entities.bodies[me].facing + w.entities.frames[w.entities.places[me].on].heading
    };
    for _ in 0..200 {
        let before = (world.entities.places[me].on, world.position(world.entities.places[me]));
        run(&mut world, 1, PlayerInput { aim, ..walk(1.0, 0.0) });
        if world.entities.places[me].on != before.0 {
            assert_eq!(world.entities.places[me].on, platform);
            assert!((world_facing(&world) - (aim + world.frame().heading)).abs() < 1e-4);
            assert!(world.position(world.entities.places[me]).distance(before.1) < 0.2);
            return;
        }
    }
    panic!("never got across");
}

#[test]
fn two_ships_have_their_own_pilots_and_damage() {
    let (mut world, me) = at_station(StationKind::Helm);
    world.entities.columns = Store::default();
    let start = Frame { heading: 1.0, ..Frame::at(glam::vec3(-80.0, 0.0, 0.0)) };
    let other = world.add_ship(Layout::demo(), start);
    let p2 = PlayerId(2);
    let second = world.add_player(p2);
    let helm = world.layout().decks[0].stations[0].pos;
    world.entities.places[second] = Place { on: other, deck: 0, pos: helm };
    world.step(&BTreeMap::from([(p2, interact())]));
    assert!(world.station_used_by(second).is_some() && world.station_used_by(me).is_some());

    for _ in 0..60 {
        world.step(&BTreeMap::from([(p2, walk(0.0, 1.0))]));
    }
    assert_eq!(world.frame().pos, glam::Vec3::ZERO, "only the piloted ship moves");
    let moved = world.entities.frames[other].pos - start.pos;
    assert!(moved.normalize().dot(start.rotation() * glam::Vec3::Y) > 0.99);
}

#[test]
fn the_hatch_does_not_close_on_people() {
    let (mut world, me, _) = at_hatch();
    open_hatch(&mut world);
    run(&mut world, 25, walk(1.0, 0.0));
    run(&mut world, 30, PlayerInput::default()); // until they stopped
    let place = world.entities.places[me];
    assert!(place.pos.x > 6.0 && place.on == world.ship_id());
    run(&mut world, 1, interact());
    run(&mut world, 3 * TICK_RATE, PlayerInput::default());
    assert_eq!(world.entities.places[me], place);
    assert!(world.entities.doors.values().all(Door::lets_through));
    run(&mut world, 60, walk(-1.0, 0.0));
    run(&mut world, 2 * TICK_RATE, PlayerInput::default());
    assert!(world.entities.doors.values().all(|door| door.open == 0.0));
}

#[test]
fn people_can_shoot_each_other_through_an_open_hatch_only() {
    let hits = |open| {
        let (mut world, me, platform) = at_hatch();
        let other = world.add_player(PlayerId(2));
        let frame = world.entities.frames[platform];
        let pos = frame.to_local(glam::vec3(10.0, 4.3, 0.0)).truncate();
        world.entities.places[other] = Place { on: platform, deck: 0, pos };
        let whole = world.health(other);
        if open {
            open_hatch(&mut world);
        }
        run(&mut world, 1, gun());
        shoot(&mut world, PlayerInput::default());
        assert!(world.entities.crews[me].held().is_some());
        world.health(other) < whole
    };
    assert!(hits(true));
    assert!(!hits(false));
}

#[test]
fn ships_cannot_fly_through_platforms() {
    let (mut world, _, platform) = at_hatch();
    let mut hits = 0;
    for _ in 0..300 {
        world.frame_mut().vel.x = 8.0;
        hits += run(&mut world, 1, PlayerInput::default()).len();
        let edge = world.entities.frames[platform].pos.x - 9.5;
        assert!(world.frame().pos.x + 6.0 < edge + 0.2);
    }
    assert!(hits > 0);
}

#[test]
fn leaving_frees_the_station_and_removes_the_person() {
    let (mut world, me) = at_station(StationKind::Helm);
    world.leave(P1);
    assert_eq!(world.user(StationKind::Helm), None);
    assert!(world.player(P1).is_none() && !world.entities.places.has(me));
}

#[test]
fn a_patched_copy_follows_the_world() {
    let mut world = World::demo(7);
    let mut copy = world.clone();
    let mut sizes = Vec::new();
    for tick in 0..300 {
        let old = world.clone();
        match tick {
            10 => world.join(P1),
            150 => {
                let wall = Target::Segment(world.ship_id(), 0);
                world.damage(wall, 100.0, None);
                let machines: Vec<Entity> = world.entities.machines.entities().collect();
                for machine in machines {
                    world.damage(Target::Machine(machine), 50.0, None);
                }
            }
            200 => drop(run(
                &mut world,
                1,
                PlayerInput { biome: Some(Biome::Space), ..walk(0.0, 1.0) },
            )),
            250 => world.leave(P1),
            _ => drop(run(&mut world, 1, walk(0.2, -1.0))),
        }
        copy.apply(world.diff(&old));
        assert_eq!(copy, world);
        sizes.push(serde_json::to_string(&world.diff(&old)).unwrap().len());
    }
    assert!(sizes[100] < 20_000, "{} bytes", sizes[100]);
    assert!(dents(&world).len() == 1);
    let saved = serde_json::to_string(&world).unwrap();
    assert_eq!(serde_json::from_str::<World>(&saved).unwrap(), world);
}

fn part(world: &World, person: Entity, name: &str) -> usize {
    world.entities.anatomies[person].part(name).unwrap()
}

/// How far someone gets in a second, after losing these.
fn distance_without(parts: &[&str]) -> f32 {
    let (mut world, me) = world();
    for name in parts {
        let part = part(&world, me, name);
        world.sever(me, part, Vec2::ZERO).unwrap();
    }
    let from = vec2(2.6, 4.0);
    world.entities.places[me].pos = from;
    run(&mut world, 60, walk(0.0, -1.0));
    assert!(world.alive(me));
    world.entities.places[me].pos.distance(from)
}

#[test]
fn bodies_are_described_correctly() {
    for plan in creatures::ALL.map(|plan| plan()) {
        assert_eq!(plan.problem(), None, "{}", plan.name);
        let names: std::collections::BTreeSet<_> = plan.parts.iter().map(|p| &p.name).collect();
        assert_eq!(names.len(), plan.parts.len());
    }
}

#[test]
fn limbs_fall_from_where_they_were_and_can_go_back_on() {
    for plan in creatures::ALL.map(|plan| plan()) {
        for part in (0..plan.parts.len()).filter(|i| plan.parts[*i].role == Role::Leg) {
            for ticks in [0, 23, 31] {
                let mut world = World::demo(7);
                let patrol = [vec2(2.0, 6.0), vec2(-4.6, 6.0)].map(|pos| NavPoint { deck: 0, pos });
                let npc = world.add_npc(plan.clone(), world.spawn.on, patrol, 1.0);
                (0..=ticks).for_each(|_| drop(world.step(&BTreeMap::new())));

                let what = format!("{} of {} after {ticks}", plan.parts[part].name, plan.name);
                let limbs = world.pose(npc, 0.0).limbs(&plan, &world.entities.parts[npc]);
                let before = limbs.iter().find(|limb| limb.part == part).unwrap().points.clone();
                let piece = world.sever(npc, part, Vec2::ZERO).unwrap();
                let points =
                    |world: &World| world.piece_limbs(piece, 0.0).unwrap()[0].points.clone();
                let after = points(&world);
                for i in [0, before.len() - 1] {
                    let jump = before[i].distance(after[i]);
                    assert!(jump < 0.25, "{what}: {jump}");
                }

                (0..60).for_each(|_| drop(world.step(&BTreeMap::new())));
                assert!(points(&world).iter().all(|p| (0.0..0.6).contains(&p.z)), "{what}");
                assert!(world.attach(piece, npc), "{what}");
                assert!(world.entities.parts[npc].has(part) && !world.entities.pieces.has(piece));
            }
        }
    }
}

#[test]
fn losing_legs_slows_people_down_but_never_stops_them() {
    let walked = distance_without(&[]);
    let hopped = distance_without(&["left leg"]);
    let crawled = distance_without(&["left leg", "right leg"]);
    let dragged = distance_without(&["left leg", "right leg", "left arm", "right arm"]);
    assert!(walked > hopped && hopped > crawled, "{walked} {hopped} {crawled}");
    assert!(dragged > 0.5);
}

#[test]
fn feet_stay_put_between_steps_and_never_fall_far_behind() {
    for (plan, speed) in [(creatures::human(), 1.0), (creatures::spider(), 1.0)] {
        let mut world = world().0;
        let ship = world.ship_id();
        let patrol = [vec2(2.0, 6.0), vec2(-4.6, 6.0)].map(|pos| NavPoint { deck: 0, pos });
        let npc = world.add_npc(plan, ship, patrol, speed);
        let mut stretched = 0;
        let (mut steps, mut old) = (0, world.entities.feet[npc].clone());
        for tick in 0..600 {
            world.step(&BTreeMap::new());
            let feet = world.entities.feet[npc].clone();
            for (new, old) in feet.0.iter().zip(&old.0) {
                if let (Some(new), Some(old)) = (new, old)
                    && new.since != old.since
                {
                    assert_eq!(new.from, old.to, "steps start where the foot was");
                    steps += 1;
                }
            }
            old = feet;
            if tick < 10 {
                continue;
            }
            let (plan, parts) = (&world.entities.anatomies[npc], &world.entities.parts[npc]);
            let pose = world.pose(npc, 0.0);
            for limb in pose.limbs(plan, parts) {
                if plan.parts[limb.part].role == Role::Leg {
                    let off = limb.points.last().unwrap().distance(pose.ends[limb.part]);
                    // Only when suddenly turning back.
                    stretched += usize::from(off > 0.05);
                    assert!(off < 0.5, "{} is {off} from its foot", plan.parts[limb.part].name);
                }
            }
        }
        assert!(steps > 40, "{steps}");
        assert!(stretched < 30, "{stretched}");
    }
}

/// Circles with the cursor on one side, circles looking ahead, and turning back suddenly.
#[test]
fn legs_stay_close_to_the_body_and_never_jump() {
    let turns = [0.0, 180.0, 0.0, 90.0, -90.0, 180.0, 0.0, 180.0_f32];
    for way in ["strafing", "circling", "turning back"] {
        let mut world = World::demo(1);
        let on = world.surfaces().next().unwrap();
        world.spawn = Place { on, deck: 0, pos: Vec2::ZERO };
        let me = world.add_player(P1);
        let plan = world.entities.anatomies[me].clone();
        let (mut before, mut speeds): (Vec<Vec3>, Vec<Vec3>) = Default::default();
        for tick in 0..240 {
            let angle = match way {
                "turning back" => turns[tick / 30],
                _ => (tick / 12) as f32 * -45.0,
            };
            let angle = angle.to_radians();
            let movement = Vec2::from_angle(angle);
            let aim = if way == "circling" { angle } else { 0.0 };
            run(&mut world, 1, PlayerInput { movement, aim, ..Default::default() });

            let limbs = world.pose(me, 0.0).limbs(&plan, &world.entities.parts[me]);
            let legs = limbs.iter().filter(|limb| plan.parts[limb.part].role == Role::Leg);
            let middle = world.entities.places[me].pos.extend(0.0);
            let feet: Vec<Vec3> = legs
                .map(|leg| {
                    let (hip, foot) = (leg.points[0], leg.points[leg.points.len() - 1]);
                    let reach = (foot - hip).truncate().length();
                    assert!(reach < 0.45, "{way}, tick {tick}: {reach} from the hip");
                    foot - middle
                })
                .collect();
            let now: Vec<Vec3> = feet.iter().zip(&before).map(|(new, old)| *new - *old).collect();
            for (new, old) in now.iter().zip(&speeds) {
                let jump = new.distance(*old);
                assert!(tick < 20 || jump < 0.12, "{way}, tick {tick}: jumped {jump}");
            }
            (before, speeds) = (feet, now);
        }
    }
}

#[test]
fn nobody_steps_while_standing_still() {
    let (mut world, me) = world();
    run(&mut world, 60, walk(-1.0, 0.0));
    run(&mut world, 60, PlayerInput::default());
    let feet = world.entities.feet[me].clone();
    run(&mut world, 60, PlayerInput::default());
    assert_eq!(world.entities.feet[me], feet);
}

#[test]
fn shots_hit_the_part_they_are_aimed_at_until_it_comes_off() {
    for name in ["head", "torso", "left leg", "right arm"] {
        let (mut world, me) = world();
        let other = world.add_player(PlayerId(2));
        // Face to face, or the arms are in the way of the torso.
        world.entities.places[me].pos = vec2(-1.5, 9.0);
        world.entities.places[other].pos = vec2(-1.5, 6.0);
        run(&mut world, 30, PlayerInput { aim: -FRAC_PI_2, ..gun() });
        let part = part(&world, other, name);
        for shot in 0..10 {
            let entities = &world.entities;
            let pose = world.pose(other, 0.0);
            let limbs = pose.limbs(&entities.anatomies[other], &entities.parts[other]);
            let Some(limb) = limbs.iter().find(|limb| limb.part == part) else { break };
            let to = limb.points[0].midpoint(limb.points[1]);
            let from = entities.places[me].pos.extend(world.pose(me, 0.0).hold.z);
            let across = (to - from).truncate();
            let aim = across.to_angle();
            let slope = (to.z - from.z) / across.length();
            // The gun moves with whoever turns, but not up or down.
            let hits = hits(&shoot(&mut world, PlayerInput { aim, slope, ..Default::default() }));
            assert_eq!(hits, [Some((other, part))], "{name}, shot {shot}");
            if !world.alive(other) {
                break;
            }
        }
        let vital = world.entities.anatomies[other].parts[part].vital;
        assert_eq!(world.alive(other), !vital, "{name}");
        // The root stays where it is.
        assert_eq!(world.entities.parts[other].has(part), part == 0, "{name}");
        assert_eq!(world.entities.pieces.len(), usize::from(part != 0));
    }
}

#[test]
fn a_severed_leg_can_be_carried_to_its_owner_and_put_back() {
    let (mut world, me) = world();
    let other = world.add_player(PlayerId(2));
    world.entities.places[other].pos = vec2(-4.0, 6.0);
    let leg = part(&world, other, "left leg");
    let piece = world.sever(other, leg, vec2(0.0, 0.0)).unwrap();
    run(&mut world, 60, PlayerInput::default());
    world.entities.places[me].pos = vec2(-3.2, 6.0);

    run(&mut world, 1, interact());
    assert_eq!(world.entities.crews[me].carrying, Some(piece));
    assert!(!world.entities.places.has(piece));
    assert_eq!(world.patient(me), Some(other));
    // Out of reach, it is only put down.
    world.entities.places[me].pos = vec2(0.0, 6.4);
    assert_eq!(world.patient(me), None);
    run(&mut world, 1, interact());
    assert!(world.entities.places.has(piece));
    run(&mut world, 1, interact());
    world.entities.places[me].pos = vec2(-3.2, 6.0);
    run(&mut world, 1, interact());
    assert!(world.entities.parts[other].has(leg));
    assert!(world.entities.pieces.is_empty() && !world.entities.anatomies.has(piece));
    assert_eq!(world.entities.crews[me].carrying, None);

    // Everyone can also help themselves, with whichever leg there is.
    let right = part(&world, me, "right leg");
    world.sever(me, leg, Vec2::ZERO).unwrap();
    world.sever(me, right, Vec2::ZERO).unwrap();
    for _ in 0..2 {
        run(&mut world, 1, interact());
        assert_eq!(world.patient(me), Some(me));
        run(&mut world, 1, interact());
    }
    assert!(world.entities.parts[me].has(leg) && world.entities.parts[me].has(right));
}

#[test]
fn the_dead_drop_what_they_carry_and_parts_of_others_do_not_fit() {
    let (mut world, me) = world();
    let spider = world.entities.npcs.entities().nth(1).unwrap();
    let leg = part(&world, spider, "left leg 1");
    let piece = world.sever(spider, leg, Vec2::ZERO).unwrap();
    let mine = part(&world, me, "left leg");
    world.sever(me, mine, Vec2::ZERO).unwrap();
    assert_eq!(world.fits(piece, me), None);
    assert_eq!(world.fits(piece, spider), Some(leg));

    world.entities.places.remove(piece);
    world.entities.crews[me].carrying = Some(piece);
    world.hurt(me, 0, 1000.0, Vec2::ZERO);
    run(&mut world, 1, PlayerInput::default());
    assert!(world.entities.places.has(piece));
}

#[test]
fn guns_work_with_any_number_of_arms_but_worse() {
    let shooting = |lost: &[&str]| {
        let (mut world, me) = world();
        for name in lost {
            let part = part(&world, me, name);
            world.sever(me, part, Vec2::ZERO).unwrap();
        }
        run(&mut world, 1, pick(Item::Rifle));
        let spread = world.spread(me);
        (shots(&run(&mut world, 120, PlayerInput { fire: true, ..Default::default() })), spread)
    };
    let [two, one, none] = [&[][..], &["left arm"], &["left arm", "right arm"]].map(shooting);
    assert!(two.0 > one.0 && one.0 > none.0 && none.0 > 0, "{two:?} {one:?} {none:?}");
    assert!(two.1 < one.1 && one.1 < none.1, "{two:?} {one:?} {none:?}");
}

#[test]
fn jumping_comes_back_down_and_needs_a_leg() {
    let jump = PlayerInput { jump: true, ..Default::default() };
    let highest = |lost: &[&str]| {
        let (mut world, me) = world();
        for name in lost {
            let part = part(&world, me, name);
            world.sever(me, part, Vec2::ZERO).unwrap();
        }
        run(&mut world, 1, jump.clone());
        let mut highest = 0.0_f32;
        for _ in 0..90 {
            run(&mut world, 1, PlayerInput::default());
            highest = highest.max(world.entities.bodies[me].height);
        }
        assert!(!world.entities.bodies[me].in_air());
        highest
    };
    let [two, one, none] = [&[][..], &["left leg"], &["left leg", "right leg"]].map(highest);
    assert!(two > 0.4 && two > one && one > 0.2 && none == 0.0, "{two} {one} {none}");
}

#[test]
fn crouching_is_lower_and_slower() {
    let (mut world, me) = world();
    run(&mut world, 30, PlayerInput::default());
    let (hold, speed) = (world.pose(me, 0.0).hold.z, world.speed(me));
    run(&mut world, 30, PlayerInput { crouch: true, ..Default::default() });
    assert!(world.pose(me, 0.0).hold.z < hold - 0.2);
    assert!(world.speed(me) < speed);
    run(&mut world, 1, PlayerInput::default());
    assert_eq!(world.speed(me), speed);
}

fn lunge(aim: f32) -> PlayerInput {
    PlayerInput { aim, crouch: true, ..Default::default() }
}

#[test]
fn crouching_in_a_jump_lunges_and_then_takes_a_while_to_get_up() {
    let (mut world, me) = world();
    world.entities.places[me].pos = vec2(-3.0, 6.0);
    let start = world.entities.places[me].pos;
    run(&mut world, 1, PlayerInput { jump: true, ..Default::default() });
    run(&mut world, 5, PlayerInput::default());
    run(&mut world, 1, lunge(0.0));
    assert!(!world.in_control(me));

    // No turning, walking, shooting or using things until they stand.
    let all = PlayerInput { fire: true, interact: true, jump: true, aim: 2.0, ..walk(-1.0, 0.0) };
    let mut ticks = 0;
    let mut lowest = f32::MAX;
    while !world.in_control(me) {
        let shots = world.step(&BTreeMap::from([(P1, all.clone())]));
        let landed = |e: &Event| matches!(e, Event::Landed { .. } | Event::Door { .. });
        assert!(shots.iter().all(landed) || world.in_control(me));
        let head = part(&world, me, "head");
        lowest = lowest.min(
            world
                .pose(me, 0.0)
                .at(&world.entities.anatomies[me], {
                    world.entities.anatomies[me].parts[head].joint
                })
                .z,
        );
        ticks += 1;
        assert!(ticks < 5 * TICK_RATE, "they get up in the end");
    }
    let moved = world.entities.places[me].pos - start;
    assert!((2.0..5.0).contains(&moved.x) && moved.y.abs() < 0.1, "{moved}");
    assert!(ticks > TICK_RATE, "{ticks}");
    assert!(lowest < 0.5, "{lowest}");
    run(&mut world, 30, walk(-1.0, 0.0));
    assert!(world.entities.places[me].pos.x < start.x + moved.x - 1.0, "and can walk again");
}

#[test]
fn holding_crouch_while_jumping_does_not_lunge() {
    let (mut world, me) = world();
    run(&mut world, 10, lunge(0.0));
    run(&mut world, 1, PlayerInput { jump: true, ..lunge(0.0) });
    run(&mut world, 10, lunge(0.0));
    assert!(world.in_control(me) && world.entities.bodies[me].in_air());
}

#[test]
fn everyone_gets_up_after_being_knocked_down() {
    for plan in creatures::ALL.map(|plan| plan()) {
        for angle in [0.0, 1.0, PI] {
            for lost in 0..3 {
                let mut world = World::demo(7);
                let spot = Place { on: world.ship_id(), deck: 0, pos: vec2(-1.0, 7.0) };
                let someone = world.add_body(plan.clone(), spot, 0.0);
                let legs = (0..plan.parts.len()).filter(|i| plan.parts[*i].role == Role::Leg);
                for leg in legs.take(lost) {
                    world.sever(someone, leg, Vec2::ZERO);
                }
                run(&mut world, 10, PlayerInput::default());
                world.knock_down(someone, Vec2::from_angle(angle) * 4.0, 2.5);
                for _ in 0..4 * TICK_RATE {
                    run(&mut world, 1, PlayerInput::default());
                    for limb in
                        world.pose(someone, 0.0).limbs(&plan, &world.entities.parts[someone])
                    {
                        for point in limb.points {
                            assert!(
                                point.z > -0.05,
                                "{} {} {:?} under the floor: {point}",
                                plan.name,
                                plan.parts[limb.part].name,
                                world.entities.bodies[someone]
                            );
                        }
                    }
                }
                assert!(world.in_control(someone), "{} without {lost} legs", plan.name);
            }
        }
    }
}

#[test]
fn walking_spoils_aim_at_once_and_standing_brings_it_back_slowly() {
    let still = PlayerInput::default();
    let crouched = PlayerInput { crouch: true, ..still.clone() };
    for item in [Item::Rifle, Item::Shotgun] {
        let (mut world, me) = world();
        world.entities.places[me].pos = vec2(-3.0, 6.0);
        run(&mut world, 1, pick(item));
        run(&mut world, 60, still.clone());
        let best = world.spread(me);
        run(&mut world, 60, crouched.clone());
        assert_eq!(world.spread(me), best, "crouching does not make it better than standing");

        run(&mut world, 20, walk(1.0, 0.0));
        let walking = world.spread(me);
        assert!(walking > best * 1.5, "{item:?}: {best} {walking}");
        let ticks = |input: PlayerInput| {
            let mut world = world.clone();
            let needed = (0..600).find(|_| {
                run(&mut world, 1, input.clone());
                world.spread(me) == best
            });
            needed.unwrap()
        };
        let (standing, crouching) = (ticks(still.clone()), ticks(crouched.clone()));
        assert!((25..100).contains(&standing), "{item:?}: {standing} ticks");
        assert!(crouching * 3 < standing * 2, "{item:?}: {crouching} and {standing} ticks");
        assert!(ticks(PlayerInput { crouch: true, ..still.clone() }) > 10);

        run(&mut world, 1, PlayerInput { jump: true, ..still.clone() });
        run(&mut world, 5, still.clone());
        let jumping = world.spread(me);
        assert!(jumping > walking, "{item:?}: {jumping}");
        run(&mut world, 1, crouched.clone());
        run(&mut world, 60, still.clone());
        assert!(!world.in_control(me), "still lying there after a lunge");
        assert_eq!(world.spread(me), jumping);
    }
}

#[test]
fn the_pistol_stays_accurate_while_walking() {
    let (mut world, me) = world();
    world.entities.places[me].pos = vec2(-3.0, 6.0);
    run(&mut world, 1, pick(Item::Pistol));
    run(&mut world, 60, PlayerInput::default());
    let best = world.spread(me);
    run(&mut world, 20, walk(1.0, 0.0));
    assert!(world.entities.bodies[me].vel.length() > 1.0, "not walking");
    let walking = world.spread(me);
    assert!(walking > best && walking < best * 1.5, "{best} {walking}");

    run(&mut world, 1, PlayerInput { jump: true, ..Default::default() });
    run(&mut world, 5, PlayerInput::default());
    assert!(world.spread(me) > walking * 3.0, "jumping still spoils it");
}

#[test]
fn guns_run_out_and_can_be_reloaded() {
    let noises = |events: &[Event], which| {
        events.iter().filter(|e| matches!(e, Event::Gun { noise, .. } if *noise == which)).count()
    };
    let fire = PlayerInput { fire: true, ..Default::default() };
    let reload = PlayerInput { reload: true, ..Default::default() };
    for item in [Item::Pistol, Item::Rifle, Item::Shotgun] {
        let (mut world, me) = world();
        let gun = item.gun().unwrap();
        let loaded =
            |w: &World| w.entities.crews[me].shooting.loaded[w.entities.crews[me].selected];
        run(&mut world, 1, pick(item));
        let held = run(&mut world, 60, fire.clone());
        assert_eq!(shots(&held) > 1, gun.automatic, "{item:?}");
        run(&mut world, 60, PlayerInput::default());
        while loaded(&world) > 0 {
            let before = loaded(&world);
            let events = shoot(&mut world, PlayerInput::default());
            run(&mut world, 60, PlayerInput::default());
            assert_eq!((shots(&events), loaded(&world)), (1, before - 1), "{item:?}");
        }
        let empty = run(&mut world, 30, fire.clone());
        assert_eq!((shots(&empty), noises(&empty, GunNoise::Empty)), (0, 1), "{item:?}: one click");

        run(&mut world, 1, PlayerInput::default());
        let mut events = run(&mut world, 1, reload.clone());
        let rounds = if gun.shells { gun.magazine as f32 } else { 1.0 };
        let needed = (gun.reload * rounds * 60.0) as u32;
        events.extend(run(&mut world, needed - 10, PlayerInput::default()));
        assert!(loaded(&world) < gun.magazine);
        events.extend(run(&mut world, 20, PlayerInput::default()));
        assert_eq!(loaded(&world), gun.magazine, "{item:?}");
        assert_eq!(noises(&events, GunNoise::Reload), 1);
        assert_eq!(noises(&events, GunNoise::Loaded), 1);
        assert!(run(&mut world, 1, reload.clone()).is_empty(), "already full");
        assert_eq!(shots(&shoot(&mut world, PlayerInput::default())), 1);

        // Putting it away stops that.
        run(&mut world, 1, reload.clone());
        run(&mut world, 1, PlayerInput { slot: Some(HANDS), ..Default::default() });
        run(&mut world, 300, pick(item));
        assert_eq!(loaded(&world), gun.magazine - 1);
    }
}

#[test]
fn a_shotgun_can_shoot_while_it_is_being_loaded() {
    let (mut world, me) = world();
    run(&mut world, 1, pick(Item::Shotgun));
    let slot = world.entities.crews[me].selected;
    world.entities.crews[me].shooting.loaded[slot] = 1;
    run(&mut world, 1, PlayerInput { reload: true, ..Default::default() });
    run(&mut world, 10, PlayerInput::default());
    let events = shoot(&mut world, PlayerInput::default());
    assert_eq!((shots(&events), hits(&events).len()), (1, 5));
    assert_eq!(world.entities.crews[me].shooting.reloading, None);
}

#[test]
fn bullets_take_time_so_people_can_get_out_of_the_way() {
    let (mut world, me, on) = outside();
    world.entities.places[me] = Place { on, deck: 0, pos: vec2(0.0, -15.0) };
    let there = Place { on, deck: 0, pos: vec2(0.0, 0.0) };
    let target = world.add_body(creatures::human(), there, 0.0);
    run(&mut world, 60, PlayerInput { aim: FRAC_PI_2, ..gun() });
    let aim = PlayerInput { aim: FRAC_PI_2, fire: true, ..Default::default() };

    let mut moved = world.clone();
    run(&mut world, 1, aim.clone());
    let bullet = *world.entities.bullets.values().next().unwrap();
    let flown = bullet.at(world.tick, 0.0).distance(bullet.from);
    assert!((flown - 110.0 / 60.0).abs() < 0.01, "{flown}");
    let still = PlayerInput { fire: false, ..aim.clone() };
    let hit = hits(&run(&mut world, 20, still.clone()));
    assert!(matches!(hit[..], [Some((who, _))] if who == target), "{hit:?}");
    assert!(world.entities.bullets.is_empty());

    run(&mut moved, 4, aim.clone());
    moved.entities.places[target].pos.x += 3.0;
    assert!(hits(&run(&mut moved, 30, still)).iter().all(Option::is_none));
}

#[test]
fn shots_stay_in_the_circle_and_fill_it() {
    let (mut world, me, on) = outside();
    world.entities.places[me] = Place { on, deck: 0, pos: vec2(0.0, -14.0) };
    run(&mut world, 1, pick(Item::Shotgun));
    // From above, like a player.
    let goal = vec3(1.0, -8.0, 0.0);
    let from = goal + vec3(-20.0, -20.0, 30.0);
    let sight = Some(Sight { from, dir: goal - from });
    let aim = (goal.truncate() - vec2(0.0, -14.0)).to_angle();
    let input = PlayerInput { sight, aim, ..Default::default() };
    run(&mut world, 60, input.clone());
    let circle = world.aim(me, sight, 0.0, 0.0);
    // Under the cursor, but as high as the gun.
    let sight = circle.sight;
    let off = (goal - sight.from).normalize().cross(sight.dir).length();
    assert!(off < 1e-3 && (circle.center.z - circle.from.z).abs() < 0.01, "{circle:?}");
    let mut furthest = 0.0_f32;
    for _ in 0..6 {
        run(&mut world, 1, PlayerInput { fire: true, ..input.clone() });
        let bullets: Vec<Bullet> = world.entities.bullets.values().cloned().collect();
        assert_eq!(bullets.len(), 5);
        // Until they are gone, and the next one is ready.
        run(&mut world, 150, input.clone());
        for Bullet { from, vel, .. } in bullets {
            assert!(vel.z.abs() < 0.01, "level: {vel}");
            let to = from + vel.normalize() * 20.0;
            // As seen by the player, where it comes closest to the middle.
            let off = |at: Vec3| {
                let along = (at - sight.from).normalize();
                along.cross(sight.dir).length() * circle.center.distance(sight.from)
            };
            let way = (0..=2000).map(|i| off(from.lerp(to, i as f32 / 2000.0)));
            let off = way.fold(f32::INFINITY, f32::min);
            assert!(off < circle.radius * 1.02, "{off} of {}: {to} {circle:?}", circle.radius);
            furthest = furthest.max(off);
        }
    }
    assert!(furthest > circle.radius * 0.7, "{furthest}");
}

#[test]
fn low_clutter_stops_low_bullets_only() {
    let (mut world, me, on) = outside();
    // Behind the crates at -6.2, 5.8.
    world.entities.places[me] = Place { on, deck: 0, pos: vec2(-6.2, 0.0) };
    let there = Place { on, deck: 0, pos: vec2(-6.2, 7.4) };
    let target = world.add_body(creatures::human(), there, 0.0);
    let ready = PlayerInput { aim: FRAC_PI_2, ..gun() };
    run(&mut world, 60, ready.clone());
    let from = world.pose(me, 0.0).hold.z;
    let at = |height: f32| (height - from) / 7.4;
    let straight = PlayerInput { slope: at(1.1), aim: FRAC_PI_2, ..Default::default() };
    let hit = hits(&shoot(&mut world, straight.clone()));
    assert!(matches!(hit[..], [Some((who, _))] if who == target), "{hit:?}");
    run(&mut world, 60, ready);
    assert_eq!(hits(&shoot(&mut world, PlayerInput { slope: at(0.25), ..straight })), [None]);
}

#[test]
fn strange_sights_are_harmless() {
    let (mut world, me) = world();
    run(&mut world, 1, pick(Item::Rifle));
    for (from, dir) in [
        (Vec3::NAN, Vec3::X),
        (Vec3::ZERO, Vec3::ZERO),
        (Vec3::splat(f32::MAX), Vec3::NEG_Z),
        (vec3(0.0, 0.0, -50.0), Vec3::NEG_Z),
        (vec3(0.0, 0.0, 50.0), Vec3::Z),
        (world.entities.places[me].pos.extend(90.0), Vec3::NEG_Z),
    ] {
        let input = PlayerInput { sight: Some(Sight { from, dir }), fire: true, ..gun() };
        run(&mut world, 10, PlayerInput { slot: None, ..input });
        for bullet in world.entities.bullets.values() {
            assert!(bullet.vel.is_finite() && bullet.vel.length() > 50.0, "{from} {dir}");
        }
    }
    run(&mut world, 200, PlayerInput::default());
    assert!(world.entities.bullets.is_empty());
}

#[test]
fn nobody_crawls_with_full_hands() {
    let moved = |lost: &[&str], input: PlayerInput| {
        let (mut world, me) = world();
        for name in lost {
            let part = part(&world, me, name);
            world.sever(me, part, Vec2::ZERO).unwrap();
        }
        run(&mut world, 30, input);
        let from = world.entities.places[me].pos;
        run(&mut world, 60, walk(0.0, -1.0));
        let moved = world.entities.places[me].pos.distance(from);
        assert_eq!(moved < 0.01, world.speed(me) == 0.0);
        // Putting it away always helps.
        run(&mut world, 1, PlayerInput { slot: Some(HANDS), ..Default::default() });
        assert!(world.speed(me) > 0.0);
        moved > 0.3
    };
    let hands = PlayerInput { slot: Some(HANDS), ..Default::default() };
    let (pistol, rifle, shotgun) = (gun(), pick(Item::Rifle), pick(Item::Shotgun));
    let legs = ["left leg", "right leg"];
    assert!(moved(&legs, hands.clone()) && moved(&legs, pistol.clone()));
    assert!(!moved(&legs, rifle.clone()) && !moved(&legs, shotgun));
    let one_arm = ["left leg", "right leg", "left arm"];
    assert!(moved(&one_arm, hands) && !moved(&one_arm, pistol) && !moved(&one_arm, rifle.clone()));
    // Hopping doesn't take hands.
    assert!(moved(&["left leg"], rifle));
}

#[test]
fn guns_wobble_without_enough_hands() {
    let farthest = |item, lost: &[&str]| {
        let (mut world, me, _) = outside();
        for name in lost {
            let part = part(&world, me, name);
            world.sever(me, part, Vec2::ZERO).unwrap();
        }
        run(&mut world, 60, pick(item));
        let (mut far, mut jump, mut last) = (0.0_f32, 0.0_f32, world.wobble(me));
        for _ in 0..600 {
            run(&mut world, 1, PlayerInput::default());
            let now = world.wobble(me);
            (far, jump, last) = (far.max(now.length()), jump.max(now.distance(last)), now);
        }
        assert!(jump < 0.01, "{jump}");
        (far, world.spread(me))
    };
    assert_eq!(farthest(Item::Rifle, &[]).0, 0.0);
    assert_eq!(farthest(Item::Pistol, &["left arm"]).0, 0.0);
    let (steady, one) = (farthest(Item::Rifle, &[]).1, farthest(Item::Rifle, &["left arm"]));
    assert!((0.04..0.12).contains(&one.0), "{}", one.0);
    assert!(one.1 > steady * 5.0, "{} {steady}", one.1);
}

/// The segment of a deck of the ship that is closest to a point.
fn segment_at(world: &World, deck: usize, pos: Vec2) -> usize {
    let segments = world.layout().segments().enumerate().filter(|(_, (on, _))| *on == deck);
    let away = |segment: &Segment| segment.shape().distance(pos);
    segments.min_by(|a, b| away(a.1.1).total_cmp(&away(b.1.1))).unwrap().0
}

fn set_health(world: &mut World, segment: usize, health: u8) {
    let ship = world.ship_id();
    world.entities.walls[ship].0[segment] = health;
}

#[test]
fn only_the_pistol_is_safe_to_use_indoors() {
    let lost = |item: Item, at: Vec2, aim: f32| {
        let (mut world, me) = world();
        world.entities.places[me].pos = at;
        run(&mut world, 1, PlayerInput { aim, ..pick(item) });
        for _ in 0..4 {
            shoot(&mut world, PlayerInput { aim, ..Default::default() });
        }
        dents(&world).iter().map(|(_, lost)| lost).sum::<f32>()
    };
    // A wall, and a window.
    for (at, aim) in [(vec2(-3.0, 6.0), -FRAC_PI_2), (vec2(-5.0, 7.5), PI)] {
        assert_eq!(lost(Item::Pistol, at, aim), 0.0);
        let (rifle, shotgun) = (lost(Item::Rifle, at, aim), lost(Item::Shotgun, at, aim));
        assert!(rifle > 0.0 && shotgun > rifle * 2.5, "rifle {rifle}, shotgun {shotgun}");
    }
    let weakest = Item::Pistol.gun().unwrap().damage;
    let machines =
        [MachineKind::Engine, MachineKind::Battery, MachineKind::Camera(0), MachineKind::Thruster];
    for (target, armour) in machines.map(|kind| (format!("{kind:?}"), kind.toughness().armour)) {
        assert!(weakest < armour, "{target}");
    }
    for plan in creatures::ALL {
        // Everyone can still be shot.
        assert!(plan().parts.iter().all(|part| part.armour < weakest * 0.5));
    }
}

#[test]
fn people_see_and_shoot_through_holes_but_walk_only_where_the_wall_is_gone() {
    let start = vec2(-3.0, 6.5);
    let (mut world, me) = world();
    let wall = segment_at(&world, 0, vec2(-3.0, 5.0));
    let segment = *world.layout().segments().nth(wall).unwrap().1;
    let ship = world.ship_id();
    let along = (segment.ends[1] - segment.ends[0]).normalize();
    let hole = segment.middle() + along * segment.holes()[0].at;
    let sees = |world: &World| {
        let space = world.space(&world.entities.frames[ship]);
        let ends = [1.0, -2.0].map(|off| (hole + Vec2::Y * off).extend(1.2));
        space.is_clear(ends[0], ends[1], Line::Sight(Cover::Low))
    };
    let gets_through = |world: &mut World| {
        world.entities.places[me].pos = vec2(segment.middle().x, start.y);
        run(world, 60, walk(0.0, -1.0));
        world.entities.places[me].pos.y < 4.5
    };
    assert!(!sees(&world) && !gets_through(&mut world));
    set_health(&mut world, wall, 70);
    assert!(sees(&world) && !gets_through(&mut world));
    set_health(&mut world, wall, 0);
    assert!(sees(&world) && gets_through(&mut world));
}

#[test]
fn the_bridge_has_screens_instead_of_windows() {
    let (world, me) = world();
    let layout = world.layout();
    let helm = layout.decks[0].stations.iter().find(|s| s.kind == StationKind::Helm).unwrap();
    let level = &layout.decks[0];
    let mut seen = Vec::new();
    for i in 0..360 {
        let dir = Vec2::from_angle((i as f32).to_radians());
        let far = |stops: fn(BlockKind) -> bool| level.raycast(helm.pos, dir, 50.0, stops);
        let window = far(|kind| kind == BlockKind::Window);
        // Those of other rooms can be seen through the door.
        let at = helm.pos + dir * window;
        let inside = (-3.7..2.2).contains(&at.x) && (-4.2..2.7).contains(&at.y);
        assert!(!inside, "a window at {i} degrees");
        if far(|kind| kind == BlockKind::Screen) <= far(BlockKind::blocks_sight) {
            seen.push(i / 90);
        }
    }
    assert!(seen.len() > 260, "{}", seen.len());
    // And people can get there.
    let structure = &world.entities.structures[world.ship_id()];
    let [from, to] = [world.entities.places[me].pos, helm.pos].map(|pos| NavPoint { deck: 0, pos });
    assert!(structure.nav.path(from, to, &Gates::CLOSED).is_some());
}

#[test]
fn every_camera_is_only_for_its_own_screen() {
    let (mut world, _) = world();
    let ship = world.ship_id();
    let is_camera = |machine: &Machine| machine.kind == MachineKind::Camera(1);
    let camera = world.entities.machines.iter().find(|(_, m)| is_camera(m)).unwrap().0;
    let works = |world: &World| [0, 1, 2, 3].map(|i| world.working(ship, MachineKind::Camera(i)));
    assert_eq!(works(&world), [1.0; 4]);
    world.damage(Target::Machine(camera), 45.0, None);
    assert_eq!(works(&world), [1.0, 0.5, 1.0, 1.0]);
    assert!(world.damage(Target::Machine(camera), 200.0, None).is_some());
    assert_eq!(works(&world), [1.0, 0.0, 1.0, 1.0]);
}

#[test]
fn neighbouring_gaps_join() {
    let (mut world, me) = world();
    let walls = [-4.4, -3.0].map(|x| segment_at(&world, 0, vec2(x, 5.0)));
    assert_ne!(walls[0], walls[1]);
    let ends = world.layout().segments().nth(walls[0]).unwrap().1.ends;
    let joint = ends[1].x.max(ends[0].x);
    for (gone, passes) in [(&walls[..1], false), (&walls[..], true)] {
        for wall in gone {
            set_health(&mut world, *wall, 0);
        }
        world.entities.places[me].pos = vec2(joint, 6.0);
        run(&mut world, 40, walk(0.0, -1.0));
        let pos = world.entities.places[me].pos;
        assert_eq!(pos.y < 4.5 && (pos.x - joint).abs() < 0.1, passes, "{pos}");
    }
}

#[test]
fn people_fall_out_of_the_top_deck_onto_the_platform() {
    for start in [vec2(5.0, 1.8), vec2(5.0, -4.9)] {
        let mut world = World::demo(7);
        world.entities.debris = Store::default();
        let me = world.add_player(P1);
        let platform = world.surfaces().next().unwrap();
        world.entities.places[me].pos = start;
        run(&mut world, 30, walk(1.0, 0.0));
        assert!(world.entities.places[me].pos.x < 6.0, "the wall holds");
        let wall = segment_at(&world, 0, start.with_x(6.0));
        set_health(&mut world, wall, 0);
        let y = world.layout().segments().nth(wall).unwrap().1.middle().y;
        world.entities.places[me].pos.y = y;

        let at = |w: &World| {
            let place = w.entities.places[me];
            w.position(place) + Vec3::Z * w.entities.bodies[me].height
        };
        let mut last = at(&world);
        for _ in 0..200 {
            run(&mut world, 1, walk(1.0, 0.0));
            let now = at(&world);
            assert!(now.distance(last) < 0.2, "jumped from {last} to {now}");
            assert!(now.z <= last.z + 0.05);
            last = now;
        }
        assert_eq!(world.entities.places[me].on, platform);
        assert!(world.in_control(me) && !world.entities.bodies[me].in_air());
    }
}

#[test]
fn slowly_falling_out_is_not_into_the_hull_below() {
    let mut world = World::demo(7);
    let me = world.add_player(P1);
    let wall = segment_at(&world, 0, vec2(6.0, -4.9));
    set_health(&mut world, wall, 0);
    let y = world.layout().segments().nth(wall).unwrap().1.middle().y;
    world.entities.places[me].pos = vec2(5.8, y);
    run(&mut world, 240, walk(0.25, 0.0));
    let at = world.position(world.entities.places[me]);
    assert!(at.x > 6.5 && world.alive(me) && at.z < -2.0, "{at}");
}

#[test]
fn a_wrench_repairs_walls_and_machines() {
    let (mut world, me) = world();
    world.entities.places[me].pos = vec2(-3.0, 5.7);
    let wall = segment_at(&world, 0, vec2(-3.0, 5.0));
    let ship = world.ship_id();
    let wrench = PlayerInput { fire: true, aim: -FRAC_PI_2, ..pick(Item::Wrench) };
    assert!(run(&mut world, 60, wrench.clone()).is_empty(), "nothing to do");
    set_health(&mut world, wall, 0);
    let events = run(&mut world, 8 * TICK_RATE, wrench.clone());
    let done = |e: &Event| matches!(e, Event::Repair { done: true, .. });
    assert_eq!(events.iter().filter(|e| done(e)).count(), 1);
    assert_eq!(world.state(Target::Segment(ship, wall)), 1.0);

    let is_engine = |(_, machine): &(Entity, &Machine)| machine.kind == MachineKind::Engine;
    let engine = world.entities.machines.iter().find(is_engine).unwrap().0;
    let at = world.entities.places[engine].pos;
    let event = world.damage(Target::Machine(engine), 1000.0, None);
    assert!(matches!(event, Some(Event::Broke { .. })));
    assert_eq!(world.working(ship, MachineKind::Engine), 0.5);
    // Through the hull, so that nobody has to go out.
    world.entities.places[me] = Place { on: ship, deck: 1, pos: vec2(at.x, -9.45) };
    run(&mut world, 12 * TICK_RATE, wrench);
    assert_eq!(world.working(ship, MachineKind::Engine), 1.0);
}

#[test]
fn broken_engines_push_less_but_never_nothing() {
    let speed = |broken: usize| {
        let (mut world, _) = at_station(StationKind::Helm);
        world.entities.columns = Store::default();
        let machines = world.entities.machines.iter();
        let engines = machines.filter(|(_, m)| m.kind == MachineKind::Engine);
        let engines: Vec<Entity> = engines.map(|(e, _)| e).collect();
        for engine in &engines[..broken] {
            world.damage(Target::Machine(*engine), 1000.0, None);
        }
        run(&mut world, 60, walk(0.0, 1.0));
        world.frame().vel.y
    };
    let speeds = [0, 1, 2].map(speed);
    assert!(speeds[0] > speeds[1] * 1.5 && speeds[1] > speeds[2] * 1.5, "{speeds:?}");
    assert!(speeds[2] > 0.3);
}

fn turn(turn: f32) -> PlayerInput {
    PlayerInput { turn, ..Default::default() }
}

/// The demo ship and the freighter, with the player at the helm and nothing in the way.
fn piloted_ships() -> [World; 2] {
    let freighter = sim::Floorplan::demo().build(1).unwrap();
    [World::demo(7), World::with_ship(7, freighter)].map(|mut world| {
        world.join(P1);
        world.entities.columns = Store::default();
        world.entities.debris = Default::default();
        let surfaces: Vec<Entity> = world.surfaces().collect();
        surfaces.into_iter().for_each(|surface| world.remove(surface));
        let mut stations = world.entities.stations.iter();
        let helm = stations.find(|(_, s)| s.kind == StationKind::Helm).unwrap().0;
        let me = world.player(P1).unwrap();
        world.entities.places[me] = world.entities.places[helm];
        run(&mut world, 1, interact());
        assert_eq!(world.user(StationKind::Helm), Some(me));
        world
    })
}

/// Where the thrusters are.
fn thrusters(world: &World) -> Vec<(Entity, Vec2)> {
    let machines = world.entities.machines.iter();
    let thrusters = machines.filter(|(_, machine)| machine.kind == MachineKind::Thruster);
    thrusters.map(|(entity, machine)| (entity, machine.shape.middle)).collect()
}

#[test]
fn ships_strafe_and_turn_independently() {
    for mut world in piloted_ships() {
        for flight_mode in [1, 2] {
            run(&mut world, 1, mode(flight_mode));
            for side in [-1.0, 1.0] {
                *world.frame_mut() = Frame { heading: 0.7, ..Frame::default() };
                run(&mut world, 120, walk(side, 0.0));
                let frame = world.frame();
                let vel = frame.turn_to_local(frame.vel.truncate());
                assert!(vel.x * side > 1.0 && vel.y.abs() < 1e-3, "{vel}");
                assert_eq!((frame.turn_rate, frame.heading), (0.0, 0.7));

                *world.frame_mut() = Frame::default();
                run(&mut world, 120, turn(side));
                let frame = world.frame();
                assert!(frame.turn_rate * side > 0.2 && frame.heading * side > 0.2);
                assert_eq!(frame.vel, glam::Vec3::ZERO);
            }
        }
    }
}

#[test]
fn strafing_is_weaker_than_the_engines() {
    let [mut world, _] = piloted_ships();
    let mut speed = |input: PlayerInput| {
        *world.frame_mut() = Frame::default();
        run(&mut world, 600, input);
        world.frame().vel.length()
    };
    let (ahead, sideways) = (speed(walk(0.0, 1.0)), speed(walk(1.0, 0.0)));
    assert!(sideways > 2.0 && sideways < ahead * 0.5, "{sideways} and {ahead}");
}

#[test]
fn the_thrusters_that_fire_are_on_the_right_sides() {
    for mut world in piloted_ships() {
        assert_eq!(thrusters(&world).len(), 4);
        let mut firing = |input: PlayerInput| {
            run(&mut world, 1, input);
            let machines = &world.entities.machines;
            let steering = world.entities.ships[world.ship_id()].steering;
            let all = thrusters(&world).into_iter();
            let all = all.filter(|(e, _)| steering.fires(&machines[*e].shape) > 0.3);
            all.map(|(_, at)| at).collect::<Vec<Vec2>>()
        };
        for side in [-1.0, 1.0] {
            // Those on the left push to the right.
            let strafing = firing(walk(side, 0.0));
            assert!(strafing.len() == 2 && strafing.iter().all(|at| at.x * side < 0.0));
            // One at the bow and one at the stern, on opposite sides.
            let turning = firing(turn(side));
            let opposite = turning.iter().all(|at| at.x * at.y * side > 0.0);
            assert!(turning.len() == 2 && opposite, "{turning:?}");
        }
        assert_eq!(firing(walk(0.0, 1.0)), []);
        assert_eq!(firing(PlayerInput::default()), []);
    }
}

#[test]
fn broken_thrusters_push_less_but_never_nothing() {
    for whole in piloted_ships() {
        let after = |broken: &dyn Fn(Vec2) -> bool, input: PlayerInput| {
            let mut world = whole.clone();
            for (thruster, _) in thrusters(&whole).into_iter().filter(|(_, at)| broken(*at)) {
                world.damage(Target::Machine(thruster), 1000.0, None);
            }
            run(&mut world, 60, input);
            let frame = world.frame();
            (frame.vel.x, frame.turn_rate)
        };
        let (right, left) = (|| walk(1.0, 0.0), || walk(-1.0, 0.0));
        let best = after(&|_| false, right()).0;
        let port_bow = after(&|at| at.x < 0.0 && at.y > 0.0, right()).0;
        let port = after(&|at| at.x < 0.0, right());
        assert!(best > port_bow * 1.5 && port_bow > port.0 * 1.5, "{best} {port_bow} {port:?}");
        assert!(port.0 > 0.2 && port.1 == 0.0, "weaker, but it still goes where it should");
        assert_eq!(after(&|at| at.x < 0.0, left()).0, after(&|_| false, left()).0);

        let turning = |broken: &dyn Fn(Vec2) -> bool| after(broken, turn(1.0)).1;
        let (all, some, none) =
            (turning(&|_| false), turning(&|at| at.x < 0.0), turning(&|_| true));
        assert!(all > some && some > none && none > 0.02, "{all} {some} {none}");
    }
}

#[test]
fn several_pilots_add_up_and_nobody_can_cheat() {
    let [mut world, _] = piloted_ships();
    let helms = world.entities.stations.iter().filter(|(_, s)| s.kind == StationKind::Helm);
    let second = helms.map(|(helm, _)| helm).nth(1).unwrap();
    let p2 = PlayerId(2);
    let other = world.add_player(p2);
    world.entities.places[other] = world.entities.places[second];
    world.step(&BTreeMap::from([(p2, interact())]));
    let mut steering = |mine: PlayerInput, theirs: PlayerInput| {
        world.step(&BTreeMap::from([(P1, mine), (p2, theirs)]));
        world.entities.ships[world.ship_id()].steering
    };
    let both = steering(walk(1.0, 0.0), turn(-1.0));
    assert_eq!((both.push, both.turn), (Vec2::X, -1.0));
    let against = steering(turn(1.0), turn(-1.0));
    assert_eq!(against.turn, 0.0);
    let cheats = steering(PlayerInput { turn: f32::NAN, ..walk(50.0, 0.0) }, turn(90.0));
    assert_eq!((cheats.push, cheats.turn), (Vec2::X, 1.0));
}

#[test]
fn thrusters_can_be_repaired_from_inside() {
    for mut world in piloted_ships() {
        run(&mut world, 1, interact());
        let (me, ship) = (world.player(P1).unwrap(), world.ship_id());
        for (thruster, _) in thrusters(&world) {
            let Machine { shape, .. } = world.entities.machines[thruster];
            let deck = world.entities.places[thruster].deck;
            world.damage(Target::Machine(thruster), 1000.0, None);
            // As close as people get, with what is in the room.
            let pos = shape.middle - shape.along.perp() * 0.95;
            let nav = &world.entities.structures[ship].nav;
            let NavPoint { deck, pos } = nav.nearest(NavPoint { deck, pos });
            world.entities.places[me] = Place { on: ship, deck, pos };
            let aim = shape.along.perp().to_angle();
            run(&mut world, 1, pick(Item::Wrench));
            let wrench = PlayerInput { fire: true, aim, ..Default::default() };
            run(&mut world, 12 * TICK_RATE, wrench);
            assert_eq!(world.state(Target::Machine(thruster)), 1.0, "{shape:?}");
        }
    }
}

#[test]
fn the_curve_is_closed_and_covered() {
    let layout = Layout::demo();
    // Nobody sees out of the corner of the lower deck between two segments. There is a window there
    // too, so look at everything solid.
    for deck in &layout.decks {
        for i in 0..400 {
            let dir = Vec2::from_angle(i as f32 / 400.0 * FRAC_PI_2);
            let reach =
                deck.raycast(vec2(1.9, 6.05), dir, 20.0, |kind| kind != BlockKind::Furniture);
            assert!(reach < 4.2, "{i}: {reach}");
        }
    }
    assert!(!layout.covers(vec2(5.8, 9.8)) && layout.covers(vec2(4.5, 8.5)));
    let bent = layout.segments().filter(|(_, s)| s.bend != 0.0).count();
    assert!(bent >= 6);
    // Everything stands on the floor.
    for deck in &layout.decks {
        assert!(deck.displays.iter().flat_map(|d| d.rect.corners()).all(|c| layout.covers(c)));
        assert!(deck.props.iter().flat_map(|p| p.shape.corners()).all(|c| layout.covers(c)));
    }
}

#[test]
fn both_helms_steer_the_ship() {
    let (mut world, me) = world();
    let other = world.add_player(PlayerId(2));
    let spots = world.layout().decks[0].stations.iter().filter(|s| s.kind == StationKind::Helm);
    let helms: Vec<Vec2> = spots.map(|s| s.pos).collect();
    assert_eq!(helms.len(), 2);
    for (person, pos) in [(me, helms[0]), (other, helms[1])] {
        world.entities.places[person].pos = pos;
    }
    let step = |world: &mut World, inputs: [PlayerInput; 2]| {
        world.step(&BTreeMap::from([(P1, inputs[0].clone()), (PlayerId(2), inputs[1].clone())]));
    };
    step(&mut world, [interact(), interact()]);
    for person in [me, other] {
        let used = world.station_used_by(person).map(|(_, kind)| kind);
        assert_eq!(used, Some(StationKind::Helm));
    }
    // Whoever does nothing doesn't get in the way of the other.
    let forward = walk(0.0, 1.0);
    let mut speed = 0.0;
    for inputs in [[forward.clone(), walk(0.0, 0.0)], [walk(0.0, 0.0), forward]] {
        for _ in 0..60 {
            step(&mut world, inputs.clone());
        }
        let now = world.frame().vel.length();
        assert!(now > speed + 0.1, "{now} after {speed}");
        speed = now;
    }
}

/// A wall across the bow, turned a bit.
fn with_obstacle() -> (World, Entity, Obstacle) {
    let (mut world, me) = world();
    let shape = Slat::between(vec2(-30.0, 38.0), vec2(30.0, 44.0), 8.0);
    let obstacle = Obstacle { shape, bottom: -50.0, top: 5.0 };
    let entity = world.entities.spawn();
    world.entities.insert(entity, obstacle);
    (world, me, obstacle)
}

#[test]
fn obstacles_stop_ships_and_show_on_the_radar() {
    let (mut world, _, obstacle) = with_obstacle();
    for tick in 0..300 {
        if tick < 150 {
            world.frame_mut().vel.y = 20.0; // not for longer, or it slides past the end
        }
        run(&mut world, 1, PlayerInput::default());
        let bow = world.frame().to_world(vec3(0.0, world.layout().hull.max.y, 0.0));
        assert!(obstacle.shape.grow(-0.5).distance(bow.truncate()) > 0.0, "it went in");
    }
    assert!(!dents(&world).is_empty());
    let near = |pos| obstacle.shape.distance(pos) < 0.8;
    let seen = world.radar().echoes().filter(|echo| near(echo.pos)).count();
    assert!(seen > 30, "{seen}");
}

#[test]
fn debris_bounces_off_obstacles() {
    let (mut world, _, obstacle) = with_obstacle();
    let piece = world.entities.spawn();
    world.entities.insert(piece, rock(vec2(0.0, 60.0), vec2(0.0, -3.0), 2.0));
    for _ in 0..1200 {
        run(&mut world, 1, PlayerInput::default());
        assert!(obstacle.shape.distance(world.entities.debris[piece].pos) > 1.8);
    }
    assert!(world.entities.debris[piece].vel.y > 0.0);
}

#[test]
fn biomes_of_sectors_bring_their_own_obstacles_and_take_them_away_again() {
    let mut world = World::demo(7);
    world.add_player(P1);
    // Someone on the platform, which these biomes don't have. Maintenance Access has streets instead.
    let platform = world.surfaces().next().unwrap();
    let me = world.player(P1).unwrap();
    world.entities.places[me] = Place { on: platform, deck: 0, pos: vec2(0.0, 0.0) };
    let rocks = world.entities.debris.len();
    let mut go = |biome| {
        run(&mut world, 1, PlayerInput { biome: Some(biome), ..Default::default() });
        run(&mut world, 60, PlayerInput::default());
        assert_eq!(world.entities.places[me].on, world.ship_id());
        let entities = &world.entities;
        (entities.obstacles.len(), entities.debris.len(), world.surfaces().count())
    };
    assert_eq!(go(Biome::Debug), (0, 0, 0));
    assert_eq!(go(Biome::Outside), (0, rocks, 0));
    let (obstacles, debris, surfaces) = go(Biome::MaintenanceAccess);
    assert!(obstacles > 10 && debris == 0 && surfaces > 1);
    assert_eq!(go(Biome::Towers), (0, rocks, 1));
}

#[test]
fn ships_enter_sectors_at_the_entrance_wherever_they_were() {
    for biome in [Biome::Debug, Biome::Outside, Biome::MaintenanceAccess] {
        for start in [vec2(0.0, 900.0), vec2(-900.0, 100.0), vec2(500.0, 0.0), vec2(100.0, 100.0)] {
            let mut world = World::demo(7);
            world.add_player(P1);
            let first = world.ship_id();
            let away = Frame { heading: 2.0, ..Frame::at(start.extend(0.0)) };
            let others = [30.0, 60.0].map(|x| Frame { pos: away.pos + Vec3::X * x, ..away });
            let others = others.map(|frame| world.add_ship(Layout::demo(), frame));
            *world.frame_mut() = Frame { vel: vec3(30.0, 5.0, 0.0), turn_rate: 1.0, ..away };
            world.entities.ships[first].mode = FlightMode::Cruise;
            world.entities.ships[first].throttle = 1.0;
            world.change_biome(biome);

            assert_eq!(*world.frame(), Frame::default(), "{biome:?} from {start}");
            // Nothing is in the way, neither obstacles, rocks nor the other ships.
            let ships = [first, others[0], others[1]].map(|ship| world.entities.frames[ship].pos);
            for (i, ship) in ships.iter().enumerate() {
                assert!(ships[..i].iter().all(|other| other.distance(*ship) > 20.0));
                let ship = ship.truncate();
                assert!(world.entities.obstacles.values().all(|o| o.shape.distance(ship) > 12.0));
            }
            assert!(world.entities.debris.values().all(|rock| rock.pos.length() >= 30.0));
            run(&mut world, 60, PlayerInput::default());
            assert!(biome.bounds().contains(world.frame().pos.truncate()));
            assert!(dents(&world).is_empty());
        }
    }
}

#[test]
fn ships_are_pulled_back_into_sectors_without_walls() {
    for biome in [Biome::Debug, Biome::Outside] {
        let (mut world, _) = world();
        run(&mut world, 1, PlayerInput { biome: Some(biome), ..Default::default() });
        world.entities.debris = Store::default();
        let ship = world.ship_id();
        let edge = biome.bounds().max.y;
        world.frame_mut().pos.y = edge - 100.0;
        world.entities.ships[ship].mode = FlightMode::Cruise;
        for _ in 0..1800 {
            world.entities.ships[ship].throttle = 1.0;
            run(&mut world, 1, PlayerInput::default());
            let y = world.frame().pos.y;
            assert!(y < edge + 90.0, "{biome:?}: {}", y - edge);
        }
        assert!(world.frame().pos.y > edge, "full thrust gets a bit further than the edge");
        world.entities.ships[ship].throttle = 0.0;
        run(&mut world, 1800, PlayerInput::default());
        assert!(world.frame().pos.y < edge + 1.0);
        assert!(dents(&world).is_empty(), "it does no damage");
    }
}

#[test]
fn every_station_can_be_reached_and_only_from_its_own_room() {
    let (mut world, me) = world();
    let ship = world.ship_id();
    let stations: Vec<Entity> = world.entities.stations.entities().collect();
    for station in stations {
        let place = world.entities.places[station];
        let nearest = world.structure().nav.nearest(place.point());
        assert!(nearest.pos.distance(place.pos) < 1e-3, "{place:?} is inside something");
        world.entities.places[me] = place;
        assert_eq!(world.in_reach(me).map(|(entity, _)| entity), Some(station));
        let spawn = world.spawn.point();
        assert!(world.structure().nav.path(spawn, place.point(), &world.gates(ship)).is_some());
        // Not through walls, for those that move people or their things.
        let kind = world.entities.stations[station].kind;
        if matches!(kind, StationKind::Healer | StationKind::Printer | StationKind::Locker) {
            for i in 0..64 {
                let dir = Vec2::from_angle(i as f32 / 64.0 * TAU);
                let wall = world.layout().decks[place.deck]
                    .raycast(place.pos, dir, 9.0, |kind| kind == BlockKind::Wall);
                assert!(wall + 0.3 + 0.4 > 1.6, "{kind:?} reaches through a wall");
            }
        }
    }
}

/// On the seat of a turret, and which ways its shells can go.
fn at_turret(number: u8, outwards: Vec2) -> (World, Entity, Vec<Vec3>) {
    let (mut world, me) = at_station(StationKind::Turret(number));
    let mut shots = Vec::new();
    for turn in [-3.0, -1.0, 0.0, 1.0, 3.0] {
        let aim = outwards.to_angle() + turn;
        for event in run(&mut world, 240, PlayerInput { aim, fire: true, ..Default::default() }) {
            match event {
                Event::Shot { shooter, dir, .. } if shooter == me => shots.push(dir),
                Event::Shot { .. } => panic!("someone else shot"),
                _ => {}
            }
        }
    }
    (world, me, shots)
}

#[test]
fn turrets_never_hit_their_own_ship() {
    for (number, outwards) in [(0, Vec2::NEG_X), (1, Vec2::X)] {
        let (world, me, shots) = at_turret(number, outwards);
        assert!(shots.len() > 15, "{}", shots.len());
        assert!(shots.iter().all(|dir| dir.truncate().dot(outwards) > 0.2), "{shots:?}");
        assert!(dents(&world).is_empty());
        assert!(world.entities.machines.values().all(|machine| machine.state() == 1.0));
        // The gunner doesn't use what they hold.
        assert_eq!(world.entities.crews[me].shooting.unsteady, 0.0);
    }
}

#[test]
fn turrets_shoot_other_ships_and_need_repairs() {
    let (mut world, _) = at_station(StationKind::Turret(1));
    let other = world.add_ship(Layout::demo(), Frame::at(vec3(40.0, -9.0, 0.0)));
    let before = world.entities.walls[other].clone();
    let input = PlayerInput { aim: 0.0, fire: true, ..Default::default() };
    let shot = shots(&run(&mut world, 300, input.clone()));
    assert_ne!(world.entities.walls[other], before);
    let turret = world.turret(world.ship_id(), 1).unwrap();
    world.entities.machines[turret].health *= 0.3;
    assert!((1..shot).contains(&shots(&run(&mut world, 300, input.clone()))));
    world.entities.machines[turret].health = 0.0;
    assert_eq!(shots(&run(&mut world, 300, input)), 0);
}

#[test]
fn gunners_shoot_at_what_the_cursor_covers() {
    let (mut world, _) = at_station(StationKind::Turret(1));
    let turret = world.turret(world.ship_id(), 1).unwrap();
    let goal = vec3(20.0, 0.0, TURRET_HEIGHT);
    let from = vec3(5.0, -30.0, 25.0);
    let sight = Some(Sight { from, dir: goal - from });
    run(&mut world, 120, PlayerInput { sight, ..Default::default() });
    let to_goal = goal.truncate() - world.entities.places[turret].pos;
    assert!((world.turret_aim(turret) - to_goal.to_angle()).abs() < 1e-3);
}

#[test]
fn the_tube_heals_what_is_still_attached() {
    let (mut world, me) = at_station(StationKind::Healer);
    let start = world.entities.places[me].pos + vec2(0.9, 0.0);
    world.entities.places[me].pos = start;
    let arm = part(&world, me, "left arm");
    world.sever(me, arm, Vec2::ZERO);
    let torso = world.entities.anatomies[me].parts[0].health;
    world.entities.parts[me].0[0] = Some(torso * 0.5);
    // Walking doesn't do anything.
    run(&mut world, 300, walk(1.0, 0.0));
    let after = world.entities.parts[me].0[0].unwrap();
    assert!(after > torso * 0.55 && after < torso, "{after}");
    assert!(world.entities.places[me].pos.distance(start) > 0.7);
    run(&mut world, 600, PlayerInput::default());
    assert_eq!(world.entities.parts[me].0[0], Some(torso));
    assert!(!world.entities.parts[me].has(arm));
    run(&mut world, 1, interact());
    assert_eq!(world.user(StationKind::Healer), None);
}

#[test]
fn the_dead_are_printed_one_by_one_and_leave_a_corpse() {
    let (mut world, me) = at_station(StationKind::Printer);
    run(&mut world, 1, mode(4));
    let suit = world.entities.crews[me].suit;
    assert_eq!(suit, 3);
    let other = world.add_player(PlayerId(9));
    for person in [me, other] {
        world.entities.parts[person].0[0] = Some(0.0);
    }
    assert!(!world.alive(me) && !world.alive(other));
    let alive = |world: &World| {
        let players = world.players.values();
        players.filter(|person| world.alive(**person)).count()
    };
    run(&mut world, 300, PlayerInput::default());
    assert_eq!(alive(&world), 0);
    assert!(world.printed(P1).is_some_and(|progress| (0.4..0.6).contains(&progress)));
    run(&mut world, 330, PlayerInput::default());
    assert_eq!(alive(&world), 1);
    run(&mut world, 600, PlayerInput::default());
    assert_eq!(alive(&world), 2);
    let new = world.player(P1).unwrap();
    assert!(new != me && world.entities.bodies.has(me) && !world.alive(me));
    assert_eq!(world.entities.crews[new].suit, suit);
    let saved = serde_json::to_string(&world).unwrap();
    assert_eq!(serde_json::from_str::<World>(&saved).unwrap(), world);
}

#[test]
fn nothing_is_left_of_those_in_the_abyss_when_they_are_printed() {
    let (mut world, me, _) = outside();
    world.entities.places[me].pos = vec2(9.0, 0.0);
    run(&mut world, 30, walk(1.0, 0.0));
    run(&mut world, 16 * TICK_RATE, PlayerInput::default());
    let new = world.player(P1).unwrap();
    assert!(new != me && world.in_control(new) && !world.entities.bodies.has(me));
    assert_eq!(world.entities.places[new].on, world.ship_id());
}

#[test]
fn corpses_do_not_pile_up_forever() {
    let (mut world, _) = world();
    for _ in 0..12 {
        let me = world.player(P1).unwrap();
        world.entities.parts[me].0[0] = Some(0.0);
        run(&mut world, 610, PlayerInput::default());
        assert!(world.alive(world.player(P1).unwrap()));
    }
    let players = world.entities.crews.values().filter(|crew| crew.player.is_some()).count();
    assert!(players < 11, "{players}");
}

#[test]
fn lockers_keep_items_and_their_shots() {
    let (mut world, me) = at_station(StationKind::Locker);
    let slot = pick(Item::Rifle).slot.unwrap();
    world.entities.crews[me].shooting.loaded[slot] = 7;
    run(&mut world, 1, mode(slot + 1));
    let locker = world.station_used_by(me).unwrap().0;
    assert_eq!(world.entities.crews[me].inventory[slot], None);
    assert_eq!(world.entities.lockers[locker].items[slot], Some((Item::Rifle, 7)));
    // Empty hands are not an item.
    run(&mut world, 1, mode(HANDS + 1));
    run(&mut world, 1, mode(slot + 1));
    assert_eq!(world.entities.crews[me].inventory[slot], Some(Item::Rifle));
    assert_eq!(world.entities.crews[me].shooting.loaded[slot], 7);
    assert_eq!(world.entities.lockers[locker], Locker::default());
}

#[test]
fn air_gets_out_through_holes_in_space_and_people_get_slower() {
    let (mut world, me) = world();
    let ship = world.ship_id();
    let air = |world: &World| world.entities.ships[ship].air;
    let hull = world.layout().segments().position(|(_, segment)| segment.hull).unwrap();
    let machines = world.entities.machines.iter();
    let support = machines.filter(|(_, m)| m.kind == MachineKind::LifeSupport).map(|(e, _)| e);
    let support = support.last().unwrap();
    set_health(&mut world, hull, 0);
    world.entities.machines[support].health = 0.0;
    run(&mut world, 600, PlayerInput::default());
    assert_eq!(air(&world), 1.0, "there is air outside");

    let speed = world.speed(me);
    for biome in [Biome::Debug, Biome::Outside, Biome::Space] {
        world.entities.ships[ship].air = 1.0;
        world.biome = biome;
        run(&mut world, 5000, PlayerInput::default());
        assert_eq!(air(&world), 0.0, "{biome:?} has no air");
    }
    assert!(world.alive(me) && world.speed(me) < speed && world.speed(me) > speed * 0.4);
    set_health(&mut world, hull, 150);
    world.entities.machines[support].health = MachineKind::LifeSupport.toughness().health;
    run(&mut world, 5000, PlayerInput::default());
    assert_eq!((air(&world), world.speed(me)), (1.0, speed));
}

#[test]
fn panels_hang_on_walls_and_face_a_room() {
    let layout = Layout::demo();
    let panels = layout.decks.iter().flat_map(|deck| deck.panels.iter().map(move |p| (deck, p)));
    let mut count = 0;
    for (deck, panel) in panels {
        count += 1;
        let (middle, facing) = panel.spot(deck);
        assert_eq!(deck.segments[panel.segment].kind, BlockKind::Wall);
        let surface = middle + facing * (WALL_THICKNESS * 0.5 + 0.01);
        assert!(layout.covers(surface));
        assert!(deck.raycast(surface, facing, 9.0, |_| true) > 1.0, "nobody could look at it");
    }
    assert!(count > 0);
}

#[test]
fn the_radar_of_a_turret_only_sees_where_it_points() {
    let (mut world, me) = at_station(StationKind::Turret(1));
    let turret = world.turret(world.ship_id(), 1).unwrap();
    let from = world.entities.places[turret].pos;
    let column = from + vec2(60.0, 0.0);
    *world.column() = Column { pos: column, radius: 3.0 };
    let look = |world: &mut World, aim: f32| {
        // Not what it sees while turning.
        run(world, 100, PlayerInput { aim, ..Default::default() });
        world.entities.radars[turret] = Radar::default();
        run(world, 100, PlayerInput { aim, ..Default::default() });
        let radar = &world.entities.radars[turret];
        assert_eq!(radar.mode, RadarMode::Directed);
        assert!((radar.aim - world.turret_aim(turret)).abs() < 1e-6);
        radar.echoes().count()
    };
    assert_eq!(look(&mut world, 0.9), 0);
    assert!(look(&mut world, 0.0) > 0);
    let radar = &world.entities.radars[turret];
    assert!(radar.echoes().all(|echo| (echo.pos.distance(column) - 3.0).abs() < Radar::CELL));

    // It stays where it was left.
    run(&mut world, 1, interact());
    run(&mut world, 60, PlayerInput { aim: 2.0, ..Default::default() });
    assert_eq!(world.station_used_by(me), None);
    assert!(world.entities.radars[turret].aim.abs() < 1e-3);
    world.entities.machines[turret].health = 0.0;
    run(&mut world, 1, PlayerInput::default());
    assert_eq!(world.entities.radars[turret].mode, RadarMode::Off);
}

#[test]
fn printing_players_does_not_remove_guards() {
    let (mut world, me) = at_station(StationKind::Locker);
    let at = world.entities.places[me];
    let ship = world.ship_id();
    let patrol = [NavPoint { deck: at.deck, pos: at.pos }; 2];
    // Far more than the corpses that are kept.
    let guards: Vec<Entity> =
        (0..12).map(|_| world.add_guard(creatures::human(), ship, patrol, Item::Pistol)).collect();
    // They would only shoot.
    guards.iter().for_each(|guard| drop(world.entities.minds.remove(*guard)));
    world.entities.parts[me].0[0] = Some(0.0);
    run(&mut world, 700, PlayerInput::default());
    assert_ne!(world.player(P1), Some(me), "they were printed");
    assert!(guards.iter().all(|guard| world.entities.crews.has(*guard)));
}
