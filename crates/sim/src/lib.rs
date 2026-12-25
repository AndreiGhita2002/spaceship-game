//! Game state and rules. No rendering, IO or clocks: see AGENTS.md for why.

mod geom;
mod layout;
pub mod megastructure;
mod ship;
mod world;

pub use geom::Rect;
pub use layout::{Block, BlockKind, DECK_HEIGHT, Deck, ShipLayout, Stairs, Station, StationKind};
pub use ship::Ship;
pub use world::*;

/// Simulation steps per second.
pub const TICK_RATE: u32 = 60;
/// Seconds per simulation step.
pub const DT: f32 = 1.0 / TICK_RATE as f32;
