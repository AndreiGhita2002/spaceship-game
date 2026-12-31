//! Passages for whoever kept the megastructure running. Everything is solid apart from the void of `Passages`. Its streets
//! and rooms are made in `networks.rs`.

use glam::vec2;

use super::{BiomeRules, Edge, Lead, Passages, Sketch};
use crate::Biome;

pub static RULES: BiomeRules = BiomeRules {
    name: "maintenance_access",
    title: "Maintenance Access",
    description: "A cramped area with dense rooms and shafts, and occasional large open voids.",
    flavour: "A series of maintenance tunnels and access routes.",
    size: vec2(600.0, 600.0),
    edge: Edge::Solid,
    debris: false,
    breathable: true,
    exits: 1..=3,
    leads: &[Lead::to(Biome::Outside), Lead::to(Biome::MaintenanceAccess)],
    fill,
};

fn fill(sketch: &mut Sketch) {
    sketch.fill_solid(&Passages::without_streets(sketch.node).cells);
}
