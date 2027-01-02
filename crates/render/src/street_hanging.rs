//! What hangs from the ceiling of streets: cable trays and bundles of pipes, along them or across. The ceiling
//! is much higher than what is drawn of the walls, so these float above the picture. They never cover people or
//! anything else that matters, see `Layer::StreetHanging`. All of them are placeholders.

use glam::{Mat3, Quat, Vec2, Vec3, vec3};
use sim::{BlockKind, Burrow, Rect, Slat, Structure, Tunnels};

use crate::{
    decor::Detail,
    scene::{Instance, Layer, instance},
    street_decor::{Made, rng_at},
    street_floors::Taken,
    street_lamps,
    street_pipes::{COPPER, DARK, GREY, PAINTED, Pipes, ROOM, STEEL, accent},
};

/// About how many metres of street there are for each thing that hangs along it.
const APART: f32 = 11.0;
const LIKELY: f32 = 0.5;
/// Of trays, which are only where cables lead to a room.
const TRAYS: f32 = 0.9;
/// The same for those that go across.
const ACROSS_APART: f32 = 9.0;
const ACROSS: f32 = 0.35;
/// From the middle of a street, to pass its lamps.
const BESIDE: f32 = 0.41;
/// How long they are, unless there is a wall before that.
const LENGTH: [f32; 2] = [5.0, 15.0];
/// Nobody bumps their head.
const TRAY: f32 = 2.02;
const PIPES: f32 = 2.16;
const HIGHEST: f32 = 2.34;

/// Something straight below the ceiling, from one place to another.
struct Hanging<'a> {
    from: Vec2,
    along: Vec2,
    length: f32,
    seed: u64,
    made: &'a mut Vec<Made>,
}

pub fn hang(structure: &Structure, pipes: &Pipes, made: &mut Vec<Made>) {
    let (Some(burrow), Some(tunnels)) = (&structure.layout.burrow, &structure.tunnels) else {
        return;
    };
    let seed = structure.layout.seed;
    // For each height.
    let mut taken = [(); 3].map(|_| Taken::default());
    let mut hanging = Vec::new();
    // Those across are higher than lamps.
    street_lamps::hang(structure, &mut taken[..2], &mut hanging);
    for (number, floor) in burrow.floors.iter().enumerate() {
        if floor.half.y > ROOM {
            continue;
        }
        let mut rng = rng_at(seed, floor.middle, 40);
        let (along, across) = (floor.along, floor.along.perp());
        let length = floor.half.x * 2.0;
        for _ in 0..(length / APART).ceil() as usize {
            let (chance, is_tray) = (rng.unit(), rng.unit() < 0.5);
            let (x, side) = (rng.range(-1.0, 1.0), rng.range(-0.55, 0.55));
            let most = rng.range(LENGTH[0], LENGTH[1]);
            // Beside the lamps if there is one in the way.
            let beside = [BESIDE, -BESIDE].into_iter().filter(|off| off.abs() + 0.2 < floor.half.y);
            for off in [side * floor.half.y].into_iter().chain(beside) {
                let at = floor.middle + along * x * floor.half.x + across * off;
                let [back, ahead] =
                    [-along, along].map(|dir| to_end(burrow, tunnels, at, dir, most * 0.5));
                let shape = Slat::between(at - along * back, at + along * ahead, 0.4);
                let leads = |at: f32| pipes.rooms_from(number, x * floor.half.x + at) > 0;
                let likely = match is_tray {
                    true if leads(-back) && leads(ahead) => TRAYS,
                    true => 0.0,
                    false => LIKELY,
                };
                let is_wanted = chance < likely && back + ahead > 2.5;
                if !is_wanted || !taken[usize::from(is_tray)].take(shape) {
                    continue;
                }
                let from = at - along * back;
                let length = back + ahead;
                let mut it = Hanging { from, along, length, seed, made: &mut hanging };
                let ends = [back, ahead].map(|far| far >= most * 0.5);
                if is_tray {
                    it.tray(ends)
                } else {
                    it.pipes(ends)
                }
                break;
            }
        }
        for _ in 0..(length / ACROSS_APART) as usize {
            let (chance, x) = (rng.unit(), rng.range(-0.95, 0.95));
            let at = floor.middle + along * x * floor.half.x;
            let most = floor.half.y + 0.1;
            let [back, ahead] = [-across, across].map(|dir| to_end(burrow, tunnels, at, dir, most));
            // Otherwise there is another street, or a dock.
            let is_closed = [back, ahead].iter().all(|far| (0.2..most).contains(far));
            let from = at - across * back;
            let shape = Slat::between(from, at + across * ahead, 0.4);
            if chance < ACROSS && is_closed && taken[2].take(shape) {
                let length = back + ahead;
                Hanging { from, along: across, length, seed, made: &mut hanging }.across();
            }
        }
    }
    // See `Decorations::hanging`.
    hanging.sort_by(|a, b| a.shape.pos.z.total_cmp(&b.shape.pos.z));
    made.append(&mut hanging);
}

/// How far the next wall is, or a dock or opening, where there is no ceiling. Or `most`.
fn to_end(burrow: &Burrow, tunnels: &Tunnels, at: Vec2, dir: Vec2, most: f32) -> f32 {
    let end = at + dir * most;
    let area = Rect { min: at.min(end), max: at.max(end) };
    let walls = tunnels.near(area.grow(0.1)).into_iter().filter(|wall| *wall < tunnels.inside);
    let far = walls.filter_map(|wall| tunnels.walls[wall].raycast(at, dir));
    // Further away than they are wide.
    let open = burrow.platforms.iter().chain(&burrow.open).map(|shape| shape.grow(0.25));
    let open = open.filter_map(|shape| match shape.contains(at) {
        true => Some(0.0),
        false => shape.raycast(at, dir),
    });
    far.chain(open).fold(most, f32::min)
}

impl Hanging<'_> {
    /// `at` is from the start, along it and to its left, and up.
    fn cuboid(&mut self, detail: Detail, at: Vec3, size: Vec3, color: Vec3) {
        let pos = self.from + self.along * at.x + self.along.perp() * at.y;
        let yaw = self.along.to_angle();
        let shape = instance(pos.extend(at.z), size, yaw, color, Layer::StreetHanging);
        self.made.push(Made { detail, round: false, shape });
    }

    /// Lies along it. `at` is its middle.
    fn pipe(&mut self, detail: Detail, at: Vec3, thick: f32, length: f32, color: Vec3) {
        let (along, side) = (self.along.extend(0.0), self.along.perp().extend(0.0));
        let start = self.from + self.along * (at.x - length * 0.5) + self.along.perp() * at.y;
        let size = vec3(thick, thick, length);
        let shape = instance(start.extend(at.z), size, 0.0, color, Layer::StreetHanging);
        // Cylinders go up from their start, which is now along it.
        let turned = Quat::from_mat3(&Mat3::from_cols(side.cross(along), side, along));
        let shape = Instance { rotation: turned.to_array(), ..shape };
        self.made.push(Made { detail, round: true, shape });
    }

    /// Two rods up to the ceiling, with a bar below whatever they hold.
    fn holders(&mut self, half: f32, low: f32) {
        let count = (self.length / 2.2).ceil() as usize;
        for i in 0..count {
            let at = self.length * (i as f32 + 0.5) / count as f32;
            let bar = vec3(0.05, half * 2.0 + 0.06, 0.025);
            self.cuboid(Detail::Medium, vec3(at, 0.0, low - 0.025), bar, GREY * 0.7);
            for side in [-1.0, 1.0] {
                let rod = vec3(0.018, 0.018, BlockKind::Wall.height() - low);
                self.cuboid(Detail::High, vec3(at, side * (half + 0.02), low), rod, GREY * 0.6);
            }
        }
    }

    /// Where it goes up through the ceiling.
    fn risers(&mut self, ends: [bool; 2], wide: f32, low: f32, color: Vec3) {
        for (end, at) in [0.05, self.length - 0.05].into_iter().enumerate() {
            if ends[end] {
                let size = vec3(0.14, wide, BlockKind::Wall.height() - low);
                self.cuboid(Detail::Low, vec3(at, 0.0, low), size, color);
            }
        }
    }

    fn tray(&mut self, ends: [bool; 2]) {
        const HALF: f32 = 0.13;
        let (middle, length) = (self.length * 0.5, self.length);
        let color = accent(self.seed, self.from, 41).unwrap_or(GREY);
        self.holders(HALF, TRAY);
        self.cuboid(Detail::Low, vec3(middle, 0.0, TRAY), vec3(length, HALF * 2.0, 0.012), color);
        for side in [-1.0, 1.0] {
            let size = vec3(length, 0.014, 0.06);
            self.cuboid(Detail::Low, vec3(middle, side * HALF, TRAY), size, color * 1.1);
        }
        let cables = [(-0.085, 0.045, DARK), (-0.035, 0.03, PAINTED), (0.01, 0.036, DARK * 1.6)];
        for (at, thick, color) in cables.into_iter().chain([(0.07, 0.05, DARK)]) {
            let size = vec3(length, thick, thick);
            self.cuboid(Detail::Medium, vec3(middle, at, TRAY + 0.012), size, color);
        }
        self.risers(ends, HALF * 2.0 + 0.04, TRAY, GREY * 0.8);
    }

    fn pipes(&mut self, ends: [bool; 2]) {
        // From their side, how thick they are, and their colour.
        let all = [
            [(-0.05, 0.24, STEEL * 0.75), (0.13, 0.05, COPPER)],
            [(-0.09, 0.13, PAINTED), (0.08, 0.13, STEEL * 0.8)],
            [(-0.11, 0.06, COPPER), (0.05, 0.19, PAINTED)],
        ];
        let pipes = all[rng_at(self.seed, self.from, 48).below(3) as usize];
        self.holders(0.17, PIPES);
        let (middle, length) = (self.length * 0.5, self.length);
        for (n, (at, thick, plain)) in pipes.into_iter().enumerate() {
            let color = accent(self.seed, self.from, 42 + n as u64).unwrap_or(plain);
            let z = PIPES + thick * 0.5;
            self.pipe(Detail::Low, vec3(middle, at, z), thick, length, color);
            let connectors = (length / 2.8) as usize;
            for i in 0..connectors {
                let along = (i as f32 + 0.3 + n as f32 * 0.17) * length / connectors as f32;
                // A bit higher, to be drawn after the pipe.
                let at = vec3(along, at, z + 0.001);
                self.pipe(Detail::Medium, at, thick + 0.014, 0.18, color * 0.85);
                self.pipe(Detail::Medium, at + Vec3::Z * 0.001, thick + 0.03, 0.05, color * 1.15);
            }
        }
        self.risers(ends, 0.4, PIPES, GREY * 0.8);
    }

    /// Short ones from wall to wall.
    fn across(&mut self) {
        let (middle, length) = (self.length * 0.5, self.length);
        for (n, (at, thick)) in [(-0.07, 0.07), (0.05, 0.1)].into_iter().enumerate() {
            let plain = [COPPER, PAINTED][n];
            let color = accent(self.seed, self.from, 45 + n as u64).unwrap_or(plain);
            let z = HIGHEST + thick * 0.5;
            self.pipe(Detail::Low, vec3(middle, at, z), thick, length, color);
            for end in [0.04, length - 0.04] {
                let at = vec3(end, at, z + 0.001);
                self.pipe(Detail::Medium, at, thick + 0.04, 0.05, color * 0.8);
            }
        }
    }
}
