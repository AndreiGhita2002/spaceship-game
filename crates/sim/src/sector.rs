//! The megastructure is an endless row of sectors, of which only one exists at a time. This decides
//! which ones come after which. What is in them doesn't matter here.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::{Biome, Rng};

// What random numbers are for, see `Rng::of`. What is in a sector will need others.
const EXITS: u64 = 1;
const FIRST_CHILD: u64 = 1 << 32;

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

    /// Where its exits lead, always in the same order. Decided before there is anything in the
    /// sector, so whatever makes it has to find room for all of them.
    pub fn exits(self) -> Vec<Self> {
        let ExitRules { count, leads } = self.biome.exit_rules();
        let depth = self.depth.saturating_add(1);
        let mut leads: Vec<Lead> = leads.iter().copied().filter(|l| l.min_depth <= depth).collect();
        let mut rng = Rng::of(self.seed, EXITS);
        let count = count.start() + rng.below(count.end() - count.start() + 1);
        (0..count.min(leads.len() as u32))
            .map(|number| {
                let lead = leads.remove(pick(&leads, &mut rng));
                let seed = Rng::of(self.seed, FIRST_CHILD + u64::from(number)).bits();
                Self { seed, biome: lead.to, depth }
            })
            .collect()
    }
}

/// The place of one of them in the list, by their weights.
fn pick(leads: &[Lead], rng: &mut Rng) -> usize {
    let mut left = rng.below(leads.iter().map(|lead| lead.weight).sum());
    let chosen = leads.iter().position(|lead| {
        let found = left < lead.weight;
        left = left.saturating_sub(lead.weight);
        found
    });
    chosen.expect("it is less than all weights together")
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

    /// The same run every time, always taking the first or the last exit.
    fn route(seed: u64, last: bool, length: usize) -> Vec<SectorNode> {
        let next = |node: &SectorNode| {
            let exits = node.exits();
            if last { exits.last().copied() } else { exits.first().copied() }
        };
        std::iter::successors(Some(SectorNode::start(seed)), next).take(length).collect()
    }

    #[test]
    fn exits_follow_the_rules_of_their_biome() {
        for biome in EVERY {
            let ExitRules { count, leads } = biome.exit_rules();
            for seed in 0..500 {
                let depth = seed as u32 % 7;
                let exits = SectorNode { seed, biome, depth }.exits();
                let number = exits.len() as u32;
                assert!(number >= 1 && number <= *count.end(), "{biome:?} has {number}");
                for (i, exit) in exits.iter().enumerate() {
                    assert_eq!(exit.depth, depth + 1);
                    let lead = leads.iter().find(|lead| lead.to == exit.biome).unwrap();
                    assert!(lead.min_depth <= exit.depth);
                    assert!(
                        exits[..i].iter().all(|e| e.biome != exit.biome && e.seed != exit.seed)
                    );
                }
            }
        }
    }

    #[test]
    fn runs_never_end_and_are_the_same_for_the_same_seed() {
        for seed in 0..100 {
            for last in [false, true] {
                let run = route(seed, last, 300);
                assert_eq!(run.len(), 300);
                assert_eq!(run, route(seed, last, 300));
                let mut seeds: Vec<u64> = run.iter().map(|node| node.seed).collect();
                seeds.sort();
                seeds.dedup();
                assert_eq!(seeds.len(), 300, "no sector comes twice");
            }
        }
        assert_ne!(route(1, false, 20), route(2, false, 20));
    }

    #[test]
    fn all_choices_come_up_about_as_often_as_they_should() {
        let maintenance = |seed| SectorNode { seed, biome: Biome::MaintenanceAccess, depth: 3 };
        let all: Vec<_> = (0..3000).map(|seed| maintenance(seed).exits()).collect();
        // One exit, or as many as there are different biomes, for both two and three.
        let single: Vec<_> = all.iter().filter(|exits| exits.len() == 1).collect();
        assert!((850..1150).contains(&single.len()), "{}", single.len());
        let outside = single.iter().filter(|exits| exits[0].biome == Biome::Outside).count();
        let share = outside as f32 / single.len() as f32;
        assert!((0.42..0.58).contains(&share), "{share}");
    }

    #[test]
    fn heavier_leads_are_picked_more_often() {
        let lead = |weight| Lead { weight, ..Lead::new(Biome::Outside) };
        let leads = [lead(1), lead(6), lead(3)];
        let mut rng = Rng(4);
        let mut picked = [0; 3];
        (0..10_000).for_each(|_| picked[pick(&leads, &mut rng)] += 1);
        for (times, expected) in picked.into_iter().zip([1000_i32, 6000, 3000]) {
            assert!((times - expected).abs() < 250, "{picked:?}");
        }
    }
}
