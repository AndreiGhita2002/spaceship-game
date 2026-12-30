//! Playing together: one authoritative `Server` runs the simulation, and any number of `Client`s
//! send it their input.
//!
//! Clients don't wait for the answer. They run the same simulation themselves, and each time the
//! real state arrives, they go back to it and run their newer inputs again on top. So everything
//! reacts at once, and any mistake is gone after one round trip.
//!
//! Connections are reliable and ordered, so the server only sends what changed since last time.

mod client;
mod connection;
mod server;
#[cfg_attr(target_arch = "wasm32", path = "websocket_web.rs")]
mod websocket;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub use client::{Client, Status};
pub use connection::{Connection, Memory, memory_pair};
pub use server::Server;
pub use websocket::*;

/// A connected person. Stable across deaths, unlike their entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PlayerId(pub u32);

/// The rules and the whole state of a game.
pub trait Simulation: Clone + Serialize + DeserializeOwned {
    /// Everything a player can ask for in one tick.
    type Input: Clone + Default + Serialize + DeserializeOwned;
    /// Things that happened, for clients to show.
    type Event: Clone + Serialize + DeserializeOwned;
    /// How the state changed.
    type Patch: Serialize + DeserializeOwned;

    /// Change it whenever old clients would misunderstand the server.
    const PROTOCOL: u32;
    const TICK_RATE: u32;

    /// Advances by one tick. Players without an input do nothing.
    fn step(&mut self, inputs: &BTreeMap<PlayerId, Self::Input>) -> Vec<Self::Event>;
    fn join(&mut self, player: PlayerId);
    fn leave(&mut self, player: PlayerId);

    fn diff(&self, old: &Self) -> Self::Patch;
    fn apply(&mut self, patch: Self::Patch);

    /// Whose input made this happen? They have already predicted it.
    fn caused_by(&self, event: &Self::Event) -> Option<PlayerId>;

    /// What is left of an input when it is repeated: held keys, but not presses.
    fn held(input: &Self::Input) -> Self::Input;
    /// Two inputs in one tick: the newer one, with the presses of both.
    fn merge(older: &Self::Input, newer: &Self::Input) -> Self::Input;
    /// Removes the things that only the owner of the server may do, like cheating.
    fn restrict(input: &mut Self::Input);
}

/// Why a server refuses clients with another `Simulation::PROTOCOL`. Clients recognise it by this text, so
/// that old and new ones still understand each other. Don't change it.
pub const OTHER_VERSION: &str = "The server runs another version of the game";

#[derive(Serialize, Deserialize)]
enum ToServer<I> {
    /// Has to come first.
    Hello { protocol: u32 },
    /// One for every tick, with increasing numbers.
    Input { number: u32, input: I },
}

#[derive(Serialize, Deserialize)]
enum ToClient<S, P, I, E> {
    Welcome {
        player: PlayerId,
        trusted: bool,
        state: S,
    },
    Refused(String),
    Update {
        /// Number of the last of this client's inputs that is in the state.
        done: u32,
        patch: P,
        /// What everyone is doing, to guess what they do next.
        inputs: Vec<(PlayerId, I)>,
        events: Vec<E>,
    },
}

type ToClientOf<S> =
    ToClient<S, <S as Simulation>::Patch, <S as Simulation>::Input, <S as Simulation>::Event>;

fn encode(message: &impl Serialize) -> Vec<u8> {
    postcard::to_stdvec(message).expect("messages can always be encoded")
}
