//! Streets and corridors in the solid parts of Maintenance Access, close to the void. It is cut into
//! districts, each with streets at its own angle. Main streets go along the borders between them, and all
//! others end there. `sections.rs` decides which of them lead to other sections. What is left between streets are blocks, which nobody can enter.

use std::collections::BTreeMap;

use glam::Vec2;

use super::{Dock, doors, sections, tools::Noise};
use crate::{AGENT_RADIUS, Cell, Cells, Rect, Rng, Slat, StreetDoor};

/// How wide people are.
const PERSON: f32 = AGENT_RADIUS * 2.0;
pub(super) const MAIN: f32 = PERSON * 2.5;
const SIDE: f32 = PERSON * 1.5;
pub(super) const NARROW: f32 = PERSON * 1.3;

/// About how large districts are.
const DISTRICT: f32 = 105.0;
/// How likely one is at an angle, at which in degrees, and how likely it is messy.
const TURNED: f32 = 0.6;
const ANGLES: [f32; 2] = [12.0, 45.0];
const MESSY: f32 = 0.35;

/// There are streets up to this far from the void, and in some places there are none.
const DEPTH: [f32; 2] = [28.0, 72.0];
const EMPTY: f32 = 0.25;
/// How large such places are.
const DEPTH_AREA: f32 = 90.0;
/// Nothing but openings is closer to the void than this, or to the edge of the sector.
const TO_VOID: f32 = 4.5;
const TO_EDGE: f32 = 10.0;
/// Streets beside a border are at least this far from it.
const TO_BORDER: f32 = 3.5;

/// Between streets of a district, along and across.
const BLOCKS: [[f32; 2]; 2] = [[12.0, 22.0], [7.0, 11.0]];
const MESSY_BLOCKS: [[f32; 2]; 2] = [[5.5, 11.0], [5.5, 10.0]];
/// How far corners are from where they should be in messy ones.
const CROOKED: f32 = 1.8;
/// How many pieces of streets are missing.
const MISSING: f32 = 0.08;
const MESSY_MISSING: f32 = 0.27;
/// How likely a loose end is taken away. Others stay.
const TIDY: f32 = 0.55;

/// Between openings, and how far they reach through the wall at most.
const OPENINGS_APART: f32 = 38.0;
const OPENING_LENGTH: f32 = 14.0;
/// Between docks, unless there is no other way into some streets.
const DOCKS_APART: f32 = 110.0;
const DOCKS_CLOSEST: f32 = 32.0;
/// Streets that go nowhere else are longer than this together.
const SHORTEST: f32 = 40.0;
/// Corners on borders which are closer than this become one.
const SAME: f32 = 2.5;
/// How finely lines are checked, in metres.
const CHECK: f32 = 0.5;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Streets {
    /// Every place belongs to the closest of them.
    pub districts: Vec<District>,
    /// They only meet at their ends.
    pub streets: Vec<Street>,
    /// The section that each street is in, in the same order. Those that cross start in this one.
    pub sections: Vec<usize>,
    /// Streets that lead from one section to another, and the heavy door in each. There is no other way.
    pub crossings: Vec<(usize, StreetDoor)>,
    /// The heavy doors in streets that lead to the void. Only few docks have none, where there is no space.
    pub at_void: Vec<(usize, StreetDoor)>,
    /// Where streets end at the void.
    pub openings: Vec<Vec2>,
    /// At some of the openings. All streets can be reached from one.
    pub docks: Vec<Dock>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct District {
    pub middle: Vec2,
    /// The direction of its longer streets.
    pub along: Vec2,
    pub messy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Street {
    pub ends: [Vec2; 2],
    pub width: f32,
}

impl Street {
    pub fn length(&self) -> f32 {
        self.ends[0].distance(self.ends[1])
    }

    /// Where people walk, also in the corners at its ends.
    pub fn floor(&self) -> Slat {
        let slat = Slat::between(self.ends[0], self.ends[1], self.width);
        Slat { half: slat.half + Vec2::new(self.width * 0.5, 0.0), ..slat }
    }
}

impl Streets {
    pub fn new(bounds: Rect, cells: &Cells, entrance: Vec2, exits: &[Rect], rng: &mut Rng) -> Self {
        let mut plan = Plan {
            districts: place_districts(bounds, rng),
            bounds: bounds.grow(-TO_EDGE),
            cells,
            to_void: cells.distances(Cell::Void),
            depths: Noise::new(bounds, DEPTH_AREA, rng),
            corners: Vec::new(),
            owners: Vec::new(),
            streets: Vec::new(),
            on_borders: BTreeMap::new(),
            openings: Vec::new(),
        };
        for district in 0..plan.districts.len() {
            plan.add_grid(district, rng);
        }
        plan.add_borders();
        plan.finish(entrance, exits, rng)
    }

    /// The one that a place belongs to.
    pub fn district(&self, pos: Vec2) -> Option<&District> {
        closest(&self.districts, pos).map(|[first, _]| &self.districts[first])
    }

    pub fn is_crossing(&self, street: usize) -> bool {
        self.crossings.iter().any(|(i, _)| *i == street)
    }

    /// All of them together, in metres.
    pub fn length(&self) -> f32 {
        self.streets.iter().map(Street::length).sum()
    }
}

fn place_districts(bounds: Rect, rng: &mut Rng) -> Vec<District> {
    let count = (bounds.size() / DISTRICT).ceil().as_uvec2();
    let size = bounds.size() / count.as_vec2();
    let all = (0..count.x * count.y).map(|i| {
        let corner = Vec2::new((i % count.x) as f32, (i / count.x) as f32);
        let part = Vec2::new(rng.range(0.1, 0.9), rng.range(0.1, 0.9));
        let mut angle = if rng.unit() < TURNED { rng.range(ANGLES[0], ANGLES[1]) } else { 0.0 };
        angle *= if rng.below(2) == 0 { -1.0 } else { 1.0 };
        angle += if rng.below(2) == 0 { 90.0 } else { 0.0 };
        District {
            middle: bounds.min + (corner + part) * size,
            along: Vec2::from_angle(angle.to_radians()),
            messy: rng.unit() < MESSY,
        }
    });
    all.collect()
}

/// The two closest districts.
fn closest(districts: &[District], pos: Vec2) -> Option<[usize; 2]> {
    let mut found = [(f32::INFINITY, usize::MAX); 2];
    for (i, district) in districts.iter().enumerate() {
        let distance = district.middle.distance_squared(pos);
        if distance < found[0].0 {
            found = [(distance, i), found[0]];
        } else if distance < found[1].0 {
            found[1] = (distance, i);
        }
    }
    (found[1].1 != usize::MAX).then(|| found.map(|(_, i)| i))
}

/// Where a line ends that starts in a district.
enum End {
    /// It got as far as it should.
    Arrived,
    /// At the border to this district.
    Border(usize, Vec2),
    Void(Vec2),
    /// Too far away from the void, or from anything else.
    Nowhere,
}

/// What is known while making streets.
struct Plan<'a> {
    districts: Vec<District>,
    bounds: Rect,
    cells: &'a Cells,
    to_void: Vec<f32>,
    depths: Noise,
    corners: Vec<Vec2>,
    /// The district of each corner. Those on borders belong to the first one.
    owners: Vec<usize>,
    /// The numbers of two corners, and the width.
    streets: Vec<([usize; 2], f32)>,
    /// Corners on the border between two districts.
    on_borders: BTreeMap<[usize; 2], Vec<usize>>,
    /// Where there could be openings: from a corner to a place in the void.
    openings: Vec<(usize, Vec2)>,
}

impl Plan<'_> {
    fn to_void(&self, pos: Vec2) -> f32 {
        self.cells.index(pos).map_or(f32::INFINITY, |i| self.to_void[i])
    }

    /// Can there be streets here?
    fn is_free(&self, pos: Vec2) -> bool {
        if !self.bounds.contains(pos) {
            return false;
        }
        let part = (self.depths.at(pos) - EMPTY) / (1.0 - EMPTY);
        let depth = DEPTH[0] + (DEPTH[1] - DEPTH[0]) * part;
        part > 0.0 && (TO_VOID..depth).contains(&self.to_void(pos))
    }

    /// How far it is from a place in a district to the border with another one.
    fn to_border(&self, district: usize, other: usize, pos: Vec2) -> f32 {
        let [a, b] = [district, other].map(|i| self.districts[i].middle);
        (a.midpoint(b) - pos).dot((b - a).normalize())
    }

    fn is_inside(&self, district: usize, pos: Vec2) -> bool {
        self.is_free(pos)
            && closest(&self.districts, pos).is_some_and(|[first, second]| {
                first == district && self.to_border(first, second, pos) > TO_BORDER
            })
    }

    /// Goes from a free place towards another one, which might not be.
    fn follow(&self, district: usize, from: Vec2, to: Vec2) -> End {
        let (dir, length) = (to - from).normalize_and_length();
        let arrives = self.is_inside(district, to);
        // Past corners that are too close to the border.
        let limit = if arrives { length } else { length + TO_BORDER * 2.0 };
        for i in 1..=(limit / CHECK) as usize {
            let pos = from + dir * (i as f32 * CHECK);
            let Some([first, _]) = closest(&self.districts, pos) else { return End::Nowhere };
            if first != district {
                let [a, b] = [district, first].map(|i| self.districts[i].middle);
                let towards = b - a;
                let distance = (a.midpoint(b) - from).dot(towards) / dir.dot(towards);
                return End::Border(first, from + dir * distance);
            }
            if !self.is_free(pos) {
                return self.reach_void(pos, dir).map_or(End::Nowhere, End::Void);
            }
        }
        if arrives { End::Arrived } else { End::Nowhere }
    }

    /// Straight on through the wall, if it is thin enough.
    fn reach_void(&self, from: Vec2, dir: Vec2) -> Option<Vec2> {
        if self.to_void(from) >= TO_VOID {
            return None;
        }
        let steps = (0..(OPENING_LENGTH / CHECK) as usize).map(|i| from + dir * i as f32 * CHECK);
        steps.into_iter().find(|pos| self.cells.at(*pos) == Cell::Void)
    }

    fn add_corner(&mut self, pos: Vec2, district: usize) -> usize {
        self.corners.push(pos);
        self.owners.push(district);
        self.corners.len() - 1
    }

    fn add_grid(&mut self, index: usize, rng: &mut Rng) {
        let District { middle, along, messy } = self.districts[index];
        let (blocks, missing) =
            if messy { (MESSY_BLOCKS, MESSY_MISSING) } else { (BLOCKS, MISSING) };
        let crooked = if messy { CROOKED } else { 0.0 };
        // Where the streets are that go along, and those across, from the middle.
        let [lines, crossings] = blocks.map(|[min, max]| {
            let mut all = vec![-DISTRICT * 1.3 + rng.range(0.0, max)];
            while all[all.len() - 1] < DISTRICT * 1.3 {
                all.push(all[all.len() - 1] + rng.range(min, max));
            }
            all
        });
        let mains: Vec<bool> = lines.iter().map(|_| !messy && rng.below(2) == 0).collect();
        let (columns, rows) = (lines.len(), crossings.len());
        let mut grid = Vec::new();
        for crossing in &crossings {
            for line in &lines {
                let off = Vec2::new(rng.range(-crooked, crooked), rng.range(-crooked, crooked));
                let pos = middle + along.rotate(Vec2::new(*crossing, *line) + off);
                let corner = self.is_inside(index, pos).then(|| self.add_corner(pos, index));
                grid.push((pos, corner));
            }
        }
        for i in 0..grid.len() {
            let (column, row) = (i % columns, i / columns);
            let beside = (column + 1 < columns).then_some((i + 1, false));
            let ahead = (row + 1 < rows).then_some((i + columns, mains[column]));
            for (other, main) in [beside, ahead].into_iter().flatten() {
                let is_missing = rng.unit() < missing;
                let narrow = messy && rng.below(2) == 0;
                let width = match () {
                    () if main => MAIN,
                    () if narrow => NARROW,
                    () => SIDE,
                };
                if !is_missing || main {
                    self.connect(index, [grid[i], grid[other]], width);
                }
            }
        }
    }

    /// From corner to corner, or from one to whatever is on the way to the other.
    fn connect(&mut self, district: usize, ends: [(Vec2, Option<usize>); 2], width: f32) {
        let (from, to, corner) = match ends {
            [(from, Some(corner)), (to, _)] | [(to, None), (from, Some(corner))] => {
                (from, to, corner)
            }
            _ => return,
        };
        match self.follow(district, from, to) {
            End::Arrived => {
                if let [(_, Some(a)), (_, Some(b))] = ends {
                    self.streets.push(([a, b], width));
                }
            }
            End::Border(other, pos) => {
                let border = [district.min(other), district.max(other)];
                let there = self.on_borders.get(&border).into_iter().flatten().copied();
                let same = there.into_iter().find(|i| self.corners[*i].distance(pos) < SAME);
                let end = same.unwrap_or_else(|| self.add_corner(pos, border[0]));
                if same.is_none() {
                    self.on_borders.entry(border).or_default().push(end);
                }
                self.streets.push(([corner, end], width));
            }
            End::Void(pos) => self.openings.push((corner, pos)),
            End::Nowhere => (),
        }
    }

    /// Main streets along the borders, through all corners there.
    fn add_borders(&mut self) {
        // Where three districts meet, so the streets of all three borders do too.
        let mut meetings: Vec<usize> = Vec::new();
        for (border, mut corners) in std::mem::take(&mut self.on_borders) {
            let [a, b] = border.map(|i| self.districts[i].middle);
            let along = (b - a).perp().normalize();
            let at = |plan: &Self, i: usize| plan.corners[i].dot(along);
            corners.sort_by(|a, b| at(self, *a).total_cmp(&at(self, *b)));
            let is_border = |plan: &Self, pos: Vec2| {
                let mut pair = closest(&plan.districts, pos).unwrap_or_default();
                pair.sort();
                pair == border
            };
            for ends in corners.windows(2) {
                let [from, to] = [ends[0], ends[1]].map(|i| self.corners[i]);
                let steps = (from.distance(to) / CHECK).ceil();
                let free = (0..=steps as usize).all(|i| {
                    let pos = from.lerp(to, i as f32 / steps);
                    self.is_free(pos) && is_border(self, pos)
                });
                if free {
                    self.streets.push(([ends[0], ends[1]], MAIN));
                }
            }
            let (Some(first), Some(last)) = (corners.first(), corners.last()) else { continue };
            for (end, dir) in [(*first, -along), (*last, along)] {
                let from = self.corners[end];
                let steps = (1..(DISTRICT * 2.0 / CHECK) as usize).map(|i| i as f32 * CHECK);
                let stop = steps
                    .map(|distance| from + dir * distance)
                    .find(|pos| !self.is_free(*pos) || !is_border(self, *pos));
                let Some(pos) = stop else { continue };
                if self.is_free(pos) {
                    let known = meetings.iter().find(|i| self.corners[**i].distance(pos) < SAME);
                    let meeting = known.copied();
                    let meeting = meeting.unwrap_or_else(|| self.add_corner(pos, border[0]));
                    self.owners[meeting] = self.owners[meeting].min(border[0]);
                    if known.is_none() {
                        meetings.push(meeting);
                    }
                    self.streets.push(([end, meeting], MAIN));
                } else if let Some(void) = self.reach_void(pos, dir) {
                    self.openings.push((end, void));
                }
            }
        }
    }

    /// Decides which openings there are, and takes away what can't be reached from any.
    fn finish(mut self, entrance: Vec2, exits: &[Rect], rng: &mut Rng) -> Streets {
        for _ in 0..3 {
            let mut uses = vec![0; self.corners.len()];
            self.streets.iter().flat_map(|(ends, _)| ends).for_each(|end| uses[*end] += 1);
            self.openings.iter().for_each(|(corner, _)| uses[*corner] += 1);
            self.streets.retain(|(ends, _)| {
                let tidy = rng.unit() < TIDY;
                !(tidy && ends.iter().any(|end| uses[*end] == 1))
            });
        }
        let parts = self.parts();
        let mut lengths = vec![0.0; self.corners.len()];
        for ([a, b], _) in &self.streets {
            lengths[parts[*a]] += self.corners[*a].distance(self.corners[*b]);
        }
        let mut waiting = std::mem::take(&mut self.openings);
        waiting.retain(|(corner, _)| lengths[parts[*corner]] > SHORTEST);
        let corners = &self.corners;
        let mut possible: Vec<Option<Dock>> = waiting
            .iter()
            .map(|(corner, pos)| {
                Dock::new(self.cells, corners[*corner], *pos)
                    .filter(|dock| !dock.is_at(entrance, exits))
            })
            .collect();
        Dock::reachable(self.cells, entrance, &mut possible);
        let out =
            |(corner, pos): &(usize, Vec2)| Street { ends: [corners[*corner], *pos], width: MAIN };
        let street = |([a, b], width): &([usize; 2], f32)| Street {
            ends: [corners[*a], corners[*b]],
            width: *width,
        };
        let plan = doors::Plan::new(self.streets.iter().map(|line| street(line).floor()).collect());
        // In any order, but always the same.
        let waiting = waiting.into_iter().zip(possible);
        let mut waiting: Vec<_> = waiting
            .map(|(opening, dock)| {
                let street = out(&opening);
                let platform = dock.map(|dock| dock.platform);
                let for_dock = platform.and_then(|at| plan.at_void(&street, Some(at), self.cells));
                (opening, dock, for_dock, plan.at_void(&street, None, self.cells))
            })
            .collect();
        for i in (1..waiting.len()).rev() {
            waiting.swap(i, rng.below(i as u32 + 1) as usize);
        }
        let mut openings: Vec<(usize, Vec2)> = Vec::new();
        let mut docks: Vec<Dock> = Vec::new();
        let mut heavy: Vec<Option<StreetDoor>> = Vec::new();
        let mut reached = vec![false; corners.len()];
        // Those without space for a door only where there is no other way into some streets.
        for with_door in [true, false] {
            for ((corner, pos), dock, door, _) in &waiting {
                let Some(dock) = dock else { continue };
                let needed = !reached[parts[*corner]];
                if if with_door { door.is_none() } else { !needed } {
                    continue;
                }
                let apart = if needed { DOCKS_CLOSEST } else { DOCKS_APART };
                if docks.iter().all(|other| other.opening.distance(*pos) > apart) {
                    docks.push(*dock);
                    openings.push((*corner, *pos));
                    heavy.push(*door);
                    reached[parts[*corner]] = true;
                }
            }
        }
        for ((corner, pos), _, _, door) in waiting {
            let apart = openings.iter().all(|(_, other)| other.distance(pos) > OPENINGS_APART);
            if apart && door.is_some() && reached[parts[corner]] {
                openings.push((corner, pos));
                heavy.push(door);
            }
        }
        self.streets.retain(|(ends, _)| reached[parts[ends[0]]]);
        let map = sections::Map {
            corners,
            districts: &self.owners,
            streets: self.streets,
            openings: openings.iter().map(|opening| (opening.0, out(opening).floor())).collect(),
            platforms: docks.iter().map(|dock| dock.platform).collect(),
            doors: heavy.iter().flatten().copied().collect(),
        };
        let sections::Sections { streets, of, crossings } = map.divide(rng);
        let starts = streets.iter().map(|(ends, _)| ends[0]);
        let starts = starts.chain(openings.iter().map(|(corner, _)| *corner));
        let sections = starts.map(|corner| of[corner]).collect();
        let mut streets: Vec<Street> = streets.iter().map(street).collect();
        let first = streets.len();
        streets.extend(openings.iter().map(out));
        let at_void = heavy.into_iter().enumerate();
        let at_void = at_void.filter_map(|(i, door)| Some((first + i, door?))).collect();
        let openings = openings.into_iter().map(|(_, pos)| pos).collect();
        Streets {
            districts: self.districts,
            streets,
            sections,
            crossings,
            at_void,
            openings,
            docks,
        }
    }

    /// Corners have the same number if streets lead from one to the other.
    fn parts(&self) -> Vec<usize> {
        let mut parts: Vec<usize> = (0..self.corners.len()).collect();
        fn find(parts: &mut [usize], mut i: usize) -> usize {
            while parts[i] != i {
                parts[i] = parts[parts[i]];
                i = parts[i];
            }
            i
        }
        for ([a, b], _) in &self.streets {
            let (a, b) = (find(&mut parts, *a), find(&mut parts, *b));
            parts[a] = b;
        }
        (0..parts.len()).map(|i| find(&mut parts, i)).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::{Biome, Passages, SectorNode, biomes::passages::ENTRANCE_HALF};

    fn all() -> impl Iterator<Item = (u64, Passages)> {
        let node = |seed| SectorNode { seed, biome: Biome::MaintenanceAccess, depth: 2 };
        (0..60).map(move |seed| (seed, Passages::new(node(seed))))
    }

    /// Ends of streets that meet are at exactly the same place.
    fn key(pos: Vec2) -> [u32; 2] {
        pos.to_array().map(f32::to_bits)
    }

    #[test]
    fn every_street_can_be_reached_from_a_dock() {
        for (seed, map) in all() {
            let Streets { streets, openings, docks, .. } = &map.streets;
            assert!(!docks.is_empty(), "{seed}");
            assert!(docks.iter().all(|dock| openings.contains(&dock.opening)), "{seed}");
            assert!(openings.iter().all(|pos| map.cells.at(*pos) == Cell::Void), "{seed}");
            let mut reached: BTreeSet<_> = docks.iter().map(|dock| key(dock.opening)).collect();
            loop {
                let before = reached.len();
                for ends in streets.iter().map(|street| street.ends.map(key)) {
                    if ends.iter().any(|end| reached.contains(end)) {
                        reached.extend(ends);
                    }
                }
                if reached.len() == before {
                    break;
                }
            }
            assert!(streets.iter().all(|street| reached.contains(&key(street.ends[0]))), "{seed}");
        }
    }

    #[test]
    fn streets_stay_out_of_the_void_and_only_openings_reach_it() {
        for (seed, map) in all() {
            for street in &map.streets.streets {
                let [from, to] = street.ends;
                if map.streets.openings.contains(&to) {
                    continue;
                }
                for i in 0..=20 {
                    let pos = from.lerp(to, i as f32 / 20.0);
                    let side = (to - from).perp().normalize_or_zero() * street.width * 0.5;
                    let solid = [pos - side, pos + side].map(|pos| map.cells.at(pos));
                    assert_eq!(solid, [Cell::Solid; 2], "{seed}: {pos}");
                }
            }
        }
    }

    #[test]
    fn entrances_and_exits_have_no_docks() {
        for (seed, map) in all() {
            for dock in &map.streets.docks {
                for part in [dock.platform, dock.hull()] {
                    assert!(part.distance(map.entrance) > ENTRANCE_HALF, "{seed}: {part:?}");
                    for exit in &map.exits {
                        // In both directions, as either can be inside of the other.
                        let exit = Slat::from(*exit);
                        let far =
                            |a: &Slat, b: &Slat| a.corners().iter().all(|c| b.distance(*c) > 0.0);
                        assert!(far(&part, &exit) && far(&exit, &part), "{seed}: {part:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn ships_fit_at_docks_with_their_hatch_at_the_platform() {
        for (seed, map) in all() {
            for dock in &map.streets.docks {
                let hull = dock.hull();
                for corner in hull.grow(0.5).corners() {
                    assert_eq!(map.cells.at(corner), Cell::Void, "{seed}: {corner}");
                }
                // The ramp is to starboard, and 2 m long.
                let ramp = dock.ship + dock.bow * 4.3 - dock.bow.perp() * 7.9;
                assert!(dock.platform.contains(ramp), "{seed}: {ramp}");
                assert!(dock.platform.contains(dock.opening), "{seed}");
                let gap = hull.closest(dock.platform.closest(dock.ship));
                assert!(dock.platform.distance(gap) > 0.9, "{seed}: it bumps into the platform");
            }
        }
    }

    #[test]
    fn there_are_wide_and_narrow_streets_at_many_angles() {
        let mut angles = BTreeSet::new();
        for (seed, map) in all() {
            let streets = &map.streets.streets;
            assert!((1000.0..60000.0).contains(&map.streets.length()), "{seed}");
            for width in [MAIN, SIDE] {
                assert!(streets.iter().any(|street| street.width == width), "{seed}");
            }
            assert!(streets.iter().all(|street| street.width > PERSON * 1.2), "{seed}");
            let turned = map.streets.districts.iter().map(|d| d.along.to_angle().to_degrees());
            angles.extend(turned.map(|angle| angle as i32));
        }
        assert!(angles.len() > 50);
    }
}
