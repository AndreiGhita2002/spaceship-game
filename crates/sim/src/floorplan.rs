//! Floorplans: how ships are described by people, in code or with the editor. A ship (`Layout`) is
//! built from one together with a seed, which decides what is in each room. So one floorplan is
//! enough for many ships.

use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::{MachineKind, Slat, Stairs};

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
}

impl RoomKind {
    pub const ALL: [Self; 8] = [
        Self::Corridor,
        Self::Bridge,
        Self::Engineering,
        Self::LifeSupport,
        Self::Gunnery,
        Self::Medbay,
        Self::Quarters,
        Self::Cargo,
    ];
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
pub struct Corner {
    pub at: Vec2,
    /// How much the edge turns to the left on the way to the next corner, in radians. 0 is straight.
    pub bend: f32,
}

/// Outlines are counter-clockwise, in metres, with the bow at +Y.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Floorplan {
    pub name: String,
    /// The hull. Convex, and the same on all decks.
    pub outline: Vec<Corner>,
    /// From the top down.
    pub decks: Vec<DeckPlan>,
    pub stairs: Vec<Stairs>,
    /// Every ship has at least these. A kind can be in it more than once.
    pub needs: Vec<RoomKind>,
}

/// There are walls along the hull and around all rooms. Rooms next to each other share a wall.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DeckPlan {
    pub rooms: Vec<RoomPlan>,
    pub openings: Vec<Opening>,
    /// On the outside of the hull.
    pub mounts: Vec<Mount>,
    /// Placed by hand. What rooms get because of their kind is put around them.
    pub props: Vec<Prop>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoomPlan {
    /// Doesn't have to be convex. Along the hull it has the same edges, with the same `bend`.
    pub outline: Vec<Corner>,
    /// The seed picks one of these.
    pub can_be: Vec<RoomKind>,
}

/// A part of a wall that is something else.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Opening {
    pub kind: OpeningKind,
    /// Its middle. It belongs to the closest wall.
    pub at: Vec2,
    /// On curves, it covers the whole segments of wall whose middle is in it.
    pub width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OpeningKind {
    Door,
    Window,
    /// Out through the hull, where that is straight and along X or Y.
    Hatch,
}

impl OpeningKind {
    pub const ALL: [Self; 3] = [Self::Door, Self::Window, Self::Hatch];
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mount {
    /// An engine, camera or turret.
    pub kind: MachineKind,
    /// It goes to the closest point of the hull, facing outwards.
    pub at: Vec2,
}
