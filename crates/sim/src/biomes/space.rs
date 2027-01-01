//! Next to the megastructure. Only there to look at: it isn't part of any run, and what is in it is in
//! `megastructure.rs`.

use glam::vec2;

use super::{BiomeRules, Edge, Lead};
use crate::Biome;

pub static RULES: BiomeRules = BiomeRules {
    name: "space",
    title: "Space",
    description: "Beside a wall of the megastructure, with nothing but stars beyond.",
    flavour: "Out in the infinite void of space.",
    size: vec2(800.0, 800.0),
    edge: Edge::Endless,
    debris: true,
    breathable: false,
    // So that nobody is stuck here.
    exits: 1..=1,
    leads: &[Lead::to(Biome::Outside)],
    fill: |_| {},
};
