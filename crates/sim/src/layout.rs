use glam::{Vec2, vec2};
use serde::{Deserialize, Serialize};

use crate::{
    AGENT_RADIUS, Burrow, Condition, Finish, Ledge, Material, NavMesh, NavPolygon, OuterWay, Prop,
    PropKind, Rect, Rng, Roof, RoomKind, Slat, Toughness, WallKind, burrow,
    maze::{Maze, Run},
    shapes::{self, Shape},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlockKind {
    Wall,
    /// Blocks bodies and bullets, but not sight.
    Window,
    /// A wall that shows what a camera outside sees, as if it was a window. See `Screen`.
    Screen,
    /// A low wall. Whoever crouches behind it can't be seen, and whoever stands can shoot over it.
    Cover,
    /// Low clutter: blocks bodies, and bullets that fly low.
    Furniture,
    /// See `Machine`. Like furniture.
    Machine,
    /// A closed hatch or door. Only `World::level` makes these, as they can open.
    Hatch,
    /// What is left of a damaged wall below a hole.
    Breach,
}

impl BlockKind {
    pub fn blocks_sight(self) -> bool {
        matches!(self, Self::Wall | Self::Screen | Self::Hatch)
    }

    /// In metres, for things that look at it from the side, like the radar.
    pub fn height(self) -> f32 {
        match self {
            Self::Wall | Self::Window | Self::Screen | Self::Hatch => DECK_HEIGHT,
            Self::Furniture => 0.6,
            Self::Machine => 1.1,
            Self::Cover => COVER_HEIGHT,
            Self::Breach => BREACH_HEIGHT,
        }
    }

    /// Players look into the ship from above, so walls are cut off at this height. That is also
    /// where they can point at them.
    pub fn shown_height(self) -> f32 {
        match self {
            Self::Wall | Self::Screen | Self::Hatch => 1.3,
            Self::Window => 0.35,
            Self::Cover | Self::Furniture | Self::Machine | Self::Breach => self.height(),
        }
    }
}

/// A solid piece of the ship.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub shape: Slat,
    pub kind: BlockKind,
}

/// A piece of wall that can be damaged and destroyed. All walls are made of them. Here nothing
/// changes: how healthy they are is in `Walls`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    /// The ends, in the middle of the wall. Segments that belong together share them.
    pub ends: [Vec2; 2],
    /// How much it turns to the left on the way from one end to the other, in radians. Only what is
    /// drawn is round: for everything else it is straight, which is nearly the same.
    pub bend: f32,
    /// How far it sticks out past its ends, to close corners.
    pub past: [f32; 2],
    /// `Wall`, `Window`, `Screen` or `Cover`.
    pub kind: BlockKind,
    /// What it is made of, for those that are a `BlockKind::Wall`.
    pub wall: WallKind,
    /// 0..1. Only visual.
    pub wear: f32,
    /// How its left and right sides look, on the way from the first end to the second. Only visual.
    /// `None` is what is usual for its kind.
    pub materials: [Option<Material>; 2],
    /// Is the outside on the other side?
    pub hull: bool,
}

/// In a damaged segment. People can see and shoot through it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hole {
    /// In metres from the middle of the segment, towards its second end.
    pub at: f32,
    /// Half of its width.
    pub half: f32,
}

impl Segment {
    /// In a straight line, and without `past`.
    pub fn length(&self) -> f32 {
        self.ends[0].distance(self.ends[1])
    }

    pub fn middle(&self) -> Vec2 {
        self.ends[0].midpoint(self.ends[1])
    }

    pub fn toughness(&self) -> Toughness {
        match self.kind {
            BlockKind::Window | BlockKind::Screen => Toughness { health: 60.0, armour: 15.0 },
            BlockKind::Cover => Toughness { health: 100.0, armour: 15.0 },
            // At most 255, see `Walls`.
            _ => match self.wall {
                WallKind::Partition => Toughness { health: 90.0, armour: 15.0 },
                WallKind::Standard => Toughness { health: 150.0, armour: 15.0 },
                WallKind::Reinforced => Toughness { health: 240.0, armour: 15.0 },
            },
        }
    }

    pub fn shape(&self) -> Slat {
        let [a, b] = self.ends;
        let along = (b - a).normalize();
        Slat::between(a - along * self.past[0], b + along * self.past[1], WALL_THICKNESS)
    }

    /// Where it has holes while it is damaged, in order. Always the same ones.
    pub fn holes(&self) -> Vec<Hole> {
        let at = (self.middle() * 100.0).round().as_ivec2();
        let mut rng = Rng((at.x as u32 as u64) << 32 | at.y as u32 as u64);
        let length = self.length();
        let count = if length > 1.0 { 2 } else { 1 };
        let room = length / count as f32;
        let hole = |i: usize| {
            let half = (rng.range(0.13, 0.3)).min(room * 0.36);
            let spare = room * 0.5 - half - 0.06;
            let at = (i as f32 + 0.5) * room - length * 0.5 + rng.range(-spare, spare);
            Hole { at, half }
        };
        (0..count).map(hole).collect()
    }

    /// What is left of it.
    pub fn blocks(&self, condition: Condition) -> Vec<Block> {
        let shape = self.shape();
        let part = |from: f32, to: f32, kind| {
            let shape = Slat {
                middle: self.middle() + shape.along * (from + to) * 0.5,
                half: vec2((to - from) * 0.5, shape.half.y),
                ..shape
            };
            Block { shape, kind }
        };
        match condition {
            Condition::Whole => vec![Block { shape, kind: self.kind }],
            Condition::Destroyed => Vec::new(),
            Condition::Damaged => {
                let mut left = -self.length() * 0.5 - self.past[0];
                let mut blocks = Vec::new();
                for Hole { at, half } in self.holes() {
                    blocks.push(part(left, at - half, self.kind));
                    blocks.push(part(at - half, at + half, BlockKind::Breach));
                    left = at + half;
                }
                blocks.push(part(left, self.length() * 0.5 + self.past[1], self.kind));
                blocks
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MachineKind {
    /// Pushes the ship ahead and astern.
    Engine,
    /// Feeds the lights.
    Battery,
    /// On the hull, for the screen that shows what it sees. Every one has its own number, so
    /// `World::working` tells how good its picture is. It looks to the left of its `along`.
    Camera(u8),
    /// Makes the air on the ship.
    LifeSupport,
    /// On the hull, for the station with the same number. It also looks to the left of its `along`.
    /// See `Turret`.
    Turret(u8),
    /// On the hull. Several of them push the ship sideways and turn it, away from the left of their
    /// `along`, which is where they point. See `Steering`.
    Thruster,
}

impl MachineKind {
    pub fn toughness(self) -> Toughness {
        match self {
            Self::Engine => Toughness { health: 240.0, armour: 16.0 },
            Self::Battery => Toughness { health: 120.0, armour: 15.0 },
            Self::Camera(_) => Toughness { health: 60.0, armour: 15.0 },
            Self::LifeSupport => Toughness { health: 160.0, armour: 15.0 },
            Self::Turret(_) => Toughness { health: 160.0, armour: 16.0 },
            Self::Thruster => Toughness { health: 90.0, armour: 15.0 },
        }
    }
}

/// Where a machine is. How healthy it is, is in the `Machine` component.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MachineSpot {
    pub kind: MachineKind,
    pub shape: Slat,
}

/// Segments in a row that show together what one camera sees, on one of their sides. Those that are
/// damaged are off.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Screen {
    /// Among the segments of the deck.
    pub first: usize,
    pub count: usize,
    /// Is the picture on the left, on the way from the first end of a segment to the second?
    pub left: bool,
    /// See `MachineKind::Camera`.
    pub camera: u8,
}

impl Screen {
    /// The numbers of its segments on the deck.
    pub fn segments(&self) -> std::ops::Range<usize> {
        self.first..self.first + self.count
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum StationKind {
    Helm,
    Radar,
    /// Where the turret with this number is controlled.
    Turret(u8),
    /// A tube that heals whoever stands in it.
    Healer,
    /// Prints new bodies for the dead, by itself. Using it changes how someone looks.
    Printer,
    /// Keeps items.
    Locker,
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
    /// How much air there is.
    Air,
    /// What the radar of the turret with this number sees.
    GunRadar(u8),
}

/// A screen set into the floor. It can be walked on, which blocks the view of it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Display {
    pub kind: DisplayKind,
    pub rect: Rect,
}

/// A small display on a wall. It breaks together with the segment that it hangs on.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Panel {
    pub kind: DisplayKind,
    /// Among the segments of the deck.
    pub segment: usize,
    /// Is it on the left, on the way from the first end of the segment to the second?
    pub left: bool,
}

impl Panel {
    /// The middle of the wall behind it, and which way it faces.
    pub fn spot(&self, deck: &Deck) -> (Vec2, Vec2) {
        let segment = &deck.segments[self.segment];
        let left = segment.shape().along.perp();
        // The middle of round walls is further to the right than that of their ends.
        let out = segment.length() * 0.5 * (segment.bend * 0.25).tan();
        let facing = if self.left { left } else { -left };
        (segment.middle() - left * out, facing)
    }
}

/// An area with a purpose. For the rules it is just floor, but its decorations depend on it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Room {
    pub kind: RoomKind,
    pub finish: Finish,
    /// See `RoomPlan::floor`.
    pub floor: Option<Material>,
    /// The middles of the walls around it, counter-clockwise. Not always convex.
    pub outline: Vec<Vec2>,
}

/// One floor.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Deck {
    pub segments: Vec<Segment>,
    /// Only those that were built from a `Floorplan` have rooms.
    pub rooms: Vec<Room>,
    /// Clutter.
    pub props: Vec<Prop>,
    /// Also those outside of the hull.
    pub machines: Vec<MachineSpot>,
    pub screens: Vec<Screen>,
    pub stations: Vec<StationSpot>,
    pub hatches: Vec<Hatch>,
    /// Doorways, along their wall. On ships, they have doors that open by themselves: `DoorKind::Automatic`.
    pub doors: Vec<Slat>,
    pub displays: Vec<Display>,
    pub panels: Vec<Panel>,
    /// Ceiling lights, or lamp posts where there is no ceiling.
    pub lights: Vec<Vec2>,
}

/// How people get from one deck to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StairsKind {
    #[default]
    Stairs,
    /// So steep that it needs little space, but people climb it slowly.
    Ladder,
}

impl StairsKind {
    pub const ALL: [Self; 2] = [Self::Stairs, Self::Ladder];
}

/// A sloped walkway between a deck and the one below it. It covers the same area on both, and is
/// a hole in the upper deck's floor.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stairs {
    pub kind: StairsKind,
    pub upper_deck: usize,
    pub rect: Rect,
    /// Unit vector pointing downstairs, along X or Y.
    pub down: Vec2,
}

impl Stairs {
    /// Sideways, and along `down`.
    pub const LADDER: Vec2 = vec2(0.9, 0.6);

    pub fn ladder(upper_deck: usize, middle: Vec2, down: Vec2) -> Self {
        let half = (down.perp().abs() * Self::LADDER.x + down.abs() * Self::LADDER.y) * 0.5;
        let rect = Rect::new(middle - half, middle + half);
        Self { kind: StairsKind::Ladder, upper_deck, rect, down }
    }

    /// How far people get in a second at most, seen from above.
    pub(crate) fn fastest(&self) -> f32 {
        let length = self.rect.size().dot(self.down.abs());
        match self.kind {
            StairsKind::Stairs => f32::INFINITY,
            StairsKind::Ladder => CLIMBING * length / DECK_HEIGHT,
        }
    }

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
    /// For everything that nobody chose, like where decorations go. They are not in here, but
    /// everyone makes the same ones from this.
    pub seed: u64,
    /// The edge of the floors. Convex and counter-clockwise.
    pub outline: Vec<Vec2>,
    /// Around the outline.
    pub hull: Rect,
    /// From the top down: deck 0 has its floor at z = 0.
    pub decks: Vec<Deck>,
    pub stairs: Vec<Stairs>,
    /// On the outside of the hull.
    pub outer_ways: Vec<OuterWay>,
    /// Of ships. Surfaces outside have none.
    pub roof: Option<Roof>,
    /// If it is dug into something. Then the floors are only there, and there is one deck, with nothing but lights.
    pub burrow: Option<Burrow>,
}

/// Vertical distance between two decks.
pub const DECK_HEIGHT: f32 = 2.5;
/// How fast people get up and down ladders, in metres per second.
pub(crate) const CLIMBING: f32 = 1.6;

pub const WALL_THICKNESS: f32 = 0.3;
/// Of walls that don't belong to a room.
const WALL_WEAR: f32 = 0.65;
/// Walls are cut into segments of about this length.
pub(crate) const SEGMENT: f32 = 1.5;
/// Guns are held above this by those who stand, and below it by those who crouch.
pub const COVER_HEIGHT: f32 = 0.92;
/// Below holes in damaged walls.
const BREACH_HEIGHT: f32 = 0.4;
/// Between stairs and the edge of the floor above them.
const EDGE: f32 = 0.01;
/// How far an open hatch reaches out of the hull.
const RAMP_LENGTH: f32 = 2.0;
/// Of automatic doors, so that they fit into walls.
const DOOR_THICKNESS: f32 = 0.08;

#[derive(Clone, Copy)]
pub(crate) enum Gap {
    /// For hatches.
    Open(f32, f32),
    Door(f32, f32),
    Window(f32, f32),
    /// Like a window with the picture of a camera. On the left?
    Monitor(f32, f32, u8, bool),
    /// Low, to hide behind.
    Low(f32, f32),
}
use Gap::{Door, Low, Monitor, Open, Window};

/// Of the demo ship, at the bow on the starboard side.
const CURVE: f32 = 4.0;

impl Layout {
    /// The number of the roof, for a `Place` on it. It is above deck 0, but isn't one of `decks`.
    pub const ROOF: usize = 255;

    pub(crate) fn new(outline: Vec<Vec2>, decks: Vec<Deck>) -> Self {
        let min = outline.iter().copied().reduce(Vec2::min).unwrap_or_default();
        let max = outline.iter().copied().reduce(Vec2::max).unwrap_or_default();
        let hull = Rect { min, max };
        let mut layout = Self {
            seed: 0,
            outline,
            hull,
            decks,
            stairs: Vec::new(),
            outer_ways: Vec::new(),
            roof: None,
            burrow: None,
        };
        let outline = &layout.outline;
        for segment in layout.decks.iter_mut().flat_map(|deck| &mut deck.segments) {
            let at_edge = |p: &Vec2| shapes::nearest(outline, *p).distance.abs() < 0.01;
            segment.hull = segment.ends.iter().all(at_edge);
        }
        layout
    }

    pub(crate) fn dug(burrow: Burrow, deck: Deck) -> Self {
        let areas = burrow.all_floors().map(burrow::around);
        let hull = areas.reduce(|a, b| Rect { min: a.min.min(b.min), max: a.max.max(b.max) });
        let outline = hull.expect("there are floors").corners().to_vec();
        Self { burrow: Some(burrow), ..Self::new(outline, vec![deck]) }
    }

    pub fn demo() -> Self {
        let mut outline = vec![vec2(-6.0, 10.0), vec2(-6.0, -10.0), vec2(6.0, -10.0)];
        // The same points as the walls.
        for segment in Deck::curve().segments {
            outline.push(segment.ends[0]);
        }
        outline.push(vec2(6.0 - CURVE, 10.0));
        let mut ship = Self::new(outline, vec![Deck::main(), Deck::lower()]);
        // Along the starboard side of the hall, going down towards the stern.
        let rect = Rect::new(vec2(4.4, -3.2), vec2(5.85, 0.8));
        ship.stairs.push(Stairs {
            kind: StairsKind::Stairs,
            upper_deck: 0,
            rect,
            down: Vec2::NEG_Y,
        });
        // Up the starboard side, astern of the hatch.
        for upper_deck in [Some(0), None] {
            let at = vec2(6.0, -4.0);
            ship.outer_ways.push(OuterWay { at, upper_deck, ..OuterWay::default() });
        }
        ship.roof = Some(Roof::default());
        ship
    }

    /// An open platform next to where the ship starts, with a maze at one end. Placeholder: a hut and
    /// some crates.
    pub fn landing(maze: &Maze) -> Self {
        let mut deck = Deck::default();
        let corners = [true; 2];
        deck.wall_x(4.0, [3.0, 8.0], corners, &[]);
        deck.wall_x(10.0, [3.0, 8.0], corners, &[Window(4.5, 6.5)]);
        deck.wall_y(3.0, [4.0, 10.0], corners, &[Door(6.0, 7.8)]);
        deck.wall_y(8.0, [4.0, 10.0], corners, &[]);
        deck.prop(PropKind::Crate, vec2(-7.0, 5.0), vec2(-5.4, 6.6));
        deck.prop(PropKind::Crate, vec2(-6.4, -9.0), vec2(-4.0, -7.0));
        deck.prop(PropKind::Crate, vec2(1.0, -13.0), vec2(4.0, -11.6));
        deck.prop(PropKind::Crate, vec2(5.6, 8.0), vec2(7.6, 9.4));
        deck.lights.extend([vec2(-3.0, 9.0), vec2(0.0, -4.0)]);
        let end = Self::MAZE.y - maze.depth();
        let outline = Rect::new(vec2(-9.5, end), vec2(9.5, 17.0)).corners().to_vec();

        let doors = maze.entrances().map(|x| Door(x - 0.9, x + 0.9));
        deck.wall_x(Self::MAZE.y, [-9.5, 9.5], corners, &doors);
        deck.wall_x(end, [-9.5, 9.5], corners, &[]);
        deck.wall_y(-9.5, [end, Self::MAZE.y], corners, &[]);
        deck.wall_y(9.5, [end, Self::MAZE.y], corners, &[]);
        for Run { along_x, at, range, low } in maze.runs() {
            let gaps = Vec::from_iter(low.then_some(Low(range[0], range[1])));
            match along_x {
                true => deck.wall_x(at, range, corners, &gaps),
                false => deck.wall_y(at, range, corners, &gaps),
            }
        }
        deck.wall_x(-13.4, [-6.4, -2.4], [false; 2], &[Low(-6.4, -2.4)]);
        deck.lights.extend(maze.lamps());
        Self::new(outline, vec![deck])
    }

    /// The corner of the landing where the maze starts, and how wide it is.
    pub(crate) const MAZE: Vec2 = vec2(-9.5, -17.0);
    pub(crate) const MAZE_WIDTH: f32 = 19.0;

    /// Is this above or below its floors?
    pub fn covers(&self, pos: Vec2) -> bool {
        self.hull.contains(pos) && shapes::contains(&self.outline, pos)
    }

    /// The number of the first segment of a deck, when counting those of all decks. That is also its
    /// place in `Walls`, and its gate in the navmesh.
    pub fn first_segment(&self, deck: usize) -> usize {
        self.decks.iter().take(deck).map(|deck| deck.segments.len()).sum()
    }

    /// All segments, and which deck they are on, in the order of their numbers.
    pub fn segments(&self) -> impl Iterator<Item = (usize, &Segment)> {
        let decks = self.decks.iter().enumerate();
        decks.flat_map(|(i, deck)| deck.segments.iter().map(move |segment| (i, segment)))
    }

    /// What other things bump into: the hull, and what sticks out of it. All convex.
    pub(crate) fn shell(&self) -> Vec<Shape> {
        let outside = (0..self.decks.len()).flat_map(|deck| self.bulky(deck));
        let shapes = outside.map(|spot| spot.shape.corners().to_vec());
        [self.outline.clone()].into_iter().chain(shapes).chain(self.outer_shell()).collect()
    }

    /// Machines on the hull beside a deck.
    pub(crate) fn outside(&self, deck: usize) -> impl Iterator<Item = &MachineSpot> {
        self.decks[deck].machines.iter().filter(|spot| !self.covers(spot.shape.middle))
    }

    /// Those that are large enough for others to bump into.
    pub(crate) fn bulky(&self, deck: usize) -> impl Iterator<Item = &MachineSpot> {
        // The others are too small to matter.
        self.outside(deck).filter(|spot| {
            use MachineKind::*;
            !matches!(spot.kind, Camera(_) | Turret(_) | Thruster)
        })
    }

    /// The floor of a deck, without the holes for stairs, in convex pieces, and which room each is in.
    pub(crate) fn floor(&self, deck: usize) -> Vec<(Shape, Option<usize>)> {
        let holes = self.stairs.iter().filter(|stairs| stairs.upper_deck == deck);
        let holes: Vec<Shape> = holes.map(|stairs| stairs.rect.corners().to_vec()).collect();
        let rooms = self.decks[deck].rooms.iter().enumerate();
        let pieces = rooms.flat_map(|(i, room)| {
            shapes::triangles(&room.outline).into_iter().map(move |piece| (piece, Some(i)))
        });
        let pieces: Vec<(Shape, Option<usize>)> = pieces.collect();
        // Between rooms, and everything where there are none.
        let covered = pieces.iter().map(|(piece, _)| piece);
        let others = shapes::cut_all(vec![self.outline.clone()], covered);
        let all = others.into_iter().map(|piece| (piece, None)).chain(pieces);
        let without = |(piece, room): (Shape, Option<usize>)| {
            shapes::cut_all(vec![piece], &holes).into_iter().map(move |piece| (piece, room))
        };
        all.flat_map(without).collect()
    }

    /// Where a camera is: which deck, and its shape.
    pub fn camera(&self, number: u8) -> Option<(usize, Slat)> {
        let decks = self.decks.iter().enumerate();
        let mut spots = decks.flat_map(|(i, deck)| deck.machines.iter().map(move |s| (i, s)));
        let spot = spots.find(|(_, spot)| spot.kind == MachineKind::Camera(number));
        spot.map(|(deck, spot)| (deck, spot.shape))
    }

    /// The stairs under someone standing at `pos` on `deck`.
    pub fn stairs_at(&self, deck: usize, pos: Vec2) -> Option<&Stairs> {
        self.stairs
            .iter()
            .find(|s| (s.upper_deck == deck || s.upper_deck + 1 == deck) && s.rect.contains(pos))
    }

    /// Height of a deck's floor.
    /// Of the roof, that is its rim.
    pub fn deck_z(deck: usize) -> f32 {
        if deck == Self::ROOF {
            return DECK_HEIGHT;
        }
        -(deck as f32) * DECK_HEIGHT
    }

    /// The floor of this layout, without the roof. Nothing else should care which shapes it was made from. Segments of
    /// walls are gates, with the number of the segment, and the hatches come after them.
    pub fn nav_mesh(&self) -> NavMesh {
        if let Some(burrow) = &self.burrow {
            return burrow.nav_mesh();
        }
        let (mut polygons, mut ledges) = (Vec::new(), Vec::new());
        let mut hatches = self.segments().count()..;
        for (index, deck) in self.decks.iter().enumerate() {
            let polygon = |shape: Shape, gates: &[u32], height: &dyn Fn(Vec2) -> f32| NavPolygon {
                deck: index,
                gates: gates.to_vec(),
                corners: shape.into_iter().map(|c| c.extend(height(c))).collect(),
            };
            let flat = |_| Self::deck_z(index);
            let first = self.first_segment(index);
            let walls: Vec<Slat> =
                deck.segments.iter().map(|s| s.shape().grow(AGENT_RADIUS)).collect();
            let fixed: Vec<Slat> = deck.fixed().map(|b| b.shape.grow(AGENT_RADIUS)).collect();
            let solid = [&fixed[..], &walls].concat();
            let zones = wall_zones(first, &walls);
            // Stairs belong to the upper deck down to halfway, and to the lower one from there.
            let on_deck = |s: &&Stairs| s.upper_deck == index || s.upper_deck + 1 == index;
            let mut not_flat = Vec::new();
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
                not_flat.push(Slat::from(stairs.rect));
                if above {
                    let area = stairs.rect.corners();
                    for shape in free_space(&area, &solid) {
                        ledges.push(Ledge { area: polygon(shape, &[], &flat), outside: false });
                    }
                    for (zone, gates) in &zones {
                        let (Some(hole), _) = shapes::cut(zone, &area) else { continue };
                        ledges.push(Ledge { area: polygon(hole, gates, &flat), outside: false });
                    }
                } else {
                    not_flat.extend([edge(across), edge(-across), edge(-end)].map(Slat::from));
                }
                // A bit narrower than the hole: nobody at its edge should be on both floors.
                let side = end.perp().abs() * (half - EDGE);
                let area = Rect::new(middle - side, middle + side + end * half);
                polygons.extend(free_space(&area.corners(), &solid).into_iter().map(|shape| {
                    polygon(shape, &[], &|pos| {
                        Self::deck_z(stairs.upper_deck) - stairs.progress(pos) * DECK_HEIGHT
                    })
                }));
            }
            for hatch in &deck.hatches {
                let gate = hatches.next().map_or(0, |gate| gate as u32);
                let passage = hatch.passage();
                let shapes = free_space(&passage.corners(), &solid);
                polygons.extend(shapes.into_iter().map(|shape| polygon(shape, &[gate], &flat)));
                not_flat.push(passage.into());
            }

            // Usually there are walls along the edge, but not everywhere.
            let around = self.hull.grow(RAMP_LENGTH + 1.0).corners();
            for shape in shapes::cut_all(free_space(&around, &solid), [&self.outline]) {
                ledges.push(Ledge { area: polygon(shape, &[], &flat), outside: true });
            }
            let blocked = [&solid[..], &not_flat].concat();
            let floor = free_space(&self.outline, &blocked);
            polygons.extend(floor.into_iter().map(|shape| polygon(shape, &[], &flat)));
            // Where walls are now, there is floor on one side of the edge and none on the other.
            let taken = [&fixed[..], &not_flat].concat();
            let taken: Vec<Shape> = taken.iter().map(|slat| slat.corners().to_vec()).collect();
            for (zone, gates) in zones {
                let (inside, outside) = shapes::cut(&zone, &self.outline);
                for shape in shapes::cut_all(outside, &taken) {
                    ledges.push(Ledge { area: polygon(shape, &gates, &flat), outside: true });
                }
                for shape in shapes::cut_all(Vec::from_iter(inside), &taken) {
                    polygons.push(polygon(shape, &gates, &flat));
                }
            }
        }
        NavMesh { ledges, ..NavMesh::new(polygons) }
    }
}

/// Where segments of walls keep bodies out, in pieces that don't overlap, and all segments that do so
/// there. `first` is the number of the first one.
fn wall_zones(first: usize, walls: &[Slat]) -> Vec<(Shape, Vec<u32>)> {
    let mut zones: Vec<(Shape, Vec<u32>)> = Vec::new();
    for (i, wall) in walls.iter().enumerate() {
        let (gate, wall) = ((first + i) as u32, wall.corners().to_vec());
        let mut alone = vec![wall.clone()];
        let mut next = Vec::new();
        for (zone, gates) in zones {
            if shapes::far_apart(&zone, &wall) {
                next.push((zone, gates));
                continue;
            }
            let (both, outside) = shapes::cut(&zone, &wall);
            if let Some(both) = both {
                alone = shapes::cut_all(alone, [&zone]);
                next.push((both, [&gates[..], &[gate]].concat()));
            }
            next.extend(outside.into_iter().map(|shape| (shape, gates.clone())));
        }
        next.extend(alone.into_iter().map(|shape| (shape, vec![gate])));
        zones = next;
    }
    zones
}

/// Splits the parts of a convex `area` outside of everything `solid` into convex pieces.
fn free_space(area: &[Vec2], solid: &[Slat]) -> Vec<Shape> {
    // Straight ones make large rectangles, and the others are cut out of those.
    let straight: Vec<Rect> = solid.iter().filter_map(Slat::straight).collect();
    let slanted = solid.iter().filter(|slat| slat.straight().is_none());
    let slanted: Vec<Shape> = slanted.map(|slat| slat.corners().to_vec()).collect();
    let min = area.iter().copied().reduce(Vec2::min).unwrap_or_default();
    let max = area.iter().copied().reduce(Vec2::max).unwrap_or_default();
    let shapes = free_rectangles(Rect { min, max }, &straight).into_iter();
    let shapes = shapes.filter_map(|rect| shapes::cut(&rect.corners(), area).0).collect();
    shapes::cut_all(shapes, &slanted)
}

/// Splits the parts of `area` outside of all `solid` rectangles into rectangles.
fn free_rectangles(area: Rect, solid: &[Rect]) -> Vec<Rect> {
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
    let mut free = vec![vec![true; width]; height];
    // The cells whose middles are inside.
    let covered = |lines: &[f32], min: f32, max: f32| {
        let middles = || lines.windows(2).map(|pair| (pair[0] + pair[1]) * 0.5);
        let near = lines.partition_point(|line| *line < min).saturating_sub(1);
        let from = near + middles().skip(near).take_while(|middle| *middle < min).count();
        from..from + middles().skip(from).take_while(|middle| *middle <= max).count()
    };
    for r in solid {
        let across = covered(&xs, r.min.x, r.max.x);
        for y in covered(&ys, r.min.y, r.max.y) {
            free[y][across.clone()].fill(false);
        }
    }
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
    /// Lookout with the radar and a second helm at the bow, engine room at the stern. The bridge is in the middle: it has
    /// no windows, but screens all around. A corridor and the hall go past it. Gunners sit at windows on
    /// both sides, and life support is in the engine room.
    fn main() -> Self {
        let mut deck = Self::default();
        deck.stations.extend([
            StationSpot { kind: StationKind::Helm, pos: vec2(-0.75, -1.0) },
            StationSpot { kind: StationKind::Helm, pos: vec2(0.0, 7.2) },
            StationSpot { kind: StationKind::Radar, pos: vec2(3.8, 5.8) },
            StationSpot { kind: StationKind::Turret(0), pos: vec2(-5.0, 0.5) },
            StationSpot { kind: StationKind::Turret(1), pos: vec2(4.9, -7.0) },
        ]);
        let display = |kind, a, b| Display { kind, rect: Rect::new(a, b) };
        deck.displays.extend([
            display(DisplayKind::Telemetry, vec2(-2.45, 0.1), vec2(0.95, 1.8)),
            display(DisplayKind::Telemetry, vec2(-1.7, 7.9), vec2(1.7, 9.6)),
            display(DisplayKind::ShipMap, vec2(-5.6, 6.7), vec2(-2.1, 9.5)),
            display(DisplayKind::EnvironmentMap, vec2(1.95, 6.3), vec2(4.55, 8.9)),
            display(DisplayKind::GunRadar(0), vec2(-5.75, 1.15), vec2(-3.85, 3.05)),
            display(DisplayKind::GunRadar(1), vec2(2.5, -8.0), vec2(4.4, -6.1)),
        ]);
        deck.lights.extend([
            vec2(-3.0, 7.5), // lookout
            vec2(3.0, 7.5),
            vec2(-0.75, -0.8), // bridge
            vec2(-4.7, -0.5),  // corridor
            vec2(-0.5, 3.75),
            vec2(3.3, -1.5),  // hall
            vec2(-3.0, -7.0), // engine room
            vec2(3.0, -7.0),
        ]);
        // Hull. Gap positions are absolute coordinates along the wall.
        let (corners, ends) = ([true; 2], [false; 2]);
        deck.wall_x(10.0, [-6.0, 6.0 - CURVE], [true, false], &[Window(-4.5, 1.3)]);
        deck.wall_x(-10.0, [-6.0, 6.0], corners, &[]);
        deck.wall_y(-6.0, [-10.0, 10.0], corners, &[Window(-1.5, 2.5), Window(6.5, 8.5)]);
        let windows = [Window(-8.0, -6.0), Window(-1.5, 3.0)];
        deck.wall_y(6.0, [-10.0, 10.0 - CURVE], [true, false], &windows);
        deck.segments.extend(Self::curve().segments);
        // Interior.
        deck.wall_x(5.0, [-6.0, 6.0], ends, &[Door(1.0, 2.8)]);
        deck.wall_x(-4.0, [-6.0, 6.0], ends, &[Monitor(-3.2, 1.7, 1, true), Door(2.4, 4.2)]);
        // The bridge.
        deck.wall_x(2.5, [-3.5, 2.0], corners, &[Monitor(-3.2, 1.7, 0, false)]);
        deck.wall_y(2.0, [-4.0, 2.5], ends, &[Door(-3.7, -2.0), Monitor(-1.8, 2.2, 2, true)]);
        deck.wall_y(-3.5, [-4.0, 2.5], ends, &[Monitor(-3.7, 2.2, 3, false)]);
        // In the engine room, next to the door.
        deck.panel(DisplayKind::Air, vec2(5.1, -4.0), Vec2::NEG_Y);
        deck.camera(0, vec2(1.65, 10.0), Vec2::Y);
        deck.camera(1, vec2(0.0, -10.0), Vec2::NEG_Y);
        deck.camera(2, vec2(6.0, 4.0), Vec2::X);
        deck.camera(3, vec2(-6.0, 3.5), Vec2::NEG_X);
        deck.turret(0, vec2(-6.0, -2.8), Vec2::NEG_X);
        deck.turret(1, vec2(6.0, -9.0), Vec2::X);

        deck.prop(PropKind::Bunk, vec2(-5.6, -3.6), vec2(-4.9, -1.8));
        deck.prop(PropKind::Bunk, vec2(-5.6, 3.9), vec2(-3.8, 4.7));
        deck.prop(PropKind::Crate, vec2(4.6, 3.6), vec2(5.6, 4.6));
        let rect = Rect::new(vec2(-3.5, -8.0), vec2(-1.1, -6.6));
        deck.machines.push(MachineSpot { kind: MachineKind::Battery, shape: rect.into() });
        let rect = Rect::new(vec2(0.4, -9.7), vec2(2.6, -8.5));
        deck.machines.push(MachineSpot { kind: MachineKind::LifeSupport, shape: rect.into() });
        deck
    }

    /// Cargo bay at the bow, medbay and stair landing amidships, two bedrooms at the stern.
    fn lower() -> Self {
        let mut deck = Self::default();
        deck.lights.extend([
            vec2(-3.0, 6.0), // cargo bay
            vec2(3.0, 6.0),
            vec2(-3.5, -1.75), // medbay
            vec2(2.0, -1.5),   // landing
            vec2(-2.8, -7.7),  // bedrooms
            vec2(2.8, -7.7),
        ]);
        let (corners, ends) = ([true; 2], [false; 2]);
        deck.wall_x(10.0, [-6.0, 6.0 - CURVE], [true, false], &[]);
        deck.wall_x(-10.0, [-6.0, 6.0], corners, &[Window(-2.0, 2.0)]);
        deck.wall_y(-6.0, [-10.0, 10.0], corners, &[Window(-4.0, -1.0), Window(4.0, 7.0)]);
        deck.wall_y(6.0, [-10.0, 10.0 - CURVE], [true, false], &[Open(3.0, 5.6)]);
        deck.segments.extend(Self::curve().segments);
        let hatch = Rect::new(vec2(5.85, 3.0), vec2(6.15, 5.6));
        deck.hatches.push(Hatch { rect: hatch, outwards: Vec2::X });
        deck.wall_x(2.0, [-6.0, 6.0], ends, &[Monitor(-4.8, -1.8, 4, false), Door(1.0, 2.8)]);
        deck.camera(4, vec2(-6.0, 0.6), Vec2::NEG_X);
        deck.wall_x(-5.5, [-6.0, 6.0], ends, &[Door(1.0, 2.8)]);
        deck.wall_y(-1.0, [-5.5, 2.0], ends, &[Door(-2.6, -0.8)]);
        // Where two segments of the window meet.
        deck.wall_y(-2.0 / 3.0, [-10.0, -5.5], ends, &[Door(-8.8, -7.0)]);
        for x in [-3.2, 3.2] {
            // Up to the wall.
            let rect = Rect::new(vec2(x - 0.9, -12.2), vec2(x + 0.9, -10.15));
            deck.machines.push(MachineSpot { kind: MachineKind::Engine, shape: rect.into() });
        }
        for y in [-8.5, 8.4] {
            deck.thruster(vec2(-6.0, y), Vec2::NEG_X);
        }
        deck.thruster(vec2(6.0, -8.5), Vec2::X);
        // At the start of the curve, between the hatch and the window.
        let out = Vec2::from_angle(0.2);
        deck.thruster(vec2(6.0, 10.0) - CURVE + out * CURVE, out);

        deck.prop(PropKind::Crate, vec2(-4.6, 7.0), vec2(-2.4, 9.0));
        deck.prop(PropKind::Crate, vec2(-4.4, 4.0), vec2(-3.0, 5.4));
        deck.prop(PropKind::Crate, vec2(2.2, 6.4), vec2(3.9, 8.2));
        for (side, x) in [(-1.0, -5.75), (1.0, 5.05)] {
            deck.prop(PropKind::Bunk, vec2(x, -9.7), vec2(x + 0.7, -7.9));
            deck.prop(PropKind::Locker, vec2(x, -7.6), vec2(x + 0.7, -6.5));
            let pos = vec2(side * 4.55, -7.1);
            deck.stations.push(StationSpot { kind: StationKind::Locker, pos });
        }
        deck.stations.extend([
            StationSpot { kind: StationKind::Healer, pos: vec2(-4.6, -0.2) },
            StationSpot { kind: StationKind::Printer, pos: vec2(-4.6, -3.7) },
        ]);
        deck
    }

    /// The round corner of the demo ship.
    fn curve() -> Self {
        let mut deck = Self::default();
        let middle = vec2(6.0, 10.0) - CURVE;
        let windows = [Window(1.5, 4.8)];
        let length = CURVE * std::f32::consts::FRAC_PI_2;
        deck.wall([0.0, length], [false; 2], 1.0 / CURVE, &windows, |along| {
            middle + Vec2::from_angle(along / CURVE) * CURVE
        });
        deck
    }

    /// On the outside of a wall, at a point in the middle of it.
    pub(crate) fn camera(&mut self, number: u8, at: Vec2, facing: Vec2) {
        let half = vec2(0.2, 0.2);
        let middle = at + facing * (WALL_THICKNESS * 0.5 + half.y);
        let shape = Slat { middle, along: -facing.perp(), half };
        self.machines.push(MachineSpot { kind: MachineKind::Camera(number), shape });
    }

    /// In the middle of the segment that is closest to a point. The walls have to be there already.
    fn panel(&mut self, kind: DisplayKind, near: Vec2, facing: Vec2) {
        let away = |segment: &Segment| segment.shape().distance(near);
        let segments = self.segments.iter().enumerate();
        let closest = segments.min_by(|(_, a), (_, b)| away(a).total_cmp(&away(b)));
        let (number, segment) = closest.expect("there are walls");
        let left = segment.shape().along.perp().dot(facing) > 0.0;
        self.panels.push(Panel { kind, segment: number, left });
    }

    /// Like `camera`.
    pub(crate) fn turret(&mut self, number: u8, at: Vec2, facing: Vec2) {
        let half = vec2(0.4, 0.4);
        let middle = at + facing * (WALL_THICKNESS * 0.5 + half.y);
        let shape = Slat { middle, along: -facing.perp(), half };
        self.machines.push(MachineSpot { kind: MachineKind::Turret(number), shape });
    }

    fn prop(&mut self, kind: PropKind, a: Vec2, b: Vec2) {
        self.props.push(Prop { kind, shape: Rect::new(a, b).into() });
    }

    /// Wall running along X at the given `y`. `gaps` must be in increasing order.
    fn wall_x(&mut self, y: f32, range: [f32; 2], corners: [bool; 2], gaps: &[Gap]) {
        self.wall(range, corners, 0.0, gaps, |along| vec2(along, y));
    }

    /// Wall running along Y at the given `x`. `gaps` must be in increasing order.
    fn wall_y(&mut self, x: f32, range: [f32; 2], corners: [bool; 2], gaps: &[Gap]) {
        self.wall(range, corners, 0.0, gaps, |along| vec2(x, along));
    }

    /// A wall through the points that `at` returns, which must be as far apart as the numbers it
    /// gets. `corners` says at which ends another wall goes off to the side, and `curve` how much it
    /// turns to the left with each metre.
    pub(crate) fn wall(
        &mut self,
        [from, to]: [f32; 2],
        corners: [bool; 2],
        curve: f32,
        gaps: &[Gap],
        at: impl Fn(f32) -> Vec2,
    ) {
        let segments = &mut self.segments;
        // Returns their numbers. There is nothing between gaps that touch.
        let mut add = |a: f32, b: f32, kind| {
            let first = segments.len();
            if b - a < 1e-3 {
                return first..first;
            }
            let count = ((b - a) / SEGMENT).round().max(1.0);
            let step = (b - a) / count;
            for i in 0..count as usize {
                let start = a + step * i as f32;
                let end = a + step * (i + 1) as f32;
                let past = [corners[0] && start - from < 1e-3, corners[1] && to - end < 1e-3];
                segments.push(Segment {
                    ends: [at(start), at(end)],
                    bend: curve * step,
                    past: past.map(|past| if past { WALL_THICKNESS * 0.5 } else { 0.0 }),
                    kind,
                    wall: WallKind::default(),
                    wear: WALL_WEAR,
                    materials: [None; 2],
                    hull: false,
                });
            }
            first..segments.len()
        };
        let mut cursor = from;
        for gap in gaps {
            let (Open(start, end)
            | Door(start, end)
            | Window(start, end)
            | Low(start, end)
            | Monitor(start, end, ..)) = *gap;
            add(cursor, start, BlockKind::Wall);
            match *gap {
                Open(..) => {}
                Door(..) => self.doors.push(Slat::between(at(start), at(end), DOOR_THICKNESS)),
                Window(..) => _ = add(start, end, BlockKind::Window),
                Low(..) => _ = add(start, end, BlockKind::Cover),
                Monitor(_, _, camera, left) => {
                    let numbers = add(start, end, BlockKind::Screen);
                    let (first, count) = (numbers.start, numbers.len());
                    self.screens.push(Screen { first, count, left, camera });
                }
            }
            cursor = end;
        }
        add(cursor, to, BlockKind::Wall);
    }

    pub fn room_at(&self, pos: Vec2) -> Option<&Room> {
        self.rooms.iter().find(|room| shapes::encloses(&room.outline, pos))
    }

    /// Everything solid that is never gone.
    pub fn fixed(&self) -> impl Iterator<Item = Block> + '_ {
        let prop = |prop: &Prop| Block { shape: prop.shape, kind: BlockKind::Furniture };
        let props = self.props.iter().map(prop);
        let machine = |spot: &MachineSpot| Block { shape: spot.shape, kind: BlockKind::Machine };
        let machines = self.machines.iter().map(machine);
        props.chain(machines)
    }

    /// Everything solid while nothing is damaged.
    pub fn blocks(&self) -> Vec<Block> {
        let walls = self.segments.iter().flat_map(|segment| segment.blocks(Condition::Whole));
        self.fixed().chain(walls).collect()
    }

    /// Distance to the first block matching `stops`, or `max`.
    pub fn raycast(
        &self,
        origin: Vec2,
        dir: Vec2,
        max: f32,
        stops: impl Fn(BlockKind) -> bool,
    ) -> f32 {
        raycast(&self.blocks(), origin, dir, max, stops)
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
        .filter_map(|b| b.shape.raycast(origin, dir))
        .fold(max, f32::min)
}
