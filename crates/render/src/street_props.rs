//! Things on the walls of streets and rooms: hatches and fans where streets end, cabinets and risers in rooms, and boxes
//! with wires everywhere. None of them do anything, and all are placeholders. Valves are in `street_pipes.rs`.

use glam::{Vec2, Vec3, vec2, vec3};
use sim::{Rng, Structure};

use crate::{
    decor::Detail,
    scene::Instance,
    street_decals,
    street_decor::{Made, Spot, is_free, rng_at},
    street_pipes::{
        COPPER, DARK, GREY, PAINTED, Pipes, STEEL, WALL_TOP, accent, away, spinning, tilted,
    },
};

/// One try for each of these, in metres.
const APART: f32 = 2.1;
const AT_ENDS: f32 = 0.85;
const IN_ROOMS: f32 = 0.75;
const IN_STREETS: f32 = 0.42;
/// The lowest that any of them starts.
const LOW: f32 = 0.08;

#[derive(Clone, Copy)]
enum Kind {
    /// Large enough for people, if it did open.
    Hatch,
    Fan,
    Cabinet,
    /// Pipes up from the floor.
    Riser,
    /// Wires go in from above.
    Junction,
    Gauges,
}

impl Kind {
    /// From the most to the least fitting one for a place.
    fn pick(rng: &mut Rng, is_end: bool, is_room: bool) -> [Self; 3] {
        let first = rng.unit() < 0.5;
        match (is_end, is_room, first) {
            (true, _, true) => [Self::Hatch, Self::Fan, Self::Junction],
            (true, _, false) => [Self::Fan, Self::Hatch, Self::Gauges],
            (_, true, true) => [Self::Cabinet, Self::Riser, Self::Junction],
            (_, true, false) => [Self::Riser, Self::Gauges, Self::Junction],
            (_, _, true) => [Self::Junction, Self::Gauges, Self::Gauges],
            (_, _, false) => [Self::Gauges, Self::Junction, Self::Junction],
        }
    }

    /// Along the wall, and how high it is.
    fn size(self) -> Vec2 {
        match self {
            Self::Hatch => vec2(0.72, 1.0),
            Self::Fan => vec2(0.66, 0.66),
            Self::Cabinet => vec2(0.62, 0.46),
            Self::Riser => vec2(0.36, 0.3),
            Self::Junction => vec2(0.26, 0.3),
            Self::Gauges => vec2(0.32, 0.2),
        }
    }
}

pub fn add(structure: &Structure, pipes: &mut Pipes, made: &mut Vec<Made>) {
    let seed = structure.layout.seed;
    for wall in 0..pipes.runs.len() {
        let run = pipes.runs[wall].clone();
        let is_end = !run.beside;
        let count = if is_end { 1 } else { (run.length / APART) as usize };
        for part in 0..count {
            let middle = run.spot(run.length * (part as f32 + 0.5) / count as f32);
            let mut rng = rng_at(seed, middle.at, 50);
            let (chance, off) = (rng.unit(), rng.range(-0.6, 0.6));
            let likely = match (is_end, run.is_room) {
                (true, _) => AT_ENDS,
                (_, true) => IN_ROOMS,
                _ => IN_STREETS,
            };
            if chance > likely {
                continue;
            }
            let off = if is_end { 0.0 } else { off };
            let spot = Spot { at: middle.at + run.along * off, ..middle };
            let fitting = Kind::pick(&mut rng, is_end, run.is_room).into_iter().find_map(|kind| {
                let half = kind.size().x * 0.5;
                let free = pipes.free_below(wall, spot.at, half + 0.04);
                let fits =
                    free >= kind.size().y + LOW + 0.05 && is_free(structure, wall, spot, half);
                fits.then_some((kind, free))
            });
            if let Some((kind, free)) = fitting {
                pipes.take(wall, spot.at, kind.size().x * 0.5);
                let color = accent(seed, spot.at, 51);
                Prop { made, spot, size: kind.size(), free, color }.add(kind, &mut rng);
            }
        }
    }
}

struct Prop<'a> {
    made: &'a mut Vec<Made>,
    spot: Spot,
    size: Vec2,
    /// Up to where nothing else is. Pipes are right above it, if it isn't the top of the wall.
    free: f32,
    color: Option<Vec3>,
}

impl Prop<'_> {
    /// `at` is the middle of its lower edge: along the wall, up, and away from it.
    fn cuboid(&mut self, detail: Detail, at: Vec3, size: Vec3, color: Vec3) {
        let shape = away(self.spot.place(vec2(at.x, at.y), size, color), at.z);
        self.made.push(Made { detail, round: false, shape });
    }

    /// Goes up.
    fn pipe(&mut self, detail: Detail, at: Vec3, wide: f32, high: f32, color: Vec3) {
        let shape = self.spot.place(vec2(at.x, at.y), vec3(wide, wide, high), color);
        self.made.push(Made { detail, round: true, shape: away(shape, at.z) });
    }

    /// Turned on the wall, around its middle, which is `at`.
    fn tilted(&mut self, detail: Detail, at: Vec3, size: Vec3, turn: f32, color: Vec3) {
        let shape = tilted(self.spot, at, size, turn, color);
        self.made.push(Made { detail, round: false, shape });
    }

    fn spinning(&mut self, shape: Instance, speed: f32) {
        let shape = spinning(shape, speed);
        self.made.push(Made { detail: Detail::Medium, round: false, shape });
    }

    fn bolts(&mut self, low: f32, deep: f32) {
        let half = self.size.x * 0.5 - 0.03;
        for side in [-half, half] {
            for up in [0.02, self.size.y - 0.045] {
                let size = vec3(0.025, 0.012, 0.025);
                self.cuboid(Detail::High, vec3(side, low + up, deep), size, DARK * 1.5);
            }
        }
    }

    fn add(&mut self, kind: Kind, rng: &mut Rng) {
        let Vec2 { x: wide, y: high } = self.size;
        let color = self.color.unwrap_or(STEEL);
        let space = self.free - 0.05 - high;
        // Hatches and cabinets are close to the floor, and the others at the height of people.
        let low = match kind {
            Kind::Hatch | Kind::Cabinet => LOW,
            _ => rng.range(LOW.max(space - 0.25), space),
        };
        match kind {
            Kind::Hatch => {
                self.cuboid(Detail::Low, vec3(0.0, low, 0.0), vec3(wide, 0.035, high), GREY * 0.7);
                let plate = vec3(wide - 0.12, 0.06, high - 0.12);
                self.cuboid(Detail::Low, vec3(0.0, low + 0.06, 0.0), plate, color);
                self.wheel(vec3(0.0, low + high * 0.5, 0.06), 0.15);
                for up in [0.2, 0.7] {
                    let at = vec3(-wide * 0.5 + 0.05, low + high * up, 0.0);
                    self.cuboid(Detail::Medium, at, vec3(0.06, 0.08, 0.12), DARK * 1.6);
                }
                self.bolts(low, 0.035);
            }
            Kind::Fan => {
                street_decals::stain(self.made, self.spot, low, wide, rng);
                self.cuboid(Detail::Low, vec3(0.0, low, 0.0), vec3(wide, 0.05, high), color * 0.9);
                let hole = vec3(wide - 0.1, 0.055, high - 0.1);
                self.cuboid(Detail::Low, vec3(0.0, low + 0.05, 0.0), hole, DARK * 0.6);
                let middle = vec3(0.0, low + high * 0.5, 0.055);
                let (turned, speed) = (rng.range(0.0, 1.0), rng.range(3.0, 6.0));
                for blade in 0..3 {
                    let turn = turned + blade as f32 * std::f32::consts::FRAC_PI_3;
                    let size = vec3(0.09, 0.012, wide - 0.14);
                    let blade = tilted(self.spot, middle, size, turn, GREY * 0.7);
                    self.spinning(blade, speed);
                }
                let hub = vec3(0.13, 0.03, 0.13);
                self.spinning(tilted(self.spot, middle, hub, turned, GREY), speed);
                for bar in [-0.3, -0.1, 0.1, 0.3] {
                    let at = vec3(bar * wide, low + 0.05, 0.095);
                    self.cuboid(Detail::Medium, at, vec3(0.015, 0.012, high - 0.1), GREY * 1.2);
                }
                self.bolts(low, 0.05);
            }
            Kind::Cabinet => {
                self.cuboid(Detail::Low, vec3(0.0, low, 0.0), vec3(wide, 0.11, high), color * 0.8);
                for side in [-1.0, 1.0] {
                    let door = vec3(wide * 0.5 - 0.03, 0.012, high - 0.06);
                    let at = vec3(side * wide * 0.25, low + 0.03, 0.11);
                    self.cuboid(Detail::Medium, at, door, color);
                    let handle = vec3(0.02, 0.012, 0.14);
                    let at = vec3(side * 0.04, low + high * 0.5, 0.122);
                    self.cuboid(Detail::Medium, at, handle, DARK * 2.0);
                    for slot in 0..3 {
                        let up = low + high - 0.12 - slot as f32 * 0.04;
                        let at = vec3(side * wide * 0.25, up, 0.122);
                        self.cuboid(Detail::High, at, vec3(0.16, 0.004, 0.015), DARK);
                    }
                }
            }
            Kind::Riser => {
                let top = self.free.min(WALL_TOP);
                let pipes =
                    [(-0.11, 0.08, PAINTED), (0.0, 0.055, COPPER), (0.1, 0.07, STEEL * 0.8)];
                for (n, (at, thick, plain)) in pipes.into_iter().enumerate() {
                    // One of them has the colour of the area.
                    let color = self.color.filter(|_| n == 0).unwrap_or(plain);
                    let detail = if n == 1 { Detail::Medium } else { Detail::Low };
                    self.pipe(detail, vec3(at, 0.0, 0.015), thick, top, color);
                    for up in [0.0, 0.3 + n as f32 * 0.07] {
                        let at = vec3(at, up, 0.005);
                        self.pipe(Detail::Medium, at, thick + 0.02, 0.045, color * 1.15);
                    }
                }
                for up in [0.18, top - 0.12] {
                    let strap = vec3(0.34, 0.012, 0.035);
                    self.cuboid(Detail::Medium, vec3(0.0, up, 0.095), strap, GREY);
                }
            }
            Kind::Junction => {
                self.cuboid(Detail::Low, vec3(0.0, low, 0.0), vec3(wide, 0.09, high), color * 0.85);
                let lid = vec3(wide - 0.05, 0.012, high - 0.05);
                self.cuboid(Detail::Medium, vec3(0.0, low + 0.025, 0.09), lid, color);
                let stripe = vec3(wide - 0.11, 0.004, 0.03);
                self.cuboid(Detail::High, vec3(0.0, low + high * 0.6, 0.102), stripe, DARK);
                for at in [-0.07, 0.0, 0.07] {
                    let up = vec3(at, low + high, 0.025);
                    let length = self.free + 0.03 - up.y;
                    self.pipe(Detail::Medium, up, 0.03, length, DARK * 1.6);
                }
                self.bolts(low, 0.09);
            }
            Kind::Gauges => {
                self.cuboid(Detail::Low, vec3(0.0, low, 0.0), vec3(wide, 0.04, high), color * 0.8);
                for at in [-0.075, 0.075] {
                    // Two squares that are turned look nearly round.
                    for turn in [0.0, std::f32::consts::FRAC_PI_4] {
                        let middle = vec3(at, low + high * 0.5, 0.04);
                        let size = vec3(0.1, 0.014, 0.1);
                        self.tilted(Detail::Medium, middle, size, turn, vec3(0.5, 0.5, 0.47));
                    }
                    let needle = vec3(at, low + high * 0.5, 0.054);
                    let turn = rng.range(-1.2, 1.2);
                    self.tilted(Detail::High, needle, vec3(0.012, 0.005, 0.085), turn, DARK);
                }
                let wire = vec3(0.0, low + high, 0.01);
                self.pipe(Detail::Medium, wire, 0.035, self.free + 0.03 - wire.y, COPPER);
            }
        }
    }

    /// `at` is its middle.
    fn wheel(&mut self, at: Vec3, radius: f32) {
        const RIM: usize = 8;
        let turn = |part: usize| part as f32 * std::f32::consts::TAU / RIM as f32;
        let color = vec3(0.5, 0.5, 0.47);
        for spoke in 0..2 {
            let size = vec3(0.025, 0.03, radius * 2.0);
            self.tilted(Detail::Medium, at, size, turn(spoke * 2), color * 0.8);
        }
        for part in 0..RIM {
            let (sin, cos) = turn(part).sin_cos();
            let length = radius * 2.0 * (std::f32::consts::PI / RIM as f32).tan() + 0.01;
            let at = at + vec3(sin * radius, cos * radius, 0.012);
            self.tilted(Detail::Medium, at, vec3(length, 0.03, 0.03), turn(part), color);
        }
    }
}
