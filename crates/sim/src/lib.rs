//! Game state and rules. No rendering, IO or clocks: see AGENTS.md for why.

mod body;
pub mod creatures;
mod debris;
mod entities;
mod frame;
mod geom;
mod guns;
mod input;
mod layout;
mod limbs;
pub mod megastructure;
mod nav;
mod pose;
mod radar;
mod rng;
mod ship;
mod surroundings;
mod systems;
mod world;

pub use body::{
    Anatomy, Body, BodyPlan, Bone, Crouch, Feet, Foot, PartPlan, Parts, Phase, Piece, Posture,
    Role, Stance, Tumble,
};
pub use debris::{Debris, DebrisPart};
pub use engine::{Entity, Join, PlayerId, Simulation, Store};
pub use entities::*;
pub use frame::Frame;
pub use geom::Rect;
pub use guns::{Aim, Bullet, Gun, Shooting, Sight};
pub use input::{Event, GunNoise, PlayerInput};
pub use layout::{
    Block, BlockKind, DECK_HEIGHT, Deck, Display, DisplayKind, Hatch, Layout, Stairs, StationKind,
    StationSpot,
};
pub use megastructure::{Biome, Column};
pub use nav::{AGENT_RADIUS, Gates, Ledge, NavLink, NavMesh, NavPoint, NavPolygon};
pub use pose::{Limb, Pose};
pub use radar::{Blip, Radar, RadarMode};
pub use rng::Rng;
pub use ship::{FlightMode, HullDamage, Ship};
pub use world::*;

/// Simulation steps per second.
pub const TICK_RATE: u32 = 60;
/// Seconds per simulation step.
pub const DT: f32 = 1.0 / TICK_RATE as f32;
/// In metres per second squared.
pub const GRAVITY: f32 = 9.8;
