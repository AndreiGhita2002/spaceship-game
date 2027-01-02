//! Pipes, ducts and cable trays along the walls of streets. Something flows from the docks to every room by the
//! shortest way, and the more rooms a street leads to, the more there is in it. So people who follow thick pipes get to
//! a dock. Seen in the direction of the flow, pipes are always on the left and cables on the right. That way
//! most of them follow the walls around corners by themselves. The others go through the floor, below a grate.
//! All of them are placeholders.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
    f32::consts::{PI, TAU},
};

use glam::{IVec2, Mat3, Quat, Vec2, Vec3, vec2, vec3};
use sim::{Burrow, DoorKind, Grid, Rect, Rng, Slat, Structure, Tunnels, around, overlap};

use crate::{
    decor::Detail,
    scene::{Instance, Layer, instance},
    street_decals::Joint,
    street_decor::{Made, Spot, is_free, rng_at},
};

/// A street leads to at least this many rooms for pipes of each size.
const FOR_BIG: u32 = 3;
const FOR_DUCT: u32 = 7;
/// The same for cables. Streets that lead to fewer have a single one.
const FOR_WIRES: u32 = 2;
const FOR_TRAY: u32 = 4;
const FOR_MORE: u32 = 7;
/// How likely there are pipes in streets that lead to no room.
const ANYWAY: f32 = 0.5;
const DUCT_ABOVE: f32 = 0.45;
/// Half of how wide streets are, for something large to fit in.
const WIDE: f32 = 0.44;
/// Nothing is longer than this in one piece.
const PIECE: f32 = 6.0;
/// Half of how wide floors are at least to be rooms, as all streets are narrower.
pub const ROOM: f32 = 1.1;
/// The widest streets that they cross.
const ACROSS: f32 = 3.2;

/// Of the boxes that they end in: along the wall, and out of it. Posts of doors stick out a bit more.
const BOX: Vec2 = vec2(0.3, 0.132);
const GRATE: f32 = 0.3;
/// Walls are drawn a bit higher than this.
pub const WALL_TOP: f32 = 1.25;

/// Dull, as lamps make everything more orange, and only the lights of doors should look red or amber.
pub const COPPER: Vec3 = vec3(0.29, 0.25, 0.22);
pub const PAINTED: Vec3 = vec3(0.22, 0.27, 0.25);
pub const STEEL: Vec3 = vec3(0.36, 0.38, 0.4);
pub const GREY: Vec3 = vec3(0.3, 0.31, 0.31);
pub const DARK: Vec3 = vec3(0.07, 0.07, 0.08);

const CABLE: Vec3 = vec3(0.1, 0.1, 0.11);
const CLIP: Vec3 = vec3(0.42, 0.42, 0.4);
/// Of the boxes at rooms.
const FEED: Vec3 = vec3(0.46, 0.46, 0.43);

/// A try for a large grille every so many metres of wall, and how likely it is.
const GRILLES_APART: f32 = 12.0;
const GRILLES: f32 = 0.3;
/// How many of them have fans behind them.
const WITH_FANS: f32 = 0.5;

/// How many pieces of pipe have a valve.
const VALVES: f32 = 0.3;
const WHEEL: Vec3 = vec3(0.38, 0.38, 0.36);

/// How many pieces have another colour, which is the same for all of them in an area this large, in metres. So people
/// remember where they are by it. Nothing red, amber or green, like the lights of doors.
const ACCENTED: f32 = 0.22;
pub const AREA: f32 = 42.0;
const ACCENTS: [Vec3; 5] = [
    vec3(0.17, 0.19, 0.215),
    vec3(0.165, 0.205, 0.21),
    // Lamps turn anything closer to purple into red.
    vec3(0.185, 0.183, 0.215),
    vec3(0.38, 0.38, 0.37),
    vec3(0.265, 0.28, 0.295),
];

/// The colour of a piece, if it isn't just like the others. `kind` is a number for what it is.
pub fn accent(seed: u64, at: Vec2, kind: u64) -> Option<Vec3> {
    let area = (at / AREA).floor();
    let color = ACCENTS[rng_at(seed, area, 2).below(ACCENTS.len() as u32) as usize];
    (rng_at(seed, at, 3 + kind).unit() < ACCENTED).then_some(color)
}

/// What goes along walls, each at a height of its own, so they never cross.
#[derive(Clone, Copy, PartialEq)]
enum Lane {
    Small,
    Big,
    /// The largest are partly inside of the wall, so that they aren't in the way.
    Large,
    Huge,
    Duct,
    Conduit,
    /// A few cables below each other.
    Wires,
    Tray,
    /// Several pipes together, instead of a duct or tray.
    Bundle,
    /// A second tray above the other one.
    Upper,
}

/// Those of a bundle: how high they are, how far from the wall, and how thick.
const BUNDLE: [[f32; 3]; 3] = [[0.94, 0.015, 0.05], [1.01, 0.008, 0.115], [1.145, 0.012, 0.075]];

/// The same for cables.
const WIRES: [[f32; 3]; 3] = [[0.77, 0.01, 0.045], [0.825, 0.01, 0.035], [0.87, 0.01, 0.045]];

/// All that leads to rooms.
const CABLES: u16 = 1 << Lane::Conduit as u16
    | 1 << Lane::Wires as u16
    | 1 << Lane::Tray as u16
    | 1 << Lane::Upper as u16;

impl Lane {
    const ALL: [Self; 10] = [
        Self::Small,
        Self::Big,
        Self::Large,
        Self::Huge,
        Self::Duct,
        Self::Conduit,
        Self::Wires,
        Self::Tray,
        Self::Bundle,
        Self::Upper,
    ];

    fn bit(self) -> u16 {
        1 << self as u16
    }

    fn of(lanes: u16) -> impl Iterator<Item = Self> {
        Self::ALL.into_iter().filter(move |lane| lanes & lane.bit() != 0)
    }

    /// Lowest and highest place.
    fn heights(self) -> [f32; 2] {
        match self {
            Self::Small => [0.62, 0.68],
            Self::Big => [0.74, 0.85],
            Self::Large => [0.74, 0.91],
            Self::Huge => [0.86, 1.13],
            Self::Duct => [0.95, 1.17],
            Self::Conduit => [0.86, 0.9],
            Self::Wires => [0.77, 0.915],
            Self::Tray => [0.99, 1.05],
            Self::Upper => [1.15, 1.21],
            Self::Bundle => [0.94, 1.22],
        }
    }

    /// From the wall, and how thick it is.
    fn depth(self) -> [f32; 2] {
        match self {
            Self::Small => [0.02, 0.06],
            Self::Big => [0.01, 0.11],
            Self::Large => [-0.05, 0.17],
            Self::Huge => [-0.145, 0.27],
            Self::Duct => [0.0, 0.12],
            Self::Conduit => [0.01, 0.04],
            Self::Wires => [0.01, 0.045],
            Self::Tray | Self::Upper => [0.0, 0.12],
            Self::Bundle => [0.008, 0.115],
        }
    }
}

fn all_heights(lanes: u16) -> [f32; 2] {
    let heights = Lane::of(lanes).map(Lane::heights);
    heights.fold([f32::INFINITY, 0.0], |[low, high], [from, to]| [low.min(from), high.max(to)])
}

/// How things flow through one floor.
#[derive(Clone, Default)]
struct Flow {
    /// Where it comes in, in metres along the floor from its middle.
    entry: f32,
    /// The rooms that are right here.
    own: u32,
    /// Where it comes from: the floor, where on that, and half of how wide that is on this one.
    parent: Option<(usize, f32, f32)>,
    branches: Vec<Branch>,
}

/// Where it goes on to another floor.
#[derive(Clone)]
struct Branch {
    at: f32,
    /// Half of how wide the other one is, seen from here.
    half: f32,
    rooms: u32,
}

impl Flow {
    /// How many rooms a place leads to.
    pub fn at(&self, pos: f32) -> u32 {
        let side = (pos - self.entry).signum();
        let further = |branch: &&Branch| (branch.at - pos) * side > -branch.half;
        self.own + self.branches.iter().filter(further).map(|branch| branch.rooms).sum::<u32>()
    }
}

/// Where two floors meet, in metres along each of them.
fn meet(a: &Slat, b: &Slat) -> (f32, f32) {
    let between = b.middle - a.middle;
    let sin = a.along.perp_dot(b.along);
    let at = match sin.abs() > 0.05 {
        true => a.middle + a.along * (between.perp_dot(b.along) / sin),
        // One after the other.
        false => a.middle + between * (a.half.x / (a.half.x + b.half.x)),
    };
    let along =
        |floor: &Slat| (at - floor.middle).dot(floor.along).clamp(-floor.half.x, floor.half.x);
    (along(a), along(b))
}

/// Half of how wide one is where it meets another one, which it also crosses if they aren't at a right angle. Up to the
/// middle of what goes through the floor there, see `Plumber::cross`.
fn width_at(one: &Slat, other: &Slat) -> f32 {
    let sin = one.along.perp_dot(other.along).abs();
    if sin < 0.3 {
        return 0.01;
    }
    let aslant = one.along.dot(other.along).abs() / sin;
    (one.half.y / sin + other.half.y * aslant - BOX.y * 0.5).max(0.01)
}

/// For each floor that isn't a platform. Those that can't be reached have nothing.
fn flows(burrow: &Burrow, grid: &Grid) -> Vec<Flow> {
    let floors = &burrow.floors;
    let touch = |a: &Slat, b: &Slat| overlap(&a.corners(), &b.corners()).is_some_and(|o| o.0 > 0.2);
    let mut flows = vec![Flow::default(); floors.len()];
    let mut known = vec![false; floors.len()];
    // By distance in millimetres, as floats can't be sorted.
    let mut next = BinaryHeap::new();
    for platform in &burrow.platforms {
        for i in grid.near(around(platform)) {
            if touch(platform, &floors[i]) {
                next.push(Reverse((0_u32, i, None)));
            }
        }
    }
    let mut order = Vec::new();
    while let Some(Reverse((far, i, parent))) = next.pop() {
        if std::mem::replace(&mut known[i], true) {
            continue;
        }
        order.push(i);
        let floor = &floors[i];
        flows[i].own = u32::from(floor.half.y > ROOM);
        flows[i].entry = match parent {
            Some(parent) => {
                let (there, here) = meet(&floors[parent], floor);
                flows[i].parent = Some((parent, there, width_at(&floors[parent], floor)));
                here
            }
            None => {
                let to_dock = |p: &&Slat| (p.distance(floor.middle) * 1000.0) as u32;
                let dock = burrow.platforms.iter().min_by_key(to_dock).expect("it came from there");
                meet(floor, dock).0
            }
        };
        for other in grid.near(around(floor)) {
            if !known[other] && touch(floor, &floors[other]) {
                let length = (meet(floor, &floors[other]).0 - flows[i].entry).abs();
                next.push(Reverse((far + (length * 1000.0) as u32 + 100, other, Some(i))));
            }
        }
    }
    for i in order.into_iter().rev() {
        let rooms = flows[i].own + flows[i].branches.iter().map(|b| b.rooms).sum::<u32>();
        if let Some((parent, at, _)) = flows[i].parent {
            let half = width_at(&floors[i], &floors[parent]);
            flows[parent].branches.push(Branch { at, half, rooms });
        }
    }
    flows
}

/// What is along one straight piece of wall.
#[derive(Clone)]
pub struct Run {
    /// At the surface, with the floor to the left of `along`.
    start: Vec2,
    pub along: Vec2,
    pub length: f32,
    /// Up to where there is what.
    stretches: Vec<(f32, u16)>,
    /// What it is at the side of.
    pub floor: Option<usize>,
    /// Is it at the side of a floor, and not at its end?
    pub beside: bool,
    pub is_room: bool,
    before: Option<usize>,
    after: Option<usize>,
}

impl Run {
    fn end(&self) -> Vec2 {
        self.start + self.along * self.length
    }

    pub fn spot(&self, at: f32) -> Spot {
        Spot { at: self.start + self.along * at, along: self.along }
    }

    /// Not right at a corner, where what runs down would be on two walls.
    fn joint(&self, at: f32, low: f32, thick: f32) -> Option<Joint> {
        let is_on_it = at > 0.25 && at < self.length - 0.25;
        is_on_it.then(|| Joint { spot: self.spot(at), low, thick })
    }

    fn lanes_at(&self, at: f32) -> u16 {
        let here = self.stretches.iter().find(|(to, _)| at < *to);
        here.or(self.stretches.last()).map_or(0, |(_, lanes)| *lanes)
    }

    /// 0 is its start, and 1 its end.
    fn lanes_at_end(&self, end: usize) -> u16 {
        self.lanes_at(if end == 0 { 0.0 } else { self.length - 0.01 })
    }

    /// What is on one part of it.
    fn pieces(&self, [from, to]: [f32; 2]) -> Vec<([f32; 2], u16)> {
        let mut pieces = Vec::new();
        let mut start = 0.0;
        for (end, lanes) in &self.stretches {
            let piece = [from.max(start), to.min(*end)];
            if piece[1] - piece[0] > 0.01 {
                pieces.push((piece, *lanes));
            }
            start = *end;
        }
        // Without a gap at the very end.
        if let Some(last) = pieces.last_mut() {
            last.0[1] = to;
        }
        pieces
    }
}

fn runs(
    structure: &Structure,
    burrow: &Burrow,
    tunnels: &Tunnels,
    grid: &Grid,
    flows: &[Flow],
) -> Vec<Run> {
    let mut runs: Vec<Run> = tunnels.walls[..tunnels.inside]
        .iter()
        .map(|wall| {
            // They are a bit longer than what they stand beside, to close corners.
            let half = wall.half.x - wall.half.y;
            let middle = wall.middle + wall.along.perp() * wall.half.y;
            let front = middle + wall.along.perp() * 0.05;
            let here = Rect { min: front, max: front };
            let beside = grid.near(here).into_iter().find(|i| {
                let floor = &burrow.floors[*i];
                floor.contains(front) && floor.along.dot(wall.along).abs() > 0.999
            });
            let mut run = Run {
                start: middle - wall.along * half,
                along: wall.along,
                length: half * 2.0,
                stretches: Vec::new(),
                floor: beside,
                beside: beside.is_some(),
                is_room: beside.is_some_and(|i| burrow.floors[i].half.y > ROOM),
                before: None,
                after: None,
            };
            if let Some(i) = beside {
                let seed = structure.layout.seed;
                run.stretches = stretches(&burrow.floors[i], &flows[i], seed, &run);
                // Where a street goes straight on as another one, both are beside this wall.
                let area = Rect { min: run.start.min(run.end()), max: run.start.max(run.end()) };
                let edge =
                    |floor: &Slat| (run.start - floor.middle).dot(-run.along.perp()) - floor.half.y;
                for other in grid.near(area.grow(0.1)).into_iter().filter(|other| *other != i) {
                    let floor = &burrow.floors[other];
                    if floor.along.dot(run.along).abs() > 0.999 && edge(floor).abs() < 0.1 {
                        let middle = (floor.middle - run.start).dot(run.along);
                        let on_it = [middle - floor.half.x, middle + floor.half.x];
                        let theirs = stretches(floor, &flows[other], seed, &run);
                        run.stretches = with_cables(&run.stretches, &theirs, on_it);
                    }
                }
            }
            run
        })
        .collect();
    untangle(&mut runs, tunnels);
    connect(&mut runs);
    // Around the ends of streets, and past pieces that are too short for a box.
    for _ in 0..3 {
        for i in 0..runs.len() {
            let lanes = |other: Option<usize>, end: usize| {
                other.map_or(0, |other| runs[other].lanes_at_end(end))
            };
            let both = lanes(runs[i].before, 1) & lanes(runs[i].after, 0);
            let length = runs[i].length;
            if !runs[i].beside {
                runs[i].stretches = vec![(length, both)];
            } else if length < BOX.x * 1.5 {
                runs[i].stretches.iter_mut().for_each(|(_, lanes)| *lanes &= both);
            }
        }
    }
    runs
}

/// What is on a wall beside a floor, and up to where each of it goes.
fn stretches(floor: &Slat, flow: &Flow, seed: u64, run: &Run) -> Vec<(f32, u16)> {
    // The floor is to the left of `along`, so the wall is to the right of those who go that way.
    let way = floor.along.dot(run.along).signum();
    let start = (run.start - floor.middle).dot(floor.along);
    let on_run = |at: f32| (at - start) * way;
    let enters = flow.parent.map_or(0.0, |(.., half)| half);
    let branches = flow.branches.iter().map(|branch| {
        let past = (branch.at - flow.entry).signum() * branch.half;
        on_run(branch.at + past)
    });
    let changes = branches.chain([on_run(flow.entry) - enters]);
    let mut ends: Vec<f32> = changes.filter(|at| (0.3..run.length - 0.3).contains(at)).collect();
    ends.sort_by(f32::total_cmp);
    ends.push(run.length);
    let mut all: Vec<(f32, u16)> = Vec::new();
    let mut from = 0.0;
    for to in ends {
        let at = start + (from + to) * 0.5 * way;
        let past = (at - flow.entry) * way;
        // Cables are on the right of those who walk to rooms, and also cross the street where they come in.
        let cables = match past > -enters {
            true => cables(floor, flow.at(flow.entry + past.max(0.01) * way)),
            false => 0,
        };
        let lanes = match cables {
            0 if past < 0.0 => pipes(floor, flow.at(at), seed),
            _ => cables | duct_above(floor, cables, seed),
        };
        match all.last_mut() {
            Some(last) if last.1 == lanes => last.0 = to,
            _ => all.push((to, lanes)),
        }
        from = to;
    }
    all
}

/// Adds the cables of another street, from where to where that is beside the wall.
fn with_cables(
    ours: &[(f32, u16)],
    theirs: &[(f32, u16)],
    [from, to]: [f32; 2],
) -> Vec<(f32, u16)> {
    let at = |all: &[(f32, u16)], pos: f32| {
        all.iter().find(|(end, _)| pos < *end).map_or(0, |(_, lanes)| *lanes)
    };
    let length = ours.last().map_or(0.0, |(end, _)| *end);
    let ends = ours.iter().chain(theirs).map(|(end, _)| *end).chain([from, to]);
    let mut ends = Vec::from_iter(ends.filter(|end| *end > 0.0 && *end <= length));
    ends.sort_by(f32::total_cmp);
    let mut all: Vec<(f32, u16)> = Vec::new();
    let mut start = 0.0;
    for end in ends {
        let middle = (start + end) * 0.5;
        let (mine, other) = (at(ours, middle), at(theirs, middle) & CABLES);
        let is_beside = (from..to).contains(&middle);
        let lanes = if mine & CABLES == 0 && other != 0 && is_beside { other } else { mine };
        match all.last_mut() {
            Some(last) if last.1 == lanes => last.0 = end,
            _ => all.push((end, lanes)),
        }
        start = end;
    }
    all
}

/// For streets that lead to so many rooms. Nothing if there are none, so that people always find a room if they follow
/// cables away from a dock. The fewer there are, the closer it is.
fn cables(floor: &Slat, rooms: u32) -> u16 {
    let is_wide = floor.half.y > WIDE;
    match rooms {
        0 => 0,
        FOR_MORE.. if is_wide => Lane::Upper.bit() | Lane::Tray.bit() | Lane::Wires.bit(),
        FOR_TRAY.. if is_wide => Lane::Tray.bit() | Lane::Wires.bit(),
        FOR_WIRES.. => Lane::Wires.bit(),
        _ => Lane::Conduit.bit(),
    }
}

/// Where there is no tray, some streets have a duct above their cables.
fn duct_above(floor: &Slat, cables: u16, seed: u64) -> u16 {
    let is_free = cables != 0 && cables & (Lane::Tray.bit() | Lane::Upper.bit()) == 0;
    let has_it = rng_at(seed, floor.middle, 2).unit() < DUCT_ABOVE;
    if is_free && has_it && floor.half.y > WIDE { Lane::Duct.bit() } else { 0 }
}

/// Several things above each other on most walls.
fn pipes(floor: &Slat, mut rooms: u32, seed: u64) -> u16 {
    if rooms == 0 {
        rooms = u32::from(rng_at(seed, floor.middle, 0).unit() < ANYWAY);
    }
    let mut rng = rng_at(seed, floor.middle, 1);
    let (kind, second, third) = (rng.unit(), rng.unit(), rng.unit());
    let small = if third < 0.7 { Lane::Small.bit() } else { 0 };
    // Below something large that is higher up.
    let middle = match second {
        ..0.45 => Lane::Big.bit(),
        ..0.65 => Lane::Large.bit(),
        _ => 0,
    };
    let big = if second < 0.6 { Lane::Big.bit() } else { 0 };
    let is_wide = floor.half.y > WIDE;
    match rooms {
        0 => 0,
        FOR_DUCT.. if is_wide => match kind {
            ..0.45 => Lane::Duct.bit() | middle | small,
            ..0.7 => Lane::Huge.bit() | Lane::Small.bit(),
            _ => Lane::Bundle.bit() | big | small,
        },
        FOR_BIG.. => match kind {
            ..0.4 if is_wide => Lane::Duct.bit() | middle | small,
            ..0.6 => Lane::Large.bit() | small,
            ..0.85 => Lane::Bundle.bit() | big | small,
            _ => Lane::Big.bit() | Lane::Small.bit(),
        },
        _ => match kind {
            ..0.25 if is_wide => Lane::Duct.bit() | small,
            ..0.45 => Lane::Small.bit(),
            ..0.9 => Lane::Big.bit() | small,
            _ => 0,
        },
    }
}

/// Streets that overlap have walls on top of each other. This cuts them, so that one follows the other. Nothing is left
/// of those that are all within another one.
fn untangle(runs: &mut [Run], tunnels: &Tunnels) {
    const CLOSE: f32 = 0.02;
    let whole = runs.to_vec();
    for (i, run) in whole.iter().enumerate() {
        for other in tunnels.near(around(&tunnels.walls[i])) {
            let Some(next) = whole.get(other).filter(|_| other != i) else { continue };
            let off = next.start - run.start;
            let (start, aside) = (off.dot(run.along), off.dot(run.along.perp()));
            if aside.abs() > CLOSE || next.along.dot(run.along) < 0.9999 {
                continue;
            }
            let end = start + next.length;
            // The first one counts if they are the same.
            let same = start.abs() < CLOSE && (end - run.length).abs() < CLOSE;
            let within = start < CLOSE && end > run.length - CLOSE;
            if within && (!same || other < i) {
                runs[i].length = 0.0;
                runs[i].stretches = Vec::new();
                runs[i].beside = false;
            } else if start > CLOSE && start < run.length && end > run.length + CLOSE {
                runs[i].length = runs[i].length.min(start);
            }
        }
    }
}

/// Finds which one goes on where another ends.
fn connect(runs: &mut [Run]) {
    const SAME: f32 = 0.06;
    let square = |pos: Vec2| pos.floor().as_ivec2();
    let mut starts: BTreeMap<[i32; 2], Vec<usize>> = BTreeMap::new();
    for (i, run) in runs.iter().enumerate() {
        if run.length > 0.0 {
            starts.entry(square(run.start).to_array()).or_default().push(i);
        }
    }
    for i in 0..runs.len() {
        if runs[i].length == 0.0 {
            continue;
        }
        let end = runs[i].end();
        let squares = (-1..=1).flat_map(|x| (-1..=1).map(move |y| IVec2::new(x, y)));
        let near = squares.filter_map(|off| starts.get(&(square(end) + off).to_array())).flatten();
        let far = |other: &usize| runs[*other].start.distance(end);
        let closest = near.copied().filter(|other| *other != i && far(other) < SAME);
        let closest = closest.min_by(|a, b| far(a).total_cmp(&far(b)));
        if let Some(other) = closest.filter(|other| runs[*other].before.is_none()) {
            runs[i].after = Some(other);
            runs[other].before = Some(i);
        }
    }
}

/// What others have to keep clear of.
pub struct Pipes {
    /// By the number of the wall.
    pub runs: Vec<Run>,
    /// Where boxes and other things are, in metres along each of them: their middle and half of their width.
    boxes: Vec<Vec<(f32, f32)>>,
    /// In floors.
    pub grates: Vec<Slat>,
    pub joints: Vec<Joint>,
    /// Walls with a box beside the entrance of a room, and where on them.
    pub feeds: Vec<(usize, f32)>,
    flows: Vec<Flow>,
}

impl Pipes {
    /// How high the free part of a wall is, this far to both sides of a place.
    pub fn free_below(&self, wall: usize, at: Vec2, half: f32) -> f32 {
        let run = &self.runs[wall];
        let at = (at - run.start).dot(run.along);
        let is_on_it = at > half && at + half < run.length;
        let pieces = run.pieces([(at - half).max(0.0), (at + half).min(run.length)]);
        let lanes = pieces.iter().fold(0, |all, (_, lanes)| all | lanes);
        let top = all_heights(lanes)[0].min(WALL_TOP);
        if is_on_it && self.is_clear(wall, run.start + run.along * at, half) { top } else { 0.0 }
    }

    /// Are there only pipes, this far to both sides of a place?
    pub fn is_clear(&self, wall: usize, at: Vec2, half: f32) -> bool {
        let run = &self.runs[wall];
        let at = (at - run.start).dot(run.along);
        self.boxes[wall].iter().all(|(other, wide)| (other - at).abs() > half + wide)
    }

    /// To how many rooms a floor leads at this place, in metres from its middle.
    pub fn rooms_from(&self, floor: usize, at: f32) -> u32 {
        self.flows[floor].at(at)
    }

    /// Does a wall end there, instead of going straight on as another one? 0 is its start, and 1 its end.
    pub fn is_corner(&self, run: &Run, end: usize) -> bool {
        let next = if end == 0 { run.before } else { run.after };
        next.is_none_or(|next| self.runs[next].along.dot(run.along) < 0.98)
    }

    /// Nothing but pipes goes where furniture covers the wall.
    pub fn hide_behind(&mut self, structure: &Structure) {
        for piece in structure.layout.burrow.iter().flat_map(|burrow| &burrow.furniture) {
            let Slat { middle, along, half } = piece.shape;
            for (run, boxes) in self.runs.iter().zip(&mut self.boxes) {
                let off = middle - run.start;
                let (at, out) = (off.dot(run.along), off.dot(run.along.perp()));
                let is_behind = along.dot(run.along) > 0.99 && (0.0..half.y + 0.3).contains(&out);
                if is_behind && at > 0.0 && at < run.length {
                    boxes.push((at, half.x));
                }
            }
        }
    }

    /// Nothing else goes there from now on.
    pub fn take(&mut self, wall: usize, at: Vec2, half: f32) {
        let run = &self.runs[wall];
        self.boxes[wall].push(((at - run.start).dot(run.along), half));
    }
}

/// Where something goes into the wall, or below the floor.
struct End {
    at: f32,
    lanes: u16,
    below: bool,
}

struct Plumber<'a> {
    burrow: &'a Burrow,
    tunnels: &'a Tunnels,
    runs: Vec<Run>,
    boxes: Vec<Vec<(f32, f32)>>,
    grates: Vec<Slat>,
    /// From where to where on each wall.
    grilles: Vec<Vec<[f32; 2]>>,
    ends: Vec<Vec<End>>,
    flows: Vec<Flow>,
    /// Rooms with a box at their entrance, and where those are.
    fed: Vec<usize>,
    feeds: Vec<(usize, f32)>,
    joints: Vec<Joint>,
    seed: u64,
    made: &'a mut Vec<Made>,
}

pub fn lay(structure: &Structure, made: &mut Vec<Made>) -> Option<Pipes> {
    let Plumber { runs, boxes, grates, flows, joints, feeds, .. } = plumb(structure, made)?;
    Some(Pipes { runs, boxes, grates, joints, feeds, flows })
}

fn plumb<'a>(structure: &'a Structure, made: &'a mut Vec<Made>) -> Option<Plumber<'a>> {
    let (burrow, tunnels) = (structure.layout.burrow.as_ref()?, structure.tunnels.as_ref()?);
    let grid = Grid::new(&Vec::from_iter(burrow.floors.iter().map(around)));
    let flows = flows(burrow, &grid);
    let runs = runs(structure, burrow, tunnels, &grid, &flows);
    let boxes = vec![Vec::new(); runs.len()];
    let grilles = vec![Vec::new(); runs.len()];
    let ends = runs.iter().map(|_| Vec::new()).collect();
    let mut plumber = Plumber {
        burrow,
        tunnels,
        runs,
        boxes,
        grates: Vec::new(),
        grilles,
        ends,
        flows,
        fed: Vec::new(),
        feeds: Vec::new(),
        joints: Vec::new(),
        seed: structure.layout.seed,
        made,
    };
    for i in 0..plumber.runs.len() {
        plumber.grilles(structure, i);
    }
    for i in 0..plumber.runs.len() {
        plumber.along(i);
    }
    for i in 0..plumber.runs.len() {
        plumber.end_boxes(i);
    }
    plumber.feed_rooms(structure);
    Some(plumber)
}

impl Plumber<'_> {
    /// Everything on one piece of wall.
    fn along(&mut self, i: usize) {
        let run = self.runs[i].clone();
        if run.stretches.iter().all(|(_, lanes)| *lanes == 0) {
            return;
        }
        let others =
            [run.before, run.after].map(|other| other.map(|other| self.runs[other].clone()));
        // How much further those go that are a metre away from the wall.
        let further = |end: usize| {
            let other = others[end].as_ref().expect("they go on there");
            let [a, b] = if end == 0 { [other, &run] } else { [&run, other] };
            -(a.along.angle_to(b.along) * 0.5).tan()
        };
        // Not where a wall turns back at once.
        let goes_on = |end: usize| match &others[end] {
            Some(other) if run.along.angle_to(other.along).abs() < 2.5 => {
                run.lanes_at_end(end) & other.lanes_at_end(1 - end)
            }
            _ => 0,
        };
        let parts = self.free_parts(i);
        for (n, [from, to]) in parts.iter().copied().enumerate() {
            let is_first = n == 0 && from == 0.0;
            let is_last = n + 1 == parts.len() && to == run.length;
            let is_end = [is_first, is_last];
            let on = [0, 1].map(|end| if is_end[end] { goes_on(end) } else { 0 });
            let pieces = run.pieces([from, to]);
            for lane in Lane::ALL {
                // From where to where it goes without an end in between.
                let mut next = 0;
                while let Some(first) =
                    (next..pieces.len()).find(|piece| pieces[*piece].1 & lane.bit() != 0)
                {
                    let has_it = |piece: &usize| pieces[*piece].1 & lane.bit() != 0;
                    let last = (first..pieces.len()).take_while(has_it).last().unwrap_or(first);
                    next = last + 1;
                    let is_part_end = [first == 0, next == pieces.len()];
                    let joint = is_part_end[1] && on[1] & lane.bit() != 0;
                    // Up to where those at this distance from the wall meet, or to the middle of a box.
                    let ends = |off: f32| {
                        let more = [0, 1].map(|end| match on[end] & lane.bit() != 0 {
                            _ if !is_part_end[end] => 0.0,
                            true => off * further(end),
                            false => -BOX.x * 0.5,
                        });
                        [pieces[first].0[0] - more[0], pieces[last].0[1] + more[1]]
                    };
                    self.lane_or_bundle(&run, lane, ends, joint);
                }
            }
            for end in [0, 1] {
                let here = if end == 0 { pieces.first() } else { pieces.last() };
                let ended = here.map_or(0, |piece| piece.1) & !on[end];
                if ended == 0 {
                    continue;
                }
                let at = if end == 0 { from + BOX.x * 0.5 } else { to - BOX.x * 0.5 };
                let below = is_end[end] && self.cross(i, end, ended);
                self.end_at(i, at, ended, below);
            }
            for pair in pieces.windows(2) {
                self.end_at(i, pair[1].0[0], pair[0].1 ^ pair[1].1, false);
            }
        }
    }

    /// `ends` says from where to where it goes, for something this far from the wall.
    fn lane_or_bundle(
        &mut self,
        run: &Run,
        lane: Lane,
        ends: impl Fn(f32) -> [f32; 2],
        joint: bool,
    ) {
        let [gap, thick] = lane.depth();
        match lane {
            Lane::Bundle => {
                for (n, [_, gap, thick]) in BUNDLE.into_iter().enumerate() {
                    self.bundled(run, n, ends(gap + thick * 0.5), joint);
                }
                self.mounts(run, ends(0.0));
            }
            Lane::Wires => {
                for (n, [_, gap, thick]) in WIRES.into_iter().enumerate() {
                    self.cable(run, WIRES[n], ends(gap + thick * 0.5), joint);
                }
                self.clips(run, lane, ends(0.0));
            }
            Lane::Conduit => {
                let [low, _] = lane.heights();
                self.cable(run, [low, gap, thick], ends(gap + thick * 0.5), joint);
                self.clips(run, lane, ends(0.0));
            }
            _ => self.lane(run, lane, ends(gap + thick * 0.5), joint),
        }
    }

    /// Shown from as far away as walls are, because people follow them.
    fn cable(&mut self, run: &Run, [low, gap, thick]: [f32; 3], ends: [f32; 2], joint: bool) {
        let [from, to] = ends;
        let count = ((to - from) / PIECE).ceil();
        let length = (to - from) / count;
        if to - from < 0.02 {
            return;
        }
        for part in 0..count as usize {
            let spot = run.spot(from + length * (part as f32 + 0.5));
            self.made.push(spot.pipe(Detail::Low, low, thick, gap, length, CABLE));
        }
        if joint {
            let shape = run.spot(to).place(vec2(0.0, low), Vec3::splat(thick), CABLE);
            self.made.push(Made { detail: Detail::Low, round: true, shape: away(shape, gap) });
        }
    }

    /// What holds cables. Pale, so that people see dark cables in the dark.
    fn clips(&mut self, run: &Run, lane: Lane, [from, to]: [f32; 2]) {
        let [low, high] = lane.heights();
        let [gap, thick] = lane.depth();
        let count = ((to - from) / 0.9) as usize;
        for i in 0..count {
            let spot = run.spot(from + (to - from) * (i as f32 + 0.5) / count as f32);
            let size = vec3(0.045, gap + thick + 0.006, high - low + 0.03);
            self.made.push(spot.made(Detail::Medium, vec2(0.0, low - 0.015), size, CLIP));
        }
    }

    /// Where a street leads into a room, cables end in a box that looks like no other.
    fn feed_rooms(&mut self, structure: &Structure) {
        const SIZE: Vec3 = vec3(0.34, 0.1, 0.42);
        /// From the entrance, in metres.
        const FURTHEST: f32 = 4.5;
        /// Half of how long streets are at least to have one.
        const SHORT: f32 = 2.0;
        for (room, flow) in self.flows.iter().enumerate() {
            let Some((mut parent, mut there, _)) = flow.parent.filter(|_| flow.own > 0) else {
                continue;
            };
            // Most rooms are at the end of a few metres of street, which are too short for it.
            let mut inside = room;
            while let Some((street, at, _)) = self.flows[parent].parent
                && self.burrow.floors[parent].half.x < SHORT
            {
                inside = parent;
                (parent, there) = (street, at);
            }
            let street = &self.burrow.floors[parent];
            let side = (self.burrow.floors[inside].middle - street.middle).dot(street.along.perp());
            let entrance = street.middle
                + street.along * there
                + street.along.perp() * side.clamp(-street.half.y, street.half.y);
            let mut best: Option<(f32, usize, f32)> = None;
            let area = Rect { min: entrance, max: entrance }.grow(FURTHEST);
            for i in self.tunnels.near(area).into_iter().filter(|i| *i < self.runs.len()) {
                let run = &self.runs[i];
                // Rather outside, where people look for the room.
                let more = match run.floor {
                    Some(floor) if floor == parent => 0.0,
                    Some(floor) if floor == room => 2.0,
                    _ => continue,
                };
                for step in 0..(run.length / 0.15) as usize {
                    let at = step as f32 * 0.15;
                    let spot = run.spot(at);
                    let far = spot.at.distance(entrance) + more;
                    let wide = SIZE.x * 0.5 + 0.02;
                    if far > FURTHEST
                        || best.is_some_and(|best| best.0 <= far)
                        || [at - wide, at + wide].iter().any(|at| run.lanes_at(*at) & CABLES == 0)
                        || self.boxes[i]
                            .iter()
                            .any(|(other, half)| (other - at).abs() < half + wide)
                        || !is_free(structure, i, spot, SIZE.x * 0.5)
                    {
                        continue;
                    }
                    best = Some((far, i, at));
                }
            }
            let Some((_, i, at)) = best else { continue };
            let spot = self.runs[i].spot(at);
            let [cables, _] = all_heights(self.runs[i].lanes_at(at) & CABLES);
            let low = cables - 0.1 - SIZE.z;
            self.boxes[i].push((at, SIZE.x * 0.5));
            self.fed.push(room);
            self.feeds.push((i, at));
            self.made.push(spot.made(Detail::Low, vec2(0.0, low), SIZE, GREY));
            let lid = vec3(SIZE.x - 0.05, SIZE.y + 0.012, SIZE.z - 0.05);
            self.made.push(spot.made(Detail::Low, vec2(0.0, low + 0.025), lid, FEED));
            for stripe in 0..3 {
                let up = low + 0.1 + stripe as f32 * 0.075;
                let size = vec3(SIZE.x - 0.13, SIZE.y + 0.018, 0.03);
                self.made.push(spot.made(Detail::Low, vec2(0.0, up), size, DARK));
            }
            for off in [-0.09, 0.0, 0.09] {
                let size = vec3(0.035, 0.035, cables + 0.03 - low - SIZE.z);
                let shape = spot.place(vec2(off, low + SIZE.z), size, CABLE);
                self.made.push(Made { detail: Detail::Low, round: true, shape: away(shape, 0.02) });
            }
        }
    }

    /// Large ones here and there, which pipes don't cover. They are higher than people, and than walls are drawn.
    fn grilles(&mut self, structure: &Structure, i: usize) {
        const HIGH: f32 = 2.1;
        const LOW: f32 = 0.06;
        let run = self.runs[i].clone();
        if !run.beside {
            return;
        }
        for part in 0..(run.length / GRILLES_APART).ceil() as usize {
            let from = part as f32 * GRILLES_APART;
            let space = (run.length - from).min(GRILLES_APART);
            let mut rng = rng_at(self.seed, run.start + run.along * from, 60);
            let (chance, at, upright) = (rng.unit(), rng.unit(), rng.unit() < 0.5);
            let wide = [0.9, 1.3, 1.8][rng.below(3) as usize];
            // Room for the boxes that pipes end in.
            let free = space - wide - BOX.x * 4.0;
            if chance > GRILLES || free < 0.0 {
                continue;
            }
            let at = from + space * 0.5 + (at - 0.5) * free;
            let spot = run.spot(at);
            // Cables that lead to rooms don't get interrupted for long, or right at a corner.
            let near = [at - wide * 0.5 - 1.5, at + wide * 0.5 + 1.5];
            let has_cables = near.iter().any(|at| run.lanes_at(*at) & CABLES != 0);
            let is_in_the_way = wide > 1.5 || near[0] < 0.0 || near[1] > run.length;
            if (has_cables && is_in_the_way) || !is_free(structure, i, spot, wide * 0.5) {
                continue;
            }
            self.grilles[i].push([at - wide * 0.5, at + wide * 0.5]);
            self.boxes[i].push((at, wide * 0.5));
            let color = accent(self.seed, spot.at, 61).unwrap_or(GREY);
            let hole = vec3(wide - 0.06, 0.02, HIGH - 0.06);
            self.made.push(spot.made(Detail::Low, vec2(0.0, LOW + 0.03), hole, DARK * 0.5));
            if rng.unit() < WITH_FANS {
                // As many as fit above each other.
                let size = wide - 0.18;
                let count = ((HIGH - 0.14) / size) as usize;
                for n in 0..count {
                    let up = LOW + 0.07 + (HIGH - 0.14) * (n as f32 + 0.5) / count as f32;
                    large_fan(self.made, spot, up, size * 0.5, &mut rng);
                }
            }
            let mut bar = |detail, at: Vec2, size: Vec3, color: Vec3| {
                self.made.push(spot.made(detail, at, size, color));
            };
            for side in [-1.0, 1.0] {
                let at = vec2(side * (wide * 0.5 - 0.035), LOW);
                bar(Detail::Low, at, vec3(0.07, 0.085, HIGH), color);
            }
            for up in [LOW, LOW + HIGH - 0.07] {
                bar(Detail::Low, vec2(0.0, up), vec3(wide, 0.09, 0.07), color);
            }
            let (across, along_it) = (HIGH - 0.14, wide - 0.14);
            if upright {
                let count = (along_it / 0.11) as usize;
                for n in 0..count {
                    let at = ((n as f32 + 0.5) / count as f32 - 0.5) * along_it;
                    let size = vec3(0.035, 0.055, across);
                    bar(Detail::Low, vec2(at, LOW + 0.07), size, color * 0.8);
                }
                bar(Detail::Medium, vec2(0.0, LOW + HIGH * 0.5), vec3(along_it, 0.07, 0.05), color);
            } else {
                let count = (across / 0.13) as usize;
                for n in 0..count {
                    let up = LOW + 0.07 + across * (n as f32 + 0.5) / count as f32 - 0.02;
                    bar(Detail::Low, vec2(0.0, up), vec3(along_it, 0.055, 0.045), color * 0.8);
                }
                bar(Detail::Medium, vec2(0.0, LOW), vec3(0.05, 0.07, HIGH), color);
            }
        }
    }

    /// The parts of a wall without grilles, where no heavy door can swing against it.
    fn free_parts(&self, i: usize) -> Vec<[f32; 2]> {
        let run = &self.runs[i];
        let wall = Slat::between(run.start, run.end(), 0.2);
        let mut parts = vec![[0.0, run.length]];
        let without = |parts: Vec<[f32; 2]>, [from, to]: [f32; 2]| -> Vec<[f32; 2]> {
            let cut = |[a, b]: [f32; 2]| [[a, b.min(from)], [a.max(to), b]];
            parts.into_iter().flat_map(cut).filter(|[a, b]| b - a > BOX.x * 2.0).collect()
        };
        for [from, to] in &self.grilles[i] {
            parts = without(parts, [from - 0.05, to + 0.05]);
        }
        for door in &self.burrow.doors {
            if door.shape.distance(run.start) > run.length + 4.0 {
                continue;
            }
            let mut open = sim::Door::new(DoorKind::Street(*door), 0);
            open.open = 1.0;
            let Some(leaf) = open.leaf() else { continue };
            if overlap(&leaf.corners(), &wall.corners()).is_none() {
                continue;
            }
            let places = leaf.corners().map(|corner| (corner - run.start).dot(run.along));
            let [from, to] = [
                places.iter().copied().fold(f32::INFINITY, f32::min) - 0.1,
                places.iter().copied().fold(f32::NEG_INFINITY, f32::max) + 0.1,
            ];
            parts = without(parts, [from, to]);
        }
        parts
    }

    /// One thing from one place to another. `joint` is if it goes on around a corner.
    fn lane(&mut self, run: &Run, lane: Lane, [from, to]: [f32; 2], joint: bool) {
        if to - from < 0.02 {
            return;
        }
        let [gap, thick] = lane.depth();
        let [low, high] = lane.heights();
        let count = ((to - from) / PIECE).ceil();
        let length = (to - from) / count;
        for part in 0..count as usize {
            let middle = from + length * (part as f32 + 0.5);
            let spot = run.spot(middle);
            let last = part + 1 == count as usize;
            let accent = accent(self.seed, spot.at, lane as u64);
            let mut pipe = |detail, color| {
                self.made.push(spot.pipe(detail, low, thick, gap, length, color));
                if !last || joint {
                    // Covers the seam, whichever way it goes on.
                    let size = vec3(thick + 0.025, thick + 0.025, thick + 0.025);
                    let end = run.spot(middle + length * 0.5);
                    let shape = end.place(vec2(0.0, low - 0.0125), size, color * 0.8);
                    self.made.push(Made { detail, round: true, shape: away(shape, gap - 0.0125) });
                    self.joints.extend(run.joint(middle + length * 0.5, low, thick));
                }
            };
            match lane {
                Lane::Small => pipe(Detail::Medium, accent.unwrap_or(COPPER)),
                Lane::Big => pipe(Detail::Low, accent.unwrap_or(PAINTED)),
                Lane::Large | Lane::Huge => {
                    let color =
                        accent.unwrap_or(if lane == Lane::Huge { STEEL * 0.75 } else { PAINTED });
                    self.made.push(spot.pipe(Detail::Low, low, thick, gap, length, color));
                    let flanges = (length / 2.4).ceil() as usize;
                    for flange in 0..flanges {
                        let at = ((flange as f32 + 0.5) / flanges as f32 - 0.5) * length;
                        self.joints.extend(run.joint(middle + at, low, thick));
                        for (wider, long, shade) in [(0.008, 0.26, 0.85), (0.018, 0.07, 1.15)] {
                            let (low, gap) = (low - wider * 0.5, gap - wider * 0.5);
                            let spot = run.spot(middle + at);
                            let color = color * shade;
                            let pipe =
                                spot.pipe(Detail::Medium, low, thick + wider, gap, long, color);
                            self.made.push(pipe);
                        }
                    }
                    if !last || joint {
                        let size = Vec3::splat(thick + 0.01);
                        let end = run.spot(middle + length * 0.5);
                        let shape = end.place(vec2(0.0, low - 0.005), size, color * 0.9);
                        let shape = away(shape, gap - 0.005);
                        self.made.push(Made { detail: Detail::Low, round: true, shape });
                    }
                }
                Lane::Duct => {
                    let color = accent.unwrap_or(STEEL);
                    let size = vec3(length, thick, high - low);
                    self.made.push(spot.made(Detail::Low, vec2(0.0, low), size, color));
                    let seams = (length / 1.5).ceil() as usize;
                    for seam in 0..seams {
                        let at = ((seam as f32 + 0.5) / seams as f32 - 0.5) * length;
                        let size = vec3(0.05, thick + 0.01, high - low + 0.02);
                        let at = vec2(at, low - 0.01);
                        self.made.push(spot.made(Detail::Medium, at, size, color * 0.75));
                    }
                    if joint && last {
                        let size = vec3(thick, thick, high - low);
                        let end = run.spot(middle + length * 0.5);
                        let shape = end.place(vec2(0.0, low), size, color * 0.9);
                        self.made.push(Made { detail: Detail::Low, round: true, shape });
                    }
                }
                Lane::Conduit | Lane::Wires | Lane::Bundle => {
                    unreachable!("those are laid one by one")
                }
                Lane::Tray | Lane::Upper => {
                    // Reaches to the corner itself, where the next one starts.
                    let color = accent.unwrap_or(GREY);
                    let size = vec3(length, thick, 0.015);
                    self.made.push(spot.made(Detail::Low, vec2(0.0, low), size, color));
                    let lip = spot.place(vec2(0.0, low), vec3(length, 0.012, high - low), color);
                    let shape = away(lip, thick - 0.012);
                    self.made.push(Made { detail: Detail::Low, round: false, shape });
                    let cables =
                        [(0.012, 0.03, DARK), (0.048, 0.022, PAINTED), (0.076, 0.026, DARK)];
                    for (off, thick, color) in cables {
                        let size = vec3(length, thick, thick);
                        let shape = away(spot.place(vec2(0.0, low + 0.015), size, color), off);
                        self.made.push(Made { detail: Detail::Medium, round: false, shape });
                    }
                }
            }
            if matches!(lane, Lane::Small | Lane::Big)
                && length > 1.0
                && rng_at(self.seed, spot.at, 20).unit() < VALVES
            {
                self.valve(run.spot(middle + length * 0.2), lane);
            }
            if matches!(lane, Lane::Big | Lane::Tray | Lane::Upper) {
                // What holds them.
                let brackets = (length / 2.0) as usize;
                for bracket in 0..brackets {
                    let at = ((bracket as f32 + 0.5) / brackets as f32 - 0.5) * length;
                    let size = vec3(0.04, gap + thick * 0.8, 0.03);
                    let at = vec2(at, low - 0.03);
                    self.made.push(spot.made(Detail::High, at, size, DARK));
                }
            }
        }
    }

    /// Its wheel lies above the pipe, where people see it from above.
    fn valve(&mut self, spot: Spot, lane: Lane) {
        let [low, high] = lane.heights();
        let [gap, thick] = lane.depth();
        let body = thick + 0.03;
        let shape = spot.place(vec2(0.0, low - 0.015), vec3(0.12, body, body), GREY);
        self.made.push(Made {
            detail: Detail::Medium,
            round: false,
            shape: away(shape, gap - 0.01),
        });
        // On thin ones it stands out, or it would be inside of the wall.
        for (wide, up, tall, color) in [(0.025, 0.0, 0.035, DARK), (0.13, 0.028, 0.014, WHEEL)] {
            let off = (gap + thick * 0.5 - wide * 0.5).max(0.004);
            let shape = spot.place(vec2(0.0, high + up), vec3(wide, wide, tall), color);
            self.made.push(Made { detail: Detail::Medium, round: true, shape: away(shape, off) });
        }
    }

    /// One pipe of a bundle, with flared connectors here and there.
    fn bundled(&mut self, run: &Run, n: usize, [from, to]: [f32; 2], joint: bool) {
        /// About how far connectors are apart.
        const APART: f32 = 2.6;
        let [low, gap, thick] = BUNDLE[n];
        let detail = Detail::Low;
        let count = ((to - from) / PIECE).ceil();
        let length = (to - from) / count;
        if length < 0.02 {
            return;
        }
        for part in 0..count as usize {
            let middle = from + length * (part as f32 + 0.5);
            let spot = run.spot(middle);
            let plain = [COPPER, PAINTED, STEEL * 0.8][n];
            // Only one of them at a time, mostly.
            let color = accent(self.seed, spot.at, 10 + n as u64).unwrap_or(plain);
            self.made.push(spot.pipe(detail, low, thick, gap, length, color));
            let connectors = (length / APART) as usize;
            for connector in 0..connectors {
                // Not all next to each other.
                let along = (connector as f32 + 0.3 + n as f32 * 0.13) * length / connectors as f32;
                let spot = run.spot(middle - length * 0.5 + along);
                // What leaks from the others runs down behind the lowest one.
                self.joints.extend(run.joint(middle - length * 0.5 + along, BUNDLE[0][0], thick));
                for (wider, long, shade) in [(0.012, 0.16, 0.85), (0.024, 0.05, 1.15)] {
                    let (low, gap) = (low - wider * 0.5, gap - wider * 0.5);
                    let detail = detail.max(Detail::Medium);
                    self.made.push(spot.pipe(detail, low, thick + wider, gap, long, color * shade));
                }
            }
        }
        if joint {
            let size = Vec3::splat(thick + 0.015);
            let shape = run.spot(to).place(vec2(0.0, low - 0.0075), size, PAINTED * 0.8);
            self.made.push(Made { detail, round: true, shape: away(shape, gap - 0.0075) });
        }
    }

    /// What holds a bundle: a plate on the wall, and a strap around the pipes.
    fn mounts(&mut self, run: &Run, [from, to]: [f32; 2]) {
        let [low, high] = Lane::Bundle.heights();
        let count = ((to - from) / 1.9) as usize;
        for i in 0..count {
            let spot = run.spot(from + (to - from) * (i as f32 + 0.5) / count as f32);
            let plate = vec3(0.2, 0.014, high - low + 0.05);
            self.made.push(spot.made(Detail::Medium, vec2(0.0, low - 0.025), plate, GREY * 0.8));
            for (up, deep) in [(-0.02, 0.136), (high - low, 0.136)] {
                let size = vec3(0.06, deep, 0.02);
                self.made.push(spot.made(Detail::Medium, vec2(0.0, low + up), size, GREY));
            }
            let strap = spot.place(vec2(0.0, low), vec3(0.045, 0.01, high - low), GREY);
            self.made.push(Made {
                detail: Detail::Medium,
                round: false,
                shape: away(strap, 0.126),
            });
        }
    }

    /// Something that ends goes into the wall, or through the floor. One box is enough for all that end close to each other.
    fn end_at(&mut self, i: usize, at: f32, lanes: u16, below: bool) {
        if lanes == 0 {
            return;
        }
        let near = |end: &&mut End| (end.at - at).abs() < BOX.x;
        match self.ends[i].iter_mut().find(near) {
            Some(end) => {
                // Right above the grate in the floor.
                end.at = if below { at } else { end.at };
                end.lanes |= lanes;
                end.below |= below;
            }
            None => self.ends[i].push(End { at, lanes, below }),
        }
    }

    fn end_boxes(&mut self, i: usize) {
        for End { at, lanes, below } in std::mem::take(&mut self.ends[i]) {
            let [low, high] = all_heights(lanes);
            let low = if below { 0.0 } else { low - 0.04 };
            let spot = self.runs[i].spot(at);
            let size = vec3(BOX.x, BOX.y, high + 0.03 - low);
            self.made.push(spot.made(Detail::Low, vec2(0.0, low), size, GREY));
            let size = vec3(BOX.x - 0.08, BOX.y + 0.006, size.z - 0.08);
            self.made.push(spot.made(Detail::Medium, vec2(0.0, low + 0.04), size, GREY * 0.8));
            self.boxes[i].push((at, BOX.x * 0.5));
        }
    }

    /// Goes on straight ahead, to the other side of a street, if the same things are there.
    fn cross(&mut self, i: usize, end: usize, lanes: u16) -> bool {
        // Cables go on as other cables, when there are more or fewer of them.
        let shared = |next: u16| match next & lanes {
            0 if lanes & CABLES != 0 => next & CABLES,
            both => both,
        };
        let run = self.runs[i].clone();
        let (corner, dir) = match end {
            0 => (run.start, -run.along),
            _ => (run.end(), run.along),
        };
        let origin = corner + run.along.perp() * BOX.y * 0.5 + dir * 0.05;
        let ahead = origin + dir * ACROSS;
        let area = Rect { min: origin.min(ahead), max: origin.max(ahead) };
        let near = self.tunnels.near(area.grow(0.1));
        let hits = near.iter().filter_map(|other| {
            let far = self.tunnels.walls[*other].raycast(origin, dir)?;
            (far < ACROSS).then_some((*other, far))
        });
        let hit = hits.min_by(|a, b| a.1.total_cmp(&b.1));
        // The same wall goes on behind a side street.
        let goes_on = near.iter().copied().filter(|other| *other < self.runs.len()).find(|other| {
            let next = &self.runs[*other];
            let start = if end == 0 { next.end() } else { next.start };
            let to = start - corner;
            *other != i
                && next.along.dot(run.along) > 0.999
                && to.dot(run.along.perp()).abs() < 0.05
                && (0.4..hit.map_or(ACROSS, |hit| hit.1 + 0.1)).contains(&to.dot(dir))
                && shared(next.lanes_at_end(1 - end)) != 0
                && next.length > BOX.x * 1.5
        });
        let to = if let Some(other) = goes_on {
            let next = &self.runs[other];
            if end == 0 { next.end() } else { next.start }
        } else {
            let Some((other, far)) = hit else { return false };
            let Some(next) = self.runs.get(other) else { return false };
            let at = (origin + dir * far - next.start).dot(next.along);
            let fits = (BOX.x * 0.6..next.length - BOX.x * 0.6).contains(&at);
            let both = shared(next.lanes_at(at - 0.2) | next.lanes_at(at + 0.2));
            if !fits || both == 0 || far < 0.4 || next.along.dot(dir).abs() > 0.5 {
                return false;
            }
            self.end_at(other, at, both, true);
            origin + dir * far
        };
        // Once is enough, for those that go on.
        if goes_on.is_none() || end == 1 {
            let off = run.along.perp() * (GRATE * 0.5 + 0.02);
            let along = (to - corner).dot(dir);
            self.grate(corner + off, corner + off + dir * along, dir);
        }
        true
    }

    /// In the floor, so nobody trips over it.
    fn grate(&mut self, from: Vec2, to: Vec2, dir: Vec2) {
        let length = from.distance(to);
        let mut add = |detail, at: Vec2, size: Vec3, color| {
            let shape = instance(at.extend(0.0), size, dir.to_angle(), color, Layer::Platform);
            self.made.push(Made { detail, round: false, shape });
        };
        let middle = from.lerp(to, 0.5);
        self.grates.push(Slat::between(from, to, GRATE));
        add(Detail::Low, middle, vec3(length, GRATE, 0.006), DARK * 0.6);
        for side in [-1.0, 1.0] {
            let at = middle + dir.perp() * side * (GRATE * 0.5 - 0.015);
            add(Detail::Low, at, vec3(length, 0.03, 0.014), GREY);
        }
        let bars = (length / 0.11) as usize;
        for bar in 0..bars {
            let at = from.lerp(to, (bar as f32 + 0.5) / bars as f32);
            add(Detail::Medium, at, vec3(0.035, GRATE - 0.03, 0.012), GREY * 0.9);
        }
    }
}

/// Turned on the wall, around its middle, which is `at`: along the wall, up, and away from it.
pub fn tilted(spot: Spot, at: Vec3, size: Vec3, turn: f32, color: Vec3) -> Instance {
    let flat = spot.place(vec2(at.x, at.y), size, color);
    let rotation = Quat::from_array(flat.rotation) * Quat::from_rotation_y(turn);
    let pos = flat.pos - rotation * Vec3::Z * size.z * 0.5;
    away(Instance { pos, rotation: rotation.to_array(), ..flat }, at.z)
}

/// Keeps turning around its middle, by so many radians in a second. The shader does that, so nothing is sent for it.
pub fn spinning(shape: Instance, speed: f32) -> Instance {
    let [far, ..] = shape.torn;
    Instance { torn: [far, 0.0, speed, 0.0], ..shape }
}

/// Behind a grille, which covers its front. `up` is its middle.
fn large_fan(made: &mut Vec<Made>, spot: Spot, up: f32, radius: f32, rng: &mut Rng) {
    const RIM: usize = 12;
    const BLADES: usize = 3;
    let side = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
    let (speed, start) = (side * rng.range(1.2, 2.6), rng.range(0.0, 1.0));
    let mut add = |detail, shape| made.push(Made { detail, round: false, shape });
    for part in 0..RIM {
        let turn = part as f32 * TAU / RIM as f32;
        let length = radius * 2.0 * (PI / RIM as f32).tan() + 0.01;
        let at = vec3(turn.sin() * radius, up + turn.cos() * radius, 0.02);
        add(Detail::Medium, tilted(spot, at, vec3(length, 0.022, 0.05), turn, GREY * 0.6));
    }
    // Each goes through the middle, so it is two.
    for blade in 0..BLADES {
        let turn = start + blade as f32 * PI / BLADES as f32;
        let size = vec3(radius * 0.3, 0.012, radius * 2.0 - 0.06);
        let shape = tilted(spot, vec3(0.0, up, 0.022), size, turn, STEEL * 0.9);
        add(Detail::Low, spinning(shape, speed));
    }
    let hub = Vec3::new(radius * 0.36, 0.02, radius * 0.36);
    let shape = tilted(spot, vec3(0.0, up, 0.022), hub, start, GREY);
    add(Detail::Low, spinning(shape, speed));
}

/// Moved away from the wall that it is on.
pub fn away(shape: Instance, far: f32) -> Instance {
    let out = Quat::from_array(shape.rotation) * Vec3::Y;
    let torn = [shape.torn[0] + far, 0.0, 0.0, 0.0];
    Instance { pos: shape.pos + out * far, torn, ..shape }
}

impl Spot {
    fn made(self, detail: Detail, at: Vec2, size: Vec3, color: Vec3) -> Made {
        Made { detail, round: false, shape: self.place(at, size, color) }
    }

    /// Lies along the wall with its middle here.
    fn pipe(
        self,
        detail: Detail,
        low: f32,
        thick: f32,
        gap: f32,
        length: f32,
        color: Vec3,
    ) -> Made {
        let size = vec3(thick, thick, length);
        let upright = self.place(vec2(0.0, low + thick * 0.5), size, color);
        let (along, out) = (self.along.extend(0.0), self.out().extend(0.0));
        // Cylinders go up from their start, which is now along the wall.
        let turned = Quat::from_mat3(&Mat3::from_cols(out.cross(along), out, along));
        let pos = upright.pos - along * length * 0.5;
        let shape = Instance { pos, rotation: turned.to_array(), ..upright };
        Made { detail, round: true, shape: away(shape, gap) }
    }
}

#[cfg(test)]
mod tests {
    use sim::{Biome, World};

    use super::*;

    #[test]
    fn things_on_the_same_wall_never_touch() {
        let pipes =
            [Lane::Big, Lane::Huge, Lane::Duct, Lane::Bundle].map(|lane| [Lane::Small, lane]);
        for side in pipes.into_iter().chain([
            [Lane::Big, Lane::Duct],
            [Lane::Large, Lane::Duct],
            [Lane::Big, Lane::Bundle],
            [Lane::Wires, Lane::Duct],
            [Lane::Wires, Lane::Tray],
            [Lane::Tray, Lane::Upper],
        ]) {
            let heights = side.iter().map(|lane| lane.heights()).collect::<Vec<_>>();
            assert!(heights.windows(2).all(|pair| pair[0][1] + 0.03 < pair[1][0]), "{heights:?}");
        }
        for lane in Lane::ALL {
            assert!(lane.depth().iter().sum::<f32>() <= BOX.y);
        }
    }

    #[test]
    fn every_room_is_supplied_and_streets_lead_to_more_closer_to_docks() {
        let mut world = World::demo(2);
        world.change_biome(Biome::MaintenanceAccess);
        let mut supplied = 0;
        for on in world.surfaces() {
            let burrow = world.entities.structures[on].layout.burrow.as_ref().unwrap();
            if burrow.platforms.is_empty() {
                continue;
            }
            let grid = Grid::new(&Vec::from_iter(burrow.floors.iter().map(around)));
            let flows = flows(burrow, &grid);
            let rooms = burrow.floors.iter().filter(|floor| floor.half.y > 1.1).count() as u32;
            let total = |flow: &Flow| flow.own + flow.branches.iter().map(|b| b.rooms).sum::<u32>();
            // What goes on to others leaves the rest at the docks.
            let all: u32 = flows.iter().map(total).sum();
            let passed: u32 = flows.iter().flat_map(|flow| &flow.branches).map(|b| b.rooms).sum();
            assert_eq!(all - passed, rooms);
            supplied += rooms;
            for (floor, flow) in burrow.floors.iter().zip(&flows) {
                for side in [-1.0, 1.0] {
                    // Right at the entry, it goes both ways.
                    let places = (0..50).map(|i| flow.entry + side * (i as f32 * 0.5 + 0.05));
                    let on_it = places.filter(|at| at.abs() < floor.half.x);
                    let rooms = Vec::from_iter(on_it.map(|at| flow.at(at)));
                    assert!(rooms.windows(2).all(|pair| pair[0] >= pair[1]), "{rooms:?}");
                }
            }
        }
        assert!(supplied > 20, "{supplied}");
    }

    #[test]
    fn whoever_follows_cables_finds_every_room() {
        let (mut rooms, mut fed, mut ways) = (0, 0, Vec::new());
        for seed in [2, 5] {
            let mut world = World::demo(seed);
            world.change_biome(Biome::MaintenanceAccess);
            for on in world.surfaces() {
                let structure = &world.entities.structures[on];
                let mut made = Vec::new();
                let Some(plumber) = plumb(structure, &mut made) else { continue };
                let (floors, flows) = (&plumber.burrow.floors, &plumber.flows);
                let mut cables = Vec::new();
                for (i, run) in plumber.runs.iter().enumerate() {
                    let Some(floor) = run.floor else { continue };
                    for part in plumber.free_parts(i) {
                        for (ends, lanes) in run.pieces(part) {
                            if lanes & CABLES == 0 {
                                continue;
                            }
                            cables.push((run.along, ends.map(|end| run.spot(end).at)));
                            // Nobody goes the wrong way. They also cross the street where they come in.
                            let leads = |floor: usize| {
                                let (street, entry) = (&floors[floor], flows[floor].entry);
                                let way = street.along.dot(run.along).signum();
                                let to = (run.spot(ends[1]).at - street.middle).dot(street.along);
                                let past = ((to - entry) * way - 0.35).max(0.01);
                                flows[floor].at(entry + past * way) > 0
                            };
                            let end = run.spot(ends[1] - 0.05).at + run.along.perp() * 0.1;
                            let here = |i: &usize| {
                                floors[*i].along.dot(run.along).abs() > 0.999
                                    && floors[*i].contains(end)
                            };
                            let is_right =
                                leads(floor) || (0..floors.len()).filter(here).any(leads);
                            assert!(is_right, "{on:?} {floor} {ends:?}");
                        }
                    }
                }
                // Those at the right side of a street, even if they belong to another one that overlaps it.
                let walls = Vec::from_iter(
                    plumber.runs.iter().map(|run| (run.along, [run.start, run.end()])),
                );
                let beside = |cables: &[(Vec2, [Vec2; 2])], street: &Slat, way: f32| {
                    let along = street.along * way;
                    let right = cables.iter().filter(move |(other, [from, _])| {
                        let off = (*from - street.middle).dot(-along.perp());
                        other.dot(along) > 0.999 && (off - street.half.y).abs() < 0.1
                    });
                    let places =
                        right.map(|(_, ends)| ends.map(|end| (end - street.middle).dot(along)));
                    let mut places = Vec::from_iter(places);
                    places.sort_by(|a, b| a[0].total_cmp(&b[0]));
                    places
                };
                for room in (0..floors.len()).filter(|i| flows[*i].own > 0) {
                    rooms += 1;
                    fed += usize::from(plumber.fed.contains(&room));
                    let mut here = room;
                    while let Some((street, there, _)) = flows[here].parent {
                        let entry = flows[street].entry;
                        let way = (there - entry).signum();
                        let (mut from, to) = (entry * way, there * way);
                        let along = beside(&cables, &floors[street], way);
                        let walls = beside(&walls, &floors[street], way);
                        // Nothing can hang where streets are open to the side.
                        let wall = |from: f32, to: f32| {
                            let on_it = walls
                                .iter()
                                .map(|wall| (wall[1].min(to) - wall[0].max(from)).max(0.0));
                            on_it.sum::<f32>()
                        };
                        let mut gap = 0.0_f32;
                        for [start, end] in along {
                            gap = gap.max(wall(from, start.min(to)));
                            from = from.max(end);
                        }
                        ways.push((gap.max(wall(from, to)), seed, street, there));
                        here = street;
                    }
                }
            }
        }
        ways.sort_by(|a, b| b.0.total_cmp(&a.0));
        ways.dedup();
        let long = ways.iter().filter(|way| way.0 > 3.0).count();
        println!(
            "{fed} of {rooms} rooms have a box, {long} of {} gaps are long: {:?}",
            ways.len(),
            &ways[..12]
        );
        // Heavy doors in the widest streets need 2 m of wall to swing against.
        assert!(ways[0].0 < 2.1, "{:?}", ways[0]);
        assert!(fed * 20 > rooms * 19, "{fed} of {rooms}");
    }
}
