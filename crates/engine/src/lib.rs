//! The parts of the game that would be the same in any other game: entities and components, and
//! playing over a network. It knows nothing about spaceships.

pub mod ecs;
pub mod net;

pub use ecs::{Component, Entity, Has, Join, Store, StorePatch};
pub use net::{PlayerId, Simulation};
