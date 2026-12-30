//! Maintenance Access: lights along the edges of the void, and where its streets will be. Everything is
//! worked out again from the sector, as it never changes and isn't in the world.

use glam::{Vec2, Vec3, vec3};
use sim::{Biome, Frame, Layout, Passages, SOLID_TOP, SectorNode, Slat, World};

use crate::scene::{LAMP_COLOR, Layer, Light, Scene, VIEW_DISTANCE, instance};

/// Between lamps, in metres.
const LAMPS_APART: f32 = 42.0;
/// How far they are in front of the edge and above it.
const LAMP_OUT: f32 = 3.0;
const LAMP_UP: f32 = 9.0;
/// Of the strips of light: how thick and high they are, and how far below the top.
const STRIP: f32 = 0.3;
const STRIP_HEIGHT: f32 = 0.8;
const STRIP_DEPTH: f32 = 2.0;

/// The same colours as in `examples/mapgen.rs`.
const MAIN_STREET: Vec3 = vec3(0.92, 0.92, 0.94);
const STREET: Vec3 = vec3(0.37, 0.73, 0.75);
const DOCK: Vec3 = vec3(0.67, 0.43, 1.0);
const ROOM: Vec3 = vec3(0.69, 0.5, 0.35);
const SPECIAL: Vec3 = vec3(0.98, 0.75, 0.16);
const RESOURCE: Vec3 = vec3(0.59, 1.0, 0.51);
const EXIT: Vec3 = vec3(0.92, 0.29, 0.29);

pub struct PassageLook {
    node: SectorNode,
    map: Passages,
    strips: Vec<Slat>,
    lamps: Vec<Vec2>,
}

impl PassageLook {
    /// Keeps the old one as long as it is right, because making it takes a moment.
    pub fn update(old: &mut Option<Self>, world: &World) {
        let node = world.sector();
        if old.as_ref().is_some_and(|old| old.node == node) {
            return;
        }
        *old = (node.biome == Biome::MaintenanceAccess).then(|| Self::new(node));
    }

    fn new(node: SectorNode) -> Self {
        let map = Passages::new(node);
        let edges = map.cells.edges();
        let strips = edges.iter().map(|([from, to], _)| {
            // Half of it is inside the wall. A bit longer, so that they join at corners.
            let strip = Slat::between(*from, *to, STRIP * 2.0);
            Slat { half: strip.half + Vec2::new(STRIP, 0.0), ..strip }
        });
        let mut lamps: Vec<Vec2> = Vec::new();
        for ([from, to], out) in &edges {
            let count = (from.distance(*to) / LAMPS_APART).ceil();
            for i in 0..count as usize {
                let pos = from.lerp(*to, (i as f32 + 0.5) / count) + *out * LAMP_OUT;
                // Edges that aren't straight have many short parts.
                if lamps.iter().all(|other| other.distance(pos) > LAMPS_APART * 0.8) {
                    lamps.push(pos);
                }
            }
        }
        Self { node, strips: strips.collect(), lamps, map }
    }
}

impl Scene {
    pub fn add_void_edges(&mut self, look: &PassageLook, base: &Frame) {
        let near = |shape: &&Slat| shape.distance(base.pos.truncate()) < VIEW_DISTANCE;
        for strip in look.strips.iter().filter(near) {
            let z = SOLID_TOP - STRIP_DEPTH;
            self.add_flat(base, strip, z, STRIP_HEIGHT, LAMP_COLOR, Layer::OutsideGlow);
        }
        self.lamps.extend(look.lamps.iter().map(|pos| Light {
            pos: base.to_local(pos.extend(SOLID_TOP + LAMP_UP)),
            range: 90.0,
            color: LAMP_COLOR * 1.5,
            turn: 0.0,
        }));
    }

    /// Where things will be, on top of what is solid now. For debugging.
    pub fn add_passage_plan(&mut self, look: &PassageLook, base: &Frame) {
        let map = &look.map;
        let mut add = |shape: &Slat, z: f32, color: Vec3| {
            if shape.distance(base.pos.truncate()) < VIEW_DISTANCE {
                self.add_flat(base, shape, z, 0.05, color, Layer::Overlay);
            }
        };
        // Always higher than what they are on, so that they don't flicker.
        let on_top = |level: i32| SOLID_TOP + 0.05 + level as f32 * 0.1;
        let widest = map.streets.streets.iter().map(|street| street.width).fold(0.0, f32::max);
        for street in &map.streets.streets {
            let main = street.width == widest;
            let color = if main { MAIN_STREET } else { STREET };
            add(&street.floor(), on_top(i32::from(main)), color);
        }
        for room in &map.rooms {
            add(&room.shape, on_top(0), if room.special { SPECIAL } else { ROOM });
            add(&room.door.floor(), on_top(1), STREET);
            for pos in &room.resources {
                add(
                    &Slat { middle: *pos, half: Vec2::splat(0.35), ..room.shape },
                    on_top(2),
                    RESOURCE,
                );
            }
        }
        // As high as the hatch, so only the part in the void can be seen.
        for dock in &map.streets.docks {
            add(&dock.platform, Layout::deck_z(1), DOCK);
        }
        for exit in &map.exits {
            for (from, to) in exit.corners().iter().zip(exit.corners().iter().cycle().skip(1)) {
                add(&Slat::between(*from, *to, 0.5), 0.0, EXIT);
            }
        }
    }

    fn add_flat(
        &mut self,
        base: &Frame,
        shape: &Slat,
        z: f32,
        height: f32,
        color: Vec3,
        layer: Layer,
    ) {
        let size = (shape.half * 2.0).extend(height);
        let yaw = shape.along.to_angle() - base.heading;
        let cube = instance(base.to_local(shape.middle.extend(z)), size, yaw, color, layer);
        self.solid_cubes.push(cube);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lamps_are_over_the_void_and_only_made_for_this_biome() {
        let mut world = World::demo(1);
        let mut look = None;
        PassageLook::update(&mut look, &world);
        assert!(look.is_none());
        world.change_biome(Biome::MaintenanceAccess);
        PassageLook::update(&mut look, &world);
        let found = look.as_ref().unwrap();
        assert!(found.lamps.len() > 20 && found.strips.len() > 50);
        for lamp in &found.lamps {
            assert!(world.entities.obstacles.values().all(|o| !o.shape.contains(*lamp)), "{lamp}");
        }
        world.change_biome(Biome::Towers);
        PassageLook::update(&mut look, &world);
        assert!(look.is_none());
    }
}
