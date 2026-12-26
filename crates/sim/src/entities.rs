//! The components that things in the world are made of.

use std::{ops::Deref, sync::Arc};

use engine::{Entity, PlayerId, components, whole_components};
use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::{
    Debris, Frame, Hatch, Layout, NavMesh, NavPoint, Radar, Ship, StationKind,
    megastructure::Column,
};

components! {
    /// Everything in the world. An entity is a
    /// - ship: `Frame`, `Structure`, `Ship`, `Radar`
    /// - surface to walk on: `Frame`, `Structure`
    /// - person: `Place`, `Body`, `Health`, and `Crew` or `Npc`
    /// - station: `Place`, `Station`
    /// - hatch: `Place`, `Door`
    /// - obstacle: `Column` or `Debris`
    pub struct Entities, EntitiesPatch {
        frames: Frame,
        structures: Structure,
        ships: Ship,
        radars: Radar,
        places: Place,
        bodies: Body,
        healths: Health,
        crews: Crew,
        npcs: Npc,
        stations: Station,
        doors: Door,
        columns: Column,
        debris: Debris,
    }
}

// `Radar` has its own way.
whole_components!(
    Frame, Structure, Ship, Place, Body, Health, Crew, Npc, Station, Door, Column, Debris,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Body {
    pub radius: f32,
    /// Angle from +X, relative to the frame it is on.
    pub facing: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Health {
    pub now: f32,
    pub max: f32,
}

impl Health {
    pub fn full(max: f32) -> Self {
        Self { now: max, max }
    }

    /// The dead stay in the world as corpses.
    pub fn alive(&self) -> bool {
        self.now > 0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Item {
    Wrench,
    Gun,
    Scanner,
    Medkit,
    Flare,
}

pub const INVENTORY_SLOTS: usize = 5;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Crew {
    pub player: PlayerId,
    pub inventory: [Option<Item>; INVENTORY_SLOTS],
    pub selected: Option<usize>,
    /// First tick at which the gun can fire again.
    pub gun_ready_at: u64,
}

impl Crew {
    pub fn held(&self) -> Option<Item> {
        self.selected.and_then(|slot| self.inventory[slot])
    }
}

/// Walks back and forth between two places, wherever they are on what it stands on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Npc {
    pub patrol: [NavPoint; 2],
    pub target: usize,
    /// Corners left on the way to the target. Empty before setting off.
    pub path: Vec<NavPoint>,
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
