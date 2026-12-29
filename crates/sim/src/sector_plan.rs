//! What is in a sector, made from its `SectorNode`. This only plans, and changes nothing in the world.

use glam::{Vec2, vec2};

use crate::{Biome, Obstacle, Rect, Rng, SectorNode, Slat};

/// Ships arrive at the origin, facing +Y, this far from the edge behind them.
const ENTRANCE: f32 = 60.0;
/// How long and wide the area of an exit is. Ships have to fit in, turned any way.
const EXIT_SIZE: f32 = 50.0;
/// From the edge of the sector to the middle of an exit.
const EXIT_INSET: f32 = 35.0;
/// Nothing is this close to the straight line from the entrance to an exit, so ships fit through.
const ROUTE: f32 = 24.0;
/// Nor this close to the entrance, or to the middle of an exit.
const CLEARING: f32 = 45.0;
/// Between obstacles, so that ships fit through there too.
const GAP: f32 = 30.0;
const EDGE_WALL: f32 = 20.0;
/// Per second squared.
const EDGE_PULL: f32 = 0.5;
/// In metres per second squared. More than any engine.
const MAX_EDGE_PULL: f32 = 30.0;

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

    /// How ships accelerate back into sectors without walls. It gets stronger further out, until
    /// engines can't keep up.
    pub(crate) fn pull(self, pos: Vec2) -> Vec2 {
        if !matches!(self, Self::Debug | Self::Outside) {
            return Vec2::ZERO;
        }
        let Rect { min, max } = self.bounds();
        ((pos.clamp(min, max) - pos) * EDGE_PULL).clamp_length_max(MAX_EDGE_PULL)
    }
}

impl SectorNode {
    pub fn plan(self) -> SectorPlan {
        let bounds = self.biome.bounds();
        let exits = self.place_exits(bounds);
        let obstacles = match self.biome {
            Biome::MaintenanceAccess => self.maintenance(bounds, &exits),
            _ => Vec::new(),
        };
        SectorPlan { bounds, exits, obstacles }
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

    /// Placeholder: walls all around, and boxes wherever they leave the way to all exits free.
    fn maintenance(self, bounds: Rect, exits: &[Exit]) -> Vec<Obstacle> {
        const TRIES: usize = 120;
        let mut rng = Rng::of(self.seed, OBSTACLES);
        let mut boxes: Vec<Rect> = Vec::new();
        for _ in 0..TRIES {
            let half = vec2(rng.range(8.0, 45.0), rng.range(8.0, 45.0));
            let size = bounds.size();
            let middle = bounds.min + size * vec2(rng.unit(), rng.unit());
            let new = Rect { min: middle - half, max: middle + half };
            let inside = bounds.contains(new.min - GAP) && bounds.contains(new.max + GAP);
            let apart = boxes.iter().all(|other| !overlap(new.grow(GAP), *other));
            if inside && apart && exits.iter().all(|exit| leaves_way(new, exit.area.center())) {
                boxes.push(new);
            }
        }
        let walls = edge_walls(bounds).into_iter();
        walls
            .chain(boxes)
            .map(|rect| {
                // Not all the same, and low enough for the camera to look over them.
                let top = rng.range(3.0, 6.0);
                Obstacle { shape: Slat::from(rect), bottom: -60.0, top }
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

/// Just outside of the bounds.
fn edge_walls(Rect { min, max }: Rect) -> [Rect; 4] {
    let (low, high) = (min - EDGE_WALL, max + EDGE_WALL);
    [
        Rect::new(low, vec2(high.x, min.y)),
        Rect::new(vec2(low.x, max.y), high),
        Rect::new(vec2(low.x, min.y), vec2(min.x, max.y)),
        Rect::new(vec2(max.x, min.y), vec2(high.x, max.y)),
    ]
}

fn overlap(a: Rect, b: Rect) -> bool {
    a.min.cmplt(b.max).all() && b.min.cmplt(a.max).all()
}

/// Can ships still fly straight from the entrance to an exit?
fn leaves_way(obstacle: Rect, exit: Vec2) -> bool {
    let shape = Slat::from(obstacle);
    if shape.distance(Vec2::ZERO) < CLEARING || shape.distance(exit) < CLEARING {
        return false;
    }
    let (dir, length) = exit.normalize_and_length();
    !shape.grow(ROUTE).raycast(Vec2::ZERO, dir).is_some_and(|distance| distance < length)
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

    #[test]
    fn ships_can_fly_to_every_exit() {
        for node in nodes() {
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
            assert!((10..80).contains(&obstacles.len()), "{}", obstacles.len());
            assert!(obstacles.iter().all(|o| o.bottom < -5.0 && o.top > 2.5));
            for i in 0..90 {
                let dir = Vec2::from_angle((i as f32 * 4.0).to_radians());
                let hits = obstacles.iter().filter_map(|o| o.shape.raycast(Vec2::ZERO, dir));
                let distance = hits.fold(f32::INFINITY, f32::min);
                assert!(bounds.grow(1.0).contains(dir * distance), "a hole at {}°", i * 4);
            }
        }
    }
}
