use glam::{Vec2, vec2};
use sim::{
    BlockKind, Floorplan, MachineKind, NavPoint, OpeningKind, RoofEdge, RoomKind, Simulation,
    StationKind, World,
};

/// In several threads, as building takes a while.
fn for_seeds<T: Send>(count: u64, check: impl Fn(u64) -> T + Sync) -> Vec<T> {
    const THREADS: u64 = 4;
    let check = &check;
    std::thread::scope(|scope| {
        let run = move |first: u64| {
            (first..count).step_by(THREADS as usize).map(check).collect::<Vec<T>>()
        };
        let threads = Vec::from_iter((0..THREADS).map(|first| scope.spawn(move || run(first))));
        threads.into_iter().flat_map(|thread| thread.join().expect("it works")).collect()
    })
}

#[test]
fn every_seed_makes_a_ship_with_everything_it_needs() {
    let plan = Floorplan::demo();
    assert_eq!(plan.problem(), None);
    let ships = for_seeds(60, |seed| {
        // This also checks that everything can be reached.
        let ship = plan.build(seed).unwrap_or_else(|error| panic!("{seed}: {error}"));
        assert_eq!(ship, plan.build(seed).unwrap());
        let mut kinds: Vec<RoomKind> =
            ship.decks.iter().flat_map(|deck| &deck.rooms).map(|room| room.kind).collect();
        let all = kinds.clone();
        for need in &plan.needs {
            let found = kinds.iter().position(|kind| kind == need);
            kinds.remove(found.unwrap_or_else(|| panic!("{seed}: no {need:?}")));
        }
        let stations: Vec<StationKind> =
            ship.decks.iter().flat_map(|deck| &deck.stations).map(|s| s.kind).collect();
        for kind in [StationKind::Helm, StationKind::Turret(0), StationKind::Turret(1)] {
            assert_eq!(stations.iter().filter(|k| **k == kind).count(), 1, "{seed}: {kind:?}");
        }
        let machines = ship.decks.iter().flat_map(|deck| &deck.machines);
        assert_eq!(machines.filter(|m| m.kind == MachineKind::Engine).count(), 2);
        for deck in &ship.decks {
            assert!(deck.props.iter().flat_map(|p| p.shape.corners()).all(|c| ship.covers(c)));
        }
        all
    });
    let different = std::collections::BTreeSet::from_iter(ships);
    assert!(different.len() > 20, "only {} different ships", different.len());
}

#[test]
fn ships_get_thrusters_where_nothing_is_in_the_way_or_where_they_were_placed() {
    let mut plan = Floorplan::demo();
    let thrusters = |plan: &Floorplan| {
        let ship = plan.build(1).unwrap();
        let machines = ship.decks.into_iter().map(|deck| deck.machines.into_iter());
        let thrusters = machines.map(|all| all.filter(|m| m.kind == MachineKind::Thruster));
        thrusters.map(|all| all.map(|m| m.shape).collect::<Vec<_>>()).collect::<Vec<_>>()
    };
    let found = thrusters(&plan);
    assert_eq!(found.iter().map(Vec::len).collect::<Vec<_>>(), [0, 4]);
    for shape in &found[1] {
        // Out of the hull, which is slanted there.
        let out = shape.along.perp();
        assert!(out.x * shape.middle.x > 0.0 && out.x.abs() > 0.8 && out.y.abs() > 0.1, "{out}");
        assert!(shape.middle.y.abs() > 5.0);
        for opening in &plan.decks[1].openings {
            assert!(shape.distance(opening.at) > opening.width * 0.5, "{opening:?}");
        }
    }
    let kind = MachineKind::Thruster;
    plan.decks[0].mounts.push(sim::Mount { kind, at: vec2(-7.0, 1.0) });
    assert_eq!(plan.problem(), None);
    #[cfg(feature = "files")]
    assert_eq!(Floorplan::from_file(&plan.to_file()).as_ref(), Ok(&plan));
    let placed = thrusters(&plan);
    assert_eq!(placed.iter().map(Vec::len).collect::<Vec<_>>(), [1, 0], "only that one");
    assert!((placed[0][0].along.perp() - Vec2::NEG_X).length() < 1e-5);
}

#[test]
fn the_hull_is_closed_except_for_the_hatch() {
    let ship = Floorplan::demo().build(1).unwrap();
    for (number, deck) in ship.decks.iter().enumerate() {
        for i in 0..720 {
            let dir = Vec2::from_angle(i as f32 / 720.0 * std::f32::consts::TAU);
            // From far outside, towards the middle.
            let from = vec2(0.0, 0.0) - dir * 40.0;
            let hull = |kind| matches!(kind, BlockKind::Wall | BlockKind::Window);
            let hit = from + dir * deck.raycast(from, dir, 100.0, hull);
            let hatch = deck.hatches.iter().any(|h| h.rect.grow(0.2).raycast(from, dir).is_some());
            // Walls are 0.3 m thick, and curves bulge a little.
            assert!(
                hatch || !ship.covers(hit + dir * -0.05) || !ship.covers(hit),
                "{number}: {hit}"
            );
        }
    }
}

#[test]
fn walls_between_rooms_exist_only_once() {
    let ship = Floorplan::demo().build(1).unwrap();
    for deck in &ship.decks {
        for (i, a) in deck.segments.iter().enumerate() {
            let same = |b: &&sim::Segment| a.middle().distance(b.middle()) < 0.1;
            assert_eq!(deck.segments[i + 1..].iter().filter(same).count(), 0, "{}", a.middle());
        }
    }
}

#[test]
fn mistakes_in_floorplans_are_found() {
    let broken = |change: fn(&mut Floorplan)| {
        let mut plan = Floorplan::demo();
        change(&mut plan);
        plan.build(1).expect_err("it is broken")
    };
    assert!(broken(|p| p.outline.reverse()).contains("counter-clockwise"));
    assert!(broken(|p| p.decks[0].rooms[1].outline[1].at.x = 9.0).contains("sticks out"));
    assert!(broken(|p| p.decks[0].rooms[0].outline[0].bend = 0.0).contains("follow the hull"));
    assert!(broken(|p| p.needs.extend([RoomKind::Bridge; 2])).contains("enough rooms"));
    assert!(broken(|p| p.decks[0].openings[0].at = vec2(0.0, 7.0)).contains("isn't at a wall"));
    assert!(broken(|p| p.roof.edge = RoofEdge::Slope { height: 9.0, width: 1.0 }).contains("roof"));
    let no_doors = broken(|p| p.decks[0].openings.retain(|o| o.kind != OpeningKind::Door));
    assert!(no_doors.contains("room") && no_doors.contains("reached"), "{no_doors}");
}

#[test]
fn corridors_and_rooms_for_later_systems_are_empty() {
    for kind in [None, Some(RoomKind::EmptySystem)] {
        stays_empty(kind);
    }
}

/// Without any choice, it has to become a corridor.
fn stays_empty(kind: Option<RoomKind>) {
    let mut plan = Floorplan::demo();
    let cargo = plan.decks[0].rooms.iter().position(|room| {
        room.can_be.len() > 1 && !room.can_be.iter().any(|c| c.kind == RoomKind::Corridor)
    });
    let number = cargo.unwrap();
    plan.decks[0].rooms[number].can_be =
        kind.into_iter().map(|kind| sim::Choice { kind, weight: 1.0 }).collect();
    assert_eq!(plan.problem(), None);
    #[cfg(feature = "files")]
    assert_eq!(Floorplan::from_file(&plan.to_file()).as_ref(), Ok(&plan));
    assert!(plan.walls().is_ok());
    for seed in 0..5 {
        let ship = plan.build(seed).unwrap();
        let deck = &ship.decks[0];
        let room = &deck.rooms[number];
        assert_eq!(room.kind, kind.unwrap_or(RoomKind::Corridor));
        let inside = |at| deck.room_at(at) == Some(room);
        assert!(deck.lights.iter().any(|light| inside(*light)));
        assert!(!deck.stations.iter().any(|station| inside(station.pos)));
        assert!(!deck.props.iter().any(|prop| inside(prop.shape.middle)));
    }
}

#[test]
fn only_what_was_placed_by_hand_is_there() {
    use sim::{DisplayKind, Fitting, StationSpot};
    let mut plan = Floorplan::demo();
    let mut helm = Fitting::all()[0];
    helm.move_to(vec2(0.0, 7.0));
    let mut map = *Fitting::all()
        .iter()
        .find(|f| matches!(f, Fitting::Display(display) if display.kind == DisplayKind::ShipMap))
        .unwrap();
    map.move_to(vec2(-3.0, 8.0));
    map.turn();
    assert!((map.shape().half - vec2(1.3, 1.5)).length() < 1e-5);
    plan.decks[0].fittings = vec![helm, map];
    plan.decks[0].rooms[0].handmade = true;
    let count = |plan: &Floorplan| {
        let ship = plan.build(1).unwrap();
        let all = |deck: &sim::Deck| (deck.stations.len(), deck.displays.len());
        (all(&ship.decks[0]), ship.decks.iter().map(|d| d.props.len()).sum::<usize>(), ship)
    };
    // Only the bridge is left alone by the generator.
    let (_, props, ship) = count(&plan);
    let inside = |at| ship.decks[0].room_at(at).is_some_and(|room| room.kind == RoomKind::Bridge);
    let stations = ship.decks[0].stations.iter().filter(|s| inside(s.pos));
    let helm = StationSpot { kind: StationKind::Helm, pos: vec2(0.0, 7.0) };
    assert_eq!(stations.copied().collect::<Vec<_>>(), [helm]);
    assert_eq!(ship.decks[0].displays.iter().filter(|d| inside(d.rect.center())).count(), 1);
    assert!(props > 0 && ship.decks[1].stations.len() + ship.decks[0].stations.len() > 3);

    // In a generated room, the rest is put around what is there.
    let mut mixed = plan.clone();
    mixed.decks[0].rooms[0].handmade = false;
    let mut air = Fitting::all()[9];
    air.move_to(vec2(-4.0, 6.5));
    mixed.decks[0].fittings = vec![air];
    let ship = mixed.build(1).unwrap();
    let displays: Vec<_> =
        ship.decks[0].displays.iter().filter(|d| inside(d.rect.center())).collect();
    assert_eq!(displays.len(), 4);
    for (i, a) in displays.iter().enumerate() {
        for b in &displays[..i] {
            let apart = a.rect.min.cmpge(b.rect.max).any() || b.rect.min.cmpge(a.rect.max).any();
            assert!(apart, "{a:?} {b:?}");
        }
    }

    plan.decks.iter_mut().flat_map(|deck| &mut deck.rooms).for_each(|room| room.handmade = true);
    let (things, props, ship) = count(&plan);
    assert_eq!((things, props), ((1, 1), 0));
    assert!(ship.decks.iter().all(|deck| deck.lights.len() >= deck.rooms.len()));
    // Lockers work, and are used from the side that is in the room.
    for along in [Vec2::X, Vec2::NEG_X] {
        let shape = sim::Slat { middle: vec2(0.0, 4.5), along, half: vec2(0.5, 0.3) };
        plan.decks[0].props = vec![sim::Prop { kind: sim::PropKind::Locker, shape }];
        let (.., ship) = count(&plan);
        let locker = ship.decks[0].stations.iter().find(|s| s.kind == StationKind::Locker);
        assert!((locker.unwrap().pos - vec2(0.0, 5.35)).length() < 1e-4);
    }
}

#[test]
fn hatches_get_narrower_in_short_walls() {
    // The edge of a room cuts the hull next to the corner at y = 4.
    let with = |length: f32| {
        let corner = |x, y| sim::Corner { at: vec2(x, y), bend: 0.0 };
        let square = |x: f32, from: f32, to: f32| {
            vec![corner(-x, from), corner(x, from), corner(x, to), corner(-x, to)]
        };
        let room = |outline| sim::RoomPlan {
            outline,
            can_be: vec![],
            finish: None,
            floor: None,
            handmade: false,
        };
        let split = 4.0 - length;
        let opening = |kind, at, width| sim::Opening { kind, at, width };
        let deck = sim::DeckPlan {
            rooms: vec![room(square(4.0, -4.0, split)), room(square(4.0, split, 4.0))],
            openings: vec![
                opening(OpeningKind::Hatch, vec2(4.0, 3.5), 2.6),
                opening(OpeningKind::Door, vec2(0.0, split), 1.8),
            ],
            ..Default::default()
        };
        Floorplan { outline: square(4.0, -4.0, 4.0), decks: vec![deck], ..Floorplan::default() }
    };
    for (length, width) in [(1.5, 1.5), (2.0, 2.0), (3.5, 2.6)] {
        let ship = with(length).build(1).unwrap();
        let hatch = ship.decks[0].hatches[0];
        assert!((hatch.rect.size().y - width).abs() < 1e-3, "{hatch:?}");
        assert!(hatch.rect.max.y < 4.001 && hatch.rect.min.y > 4.0 - length - 0.001);
        // From the middle of the ship down the ramp and back.
        let nav = ship.nav_mesh();
        let spot = |pos| nav.nearest(sim::NavPoint { deck: 0, pos });
        let (inside, ramp) = (spot(Vec2::ZERO), hatch.ramp().center());
        let ramp = sim::NavPoint { deck: 0, pos: ramp };
        let way = nav.path(inside, ramp, &sim::Gates::OPEN).unwrap();
        assert!(way.last().unwrap().pos.distance(ramp.pos) < 1e-3, "{length}: {way:?}");
    }
    assert!(with(1.2).build(1).err().unwrap().contains("wider than its wall"));
}

/// Some of them have so many pieces of floor that these are looked up in another way.
#[test]
fn every_ship_can_be_in_a_world() {
    for seed in 0..40 {
        let ship = Floorplan::demo().build(seed).unwrap();
        World::with_ship(seed, ship).step(&Default::default());
    }
}

#[test]
fn seats_and_displays_need_their_turret() {
    use sim::{Fitting, StationSpot};
    let mut plan = Floorplan::demo();
    let seat =
        |number, pos| Fitting::Station(StationSpot { kind: StationKind::Turret(number), pos });
    plan.decks[0].fittings = vec![seat(1, vec2(4.0, 2.0))];
    for seed in 0..5 {
        let ship = plan.build(seed).unwrap();
        let stations = ship.decks.iter().flat_map(|deck| &deck.stations);
        let seats = stations.filter(|s| s.kind == StationKind::Turret(1)).count();
        assert_eq!(seats, 1, "the generator makes no second one");
    }
    plan.decks[0].fittings = vec![seat(7, vec2(4.0, 2.0))];
    assert!(plan.problem().unwrap().contains("turret 7"));
    plan.decks[0].fittings = vec![seat(1, vec2(14.0, 2.0))];
    assert!(plan.problem().unwrap().contains("sticks out"));
}

#[test]
fn people_can_walk_through_the_whole_ship() {
    let ship = Floorplan::demo().build(3).unwrap();
    let nav = ship.nav_mesh();
    let world = World::with_ship(3, ship.clone());
    let start = world.spawn.point();
    for (deck, floor) in ship.decks.iter().enumerate() {
        for light in &floor.lights {
            let to = nav.nearest(NavPoint { deck, pos: *light });
            assert!(nav.path(start, to, &sim::Gates::CLOSED).is_some(), "{to:?}");
        }
    }
}

#[test]
fn roofs_do_not_show_what_the_rooms_are() {
    let mut plan = Floorplan::demo();
    plan.roof.edge = RoofEdge::Slope { height: 1.0, width: 1.0 };
    let ships = [1, 2].map(|seed| plan.build(seed).unwrap());
    assert_eq!(ships[0].roof, Some(plan.roof));
    assert_eq!(ships[0].roof, ships[1].roof);
}

#[test]
fn floorplans_survive_being_saved() {
    let plan = Floorplan::demo();
    let text = plan.to_file();
    assert_eq!(Floorplan::from_file(&text).unwrap(), plan);
    let error = |from: &str, to: &str| {
        assert!(text.contains(from));
        Floorplan::from_file(&text.replacen(from, to, 1)).unwrap_err()
    };
    let version = format!("\"version\": {}", Floorplan::FILE_VERSION);
    assert!(error(&version, "\"version\": 999").contains("newer version"));
    assert!(error("\"version\"", "\"other\"").contains("which version"));
    // Rather than ignoring something that it doesn't know.
    assert!(error("\"hull\"", "\"hulll\"").contains("hulll"));
}

#[test]
fn walls_are_what_the_floorplan_says() {
    use sim::WallKind::*;
    let mut plan = Floorplan::demo();
    // Between the bridge and the room behind it on the port side.
    let between = vec2(-4.0, 4.0);
    let wall_at = |plan: &Floorplan, at: Vec2| {
        let ship = plan.build(1).unwrap();
        let away = |s: &&sim::Segment| s.shape().distance(at);
        let segments = ship.decks[0].segments.iter();
        segments.min_by(|a, b| away(a).total_cmp(&away(b))).unwrap().wall
    };
    let finish = |wall| Some(sim::Finish { wall, ..Default::default() });
    plan.decks[0].rooms[0].finish = finish(Partition);
    plan.decks[0].rooms[2].finish = finish(Partition);
    assert_eq!(wall_at(&plan, between), Partition);
    plan.decks[0].rooms[2].finish = finish(Reinforced);
    assert_eq!(wall_at(&plan, between), Reinforced, "the stronger one");
    plan.decks[0].walls.push(sim::WallChoice { at: between, kind: Some(Standard) });
    assert_eq!(wall_at(&plan, between), Standard);
    assert_eq!(wall_at(&plan, vec2(-7.0, -2.0)), plan.hull);
}

#[test]
fn doors_get_narrower_in_short_walls() {
    // Two rooms that share only a short piece of wall, with walls across both of its ends.
    let with = |length: f32| {
        let corner = |x, y| sim::Corner { at: vec2(x, y), bend: 0.0 };
        let square = |from: Vec2, to: Vec2| {
            vec![
                corner(from.x, from.y),
                corner(to.x, from.y),
                corner(to.x, to.y),
                corner(from.x, to.y),
            ]
        };
        let room = |from, to| sim::RoomPlan {
            outline: square(from, to),
            can_be: vec![],
            finish: None,
            floor: None,
            handmade: false,
        };
        let deck = sim::DeckPlan {
            rooms: vec![
                room(vec2(-4.0, -4.0), vec2(0.0, 0.0)),
                room(vec2(-length, 0.0), vec2(4.0, 4.0)),
                room(vec2(-4.0, 0.0), vec2(-length, 4.0)),
                room(vec2(0.0, -4.0), vec2(4.0, 0.0)),
            ],
            openings: vec![
                sim::Opening { kind: OpeningKind::Door, at: vec2(-0.2, 0.0), width: 1.8 },
                sim::Opening { kind: OpeningKind::Door, at: vec2(2.0, 0.0), width: 1.8 },
                sim::Opening { kind: OpeningKind::Door, at: vec2(-length, 2.0), width: 1.8 },
            ],
            ..Default::default()
        };
        let outline = square(vec2(-4.0, -4.0), vec2(4.0, 4.0));
        Floorplan { outline, decks: vec![deck], ..Floorplan::default() }
    };
    for length in [1.2, 1.5, 1.8, 3.0] {
        let ship = with(length).build(1).unwrap();
        // Nothing of the wall is left if it is shorter than the door.
        let left = ship.decks[0].segments.iter().filter(|s| {
            let middle = s.middle();
            middle.y.abs() < 1e-3 && middle.x < 0.0 && middle.x > -length
        });
        let left: f32 = left.map(|s| s.length()).sum();
        assert!((left - (length - 1.8).max(0.0)).abs() < 0.2, "{length}: {left}");
        let nav = ship.nav_mesh();
        let spot = |pos| sim::NavPoint { deck: 0, pos };
        let (from, to) = (spot(vec2(-1.0, -2.0)), spot(vec2(1.0, 2.0)));
        let way = nav.path(from, to, &sim::Gates::CLOSED).unwrap();
        assert!(way.last().unwrap().pos.distance(to.pos) < 1e-3, "{length}: {way:?}");
    }
    assert!(with(1.1).build(1).err().unwrap().contains("wider than its wall"));
}

#[test]
fn rooms_can_have_no_wall_between_them() {
    let mut plan = Floorplan::demo();
    // Between the bridge and the room behind it on the port side.
    let between = vec2(-4.0, 4.0);
    let walls = |ship: &sim::Layout| ship.decks[0].segments.len();
    let usual = plan.build(1).unwrap();
    plan.decks[0].walls.push(sim::WallChoice { at: between, kind: None });
    assert!(plan.build(1).unwrap_err().contains("needs a wall"), "there is a screen on it");
    plan.decks[0].openings.retain(|o| !matches!(o.kind, OpeningKind::Screen { .. }));
    let count = plan.build(1).unwrap().decks[0].rooms.len();
    assert_eq!(count, usual.decks[0].rooms.len(), "they stay apart");
    for_seeds(40, |seed| {
        let ship = plan.build(seed).unwrap();
        let deck = &ship.decks[0];
        assert!(walls(&ship) < walls(&usual));
        assert!(deck.segments.iter().all(|s| s.shape().distance(between) > 0.5));
        let (ahead, behind) = (between + Vec2::Y * 0.4, between - Vec2::Y * 0.4);
        assert_eq!(deck.room_at(ahead).unwrap().kind, RoomKind::Bridge);
        assert_ne!(deck.room_at(behind).unwrap().kind, RoomKind::Bridge);
        // Nothing stands with its back to it.
        for prop in &deck.props {
            assert!(prop.shape.distance(between) > 0.4, "{seed}: {prop:?}");
        }
        // People walk straight through, and see and shoot, without opening anything.
        let floor = ship.nav_mesh().floor_at(between.extend(0.0), 0.1, &sim::Gates::CLOSED);
        assert!(floor.is_some(), "{seed}");
    });
    // It needs a wall for some things.
    let opening = |kind| sim::Opening { kind, at: between, width: 1.0 };
    plan.decks[0].openings.push(opening(OpeningKind::Door));
    assert!(plan.build(1).is_ok());
    plan.decks[0].openings.push(opening(OpeningKind::Window));
    assert!(plan.build(1).unwrap_err().contains("needs a wall"));
    plan.decks[0].openings.pop();
    plan.decks[0].walls[0].at = vec2(-7.0, -2.0);
    assert!(plan.build(1).unwrap_err().contains("hull needs a wall"));
}

#[test]
fn rooms_follow_their_chances() {
    let mut plan = Floorplan::demo();
    // Nothing else is needed, so that this room is free to be anything.
    plan.needs.clear();
    let choice = |kind, weight| sim::Choice { kind, weight };
    plan.decks[0].rooms[2].can_be =
        vec![choice(RoomKind::Gunnery, 30.0), choice(RoomKind::Cargo, 70.0)];
    for (deck, room) in [(0, 3), (0, 4), (1, 2)] {
        plan.decks[deck].rooms[room].can_be = vec![choice(RoomKind::Quarters, 1.0)];
    }
    let kinds = for_seeds(300, |seed| plan.build(seed).unwrap().decks[0].rooms[2].kind);
    let gunneries = kinds.iter().filter(|kind| **kind == RoomKind::Gunnery).count();
    assert!((65..115).contains(&gunneries), "{gunneries} of 300");
}

#[test]
fn screens_show_the_camera_that_they_are_bound_to() {
    let screen = |camera, facing| sim::OpeningKind::Screen { camera, facing };
    let mut plan = Floorplan::demo();
    // Around the port side of the bow, which is round. The wall is one screen.
    plan.decks[0].openings.retain(|opening| opening.at.x > -5.0 || opening.at.y < 5.0);
    let at = vec2(-5.7, 8.3);
    plan.decks[0].openings.push(sim::Opening { kind: screen(3, Vec2::X), at, width: 4.0 });
    assert!(plan.problem().unwrap().contains("camera 3"));
    let camera = sim::Mount { kind: MachineKind::Camera(3), at: vec2(-7.0, -7.0) };
    plan.decks[1].mounts.push(camera);
    let ship = plan.build(1).unwrap();
    let deck = &ship.decks[0];
    assert_eq!(deck.screens.len(), 2, "{:?}", deck.screens);
    for (camera, facing) in [(0, Vec2::Y), (3, Vec2::X)] {
        assert!(ship.camera(camera).is_some());
        let screen = deck.screens.iter().find(|screen| screen.camera == camera).unwrap();
        assert!(screen.count > 1);
        for segment in &deck.segments[screen.segments()] {
            assert_eq!(segment.kind, BlockKind::Screen);
            let left = segment.shape().along.perp();
            assert!((left.dot(facing) > 0.0) == screen.left);
        }
    }
    plan.decks[0].mounts.push(camera);
    assert!(plan.problem().unwrap().contains("more than one"));
}

#[test]
fn walls_and_openings_on_curves_are_not_lost() {
    let mut plan = Floorplan::demo();
    let at = vec2(-5.7, 8.3);
    plan.decks[1].walls.push(sim::WallChoice { at, kind: Some(sim::WallKind::Partition) });
    // Between the middles of two pieces.
    plan.decks[1].openings.push(sim::Opening { kind: OpeningKind::Window, at, width: 0.2 });
    let ship = plan.build(1).unwrap();
    let curve = ship.decks[1].segments.iter().filter(|s| s.bend != 0.0 && s.middle().x < 0.0);
    let curve: Vec<_> = curve.collect();
    assert!(curve.len() > 3 && curve.iter().all(|s| s.wall == sim::WallKind::Partition));
    assert_eq!(curve.iter().filter(|s| s.kind == BlockKind::Window).count(), 1);
}

#[test]
fn files_of_older_versions_can_still_be_read() {
    let mut plan = Floorplan::from_file(include_str!("files/floorplan-1.json")).unwrap();
    assert_eq!(plan.decks[0].rooms[0].floor, None);
    // Nothing else has changed since then.
    let mut now = Floorplan { outer_ways: Vec::new(), ..Floorplan::demo() };
    for (deck, now) in plan.decks.iter_mut().zip(&now.decks) {
        deck.materials.clone_from(&now.materials);
        for (room, now) in deck.rooms.iter_mut().zip(&now.rooms) {
            room.floor = now.floor;
        }
    }
    assert_eq!(plan.stairs, now.stairs[..1]);
    plan.stairs.clone_from(&now.stairs);
    assert_eq!(plan, now);
    // Everything but the roof, which every ship got.
    let plan = Floorplan::from_file(include_str!("files/floorplan-2.json")).unwrap();
    assert_eq!(plan, now);
    // Everything but outer ways, with a roof that was made up.
    let plan = Floorplan::from_file(include_str!("files/floorplan-3.json")).unwrap();
    now.roof.clone_from(&plan.roof);
    assert!(plan == now && !plan.roof.parts.is_empty());
    // Everything but fittings.
    let plan = Floorplan::from_file(include_str!("files/floorplan-4.json")).unwrap();
    assert_eq!(plan, Floorplan::demo());
}

#[test]
fn each_side_of_a_segment_can_have_a_material() {
    use sim::Material::*;
    let mut plan = Floorplan::demo();
    let plain = plan.build(1).unwrap();
    // One straight and one curved.
    let deck = &plain.decks[1];
    let is_wall = |s: &&sim::Segment| s.kind == BlockKind::Wall;
    let straight = deck.segments.iter().filter(is_wall).position(|s| s.bend == 0.0).unwrap();
    let curved = deck.segments.iter().filter(is_wall).position(|s| s.bend != 0.0).unwrap();
    for i in [straight, curved] {
        let segment = deck.segments.iter().filter(is_wall).nth(i).unwrap();
        let (at, left) = (segment.middle(), segment.shape().along.perp());
        for (facing, material) in [(left, Brass), (left, Moss), (-left, Bone)] {
            plan.decks[1].materials.push(sim::WallMaterial { at, facing, material });
        }
    }
    plan.decks[1].rooms[0].floor = Some(Rug);
    let ship = plan.build(1).unwrap();
    assert_eq!(ship.decks[1].rooms[0].floor, Some(Rug));
    let mut painted = 0;
    for (new, old) in ship.decks[1].segments.iter().zip(&deck.segments) {
        painted += usize::from(new.materials == [Some(Moss), Some(Bone)]);
        // It is only visual.
        assert_eq!(sim::Segment { materials: old.materials, ..*new }, *old);
    }
    assert_eq!(painted, 2);
    plan.decks[1].materials[0].at = vec2(40.0, 0.0);
    assert!(plan.build(1).err().unwrap().contains("no wall"));
}

#[test]
fn ladders_are_climbed_slowly() {
    let layout = Floorplan::demo().build(1).unwrap();
    let ladder = *layout.stairs.iter().find(|s| s.kind == sim::StairsKind::Ladder).unwrap();
    let mut world = World::with_ship(1, layout);
    let player = sim::PlayerId(0);
    world.join(player);
    let me = world.player(player).unwrap();
    let middle = ladder.rect.center();
    world.entities.places[me].pos = middle - ladder.down * 0.8;
    let floor = |w: &World| w.floor_z(w.entities.places[me]);
    let mut climb = |way: Vec2, goal: f32| {
        let input = sim::PlayerInput { movement: way, ..Default::default() };
        let mut last = floor(&world);
        for tick in 0..400 {
            world.step(&std::collections::BTreeMap::from([(player, input.clone())]));
            let z = floor(&world);
            assert!((z - last).abs() < 0.35, "jumped from {last} to {z}");
            last = z;
            if (z - goal).abs() < 1e-4 {
                return tick as f32 * sim::DT;
            }
        }
        panic!("stuck at {last} on the way to {goal}");
    };
    for (way, goal) in [(ladder.down, -sim::DECK_HEIGHT), (-ladder.down, 0.0)] {
        let time = climb(way, goal);
        assert!((1.0..3.0).contains(&time), "it took {time} s to {goal}");
    }
    // From the side below, they get hold of it at the bottom.
    let side = ladder.down.perp();
    world.entities.places[me].pos = middle + side * 1.2;
    world.entities.places[me].deck = 1;
    let input = sim::PlayerInput { movement: -side, ..Default::default() };
    for _ in 0..60 {
        world.step(&std::collections::BTreeMap::from([(player, input.clone())]));
    }
    assert!(ladder.rect.contains(world.entities.places[me].pos));
    assert!((floor(&world) + sim::DECK_HEIGHT).abs() < 0.3);
}

#[test]
fn walls_can_be_built_alone() {
    let mut plan = Floorplan::demo();
    let ship = plan.build(3).unwrap();
    for (alone, deck) in plan.walls().unwrap().iter().zip(&ship.decks) {
        assert_eq!(alone.len(), deck.segments.len());
        for (a, b) in alone.iter().zip(&deck.segments) {
            assert_eq!((a.ends, a.kind, a.materials), (b.ends, b.kind, b.materials));
        }
    }
    // Also where people can't get anywhere.
    plan.decks[0].openings.clear();
    assert!(plan.build(3).is_err());
    assert!(plan.walls().is_ok());
}

#[test]
fn ships_can_be_added_wherever_the_player_is() {
    let new = Floorplan::demo().build(5).unwrap();
    for biome in sim::Biome::ALL {
        let mut world = World::demo(1);
        world.change_biome(biome);
        world.join(sim::PlayerId(0));
        let ships = |w: &World| w.entities.ships.entities().count();
        let before = ships(&world);
        // Several in a row, all in places of their own. There is little room between streets.
        let count = if biome == sim::Biome::MaintenanceAccess { 1 } else { 3 };
        for i in 1..=count {
            let new_ship = Some(Box::new(new.clone()));
            let mut input = sim::PlayerInput { new_ship, ..Default::default() };
            world.step(&[(sim::PlayerId(0), input.clone())].into());
            assert_eq!(ships(&world), before + i, "{biome:?}");
            // It is only for whoever runs the server, and only happens once.
            assert_eq!(World::held(&input).new_ship, None);
            World::restrict(&mut input);
            assert_eq!(input.new_ship, None);
        }
        let hits = (0..60).flat_map(|_| world.step(&Default::default()));
        let hits = hits.filter(|event| matches!(event, sim::Event::Impact { .. })).count();
        assert_eq!(hits, 0, "something is inside of something else: {biome:?}");
    }
}
