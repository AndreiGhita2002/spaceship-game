//! Game state and rules. No rendering, IO or clocks: see AGENTS.md for why.

mod debris;
mod geom;
mod layout;
pub mod megastructure;
mod nav;
mod radar;
mod rng;
mod ship;
mod world;

pub use debris::{Debris, DebrisPart};
pub use geom::Rect;
pub use layout::{
    Block, BlockKind, DECK_HEIGHT, Deck, Display, DisplayKind, ShipLayout, Stairs, Station,
    StationKind,
};
pub use megastructure::Biome;
pub use nav::{AGENT_RADIUS, NavLink, NavMesh, NavPoint, NavPolygon};
pub use radar::{Blip, Radar, RadarMode};
pub use rng::Rng;
pub use ship::{FlightMode, HullDamage, Ship};
pub use world::*;

/// Simulation steps per second.
pub const TICK_RATE: u32 = 60;
/// Seconds per simulation step.
pub const DT: f32 = 1.0 / TICK_RATE as f32;
