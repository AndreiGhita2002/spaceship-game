//! How long ships take to make. `cargo test -p sim --test timing -- --ignored --nocapture`

use std::{collections::BTreeMap, time::Instant};

use glam::vec2;
use sim::*;

/// In milliseconds, the fastest of some tries.
fn time<T>(what: impl Fn() -> T) -> f32 {
    let try_it = || {
        let start = Instant::now();
        std::hint::black_box(what());
        start.elapsed().as_secs_f32() * 1000.0
    };
    (0..15).map(|_| try_it()).fold(f32::INFINITY, f32::min)
}

#[test]
#[ignore = "only prints"]
fn how_long_ships_take() {
    let mut ships = vec![("the first ship".to_string(), None, Layout::demo())];
    let name = "the freighter";
    {
        let plan = Floorplan::demo();
        let layout = plan.build(1).unwrap();
        ships.push((name.to_string(), Some(plan.clone()), layout));
        let mut plan = plan;
        // One with a lot on it.
        let parts = |seed: &u64| {
            let mut plan = plan.clone();
            plan.suggest_roof(*seed);
            plan.roof.parts.len() * 4 + plan.roof.items.len()
        };
        let seed = (0..60).max_by_key(parts).unwrap();
        plan.suggest_roof(seed);
        let layout = plan.build(1).unwrap();
        ships.push((format!("{name} with a full roof"), Some(plan), layout));
    }
    for (name, plan, layout) in ships {
        let whole = Structure::new(layout.clone());
        println!(
            "{name}: {} polygons, build {:.2} ms, structure {:.2} ms, only the roof {:.2} ms",
            whole.nav.polygons.len(),
            plan.map_or(0.0, |plan| time(|| plan.build(1).unwrap())),
            time(|| Structure::new(layout.clone())),
            time(|| whole.with_roof(layout.roof.clone())),
        );
    }
}

/// Everyone in the maze looks for the player, and some of them fight.
#[test]
#[ignore = "only prints"]
fn how_long_ticks_take() {
    const P1: PlayerId = PlayerId(1);
    let places = [
        ("at the helm", None),
        ("on the platform", Some((false, 0, vec2(-3.0, 3.0)))),
        ("in the maze", Some((false, 0, vec2(-4.75, -20.0)))),
        ("on the roof", Some((true, Layout::ROOF, vec2(3.0, 0.0)))),
    ];
    for (name, place) in places {
        for shoots in [false, true] {
            let mut world = World::demo(3);
            world.join(P1);
            let me = world.player(P1).unwrap();
            let platform = world.surfaces().next().unwrap();
            if let Some((aboard, deck, pos)) = place {
                let on = if aboard { world.spawn.on } else { platform };
                world.entities.places[me] = Place { on, deck, pos };
            }
            let input = PlayerInput { slot: Some(2), fire: shoots, aim: 2.0, ..Default::default() };
            let inputs = BTreeMap::from([(P1, input)]);
            let mut times = Vec::new();
            for tick in 0..900 {
                // Nobody dies, and all of them are awake.
                let part = world.entities.anatomies[me].clone();
                world.entities.parts.insert(me, Parts::whole(&part));
                if tick % 120 == 0 {
                    let suspect = Some(world.entities.places[me]);
                    let news = world.tick;
                    for mind in world.entities.minds.values_mut() {
                        *mind = Mind { mood: Mood::Searching, suspect, news, ..Mind::default() };
                    }
                }
                let start = Instant::now();
                world.step(&inputs);
                times.push(start.elapsed().as_secs_f32() * 1e6);
            }
            times.sort_by(f32::total_cmp);
            let mean = times.iter().sum::<f32>() / times.len() as f32;
            println!(
                "{name}, {}: {mean:.0} us on average, {:.0} us median, {:.0} us for the slowest 1%",
                if shoots { "shooting" } else { "still" },
                times[450],
                times[891]
            );
        }
    }
}
