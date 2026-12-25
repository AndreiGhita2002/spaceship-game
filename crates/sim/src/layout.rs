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
    /// Around stairwells: blocks bodies only.
    Railing,
}

impl BlockKind {
    pub fn blocks_sight(self) -> bool {
        self == Self::Wall
    }

    pub fn blocks_shots(self) -> bool {
        matches!(self, Self::Wall | Self::Window)
    }
}

/// A solid piece of the ship. All of them block movement.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub rect: Rect,
    pub kind: BlockKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum StationKind {
    Helm,
    Radar,
}

/// Something crew can use with the interact key.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Station {
    pub kind: StationKind,
    pub pos: Vec2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DisplayKind {
    /// Speed, heading and flight mode.
    Telemetry,
    /// The ship and its damage.
    ShipMap,
    /// What the radar has found around the ship.
    EnvironmentMap,
}

/// A screen set into the floor. It can be walked on, which blocks the view of it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Display {
    pub kind: DisplayKind,
    pub rect: Rect,
}

/// One floor of the ship.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Deck {
    pub blocks: Vec<Block>,
    pub stations: Vec<Station>,
    pub displays: Vec<Display>,
    /// Ceiling lights.
    pub lights: Vec<Vec2>,
}

/// A sloped walkway between a deck and the one below it. It covers the same area on both, and is
/// a hole in the upper deck's floor.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stairs {
    pub upper_deck: usize,
    pub rect: Rect,
    /// Unit vector pointing downstairs, along X or Y.
    pub down: Vec2,
}

impl Stairs {
    /// 0 at the top of the stairs, 1 at the bottom.
    pub fn progress(&self, pos: Vec2) -> f32 {
        let length = self.rect.size().dot(self.down.abs());
        ((pos - self.rect.center()).dot(self.down) / length + 0.5).clamp(0.0, 1.0)
    }
}

/// The inside of the ship, in ship-local space (+Y is the bow).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShipLayout {
    pub hull: Rect,
    /// From the top down: deck 0 has its floor at z = 0.
    pub decks: Vec<Deck>,
    pub stairs: Vec<Stairs>,
}

/// Vertical distance between two decks.
pub const DECK_HEIGHT: f32 = 2.5;

const WALL_THICKNESS: f32 = 0.3;
const RAILING_THICKNESS: f32 = 0.1;

enum Gap {
    Door(f32, f32),
    Window(f32, f32),
}
use Gap::{Door, Window};

impl ShipLayout {
    pub fn demo() -> Self {
        let mut ship = Self {
            hull: Rect::new(vec2(-6.0, -10.0), vec2(6.0, 10.0)),
            decks: vec![Deck::main(), Deck::lower()],
            stairs: Vec::new(),
        };
        // Along the starboard side of the hall, going down towards the stern.
        ship.add_stairs(0, Rect::new(vec2(4.4, -3.2), vec2(5.85, 0.8)), Vec2::NEG_Y);
        ship
    }

    /// Adds stairs down from `upper_deck`, with railings so they can only be entered at the ends.
    fn add_stairs(&mut self, upper_deck: usize, rect: Rect, down: Vec2) {
        let side = down.perp().abs();
        let half = rect.size() * 0.5;
        // A railing along the edge of the stairs that faces `towards`.
        let railing = |towards: Vec2| {
            let edge = rect.center() + towards * half;
            let along = towards.perp().abs() * (half + RAILING_THICKNESS);
            let rect = Rect::new(edge - along, edge + along + towards * RAILING_THICKNESS);
            Block { rect, kind: BlockKind::Railing }
        };
        self.decks[upper_deck].blocks.extend([railing(side), railing(-side), railing(down)]);
        self.decks[upper_deck + 1].blocks.extend([railing(side), railing(-side), railing(-down)]);
        self.stairs.push(Stairs { upper_deck, rect, down });
    }

    /// The stairs under someone standing at `pos` on `deck`.
    pub fn stairs_at(&self, deck: usize, pos: Vec2) -> Option<&Stairs> {
        self.stairs
            .iter()
            .find(|s| (s.upper_deck == deck || s.upper_deck + 1 == deck) && s.rect.contains(pos))
    }

    /// Which deck someone belongs to after moving to `pos`. It changes halfway along stairs.
    pub fn deck_after_move(&self, deck: usize, pos: Vec2) -> usize {
        match self.stairs_at(deck, pos) {
            Some(stairs) if stairs.progress(pos) < 0.5 => stairs.upper_deck,
            Some(stairs) => stairs.upper_deck + 1,
            None => deck,
        }
    }

    /// Height of a deck's floor.
    pub fn deck_z(deck: usize) -> f32 {
        -(deck as f32) * DECK_HEIGHT
    }

    /// Height of the surface under `pos`, including the slope of any stairs.
    pub fn floor_z(&self, deck: usize, pos: Vec2) -> f32 {
        match self.stairs_at(deck, pos) {
            Some(stairs) => Self::deck_z(stairs.upper_deck) - stairs.progress(pos) * DECK_HEIGHT,
            None => Self::deck_z(deck),
        }
    }
}

impl Deck {
    /// Bridge at the bow, cabin and hall amidships, engine room at the stern.
    fn main() -> Self {
        let mut deck = Self::default();
        deck.stations.extend([
            Station { kind: StationKind::Helm, pos: vec2(0.0, 7.2) },
            Station { kind: StationKind::Radar, pos: vec2(3.8, 5.8) },
        ]);
        let display = |kind, a, b| Display { kind, rect: Rect::new(a, b) };
        deck.displays.extend([
            display(DisplayKind::Telemetry, vec2(-1.7, 7.9), vec2(1.7, 9.6)),
            display(DisplayKind::ShipMap, vec2(-5.6, 6.7), vec2(-2.1, 9.5)),
            display(DisplayKind::EnvironmentMap, vec2(2.2, 6.4), vec2(5.4, 9.6)),
        ]);
        deck.lights.extend([
            vec2(-3.0, 7.5), // bridge
            vec2(3.0, 7.5),
            vec2(-3.5, 0.5), // cabin
            vec2(2.0, 2.6),  // hall
            vec2(1.7, -1.8),
            vec2(-3.0, -7.0), // engine room
            vec2(3.0, -7.0),
        ]);
        // Hull. Gap positions are absolute coordinates along the wall.
        deck.wall_x(10.0, -6.0, 6.0, &[Window(-4.5, 4.5)]);
        deck.wall_x(-10.0, -6.0, 6.0, &[]);
        deck.wall_y(-6.0, -10.0, 10.0, &[Window(-1.5, 2.5), Window(6.5, 8.5)]);
        deck.wall_y(6.0, -10.0, 10.0, &[Window(-8.0, -6.0), Window(-1.5, 3.0), Window(6.5, 8.5)]);
        // Interior.
        deck.wall_x(5.0, -6.0, 6.0, &[Door(1.0, 2.8)]);
        deck.wall_x(-4.0, -6.0, 6.0, &[Door(2.0, 3.8)]);
        deck.wall_y(-1.0, -4.0, 5.0, &[Door(-0.5, 1.3)]);

        deck.furniture(vec2(-5.6, -3.6), vec2(-4.4, -1.6)); // bunk
        deck.furniture(vec2(-5.6, 2.8), vec2(-4.4, 4.7)); // bunk
        deck.furniture(vec2(4.6, 3.6), vec2(5.6, 4.6)); // crate
        deck.furniture(vec2(-3.5, -8.4), vec2(0.5, -6.2)); // engine
        deck
    }

    /// Cargo bay at the bow, workshop and stair landing amidships, storage at the stern.
    fn lower() -> Self {
        let mut deck = Self::default();
        deck.lights.extend([
            vec2(-3.0, 6.0), // cargo bay
            vec2(3.0, 6.0),
            vec2(-3.5, -1.75), // workshop
            vec2(2.0, -1.5),   // landing
            vec2(-2.8, -7.7),  // storage
            vec2(2.8, -7.7),
        ]);
        deck.wall_x(10.0, -6.0, 6.0, &[]);
        deck.wall_x(-10.0, -6.0, 6.0, &[Window(-2.0, 2.0)]);
        deck.wall_y(-6.0, -10.0, 10.0, &[Window(-4.0, -1.0), Window(4.0, 7.0)]);
        deck.wall_y(6.0, -10.0, 10.0, &[Window(4.0, 7.0)]);
        deck.wall_x(2.0, -6.0, 6.0, &[Door(1.0, 2.8)]);
        deck.wall_x(-5.5, -6.0, 6.0, &[Door(1.0, 2.8)]);
        deck.wall_y(-1.0, -5.5, 2.0, &[Door(-2.6, -0.8)]);

        deck.furniture(vec2(-4.6, 7.0), vec2(-2.4, 9.0)); // cargo
        deck.furniture(vec2(-4.4, 4.0), vec2(-3.0, 5.4)); // cargo
        deck.furniture(vec2(2.6, 6.6), vec2(4.6, 8.8)); // cargo
        deck.furniture(vec2(-5.6, 0.4), vec2(-2.6, 1.5)); // workbench
        deck.furniture(vec2(-5.4, -9.4), vec2(-4.2, -6.6)); // shelves
        deck.furniture(vec2(3.6, -9.4), vec2(5.4, -8.0)); // barrels
        deck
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

    /// Resolves a circle against every block on this deck.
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
