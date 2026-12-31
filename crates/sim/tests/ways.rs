//! How those without a player get around, also between ships and platforms and on roofs.

use std::collections::BTreeMap;

use engine::Join;
use glam::{Vec2, Vec3, vec2, vec3};
use sim::*;

const ROOF: usize = Layout::ROOF;

/// The freighter beside the platform, with open hatches and nobody around. The ship and the platform.
fn docked() -> (World, Entity, Entity) {
    let mut world = World::with_ship(7, Floorplan::demo().build(1).unwrap());
    world.entities.debris = Store::default();
    let others: Vec<Entity> = world.entities.npcs.entities().collect();
    for npc in others {
        world.entities.despawn(npc);
    }
    set_hatches(&mut world, true);
    let platform = world.surfaces().next().unwrap();
    let ship = world.spawn.on;
    // The platform pushes the stairs away at first.
    for _ in 0..TICK_RATE * 3 {
        step(&mut world);
    }
    (world, ship, platform)
}

fn set_hatches(world: &mut World, open: bool) {
    for door in world.entities.doors.values_mut() {
        (door.opening, door.open) = (open, if open { 1.0 } else { 0.0 });
    }
}

fn at(on: Entity, deck: usize, x: f32, y: f32) -> Place {
    Place { on, deck, pos: vec2(x, y) }
}

/// Where a place is in the world.
fn position(world: &World, place: Place) -> Vec3 {
    let height = world.entities.structures[place.on].nav.height(place.point());
    world.entities.frames[place.on].to_world(place.pos.extend(height))
}

fn step(world: &mut World) {
    world.step(&BTreeMap::new());
}

/// A tick, in which nobody may jump, fall or leave the floor.
fn careful_step(world: &mut World) {
    let who: Vec<Entity> = world.entities.npcs.entities().collect();
    let before: Vec<Vec3> =
        who.iter().map(|npc| position(world, world.entities.places[*npc])).collect();
    step(world);
    for (npc, before) in who.into_iter().zip(before) {
        let place = world.entities.places[npc];
        let moved = position(world, place) - before;
        assert!(moved.truncate().length() < 0.15 && moved.z.abs() < 0.31, "{moved} at {place:?}");
        assert!(world.in_control(npc) && !world.entities.bodies[npc].is_lost(), "{place:?}");
        let nav = &world.entities.structures[place.on].nav;
        let off = nav.nearest(place.point()).pos.distance(place.pos);
        // That doesn't count the ramps.
        let doors = (&world.entities.doors, &world.entities.places).join();
        let on_ramp = doors.into_iter().any(|(_, (_, door))| {
            (door.on, door.deck) == (place.on, place.deck) && door.pos.distance(place.pos) < 3.0
        });
        assert!(on_ramp || off < 0.01, "{place:?} is not on the floor");
    }
}

fn walker(world: &mut World, patrol: [Place; 2]) -> Entity {
    let npc = world.add_npc(creatures::human(), patrol[0].on, patrol.map(|end| end.point()), 0.6);
    world.entities.npcs[npc].patrol = patrol;
    npc
}

/// Seconds until someone is at a place.
fn arrives(world: &mut World, npc: Entity, end: Place, within: f32) -> f32 {
    let start = world.tick;
    while world.entities.places[npc].on != end.on
        || position(world, world.entities.places[npc]).distance(position(world, end)) > 0.1
    {
        careful_step(world);
        let time = (world.tick - start) as f32 * DT;
        assert!(
            time < within,
            "not at {end:?} but {:?}: {:?}",
            world.entities.places[npc],
            world.entities.npcs[npc]
        );
    }
    (world.tick - start) as f32 * DT
}

/// Everything that connects floors, between two places each.
fn all_ways() -> Vec<(&'static str, World, [Place; 2])> {
    let mut all = Vec::new();
    let (world, ship, platform) = docked();
    let outside = at(platform, 0, 0.0, 0.0);
    let ends = [
        ("over the ramp", [outside, at(ship, 1, 3.0, 2.5)]),
        ("up the outer stairs", [at(ship, 1, 5.0, 2.5), at(ship, ROOF, 5.0, -7.0)]),
        ("from the platform onto the roof", [outside, at(ship, ROOF, 0.0, 4.0)]),
        ("across the curved roof", [at(ship, ROOF, 0.0, -10.0), at(ship, ROOF, 0.0, 10.0)]),
        ("over the rounded side", [at(ship, ROOF, -6.0, 0.0), at(ship, ROOF, 6.0, 0.0)]),
    ];
    all.extend(ends.map(|(name, ends)| (name, world.clone(), ends)));
    // Everything turned, so that nothing is along the axes of the world.
    let mut turned = world.clone();
    turned.entities.columns = Store::default();
    turned.entities.obstacles = Store::default();
    let by = Frame { heading: 0.8, ..Frame::default() };
    for on in [ship, platform] {
        let frame = &mut turned.entities.frames[on];
        (frame.pos, frame.heading) = (by.to_world(frame.pos), frame.heading + by.heading);
    }
    all.push(("turned", turned, [outside, at(ship, ROOF, 0.0, 4.0)]));
    // Inside, from the middle of every deck to the next, over every stairs or ladder there is.
    let layout = world.entities.structures[ship].layout.clone();
    for stairs in &layout.stairs {
        let away = |deck: usize, up: f32| {
            let half = stairs.rect.size() * 0.5;
            let pos = stairs.rect.center() - up * stairs.down * (half + 0.8);
            let nav = &world.entities.structures[ship].nav;
            let NavPoint { deck, pos } = nav.nearest(NavPoint { deck, pos });
            Place { on: ship, deck, pos }
        };
        let ends = [away(stairs.upper_deck, 1.0), away(stairs.upper_deck + 1, -1.0)];
        let name = if stairs.kind == StairsKind::Ladder { "a ladder" } else { "inner stairs" };
        all.push((name, world.clone(), ends));
    }
    all
}

#[test]
fn everyone_gets_up_and_down_everything() {
    for (name, mut world, ends) in all_ways() {
        let npc = walker(&mut world, ends);
        for end in [ends[1], ends[0], ends[1]] {
            let time = arrives(&mut world, npc, end, 60.0);
            println!("{name}: {time:.1} s");
        }
    }
}

#[test]
fn several_turn_around_anywhere_without_getting_stuck() {
    for (name, mut world, ends) in all_ways() {
        let all: Vec<Entity> = (0..4).map(|_| walker(&mut world, ends)).collect();
        let mut rng = Rng(5);
        for _ in 0..12 {
            for _ in 0..(rng.range(0.2, 3.0) * TICK_RATE as f32) as u32 {
                careful_step(&mut world);
            }
            for npc in &all {
                if rng.unit() < 0.6 {
                    let npc = &mut world.entities.npcs[*npc];
                    npc.target = 1 - npc.target;
                }
            }
        }
        println!("{name}");
        // They still get there, directly.
        for npc in all {
            let mind = &mut world.entities.npcs[npc];
            (mind.target, mind.rests_until) = (1, 0);
            let mut world = world.clone();
            arrives(&mut world, npc, ends[1], 60.0);
        }
    }
}

/// Nobody walks back by more than a right angle, or changes to the same deck twice.
#[test]
fn nobody_shakes_on_the_way() {
    for (name, mut world, ends) in all_ways() {
        let npc = walker(&mut world, ends);
        world.entities.npcs[npc].rest = 0.0;
        let mut turns = 0;
        let mut decks = Vec::new();
        let mut last = (world.entities.places[npc], Vec3::ZERO);
        while world.entities.npcs[npc].target == 1 {
            careful_step(&mut world);
            let place = world.entities.places[npc];
            let way = position(&world, place) - position(&world, last.0);
            turns += u32::from(way.dot(last.1) < 0.0);
            decks.push((place.on, place.deck));
            last = (place, way);
        }
        decks.dedup();
        let mut once = decks.clone();
        once.sort();
        once.dedup();
        assert_eq!(turns, 0, "{name}");
        assert_eq!(once.len(), decks.len(), "{name}: {decks:?}");
    }
}

#[test]
fn things_on_the_roof_are_walked_around() {
    let (mut world, ship, _) = docked();
    let part = |min: Vec2, max: Vec2, height| RoofPart {
        outline: [min, vec2(max.x, min.y), max, vec2(min.x, max.y)]
            .map(|at| Corner { at, bend: 0.0 })
            .to_vec(),
        height,
        edge: RoofEdge::Flat,
        material: None,
    };
    let dome = RoofItem {
        kind: RoofItemKind::Dome,
        at: vec2(0.0, 5.0),
        turn: 0.0,
        size: vec3(3.0, 3.0, 1.5),
    };
    let roof = Roof {
        parts: vec![
            part(vec2(-4.0, -3.0), vec2(4.0, 0.0), 1.5),
            part(vec2(-5.0, -7.0), vec2(5.0, -6.0), 0.1),
        ],
        items: vec![dome],
        ..Roof::default()
    };
    let structure = world.entities.structures[ship].with_roof(Some(roof));
    world.entities.structures[ship] = structure;
    let ends = [at(ship, ROOF, 0.0, -9.0), at(ship, ROOF, 0.0, 8.0)];
    let npc = walker(&mut world, ends);
    let up = arrives(&mut world, npc, ends[1], 30.0);
    let down = arrives(&mut world, npc, ends[0], 30.0);
    println!("{up} {down}");
}

/// Someone who believes that a player is there, and patrols at a place.
fn guard(world: &mut World, post: Place, suspect: Place) -> Entity {
    let guard = world.add_guard(creatures::human(), post.on, [post.point(); 2], Item::Rifle);
    let mind = Mind {
        mood: Mood::Searching,
        suspect: Some(suspect),
        news: world.tick,
        ..Default::default()
    };
    world.entities.minds.insert(guard, mind);
    guard
}

/// Runs until something is true, and returns the seconds.
fn until(world: &mut World, within: f32, is: impl Fn(&World) -> bool) -> f32 {
    let start = world.tick;
    while !is(world) {
        careful_step(world);
        let who = world.entities.minds.entities().next();
        let who = who.map(|who| (world.entities.places[who], &world.entities.minds[who]));
        assert!(((world.tick - start) as f32 * DT) < within, "after {within} s: {who:?}");
    }
    (world.tick - start) as f32 * DT
}

#[test]
fn enemies_search_on_roofs_and_then_walk_home() {
    let (mut world, ship, platform) = docked();
    let post = at(platform, 0, 0.0, 0.0);
    let guard = guard(&mut world, post, at(ship, ROOF, 0.0, 3.0));
    until(&mut world, 60.0, |world| world.entities.places[guard].deck == ROOF);
    until(&mut world, 60.0, |world| world.entities.minds[guard].arrived.is_some());
    let place = world.entities.places[guard];
    assert!(place.on == ship && place.pos.distance(vec2(0.0, 3.0)) < 1.0, "{place:?}");
    // They look at more of it.
    until(&mut world, 60.0, |world| world.entities.minds[guard].tries >= 3);
    assert_eq!(world.entities.places[guard].on, ship);
    until(&mut world, 120.0, |world| world.entities.minds[guard].mood == Mood::Calm);
    until(&mut world, 90.0, |world| {
        let place = world.entities.places[guard];
        place.on == platform && place.pos.distance(post.pos) < 0.1
    });
}

#[test]
fn enemies_look_from_a_distance_if_there_is_no_way() {
    let (mut world, ship, platform) = docked();
    set_hatches(&mut world, false);
    let suspect = at(ship, ROOF, 0.0, 3.0);
    let guard = guard(&mut world, at(platform, 0, -5.0, 0.0), suspect);
    until(&mut world, 60.0, |world| world.entities.minds[guard].arrived.is_some());
    let place = world.entities.places[guard];
    assert_eq!(place.on, platform);
    let away = position(&world, place).distance(position(&world, suspect));
    assert!(away > 8.0, "right below: {place:?}, {away} m");
    // Looking up there.
    for _ in 0..TICK_RATE {
        careful_step(&mut world);
    }
    let to = position(&world, suspect) - position(&world, world.entities.places[guard]);
    let facing = Vec2::from_angle(world.entities.bodies[guard].facing);
    assert!(facing.dot(to.truncate().normalize()) > 0.9);
    // It opens, and somebody makes a noise again.
    set_hatches(&mut world, true);
    let mind = &mut world.entities.minds[guard];
    *mind = Mind { mood: Mood::Searching, suspect: Some(suspect), ..Default::default() };
    mind.news = world.tick;
    until(&mut world, 60.0, |world| world.entities.places[guard].deck == ROOF);
}

#[test]
fn ships_can_leave_with_enemies_aboard() {
    // On the roof, on the outer stairs, inside, and on the ramp.
    let places = [(ROOF, 0.0, 3.0), (0, 7.8, -3.0), (1, 3.0, 2.5), (1, 8.0, 2.5)];
    for (deck, x, y) in places {
        let (mut world, ship, platform) = docked();
        let post = at(platform, 0, 0.0, 0.0);
        let patrol = [post, at(ship, 1, 3.0, 2.5)];
        let guard = guard(&mut world, at(ship, deck, x, y), post);
        world.entities.npcs[guard].patrol = patrol;
        for _ in 0..20 {
            careful_step(&mut world);
        }
        let on = world.entities.places[guard].on;
        world.entities.frames[ship].vel = vec3(-3.0, 1.0, 0.0);
        world.entities.frames[ship].turn_rate = 0.2;
        for _ in 0..TICK_RATE * 120 {
            careful_step(&mut world);
        }
        if (x, deck) != (8.0, 1) {
            assert_eq!(world.entities.places[guard].on, on);
        }
        // They are calm, and don't stand around for ever.
        assert_eq!(world.entities.minds[guard].mood, Mood::Calm);
        let before = world.entities.places[guard].pos;
        let moved = (0..TICK_RATE * 20).any(|_| {
            careful_step(&mut world);
            world.entities.places[guard].pos.distance(before) > 1.0
        });
        assert!(moved, "{:?} {:?}", world.entities.places[guard], world.entities.npcs[guard]);
        // What they patrolled disappears altogether.
        if world.entities.places[guard].on == ship {
            world.remove(platform);
        }
        for _ in 0..TICK_RATE * 10 {
            careful_step(&mut world);
        }
    }
}

#[test]
fn routes_between_things_survive_saving_and_moving_ships() {
    let (mut world, ship, platform) = docked();
    let ends = [at(platform, 0, 0.0, 0.0), at(ship, ROOF, 0.0, 4.0)];
    let npc = walker(&mut world, ends);
    let on = |world: &World| world.entities.places[npc].on;
    // Beside each other, but never quite still.
    world.entities.frames[ship].vel = vec3(0.0, 0.03, 0.0);
    while on(&world) == platform {
        careful_step(&mut world);
        if world.tick % 20 == 0 {
            let saved = serde_json::to_string(&world).unwrap();
            let mut loaded: World = serde_json::from_str(&saved).unwrap();
            assert_eq!(loaded, world);
            let mut other = world.clone();
            for _ in 0..200 {
                step(&mut loaded);
                step(&mut other);
            }
            assert!(loaded == other, "at {:?}", world.entities.places[npc]);
        }
        assert!(world.tick < 60 * 60);
    }
    arrives(&mut world, npc, ends[1], 60.0);
}

/// Prints the slowest ticks while everyone in the maze looks for a way onto a ship.
#[test]
#[ignore = "prints how long ticks take"]
fn how_long_planning_takes() {
    for (name, open) in [("there is a way onto the roof", true), ("there is none", false)] {
        let mut world = World::with_ship(7, Floorplan::demo().build(1).unwrap());
        world.entities.debris = Store::default();
        for _ in 0..TICK_RATE * 3 {
            step(&mut world);
        }
        set_hatches(&mut world, open);
        let suspect = Some(at(world.spawn.on, ROOF, 0.0, 3.0));
        let news = world.tick;
        for mind in world.entities.minds.values_mut() {
            *mind = Mind { mood: Mood::Searching, suspect, news, ..Default::default() };
        }
        let mut times = vec![f32::INFINITY; 60 * 40];
        for _ in 0..9 {
            let mut world = world.clone();
            for time in &mut times {
                let begin = std::time::Instant::now();
                step(&mut world);
                *time = time.min(begin.elapsed().as_secs_f32() * 1000.0);
            }
        }
        let mean = times.iter().sum::<f32>() / times.len() as f32;
        times.sort_by(f32::total_cmp);
        let (slow, last) = (times[times.len() * 99 / 100], times[times.len() - 1]);
        let count = world.entities.minds.len();
        println!("{count}, {name}: {mean:.3} ms, 1 of 100 {slow:.3} ms, slowest {last:.3} ms");
    }
}

#[test]
fn enemies_follow_players_from_the_platform_onto_the_roof() {
    let (mut world, ship, platform) = docked();
    let player = PlayerId(1);
    world.join(player);
    let me = world.player(player).unwrap();
    world.entities.places[me] = at(platform, 0, -7.0, 0.0);
    let post = at(platform, 0, 0.0, 0.0);
    let guard = world.add_guard(creatures::human(), platform, [post.point(); 2], Item::Pistol);
    world.entities.bodies[guard].facing = std::f32::consts::PI;
    let healthy = world.entities.parts[me].clone();
    let ramp = position(&world, at(ship, 1, 7.8, 2.5));
    let ramp = world.entities.frames[platform].to_local(ramp).truncate();
    let mut way = vec![
        at(platform, 0, ramp.x, ramp.y),
        at(ship, 1, 7.8, 1.5),
        at(ship, ROOF, 7.8, -7.5),
        at(ship, ROOF, 4.0, -7.0),
        at(ship, ROOF, 0.0, 5.0),
    ]
    .into_iter()
    .peekable();
    let mut noticed = false;
    for _ in 0..TICK_RATE * 60 {
        world.entities.parts[me] = healthy.clone();
        noticed |= world.entities.minds[guard].mood != Mood::Calm;
        let here = world.entities.places[me];
        let mut input = PlayerInput::default();
        if noticed && let Some(goal) = way.peek() {
            let frames = &world.entities.frames;
            let to = frames[here.on].to_local(position(&world, *goal)).truncate() - here.pos;
            input.movement = to.normalize_or_zero();
            input.aim = to.to_angle();
            if to.length() < 0.2 {
                way.next();
            }
        }
        world.step(&BTreeMap::from([(player, input)]));
        let (place, mind) = (world.entities.places[guard], &world.entities.minds[guard]);
        assert!(!world.entities.bodies[guard].is_lost());
        if way.peek().is_none() && place.deck == ROOF {
            return assert_eq!(place.on, ship);
        }
        if world.tick % 60 == 0 {
            println!("{here:?} {place:?} {:?} {:?} {}", mind.mood, mind.suspect, mind.tries);
        }
    }
    panic!("it is at {:?}", world.entities.places[guard]);
}

/// Everything turned and slowly moving on, or not.
fn turn(world: &mut World, on: [Entity; 2], angle: f32) {
    world.entities.columns = Store::default();
    world.entities.obstacles = Store::default();
    let by = Frame { heading: angle, ..Frame::default() };
    for on in on {
        let frame = &mut world.entities.frames[on];
        (frame.pos, frame.heading) = (by.to_world(frame.pos), frame.heading + angle);
    }
    let along = by.turn_to_world(vec2(0.0, 0.05)).extend(0.0);
    world.entities.frames[on[0]].vel = along;
}

/// A guard on the platform, and a player on the roof who can't be hurt.
struct Raid {
    world: World,
    ship: Entity,
    platform: Entity,
    guard: Entity,
    me: Entity,
    healthy: Parts,
    post: Vec2,
    shots: usize,
}

const ME: PlayerId = PlayerId(1);

impl Raid {
    fn new(plan: BodyPlan, angle: Option<f32>, open: bool) -> Self {
        let (mut world, ship, platform) = docked();
        set_hatches(&mut world, open);
        if let Some(angle) = angle {
            turn(&mut world, [ship, platform], angle);
        }
        world.join(ME);
        let me = world.player(ME).unwrap();
        // Close enough for its eyes.
        let post = vec2(if plan.senses.sight < 12.0 { -6.0 } else { -1.0 }, 0.0);
        let guard =
            world.add_guard(plan, platform, [NavPoint { deck: 0, pos: post }; 2], Item::Rifle);
        world.entities.bodies[guard].facing = std::f32::consts::PI;
        let healthy = world.entities.parts[me].clone();
        Self { world, ship, platform, guard, me, healthy, post, shots: 0 }
    }

    /// Runs until something is true, and returns the seconds. The game is saved and loaded all the time.
    fn until(&mut self, what: &str, within: f32, is: impl Fn(&Self) -> bool) -> f32 {
        let start = self.world.tick;
        while !is(self) {
            if let Some(parts) = self.world.entities.parts.get_mut(self.me) {
                *parts = self.healthy.clone();
            }
            let events = self.world.step(&BTreeMap::new());
            let mine = |event: &&Event| matches!(event, Event::Shot { shooter, .. } if *shooter == self.guard);
            self.shots += events.iter().filter(mine).count();
            if self.world.tick.is_multiple_of(50) {
                let saved = serde_json::to_string(&self.world).unwrap();
                self.world = serde_json::from_str(&saved).unwrap();
            }
            assert!(!self.world.entities.bodies[self.guard].is_lost());
            let time = (self.world.tick - start) as f32 * DT;
            let (place, mind) = (self.place(), self.mind());
            assert!(time < within, "{what}: not after {within} s, {place:?} {mind:?}");
        }
        (self.world.tick - start) as f32 * DT
    }

    fn mind(&self) -> &Mind {
        &self.world.entities.minds[self.guard]
    }

    fn place(&self) -> Place {
        self.world.entities.places[self.guard]
    }

    fn sees(&self) -> bool {
        self.world.sees(self.guard, self.me).is_some()
    }

    fn stand(&mut self, deck: usize, x: f32, y: f32) {
        self.world.entities.places[self.me] = at(self.ship, deck, x, y);
    }

    fn is_home(&self) -> bool {
        let place = self.place();
        place.on == self.platform
            && place.pos.distance(self.post) < 0.3
            && self.mind().mood == Mood::Calm
    }
}

fn raiders() -> [(BodyPlan, Option<f32>); 3] {
    [(creatures::human(), None), (creatures::human(), Some(0.8)), (creatures::spider(), None)]
}

#[test]
fn enemies_fight_people_on_the_roof_and_come_up_if_they_can() {
    for (plan, angle) in raiders() {
        let mut raid = Raid::new(plan, angle, true);
        raid.stand(ROOF, 6.3, 0.0);
        let me = raid.me;
        let noticed = raid.until("notices", 5.0, |raid| raid.mind().mood == Mood::Fighting(me));
        raid.until("shoots", 5.0, |raid| raid.shots > 3);
        assert_eq!(raid.place().on, raid.platform);
        // Behind the curve.
        raid.stand(ROOF, 0.0, 0.0);
        assert!(!raid.sees());
        let shots = raid.shots;
        let up = raid.until("comes up", 60.0, |raid| raid.place().deck == ROOF);
        // Bullets that were on their way.
        assert!(raid.shots < shots + 8, "{} shots at nobody", raid.shots - shots);
        let shots = raid.shots;
        raid.until("fights up there", 60.0, |raid| {
            raid.mind().mood == Mood::Fighting(me) && raid.shots > shots + 3
        });
        assert_eq!((raid.place().on, raid.place().deck), (raid.ship, ROOF));
        raid.world.leave(ME);
        let home = raid.until("walks home", 180.0, |raid| raid.is_home());
        println!("notices after {noticed:.1} s, up after {up:.1} s, home after {home:.1} s");
    }
}

#[test]
fn enemies_who_cannot_get_onto_the_roof_shoot_only_when_they_see_someone() {
    for (plan, angle) in raiders() {
        let mut raid = Raid::new(plan, angle, false);
        raid.stand(ROOF, 6.3, 0.0);
        raid.until("shoots", 8.0, |raid| raid.shots > 3);
        raid.stand(ROOF, 0.0, 0.0);
        raid.until("loses them", 20.0, |raid| matches!(raid.mind().mood, Mood::Searching));
        let shots = raid.shots;
        // While searching, it stays where it can see the roof, and finds them when they come back.
        raid.until("watches", 60.0, |raid| raid.mind().tries >= 2 && raid.mind().arrived.is_some());
        assert!(raid.mind().watched.is_some());
        raid.stand(ROOF, 6.3, 0.0);
        raid.until("sees them again", 8.0, |raid| matches!(raid.mind().mood, Mood::Fighting(_)));
        assert!(raid.shots <= shots + 8);
        raid.stand(ROOF, 0.0, 0.0);
        raid.until("goes home", 180.0, |raid| raid.is_home());
    }
}

/// Wherever that is along the edge, they find a place from where they would really see someone.
#[test]
fn enemies_go_where_they_see_the_edge_of_the_roof() {
    for (plan, angle) in raiders() {
        for y in [-8.0, -4.0, 0.0, 3.0] {
            let mut raid = Raid::new(plan.clone(), angle, false);
            let suspect = at(raid.ship, ROOF, 6.0, y);
            raid.stand(1, 0.0, 0.0);
            // Far away, looking the other way.
            raid.world.entities.places[raid.guard] = at(raid.platform, 0, 4.0, 8.0);
            raid.world.entities.bodies[raid.guard].facing = 0.0;
            let news = raid.world.tick;
            let mind = &mut raid.world.entities.minds[raid.guard];
            *mind =
                Mind { mood: Mood::Searching, suspect: Some(suspect), news, ..Default::default() };
            raid.until("gets there", 40.0, |raid| raid.mind().arrived.is_some());
            raid.world.entities.places[raid.me] = suspect;
            raid.until("sees them", 4.0, |raid| matches!(raid.mind().mood, Mood::Fighting(_)));
        }
    }
}

/// Prints how dangerous it is to leave the ship: how far away a guard on the platform notices someone, and how long they live.
#[test]
#[ignore = "prints how dangerous the outside is"]
fn how_dangerous_the_roof_is() {
    println!("the player stands / walks along; seconds until noticed, and from then on until dead");
    for (name, on_roof, back) in [
        ("at the edge", true, 0.4),
        ("1 m from it", true, 1.0),
        ("2 m from it", true, 2.0),
        ("4 m from it", true, 4.0),
        ("on the platform", false, 0.0),
    ] {
        for far in [4.0, 7.0, 10.0, 13.0, 16.0] {
            let mut line = String::new();
            for walks in [false, true] {
                let mut results = Vec::new();
                for seed in 0..9 {
                    let mut raid = Raid::new(creatures::human(), None, false);
                    raid.world.seed = seed * 77;
                    let mine = match on_roof {
                        true => at(raid.ship, ROOF, 7.0 - back, 0.0),
                        // Nothing is in the way there.
                        false => at(raid.platform, 0, -8.0, -4.0),
                    };
                    let theirs = position(&raid.world, mine);
                    let start = raid.world.entities.frames[raid.platform].to_local(theirs);
                    raid.world.entities.places[raid.me] = mine;
                    let post = at(raid.platform, 0, start.x + far, start.y);
                    raid.world.entities.places[raid.guard] = post;
                    raid.world.entities.npcs[raid.guard].patrol = [post; 2];
                    let (mut noticed, mut dead) = (None, None);
                    for tick in 0..60 * 30 {
                        let along = if tick / 60 % 2 == 0 { 1.0 } else { -1.0 };
                        let movement = if walks { vec2(0.0, along) } else { Vec2::ZERO };
                        let input = PlayerInput { movement, ..Default::default() };
                        raid.world.step(&BTreeMap::from([(ME, input)]));
                        let time = tick as f32 * DT;
                        if matches!(raid.mind().mood, Mood::Fighting(_)) {
                            noticed = noticed.or(Some(time));
                        }
                        if !raid.world.alive(raid.me) {
                            dead = Some(time);
                            break;
                        }
                    }
                    let lived = noticed.map(|at| dead.map_or(f32::INFINITY, |dead| dead - at));
                    results
                        .push((noticed.unwrap_or(f32::INFINITY), lived.unwrap_or(f32::INFINITY)));
                }
                let middle = |of: fn(&(f32, f32)) -> f32| {
                    let mut all: Vec<f32> = results.iter().map(of).collect();
                    all.sort_by(f32::total_cmp);
                    all[all.len() / 2]
                };
                line += &format!("  {:.1} {:.1}  /", middle(|r| r.0), middle(|r| r.1));
            }
            println!("{name}, guard {far} m away:{line}");
        }
    }
}
