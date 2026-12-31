//! What is in a sector, made from its `SectorNode` by the rules of its biome. This only plans, and
//! changes nothing in the world.

use glam::{Vec2, vec2};

use crate::{Obstacle, Rect, Rng, SectorNode, biomes::Sketch};

/// Ships arrive at the origin, facing +Y, this far from the edge behind them.
pub(crate) const ENTRANCE: f32 = 60.0;
/// How long and wide the area of an exit is. Ships have to fit in, turned any way.
const EXIT_SIZE: f32 = 50.0;
/// From the edge of the sector to the middle of an exit.
const EXIT_INSET: f32 = 35.0;

// What random numbers are for, see `Rng::of` and `sector.rs`.
const SLOTS: u64 = 2;
const OBSTACLES: u64 = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct SectorPlan {
    pub bounds: Rect,
    /// In the order of `SectorNode::exits`.
    pub exits: Vec<Exit>,
    pub obstacles: Vec<Obstacle>,
}

/// Ships leave the sector here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Exit {
    pub to: SectorNode,
    pub area: Rect,
}

impl SectorNode {
    pub fn plan(self) -> SectorPlan {
        let bounds = self.biome.bounds();
        let exits = self.place_exits(bounds);
        let rules = self.biome.rules();
        let mut sketch = Sketch::new(self, bounds, &exits, Rng::of(self.seed, OBSTACLES));
        (rules.fill)(&mut sketch);
        let obstacles = sketch.finish(rules.edge);
        SectorPlan { bounds, exits, obstacles }
    }

    /// Before everything else, so that there is always room for them.
    pub(crate) fn place_exits(self, bounds: Rect) -> Vec<Exit> {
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
    use crate::Biome;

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

    #[test]
    fn ships_can_fly_straight_to_every_exit() {
        // In Maintenance Access the way is crooked, see `passages.rs`.
        for node in nodes().filter(|node| node.biome != Biome::MaintenanceAccess) {
            let plan = node.plan();
            for exit in &plan.exits {
                let goal = exit.area.center();
                for step in 0..=200 {
                    let at = goal * (step as f32 / 200.0);
                    for obstacle in &plan.obstacles {
                        let room = obstacle.shape.distance(at);
                        assert!(room > 23.0, "{node:?}: {room} at {at}");
                    }
                }
            }
        }
    }

    #[test]
    fn maintenance_access_is_closed_and_has_obstacles_on_the_flight_plane() {
        for node in nodes().filter(|node| node.biome == Biome::MaintenanceAccess) {
            let SectorPlan { bounds, obstacles, .. } = node.plan();
            assert!((50..600).contains(&obstacles.len()), "{}", obstacles.len());
            assert!(obstacles.iter().all(|o| o.bottom < -5.0 && o.top > 2.5));
            for i in 0..90 {
                let dir = Vec2::from_angle((i as f32 * 4.0).to_radians());
                let hits = obstacles.iter().filter_map(|o| o.shape.raycast(Vec2::ZERO, dir));
                let distance = hits.fold(f32::INFINITY, f32::min);
                assert!(bounds.grow(1.0).contains(dir * distance), "a hole at {}°", i * 4);
                for further in [10.0, 200.0, 550.0] {
                    let at = dir * (distance.max(bounds.size().length()) + further);
                    let at = at.clamp(bounds.min - further, bounds.max + further);
                    assert!(obstacles.iter().any(|o| o.shape.distance(at) <= 0.0), "{at}");
                }
            }
        }
    }
}
