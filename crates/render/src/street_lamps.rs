//! Lamps in streets: fluorescent tubes behind a grille, on the walls around each light, so that one of them faces
//! the camera however it is turned. The lights themselves stay in the middle. How warm they are is up to
//! the section. A few flicker. Placeholders.

use glam::{Vec2, Vec3, vec2, vec3};
use sim::{Rng, Structure};

use crate::{
    decor::Detail,
    street_decor::{Made, Spot, THICKEST, is_free, rng_at},
    street_pipes::{DARK, GREY, Pipes, ROOM, away},
    street_surfaces::Sections,
};

/// Above everything else on walls. People see it over the edge of what is drawn of them.
const LOW: f32 = 1.38;
const LENGTH: f32 = 1.0;
/// From a light to its lamps, at most.
const REACH: f32 = 5.0;
/// How many of them flicker.
const FAULTY: f32 = 0.14;
/// Is added to the fault of a tube, in `Instance::torn`. Must match `scene.wgsl`.
const TUBE: f32 = 200.0;

/// From cold to warm. Never close to the amber of doors.
pub const TINTS: [Vec3; 4] =
    [vec3(0.86, 0.92, 0.96), vec3(0.95, 0.93, 0.86), vec3(1.0, 0.88, 0.7), vec3(1.0, 0.79, 0.54)];

#[derive(Clone, Copy, Debug)]
pub struct StreetLight {
    pub at: Vec2,
    pub tint: Vec3,
    /// 0 is a good one. Otherwise it flickers, in its own rhythm.
    pub fault: f32,
}

impl StreetLight {
    pub fn all(structure: &Structure, sections: &Sections) -> Vec<Self> {
        let lights = structure.layout.decks.first().map_or(&[][..], |deck| &deck.lights);
        // Those of docks are far above, where nobody sees a lamp, so they are steady.
        let platforms = structure.layout.burrow.iter().flat_map(|burrow| &burrow.platforms);
        let platforms: Vec<_> = platforms.collect();
        let light = |at: &Vec2| {
            let mut rng = rng_at(structure.layout.seed, *at, 80);
            let is_faulty = rng.unit() < FAULTY && !platforms.iter().any(|dock| dock.contains(*at));
            let fault = if is_faulty { rng.range(0.05, 1.0) } else { 0.0 };
            Self { at: *at, tint: sections.tint_at(*at), fault }
        };
        lights.iter().map(light).collect()
    }

    pub fn power(&self, time: f32) -> f32 {
        power(self.fault, time)
    }
}

/// How bright a lamp is. It stutters for about a second, and then it is fine for a while. No more than three times in a
/// second, as faster flashes are bad for some people. Must match `lamp_power` in `scene.wgsl`.
pub fn power(fault: f32, time: f32) -> f32 {
    if fault <= 0.0 {
        return 1.0;
    }
    let period = 5.0 + fault * 6.0;
    let step = ((time / period + fault * 7.3).fract() * period * 7.0) as u32;
    // Off in the first, third and sixth one.
    if step < 7 && (0b0110_0101 >> step) & 1 == 1 { 0.3 } else { 1.0 }
}

/// After the pipes, as large grilles reach up to where lamps are.
pub fn add(structure: &Structure, pipes: &Pipes, made: &mut Vec<Made>) {
    let Some((sections, _)) = Sections::new(structure) else { return };
    for light in StreetLight::all(structure, &sections) {
        let mut spots: Vec<Spot> = (0..pipes.runs.len())
            .filter_map(|wall| closest(structure, pipes, wall, light.at))
            .collect();
        spots.sort_by(|a, b| a.at.distance(light.at).total_cmp(&b.at.distance(light.at)));
        // Streets have a pair, and rooms one on each wall.
        let burrow = structure.layout.burrow.as_ref();
        let mut floors = burrow.iter().flat_map(|burrow| &burrow.floors);
        let in_room = floors.any(|floor| floor.half.y > ROOM && floor.contains(light.at));
        let apart = if in_room { 0.5 } else { -0.7 };
        let mut used: Vec<Spot> = Vec::new();
        for spot in spots {
            if used.iter().all(|other| other.out().dot(spot.out()) < apart) {
                lamp(made, spot, &light);
                used.push(spot);
            }
        }
    }
}

/// The place for a lamp on this wall that is closest to a light.
fn closest(structure: &Structure, pipes: &Pipes, wall: usize, light: Vec2) -> Option<Spot> {
    let run = &pipes.runs[wall];
    let start = run.spot(0.0);
    let off = light - start.at;
    let (along, out) = (off.dot(start.along), off.dot(start.out()));
    if !(0.3..REACH).contains(&out) || along < -2.0 || along > run.length + 2.0 {
        return None;
    }
    let floors = &structure.layout.burrow.as_ref()?.floors;
    let tries = [0.0, 0.5, -0.5, 1.0, -1.0, 1.6, -1.6].into_iter().map(|by| run.spot(along + by));
    tries.into_iter().find(|spot| {
        // Nothing solid may be between them.
        let steps = (1..10).map(|i| light.lerp(spot.at, i as f32 / 10.0));
        pipes.is_clear(wall, spot.at, LENGTH * 0.5 + 0.05)
            && is_free(structure, wall, *spot, LENGTH * 0.5)
            && steps.into_iter().all(|at| floors.iter().any(|floor| floor.contains(at)))
    })
}

fn lamp(made: &mut Vec<Made>, spot: Spot, light: &StreetLight) {
    let mut add = |detail, at: Vec3, size, color| {
        let shape = away(spot.place(vec2(at.x, at.y), size, color), at.z);
        made.push(Made { detail, round: false, shape });
    };
    // It hangs on a plate that goes down to the wall, and has a cap at each end.
    add(Detail::Low, vec3(0.0, LOW - 0.1, 0.0), vec3(LENGTH * 0.5, 0.015, 0.14), DARK * 1.5);
    add(Detail::Low, vec3(0.0, LOW, 0.0), vec3(LENGTH, 0.045, 0.16), GREY);
    for side in [-1.0, 1.0] {
        let at = vec3(side * (LENGTH * 0.5 - 0.03), LOW, 0.045);
        add(Detail::Low, at, vec3(0.06, 0.07, 0.16), GREY * 0.8);
    }
    for bar in [-0.5, 0.0, 0.5] {
        let at = vec3(bar * (LENGTH - 0.12) * 0.5, LOW + 0.01, 0.095);
        add(Detail::Medium, at, vec3(0.018, 0.015, 0.14), DARK * 1.6);
    }
    let size = vec3(LENGTH - 0.12, 0.05, 0.08);
    let mut tube = away(spot.place(vec2(0.0, LOW + 0.04), size, light.tint), 0.045);
    tube.torn[2] = TUBE + light.fault;
    made.push(Made { detail: Detail::Low, round: false, shape: tube });
}

/// Something that drips from a pipe onto the floor, again and again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drip {
    /// Where it starts to fall, above the floor.
    pub from: Vec3,
    /// Seconds
    period: f32,
    /// 0..1
    phase: f32,
}

impl Drip {
    /// Is added to the period, in `Instance::torn`. Must match `scene.wgsl`.
    const MARK: f32 = 100.0;
    const GRAVITY: f32 = 9.8;

    pub fn add(made: &mut Vec<Made>, spot: Spot, low: f32, far: f32, rng: &mut Rng) {
        let water = vec3(0.62, 0.72, 0.8);
        let far = far.min(THICKEST - 0.02);
        let mut shape = away(spot.place(vec2(0.0, low), vec3(0.02, 0.02, 0.09), water), far);
        shape.torn[2] = Self::MARK + rng.range(2.2, 6.5);
        shape.wear = rng.unit();
        made.push(Made { detail: Detail::Medium, round: false, shape });
    }

    /// If it is one.
    pub fn of(shape: &crate::scene::Instance) -> Option<Self> {
        let period = shape.torn[2] - Self::MARK;
        let is_one = (0.1..TUBE - Self::MARK).contains(&period);
        is_one.then_some(Self { from: shape.pos, period, phase: shape.wear })
    }

    /// Did it reach the floor in the last `step` seconds?
    pub fn lands(&self, time: f32, step: f32) -> bool {
        let falls = (self.from.z * 2.0 / Self::GRAVITY).sqrt();
        let since = (time / self.period + self.phase).fract() * self.period - falls;
        (0.0..step).contains(&since)
    }
}

#[cfg(test)]
mod tests {
    use sim::{Biome, World};

    use super::*;
    use crate::street_decor;

    #[test]
    fn nearly_every_light_has_lamps_and_few_flicker() {
        let (mut lights, mut dark, mut faulty, mut tubes) = (0, 0, 0, 0);
        for seed in 1..=3 {
            let mut world = World::demo(seed);
            world.change_biome(Biome::MaintenanceAccess);
            for on in world.surfaces() {
                let structure = &world.entities.structures[on];
                let Some((sections, _)) = Sections::new(structure) else { continue };
                let made = street_decor::make(structure);
                let found: Vec<_> = made.iter().filter(|m| m.shape.torn[2] >= TUBE).collect();
                tubes += found.len();
                let platforms = &structure.layout.burrow.as_ref().unwrap().platforms;
                for light in StreetLight::all(structure, &sections) {
                    if platforms.iter().any(|dock| dock.contains(light.at)) {
                        continue;
                    }
                    lights += 1;
                    faulty += usize::from(light.fault > 0.0);
                    let near =
                        |made: &&&Made| made.shape.pos.truncate().distance(light.at) < REACH + 2.0;
                    dark += usize::from(!found.iter().any(|made| near(&made)));
                }
            }
        }
        println!("{lights} lights, {dark} without lamps, {faulty} flicker, {tubes} tubes");
        assert!(dark * 20 < lights, "{dark} of {lights}");
        assert!((lights / 15..lights / 4).contains(&faulty), "{faulty} of {lights}");
        assert!(tubes * 2 > lights * 3, "{tubes} for {lights}");
    }

    #[test]
    fn lamps_never_flash_quickly() {
        for fault in [0.05, 0.3, 0.7, 1.0] {
            let bright: Vec<f32> = (0..60 * 40).map(|i| power(fault, i as f32 / 60.0)).collect();
            let on = bright.iter().filter(|power| **power == 1.0).count();
            assert!(on * 10 > bright.len() * 8 && on < bright.len(), "{fault}: {on}");
            for second in bright.windows(60) {
                let falls = second.windows(2).filter(|pair| pair[1] < pair[0]).count();
                assert!(falls <= 3, "{fault}: {falls}");
            }
        }
        assert_eq!(power(0.0, 3.0), 1.0);
    }

    #[test]
    fn drops_land_once_in_each_period() {
        let drip = Drip { from: vec3(0.0, 0.0, 1.0), period: 2.5, phase: 0.4 };
        let count = (0..60 * 25).filter(|i| drip.lands(*i as f32 / 60.0, 1.0 / 60.0)).count();
        assert!((9..=11).contains(&count), "{count}");
    }
}
