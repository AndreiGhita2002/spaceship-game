//! Open space, with some rocks drifting around.

use glam::vec2;

use super::{BiomeRules, Edge, Lead};
use crate::Biome;

pub static RULES: BiomeRules = BiomeRules {
    name: "outside",
    title: "Outside",
    description: "Open space with occasional drifting rocks.",
    flavour: "",
    size: vec2(800.0, 800.0),
    edge: Edge::Pull,
    debris: true,
    breathable: false,
    exits: 1..=1,
    leads: &[Lead::to(Biome::MaintenanceAccess)],
    fill: |_| {},
};
