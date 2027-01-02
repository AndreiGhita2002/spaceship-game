//! What is in the floors of streets and rooms: hatches, ports, gutters and other small things. All of them are
//! flat, so that nobody seems to trip over them, and none can be opened. Placeholders, like everything else there.

use std::collections::BTreeMap;

use glam::{Vec2, Vec3, vec2, vec3};
use sim::{Rng, Slat, Structure, around, overlap};

use crate::{
    decor::Detail,
    scene::{Layer, instance},
    street_decor::{Made, rng_at},
    street_pipes::{COPPER, DARK, GREY, Pipes, ROOM, accent},
};

/// A try for each of these, in metres along streets and in square metres of rooms.
const APART: f32 = 3.0;
const AREA: f32 = 7.0;
/// How likely there is something in each.
const LIKELY: f32 = 0.5;
/// How many walls of streets have a gutter, and how long those are at most.
const GUTTERS: f32 = 0.3;
const LONGEST: f32 = 9.0;
/// To walls.
const MARGIN: f32 = 0.08;
/// How much of the way from a wall to the middle of the floor they can be away from it. Most are much closer.
const FROM_WALLS: f32 = 0.5;

#[derive(Clone, Copy)]
enum Kind {
    Hatch,
    Port,
    Drain,
    Plate,
    Bits,
}

impl Kind {
    fn pick(rng: &mut Rng) -> Self {
        match rng.unit() {
            ..0.2 => Self::Hatch,
            ..0.4 => Self::Port,
            ..0.6 => Self::Drain,
            ..0.8 => Self::Plate,
            _ => Self::Bits,
        }
    }

    fn size(self) -> Vec2 {
        match self {
            Self::Hatch => vec2(0.62, 0.56),
            Self::Port => vec2(0.34, 0.34),
            Self::Drain => vec2(0.3, 0.26),
            Self::Plate => vec2(0.44, 0.26),
            Self::Bits => vec2(0.4, 0.3),
        }
    }
}

/// Something in a floor that may have made it wet or dirty.
pub struct Leak {
    pub at: Vec2,
    /// Its number in the `Burrow`.
    pub floor: usize,
    pub is_drain: bool,
}

/// What is taken already, by squares, so that not all of it has to be looked at.
#[derive(Default)]
pub struct Taken(BTreeMap<[i32; 2], Vec<Slat>>);

impl Taken {
    const SQUARE: f32 = 4.0;

    fn squares(shape: &Slat) -> impl Iterator<Item = [i32; 2]> + use<> {
        let area = around(shape);
        let [from, to] = [area.min, area.max].map(|end| (end / Self::SQUARE).floor().as_ivec2());
        (from.x..=to.x).flat_map(move |x| (from.y..=to.y).map(move |y| [x, y]))
    }

    pub fn add(&mut self, shape: Slat) {
        for square in Self::squares(&shape) {
            self.0.entry(square).or_default().push(shape);
        }
    }

    /// Takes a place, if it is free.
    pub fn take(&mut self, shape: Slat) -> bool {
        let corners = shape.corners();
        let near = Self::squares(&shape).filter_map(|square| self.0.get(&square)).flatten();
        let is_free = !near.into_iter().any(|o| overlap(&o.corners(), &corners).is_some());
        if is_free {
            self.add(shape);
        }
        is_free
    }
}

pub fn lay(structure: &Structure, pipes: &Pipes, made: &mut Vec<Made>) -> Vec<Leak> {
    let mut leaks = Vec::new();
    let Some(burrow) = &structure.layout.burrow else { return leaks };
    let seed = structure.layout.seed;
    let mut taken = Taken::default();
    pipes.grates.iter().for_each(|grate| taken.add(grate.grow(0.05)));
    burrow.doors.iter().for_each(|door| taken.add(door.shape.grow(0.2)));
    burrow.furniture.iter().for_each(|piece| taken.add(piece.shape));
    for (number, floor) in burrow.floors.iter().enumerate() {
        let mut rng = rng_at(seed, floor.middle, 30);
        let is_room = floor.half.y > ROOM;
        let place = |at: Vec2| floor.middle + floor.along * at.x + floor.along.perp() * at.y;
        if !is_room {
            for side in [-1.0, 1.0] {
                let (chance, at) = (rng.unit(), rng.unit());
                let length = (floor.half.x * rng.range(0.6, 1.6)).min(LONGEST);
                let free = floor.half.x - length * 0.5 - 0.3;
                let at = vec2((at * 2.0 - 1.0) * free, side * (floor.half.y - 0.17));
                let shape =
                    Slat { middle: place(at), along: floor.along, half: vec2(length * 0.5, 0.07) };
                if chance < GUTTERS && free > 0.0 && taken.take(shape) {
                    gutter(&mut Floor { made, shape });
                }
            }
        }
        let tries = match is_room {
            true => floor.half.x * floor.half.y * 4.0 / AREA,
            false => floor.half.x * 2.0 / APART,
        };
        for _ in 0..tries as usize {
            let (chance, kind) = (rng.unit(), Kind::pick(&mut rng));
            let (x, y, turned) = (rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.unit() < 0.4);
            // Close to the sides, and in rooms to any of the walls.
            let beside = |at: f32| at.signum() * (1.0 - at * at * FROM_WALLS);
            let at_end = is_room && rng.unit() < 0.5;
            let (x, y) = if at_end { (beside(x), y) } else { (x, beside(y)) };
            let half = kind.size() * 0.5;
            let (along, across) = match turned {
                true => (floor.along.perp(), Vec2::new(half.y, half.x)),
                false => (floor.along, half),
            };
            let free = floor.half - across - MARGIN;
            let shape = Slat { middle: place(vec2(x, y) * free), along, half };
            if chance < LIKELY && free.min_element() > 0.0 && taken.take(shape) {
                let color = accent(seed, shape.middle, 31).unwrap_or(GREY);
                add(&mut Floor { made, shape }, kind, color, &mut rng);
                let is_drain = matches!(kind, Kind::Drain);
                if is_drain || matches!(kind, Kind::Hatch | Kind::Port) {
                    leaks.push(Leak { at: shape.middle, floor: number, is_drain });
                }
            }
        }
    }
    leaks
}

/// Puts flat things onto one place of a floor.
struct Floor<'a> {
    made: &'a mut Vec<Made>,
    shape: Slat,
}

impl Floor<'_> {
    /// `at` is from the middle.
    fn add(&mut self, detail: Detail, round: bool, at: Vec2, size: Vec3, color: Vec3) {
        let Slat { middle, along, .. } = self.shape;
        let pos = middle + along * at.x + along.perp() * at.y;
        let shape = instance(pos.extend(0.0), size, along.to_angle(), color, Layer::Platform);
        self.made.push(Made { detail, round, shape });
    }

    fn flat(&mut self, detail: Detail, at: Vec2, size: Vec3, color: Vec3) {
        self.add(detail, false, at, size, color);
    }

    fn disc(&mut self, detail: Detail, at: Vec2, wide: f32, high: f32, color: Vec3) {
        self.add(detail, true, at, vec3(wide, wide, high), color);
    }

    fn bolts(&mut self, half: Vec2, high: f32) {
        for at in [half, -half, vec2(half.x, -half.y), vec2(-half.x, half.y)] {
            self.disc(Detail::High, at, 0.03, high, DARK * 1.5);
        }
    }
}

fn gutter(on: &mut Floor) {
    let length = on.shape.half.x * 2.0;
    on.flat(Detail::Low, Vec2::ZERO, vec3(length, 0.1, 0.005), DARK * 0.5);
    for side in [-1.0, 1.0] {
        on.flat(Detail::Low, vec2(0.0, side * 0.06), vec3(length, 0.02, 0.012), GREY * 0.9);
        on.flat(
            Detail::Low,
            vec2(side * (length * 0.5 - 0.01), 0.0),
            vec3(0.02, 0.14, 0.012),
            GREY * 0.9,
        );
    }
    let bars = (length / 0.5) as usize;
    for bar in 0..bars {
        let at = ((bar as f32 + 0.5) / bars as f32 - 0.5) * length;
        on.flat(Detail::Medium, vec2(at, 0.0), vec3(0.05, 0.1, 0.01), GREY * 0.7);
    }
}

fn add(on: &mut Floor, kind: Kind, color: Vec3, rng: &mut Rng) {
    let size = kind.size();
    match kind {
        Kind::Hatch => {
            on.flat(Detail::Low, Vec2::ZERO, size.extend(0.007), DARK);
            on.flat(Detail::Low, Vec2::ZERO, (size - 0.05).extend(0.013), color);
            // The handle lies in a hole, and hinges are on the other side.
            on.flat(Detail::Medium, vec2(0.19, 0.0), vec3(0.08, 0.18, 0.015), DARK * 0.6);
            on.flat(Detail::Medium, vec2(0.19, 0.0), vec3(0.025, 0.18, 0.019), color * 1.3);
            for side in [-1.0, 1.0] {
                let at = vec2(-0.27, side * 0.16);
                on.flat(Detail::Medium, at, vec3(0.07, 0.1, 0.02), GREY * 0.6);
            }
            on.bolts(size * 0.5 - 0.06, 0.018);
        }
        Kind::Port => {
            on.disc(Detail::Low, Vec2::ZERO, 0.34, 0.01, color);
            on.disc(Detail::Low, Vec2::ZERO, 0.25, 0.013, DARK);
            on.disc(Detail::Medium, Vec2::ZERO, 0.2, 0.017, color * 0.8);
            on.flat(Detail::Medium, Vec2::ZERO, vec3(0.16, 0.035, 0.022), DARK * 1.5);
            on.bolts(Vec2::splat(0.104), 0.016);
        }
        Kind::Drain => {
            on.flat(Detail::Low, Vec2::ZERO, size.extend(0.01), GREY * 0.8);
            on.flat(Detail::Low, Vec2::ZERO, (size - 0.06).extend(0.013), DARK * 0.5);
            for i in 0..4 {
                let at = vec2((i as f32 - 1.5) * 0.06, 0.0);
                on.flat(Detail::Medium, at, vec3(0.022, size.y - 0.06, 0.017), GREY * 0.8);
            }
        }
        Kind::Plate => {
            on.flat(Detail::Low, Vec2::ZERO, size.extend(0.01), color * 0.85);
            on.bolts(size * 0.5 - 0.035, 0.015);
        }
        Kind::Bits => {
            // Lids and short pieces of pipe that are mostly in the floor.
            let side = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
            on.flat(Detail::Medium, vec2(-0.1, side * 0.07), vec3(0.17, 0.13, 0.018), color * 0.8);
            on.flat(Detail::Medium, vec2(0.1, side * 0.09), vec3(0.14, 0.05, 0.022), DARK * 2.0);
            on.flat(Detail::Medium, vec2(0.0, side * -0.08), vec3(0.38, 0.03, 0.02), COPPER);
            on.disc(Detail::Medium, vec2(0.13, side * -0.08), 0.08, 0.025, GREY * 0.7);
            on.disc(Detail::High, vec2(-0.1, side * 0.07), 0.06, 0.023, DARK);
        }
    }
}
