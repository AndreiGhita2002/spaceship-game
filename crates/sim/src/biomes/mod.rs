//! What sectors of each biome are like. Every biome has its own file with its `BiomeRules`, so that
//! nothing about one can be forgotten. How they look is in `biomes.rs` of the client.
//!
//! To add one: a name in `Biome` and `Biome::ALL`, a file here with the same name in snake_case, and a line in `Biome::rules`. Then add
//! it to the `leads` of others, or nobody gets there.

mod concrete;
mod debug;
mod docks;
mod doors;
mod furniture;
mod maintenance_access;
mod networks;
mod outside;
mod passages;
mod rooms;
mod sections;
mod space;
mod streets;
mod tools;
mod towers;

use std::ops::RangeInclusive;

use glam::{Vec2, vec2};

pub use docks::Dock;
pub use furniture::{Furniture, FurnitureKind};
pub use networks::Network;
pub use passages::{Hollow, Link, Passages};
pub use rooms::Room;
pub use streets::{District, Street, Streets};
pub use tools::SOLID_TOP;
pub(crate) use tools::Sketch;

use crate::{Biome, Rect, sector_plan::ENTRANCE};

/// Per second squared.
const EDGE_PULL: f32 = 0.5;
/// In metres per second squared. More than any engine.
const MAX_EDGE_PULL: f32 = 30.0;

pub struct BiomeRules {
    /// The same as its file, and as in `Biome`, but in snake_case. For `--biome` and the like.
    pub name: &'static str,
    /// What players read.
    pub title: &'static str,
    /// For players too, in a sentence or so.
    pub description: &'static str,
    /// Sets the mood, and says nothing that players need to know. Empty until someone writes it.
    pub flavour: &'static str,
    /// How wide and long its sectors are, in metres.
    pub size: Vec2,
    pub edge: Edge,
    /// Are there rocks drifting around the ship?
    pub debris: bool,
    /// Can people breathe outside? If not, ships lose air through holes.
    pub breathable: bool,
    /// How many exits. There are fewer if they can't all lead to different biomes.
    pub exits: RangeInclusive<u32>,
    /// Where they can lead. There has to be somewhere to go at any depth.
    pub leads: &'static [Lead],
    /// Puts things into a sector, after its exits have their places.
    pub(crate) fill: fn(&mut Sketch),
}

/// What keeps ships in a sector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// Thin ones, with the abyss behind them.
    Walls,
    /// Everything outside is solid, further than anyone can see.
    Solid,
    /// Nothing to see, but it brings them back. See `Biome::pull`.
    Pull,
    /// They can fly on forever.
    Endless,
}

/// Somewhere that an exit can lead to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lead {
    pub to: Biome,
    /// How likely it is, compared to the others.
    pub weight: u32,
    /// Only for sectors at least this deep.
    pub min_depth: u32,
}

impl Edge {
    /// How thick the walls around the sector are, if there are any.
    pub fn thickness(self) -> Option<f32> {
        match self {
            Self::Walls => Some(20.0),
            // More than `VIEW_DISTANCE` in the client, where the fog hides everything.
            Self::Solid => Some(600.0),
            Self::Pull | Self::Endless => None,
        }
    }
}

impl Lead {
    /// As likely as others, and at any depth.
    pub(crate) const fn to(to: Biome) -> Self {
        Self { to, weight: 1, min_depth: 0 }
    }
}

impl Biome {
    pub fn rules(self) -> &'static BiomeRules {
        match self {
            Self::Towers => &towers::RULES,
            Self::Concrete => &concrete::RULES,
            Self::Space => &space::RULES,
            Self::Debug => &debug::RULES,
            Self::Outside => &outside::RULES,
            Self::MaintenanceAccess => &maintenance_access::RULES,
        }
    }

    pub fn bounds(self) -> Rect {
        let size = self.rules().size;
        let min = vec2(-size.x * 0.5, -ENTRANCE);
        Rect { min, max: min + size }
    }

    /// How ships accelerate back into sectors with that kind of edge. It gets stronger further out,
    /// until engines can't keep up.
    pub(crate) fn pull(self, pos: Vec2) -> Vec2 {
        if self.rules().edge != Edge::Pull {
            return Vec2::ZERO;
        }
        let Rect { min, max } = self.bounds();
        ((pos.clamp(min, max) - pos) * EDGE_PULL).clamp_length_max(MAX_EDGE_PULL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SectorNode;

    /// Everywhere that one can get to from a biome, by any number of exits.
    fn reachable(from: Biome) -> Vec<Biome> {
        let mut found = Vec::new();
        let mut next = vec![from];
        while let Some(biome) = next.pop() {
            for lead in biome.rules().leads {
                if !found.contains(&lead.to) {
                    found.push(lead.to);
                    next.push(lead.to);
                }
            }
        }
        found
    }

    #[test]
    fn every_biome_has_a_way_out_at_any_depth() {
        for biome in Biome::ALL {
            let BiomeRules { exits: count, leads, .. } = biome.rules();
            assert!(*count.start() >= 1 && !count.is_empty(), "{biome:?}");
            assert!(leads.iter().any(|lead| lead.min_depth == 0), "{biome:?}");
            assert!(leads.iter().all(|lead| lead.weight > 0), "{biome:?}");
            for (i, lead) in leads.iter().enumerate() {
                assert!(leads[..i].iter().all(|other| other.to != lead.to), "{biome:?}");
            }
        }
    }

    #[test]
    fn runs_never_get_trapped_in_a_few_biomes_or_lead_to_the_ones_for_testing() {
        let run = reachable(SectorNode::start(1).biome);
        for biome in [Biome::Outside, Biome::MaintenanceAccess] {
            assert!(run.contains(&biome), "{biome:?} is never reached");
        }
        for biome in [Biome::Debug, Biome::Towers, Biome::Concrete, Biome::Space] {
            assert!(!run.contains(&biome), "{biome:?} is only for testing");
        }
        for biome in &run {
            let onwards = reachable(*biome);
            assert!(run.iter().all(|other| onwards.contains(other)), "stuck after {biome:?}");
        }
    }

    #[test]
    fn names_match_the_files_and_everything_is_described() {
        for biome in Biome::ALL {
            let BiomeRules { name, title, description, .. } = biome.rules();
            let mut expected = String::new();
            for letter in format!("{biome:?}").chars() {
                if letter.is_uppercase() && !expected.is_empty() {
                    expected.push('_');
                }
                expected.push(letter.to_ascii_lowercase());
            }
            assert_eq!(*name, expected);
            let file = format!("{}/src/biomes/{name}.rs", env!("CARGO_MANIFEST_DIR"));
            assert!(std::path::Path::new(&file).exists(), "{file}");
            assert!(!title.is_empty() && !description.is_empty(), "{name}");
        }
    }
}
