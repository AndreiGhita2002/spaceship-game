//! How long ships take to make. `cargo test -p sim --test timing -- --ignored --nocapture`

use std::time::Instant;

use sim::{Floorplan, Layout, Structure};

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
