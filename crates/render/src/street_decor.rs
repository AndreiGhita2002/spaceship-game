//! Decorations in streets, like those of ships in `decor.rs`: every client makes the same ones, and they never
//! matter to players. Vents are here, and pipes and cables in `street_pipes.rs`. All of them are placeholders.

use glam::{Vec2, Vec3, vec2, vec3};
use sim::{Rect, Rng, Slat, Structure};

use crate::{
    decor::Detail,
    scene::{Instance, Layer, instance},
    street_decals, street_floors, street_furniture, street_hanging, street_lamps, street_pipes,
    street_props,
};

/// Nothing sticks out of walls further than this, in metres.
pub const THICKEST: f32 = 0.14;
/// Each piece of wall this long can have one thing on it.
const APART: f32 = 3.0;
const VENTS: f32 = 0.38;
/// To the next corner, door or other wall.
const CLEAR: f32 = 0.3;

const PLATE: Vec3 = vec3(0.36, 0.36, 0.36);
const DARK: Vec3 = vec3(0.06, 0.06, 0.07);

/// How far away each is still shown. There are kilometres of streets, and small things don't show from afar.
pub fn range(detail: Detail) -> f32 {
    match detail {
        Detail::Off => 0.0,
        Detail::Low => 50.0,
        Detail::Medium => 36.0,
        Detail::High => 26.0,
    }
}

/// One box or cylinder.
pub struct Made {
    pub detail: Detail,
    /// Is it a cylinder?
    pub round: bool,
    pub shape: Instance,
}

/// A place on a wall, on the side where the floor is.
#[derive(Clone, Copy)]
pub struct Spot {
    /// At the surface.
    pub at: Vec2,
    pub along: Vec2,
}

impl Spot {
    pub fn out(self) -> Vec2 {
        self.along.perp()
    }

    /// Something that touches the wall. `at` is from here along the wall, and up. Its size is along the wall, out of it and up.
    pub fn place(self, at: Vec2, size: Vec3, color: Vec3) -> Instance {
        let middle = self.at + self.along * at.x + self.out() * size.y * 0.5;
        instance(middle.extend(at.y), size, self.along.to_angle(), color, Layer::StreetDetail)
    }
}

/// Random numbers for a place, so that what is elsewhere doesn't change them.
pub fn rng_at(seed: u64, at: Vec2, purpose: u64) -> Rng {
    let place = u64::from(at.x.to_bits()) << 32 | u64::from(at.y.to_bits());
    Rng::of(seed ^ purpose.wrapping_mul(0x9E37_79B9_7F4A_7C15), place)
}

/// All those of a network of streets, in its own space.
pub fn make(structure: &Structure) -> Vec<Made> {
    let Some(tunnels) = &structure.tunnels else { return Vec::new() };
    let mut made = Vec::new();
    let Some(mut pipes) = street_pipes::lay(structure, &mut made) else { return made };
    // They are higher than furniture.
    street_lamps::add(structure, &pipes, &mut made);
    pipes.hide_behind(structure);
    street_furniture::add(structure, &mut made);
    let drips = street_decals::mark(structure, &mut pipes, &mut made);
    let leaks = street_floors::lay(structure, &pipes, &mut made);
    street_decals::spill(structure, &drips, &leaks, &mut made);
    street_hanging::hang(structure, &pipes, &mut made);
    street_props::add(structure, &mut pipes, &mut made);
    for (i, wall) in tunnels.walls[..tunnels.inside].iter().enumerate() {
        let count = (wall.half.x * 2.0 / APART) as usize;
        for part in 0..count {
            let length = wall.half.x * 2.0 / count as f32;
            let middle = (part as f32 + 0.5) * length - wall.half.x;
            let start = wall.middle + wall.along * middle;
            let mut rng = rng_at(structure.layout.seed, start, 0);
            let (chance, off, tall) = (rng.unit(), rng.range(-0.3, 0.3), rng.unit() < 0.3);
            let up = rng.unit();
            let size = if tall { vec2(0.42, 0.62) } else { vec2(0.62, 0.3) };
            let along = wall.along;
            let at = start + along * off * length + along.perp() * wall.half.y;
            let spot = Spot { at, along };
            // Below the pipes.
            let space = pipes.free_below(i, at, size.x * 0.5 + 0.1) - 0.15 - size.y;
            if chance < VENTS && space >= 0.0 && is_free(structure, i, spot, size.x * 0.5) {
                // Rather high, as stains run down from them.
                let low = 0.1 + (0.4 + up * 0.6) * space;
                street_decals::stain(&mut made, spot, low, size.x, &mut rng);
                vent(&mut made, spot, size, low);
            }
        }
    }
    made
}

/// Is there nothing else this far to both sides, and in front of it?
pub fn is_free(structure: &Structure, wall: usize, spot: Spot, half: f32) -> bool {
    let (Some(burrow), Some(tunnels)) = (&structure.layout.burrow, &structure.tunnels) else {
        return false;
    };
    let reach = half + CLEAR;
    let own = &tunnels.walls[wall];
    let on_wall = (spot.at - own.middle).dot(own.along).abs() + reach < own.half.x;
    let front = Slat {
        middle: spot.at + spot.out() * (THICKEST * 0.5 + 0.01),
        along: spot.along,
        half: vec2(reach, THICKEST * 0.5),
    };
    let around = Rect { min: spot.at, max: spot.at }.grow(reach + THICKEST);
    let touches = |other: &Slat| sim::overlap(&front.corners(), &other.corners()).is_some();
    let mut walls = tunnels.near(around).into_iter().filter(|i| *i != wall);
    on_wall
        && !walls.any(|i| touches(&tunnels.walls[i]))
        && !burrow.doors.iter().any(|door| touches(&door.reach()))
}

fn vent(made: &mut Vec<Made>, spot: Spot, size: Vec2, up: f32) {
    let mut add = |detail, at: Vec2, size: Vec3, color| {
        made.push(Made { detail, round: false, shape: spot.place(at, size, color) });
    };
    add(Detail::Low, vec2(0.0, up), vec3(size.x, 0.035, size.y), PLATE);
    add(Detail::Low, vec2(0.0, up + 0.05), vec3(size.x - 0.1, 0.04, size.y - 0.1), DARK);
    let bars = (size.y / 0.1) as usize;
    for i in 0..bars {
        let z = up + 0.05 + (size.y - 0.1) * (i as f32 + 0.5) / bars as f32 - 0.015;
        add(Detail::Medium, vec2(0.0, z), vec3(size.x - 0.1, 0.055, 0.03), PLATE * 0.85);
    }
    for side in [-1.0, 1.0] {
        for z in [0.015, size.y - 0.035] {
            let at = vec2(side * (size.x * 0.5 - 0.025), up + z);
            add(Detail::High, at, vec3(0.02, 0.045, 0.02), PLATE * 0.5);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use sim::{Biome, World};

    use super::*;
    use crate::{
        decor::{Decorations, Decorator, Shown},
        scene::Viewer,
    };

    #[test]
    fn they_are_thin_and_never_at_doors() {
        let mut world = World::demo(2);
        world.change_biome(Biome::MaintenanceAccess);
        let mut total = 0;
        for on in world.surfaces() {
            let structure = &world.entities.structures[on];
            let made = make(structure);
            assert!(
                make(structure).iter().map(|a| a.shape.pos).eq(made.iter().map(|b| b.shape.pos))
            );
            total += made.len();
            let doors = &structure.layout.burrow.as_ref().unwrap().doors;
            for Made { shape, .. } in &made {
                if shape.layer == Layer::Platform as u8 as f32 {
                    let at = shape.pos.truncate();
                    let furniture = &structure.layout.burrow.as_ref().unwrap().furniture;
                    if furniture.iter().any(|piece| piece.shape.grow(0.3).contains(at)) {
                        continue;
                    }
                    assert!(shape.pos.z + shape.size.z < 0.03, "nobody trips over grates");
                    continue;
                }
                if shape.layer == Layer::StreetHanging as u8 as f32 {
                    assert!(shape.pos.z > 1.95, "people fit below: {}", shape.pos);
                    let at = shape.pos.truncate();
                    let platforms = &structure.layout.burrow.as_ref().unwrap().platforms;
                    assert!(!platforms.iter().any(|dock| dock.contains(at)), "no ceiling at {at}");
                    continue;
                }
                assert!(
                    shape.torn[0] + shape.size.y <= THICKEST,
                    "{} {}",
                    shape.torn[0],
                    shape.size
                );
                assert!((0.0..2.2).contains(&shape.pos.z), "{}", shape.pos);
                let at = shape.pos.truncate();
                // Pipes go through the frames, but nothing is where heavy doors swing to.
                for door in doors {
                    let mut open = sim::Door::new(sim::DoorKind::Street(*door), 0);
                    open.open = 1.0;
                    assert!(!open.leaf().is_some_and(|leaf| leaf.contains(at)), "{at}");
                }
            }
        }
        println!("{total}");
        assert!((3_000..200_000).contains(&total), "{total}");
    }

    fn len(shown: &Decorations) -> usize {
        let hanging = shown.hanging.iter().map(Vec::len).sum::<usize>();
        shown.cubes.len() + shown.cylinders.len() + hanging
    }

    /// Shows all networks around the first one to someone in there.
    fn look(
        decorator: &mut Decorator,
        world: &World,
        detail: Detail,
        eye: Vec2,
    ) -> Arc<Decorations> {
        let eye = eye.extend(0.7);
        let viewer = Viewer { deck: 0, floor_z: 0.0, eye, camera: eye + Vec3::Z * 9.0, yaw: 0.0 };
        let shown = world.surfaces().take(1).map(|on| {
            let structure = &world.entities.structures[on];
            Shown { on, frame: 1, viewer, structure, hull: None }
        });
        decorator.get(world, &Vec::from_iter(shown), detail)
    }

    #[test]
    fn only_those_close_by_are_shown() {
        let mut world = World::demo(2);
        world.change_biome(Biome::MaintenanceAccess);
        let mut decorator = Decorator::default();
        let mut at = |x, detail| look(&mut decorator, &world, detail, vec2(x, 12.0));
        let first = at(1.0, Detail::High);
        assert!((50..4000).contains(&len(&first)), "{}", len(&first));
        assert!(Arc::ptr_eq(&first, &at(2.0, Detail::High)), "nothing is sent after each step");
        assert!(!Arc::ptr_eq(&first, &at(9.0, Detail::High)));
        assert!(len(&at(1.0, Detail::Low)) < len(&first));
        assert!(len(&at(1.0, Detail::Off)) == 0);
        assert!(len(&at(9000.0, Detail::High)) == 0);
    }

    #[test]
    fn some_marks_are_fainter_than_others() {
        let mut world = World::demo(2);
        world.change_biome(Biome::MaintenanceAccess);
        let shown = look(&mut Decorator::default(), &world, Detail::High, vec2(-9.0, 52.0));
        let marks = || shown.cubes.iter().filter(|shape| (1.0..6.0).contains(&shape.torn[3]));
        assert!(marks().any(|shape| shape.opacity < 0.6) && marks().any(|s| s.opacity > 0.8));
        let others = shown.cubes.iter().filter(|shape| shape.torn[3] == 0.0);
        assert!(others.into_iter().all(|shape| shape.opacity == 1.0));
    }

    #[test]
    #[ignore = "only prints"]
    fn how_long_it_takes() {
        let mut world = World::demo(2);
        world.change_biome(Biome::MaintenanceAccess);
        let mut decorator = Decorator::default();
        let mut time = |what: &str, x: f32| {
            let start = std::time::Instant::now();
            let count = len(&look(&mut decorator, &world, Detail::High, vec2(x, 12.0)));
            println!("{what}: {:?}, {count} shown", start.elapsed());
        };
        time("first time", 1.0);
        time("same place", 1.0);
        time("next place", 9.0);
    }
}
