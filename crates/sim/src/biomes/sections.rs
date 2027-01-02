//! Divides the streets of Maintenance Access into sections. About one for each district, with its own angle, and the main
//! streets at the border between two belong to one of them. People only get from one section to another through heavy
//! doors, so only a few streets may cross, and only where such a door fits.

use std::collections::BTreeMap;

use glam::Vec2;

use super::{Street, doors, rooms::overlap};
use crate::{Rng, Slat, StreetDoor, burrow::around, grid::Grid};

/// How many streets cross between two sections, if there are enough.
const CROSSINGS: [u32; 2] = [2, 3];
/// Between two of those at least, in metres, and between three.
const APART: [f32; 2] = [10.0, 25.0];
/// Sections with less streets than this, in metres, become a part of another one.
const SMALLEST: f32 = 90.0;
/// How likely a street is taken away if it leads nowhere without those that are gone.
const TIDY: f32 = 0.6;

/// Streets as the numbers of two corners, and how wide they are.
type Line = ([usize; 2], f32);

/// What is there before.
pub(super) struct Map<'a> {
    pub corners: &'a [Vec2],
    /// The district of each corner.
    pub districts: &'a [usize],
    pub streets: Vec<Line>,
    /// Corners from where a street leads to the void, and its floor.
    pub openings: Vec<(usize, Slat)>,
    /// What else people walk on.
    pub platforms: Vec<Slat>,
    /// At the openings.
    pub doors: Vec<StreetDoor>,
}

pub(super) struct Sections {
    /// Those that are left.
    pub streets: Vec<Line>,
    /// The section of each corner.
    pub of: Vec<usize>,
    /// Streets from one section to another, and the door in each.
    pub crossings: Vec<(usize, StreetDoor)>,
}

/// Corners have the same root if they are in the same section.
struct Parts(Vec<usize>);

impl Parts {
    fn of(&self, mut i: usize) -> usize {
        while self.0[i] != i {
            i = self.0[i];
        }
        i
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.of(a), self.of(b));
        self.0[a.max(b)] = a.min(b);
        // So that it stays quick to find them.
        for i in 0..self.0.len() {
            self.0[i] = self.of(i);
        }
    }
}

impl Map<'_> {
    pub fn divide(mut self, rng: &mut Rng) -> Sections {
        let mut parts = Parts((0..self.corners.len()).collect());
        for ([a, b], _) in &self.streets {
            if self.districts[*a] == self.districts[*b] {
                parts.join(*a, *b);
            }
        }
        let floors = self.streets.iter().map(|line| self.street(line).floor());
        let floors = floors.chain(self.openings.iter().map(|(_, floor)| *floor));
        let mut plan = doors::Plan::new(floors.chain(self.platforms.iter().copied()).collect());
        plan.doors.clone_from(&self.doors);
        while self.join_small(&mut parts) {}
        let touching = self.touching();
        let chosen = loop {
            // People would walk from one to the other there.
            let apart = touching.iter().find_map(|lines| {
                let [a, b] = lines.map(|line| self.section(line, &parts));
                Some([a?, b?]).filter(|[a, b]| a != b)
            });
            if let Some([a, b]) = apart {
                parts.join(a, b);
                continue;
            }
            match self.choose(&parts, &plan, &touching, rng) {
                Ok(chosen) => break chosen,
                // Without a door they aren't apart, so they are one.
                Err([a, b]) => parts.join(a, b),
            }
        };

        let before = self.uses();
        let crosses = |([a, b], _): &Line| parts.of(*a) != parts.of(*b);
        let doors: BTreeMap<[usize; 2], StreetDoor> =
            chosen.into_iter().map(|(i, door)| (self.streets[i].0, door)).collect();
        self.streets.retain(|line| !crosses(line) || doors.contains_key(&line.0));
        for _ in 0..2 {
            let uses = self.uses();
            self.streets.retain(|line| {
                let loose = line.0.iter().any(|end| uses[*end] == 1 && before[*end] > 1);
                crosses(line) || !loose || rng.unit() > TIDY
            });
        }
        let streets = self.streets;
        let crossings = streets.iter().enumerate();
        let crossings = crossings.filter_map(|(i, line)| Some((i, *doors.get(&line.0)?)));
        Sections {
            crossings: crossings.collect(),
            of: (0..self.corners.len()).map(|i| parts.of(i)).collect(),
            streets,
        }
    }

    fn street(&self, (ends, width): &Line) -> Street {
        Street { ends: ends.map(|end| self.corners[end]), width: *width }
    }

    /// Streets that lie over each other, although they have no corner in common: their ends can be closer than they are wide.
    /// After the streets come the openings.
    fn touching(&self) -> Vec<[usize; 2]> {
        let streets = self.streets.iter().map(|line| (line.0, self.street(line).floor()));
        let openings = self.openings.iter().map(|(corner, floor)| ([*corner; 2], *floor));
        let all: Vec<([usize; 2], Slat)> = streets.chain(openings).collect();
        let grid = Grid::new(&Vec::from_iter(all.iter().map(|(_, floor)| around(floor))));
        let mut found = Vec::new();
        for (i, (ends, floor)) in all.iter().enumerate() {
            for other in grid.near(around(floor)).into_iter().filter(|other| *other < i) {
                let (other_ends, other_floor) = &all[other];
                let joined = ends.iter().any(|end| other_ends.contains(end));
                if !joined && overlap(floor, other_floor) {
                    found.push([other, i]);
                }
            }
        }
        found
    }

    /// The one that a street or opening is in, with numbers like in `touching`, if it doesn't cross.
    fn section(&self, line: usize, parts: &Parts) -> Option<usize> {
        let [a, b] = match self.streets.get(line) {
            Some((ends, _)) => *ends,
            None => [self.openings[line - self.streets.len()].0; 2],
        };
        Some(parts.of(a)).filter(|part| *part == parts.of(b))
    }

    /// How many streets are at each corner.
    fn uses(&self) -> Vec<usize> {
        let mut uses = vec![0; self.corners.len()];
        self.streets.iter().flat_map(|(ends, _)| ends).for_each(|end| uses[*end] += 1);
        self.openings.iter().for_each(|(corner, _)| uses[*corner] += 1);
        uses
    }

    /// The streets between any two sections.
    fn crossings(&self, parts: &Parts) -> BTreeMap<[usize; 2], Vec<usize>> {
        let mut all: BTreeMap<[usize; 2], Vec<usize>> = BTreeMap::new();
        for (i, (ends, _)) in self.streets.iter().enumerate() {
            let [a, b] = ends.map(|end| parts.of(end));
            if a != b {
                all.entry([a.min(b), a.max(b)]).or_default().push(i);
            }
        }
        all
    }

    /// The smallest section becomes a part of the one that it has the most streets to, if it is too small.
    fn join_small(&self, parts: &mut Parts) -> bool {
        let mut lengths: BTreeMap<usize, f32> = BTreeMap::new();
        for line in &self.streets {
            let [a, b] = line.0.map(|end| parts.of(end));
            let length = if a == b { self.street(line).length() } else { 0.0 };
            *lengths.entry(a).or_default() += length;
            lengths.entry(b).or_default();
        }
        let crossings = self.crossings(parts);
        let mut small: Vec<(usize, f32)> =
            lengths.into_iter().filter(|(_, length)| *length < SMALLEST).collect();
        small.sort_by(|a, b| a.1.total_cmp(&b.1));
        let most = small.into_iter().find_map(|(part, _)| {
            let beside = crossings.iter().filter(|(pair, _)| pair.contains(&part));
            beside.max_by_key(|(_, streets)| streets.len()).map(|(pair, _)| *pair)
        });
        most.inspect(|[a, b]| parts.join(*a, *b)).is_some()
    }

    /// A few streets for each two sections beside each other, far from each other. Or two sections where no door fits.
    fn choose(
        &self,
        parts: &Parts,
        plan: &doors::Plan,
        touching: &[[usize; 2]],
        rng: &mut Rng,
    ) -> Result<Vec<(usize, StreetDoor)>, [usize; 2]> {
        let mut plan = plan.clone();
        let mut chosen = Vec::new();
        for (pair, mut streets) in self.crossings(parts) {
            // Nobody gets around the door over another street. Those that cross without a door are taken away.
            let is_way_around = |line: &usize, chosen: &[(usize, StreetDoor)]| {
                let pairs = touching.iter().filter(|lines| lines.contains(line));
                pairs.flatten().any(|other| {
                    other != line
                        && (self.section(*other, parts).is_some()
                            || chosen.iter().any(|(i, _)| i == other))
                })
            };
            for i in (1..streets.len()).rev() {
                streets.swap(i, rng.below(i as u32 + 1) as usize);
            }
            let count = CROSSINGS[0] + rng.below(CROSSINGS[1] - CROSSINGS[0] + 1);
            let mut here: Vec<Vec2> = Vec::new();
            while here.len() < count as usize {
                let away = |door: &StreetDoor| {
                    let distances = here.iter().map(|pos| pos.distance(door.shape.middle));
                    distances.fold(f32::INFINITY, f32::min)
                };
                let free = streets.iter().filter(|i| !is_way_around(i, &chosen));
                let doors = free.filter_map(|i| {
                    plan.crossing(&self.street(&self.streets[*i])).map(|door| (*i, door))
                });
                let apart = APART[here.len().saturating_sub(1)];
                let doors = doors.filter(|(_, door)| away(door) > apart);
                // The first of them if they are all as far.
                let best = doors.reduce(|a, b| if away(&b.1) > away(&a.1) { b } else { a });
                let Some((i, door)) = best else { break };
                here.push(door.shape.middle);
                plan.doors.push(door);
                chosen.push((i, door));
            }
            if here.is_empty() {
                return Err(pair);
            }
        }
        Ok(chosen)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use glam::Vec2;

    use crate::{Biome, DoorStyle, Passages, SectorNode, biomes::rooms::overlap};

    fn all() -> impl Iterator<Item = (u64, Passages)> {
        let node = |seed| SectorNode { seed, biome: Biome::MaintenanceAccess, depth: 2 };
        (0..60).map(move |seed| (seed, Passages::new(node(seed))))
    }

    fn key(pos: Vec2) -> [u32; 2] {
        pos.to_array().map(f32::to_bits)
    }

    #[test]
    fn only_streets_with_heavy_doors_lead_to_other_sections() {
        let mut counts: BTreeMap<usize, usize> = BTreeMap::new();
        for (seed, map) in all() {
            let streets = &map.streets;
            let mut at_corner: BTreeMap<[u32; 2], BTreeSet<usize>> = BTreeMap::new();
            for (i, street) in streets.streets.iter().enumerate() {
                if !streets.is_crossing(i) {
                    for end in street.ends {
                        at_corner.entry(key(end)).or_default().insert(streets.sections[i]);
                    }
                }
            }
            assert!(at_corner.values().all(|sections| sections.len() == 1), "{seed}");
            let mut pairs: BTreeMap<Vec<usize>, usize> = BTreeMap::new();
            for (i, door) in &streets.crossings {
                let street = streets.streets[*i];
                assert!(street.floor().contains(door.shape.middle), "{seed}");
                assert_eq!(door.style, DoorStyle::Heavy);
                let there = map.doors.iter().flatten().filter(|other| *other == door);
                assert_eq!(there.count(), 1, "{seed}");
                let sides = street.ends.iter().filter_map(|end| at_corner.get(&key(*end)));
                *pairs.entry(sides.flatten().copied().collect()).or_default() += 1;
            }
            pairs.values().for_each(|count| *counts.entry(*count).or_default() += 1);
        }
        println!(
            "sections beside each other, by how many streets lead from one to the other: {counts:?}"
        );
        assert!(*counts.keys().max().unwrap() <= 3);
    }

    #[test]
    fn heavy_doors_have_space_to_swing() {
        for (seed, map) in all() {
            for (network, doors) in map.networks().iter().zip(&map.doors) {
                let floors: Vec<_> = map.burrow(network).all_floors().copied().collect();
                for door in doors.iter().filter(|door| door.style == DoorStyle::Heavy) {
                    let out = door.shape.along.perp() * door.swing();
                    let mut opened = door.shape;
                    opened.middle += out * 0.5;
                    opened.half.y += door.swing() * 0.5;
                    let there = floors.iter().filter(|floor| overlap(&opened, floor)).count();
                    assert_eq!(there, 1, "{seed}: {:?}", door.shape);
                }
            }
        }
    }
}
