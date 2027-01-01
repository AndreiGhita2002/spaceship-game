//! Maintenance Access: lights along the edges of the void, and where its streets will be. Everything is
//! worked out again from the sector, as it never changes and isn't in the world.

use std::f32::consts::FRAC_PI_2;

use glam::{Vec2, Vec3, vec3};
use sim::{
    Biome, BlockKind, DoorKind, Entity, Frame, Join, Layout, Passages, SOLID_TOP, SectorNode, Slat,
    Street, Structure, World, megastructure::LANDING_Z,
};

use crate::scene::{LAMP_COLOR, Layer, Light, Scene, VIEW_DISTANCE, Viewer, instance};

/// Between lamps, in metres.
const LAMPS_APART: f32 = 42.0;
/// How far they are in front of the edge and above it.
const LAMP_OUT: f32 = 3.0;
const LAMP_UP: f32 = 9.0;
/// Of the strips of light: how thick and high they are, and how far below the top.
const STRIP: f32 = 0.3;
const STRIP_HEIGHT: f32 = 0.8;
const STRIP_DEPTH: f32 = 3.0;

/// How high the floors of streets are. Matches scene.wgsl.
const STREETS: f32 = LANDING_Z;
/// Where everything solid is cut off, just above the walls of streets.
pub const TOP: f32 = STREETS + 1.32;
/// Streets further away than this aren't drawn.
pub const NEAR: f32 = 70.0;

/// The same colours as in `examples/mapgen.rs`.
const MAIN_STREET: Vec3 = vec3(0.92, 0.92, 0.94);
const STREET: Vec3 = vec3(0.37, 0.73, 0.75);
const DOCK: Vec3 = vec3(0.67, 0.43, 1.0);
const ROOM: Vec3 = vec3(0.69, 0.5, 0.35);
const SPECIAL: Vec3 = vec3(0.98, 0.75, 0.16);
const RESOURCE: Vec3 = vec3(0.59, 1.0, 0.51);
const EXIT: Vec3 = vec3(0.92, 0.29, 0.29);

/// Of the posts beside doors.
const FRAME: Vec3 = vec3(0.3, 0.31, 0.34);
/// Of the locks of doors.
const LOCKED: Vec3 = vec3(0.85, 0.2, 0.1);
const UNLOCKED: Vec3 = vec3(0.3, 0.85, 0.35);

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
    /// Floors dug into something solid, with their walls.
    pub fn add_streets(&mut self, structure: &Structure, viewer: Viewer) {
        /// How far people see into walls, so there must be something.
        const BELOW_WALLS: f32 = 0.35;
        let (Some(burrow), Some(tunnels)) = (&structure.layout.burrow, &structure.tunnels) else {
            return;
        };
        let mut add = |shape: Slat, bottom: f32, top: f32, color: Vec3, layer: Layer| {
            if shape.distance(viewer.eye.truncate()) < NEAR {
                let size = (shape.half * 2.0).extend(top - bottom);
                let (at, yaw) = (shape.middle.extend(bottom), shape.along.to_angle());
                self.solid_cubes.push(instance(at, size, yaw, color, layer));
            }
        };
        let color = vec3(0.34, 0.33, 0.32);
        for floor in &burrow.platforms {
            add(*floor, -1.0, 0.0, color, Layer::Platform);
        }
        for floor in &burrow.floors {
            add(*floor, -0.5, 0.0, color, Layer::Platform);
            add(floor.grow(BELOW_WALLS), -0.5, -0.03, color * 0.3, Layer::Platform);
        }
        // Only those facing the camera, as the others would cover the streets.
        let height = BlockKind::Wall.shown_height();
        for wall in &tunnels.walls[..tunnels.inside] {
            if wall.along.perp().dot(viewer.camera.truncate() - wall.middle) > 0.0 {
                add(*wall, 0.0, height, color * 0.8, Layer::StreetWall);
            }
        }
    }

    /// Two halves with a lock across the gap between them. It turns first, and then goes along with one of them.
    pub fn add_split_doors(&mut self, world: &World, on: Entity, viewer: Viewer) {
        /// How high the part with its own lock is that always stays. Matches scene.wgsl.
        const LOW: f32 = 0.36;
        const LOCK: Vec3 = vec3(0.5, 0.12, 0.06);
        let color = vec3(0.45, 0.3, 0.13);
        // Higher than what covers the streets, or nobody would see the top.
        let height = TOP - STREETS + 0.02;
        let posts = world.entities.structures[on].layout.burrow.iter().flat_map(|b| b.posts());
        for post in posts.filter(|post| post.distance(viewer.eye.truncate()) < NEAR) {
            // The frame is a bit higher than the door.
            for [from, to] in [[0.0, LOW], [LOW, height + 0.08]] {
                let (at, size) = (post.middle.extend(from), (post.half * 2.0).extend(to - from));
                let yaw = post.along.to_angle();
                self.solid_cubes.push(instance(at, size, yaw, FRAME, Layer::StreetDoor));
            }
        }
        for (_, (door, place)) in (&world.entities.doors, &world.entities.places).join() {
            let DoorKind::Split(shape) = door.kind else { continue };
            if place.on != on || shape.distance(viewer.eye.truncate()) > NEAR {
                continue;
            }
            let yaw = shape.along.to_angle();
            let mut add = |middle: Vec2, half: Vec2, [from, to]: [f32; 2], color, layer| {
                let size = (half * 2.0).extend(to - from);
                self.solid_cubes.push(instance(middle.extend(from), size, yaw, color, layer));
            };
            // What they slide along.
            let rail = shape.half * Vec2::new(1.0, 1.8);
            add(shape.middle, rail, [0.0, 0.02], FRAME * 0.6, Layer::Platform);
            for half in door.solid() {
                add(half.middle, half.half, [0.0, LOW - LOCK.z], color, Layer::StreetDoor);
                add(half.middle, half.half, [LOW, height], color, Layer::StreetDoor);
            }
            let turn = door.unlocked() * FRAC_PI_2;
            let pos = shape.middle + shape.along * shape.half.x * door.apart();
            if door.apart() < 0.9 {
                let lit = if door.unlocked() > 0.0 { UNLOCKED } else { LOCKED };
                for z in [LOW - LOCK.z, height] {
                    let lock = instance(pos.extend(z), LOCK, yaw + turn, lit, Layer::StreetDoor);
                    self.solid_cubes.push(lock);
                }
            }
        }
    }

    pub fn add_void_edges(&mut self, look: &PassageLook, base: &Frame, eye: Vec3) {
        let eye = base.to_world(eye).truncate();
        let near = |shape: &&Slat| shape.distance(eye) < VIEW_DISTANCE;
        for strip in look.strips.iter().filter(near) {
            let z = TOP - STRIP_DEPTH;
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
    pub fn add_passage_plan(&mut self, look: &PassageLook, base: &Frame, eye: Vec3, on_foot: bool) {
        let eye = base.to_world(eye).truncate();
        let map = &look.map;
        // Thin lines and small squares for those who are in the streets, to see what is below them.
        let slim = |shape: Slat, half: Vec2| match on_foot {
            true => Slat { half: shape.half.min(half), ..shape },
            false => shape,
        };
        let street_shape = |street: &Street| slim(street.floor(), Vec2::new(f32::MAX, 0.1));
        let mut add = |shape: &Slat, z: f32, color: Vec3| {
            if shape.distance(eye) < VIEW_DISTANCE {
                self.add_flat(base, shape, z, 0.05, color, Layer::Overlay);
            }
        };
        // Always higher than what they are on, so that they don't flicker.
        let on_top = |level: i32| TOP + 0.05 + level as f32 * 0.1;
        let widest = map.streets.streets.iter().map(|street| street.width).fold(0.0, f32::max);
        for street in &map.streets.streets {
            let main = street.width == widest;
            let color = if main { MAIN_STREET } else { STREET };
            add(&street_shape(street), on_top(i32::from(main)), color);
        }
        for room in &map.rooms {
            add(
                &slim(room.shape, Vec2::splat(0.4)),
                on_top(0),
                if room.special { SPECIAL } else { ROOM },
            );
            add(&street_shape(&room.door), on_top(1), STREET);
            for pos in &room.resources {
                add(
                    &Slat {
                        middle: *pos,
                        half: Vec2::splat(if on_foot { 0.15 } else { 0.35 }),
                        ..room.shape
                    },
                    on_top(2),
                    RESOURCE,
                );
            }
        }
        // As high as the hatch, so only the part in the void can be seen.
        for dock in &map.streets.docks {
            if !on_foot {
                add(&dock.platform, Layout::deck_z(1), DOCK);
            }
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
