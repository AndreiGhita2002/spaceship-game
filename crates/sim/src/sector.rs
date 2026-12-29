//! The megastructure is an endless row of sectors, of which only one exists at a time. This decides
//! which ones come after which. What is in them doesn't matter here.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::Biome;

/// A sector, before anything in it is made. Everything about it follows from this, so sectors that
/// nobody went to don't have to be remembered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectorNode {
    pub seed: u64,
    pub biome: Biome,
    /// How many sectors came before.
    pub depth: u32,
}

impl SectorNode {
    /// Where a run begins.
    pub fn start(seed: u64) -> Self {
        Self { seed, biome: Biome::Outside, depth: 0 }
    }
}

/// What the exits of a biome are like.
#[derive(Clone, Debug, PartialEq)]
pub struct ExitRules {
    /// How many. There are fewer if they can't all lead to different biomes.
    pub count: RangeInclusive<u32>,
    pub leads: &'static [Lead],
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

impl Lead {
    const fn new(to: Biome) -> Self {
        Self { to, weight: 1, min_depth: 0 }
    }
}

impl Biome {
    /// Every biome needs somewhere to go at any depth, and `Debug` must not be part of normal runs.
    pub fn exit_rules(self) -> ExitRules {
        const OUTSIDE: Lead = Lead::new(Biome::Outside);
        const MAINTENANCE: Lead = Lead::new(Biome::MaintenanceAccess);
        let (count, leads): (_, &[Lead]) = match self {
            Self::Outside => (1..=1, &[MAINTENANCE]),
            Self::MaintenanceAccess => (1..=3, &[OUTSIDE, MAINTENANCE]),
            Self::Debug => (1..=1, &[OUTSIDE, MAINTENANCE]),
            // Not part of any run, but nobody should be stuck there.
            Self::Towers | Self::Concrete | Self::Space => (1..=1, &[OUTSIDE]),
        };
        ExitRules { count, leads }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERY: [Biome; 6] = [
        Biome::Towers,
        Biome::Concrete,
        Biome::Space,
        Biome::Debug,
        Biome::Outside,
        Biome::MaintenanceAccess,
    ];

    /// Everywhere that one can get to from a biome, by any number of exits.
    fn reachable(from: Biome) -> Vec<Biome> {
        let mut found = Vec::new();
        let mut next = vec![from];
        while let Some(biome) = next.pop() {
            for lead in biome.exit_rules().leads {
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
        for biome in EVERY {
            let ExitRules { count, leads } = biome.exit_rules();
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
}
