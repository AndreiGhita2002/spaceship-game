//! Floorplans: how ships are described by people, in code or with the editor. A ship (`Layout`) is
//! built from one together with a seed, which decides what is in each room. So one floorplan is
//! enough for many ships.

use glam::{Vec2, vec2};
use serde::{Deserialize, Serialize};

use crate::{
    Display, DisplayKind, MachineKind, MachineSpot, OuterWay, Rect, Roof, Slat, Stairs,
    StationKind, StationSpot,
};

/// What a room is for. That decides what is put into it, and how it is decorated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RoomKind {
    /// Corridors, halls and landings. Stays empty.
    Corridor,
    /// The helm and the radar, with their displays.
    Bridge,
    /// The battery.
    Engineering,
    LifeSupport,
    /// The seat for the closest turret that has none yet.
    Gunnery,
    /// The healing tube and the clone printer.
    Medbay,
    /// Bunks and a locker.
    Quarters,
    Cargo,
    /// Stays empty. Players will install new systems here while they play. TODO: so far it is only a name.
    EmptySystem,
}

impl RoomKind {
    pub const ALL: [Self; 9] = [
        Self::Corridor,
        Self::Bridge,
        Self::Engineering,
        Self::LifeSupport,
        Self::Gunnery,
        Self::Medbay,
        Self::Quarters,
        Self::Cargo,
        Self::EmptySystem,
    ];
}

/// What a wall is made of. The numbers and looks are placeholders. From weak to strong: where rooms
/// want different ones, their shared wall is the stronger one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum WallKind {
    /// Thin, and quickly broken.
    Partition,
    #[default]
    Standard,
    Reinforced,
}

impl WallKind {
    pub const ALL: [Self; 3] = [Self::Partition, Self::Standard, Self::Reinforced];
}

/// Only visual for now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FloorKind {
    #[default]
    Plates,
    Grating,
    Tiles,
    Carpet,
}

impl FloorKind {
    pub const ALL: [Self; 4] = [Self::Plates, Self::Grating, Self::Tiles, Self::Carpet];
}

/// What a surface looks like. Only visual. The client draws them, by these numbers: `materials.wgsl`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Material {
    /// Just a colour.
    Plain = 0,
    /// Painted plates, in the colour of what they are on and as worn as that is.
    WornMetal = 1,
    /// Some of the paint is left.
    Rust = 2,
    Steel = 3,
    Verdigris = 4,
    Brass = 5,
    Bone = 6,
    Flesh = 7,
    Chitin = 8,
    StainedGlass = 9,
    Wax = 10,
    Ember = 11,
    Concrete = 12,
    GlassBlocks = 13,
    Planks = 14,
    Graffiti = 15,
    Moss = 16,
    Rug = 17,
    Mosaic = 18,
    TreadPlate = 19,
    ScrapedPaint = 20,
    PeelingPlaster = 21,
    Mould = 22,
    CrackedPaint = 23,
    StationTiles = 24,
    RustSheet = 25,
    MetalStrips = 26,
    PinkPlaster = 27,
}

impl Material {
    pub const ALL: [Self; 28] = [
        Self::Plain,
        Self::WornMetal,
        Self::Rust,
        Self::Steel,
        Self::Verdigris,
        Self::Brass,
        Self::Bone,
        Self::Flesh,
        Self::Chitin,
        Self::StainedGlass,
        Self::Wax,
        Self::Ember,
        Self::Concrete,
        Self::GlassBlocks,
        Self::Planks,
        Self::Graffiti,
        Self::Moss,
        Self::Rug,
        Self::Mosaic,
        Self::TreadPlate,
        Self::ScrapedPaint,
        Self::PeelingPlaster,
        Self::Mould,
        Self::CrackedPaint,
        Self::StationTiles,
        Self::RustSheet,
        Self::MetalStrips,
        Self::PinkPlaster,
    ];
}

/// The colour of the ceiling lights.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LightKind {
    #[default]
    White,
    Warm,
    Red,
    Dim,
}

impl LightKind {
    pub const ALL: [Self; 4] = [Self::White, Self::Warm, Self::Red, Self::Dim];
}

/// What a room is made of.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finish {
    pub wall: WallKind,
    pub floor: FloorKind,
    pub light: LightKind,
    /// How worn everything is, 0..1.
    pub wear: f32,
}

impl Default for Finish {
    fn default() -> Self {
        let (wall, floor, light) = Default::default();
        Self { wall, floor, light, wear: 0.6 }
    }
}

impl RoomKind {
    /// For rooms that don't say what they are made of. Placeholders.
    pub fn finish(self) -> Finish {
        use {FloorKind::*, LightKind::*, WallKind::*};
        let (wall, floor, light, wear) = match self {
            Self::Corridor => (Standard, Plates, White, 0.65),
            Self::Bridge => (Reinforced, Plates, White, 0.4),
            Self::Engineering => (Reinforced, Grating, Red, 0.85),
            Self::LifeSupport => (Standard, Grating, White, 0.6),
            Self::Gunnery => (Reinforced, Plates, Dim, 0.7),
            Self::Medbay => (Standard, Tiles, White, 0.2),
            Self::Quarters => (Partition, Carpet, Warm, 0.45),
            Self::Cargo => (Standard, Plates, Dim, 0.8),
            Self::EmptySystem => (Standard, Grating, Dim, 0.75),
        };
        Finish { wall, floor, light, wear }
    }
}

/// Something that stands around. It is solid, but does nothing.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Prop {
    pub kind: PropKind,
    pub shape: Slat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PropKind {
    Crate,
    Bunk,
    Locker,
}

impl PropKind {
    pub const ALL: [Self; 3] = [Self::Crate, Self::Bunk, Self::Locker];
}

/// Of an outline, and the edge from here to the next corner.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Corner {
    pub at: Vec2,
    /// How much the edge turns to the left on the way to the next corner, in radians. 0 is straight.
    pub bend: f32,
}

/// Outlines are counter-clockwise, in metres, with the bow at +Y.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Floorplan {
    pub name: String,
    /// The hull. Convex, and the same on all decks.
    pub outline: Vec<Corner>,
    pub hull: WallKind,
    /// From the top down.
    pub decks: Vec<DeckPlan>,
    pub stairs: Vec<Stairs>,
    /// Rungs and stairs on the outside of the hull.
    pub outer_ways: Vec<OuterWay>,
    pub roof: Roof,
    /// Every ship has at least these. A kind can be in it more than once.
    pub needs: Vec<RoomKind>,
}

/// There are walls along the hull and around all rooms. Rooms next to each other share a wall. What is left
/// between them becomes corridors by itself, see `Floorplan::corridors`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeckPlan {
    pub rooms: Vec<RoomPlan>,
    pub openings: Vec<Opening>,
    /// Walls that are something else than the rooms next to them say.
    pub walls: Vec<WallChoice>,
    /// Segments of wall that look different. It doesn't change how strong they are.
    pub materials: Vec<WallMaterial>,
    /// On the outside of the hull.
    pub mounts: Vec<Mount>,
    /// Placed by hand. What rooms get because of their kind is put around them.
    pub props: Vec<Prop>,
    /// Also placed by hand.
    pub fittings: Vec<Fitting>,
}

/// Something in a room that has a use.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Fitting {
    /// But no lockers: props that are lockers work by themselves.
    Station(StationSpot),
    Display(Display),
    /// A battery or life support. The others are mounts.
    Machine(MachineSpot),
}

impl Fitting {
    /// One of each, of the usual size. Those for turrets are for the first one.
    pub fn all() -> Vec<Self> {
        let station = |kind| Self::Station(StationSpot { kind, pos: Vec2::ZERO });
        let display = |kind, x: f32, y: f32| {
            Self::Display(Display { kind, rect: Rect::new(vec2(-x, -y) * 0.5, vec2(x, y) * 0.5) })
        };
        let machine = |kind, x, y| {
            let shape = Slat { middle: Vec2::ZERO, along: Vec2::X, half: vec2(x, y) * 0.5 };
            Self::Machine(MachineSpot { kind, shape })
        };
        vec![
            station(StationKind::Helm),
            display(DisplayKind::Telemetry, 3.4, 1.7),
            station(StationKind::Radar),
            display(DisplayKind::EnvironmentMap, 2.6, 2.6),
            display(DisplayKind::ShipMap, 3.0, 2.6),
            station(StationKind::Turret(0)),
            display(DisplayKind::GunRadar(0), 1.9, 1.9),
            station(StationKind::Healer),
            station(StationKind::Printer),
            display(DisplayKind::Air, 1.8, 1.0),
            machine(MachineKind::Battery, 2.4, 1.4),
            machine(MachineKind::LifeSupport, 2.2, 1.2),
        ]
    }

    /// Where it usually is. People can put it anywhere.
    pub fn room(&self) -> RoomKind {
        match self {
            Self::Station(station) => match station.kind {
                StationKind::Helm | StationKind::Radar => RoomKind::Bridge,
                StationKind::Turret(_) => RoomKind::Gunnery,
                StationKind::Healer | StationKind::Printer => RoomKind::Medbay,
                StationKind::Locker => RoomKind::Quarters,
            },
            Self::Display(display) => match display.kind {
                DisplayKind::Telemetry | DisplayKind::ShipMap | DisplayKind::EnvironmentMap => {
                    RoomKind::Bridge
                }
                DisplayKind::GunRadar(_) => RoomKind::Gunnery,
                DisplayKind::Air => RoomKind::LifeSupport,
            },
            Self::Machine(machine) => match machine.kind {
                MachineKind::LifeSupport => RoomKind::LifeSupport,
                _ => RoomKind::Engineering,
            },
        }
    }

    /// Its middle.
    pub fn at(&self) -> Vec2 {
        self.shape().middle
    }

    /// What it covers. For stations, that is where people stand.
    pub fn shape(&self) -> Slat {
        match self {
            Self::Station(StationSpot { pos, .. }) => {
                Slat { middle: *pos, along: Vec2::X, half: Vec2::splat(0.4) }
            }
            Self::Display(display) => display.rect.into(),
            Self::Machine(machine) => machine.shape,
        }
    }

    pub fn move_to(&mut self, at: Vec2) {
        match self {
            Self::Station(station) => station.pos = at,
            Self::Display(Display { rect, .. }) => {
                let half = rect.size() * 0.5;
                *rect = Rect::new(at - half, at + half);
            }
            Self::Machine(machine) => machine.shape.middle = at,
        }
    }

    /// By 90 degrees to the left. What is on displays always faces the same way, and so do stations.
    pub fn turn(&mut self) {
        match self {
            Self::Station(_) => {}
            Self::Display(Display { rect, .. }) => {
                let (middle, half) = (rect.center(), rect.size().perp().abs() * 0.5);
                *rect = Rect::new(middle - half, middle + half);
            }
            Self::Machine(machine) => machine.shape.along = machine.shape.along.perp(),
        }
    }

    /// The number of the turret that it is for.
    pub fn turret(&mut self) -> Option<&mut u8> {
        match self {
            Self::Station(StationSpot { kind: StationKind::Turret(number), .. })
            | Self::Display(Display { kind: DisplayKind::GunRadar(number), .. }) => Some(number),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomPlan {
    /// Doesn't have to be convex. Along the hull it has the same edges, with the same `bend`.
    pub outline: Vec<Corner>,
    /// The seed picks one of these. With only one, the room is always that, and without any it is a corridor.
    pub can_be: Vec<Choice>,
    /// `None` is what is usual for the kind of room that it becomes.
    pub finish: Option<Finish>,
    /// `None` looks like its `FloorKind` usually does.
    pub floor: Option<Material>,
    /// Only what is in the floorplan is in it, and lights. Otherwise it gets what belongs into its kind of room, around
    /// what is there already.
    pub handmade: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WallChoice {
    /// It belongs to the closest wall, between the two closest places where that meets others.
    pub at: Vec2,
    /// Without one there is no wall: it only says where one room ends and the next one starts. Only
    /// between rooms, as the hull has to be closed.
    pub kind: Option<WallKind>,
}

/// For one side of a single segment of wall, as each side belongs to another room. Later ones replace
/// earlier ones.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WallMaterial {
    /// It belongs to the closest segment. Where those are can be seen in the `Layout`.
    pub at: Vec2,
    /// Any direction that is on the side that gets it.
    pub facing: Vec2,
    pub material: Material,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub kind: RoomKind,
    /// How likely it is compared to the others, like 30 and 70. More than 0. Ships always get what
    /// they need, which makes those kinds more likely.
    pub weight: f32,
}

/// A part of a wall that is something else.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opening {
    pub kind: OpeningKind,
    /// Its middle. It belongs to the closest wall.
    pub at: Vec2,
    /// On curves, it covers the whole segments of wall whose middle is in it. Hatches are narrower than this
    /// where their wall is too short. See `fitted`.
    pub width: f32,
}

impl Opening {
    /// Hatches and doors don't get narrower than this by themselves, so that people still fit.
    pub const SHORTEST_HATCH: f32 = 1.5;
    pub const SHORTEST_DOOR: f32 = 1.2;

    /// How wide it is in a straight wall of this length. None if it doesn't fit.
    pub fn fitted(&self, wall: f32) -> Option<f32> {
        const SLACK: f32 = 0.01;
        let shortest = match self.kind {
            OpeningKind::Hatch => Self::SHORTEST_HATCH,
            OpeningKind::Door => Self::SHORTEST_DOOR,
            OpeningKind::Window | OpeningKind::Screen { .. } => f32::INFINITY,
        };
        let shrinks = wall > shortest - SLACK;
        (shrinks || self.width <= wall + SLACK).then_some(self.width.min(wall))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum OpeningKind {
    Door,
    Window,
    /// Out through the hull, where that is straight and along X or Y.
    Hatch,
    /// A wall that shows what a camera on the hull sees, as if it was a window. See `Screen`.
    Screen {
        /// The number of a `MachineKind::Camera` among the mounts of any deck. Several screens can show
        /// the same one.
        camera: u8,
        /// Where the people who look at it are: any direction that is on their side of the wall.
        facing: Vec2,
    },
}

impl OpeningKind {
    /// Screens start with the first camera, and facing the bow.
    pub const ALL: [Self; 4] =
        [Self::Door, Self::Window, Self::Hatch, Self::Screen { camera: 0, facing: Vec2::Y }];
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mount {
    /// An engine, camera, turret or thruster. Ships without any thrusters get some by themselves.
    pub kind: MachineKind,
    /// It goes to the closest point of the hull, facing outwards.
    pub at: Vec2,
}

#[cfg(feature = "files")]
impl Floorplan {
    /// A freighter with two decks and slanted, partly round sides. Only the bridge, the halls and the
    /// large cargo bay are always the same.
    pub fn demo() -> Self {
        let file = include_str!("../../../res/ships/freighter.json");
        Self::from_file(file).expect("the freighter can be read")
    }
}
