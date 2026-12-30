//! For the biomes that are only there to look at. What is in them is in `megastructure.rs`.

use glam::vec2;

use super::{BiomeRules, Edge, Lead};
use crate::Biome;

pub static RULES: BiomeRules = BiomeRules {
    size: vec2(800.0, 800.0),
    edge: Edge::Endless,
    debris: true,
    // They aren't part of any run, but nobody should be stuck there.
    exits: 1..=1,
    leads: &[Lead::to(Biome::Outside)],
    fill: |_| {},
};
