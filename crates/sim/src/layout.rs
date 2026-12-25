use glam::{Vec2, vec2};
use serde::{Deserialize, Serialize};

use crate::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlockKind {
    Wall,
    /// Blocks bodies and shots, but not sight.
    Window,
    /// Low clutter: blocks bodies only.
    Furniture,
}

impl BlockKind {
    pub fn blocks_sight(self) -> bool {
        self == Self::Wall
    }

    pub fn blocks_shots(self) -> bool {
        self != Self::Furniture
    }
}

/// A solid piece of the ship. All of them block movement.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub rect: Rect,
    pub kind: BlockKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StationKind {
    Helm,
}

/// Something crew can use with the interact key.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Station {
    pub kind: StationKind,
    pub pos: Vec2,
}

/// The inside of the ship, in ship-local space (+Y is the bow).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShipLayout {
    pub hull: Rect,
    pub blocks: Vec<Block>,
    pub stations: Vec<Station>,
}

const WALL_THICKNESS: f32 = 0.3;

enum Gap {
    Door(f32, f32),
    Window(f32, f32),
}
use Gap::{Door, Window};

impl ShipLayout {
    /// Bridge at the bow, cabin and hall amidships, engine room at the stern.
    pub fn demo() -> Self {
        let mut ship = Self {
            hull: Rect::new(vec2(-6.0, -10.0), vec2(6.0, 10.0)),
            blocks: Vec::new(),
            stations: vec![Station { kind: StationKind::Helm, pos: vec2(0.0, 8.2) }],
        };
        // Hull. Gap positions are absolute coordinates along the wall.
        ship.wall_x(10.0, -6.0, 6.0, &[Window(-4.5, 4.5)]);
        ship.wall_x(-10.0, -6.0, 6.0, &[]);
        ship.wall_y(-6.0, -10.0, 10.0, &[Window(-1.5, 2.5), Window(6.5, 8.5)]);
        ship.wall_y(6.0, -10.0, 10.0, &[Window(-8.0, -6.0), Window(-1.5, 3.0), Window(6.5, 8.5)]);
        // Interior.
        ship.wall_x(5.0, -6.0, 6.0, &[Door(1.0, 2.8)]);
        ship.wall_x(-4.0, -6.0, 6.0, &[Door(2.0, 3.8)]);
        ship.wall_y(-1.0, -4.0, 5.0, &[Door(-0.5, 1.3)]);

        ship.furniture(vec2(-1.2, 8.4), vec2(1.2, 9.2)); // helm console
        ship.furniture(vec2(-5.6, -3.6), vec2(-4.4, -1.6)); // bunk
        ship.furniture(vec2(-5.6, 2.8), vec2(-4.4, 4.7)); // bunk
        ship.furniture(vec2(4.6, 3.6), vec2(5.6, 4.6)); // crate
        ship.furniture(vec2(-3.5, -8.4), vec2(0.5, -6.2)); // engine
        ship
    }

    fn furniture(&mut self, a: Vec2, b: Vec2) {
        self.blocks.push(Block { rect: Rect::new(a, b), kind: BlockKind::Furniture });
    }

    /// Wall running along X at the given `y`. `gaps` must be in increasing order.
    fn wall_x(&mut self, y: f32, from: f32, to: f32, gaps: &[Gap]) {
        self.wall(from, to, gaps, |along, side| vec2(along, y + side));
    }

    /// Wall running along Y at the given `x`. `gaps` must be in increasing order.
    fn wall_y(&mut self, x: f32, from: f32, to: f32, gaps: &[Gap]) {
        self.wall(from, to, gaps, |along, side| vec2(x + side, along));
    }

    fn wall(&mut self, from: f32, to: f32, gaps: &[Gap], at: impl Fn(f32, f32) -> Vec2) {
        let half = WALL_THICKNESS * 0.5;
        let mut add = |a: f32, b: f32, kind| {
            let rect = Rect::new(at(a, -half), at(b, half));
            self.blocks.push(Block { rect, kind });
        };
        // Overshoot the ends so corners are closed.
        let mut cursor = from - half;
        for gap in gaps {
            let (start, end) = match *gap {
                Door(a, b) => (a, b),
                Window(a, b) => {
                    add(a, b, BlockKind::Window);
                    (a, b)
                }
            };
            add(cursor, start, BlockKind::Wall);
            cursor = end;
        }
        add(cursor, to + half, BlockKind::Wall);
    }

    /// Distance to the first block matching `stops`, or `max`.
    pub fn raycast(
        &self,
        origin: Vec2,
        dir: Vec2,
        max: f32,
        stops: impl Fn(BlockKind) -> bool,
    ) -> f32 {
        self.blocks
            .iter()
            .filter(|b| stops(b.kind))
            .filter_map(|b| b.rect.raycast(origin, dir))
            .fold(max, f32::min)
    }

    /// Resolves a circle against every block.
    pub fn collide(&self, mut pos: Vec2, radius: f32) -> Vec2 {
        // Repeated so that being pushed out of one block into another settles.
        for _ in 0..3 {
            for block in &self.blocks {
                pos = block.rect.push_out(pos, radius);
            }
        }
        pos
    }
}
