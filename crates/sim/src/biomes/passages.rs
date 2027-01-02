//! Decides where the void is in Maintenance Access, step by step: large hollows, what they are linked with,
//! crooked lines along those links, dead ends, the void around all of it, and then `streets.rs`, `docks.rs`, `rooms.rs` and `doors.rs`. Look at it with `examples/mapgen.rs`.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap},
};

use glam::{IVec2, Vec2, ivec2, vec2};

use super::{Room, Streets, doors, rooms, tools::Noise};
use crate::{Cell, Cells, Rect, Rng, SectorNode, StreetDoor};

/// How many hollows there can be, and half of how wide they are.
const HOLLOWS: [u32; 2] = [1, 3];
const HOLLOW_HALF: [f32; 2] = [30.0, 50.0];
/// Between the middle of a hollow and the edge, another hollow, and the exits.
const HOLLOW_MARGIN: f32 = 130.0;
const HOLLOWS_APART: f32 = 140.0;
const HOLLOW_TO_EXIT: f32 = 90.0;
/// How likely the entrance leads to a second hollow, and an exit can be reached from a second one.
const SECOND_WAY_IN: f32 = 0.6;
const SECOND_WAY_OUT: f32 = 0.3;
const DEAD_ENDS: [u32; 2] = [2, 5];
const DEAD_END_LENGTH: [f32; 2] = [60.0, 130.0];
/// Between where a dead end stops and any other way.
const DEAD_END_APART: f32 = 65.0;
/// Half of how wide the void is along lines, and in narrow places. The squares take off up to 4. Ships are 12 m wide and
/// 20 m long, so they can only turn around where it is wide.
const HALF_WIDTH: [f32; 2] = [14.5, 23.0];
const PINCH: f32 = 13.5;
const PINCH_LENGTH: f32 = 25.0;
/// How likely a line has a narrow place.
const PINCHED: f32 = 0.6;
/// The width changes over this distance.
const WAVE: f32 = 30.0;
/// Around the entrance, so that three ships fit side by side, and where dead ends stop.
pub(super) const ENTRANCE_HALF: f32 = 37.0;
const TURNING_HALF: f32 = 26.0;

/// Lines go from point to point, which are this far apart, and stay away from the edge.
const STEP: f32 = 10.0;
const LINE_MARGIN: f32 = 30.0;
/// What a step costs at least, and how much more it can be where lines would rather not go.
const COST: f32 = 10.0;
const DETOUR: f32 = 60.0;
/// How large the areas are that lines avoid or like.
const COST_AREA: f32 = 60.0;
/// For each 45 degrees. The higher, the longer lines go straight.
const TURN: u32 = 450;
/// Lines are either on the same way or this far apart, so that there is something between them.
const LINES_APART: f32 = 45.0;

/// The eight directions, counter-clockwise.
const WAYS: [IVec2; 8] = [
    ivec2(1, 0),
    ivec2(1, 1),
    ivec2(0, 1),
    ivec2(-1, 1),
    ivec2(-1, 0),
    ivec2(-1, -1),
    ivec2(0, -1),
    ivec2(1, -1),
];

// What random numbers are for, see `Rng::of`, `sector.rs` and `sector_plan.rs`.
const FOR_HOLLOWS: u64 = 4;
const FOR_LINKS: u64 = 5;
const FOR_LINES: u64 = 6;
const FOR_DEAD_ENDS: u64 = 7;
const FOR_WIDTHS: u64 = 8;
const FOR_STREETS: u64 = 9;
const FOR_ROOMS: u64 = 10;
const FOR_RESOURCES: u64 = 11;
const FOR_DOORS: u64 = 12;
const FOR_FURNITURE: u64 = 13;

/// All steps, so that they can be looked at.
#[derive(Clone, Debug, PartialEq)]
pub struct Passages {
    pub bounds: Rect,
    pub entrance: Vec2,
    pub exits: Vec<Rect>,
    pub hollows: Vec<Hollow>,
    pub links: Vec<Link>,
    /// One for each link, in the same order.
    pub lines: Vec<Vec<Vec2>>,
    pub dead_ends: Vec<Vec<Vec2>>,
    pub cells: Cells,
    pub streets: Streets,
    pub rooms: Vec<Room>,
    /// For each of the `networks`, in the same order.
    pub doors: Vec<Vec<StreetDoor>>,
}

/// A large open space, with its corners cut off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hollow {
    pub middle: Vec2,
    pub half: Vec2,
}

impl Hollow {
    pub fn contains(&self, pos: Vec2) -> bool {
        let away = (pos - self.middle).abs();
        away.cmple(self.half).all() && away.element_sum() < self.half.element_sum() * 0.75
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub ends: [Vec2; 2],
    /// Isn't needed to get anywhere, so it goes another way than the rest.
    pub extra: bool,
}

impl Passages {
    pub fn new(node: SectorNode) -> Self {
        let rng = |purpose| Rng::of(node.seed, purpose);
        let mut new = Self::without_streets(node);
        let (bounds, entrance) = (new.bounds, new.entrance);
        new.streets = Streets::new(bounds, &new.cells, entrance, &new.exits, &mut rng(FOR_STREETS));
        let (mut places, mut luck) = (rng(FOR_ROOMS), rng(FOR_RESOURCES));
        new.rooms = rooms::place(bounds, &new.cells, &new.streets, &mut places, &mut luck);
        let mut places = rng(FOR_FURNITURE);
        new.rooms.iter_mut().for_each(|room| room.furnish(&mut places));
        let mut places = rng(FOR_DOORS);
        let networks = new.networks();
        new.doors =
            networks.iter().map(|network| doors::place(&new, network, &mut places)).collect();
        new
    }

    /// Only the void, which is all that ships need.
    pub(super) fn without_streets(node: SectorNode) -> Self {
        let rng = |purpose| Rng::of(node.seed, purpose);
        let bounds = node.biome.bounds();
        let exits: Vec<Rect> = node.place_exits(bounds).iter().map(|exit| exit.area).collect();
        let entrance = Vec2::ZERO;
        let hollows = place_hollows(bounds, &exits, &mut rng(FOR_HOLLOWS));
        let links = link(entrance, &hollows, &exits, &mut rng(FOR_LINKS));
        let mut lattice = Lattice::new(bounds, &mut rng(FOR_LINES));
        let lines: Vec<_> = links.iter().map(|link| lattice.add_line(*link)).collect();
        let dead_ends = lattice.dead_ends(entrance, &hollows, &exits, &mut rng(FOR_DEAD_ENDS));
        let cells = Cells::new(bounds);
        let (streets, rooms, doors) = Default::default();
        let mut new = Self {
            bounds,
            entrance,
            exits,
            hollows,
            links,
            lines,
            dead_ends,
            cells,
            streets,
            rooms,
            doors,
        };
        new.carve(&mut rng(FOR_WIDTHS));
        new
    }

    /// Where ways meet, so that ships have a choice.
    pub fn junctions(&self) -> Vec<Vec2> {
        // In half steps, because diagonal lines can cross between points.
        let half = |pos: Vec2| (pos / (STEP * 0.5)).round().as_ivec2();
        let mut beside: BTreeMap<[i32; 2], BTreeSet<[i32; 2]>> = BTreeMap::new();
        for ends in self.lines.iter().flat_map(|line| line.windows(2)) {
            let (from, to) = (half(ends[0]), half(ends[1]));
            let way = (to - from).signum();
            for i in 0..(to - from).abs().max_element() {
                let [a, b] = [from + way * i, from + way * (i + 1)].map(|pos| pos.to_array());
                beside.entry(a).or_default().insert(b);
                beside.entry(b).or_default().insert(a);
            }
        }
        let meet = beside.iter().filter(|(_, others)| others.len() > 2);
        let meet = meet.map(|(pos, _)| IVec2::from(*pos).as_vec2() * STEP * 0.5);
        meet.chain(self.dead_ends.iter().filter_map(|line| line.first()).copied()).collect()
    }

    fn carve(&mut self, rng: &mut Rng) {
        let cells = &mut self.cells;
        for hollow in &self.hollows {
            let area = Rect { min: hollow.middle - hollow.half, max: hollow.middle + hollow.half };
            cells.fill(area, Cell::Void, |pos| hollow.contains(pos));
        }
        for exit in &self.exits {
            cells.fill(*exit, Cell::Void, |_| true);
        }
        carve_circle(cells, self.entrance, ENTRANCE_HALF);
        for line in self.lines.iter().chain(&self.dead_ends) {
            carve_line(cells, line, rng);
        }
        for end in self.dead_ends.iter().filter_map(|line| line.last()) {
            carve_circle(cells, *end, TURNING_HALF);
        }
    }
}

fn carve_circle(cells: &mut Cells, middle: Vec2, radius: f32) {
    let area = Rect { min: middle - radius, max: middle + radius };
    cells.fill(area, Cell::Void, |pos| pos.distance(middle) < radius);
}

fn carve_line(cells: &mut Cells, line: &[Vec2], rng: &mut Rng) {
    let points = along(line, 2.0);
    let length = points.len() as f32 * 2.0;
    let widths: Vec<f32> = (0..(length / WAVE) as usize + 2)
        .map(|_| rng.range(HALF_WIDTH[0], HALF_WIDTH[1]))
        .collect();
    let pinched = rng.unit() < PINCHED;
    let pinch = length * rng.range(0.25, 0.75);
    for (i, point) in points.into_iter().enumerate() {
        let at = i as f32 * 2.0;
        let part = at / WAVE;
        let [a, b] = [widths[part as usize], widths[part as usize + 1]];
        let narrow = pinched && (at - pinch).abs() < PINCH_LENGTH * 0.5;
        carve_circle(cells, point, if narrow { PINCH } else { a + (b - a) * part.fract() });
    }
}

/// Points on a line, about this far apart.
fn along(line: &[Vec2], step: f32) -> Vec<Vec2> {
    let parts = line.windows(2).flat_map(|ends| {
        let count = (ends[0].distance(ends[1]) / step).ceil().max(1.0) as usize;
        (0..count).map(move |i| ends[0].lerp(ends[1], i as f32 / count as f32))
    });
    parts.chain(line.last().copied()).collect()
}

fn place_hollows(bounds: Rect, exits: &[Rect], rng: &mut Rng) -> Vec<Hollow> {
    let count = HOLLOWS[0] + rng.below(HOLLOWS[1] - HOLLOWS[0] + 1);
    let area = bounds.grow(-HOLLOW_MARGIN);
    let mut hollows: Vec<Hollow> = Vec::new();
    for _ in 0..100 {
        let middle = area.min + area.size() * vec2(rng.unit(), rng.unit());
        let [min, max] = HOLLOW_HALF;
        let half = vec2(rng.range(min, max), rng.range(min, max));
        let apart = hollows.iter().all(|other| other.middle.distance(middle) > HOLLOWS_APART);
        let free = exits.iter().all(|exit| exit.center().distance(middle) > HOLLOW_TO_EXIT);
        if hollows.len() < count as usize && apart && free {
            hollows.push(Hollow { middle: (middle / STEP).round() * STEP, half });
        }
    }
    hollows
}

/// Everything gets linked, always with the closest that already is.
fn link(entrance: Vec2, hollows: &[Hollow], exits: &[Rect], rng: &mut Rng) -> Vec<Link> {
    let mut left: Vec<Vec2> = hollows.iter().map(|hollow| hollow.middle).collect();
    let by_distance = |from: Vec2| {
        let mut all: Vec<Vec2> = hollows.iter().map(|hollow| hollow.middle).collect();
        all.sort_by(|a, b| a.distance(from).total_cmp(&b.distance(from)));
        all
    };
    let mut links = Vec::new();
    let mut extra = Vec::new();
    let from_entrance = by_distance(entrance);
    let mut linked = Vec::from_iter(from_entrance.first().copied());
    left.retain(|pos| !linked.contains(pos));
    links.extend(linked.iter().map(|to| Link { ends: [entrance, *to], extra: false }));
    while !left.is_empty() {
        let pairs = linked.iter().flat_map(|a| left.iter().map(move |b| [*a, *b]));
        let closest = pairs.min_by(|a, b| a[0].distance(a[1]).total_cmp(&b[0].distance(b[1])));
        let ends = closest.expect("neither is empty");
        links.push(Link { ends, extra: false });
        linked.push(ends[1]);
        left.retain(|pos| *pos != ends[1]);
    }
    if let Some(second) = from_entrance.get(1).filter(|_| rng.unit() < SECOND_WAY_IN) {
        extra.push(Link { ends: [entrance, *second], extra: true });
    }
    for exit in exits {
        let near = by_distance(exit.center());
        links.extend(near.first().map(|from| Link { ends: [*from, exit.center()], extra: false }));
        if let Some(second) = near.get(1).filter(|_| rng.unit() < SECOND_WAY_OUT) {
            extra.push(Link { ends: [*second, exit.center()], extra: true });
        }
    }
    links.extend(extra);
    links
}

/// The points that lines go along, and what it costs to go there.
struct Lattice {
    min: Vec2,
    size: IVec2,
    costs: Vec<u32>,
    /// The points that lines go through, and where each of those lines starts.
    lines: Vec<(Vec2, Vec2)>,
}

impl Lattice {
    fn new(bounds: Rect, rng: &mut Rng) -> Self {
        let area = bounds.grow(-LINE_MARGIN);
        let size = (area.size() / STEP).floor().as_ivec2() + 1;
        let detours = Noise::new(area, COST_AREA, rng);
        let costs = (0..size.x * size.y).map(|i| {
            let pos = area.min + vec2((i % size.x) as f32, (i / size.x) as f32) * STEP;
            let detour = detours.at(pos);
            (COST + DETOUR * detour * detour + rng.range(0.0, 8.0)) as u32
        });
        Self { min: area.min, size, costs: costs.collect(), lines: Vec::new() }
    }

    fn pos(&self, i: usize) -> Vec2 {
        let i = i as i32;
        self.min + vec2((i % self.size.x) as f32, (i / self.size.x) as f32) * STEP
    }

    fn closest(&self, pos: Vec2) -> usize {
        let at = ((pos - self.min) / STEP).round().as_ivec2();
        let at = at.clamp(IVec2::ZERO, self.size - 1);
        (at.y * self.size.x + at.x) as usize
    }

    fn step(&self, i: usize, way: usize) -> Option<usize> {
        let at = ivec2(i as i32 % self.size.x, i as i32 / self.size.x) + WAYS[way];
        let inside = at.cmpge(IVec2::ZERO).all() && at.cmplt(self.size).all();
        inside.then(|| (at.y * self.size.x + at.x) as usize)
    }

    /// The cheapest line between the ends of a link, with only turns of 45 and 90 degrees.
    fn add_line(&mut self, link: Link) -> Vec<Vec2> {
        let [start, goal] = link.ends.map(|end| self.closest(end));
        let costs: Vec<u32> = (0..self.costs.len())
            .map(|i| {
                let pos = self.pos(i);
                let near = self.lines.iter().filter(|(other, _)| other.distance(pos) < LINES_APART);
                let (mut beside, mut joins) = (false, false);
                for (other, from) in near {
                    beside = true;
                    // From the same place, so it is a fork. Otherwise it would go back to where
                    // another came from, and past the hollow.
                    joins |= other.distance(pos) < 1.0 && *from == link.ends[0];
                }
                match beside {
                    true if joins && !link.extra => self.costs[i] / 2,
                    true => self.costs[i] * 3,
                    false => self.costs[i],
                }
            })
            .collect();
        // A state is a point, and the direction one got there.
        let mut best = vec![u32::MAX; self.costs.len() * WAYS.len()];
        let mut from = vec![usize::MAX; best.len()];
        let mut next = BinaryHeap::new();
        for way in 0..WAYS.len() {
            best[start * WAYS.len() + way] = 0;
            next.push(Reverse((0, start * WAYS.len() + way)));
        }
        let mut end = None;
        while let Some(Reverse((cost, state))) = next.pop() {
            let (i, way) = (state / WAYS.len(), state % WAYS.len());
            if i == goal {
                end = Some(state);
                break;
            }
            if cost > best[state] {
                continue;
            }
            for turn in [0, 1, 2, 6, 7] {
                let new_way = (way + turn) % WAYS.len();
                let Some(other) = self.step(i, new_way) else { continue };
                let length = if new_way % 2 == 0 { 10 } else { 14 };
                let turned = turn.min(WAYS.len() - turn) as u32;
                let cost = cost + costs[other] * length + turned * TURN;
                let state_there = other * WAYS.len() + new_way;
                if cost < best[state_there] {
                    best[state_there] = cost;
                    from[state_there] = state;
                    next.push(Reverse((cost, state_there)));
                }
            }
        }
        let states = std::iter::successors(end, |state| {
            Some(from[*state]).filter(|before| *before != usize::MAX)
        });
        let mut line: Vec<Vec2> = states.map(|state| self.pos(state / WAYS.len())).collect();
        line.reverse();
        self.lines.extend(line.iter().map(|pos| (*pos, link.ends[0])));
        line
    }

    fn dead_ends(
        &mut self,
        entrance: Vec2,
        hollows: &[Hollow],
        exits: &[Rect],
        rng: &mut Rng,
    ) -> Vec<Vec<Vec2>> {
        let count = DEAD_ENDS[0] + rng.below(DEAD_ENDS[1] - DEAD_ENDS[0] + 1);
        let area = Rect { min: self.min, max: self.pos(self.costs.len() - 1) };
        let mut found: Vec<Vec<Vec2>> = Vec::new();
        for _ in 0..200 {
            if found.len() == count as usize || self.lines.is_empty() {
                break;
            }
            let (start, _) = self.lines[rng.below(self.lines.len() as u32) as usize];
            let way = rng.below(WAYS.len() as u32) as usize;
            // Most have a bend.
            let bent = (way + [0, 1, 7][rng.below(3) as usize]) % WAYS.len();
            let length = rng.range(DEAD_END_LENGTH[0], DEAD_END_LENGTH[1]);
            let part = |way: usize, length: f32| {
                let way = WAYS[way].as_vec2();
                way * (length / way.length() / STEP).round() * STEP
            };
            let bend = start + part(way, length * rng.range(0.35, 0.65));
            let end = bend + part(bent, length * 0.5);
            let free = |pos: Vec2, apart: f32| {
                area.contains(pos)
                    && self.lines.iter().all(|(other, _)| other.distance(pos) > apart)
                    && hollows.iter().all(|hollow| {
                        hollow.middle.distance(pos) > hollow.half.max_element() + apart * 0.7
                    })
                    && exits.iter().all(|exit| exit.center().distance(pos) > apart + 15.0)
                    && entrance.distance(pos) > apart + 15.0
            };
            if free(end, DEAD_END_APART) && free(bend.midpoint(end), LINES_APART) {
                let line = vec![start, bend, end];
                self.lines.extend(along(&line, STEP).into_iter().map(|pos| (pos, start)));
                found.push(line);
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Biome;

    fn all() -> impl Iterator<Item = (u64, Passages)> {
        let node = |seed| SectorNode { seed, biome: Biome::MaintenanceAccess, depth: 2 };
        (0..150).map(move |seed| (seed, Passages::new(node(seed))))
    }

    /// Is there a circle that the longest diagonal of a ship fits in?
    fn can_turn(cells: &Cells, pos: Vec2) -> bool {
        (0..64).all(|i| {
            let way = Vec2::from_angle(i as f32 * std::f32::consts::TAU / 64.0);
            (0..=8).all(|part| cells.at(pos + way * 11.7 * part as f32 / 8.0) == Cell::Void)
        })
    }

    #[test]
    fn ships_can_turn_around_at_junctions_and_docks() {
        let (mut tight, mut junctions, mut docks, mut all_docks) = (0, 0, 0, 0);
        for (_, map) in all() {
            let found = map.junctions();
            junctions += found.len();
            tight += found.iter().filter(|pos| !can_turn(&map.cells, **pos)).count();
            all_docks += map.streets.docks.len();
            docks +=
                map.streets.docks.iter().filter(|d| !can_turn(&map.cells, d.turning())).count();
        }
        assert!(junctions > 300, "{junctions}");
        assert_eq!(
            (tight, docks),
            (0, 0),
            "too tight, of {junctions} junctions and {all_docks} docks"
        );
    }

    /// Nobody gets stuck, as they can also turn around there, and fly back the same way.
    #[test]
    fn ships_can_fly_to_exits_dead_ends_and_docks_and_turn_around_there() {
        for (seed, map) in all() {
            let exits = map.exits.iter().map(Rect::center);
            let ends = map.dead_ends.iter().filter_map(|line| line.last()).copied();
            let mut goals: Vec<Vec2> = exits.chain(ends).collect();
            let clearance = map.cells.distances(Cell::Solid);
            for goal in &goals {
                let room = clearance[map.cells.index(*goal).unwrap()];
                assert!(room > 11.7, "{seed}: {room} at {goal}");
            }
            goals.extend(map.streets.docks.iter().map(|dock| dock.turning()));
            let ways = map.cells.ways_for_ship(map.entrance, vec2(6.5, 10.5), &goals);
            assert!(ways.iter().all(|way| *way), "{seed}: {ways:?}");
        }
    }

    #[test]
    fn lines_only_go_in_eight_directions_and_always_the_same() {
        for (seed, map) in all().take(40) {
            let node = SectorNode { seed, biome: Biome::MaintenanceAccess, depth: 2 };
            assert_eq!(map, Passages::new(node));
            for ends in map.lines.iter().chain(&map.dead_ends).flat_map(|line| line.windows(2)) {
                let along = (ends[1] - ends[0]).abs();
                let straight = along.min_element() < 0.01 || (along.x - along.y).abs() < 0.01;
                assert!(straight, "{seed}: {ends:?}");
            }
        }
    }

    /// Otherwise the hollows would only be at the end of a detour.
    #[test]
    fn exits_are_rarely_reached_without_passing_a_hollow() {
        let mut skipped = 0;
        for (_, mut map) in all() {
            for hollow in &map.hollows {
                let area = Rect { min: hollow.middle - 60.0, max: hollow.middle + 60.0 };
                map.cells.fill(area, Cell::Solid, |pos| hollow.contains(pos));
            }
            let exits: Vec<Vec2> = map.exits.iter().map(Rect::center).collect();
            let ways = map.cells.widest_ways(map.entrance, &exits);
            skipped += usize::from(ways.iter().any(|room| *room > 7.0));
        }
        assert!(skipped < 30, "{skipped} of 150");
    }

    #[test]
    fn maps_are_mostly_solid_and_not_all_alike() {
        let maps: Vec<_> = all().map(|(_, map)| map).collect();
        for map in &maps {
            let void = map.cells.share(Cell::Void);
            assert!((0.06..0.5).contains(&void), "{void}");
        }
        let islands = maps.iter().filter(|map| map.cells.islands() > 0).count();
        assert!((30..140).contains(&islands), "{islands}");
        for count in 1..=3 {
            assert!(maps.iter().any(|map| map.hollows.len() == count), "{count}");
        }
    }
}
