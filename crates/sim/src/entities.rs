//! The components that things in the world are made of.

use std::{ops::Deref, sync::Arc};

use engine::{Entity, PlayerId, components, whole_components};
use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::{
    Anatomy, Body, Bullet, Debris, Feet, Frame, Hatch, Layout, NavMesh, NavPoint, Parts, Piece,
    Radar, Ship, Shooting, StationKind, megastructure::Column,
};

components! {
    /// Everything in the world. An entity is a
    /// - ship: `Frame`, `Structure`, `Ship`, `Radar`
    /// - surface to walk on: `Frame`, `Structure`
    /// - person or creature: `Place`, `Anatomy`, `Parts`, `Body`, `Feet`, and `Crew` or `Npc`
    /// - severed part: `Anatomy`, `Parts`, `Piece`, and `Place` unless someone carries it
    /// - station: `Place`, `Station`
    /// - hatch: `Place`, `Door`
    /// - obstacle: `Column` or `Debris`
    /// - bullet: `Bullet`
    pub struct Entities, EntitiesPatch {
        frames: Frame,
        structures: Structure,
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
        stations: Station,
        doors: Door,
        columns: Column,
        debris: Debris,
        bullets: Bullet,
    }
}

// `Radar` and `Feet` have their own way.
whole_components!(
    Frame, Structure, Ship, Place, Anatomy, Parts, Body, Piece, Crew, Npc, Station, Door, Column,
    Debris, Bullet,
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

/// Floors and walls. They never change, so all copies of the world share them.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Structure(Arc<Plan>);

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub layout: Layout,
    /// Where people can walk. Made from the layout.
    pub nav: NavMesh,
}

impl Structure {
    pub fn new(layout: Layout) -> Self {
        Self(Arc::new(Plan { nav: layout.nav_mesh(), layout }))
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
    Wrench,
    Pistol,
    Rifle,
    Shotgun,
    Scanner,
    Medkit,
    Flare,
}

impl Item {
    /// How many it takes to use it well. Fewer make it harder, but never impossible.
    pub fn hands(self) -> usize {
        match self {
            Self::Rifle | Self::Shotgun | Self::Medkit => 2,
            Self::Pistol | Self::Wrench | Self::Scanner | Self::Flare => 1,
        }
    }
}

pub const INVENTORY_SLOTS: usize = 7;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Crew {
    pub player: PlayerId,
    pub inventory: [Option<Item>; INVENTORY_SLOTS],
    pub selected: Option<usize>,
    /// A severed part, held in both hands instead of an item.
    pub carrying: Option<Entity>,
    pub shooting: Shooting,
}

impl Crew {
    pub fn held(&self) -> Option<Item> {
        self.selected.filter(|_| self.carrying.is_none()).and_then(|slot| self.inventory[slot])
    }

    pub fn hands_needed(&self) -> usize {
        if self.carrying.is_some() { 2 } else { self.held().map_or(0, Item::hands) }
    }
}

/// Walks back and forth between two places, wherever they are on what it stands on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Npc {
    pub patrol: [NavPoint; 2],
    pub target: usize,
    /// Corners left on the way to the target. Empty before setting off.
    pub path: Vec<NavPoint>,
    /// Compared to how fast its body can go.
    pub pace: f32,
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
    pub gate: u8,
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
