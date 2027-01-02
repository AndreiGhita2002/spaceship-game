//! Lamps in streets: fluorescent tubes behind a grille, which hang from the ceiling exactly where the lights are. How
//! warm they are is up to the section. A few flicker. Placeholders.

use glam::{Vec2, Vec3, vec2, vec3};
use sim::{BlockKind, Burrow, Rng, Slat, Structure};

use crate::{
    decor::Detail,
    scene::{CEILING_LIGHT_HEIGHT, Layer, instance},
    street_decor::{Made, Spot, THICKEST, rng_at},
    street_floors::Taken,
    street_pipes::{DARK, GREY, away},
    street_surfaces::Sections,
};

const LENGTH: f32 = 1.2;
const WIDTH: f32 = 0.3;
/// How many of them flicker.
const FAULTY: f32 = 0.14;
/// Is added to the fault of a tube, in `Instance::torn`. Must match `scene.wgsl`.
const TUBE: f32 = 200.0;
/// The same for the other parts of lamps.
const HOUSING: f32 = 300.0;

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
        // There is no lamp to see where there is no ceiling, like at docks, so those are steady.
        let has_lamp = |at| structure.layout.burrow.as_ref().is_some_and(|it| has_ceiling(it, at));
        let light = |at: &Vec2| {
            let mut rng = rng_at(structure.layout.seed, *at, 80);
            let is_faulty = rng.unit() < FAULTY && has_lamp(*at);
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

/// One below the ceiling at each light, along its street or room. Trays and pipes have to go around them, so they are `taken`.
pub fn hang(structure: &Structure, taken: &mut [Taken], made: &mut Vec<Made>) {
    let (Some(burrow), Some((sections, _))) = (&structure.layout.burrow, Sections::new(structure))
    else {
        return;
    };
    for light in StreetLight::all(structure, &sections) {
        if !has_ceiling(burrow, light.at) {
            continue;
        }
        let Some(shape) = place(burrow, light.at) else { continue };
        taken.iter_mut().for_each(|taken| taken.add(shape.grow(0.04)));
        lamp(made, &shape, &light);
    }
}

fn has_ceiling(burrow: &Burrow, at: Vec2) -> bool {
    !burrow.platforms.iter().chain(&burrow.open).any(|shape| shape.contains(at))
}

/// Along whatever the light is most in the middle of. Shorter where it wouldn't fit.
fn place(burrow: &Burrow, light: Vec2) -> Option<Slat> {
    let is_inside = |at: Vec2| burrow.floors.iter().any(|floor| floor.contains(at));
    let off = |floor: &&Slat| (light - floor.middle).dot(floor.along.perp()).abs();
    let mut floors: Vec<_> = burrow.floors.iter().filter(|floor| floor.contains(light)).collect();
    floors.sort_by(|a, b| off(a).total_cmp(&off(b)));
    let tries = [LENGTH, LENGTH * 0.6].into_iter().flat_map(|length| {
        floors.iter().map(move |floor| {
            let is_long = floor.half.x >= floor.half.y;
            let along = if is_long { floor.along } else { floor.along.perp() };
            Slat { middle: light, along, half: vec2(length, WIDTH) * 0.5 }
        })
    });
    tries.into_iter().find(|shape| shape.grow(0.05).corners().into_iter().all(is_inside))
}

/// Two tubes beside a housing, so that they show from above, where the camera is.
fn lamp(made: &mut Vec<Made>, shape: &Slat, light: &StreetLight) {
    let length = shape.half.x * 2.0;
    let mut add = |detail, at: Vec3, size, color, torn| {
        let pos = shape.middle + shape.along * at.x + shape.along.perp() * at.y;
        let yaw = shape.along.to_angle();
        let mut shape = instance(pos.extend(at.z), size, yaw, color, Layer::StreetHanging);
        shape.torn[2] = torn;
        made.push(Made { detail, round: false, shape });
    };
    // From the lowest to the highest, as they are drawn in this order.
    let low = CEILING_LIGHT_HEIGHT - 0.035;
    for side in [-1.0, 1.0] {
        let at = vec3(0.0, side * (WIDTH * 0.5 - 0.045), low);
        add(Detail::Low, at, vec3(length - 0.1, 0.07, 0.06), light.tint, TUBE + light.fault);
    }
    for end in [-1.0, 1.0] {
        let at = vec3(end * (length * 0.5 - 0.035), 0.0, low + 0.001);
        add(Detail::Low, at, vec3(0.07, WIDTH, 0.08), GREY * 0.8, HOUSING);
    }
    add(Detail::Low, vec3(0.0, 0.0, low + 0.05), vec3(length - 0.02, 0.11, 0.06), GREY, HOUSING);
    for bar in [-0.25, 0.0, 0.25] {
        let at = vec3(bar * length, 0.0, low + 0.065);
        add(Detail::Medium, at, vec3(0.02, WIDTH, 0.015), DARK * 1.6, HOUSING);
    }
    for end in [-0.35, 0.35] {
        let size = vec3(0.02, 0.02, BlockKind::Wall.height() - low - 0.11);
        add(Detail::High, vec3(end * length, 0.0, low + 0.11), size, GREY * 0.6, HOUSING);
    }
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
    fn nearly_every_light_has_a_lamp_and_few_flicker() {
        let (mut lights, mut dark, mut faulty, mut tubes) = (0, 0, 0, 0);
        for seed in 1..=3 {
            let mut world = World::demo(seed);
            world.change_biome(Biome::MaintenanceAccess);
            for on in world.surfaces() {
                let structure = &world.entities.structures[on];
                let Some((sections, _)) = Sections::new(structure) else { continue };
                let made = street_decor::make(structure);
                let found: Vec<_> =
                    made.iter().filter(|m| (TUBE..HOUSING).contains(&m.shape.torn[2])).collect();
                tubes += found.len();
                let burrow = structure.layout.burrow.as_ref().unwrap();
                for light in StreetLight::all(structure, &sections) {
                    if !has_ceiling(burrow, light.at) {
                        continue;
                    }
                    lights += 1;
                    faulty += usize::from(light.fault > 0.0);
                    let here = |made: &&&Made| made.shape.pos.truncate().distance(light.at) < 0.2;
                    let count = found.iter().filter(here).count();
                    assert!(count == 0 || count == 2, "{count} at {}", light.at);
                    dark += usize::from(count == 0);
                }
            }
        }
        println!("{lights} lights, {dark} without lamps, {faulty} flicker, {tubes} tubes");
        assert!(dark * 20 < lights, "{dark} of {lights}");
        assert!((lights / 15..lights / 4).contains(&faulty), "{faulty} of {lights}");
        assert_eq!(tubes, (lights - dark) * 2);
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
