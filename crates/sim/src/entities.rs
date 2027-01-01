//! The components that things in the world are made of.

use std::{ops::Deref, sync::Arc};

use engine::{Entity, PlayerId, components, whole_components};
use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::{
    Anatomy, Body, Bullet, Burrow, Debris, Feet, Frame, Hatch, Layout, Locker, Machine, Mind,
    NavMesh, NavPoint, OuterShape, Parts, Piece, Printer, Radar, Roof, RoofShape, Rope, Route,
    Ship, Shooting, Slat, StationKind, Tunnels, Turret, Walls,
    megastructure::{Column, Obstacle},
    shapes::Shape,
    space::Solids,
};

components! {
    /// Everything in the world. An entity is a
    /// - ship: `Frame`, `Structure`, `Walls`, `Ship`, `Radar`
    /// - surface to walk on: `Frame`, `Structure`, `Walls`
    /// - person or creature: `Place`, `Anatomy`, `Parts`, `Body`, `Feet`, and `Crew` or `Npc`
    /// - person who is tied in: also `Rope`
    /// - enemy: like a person, with all of `Crew`, `Npc` and `Mind`
    /// - severed part: `Anatomy`, `Parts`, `Piece`, and `Place` unless someone carries it
    /// - station: `Place`, `Station`, and `Printer` or `Locker` for those
    /// - hatch: `Place`, `Door`
    /// - door inside of a ship: `Place`, `SlidingDoor`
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
        ropes: Rope,
        npcs: Npc,
        minds: Mind,
        stations: Station,
        doors: Door,
        sliding_doors: SlidingDoor,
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
    Frame,
    Structure,
    Walls,
    Ship,
    Place,
    Anatomy,
    Parts,
    Body,
    Piece,
    Crew,
    Rope,
    Npc,
    Mind,
    Station,
    Door,
    SlidingDoor,
    Machine,
    Turret,
    Printer,
    Locker,
    Column,
    Obstacle,
    Debris,
    Bullet,
);

/// Where something is: on one of the entities with a `Structure`, relative to its `Frame`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub on: Entity,
    /// Index into `Layout::decks`, or `Layout::ROOF`.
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
    /// The floor of each deck in convex pieces, for drawing it, and which room each is in.
    pub floors: Vec<Vec<(Shape, Option<usize>)>>,
    /// What it is like up there, for walking, shooting and drawing.
    pub roof: Option<RoofShape>,
    /// Rungs and stairs on the outside.
    pub outer: Vec<OuterShape>,
    /// What is in the way of sight and bullets.
    pub(crate) solids: Solids,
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
        let (mut nav, shell) = (layout.nav_mesh(), layout.shell());
        let roof = layout.roof.as_ref().map(|roof| roof.shape(&layout.outline));
        let (beside, above) = layout.outer_floor();
        nav.add(beside);
        nav.add([roof.as_ref().map(RoofShape::floor).unwrap_or_default(), above].concat());
        let outer = layout.outer_shapes();
        let tunnels = layout.burrow.as_ref().map(Burrow::tunnels);
        let solids = Solids::new(&layout, roof.as_ref(), &outer, tunnels.as_ref());
        Self(Arc::new(Plan { layout, nav, floors, roof, outer, solids, shell, tunnels }))
    }

    /// The same with another roof, for the editor. Much faster than making all of it again.
    pub fn with_roof(&self, roof: Option<Roof>) -> Self {
        let Plan { layout, nav, floors, outer, shell, .. } = &**self;
        let shape = roof.as_ref().map(|roof| roof.shape(&layout.outline));
        let layout = Layout { roof, ..layout.clone() };
        let (mut nav, floors, shell) = (nav.without_roof(), floors.clone(), shell.clone());
        let (_, above) = layout.outer_floor();
        nav.add([shape.as_ref().map(RoofShape::floor).unwrap_or_default(), above].concat());
        let (roof, outer) = (shape, outer.clone());
        let solids = Solids::new(&layout, roof.as_ref(), &outer, None);
        Self(Arc::new(Plan { layout, nav, floors, roof, outer, solids, shell, tunnels: None }))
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

/// Walks back and forth between two places, which can be on different things. While it can't get there, it walks
/// around where it is. See `Mind` for enemies.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Npc {
    pub patrol: [Place; 2],
    pub target: usize,
    /// To the target, usually.
    pub route: Route,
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

/// A hatch that can be opened and closed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Door {
    pub hatch: Hatch,
    /// Its number in the navmesh.
    pub gate: u32,
    /// Is it opening or open, or closing or closed?
    pub opening: bool,
    /// 0 is closed, 1 is open.
    pub open: f32,
}

impl Door {
    pub fn lets_through(&self) -> bool {
        self.open >= 1.0
    }

    pub fn blocks_sight(&self) -> bool {
        self.open < 0.35
    }
}

/// Opens by itself for everyone who comes close. It is never in the way of walking, only of sight, bullets
/// and noises, so that nobody gets stuck. It has no damage.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlidingDoor {
    /// The doorway.
    pub shape: Slat,
    /// Its number among those of all decks.
    pub number: u32,
    /// Is it opening or open, or closing or closed?
    pub opening: bool,
    /// 0 is closed, 1 is open.
    pub open: f32,
}

impl SlidingDoor {
    /// Its two halves, or what of them isn't in the walls.
    pub fn panels(shape: &Slat, open: f32) -> impl Iterator<Item = Slat> + use<> {
        let (shape, half) = (*shape, shape.half.x * 0.5 * (1.0 - open));
        let panel = move |side: f32| Slat {
            middle: shape.middle + shape.along * (shape.half.x - half) * side,
            half: Vec2::new(half, shape.half.y),
            ..shape
        };
        [-1.0, 1.0].into_iter().filter(move |_| half > 1e-3).map(panel)
    }
}
