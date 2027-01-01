//! Ships can have any size.

use std::time::Instant;

use engine::net::Simulation;
use glam::{Vec2, vec2};
use sim::{
    Choice, Corner, DeckPlan, Floorplan, Mount, Opening, OpeningKind, RoomKind, RoomPlan, World,
};

/// A hall from the stern to the bow, with rooms on both sides.
fn ship(rooms_along: usize, rooms_across: usize, decks: usize) -> Floorplan {
    const ROOM: f32 = 6.0;
    let square = |a: Vec2, b: Vec2| {
        let corner = |x, y| Corner { at: vec2(x, y), bend: 0.0 };
        vec![corner(a.x, a.y), corner(b.x, a.y), corner(b.x, b.y), corner(a.x, b.y)]
    };
    let size = vec2(2.0 + rooms_across as f32 * ROOM, rooms_along as f32 * ROOM * 0.5);
    let kinds = [RoomKind::Cargo, RoomKind::Quarters, RoomKind::Medbay, RoomKind::Engineering];
    let mut deck = DeckPlan::default();
    for along in 0..rooms_along {
        for across in 0..rooms_across {
            for side in [-1.0, 1.0] {
                let low = -size.y + along as f32 * ROOM;
                let x = [2.0 + across as f32 * ROOM, 2.0 + (across + 1) as f32 * ROOM];
                let x = x.map(|x| x * side);
                let outline = square(vec2(x[0].min(x[1]), low), vec2(x[0].max(x[1]), low + ROOM));
                let kind = kinds[(along + across) % kinds.len()];
                let can_be = vec![Choice { kind, weight: 1.0 }];
                deck.rooms.push(RoomPlan {
                    outline,
                    can_be,
                    finish: None,
                    floor: None,
                    handmade: false,
                });
                let at = vec2((2.0 + across as f32 * ROOM) * side, low + ROOM * 0.5);
                deck.openings.push(Opening { kind: OpeningKind::Door, at, width: 1.8 });
            }
        }
    }
    deck.mounts.push(Mount { kind: sim::MachineKind::Engine, at: vec2(0.0, -size.y) });
    let middle = vec2(0.0, 0.0);
    Floorplan {
        outline: square(-size, size),
        stairs: (0..decks - 1)
            .map(|d| sim::Stairs::ladder(d, middle + Vec2::Y * d as f32 * 6.0, Vec2::Y))
            .collect(),
        decks: vec![deck; decks],
        ..Floorplan::default()
    }
}

#[test]
fn ships_can_have_any_size() {
    for (along, across, decks) in [(4, 1, 1), (10, 2, 2), (34, 3, 3)] {
        let start = Instant::now();
        let layout = ship(along, across, decks).build(1).unwrap();
        let built = start.elapsed();
        let segments = layout.segments().count();
        let mut world = World::with_ship(1, layout);
        world.join(sim::PlayerId(0));
        let start = Instant::now();
        (0..30).for_each(|_| _ = world.step(&Default::default()));
        let tick = start.elapsed() / 30;
        println!("{segments} segments: built in {built:?}, {tick:?} for each tick");

        // Walls with large numbers can be destroyed, too, and then people walk through them.
        let on = world.spawn.on;
        let structure = world.entities.structures[on].clone();
        let walls = structure.layout.segments().enumerate();
        let inner = walls.filter(|(_, (_, s))| !s.hull && s.kind == sim::BlockKind::Wall);
        let (number, (deck, segment)) = inner.last().unwrap();
        let middle = segment.middle().extend(sim::Layout::deck_z(deck));
        let floor = |world: &World| structure.nav.floor_at(middle, 0.1, &world.gates(on)).is_some();
        assert!(!floor(&world));
        world.entities.walls[on].0[number] = 0;
        assert!(floor(&world), "{number}");
    }
}

/// `SHIP=file cargo test -p sim --test huge -- --ignored` saves one to look at.
#[test]
#[ignore = "only makes a file"]
fn save_a_huge_ship() {
    std::fs::write(std::env::var("SHIP").unwrap(), ship(34, 3, 3).to_file()).unwrap();
}
