use glam::{Vec2, vec2};
use serde::{Deserialize, Serialize};

use crate::{AGENT_RADIUS, Ledge, NavMesh, NavPolygon, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlockKind {
    Wall,
    /// Blocks bodies and bullets, but not sight.
    Window,
    /// Low clutter: blocks bodies, and bullets that fly low.
    Furniture,
    /// A closed hatch. Only `World::level` makes these, as hatches can open.
    Hatch,
}

impl BlockKind {
    pub fn blocks_sight(self) -> bool {
        matches!(self, Self::Wall | Self::Hatch)
    }

    /// In metres, for things that look at it from the side, like the radar.
    pub fn height(self) -> f32 {
        match self {
            Self::Wall | Self::Window | Self::Hatch => DECK_HEIGHT,
            Self::Furniture => 0.6,
        }
    }

    /// Players look into the ship from above, so walls are cut off at this height. That is also
    /// where they can point at them.
    pub fn shown_height(self) -> f32 {
        match self {
            Self::Wall | Self::Hatch => 1.3,
            Self::Window => 0.35,
            Self::Furniture => self.height(),
        }
    }
}

/// A solid piece of the ship. All of them make holes in the navmesh.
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

/// Where a station is. Who is using it is in the `Station` component.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StationSpot {
    pub kind: StationKind,
    pub pos: Vec2,
}

/// A way out through the hull. It folds down to become a ramp. Whether it is open is in the `Door`
/// component.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hatch {
    /// The gap in the wall.
    pub rect: Rect,
    /// Unit vector along X or Y.
    pub outwards: Vec2,
}

impl Hatch {
    /// The part outside of the hull when it is open.
    pub fn ramp(&self) -> Rect {
        let half = self.rect.size() * 0.5;
        let edge = self.rect.center() + self.outwards * half;
        let side = self.outwards.perp().abs() * half;
        Rect::new(edge - side, edge + side + self.outwards * RAMP_LENGTH)
    }

    /// Where the middle of a body can be while going through.
    pub fn passage(&self) -> Rect {
        let half = self.rect.size() * 0.5;
        let side = self.outwards.perp().abs() * (half - AGENT_RADIUS);
        let start = self.rect.center() - self.outwards * (half + AGENT_RADIUS);
        let end = self.rect.center() + self.outwards * (half + RAMP_LENGTH);
        Rect::new(start - side, end + side)
    }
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

/// One floor.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Deck {
    pub blocks: Vec<Block>,
    pub stations: Vec<StationSpot>,
    pub hatches: Vec<Hatch>,
    pub displays: Vec<Display>,
    /// Ceiling lights, or lamp posts where there is no ceiling.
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

/// Something with floors to walk on: a ship (+Y is the bow), or a surface outside. In the space of
/// its own `Frame`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    /// The outline.
    pub hull: Rect,
    /// From the top down: deck 0 has its floor at z = 0.
    pub decks: Vec<Deck>,
    pub stairs: Vec<Stairs>,
}

/// Vertical distance between two decks.
pub const DECK_HEIGHT: f32 = 2.5;

const WALL_THICKNESS: f32 = 0.3;
/// Between stairs and the edge of the floor above them.
const EDGE: f32 = 0.01;
/// How far an open hatch reaches out of the hull.
const RAMP_LENGTH: f32 = 2.0;

enum Gap {
    Door(f32, f32),
    Window(f32, f32),
}
use Gap::{Door, Window};

impl Layout {
    pub fn demo() -> Self {
        let mut ship = Self {
            hull: Rect::new(vec2(-6.0, -10.0), vec2(6.0, 10.0)),
            decks: vec![Deck::main(), Deck::lower()],
            stairs: Vec::new(),
        };
        // Along the starboard side of the hall, going down towards the stern.
        let rect = Rect::new(vec2(4.4, -3.2), vec2(5.85, 0.8));
        ship.stairs.push(Stairs { upper_deck: 0, rect, down: Vec2::NEG_Y });
        ship
    }

    /// An open platform next to where the ship starts. Placeholder: a hut and some crates.
    pub fn landing() -> Self {
        let mut deck = Deck::default();
        deck.wall_x(4.0, 3.0, 8.0, &[]);
        deck.wall_x(10.0, 3.0, 8.0, &[Window(4.5, 6.5)]);
        deck.wall_y(3.0, 4.0, 10.0, &[Door(6.0, 7.8)]);
        deck.wall_y(8.0, 4.0, 10.0, &[]);
        deck.furniture(vec2(-7.0, 5.0), vec2(-5.4, 6.6));
        deck.furniture(vec2(-6.4, -9.0), vec2(-4.0, -7.0));
        deck.furniture(vec2(1.0, -13.0), vec2(4.0, -11.6));
        deck.furniture(vec2(5.6, 8.0), vec2(7.6, 9.4));
        deck.lights.extend([vec2(-3.0, 9.0), vec2(0.0, -4.0)]);
        Self {
            hull: Rect::new(vec2(-9.5, -17.0), vec2(9.5, 17.0)),
            decks: vec![deck],
            stairs: Vec::new(),
        }
    }

    /// The stairs under someone standing at `pos` on `deck`.
    pub fn stairs_at(&self, deck: usize, pos: Vec2) -> Option<&Stairs> {
        self.stairs
            .iter()
            .find(|s| (s.upper_deck == deck || s.upper_deck + 1 == deck) && s.rect.contains(pos))
    }

    /// Height of a deck's floor.
    pub fn deck_z(deck: usize) -> f32 {
        -(deck as f32) * DECK_HEIGHT
    }

    /// The floor of this layout. Nothing else should care which shapes it was made from: a curved
    /// ship would make its polygons in another way.
    pub fn nav_mesh(&self) -> NavMesh {
        let (mut polygons, mut ledges) = (Vec::new(), Vec::new());
        let mut gates = 0_u8..;
        for (index, deck) in self.decks.iter().enumerate() {
            let solid: Vec<Rect> = deck.blocks.iter().map(|b| b.rect.grow(AGENT_RADIUS)).collect();
            let mut add = |area: Rect, solid: &[Rect], gate, height: &dyn Fn(Vec2) -> f32| {
                polygons.extend(free_space(area, solid).into_iter().map(|rect| {
                    let Rect { min, max } = rect;
                    let corners = [min, vec2(max.x, min.y), max, vec2(min.x, max.y)];
                    NavPolygon {
                        deck: index,
                        gate,
                        corners: corners.map(|c| c.extend(height(c))).to_vec(),
                    }
                }));
            };
            let mut ledge = |area: Rect, solid: &[Rect], outside| {
                ledges.extend(free_space(area, solid).into_iter().map(|Rect { min, max }| {
                    let corners = [min, vec2(max.x, min.y), max, vec2(min.x, max.y)];
                    let corners = corners.map(|c| c.extend(Self::deck_z(index))).to_vec();
                    Ledge { area: NavPolygon { deck: index, gate: None, corners }, outside }
                }));
            };
            // Stairs belong to the upper deck down to halfway, and to the lower one from there.
            let on_deck = |s: &&Stairs| s.upper_deck == index || s.upper_deck + 1 == index;
            let mut not_flat = solid.clone();
            for stairs in self.stairs.iter().filter(on_deck) {
                let above = stairs.upper_deck == index;
                let end = if above { -stairs.down } else { stairs.down };
                let middle = stairs.rect.center();
                let half = stairs.rect.size() * 0.5;
                // From below, bodies don't fit through the sides of the stairs, and also not through
                // the high end. From above there is nothing in the way, so people can fall in.
                let edge = |towards: Vec2| {
                    let along = towards.perp().abs() * half;
                    let at = middle + towards * half;
                    Rect::new(at - along, at + along).grow(AGENT_RADIUS)
                };
                let across = end.perp();
                not_flat.push(stairs.rect);
                if above {
                    ledge(stairs.rect, &solid, false);
                } else {
                    not_flat.extend([edge(across), edge(-across), edge(-end)]);
                }
                // A bit narrower than the hole: nobody at its edge should be on both floors.
                let side = end.perp().abs() * (half - EDGE);
                let area = Rect::new(middle - side, middle + side + end * half);
                add(area, &solid, None, &|pos| {
                    Self::deck_z(stairs.upper_deck) - stairs.progress(pos) * DECK_HEIGHT
                });
            }
            for hatch in &deck.hatches {
                let gate = gates.next();
                add(hatch.passage(), &solid, gate, &|_| Self::deck_z(index));
                not_flat.push(hatch.passage());
            }
            // Usually there are walls along the edge, but not everywhere.
            let around = [&solid[..], &[self.hull]].concat();
            ledge(self.hull.grow(RAMP_LENGTH + 1.0), &around, true);
            add(self.hull, &not_flat, None, &|_| Self::deck_z(index));
        }
        NavMesh { ledges, ..NavMesh::new(polygons) }
    }
}

/// Splits the parts of `area` outside of all `solid` rectangles into rectangles.
fn free_space(area: Rect, solid: &[Rect]) -> Vec<Rect> {
    // Lines along every edge make a grid, where each cell is either free or not.
    let lines = |axis: usize| {
        let edges = solid.iter().flat_map(|r| [r.min[axis], r.max[axis]]);
        let mut lines: Vec<f32> = edges
            .filter(|v| (area.min[axis]..area.max[axis]).contains(v))
            .chain([area.min[axis], area.max[axis]])
            .collect();
        lines.sort_by(f32::total_cmp);
        lines.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
        lines
    };
    let (xs, ys) = (lines(0), lines(1));
    let cell = |x: usize, y: usize| Rect::new(vec2(xs[x], ys[y]), vec2(xs[x + 1], ys[y + 1]));
    let (width, height) = (xs.len() - 1, ys.len() - 1);
    let mut free: Vec<Vec<bool>> = (0..height)
        .map(|y| {
            (0..width).map(|x| !solid.iter().any(|r| r.contains(cell(x, y).center()))).collect()
        })
        .collect();
    let mut found = Vec::new();
    for y in 0..height {
        for x in 0..width {
            if !free[y][x] {
                continue;
            }
            // Grow it as far as possible, first sideways.
            let end_x = (x..width).find(|x| !free[y][*x]).unwrap_or(width);
            let end_y = (y..height).find(|y| free[*y][x..end_x].contains(&false)).unwrap_or(height);
            for row in &mut free[y..end_y] {
                row[x..end_x].fill(false);
            }
            found.push(Rect::new(cell(x, y).min, cell(end_x - 1, end_y - 1).max));
        }
    }
    found
}

impl Deck {
    /// Bridge at the bow, cabin and hall amidships, engine room at the stern.
    fn main() -> Self {
        let mut deck = Self::default();
        deck.stations.extend([
            StationSpot { kind: StationKind::Helm, pos: vec2(0.0, 7.2) },
            StationSpot { kind: StationKind::Radar, pos: vec2(3.8, 5.8) },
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
        deck.wall_y(6.0, -10.0, 10.0, &[Door(3.0, 5.6), Window(6.6, 8.6)]);
        let hatch = Rect::new(vec2(5.85, 3.0), vec2(6.15, 5.6));
        deck.hatches.push(Hatch { rect: hatch, outwards: Vec2::X });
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
        raycast(&self.blocks, origin, dir, max, stops)
    }
}

/// Distance to the first block matching `stops`, or `max`.
pub(crate) fn raycast(
    blocks: &[Block],
    origin: Vec2,
    dir: Vec2,
    max: f32,
    stops: impl Fn(BlockKind) -> bool,
) -> f32 {
    blocks
        .iter()
        .filter(|b| stops(b.kind))
        .filter_map(|b| b.rect.raycast(origin, dir))
        .fold(max, f32::min)
}
