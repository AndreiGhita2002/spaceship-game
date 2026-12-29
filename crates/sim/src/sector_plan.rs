//! What is in a sector, made from its `SectorNode`. This only plans, and changes nothing in the world.

use glam::{Vec2, vec2};

use crate::{Biome, Rect, Rng, SectorNode};

/// Ships arrive at the origin, facing +Y, this far from the edge behind them.
const ENTRANCE: f32 = 60.0;
/// How long and wide the area of an exit is. Ships have to fit in, turned any way.
const EXIT_SIZE: f32 = 50.0;
/// From the edge of the sector to the middle of an exit.
const EXIT_INSET: f32 = 35.0;

// What random numbers are for, see `Rng::of` and `sector.rs`.
const SLOTS: u64 = 2;

#[derive(Clone, Debug, PartialEq)]
pub struct SectorPlan {
    pub bounds: Rect,
    /// In the order of `SectorNode::exits`.
    pub exits: Vec<Exit>,
}

/// Ships leave the sector here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Exit {
    pub to: SectorNode,
    pub area: Rect,
}

impl Biome {
    /// How wide and long its sectors are, in metres.
    fn size(self) -> Vec2 {
        match self {
            Self::Debug => vec2(300.0, 300.0),
            Self::MaintenanceAccess => vec2(600.0, 600.0),
            _ => vec2(800.0, 800.0),
        }
    }

    pub fn bounds(self) -> Rect {
        let size = self.size();
        let min = vec2(-size.x * 0.5, -ENTRANCE);
        Rect { min, max: min + size }
    }
}

impl SectorNode {
    pub fn plan(self) -> SectorPlan {
        let bounds = self.biome.bounds();
        SectorPlan { bounds, exits: self.place_exits(bounds) }
    }

    /// Before everything else, so that there is always room for them.
    fn place_exits(self, bounds: Rect) -> Vec<Exit> {
        let mut slots = exit_slots(bounds).to_vec();
        let mut rng = Rng::of(self.seed, SLOTS);
        let exits = self.exits().into_iter();
        exits
            .map(|to| {
                let middle = slots.swap_remove(rng.below(slots.len() as u32) as usize);
                let area = Rect::new(middle, middle).grow(EXIT_SIZE * 0.5);
                Exit { to, area }
            })
            .collect()
    }
}

/// Where exits can be: along the far edge and both sides, but not close to the entrance. There must
/// be at least as many as any biome has exits.
fn exit_slots(bounds: Rect) -> [Vec2; 7] {
    let size = bounds.size();
    let far = |x: f32| vec2(x * size.x, bounds.max.y - EXIT_INSET);
    let left = |y: f32| vec2(bounds.min.x + EXIT_INSET, bounds.min.y + y * size.y);
    let right = |y: f32| vec2(bounds.max.x - EXIT_INSET, bounds.min.y + y * size.y);
    [far(-0.3), far(0.0), far(0.3), left(0.35), left(0.6), right(0.35), right(0.6)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nodes() -> impl Iterator<Item = SectorNode> {
        let biomes = [Biome::Debug, Biome::Outside, Biome::MaintenanceAccess].into_iter();
        biomes.flat_map(|biome| (0..400).map(move |seed| SectorNode { seed, biome, depth: 2 }))
    }

    #[test]
    fn all_exits_get_a_place_away_from_the_entrance_and_each_other() {
        for node in nodes() {
            let plan = node.plan();
            assert_eq!(plan, node.plan(), "always the same");
            assert!(plan.exits.iter().map(|exit| exit.to).eq(node.exits()));
            for (i, exit) in plan.exits.iter().enumerate() {
                let Rect { min, max } = exit.area;
                assert!(plan.bounds.contains(min) && plan.bounds.contains(max), "{node:?}");
                assert!(exit.area.center().length() > 100.0, "{node:?}");
                for other in &plan.exits[..i] {
                    let apart = exit.area.center().distance(other.area.center());
                    assert!(apart > EXIT_SIZE * 1.2, "{node:?}: {apart}");
                }
            }
        }
    }

    #[test]
    fn exits_can_be_anywhere_that_there_is_a_slot() {
        let slots = exit_slots(Biome::MaintenanceAccess.bounds());
        let mut used = [0; 7];
        for node in nodes().filter(|node| node.biome == Biome::MaintenanceAccess) {
            for exit in node.plan().exits {
                let slot = slots.iter().position(|s| s.distance(exit.area.center()) < 0.1);
                used[slot.unwrap()] += 1;
            }
        }
        assert!(used.iter().all(|times| *times > 50), "{used:?}");
    }
}
