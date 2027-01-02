//! What time did to the walls of streets, and what people painted onto them: rust below the joints of pipes, stains
//! below vents, cracks at corners, and numbers. Each is a flat plate on a wall. What is on it is worked out by
//! `decal` in `scene.wgsl`, from noise, so there are no pictures to load. All of them are placeholders.

use glam::{Vec2, Vec3, vec2, vec3};
use sim::{Rng, Structure};

use crate::{
    decor::Detail,
    scene::Instance,
    street_decor::{Made, Spot, is_free, rng_at},
    street_pipes::{AREA, Pipes},
};

/// Brown and dull, because only doors may have warm colours that stand out.
const RUST: Vec3 = vec3(0.17, 0.085, 0.04);
const GRIME: Vec3 = vec3(0.04, 0.04, 0.038);
const CRACK: Vec3 = vec3(0.035, 0.035, 0.04);
const PAINT: Vec3 = vec3(0.56, 0.56, 0.52);

/// How likely there is rust below a joint, and a crack at the end of a wall.
const RUSTY: f32 = 0.55;
const CRACKED: f32 = 0.3;
/// A try for a number every so many metres of street, and how likely it is.
const NUMBERS_APART: f32 = 12.0;
const NUMBERED: f32 = 0.5;

/// Thinner than anything else on walls, so everything else covers it.
const THIN: f32 = 0.003;
const GLYPH: Vec2 = vec2(0.13, 0.23);
const GAP: f32 = 0.03;

/// Must match `decal` in `scene.wgsl`. From 16 on they are glyphs.
#[derive(Clone, Copy)]
enum Kind {
    Rust = 1,
    Stain = 2,
    Crack = 3,
}

/// Where a pipe may leak.
pub struct Joint {
    pub spot: Spot,
    /// How high its lower side is.
    pub low: f32,
    pub thick: f32,
}

/// `at` is the middle of its lower edge. Its size is along the wall and up. `seed` is 0..1, and negative ones are the other
/// way around.
fn plate(spot: Spot, at: Vec2, size: Vec2, color: Vec3, kind: f32, seed: f32) -> Instance {
    let shape = spot.place(at, vec3(size.x, THIN, size.y), color);
    Instance { torn: [0.0, 0.0, 0.0, kind], wear: seed, ..shape }
}

fn add(made: &mut Vec<Made>, detail: Detail, shape: Instance) {
    made.push(Made { detail, round: false, shape });
}

/// Below something that air comes out of, which is this wide and starts this high.
pub fn stain(made: &mut Vec<Made>, spot: Spot, low: f32, wide: f32, rng: &mut Rng) {
    let (high, seed) = (rng.range(0.35, 0.65).min(low), rng.unit());
    if high > 0.1 {
        let size = vec2(wide, high);
        let shape = plate(spot, vec2(0.0, low - high), size, GRIME, Kind::Stain as u8 as f32, seed);
        add(made, Detail::Medium, shape);
    }
}

/// After the pipes, and before everything that needs free walls.
pub fn mark(structure: &Structure, pipes: &mut Pipes, made: &mut Vec<Made>) {
    let seed = structure.layout.seed;
    for Joint { spot, low, thick } in &pipes.joints {
        let mut rng = rng_at(seed, spot.at, 70);
        if rng.unit() < RUSTY {
            let size = vec2(thick + rng.range(0.14, 0.28), rng.range(0.35, 0.75).min(*low));
            // It starts behind the pipe.
            let at = vec2(0.0, low + thick * 0.5 - size.y);
            let shape = plate(*spot, at, size, RUST, Kind::Rust as u8 as f32, rng.unit());
            add(made, Detail::Medium, shape);
        }
    }
    cracks(structure, pipes, made);
    numbers(structure, pipes, made);
}

fn cracks(structure: &Structure, pipes: &Pipes, made: &mut Vec<Made>) {
    let Some(burrow) = &structure.layout.burrow else { return };
    for run in pipes.runs.iter().filter(|run| run.length > 0.9) {
        for (n, end) in [0.0, run.length].into_iter().enumerate() {
            if !pipes.is_corner(run, n) {
                continue;
            }
            let mut rng = rng_at(structure.layout.seed, run.spot(end).at, 71);
            let (chance, seed) = (rng.unit(), rng.unit());
            let size = vec2(rng.range(0.35, 0.8), rng.range(0.4, 0.8));
            // From the floor, or from the top of what is drawn of the wall.
            let low = if rng.unit() < 0.5 { 0.0 } else { 1.28 - size.y };
            let from_start = end == 0.0;
            let middle = if from_start { size.x * 0.5 } else { end - size.x * 0.5 };
            let spot = run.spot(middle);
            let at_door = |door: &sim::StreetDoor| door.shape.distance(spot.at) < size.x;
            if chance < CRACKED && !burrow.doors.iter().any(at_door) {
                let seed = if from_start { seed + 0.01 } else { -seed - 0.01 };
                let kind = Kind::Crack as u8 as f32;
                let shape = plate(spot, vec2(0.0, low), size, CRACK, kind, seed);
                add(made, Detail::Medium, shape);
            }
        }
    }
}

/// Rooms have an R and their number beside their entrance. Streets have the letter of their area.
fn numbers(structure: &Structure, pipes: &mut Pipes, made: &mut Vec<Made>) {
    let seed = structure.layout.seed;
    for (n, (wall, at)) in pipes.feeds.clone().into_iter().enumerate() {
        let steps = (2..16).flat_map(|step| [1.0, -1.0].map(|side| at + side * step as f32 * 0.2));
        for at in steps {
            if write(structure, pipes, made, (wall, at), ['R', digit((n + 1) / 10), digit(n + 1)]) {
                break;
            }
        }
    }
    for wall in 0..pipes.runs.len() {
        let run = pipes.runs[wall].clone();
        let Some(floor) = run.floor.filter(|_| !run.is_room) else { continue };
        for part in 0..(run.length / NUMBERS_APART).ceil() as usize {
            let from = part as f32 * NUMBERS_APART;
            let mut rng = rng_at(seed, run.spot(from).at, 72);
            let (chance, at) = (rng.unit(), rng.unit());
            if chance < NUMBERED {
                let at = from + at * NUMBERS_APART.min(run.length - from);
                let middle = structure.layout.burrow.as_ref().map(|all| all.floors[floor].middle);
                let area = (middle.unwrap_or_default() / AREA).floor();
                let letter = rng_at(seed, area, 73).below(LETTERS.len() as u32);
                let text = [LETTERS[letter as usize], digit(floor / 10), digit(floor)];
                write(structure, pipes, made, (wall, at), text);
            }
        }
    }
}

/// Without R, which is for rooms.
const LETTERS: [char; 12] = ['A', 'B', 'C', 'D', 'E', 'F', 'H', 'K', 'L', 'N', 'T', 'X'];

fn digit(number: usize) -> char {
    char::from(b'0' + (number % 10) as u8)
}

/// Returns if there is room for it.
fn write(
    structure: &Structure,
    pipes: &mut Pipes,
    made: &mut Vec<Made>,
    (wall, at): (usize, f32),
    text: [char; 3],
) -> bool {
    const HALF: f32 = GLYPH.x * 1.5 + GAP;
    let spot = pipes.runs[wall].spot(at);
    let free = pipes.free_below(wall, spot.at, HALF + 0.05);
    if free < GLYPH.y + 0.25 || !is_free(structure, wall, spot, HALF) {
        return false;
    }
    pipes.take(wall, spot.at, HALF);
    let mut rng = rng_at(structure.layout.seed, spot.at, 74);
    let up = (free - GLYPH.y - 0.08).min(0.72);
    for (n, letter) in text.into_iter().enumerate() {
        // `along` goes to the left for whoever reads it.
        let at = vec2((1.0 - n as f32) * (GLYPH.x + GAP), up);
        let kind = 16.0 + f32::from(glyph(letter));
        add(made, Detail::Low, plate(spot, at, GLYPH, PAINT, kind, rng.unit()));
    }
    true
}

/// Three by five squares. The first bit is at the lower left, and then it goes to the right and up.
fn glyph(letter: char) -> u16 {
    let rows = match letter {
        '0' => ["###", "# #", "# #", "# #", "###"],
        '1' => [" # ", "## ", " # ", " # ", "###"],
        '2' => ["###", "  #", "###", "#  ", "###"],
        '3' => ["###", "  #", " ##", "  #", "###"],
        '4' => ["# #", "# #", "###", "  #", "  #"],
        '5' => ["###", "#  ", "###", "  #", "###"],
        '6' => ["###", "#  ", "###", "# #", "###"],
        '7' => ["###", "  #", "  #", " # ", " # "],
        '8' => ["###", "# #", "###", "# #", "###"],
        '9' => ["###", "# #", "###", "  #", "###"],
        'A' => [" # ", "# #", "###", "# #", "# #"],
        'B' => ["## ", "# #", "## ", "# #", "## "],
        'C' => ["###", "#  ", "#  ", "#  ", "###"],
        'D' => ["## ", "# #", "# #", "# #", "## "],
        'E' => ["###", "#  ", "## ", "#  ", "###"],
        'F' => ["###", "#  ", "## ", "#  ", "#  "],
        'H' => ["# #", "# #", "###", "# #", "# #"],
        'K' => ["# #", "# #", "## ", "# #", "# #"],
        'L' => ["#  ", "#  ", "#  ", "#  ", "###"],
        'N' => ["###", "# #", "# #", "# #", "# #"],
        'R' => ["## ", "# #", "## ", "# #", "# #"],
        'T' => ["###", " # ", " # ", " # ", " # "],
        'X' => ["# #", "# #", " # ", "# #", "# #"],
        _ => ["   "; 5],
    };
    let squares = rows.iter().rev().flat_map(|row| row.bytes()).enumerate();
    squares.filter(|(_, square)| *square == b'#').fold(0, |all, (n, _)| all | 1 << n)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use sim::{Biome, World};

    use super::*;
    use crate::street_decor::make;

    #[test]
    fn all_glyphs_are_different() {
        let all = || LETTERS.into_iter().chain(['R']).chain((0..10).map(digit));
        let different = BTreeSet::from_iter(all().map(glyph));
        assert_eq!(different.len(), all().count());
        assert!(!different.contains(&0));
        assert_eq!(glyph('L'), 0b001_001_001_001_111);
    }

    #[test]
    fn there_are_some_of_each_and_all_are_flat() {
        let mut world = World::demo(2);
        world.change_biome(Biome::MaintenanceAccess);
        let mut counts = [0; 5];
        for on in world.surfaces() {
            for Made { shape, .. } in make(&world.entities.structures[on]) {
                let kind = shape.torn[3] as usize;
                counts[kind.min(4)] += 1;
                if kind > 0 {
                    assert!(shape.size.y == THIN && shape.torn[0] == 0.0);
                    assert!(shape.pos.z >= -0.001 && shape.pos.z + shape.size.z < 1.3);
                }
            }
        }
        println!("{counts:?} of nothing, rust, stains, cracks and glyphs");
        assert!(counts.iter().all(|count| *count > 50), "{counts:?}");
    }
}
