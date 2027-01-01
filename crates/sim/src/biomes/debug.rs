//! Nothing at all, for testing. It is not part of normal runs, so nothing may lead here.

use glam::vec2;

use super::{BiomeRules, Edge, Lead};
use crate::Biome;

pub static RULES: BiomeRules = BiomeRules {
    name: "debug",
    title: "Debug",
    description: "An empty void for testing.",
    flavour: "",
    size: vec2(300.0, 300.0),
    edge: Edge::Pull,
    debris: false,
    breathable: false,
    exits: 1..=1,
    leads: &[Lead::to(Biome::Outside), Lead::to(Biome::MaintenanceAccess)],
    fill: |_| {},
};
