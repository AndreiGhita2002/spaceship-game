//! Passages for whoever kept the megastructure running. A placeholder: boxes wherever there is room.

use glam::vec2;

use super::{BiomeRules, Edge, Lead, Sketch};
use crate::{Biome, Rect};

pub static RULES: BiomeRules = BiomeRules {
    name: "maintenance_access",
    title: "Maintenance Access",
    description: "A cramped area with dense rooms and shafts, and occasional large open voids.",
    flavour: "A series of maintenance tunnels and access routes.",
    size: vec2(600.0, 600.0),
    edge: Edge::Solid,
    debris: false,
    exits: 1..=3,
    leads: &[Lead::to(Biome::Outside), Lead::to(Biome::MaintenanceAccess)],
    fill,
};

/// How many boxes it tries to add. Most don't fit.
const TRIES: usize = 120;

fn fill(sketch: &mut Sketch) {
    for _ in 0..TRIES {
        let rng = &mut sketch.rng;
        let half = vec2(rng.range(8.0, 45.0), rng.range(8.0, 45.0));
        let part = vec2(rng.unit(), rng.unit());
        let middle = sketch.bounds.min + sketch.bounds.size() * part;
        sketch.try_box(Rect { min: middle - half, max: middle + half });
    }
}
