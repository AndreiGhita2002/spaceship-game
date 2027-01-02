//! Ships with a crew of NPCs: what they want, who does it, and how.

use std::collections::BTreeMap;

use glam::{Vec2, Vec3, vec2};
use sim::*;

const P1: PlayerId = PlayerId(1);

/// The ship of the player, and far away from it another one with a crew, with nothing else around.
fn world(at: Vec2, crew: usize, orders: Vec<Goal>) -> (World, Entity) {
    let mut world = World::demo(5);
    world.entities.debris = Store::default();
    world.entities.columns = Store::default();
    for surface in world.surfaces().collect::<Vec<_>>() {
        world.remove(surface);
    }
    world.join(P1);
    let layout = Floorplan::demo().build(1).unwrap();
    let frame = Frame::at(at.extend(0.0));
    let ship = world.add_crewed_ship(layout, frame, Faction::Pirates, crew, orders);
    (world, ship)
}

fn run(world: &mut World, seconds: f32) {
    let inputs = BTreeMap::from([(P1, PlayerInput::default())]);
    (0..(seconds / DT) as u32).for_each(|_| drop(world.step(&inputs)));
}

/// How many seconds it takes until something is true.
fn until(world: &mut World, most: f32, what: impl Fn(&World) -> bool) -> f32 {
    let mut time = 0.0;
    while !what(world) {
        assert!(time < most, "it never happened");
        run(world, 0.1);
        time += 0.1;
    }
    time
}

fn go_to(to: Vec2) -> Vec<Goal> {
    vec![Goal::GoTo { to, within: 10.0 }]
}

fn pos(world: &World, ship: Entity) -> Vec2 {
    world.entities.frames[ship].pos.truncate()
}

fn pilot(world: &World, ship: Entity) -> Option<Entity> {
    let mut stations = (&world.entities.stations, &world.entities.places).join();
    let helm = |(station, place): (&Station, &Place)| {
        place.on == ship && station.kind == StationKind::Helm
    };
    stations.find(|(_, it)| helm(*it)).and_then(|(_, (station, _))| station.user)
}

fn kill(world: &mut World, person: Entity) {
    world.entities.parts[person].0[0] = Some(0.0);
}

fn living(world: &World, ship: Entity) -> usize {
    world.crew_of(ship).filter(|who| world.alive(*who)).count()
}

fn without_printers(world: &mut World) {
    let printers: Vec<Entity> = world.entities.printers.entities().collect();
    printers.into_iter().for_each(|printer| {
        world.entities.printers.remove(printer);
    });
}

/// A player aboard another ship, who is seen by nobody at first.
fn board(world: &mut World, ship: Entity, at: NavPoint) -> Entity {
    let me = world.player(P1).unwrap();
    world.entities.places[me] = Place { on: ship, deck: at.deck, pos: at.pos };
    me
}

#[test]
fn crews_fly_their_ship_somewhere_and_stop_there() {
    for (at, to) in [
        (vec2(-60.0, 0.0), vec2(-60.0, 70.0)),
        (vec2(-60.0, 0.0), vec2(-90.0, -40.0)),
        (vec2(-400.0, 0.0), vec2(-800.0, 300.0)),
    ] {
        let (mut world, ship) = world(at, 4, go_to(to));
        let time =
            until(&mut world, 120.0, |world| world.entities.captains[ship].orders.is_empty());
        println!("{at} to {to}: {time:.0} s");
        run(&mut world, 10.0);
        assert!(pos(&world, ship).distance(to) < 11.0, "{}", pos(&world, ship));
        assert!(world.entities.frames[ship].vel.length() < 0.5);
        assert_eq!(pilot(&world, ship), None, "there is nothing to steer any more");
    }
}

#[test]
fn ships_without_a_crew_go_nowhere() {
    let (mut world, ship) = world(vec2(-60.0, 0.0), 0, go_to(vec2(-60.0, 90.0)));
    run(&mut world, 20.0);
    assert_eq!(pos(&world, ship), vec2(-60.0, 0.0));
}

#[test]
fn they_fly_around_obstacles() {
    let to = vec2(-60.0, 200.0);
    let (mut world, ship) = world(vec2(-60.0, 0.0), 4, go_to(to));
    let column = world.entities.spawn();
    world.entities.insert(column, Column { pos: vec2(-58.0, 90.0), radius: 12.0 });
    let whole = world.entities.walls[ship].clone();
    until(&mut world, 120.0, |world| world.entities.captains[ship].orders.is_empty());
    assert_eq!(world.entities.walls[ship], whole, "it hit something");
}

#[test]
fn patrols_go_on_forever() {
    let places = vec![vec2(-60.0, 60.0), vec2(-60.0, 0.0)];
    let (mut world, ship) = world(vec2(-60.0, 0.0), 3, vec![Goal::Patrol { places, next: 0 }]);
    let next = |world: &World| match &world.entities.captains[ship].orders[0] {
        Goal::Patrol { next, .. } => *next,
        other => panic!("{other:?}"),
    };
    for goal in [1, 0, 1] {
        until(&mut world, 90.0, |world| next(world) == goal);
    }
}

#[test]
fn someone_else_takes_over_when_the_pilot_dies() {
    let (mut world, ship) = world(vec2(-60.0, 0.0), 3, go_to(vec2(-60.0, 900.0)));
    without_printers(&mut world);
    for left in [2, 1] {
        until(&mut world, 40.0, |world| pilot(world, ship).is_some());
        let old = pilot(&world, ship).unwrap();
        kill(&mut world, old);
        run(&mut world, 0.1);
        assert_eq!((pilot(&world, ship), living(&world, ship)), (None, left));
    }
    until(&mut world, 40.0, |world| pilot(world, ship).is_some());
}

#[test]
fn printers_bring_back_the_crew_of_their_own_ship() {
    let (mut world, ship) = world(vec2(-60.0, 0.0), 3, Vec::new());
    let old: Vec<Entity> = world.crew_of(ship).collect();
    old.iter().for_each(|who| kill(&mut world, *who));
    run(&mut world, 10.5);
    assert_eq!(living(&world, ship), 1);
    run(&mut world, 21.0);
    assert_eq!((living(&world, ship), world.crew_of(ship).count()), (3, 3));
    assert!(old.iter().all(|who| world.entities.bodies.has(*who)), "corpses stay");
    // A dead player isn't printed by pirates.
    let me = world.player(P1).unwrap();
    let home = world.spawn.on;
    let printers = world
        .entities
        .places
        .iter()
        .filter(|(id, place)| place.on == home && world.entities.printers.has(*id));
    let printers: Vec<Entity> = printers.map(|(id, _)| id).collect();
    printers.into_iter().for_each(|printer| {
        world.entities.printers.remove(printer);
    });
    kill(&mut world, me);
    run(&mut world, 12.0);
    assert_eq!(world.player(P1), Some(me));

    // Without a printer they stay dead, and corpses never pile up.
    for _ in 0..12 {
        let who = world.crew_of(ship).find(|who| world.alive(*who)).unwrap();
        kill(&mut world, who);
        run(&mut world, 10.5);
    }
    let corpses = world.entities.crews.entities().filter(|who| !world.alive(*who)).count();
    assert!(corpses < 11, "{corpses}");
    without_printers(&mut world);
    let who = world.crew_of(ship).next().unwrap();
    kill(&mut world, who);
    run(&mut world, 20.0);
    assert_eq!(living(&world, ship), 2);
}

#[test]
fn crews_repair_their_ship_while_it_flies() {
    let (mut world, ship) = world(vec2(-60.0, 0.0), 4, go_to(vec2(-60.0, 20_000.0)));
    let machines = (&world.entities.machines, &world.entities.places).join();
    let own = machines.filter(|(_, (_, place))| place.on == ship);
    let own: Vec<Entity> = own.map(|(id, _)| id).collect();
    for machine in &own {
        world.entities.machines[*machine].health *= 0.5;
    }
    world.entities.walls[ship].0[3] = 0;
    assert!(world.goals(ship).contains(&Goal::Repair));
    let broken = |world: &World| -> Vec<(MachineKind, f32)> {
        let all = own.iter().map(|id| &world.entities.machines[*id]);
        all.filter(|machine| machine.state() < 1.0).map(|m| (m.kind, m.state())).collect()
    };
    for _ in 0..180 {
        run(&mut world, 1.0);
    }
    assert_eq!(broken(&world), []);
    assert!(world.entities.walls[ship].0[3] > 0);
    assert!(pilot(&world, ship).is_some());
    assert!(!world.goals(ship).contains(&Goal::Repair));
}

#[test]
fn those_who_are_hurt_go_to_the_healing_tube() {
    let (mut world, ship) = world(vec2(-60.0, 0.0), 3, Vec::new());
    let who = world.crew_of(ship).next().unwrap();
    let health = world.entities.parts[who].0[0].unwrap();
    world.entities.parts[who].0[0] = Some(health * 0.3);
    until(&mut world, 90.0, |world| world.entities.parts[who].0[0] == Some(health));
    run(&mut world, 1.0);
    assert!(world.station_used_by(who).is_none(), "they leave when they are healthy");
}

#[test]
fn everyone_learns_about_intruders_and_some_stay_at_their_stations() {
    let (mut world, ship) = world(vec2(-60.0, 0.0), 5, go_to(vec2(-60.0, 3000.0)));
    until(&mut world, 40.0, |world| pilot(world, ship).is_some());
    let at = world.entities.stations.iter().find_map(|(id, station)| {
        let place = world.entities.places[id];
        (place.on == ship && station.kind == StationKind::Healer).then_some(place.point())
    });
    let me = board(&mut world, ship, at.unwrap());
    let whole = world.entities.parts[me].clone();
    let steerer = pilot(&world, ship);
    // One of them hears something.
    let who = world.crew_of(ship).find(|who| Some(*who) != steerer).unwrap();
    let suspect = Some(world.entities.places[me]);
    let news = world.tick;
    world.entities.minds[who] =
        Mind { mood: Mood::Searching, suspect, news, since: news, ..Mind::default() };
    let (mut most, mut steered) = (0, 0);
    for _ in 0..100 {
        run(&mut world, 0.1);
        world.entities.parts.insert(me, whole.clone());
        let minds = world.crew_of(ship).filter(|who| world.entities.minds[*who].mood != Mood::Calm);
        most = most.max(minds.count());
        steered += usize::from(pilot(&world, ship).is_some());
    }
    assert!(world.entities.captains[ship].alarm.is_some());
    assert!(world.goals(ship).contains(&Goal::Repel));
    assert!(most >= 3, "{most}");
    assert!(steered > 30, "{steered}");
    // They calm down once the intruder is gone.
    let home = world.spawn;
    world.entities.places[me] = home;
    until(&mut world, 120.0, |world| {
        world.entities.captains[ship].alarm.is_none()
            && world.crew_of(ship).all(|who| world.entities.minds[who].mood == Mood::Calm)
    });
    until(&mut world, 30.0, |world| pilot(world, ship).is_some());
}

#[test]
fn stations_only_work_for_their_own_faction() {
    let (mut world, ship) = world(vec2(-60.0, 0.0), 0, Vec::new());
    let helm = world.entities.stations.iter().find_map(|(id, station)| {
        let on = world.entities.places[id].on;
        (on == ship && station.kind == StationKind::Helm).then_some(id)
    });
    let helm = helm.unwrap();
    let at = world.entities.places[helm].point();
    let me = board(&mut world, ship, at);
    let interact = PlayerInput { interact: true, ..Default::default() };
    let inputs = BTreeMap::from([(P1, interact)]);
    world.step(&inputs);
    assert!(!world.may_use(me, helm));
    assert_eq!(world.station_used_by(me), None);
    // Ships of nobody are for everyone.
    world.entities.factions.remove(ship);
    world.step(&inputs);
    assert!(world.station_used_by(me).is_some());
}

#[test]
fn factions_fight_each_other_without_any_players() {
    let (mut world, ship) = world(vec2(-60.0, 0.0), 1, Vec::new());
    let first = world.crew_of(ship).next().unwrap();
    let fight = |world: &mut World, faction: Faction| {
        let place = world.entities.places[first];
        let other = world.add_crewman(ship, place, faction);
        for who in [first, other] {
            let whole = Parts::whole(&world.entities.anatomies[who]);
            world.entities.parts.insert(who, whole);
        }
        let mut fought = false;
        for _ in 0..600 {
            run(world, 0.1);
            fought |= matches!(world.entities.minds.get(first), Some(m) if matches!(m.mood, Mood::Fighting(_)));
        }
        let hurt = [first, other].iter().any(|who| !world.alive(*who));
        world.entities.despawn(other);
        (fought, hurt)
    };
    without_printers(&mut world);
    assert_eq!(fight(&mut world, Faction::Traders), (false, false));
    assert_eq!(fight(&mut world, Faction::Pirates), (false, false));
    assert_eq!(fight(&mut world, Faction::Guards), (true, true));
}

#[test]
fn ships_defend_themselves_while_they_travel() {
    let (mut world, ship) = world(vec2(-200.0, 0.0), 4, Vec::new());
    let home = world.spawn.on;
    let to = vec2(-200.0, 2000.0);
    world.entities.captains[ship].orders = vec![Goal::GoTo { to, within: 10.0 }, Goal::Fight(home)];
    run(&mut world, 40.0);
    let gunners = |world: &World| {
        let all = (&world.entities.stations, &world.entities.places).join();
        let own = all.filter(|(_, (station, place))| {
            place.on == ship && matches!(station.kind, StationKind::Turret(_))
        });
        own.filter(|(_, (station, _))| station.user.is_some()).count()
    };
    assert_eq!(gunners(&world), 2);
    assert!(pos(&world, ship).y > 50.0, "{}", pos(&world, ship));
    // The other way round it stays close to the enemy.
    world.entities.captains[ship].orders.reverse();
    until(&mut world, 200.0, |world| pos(world, ship).distance(pos(world, home)) < 61.0);
}

/// Nobody can tell from what a crew does whether someone watched.
#[test]
fn crews_that_nobody_sees_are_as_fast_as_others() {
    let mut times = Vec::new();
    for at in [vec2(-60.0, 0.0), vec2(-600.0, 0.0)] {
        let (mut world, ship) = world(at, 1, Vec::new());
        run(&mut world, 1.0);
        let who = world.crew_of(ship).next().unwrap();
        assert_eq!(world.is_coarse(who), at.x < -500.0);
        // From the same place, as far away as possible.
        let helm = world.entities.stations.iter().find_map(|(id, station)| {
            let place = world.entities.places[id];
            (place.on == ship && station.kind == StationKind::Helm).then_some(place)
        });
        let helm = helm.unwrap();
        let structure = &world.entities.structures[ship];
        let gates = world.gates(ship);
        let far = structure.nav.polygons.iter().filter(|polygon| {
            let middle = polygon.corners.iter().sum::<Vec3>() / polygon.corners.len() as f32;
            polygon.deck == 1
                && polygon.gates.is_empty()
                && structure.layout.covers(middle.truncate())
        });
        let far = far.map(|polygon| {
            let middle = polygon.corners.iter().sum::<Vec3>() / polygon.corners.len() as f32;
            NavPoint { deck: 1, pos: middle.truncate() }
        });
        let far = far.filter(|at| structure.nav.path(*at, helm.point(), &gates).is_some());
        let far = far.max_by(|a, b| a.pos.distance(helm.pos).total_cmp(&b.pos.distance(helm.pos)));
        let far = far.unwrap();
        world.entities.places[who] = Place { on: ship, deck: far.deck, pos: far.pos };
        world.entities.captains[ship].orders = go_to(at + vec2(0.0, 5000.0));
        times.push(until(&mut world, 90.0, |world| pilot(world, ship).is_some()));
    }
    println!("{times:?}");
    assert!((times[0] - times[1]).abs() < times[0] * 0.15 + 1.0, "{times:?}");
}

#[test]
fn crews_survive_saving_and_sending() {
    let (mut world, ship) = world(vec2(-60.0, 0.0), 4, go_to(vec2(-60.0, 90.0)));
    world.entities.walls[ship].0[3] = 0;
    run(&mut world, 5.0);
    let saved = serde_json::to_string(&world).unwrap();
    assert_eq!(serde_json::from_str::<World>(&saved).unwrap(), world);
    let old = world.clone();
    run(&mut world, 5.0);
    let mut patched = old.clone();
    patched.apply(world.diff(&old));
    assert_eq!(patched, world);
}

/// What ships with crews cost. `cargo test --release -p sim --test crews -- --ignored --nocapture`
#[test]
#[ignore = "only prints"]
fn how_long_crews_take() {
    for (name, x) in [("close", -60.0), ("far away", -600.0)] {
        let (mut world, _) = world(vec2(x, 0.0), 6, Vec::new());
        let layout = Floorplan::demo().build(1).unwrap();
        for i in 1..3 {
            let frame = Frame::at(vec2(x, 40.0 * i as f32).extend(0.0));
            world.add_crewed_ship(layout.clone(), frame, Faction::Pirates, 6, Vec::new());
        }
        run(&mut world, 2.0);
        let start = std::time::Instant::now();
        run(&mut world, 30.0);
        let mean = start.elapsed().as_secs_f32() / (30.0 * TICK_RATE as f32) * 1e6;
        println!("3 ships with 6 people each, {name}: {mean:.0} us for each tick");
    }
}
