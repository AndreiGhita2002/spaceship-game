//! Seeing, shooting and hearing between floors: decks, the roof, what is on the outside, and the platform.

use std::collections::BTreeMap;

use glam::{Vec2, Vec3, vec2, vec3};
use sim::*;

const P1: PlayerId = PlayerId(1);

/// The freighter beside a platform without anyone on it, and a player on its roof. Everything can be turned together.
struct Port {
    world: World,
    ship: Entity,
    platform: Entity,
    me: Entity,
}

impl Port {
    fn new() -> Self {
        Self::turned(0.0, Vec2::ZERO)
    }

    fn turned(angle: f32, by: Vec2) -> Self {
        let mut world = World::demo(7);
        world.entities.debris = Store::default();
        let platform = world.surfaces().next().unwrap();
        world.remove(world.spawn.on);
        let ship = world.add_ship(Floorplan::demo().build(1).unwrap(), Frame::default());
        world.spawn = Place { on: ship, deck: Layout::ROOF, pos: vec2(5.0, 0.0) };
        world.join(P1);
        let me = world.player(P1).unwrap();
        let guards: Vec<Entity> = world.enemies().map(|(who, ..)| who).collect();
        guards.into_iter().for_each(|guard| world.entities.despawn(guard));
        for frame in world.entities.frames.values_mut() {
            frame.pos =
                (Vec2::from_angle(angle).rotate(frame.pos.truncate()) + by).extend(frame.pos.z);
            frame.heading += angle;
        }
        Self { world, ship, platform, me }
    }

    /// Stands still. `pos` is relative to the ship, also for those on the platform.
    fn guard(&mut self, on: Entity, deck: usize, pos: Vec2, gun: Item) -> Entity {
        let pos = self.at(on, pos);
        let spot = NavPoint { deck, pos };
        let guard = self.world.add_guard(creatures::human(), on, [spot, spot], gun);
        self.world.entities.npcs.remove(guard);
        self.look_at(guard, self.me);
        guard
    }

    fn at(&self, on: Entity, pos: Vec2) -> Vec2 {
        let frames = &self.world.entities.frames;
        frames[on].to_local(frames[self.ship].to_world(pos.extend(0.0))).truncate()
    }

    fn put(&mut self, who: Entity, on: Entity, deck: usize, pos: Vec2) {
        self.world.entities.places[who] = Place { on, deck, pos: self.at(on, pos) };
    }

    fn look_at(&mut self, who: Entity, at: Entity) {
        self.world.entities.bodies[who].facing = self.way(who, at).0;
    }

    /// Which way, and how steep, from the gun of one to the chest of another.
    fn way(&self, who: Entity, at: Entity) -> (f32, f32) {
        let entities = &self.world.entities;
        let frame = &entities.frames[entities.places[who].on];
        let plan = &entities.anatomies[at];
        let pose = self.world.pose(at, 0.0);
        let chest = pose.at(plan, plan.root().joint.midpoint(plan.root().tip));
        let chest = frame.to_local(entities.frames[entities.places[at].on].to_world(chest));
        let from = entities.places[who].pos.extend(self.world.pose(who, 0.0).hold.z);
        let way = chest - from;
        (way.truncate().to_angle(), way.z / way.truncate().length())
    }

    fn run(&mut self, seconds: f32, input: &PlayerInput) -> Vec<Event> {
        let inputs = BTreeMap::from([(P1, input.clone())]);
        (0..(seconds / DT).ceil() as u32).flat_map(|_| self.world.step(&inputs)).collect()
    }

    /// The player shoots the pistol at someone, as often as it takes to load it once.
    fn shoot_at(&mut self, who: Entity) -> Vec<Event> {
        let mut events = Vec::new();
        for _ in 0..8 {
            events.extend(self.run(0.25, &PlayerInput { slot: Some(1), ..Default::default() }));
            let (aim, slope) = self.way(self.me, who);
            let input = PlayerInput { fire: true, aim, slope, ..Default::default() };
            events.extend(self.run(0.05, &input));
        }
        let still = PlayerInput::default();
        events.extend(self.run(0.5, &still));
        events
    }
}

fn hits(events: &[Event], who: Entity) -> usize {
    let hit =
        |event: &&Event| matches!(event, Event::Hit { hit: Some((hit, _)), .. } if *hit == who);
    events.iter().filter(hit).count()
}

/// Works the same for ships that are turned and elsewhere.
fn ports() -> [Port; 3] {
    [Port::new(), Port::turned(0.7, vec2(3.0, -8.0)), Port::turned(-2.4, vec2(-20.0, 5.0))]
}

#[test]
fn the_roof_and_the_platform_see_and_shoot_each_other() {
    for mut port in ports() {
        port.put(port.me, port.ship, Layout::ROOF, vec2(6.0, -1.0));
        let guard = port.guard(port.platform, 0, vec2(14.0, -1.0), Item::Pistol);
        assert!(port.world.sees(guard, port.me).is_some() && port.world.could_see(port.me, guard));
        let events = port.shoot_at(guard);
        assert!(hits(&events, guard) > 0, "down");
        // What was hit says where.
        let on_platform = |event: &Event| matches!(event, Event::Hit { on, deck: 0, hit: Some(_), .. } if *on == port.platform);
        assert!(events.iter().any(on_platform));

        // And the other way round.
        port.put(port.me, port.platform, 0, vec2(14.0, -1.0));
        let guard = port.guard(port.ship, Layout::ROOF, vec2(6.0, -1.0), Item::Pistol);
        assert!(port.world.sees(guard, port.me).is_some());
        assert!(hits(&port.shoot_at(guard), guard) > 0, "up");
    }
}

#[test]
fn enemies_shoot_up_and_down() {
    let mut port = Port::new();
    port.put(port.me, port.ship, Layout::ROOF, vec2(6.0, -1.0));
    port.guard(port.platform, 0, vec2(13.0, -1.0), Item::Rifle);
    let events = port.run(4.0, &PlayerInput::default());
    assert!(hits(&events, port.me) > 0, "up");

    let mut port = Port::new();
    port.put(port.me, port.platform, 0, vec2(13.0, -1.0));
    port.guard(port.ship, Layout::ROOF, vec2(6.0, -1.0), Item::Rifle);
    let events = port.run(4.0, &PlayerInput::default());
    assert!(hits(&events, port.me) > 0, "down");
}

#[test]
fn the_edge_of_the_roof_hides_people_further_back() {
    for mut port in ports() {
        let guard = port.guard(port.platform, 0, vec2(12.0, -1.0), Item::Pistol);
        let mut seen = Vec::new();
        for x in [6.0, 3.0, 0.0, -3.0] {
            port.put(port.me, port.ship, Layout::ROOF, vec2(x, -1.0));
            port.look_at(guard, port.me);
            let sees = port.world.sees(guard, port.me).is_some();
            assert_eq!(sees, port.world.could_see(port.me, guard), "both or neither at {x}");
            seen.push(sees);
        }
        assert_eq!(seen, [true, false, false, false]);
        // Then bullets don't get there either.
        let events = port.shoot_at(guard);
        assert_eq!(hits(&events, guard), 0);
        let roof = |event: &Event| matches!(event, Event::Hit { on, deck: Layout::ROOF, hit: None, .. } if *on == port.ship);
        assert!(events.iter().any(roof), "{events:?}");
    }
}

#[test]
fn climbers_stay_in_sight_from_the_platform_to_the_roof() {
    let mut port = Port::new();
    let guard = port.guard(port.platform, 0, vec2(13.0, -7.0), Item::Pistol);
    for z in [-2.0, -1.4, -0.6, 0.0, 0.8, 1.6, 2.2] {
        port.put(port.me, port.ship, if z < -1.0 { 1 } else { 0 }, vec2(7.3, -7.0));
        let floor = port.world.feet_z(port.me) - port.world.entities.bodies[port.me].height;
        port.world.entities.bodies[port.me].height = z - floor;
        assert!((port.world.feet_z(port.me) - z).abs() < 1e-4);
        port.look_at(guard, port.me);
        assert!(port.world.sees(guard, port.me).is_some(), "at {z}");
    }
}

#[test]
fn those_right_above_are_harder_to_notice_but_not_invisible() {
    let mut port = Port::new();
    let guard = port.guard(port.platform, 0, vec2(12.0, -1.0), Item::Pistol);
    let seems = port.world.sees(guard, port.me).unwrap();
    let place = port.world.entities.places[port.me];
    let real =
        port.world.position(place).distance(port.world.position(port.world.entities.places[guard]));
    assert!((real * 1.05..real * 1.6).contains(&seems), "{seems} instead of {real}");
}

#[test]
fn stairwells_are_open_and_floors_are_not() {
    let mut world = World::demo(1);
    world.join(P1);
    let me = world.player(P1).unwrap();
    let ship = world.spawn.on;
    let stairs = *world.entities.structures[ship].layout.stairs.first().unwrap();
    let space = world.space(&world.entities.frames[ship]);
    let middle = stairs.rect.center();
    let [above, below] = [1.2, -1.0].map(|z| middle.extend(z));
    for line in [Line::Sight(Cover::Real), Line::Shot { past: None }] {
        assert!(space.is_clear(above, middle.extend(-1.0), line), "through the hole");
        let aside = stairs.rect.size().min_element() + 1.0;
        let side = stairs.down.perp();
        let beside = middle - side * side.dot(middle).signum() * aside;
        assert!(
            !space.is_clear(beside.extend(1.2), beside.extend(-1.3), line),
            "through the floor"
        );
        assert!(!space.is_clear(beside.extend(-1.3), beside.extend(1.2), line), "from below");
    }
    assert_eq!(space.floors(above, below), 0);
    assert_eq!(space.floors(vec3(1.0, 0.0, 1.0), vec3(1.0, 0.0, -1.0)), 1);
    assert_eq!(space.floors(vec3(1.0, 0.0, 5.0), vec3(1.0, 0.0, -1.0)), 2);
    // Bullets shot at the floor stay on this deck.
    let input = PlayerInput { slot: Some(1), slope: -3.0, fire: true, ..Default::default() };
    let events: Vec<Event> =
        (0..30).flat_map(|_| world.step(&BTreeMap::from([(P1, input.clone())]))).collect();
    let hit = events.iter().find_map(|event| match event {
        Event::Hit { deck, to, hit: None, .. } => Some((*deck, to.z)),
        _ => None,
    });
    let (deck, z) = hit.expect("it hit the floor");
    assert!(deck == world.entities.places[me].deck && z.abs() < 0.01, "{deck} {z}");
}

#[test]
fn whole_windows_let_people_see_out_but_stop_bullets() {
    let mut port = Port::new();
    let layout = port.world.entities.structures[port.ship].layout.clone();
    let mut tried = 0;
    for (deck, segment) in layout.segments().filter(|(_, s)| s.hull && s.kind == BlockKind::Window)
    {
        let out = -segment.shape().along.perp();
        let out = if layout.covers(segment.middle() + out) { -out } else { out };
        let floor = Layout::deck_z(deck);
        let ends = [-0.8, 6.0].map(|far| (segment.middle() + out * far).extend(floor + 1.2));
        port.world.entities.places[port.me].deck = deck;
        let space = port.world.space(&port.world.entities.frames[port.ship]).only(port.ship);
        assert!(space.is_clear(ends[0], ends[1], Line::Sight(Cover::Real)));
        assert!(space.is_clear(ends[1], ends[0], Line::Sight(Cover::Real)), "from outside");
        let shot =
            space.cast(ends[1], (ends[0] - ends[1]).normalize(), 9.0, Line::Shot { past: None });
        assert!(matches!(shot, Some(Met { what: Thing::Segment(_), .. })), "{shot:?}");
        tried += 1;
    }
    assert!(tried > 0, "the freighter has windows");
}

#[test]
fn low_walls_hide_from_the_same_height_but_not_from_above() {
    // Low walls are in the maze, so this looks for one there.
    let world = World::demo(1);
    let platform = world.surfaces().next().unwrap();
    let layout = &world.entities.structures[platform].layout;
    let space = world.space(&world.entities.frames[platform]).only(platform);
    let mut tried = 0;
    for (_, wall) in layout.segments().filter(|(_, segment)| segment.kind == BlockKind::Cover) {
        let out = wall.shape().along.perp();
        let hidden = (wall.middle() + out * 0.5).extend(0.6);
        let hides = |far: f32, up: f32| {
            let eyes = (wall.middle() - out * far).extend(up);
            !space.is_clear(eyes, hidden, Line::Sight(Cover::Hiding))
        };
        assert!(hides(1.0, 1.2), "same height");
        assert!(!hides(1.0, 6.3), "from the roof beside it");
        tried += 1;
    }
    assert!(tried > 0);
}

#[test]
fn bullets_stay_where_they_are_aimed_when_the_ship_moves() {
    let mut port = Port::new();
    port.put(port.me, port.ship, Layout::ROOF, vec2(6.0, -1.0));
    let guard = port.guard(port.platform, 0, vec2(12.0, -1.0), Item::Pistol);
    port.world.entities.minds.remove(guard);
    // Clear of the platform.
    port.world.entities.frames[port.ship].pos.x -= 2.0;
    let ship = &mut port.world.entities.ships[port.ship];
    (ship.mode, ship.throttle) = (FlightMode::Cruise, 0.3);
    let before = port.world.entities.frames[port.ship].pos;
    let events = port.shoot_at(guard);
    assert!(port.world.entities.frames[port.ship].pos.distance(before) > 0.5, "it moves");
    assert!(hits(&events, guard) > 0);
}

#[test]
fn clients_predict_shots_between_floors_exactly() {
    let mut port = Port::new();
    port.put(port.me, port.ship, Layout::ROOF, vec2(6.0, -1.0));
    port.guard(port.platform, 0, vec2(12.0, -1.0), Item::Shotgun);
    let mut copy = port.world.clone();
    let saved = serde_json::to_string(&port.world).unwrap();
    let mut loaded: World = serde_json::from_str(&saved).unwrap();
    let (aim, slope) = (-0.1, -0.5);
    let input = PlayerInput { slot: Some(2), fire: true, aim, slope, ..Default::default() };
    let inputs = BTreeMap::from([(P1, input)]);
    for _ in 0..120 {
        let events = port.world.step(&inputs);
        assert_eq!(events, copy.step(&inputs));
        assert_eq!(events, loaded.step(&inputs));
    }
    assert!(port.world == copy && port.world == loaded);
}

#[test]
fn noises_are_muffled_by_what_is_in_between() {
    let mut port = Port::new();
    port.put(port.me, port.ship, Layout::ROOF, vec2(6.0, -1.0));
    let left = |port: &Port, on: Entity, deck: usize, pos: Vec2| {
        let pos = port.at(on, pos);
        let at = Place { on, deck, pos };
        let height = port.world.entities.structures[on].nav.height(at.point()) + 1.0;
        port.world.hears(port.me, at, height, 30.0, &mut None)
    };
    // Nothing is between the roof and the platform.
    let platform = left(&port, port.platform, 0, vec2(12.0, -1.0)).unwrap();
    assert!((30.0 - platform - 6.0_f32.hypot(4.0)).abs() < 1.0, "{platform}");
    // One floor, and then two.
    let deck = left(&port, port.ship, 0, vec2(3.0, -1.0)).unwrap();
    assert!((2.0..12.0 - 2.5).contains(&deck), "{deck}");
    let lower = left(&port, port.ship, 1, vec2(5.0, -1.0));
    assert!(lower.is_none_or(|lower| lower < deck - 4.0), "{lower:?}");
}

#[test]
fn turrets_shoot_over_their_own_ship() {
    let port = Port::new();
    let layout = &port.world.entities.structures[port.ship].layout;
    let space = port.world.space(&port.world.entities.frames[port.ship]);
    let from = vec3(-20.0, 0.0, 1.0);
    let hits = |past| space.cast(from, Vec3::X, 60.0, Line::Shot { past }).and_then(|met| met.on);
    assert!(layout.covers(Vec2::ZERO));
    assert_eq!(hits(None), Some(port.ship));
    assert_ne!(hits(Some(port.ship)), Some(port.ship));
}

/// What a player sends whose cursor covers this place on a floor, with a camera like that of the client. `pos` is as in `put`.
fn cursor(port: &Port, on: Entity, deck: usize, pos: Vec2, yaw: f32) -> Sight {
    let entities = &port.world.entities;
    let at = port.world.position(Place { on, deck, pos: port.at(on, pos) });
    let at = entities.frames[entities.places[port.me].on].to_local(at);
    let dir = Vec2::from_angle(yaw).extend(-1.2).normalize();
    Sight { from: at - dir * 25.0, dir }
}

/// Shoots three times with the cursor there.
fn shoot_with(port: &mut Port, sight: Sight) -> Vec<Event> {
    let mut events = port.run(1.0, &PlayerInput { slot: Some(1), ..Default::default() });
    for _ in 0..3 {
        let input = PlayerInput { sight: Some(sight), fire: true, ..Default::default() };
        events.extend(port.run(0.05, &input));
        events.extend(port.run(0.9, &PlayerInput::default()));
    }
    events
}

#[test]
fn the_cursor_on_a_floor_aims_at_the_chest_of_whoever_stands_there() {
    for yaw in [0.0, 0.8, 2.4, -1.9] {
        // On the same floor shots are level, wherever the cursor is.
        let mut port = Port::new();
        port.put(port.me, port.platform, 0, vec2(11.0, -1.0));
        let guard = port.guard(port.platform, 0, vec2(15.0, -1.0), Item::Pistol);
        let gun = port.world.pose(port.me, 0.0).hold.z;
        for far in [13.0, 14.0, 16.0, 19.0] {
            let sight = cursor(&port, port.platform, 0, vec2(far, -1.0), yaw);
            let aim = port.world.aim(port.me, Some(sight), 0.0, 0.0);
            assert!(aim.target.is_some() || (aim.center.z - gun).abs() < 1e-3, "{aim:?}");
        }
        // Past them, but in the same line.
        let back = Vec2::from_angle(yaw) * gun / 1.2;
        let sight = cursor(&port, port.platform, 0, vec2(18.0, -1.0) + back, yaw);
        port.world.entities.minds.remove(guard);
        assert!(hits(&shoot_with(&mut port, sight), guard) > 0, "level, {yaw}");

        // From the roof, they go down to the platform. Without the guard, that is where the cursor is.
        let mut port = Port::new();
        port.put(port.me, port.ship, Layout::ROOF, vec2(6.0, -1.0));
        let sight = cursor(&port, port.platform, 0, vec2(14.0, -1.0) + back, yaw);
        let aim = port.world.aim(port.me, Some(sight), 0.0, 0.0);
        let floor = port.world.entities.frames[port.platform].pos.z;
        assert!((0.8..1.5).contains(&(aim.center.z - floor)), "{aim:?}");
        let guard = port.guard(port.platform, 0, vec2(14.0, -1.0), Item::Pistol);
        port.world.entities.minds.remove(guard);
        // Right beside them, so that it isn't the body that is under the cursor.
        let beside = Vec2::from_angle(yaw).perp() * 0.45;
        let sight = cursor(&port, port.platform, 0, vec2(14.0, -1.0) + back + beside, yaw);
        let aim = port.world.aim(port.me, Some(sight), 0.0, 0.0);
        assert!(aim.target.is_none(), "{aim:?}");
        let sight = cursor(&port, port.platform, 0, vec2(14.0, -1.0) + back, yaw);
        assert!(hits(&shoot_with(&mut port, sight), guard) > 0, "down, {yaw}");
    }
}

#[test]
fn shots_along_the_curved_roof_stay_above_it() {
    let mut port = Port::new();
    port.put(port.me, port.ship, Layout::ROOF, vec2(-5.0, -1.0));
    let guard = port.guard(port.ship, Layout::ROOF, vec2(-1.0, -1.0), Item::Pistol);
    port.world.entities.minds.remove(guard);
    let sight = cursor(&port, port.ship, Layout::ROOF, vec2(1.0, -1.0), 0.0);
    let aim = port.world.aim(port.me, Some(sight), 0.0, 0.0);
    assert!(aim.target.is_none());
    assert!(hits(&shoot_with(&mut port, sight), guard) > 0);
}

#[test]
fn pointing_past_a_wall_does_not_shoot_at_the_floor() {
    let mut port = Port::new();
    port.put(port.me, port.ship, 0, vec2(5.0, -1.0));
    let gun = port.world.pose(port.me, 0.0).hold.z;
    let sight = cursor(&port, port.platform, 0, vec2(14.0, -1.0), 0.8);
    let aim = port.world.aim(port.me, Some(sight), 0.0, 0.0);
    assert!((aim.center.z - gun).abs() < 1e-3, "{aim:?}");
}

/// Aiming up is hard with this camera, so nobody who is made with a place may start above where players walk.
#[test]
fn enemies_never_start_above_players() {
    for seed in 0..20 {
        for biome in Biome::ALL {
            let mut world = World::demo(seed);
            world.change_biome(biome);
            let lowest = world
                .surfaces()
                .flat_map(|on| {
                    let frame = world.entities.frames[on].pos.z;
                    let decks = 0..world.entities.structures[on].layout.decks.len();
                    decks.map(move |deck| frame + Layout::deck_z(deck))
                })
                .fold(f32::INFINITY, f32::min);
            for (_, _, place) in world.enemies() {
                assert!(world.floor_z(place) < lowest + 0.5, "{biome:?} {seed}");
            }
        }
    }
}

#[test]
fn floors_that_are_very_far_up_or_down_are_not_aimed_at() {
    let mut port = Port::new();
    let (me, platform) = (port.me, port.platform);
    let goal = vec2(10.0, 0.0);
    let feet = port.world.feet_z(me);
    for (floors, counts) in [(1.0, true), (2.9, true), (3.2, false), (40.0, false)] {
        port.world.entities.frames[platform].pos.z = feet - floors * DECK_HEIGHT;
        let gun = port.world.aim(me, None, 0.0, 0.0).from;
        // From far above, down to a place on the platform.
        let floor = goal.extend(feet - floors * DECK_HEIGHT);
        let from = floor + vec3(20.0, 0.0, 30.0 + floors * DECK_HEIGHT);
        let sight = Sight { from, dir: (floor - from).normalize() };
        let center = port.world.aim(me, Some(sight), 0.0, 0.0).center;
        if counts {
            let chest = floor.z + gun.z - feet;
            assert!((center.z - chest).abs() < 0.01, "{floors}: {center} and not at {chest}");
        } else {
            assert!((center.z - gun.z).abs() < 0.01, "{floors}: {center} and not level");
        }
    }
}
