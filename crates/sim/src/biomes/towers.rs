//! An endless field of towers. Only there to look at: it isn't part of any run, and what is in it is in
//! `megastructure.rs`.

use glam::vec2;

use super::{BiomeRules, Edge, Lead};
use crate::Biome;

pub static RULES: BiomeRules = BiomeRules {
    name: "towers",
    title: "Towers",
    description: "Dark, dusty towers with lamps on them.",
    flavour: "",
    size: vec2(800.0, 800.0),
    edge: Edge::Endless,
    debris: true,
    breathable: true,
    // So that nobody is stuck here.
    exits: 1..=1,
    leads: &[Lead::to(Biome::Outside)],
    fill: |_| {},
};
