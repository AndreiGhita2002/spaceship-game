//! The components that things in the world are made of.

use std::{ops::Deref, sync::Arc};

use engine::{Entity, PlayerId, components, whole_components};
use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::{
    Anatomy, Body, Bullet, Burrow, Debris, Feet, Frame, Hatch, Layout, Locker, Machine, Mind,
    NavMesh, NavPoint, Parts, Piece, Printer, Radar, Ship, Shooting, Slat, StationKind, Tunnels,
    Turret, Walls,
    megastructure::{Column, Obstacle},
    shapes::Shape,
};

components! {
    /// Everything in the world. An entity is a
    /// - ship: `Frame`, `Structure`, `Walls`, `Ship`, `Radar`
    /// - surface to walk on: `Frame`, `Structure`, `Walls`
    /// - person or creature: `Place`, `Anatomy`, `Parts`, `Body`, `Feet`, and `Crew` or `Npc`
    /// - enemy: like a person, with all of `Crew`, `Npc` and `Mind`
    /// - severed part: `Anatomy`, `Parts`, `Piece`, and `Place` unless someone carries it
    /// - station: `Place`, `Station`, and `Printer` or `Locker` for those
    /// - hatch or door: `Place`, `Door`
    /// - engine, battery and so on: `Place`, `Machine`, and `Turret` and `Radar` for turrets
    /// - obstacle: `Column`, `Obstacle` or `Debris`
    /// - bullet: `Bullet`
    pub struct Entities, EntitiesPatch {
        frames: Frame,
        structures: Structure,
        walls: Walls,
        ships: Ship,
        radars: Radar,
        places: Place,
        anatomies: Anatomy,
        parts: Parts,
        bodies: Body,
        feet: Feet,
        pieces: Piece,
        crews: Crew,
        npcs: Npc,
        minds: Mind,
        stations: Station,
        doors: Door,
        machines: Machine,
        turrets: Turret,
        printers: Printer,
        lockers: Locker,
        columns: Column,
        obstacles: Obstacle,
        debris: Debris,
        bullets: Bullet,
    }
}

// `Radar` and `Feet` have their own way.
whole_components!(
    Frame, Structure, Walls, Ship, Place, Anatomy, Parts, Body, Piece, Crew, Npc, Mind, Station,
    Door, Machine, Turret, Printer, Locker, Column, Obstacle, Debris, Bullet,
);

/// Where something is: on one of the entities with a `Structure`, relative to its `Frame`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub on: Entity,
    /// Index into `Layout::decks`.
    pub deck: usize,
    pub pos: Vec2,
}

impl Place {
    /// Without what it is on.
    pub fn point(&self) -> NavPoint {
        NavPoint { deck: self.deck, pos: self.pos }
    }

    pub fn at(self, NavPoint { deck, pos }: NavPoint) -> Self {
        Self { on: self.on, deck, pos }
    }
}

/// Floors and walls. They never change, so all copies of the world share them. Damage is in `Walls`.
/// Only the layout is sent and saved, as everything else is made from it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(from = "Layout", into = "Layout")]
pub struct Structure(Arc<Plan>);

#[derive(Debug, PartialEq)]
pub struct Plan {
    pub layout: Layout,
    /// Where people can walk.
    pub nav: NavMesh,
    /// The floor of each deck in convex pieces, for drawing it.
    pub floors: Vec<Vec<Shape>>,
    /// What others bump into, in convex pieces.
    pub(crate) shell: Vec<Shape>,
    /// Walls of floors that are dug into something.
    pub tunnels: Option<Tunnels>,
}

impl From<Layout> for Structure {
    fn from(layout: Layout) -> Self {
        Self::new(layout)
    }
}

impl From<Structure> for Layout {
    fn from(structure: Structure) -> Self {
        structure.layout.clone()
    }
}

impl Structure {
    /// From the closest part of it, seen from above. In its own space.
    pub fn distance(&self, pos: Vec2) -> f32 {
        match &self.layout.burrow {
            Some(burrow) => {
                burrow.all_floors().map(|floor| floor.distance(pos)).fold(f32::INFINITY, f32::min)
            }
            None => Slat::from(self.layout.hull).distance(pos),
        }
    }

    pub fn new(layout: Layout) -> Self {
        let floors = (0..layout.decks.len()).map(|deck| layout.floor(deck)).collect();
        let (nav, shell) = (layout.nav_mesh(), layout.shell());
        let tunnels = layout.burrow.as_ref().map(Burrow::tunnels);
        Self(Arc::new(Plan { layout, nav, floors, shell, tunnels }))
    }
}

impl Deref for Structure {
    type Target = Plan;

    fn deref(&self) -> &Plan {
        &self.0
    }
}

impl PartialEq for Structure {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Item {
    Pistol,
    Rifle,
    Shotgun,
    /// Repairs walls and machines.
    Wrench,
    /// On the hull. Nobody carries it, it only says what shells came from. See `Turret`.
    Turret,
}

impl Item {
    /// How many it takes to use it well. Fewer make it harder, but never impossible.
    pub fn hands(self) -> usize {
        match self {
            Self::Rifle | Self::Shotgun => 2,
            Self::Pistol | Self::Wrench => 1,
            Self::Turret => 0,
        }
    }
}

pub const INVENTORY_SLOTS: usize = 5;
/// This slot is always empty, for putting things away.
pub const HANDS: usize = 0;

/// Someone who carries things.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Crew {
    /// Who controls them, if anyone.
    pub player: Option<PlayerId>,
    /// Which colour players wear, of those that the client has.
    pub suit: u8,
    pub inventory: [Option<Item>; INVENTORY_SLOTS],
    pub selected: usize,
    /// A severed part, held in both hands instead of an item.
    pub carrying: Option<Entity>,
    pub shooting: Shooting,
}

impl Crew {
    pub fn held(&self) -> Option<Item> {
        self.inventory[self.selected].filter(|_| self.carrying.is_none())
    }

    pub fn hands_needed(&self) -> usize {
        if self.carrying.is_some() { 2 } else { self.held().map_or(0, Item::hands) }
    }
}

/// Walks back and forth between two places, wherever they are on what it stands on. See `Mind` for enemies.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Npc {
    pub patrol: [NavPoint; 2],
    pub target: usize,
    /// Corners left on the way to the target. Empty before setting off.
    pub path: Vec<NavPoint>,
    /// Compared to how fast its body can go.
    pub pace: f32,
    /// How many seconds they stay at each end and look around, and until which tick.
    pub rest: f32,
    pub rests_until: u64,
}

/// Used by one person at a time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Station {
    pub kind: StationKind,
    pub user: Option<Entity>,
}

/// A hatch or a door in a street, that can be opened and closed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Door {
    pub kind: DoorKind,
    /// Its number in the navmesh.
    pub gate: u16,
    /// Is it opening or open, or closing or closed?
    pub opening: bool,
    /// 0 is closed, 1 is open.
    pub open: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum DoorKind {
    /// Folds down to become a ramp.
    Hatch(Hatch),
    /// Two halves that slide into the walls. Its `along` goes from wall to wall.
    Split(Slat),
}

impl DoorKind {
    /// The gap in the wall, or all of the door when it is shut.
    pub fn shape(&self) -> Slat {
        match self {
            Self::Hatch(hatch) => hatch.rect.into(),
            Self::Split(shape) => *shape,
        }
    }

    /// Seconds to open or close.
    pub fn time(&self) -> f32 {
        match self {
            Self::Hatch(_) => 1.2,
            Self::Split(_) => 1.0,
        }
    }

    /// From how far away people can use it. Hatches can also be worked from the other side of a gap.
    pub fn range(&self) -> f32 {
        match self {
            Self::Hatch(_) => 2.6,
            Self::Split(_) => 1.6,
        }
    }
}

/// Split doors unlock for this part of the time, and only then move.
const UNLOCKING: f32 = 0.3;
/// People fit through split doors when they are this far open.
const WIDE_ENOUGH: f32 = 0.75;
/// In front of split doors, people closer than this are in the way.
const IN_THE_WAY: f32 = 0.24;

impl Door {
    pub fn new(kind: DoorKind, gate: u16) -> Self {
        Self { kind, gate, opening: false, open: 0.0 }
    }

    /// Of a split door: how far its lock has turned.
    pub fn unlocked(&self) -> f32 {
        (self.open / UNLOCKING).min(1.0)
    }

    /// Of a split door: how far its halves have moved into the walls.
    pub fn apart(&self) -> f32 {
        let moved = ((self.open - UNLOCKING) / (1.0 - UNLOCKING)).clamp(0.0, 1.0);
        moved * moved * (3.0 - 2.0 * moved)
    }

    pub fn lets_through(&self) -> bool {
        match self.kind {
            DoorKind::Hatch(_) => self.open >= 1.0,
            DoorKind::Split(_) => self.apart() >= WIDE_ENOUGH,
        }
    }

    /// What is in the way of sight and bullets now.
    pub fn solid(&self) -> impl Iterator<Item = Slat> + use<> {
        let parts = match self.kind {
            DoorKind::Hatch(hatch) => [(self.open < 0.35).then(|| hatch.rect.into()), None],
            DoorKind::Split(shape) => [-1.0, 1.0].map(|side| {
                let left = (1.0 - self.apart()) * 0.5;
                let middle = shape.middle + shape.along * shape.half.x * (1.0 - left) * side;
                let half = Vec2::new(shape.half.x * left, shape.half.y);
                (left > 1e-3).then_some(Slat { middle, half, ..shape })
            }),
        };
        parts.into_iter().flatten()
    }

    /// Where nobody may be while it closes.
    pub fn passage(&self) -> Slat {
        match self.kind {
            DoorKind::Hatch(hatch) => hatch.passage().into(),
            DoorKind::Split(shape) => {
                Slat { half: shape.half + Vec2::new(0.0, IN_THE_WAY), ..shape }
            }
        }
    }
}
