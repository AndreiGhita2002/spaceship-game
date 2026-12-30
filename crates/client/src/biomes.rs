//! How biomes look. What they are like for the game is in `biomes` of the `sim` crate.

use glam::{Vec3, vec3};
use sim::Biome;

use crate::look::Palette;

pub struct BiomeLook {
    /// For `--biome`.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub name: &'static str,
    /// For `Unseen::Flat`. Measured: the average colour of the outside with everything visible.
    pub unseen: Vec3,
    /// For `Unseen::Dimmed`: what a white surface looks like out of sight.
    pub remembered: Vec3,
    /// What the picture is pulled towards. Placeholders, until the biomes are finished.
    pub tint: Palette,
    pub scenery: Scenery,
}

/// What the shaders draw around everything. The numbers match `common.wgsl`.
#[derive(Clone, Copy)]
pub enum Scenery {
    /// Dark, with dust below.
    Abyss = 0,
    /// A plain, in the sun.
    Concrete = 1,
    /// Stars.
    Space = 2,
}

const TOWERS: BiomeLook = BiomeLook {
    name: "towers",
    unseen: vec3(0.206, 0.153, 0.166),
    remembered: vec3(0.62, 0.58, 0.66),
    tint: Palette::Ink,
    scenery: Scenery::Abyss,
};

const CONCRETE: BiomeLook = BiomeLook {
    name: "concrete",
    unseen: vec3(0.525, 0.513, 0.489),
    remembered: vec3(0.50, 0.53, 0.60),
    tint: Palette::Rust,
    scenery: Scenery::Concrete,
};

const SPACE: BiomeLook = BiomeLook {
    name: "space",
    unseen: vec3(0.449, 0.417, 0.375),
    remembered: vec3(0.50, 0.53, 0.60),
    tint: Palette::Phosphor,
    scenery: Scenery::Space,
};

/// The ones for sectors borrow the colours of others for now.
pub fn look(biome: Biome) -> BiomeLook {
    match biome {
        Biome::Towers => TOWERS,
        Biome::Concrete => CONCRETE,
        Biome::Space => SPACE,
        Biome::Debug => BiomeLook { name: "debug", ..SPACE },
        Biome::Outside => BiomeLook { name: "outside", ..SPACE },
        Biome::MaintenanceAccess => {
            BiomeLook { name: "maintenance", tint: Palette::Rust, ..TOWERS }
        }
    }
}
