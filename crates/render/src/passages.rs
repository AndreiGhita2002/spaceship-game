//! Maintenance Access: lights along the edges of the void, and where its streets will be. Everything is
//! worked out again from the sector, as it never changes and isn't in the world.

use std::{
    collections::BTreeMap,
    f32::consts::{FRAC_PI_2, PI, SQRT_2, TAU},
};

use glam::{Mat3, Quat, Vec2, Vec3, vec3};
use sim::{
    Biome, BlockKind, Burrow, Cover, Door, DoorKind, DoorStyle, Entity, Frame, Join, Layout, Line,
    Passages, SectorNode, Slat, Space, Street, StreetDoor, Structure, World,
    megastructure::LANDING_Z,
};

use crate::{
    scene::EYE_HEIGHT,
    scene::{Instance, LAMP_COLOR, Layer, Light, Scene, VIEW_DISTANCE, Viewer, instance, tumbling},
    street_furniture,
    street_surfaces::StreetSurfaces,
    vision::LIGHT_HEIGHT,
};

/// At least this far between the big lamps of the void, in metres. In between it is dark.
const LAMPS_APART: f32 = 75.0;
/// From lamps to openings and docks, which have lights of their own.
const LAMP_TO_OPENING: f32 = 9.0;
/// How far they are in front of the edge and above it.
const LAMP_OUT: f32 = 3.0;
/// How high they hang, above everything that people walk on.
const LAMP_HEIGHT: f32 = 3.0;

/// How high the walls of the void go on above `TOP`. Further than the picture at the usual zoom. Matches scene.wgsl.
const WALLS: f32 = 35.0;
/// They are cut into pieces that are at most this long.
const PIECE: f32 = 12.0;
/// Around a piece, to find out which way the wall faces as a whole.
const AROUND: f32 = 14.0;
/// Is added to that angle, as 0 stands for nothing. Matches scene.wgsl.
const ANGLE: f32 = 10.0;

const LAMP_RANGE: f32 = 75.0;
const LAMP_POWER: f32 = 2.0;
/// How much of their light comes back from the other walls.
const LAMP_BOUNCE: f32 = 0.1;
const GLASS: Vec3 = vec3(1.0, 0.95, 0.84);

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

/// Of the posts beside doors: half of how far they reach along the street.
const POST_DEPTH: f32 = 0.2;
/// How far heavy doors are above the floor.
const SILL: f32 = 0.1;
/// Of the beam above heavy doors: how high it is at least, and how far it sticks out further than the posts.
const BEAM: f32 = 0.14;
const BEAM_OUT: f32 = 0.04;
/// Where the lower one of the locks of split doors ends.
const LOW: f32 = 0.36;
/// Of the posts beside doors.
const FRAME: Vec3 = vec3(0.3, 0.31, 0.34);
/// Of the lights of doors: people can open it, or get through. Red is for doors that are locked or broken, which
/// don't exist yet.
const SHUT: Vec3 = vec3(1.0, 0.68, 0.08);
const OPEN: Vec3 = vec3(0.3, 0.85, 0.35);

/// A part of the edge of the void. Everything solid is cut off at `TOP`, to look into streets. These go on above
/// that, and the shader leaves them out where they face away or would cover something (`void_wall_shown`).
struct VoidWall {
    ends: [Vec2; 2],
    /// Towards the void.
    out: Vec2,
    /// The same for the wall around it, as slanted ones are made of many steps.
    faces: f32,
}

impl VoidWall {
    fn all(edges: &[([Vec2; 2], Vec2)]) -> Vec<Self> {
        let pieces: Vec<([Vec2; 2], Vec2)> = edges
            .iter()
            .flat_map(|([from, to], out)| {
                let count = (from.distance(*to) / PIECE).ceil();
                let at = move |i: usize| from.lerp(*to, i as f32 / count);
                (0..count as usize).map(move |i| ([at(i), at(i + 1)], *out))
            })
            .collect();
        let middle = |ends: [Vec2; 2]| ends[0].midpoint(ends[1]);
        let faces = |here: Vec2, out: Vec2| {
            // Not the other side of something thin.
            let near = pieces.iter().filter(|(_, other)| other.dot(out) > -0.5);
            let sum = near.map(|(ends, other)| {
                let close = 1.0 - middle(*ends).distance(here) / AROUND;
                *other * ends[0].distance(ends[1]) * close.max(0.0)
            });
            sum.sum::<Vec2>().to_angle()
        };
        let walls = pieces.iter().map(|(ends, out)| Self {
            ends: *ends,
            out: *out,
            faces: faces(middle(*ends), *out),
        });
        walls.collect()
    }
}

/// A big lamp on a wall of the void. Its light comes from right in front of it.
struct Floodlight {
    /// On the wall.
    at: Vec2,
    out: Vec2,
    /// As the wall, so that both fade together.
    faces: f32,
}

impl Floodlight {
    fn all(map: &Passages, walls: &[VoidWall]) -> Vec<Self> {
        let streets = &map.streets;
        let mut all: Vec<Self> = Vec::new();
        // Rather in the middle of long walls than between corners.
        for shortest in [8.0, 3.9] {
            for wall in walls.iter().filter(|wall| wall.ends[0].distance(wall.ends[1]) > shortest) {
                let at = wall.ends[0].midpoint(wall.ends[1]);
                let is_free = all.iter().all(|other| other.at.distance(at) > LAMPS_APART)
                    && streets.openings.iter().all(|pos| pos.distance(at) > LAMP_TO_OPENING)
                    && streets.docks.iter().all(|d| d.platform.distance(at) > LAMP_TO_OPENING);
                if is_free {
                    all.push(Self { at, out: wall.out, faces: wall.faces });
                }
            }
        }
        all
    }

    fn light(&self) -> Vec3 {
        (self.at + self.out * LAMP_OUT).extend(LAMP_HEIGHT - 0.5)
    }

    /// In the world: a plate on the wall with two arms, and a wide box with two panes of glass.
    fn parts(&self) -> Vec<Instance> {
        const METAL: Vec3 = vec3(0.2, 0.21, 0.22);
        const RIM: Vec3 = vec3(0.3, 0.29, 0.26);
        /// Up a bit, so that the camera sees the glass.
        const TILT: f32 = 0.35;
        let turn = Quat::from_rotation_z(self.out.to_angle() - FRAC_PI_2);
        let tilted = turn * Quat::from_rotation_x(TILT);
        let wall = self.at.extend(LAMP_HEIGHT);
        let head = wall + turn * vec3(0.0, LAMP_OUT - 1.1, 0.0);
        // `kind` is 1 for metal and 2 for what glows, see scene.wgsl.
        let part = |from: Vec3, turn: Quat, at: Vec3, size: Vec3, color: Vec3, kind: f32| {
            let part = tumbling(from + turn * at, size, turn, color, Layer::VoidWall);
            Instance { torn: [0.0, 0.0, 0.0, kind], ..part }
        };
        let on_wall = |at, size, color| part(wall, turn, at, size, color, 1.0);
        let on_head = |at, size, color| part(head, tilted, at, size, color, 1.0);
        let mut parts = vec![
            on_wall(vec3(0.0, 0.1, 0.0), vec3(2.6, 0.2, 2.4), METAL),
            on_head(Vec3::ZERO, vec3(3.4, 0.9, 1.7), METAL),
            on_head(vec3(0.0, 0.4, 0.9), vec3(3.72, 0.5, 0.12), RIM),
            on_head(vec3(0.0, 0.4, -0.9), vec3(3.72, 0.5, 0.12), RIM),
            on_head(vec3(0.0, 0.4, 0.0), vec3(0.14, 0.3, 1.7), RIM),
        ];
        for side in [-1.0, 1.0] {
            parts.push(on_wall(vec3(side, 0.9, 0.0), vec3(0.22, 1.6, 0.3), RIM));
            parts.push(on_head(vec3(side * 1.8, 0.4, 0.0), vec3(0.12, 0.5, 1.9), RIM));
            let (at, size) = (vec3(side * 0.85, 0.47, 0.0), vec3(1.55, 0.08, 1.55));
            parts.push(part(head, tilted, at, size, GLASS, 2.0));
        }
        parts
    }
}

pub struct PassageLook {
    node: SectorNode,
    map: Passages,
    walls: Vec<VoidWall>,
    lamps: Vec<Floodlight>,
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

    /// Nobody sees through the walls of the void. Streets that are in sight have walls of their own. `map` is made by
    /// `visibility_map`, and like `eye` relative to `base`.
    pub fn end_sight(&self, map: &mut [f32], eye: Vec3, base: &Frame) {
        /// Around an opening.
        const OPENING: f32 = 3.0;
        let from = base.to_world(eye);
        let in_streets = (STREETS..STREETS + BlockKind::Wall.height()).contains(&from.z);
        let count = map.len() as f32;
        for (i, reach) in map.iter_mut().enumerate() {
            let angle = (i as f32 + 0.5) / count * TAU - PI + base.heading;
            let (from, dir) = (from.truncate(), Vec2::from_angle(angle));
            let Some(far) = self.map.cells.raycast(from, dir) else { return };
            let at = from + dir * far;
            // Docks are partly in solid squares.
            let is_open = || {
                let streets = &self.map.streets;
                in_streets
                    && (streets.openings.iter().any(|opening| opening.distance(at) < OPENING)
                        || streets.docks.iter().any(|dock| dock.platform.grow(1.0).contains(at)))
            };
            if far < *reach && !is_open() {
                *reach = far;
            }
        }
    }

    fn new(node: SectorNode) -> Self {
        let map = Passages::new(node);
        let edges = map.cells.edges();
        let walls = VoidWall::all(&edges);
        Self { node, lamps: Floodlight::all(&map, &walls), walls, map }
    }
}

/// What a part of a door is made of. Numbers must match `streets.wgsl`.
#[derive(Clone, Copy)]
enum Finish {
    /// For lights.
    Plain,
    /// Paint that comes off at the edges.
    Chipped,
    Brushed,
    /// Of frames and arms.
    Rough,
    /// Round, like on a lathe.
    Turned,
    Window,
}

impl Finish {
    fn on(self, part: Instance) -> Instance {
        Instance { material: self as u8 as f32, ..part }
    }
}

/// How much of each door close to the player is drawn, from 0 to 1, so that they fade when they get into or out of sight.
#[derive(Default)]
pub struct DoorsInSight(BTreeMap<Entity, f32>);

/// A box around a door or a part of one, standing on the floor of a street. Where it would hide one of them, what covers
/// the streets is left out (`is_before_door` in scene.wgsl).
#[derive(Clone, Copy, Debug)]
pub struct Uncovered {
    /// Relative to `Picture::base`.
    pub shape: Slat,
    pub height: f32,
    /// 0..1, as the door.
    pub shown: f32,
}

impl DoorsInSight {
    /// Seconds to appear or disappear.
    const TIME: f32 = 0.5;

    /// For one network of streets. `dt` is how long the last frame took.
    pub fn update(&mut self, world: &World, on: Entity, viewer: Viewer, dt: f32) {
        self.0.retain(|door, _| world.entities.doors.has(*door));
        let space = world.space(&world.entities.frames[on]);
        // As high above their own floor as in the streets, for those on ships.
        let eyes = viewer.eye + Vec3::Z * (LIGHT_HEIGHT - EYE_HEIGHT);
        let eye = eyes.truncate();
        for (entity, (door, place)) in (&world.entities.doors, &world.entities.places).join() {
            let DoorKind::Street(door) = door.kind else { continue };
            if place.on != on {
                continue;
            }
            if door.shape.distance(eye) >= NEAR {
                self.0.remove(&entity);
                continue;
            }
            let goal = f32::from(is_in_sight(&space, &door, eyes));
            // Those that weren't there before are as they should be.
            let shown = self.0.entry(entity).or_insert(goal);
            *shown += (goal - *shown).clamp(-dt / Self::TIME, dt / Self::TIME);
        }
    }

    /// Those on a network that is there.
    pub fn uncovered(
        &self,
        world: &World,
        on: Entity,
        viewer: Viewer,
        frame: &Frame,
    ) -> Vec<Uncovered> {
        /// Of the floor in front of a door.
        const FLAT: f32 = 0.05;
        let entities = &world.entities;
        let burrow = entities.structures[on].layout.burrow.as_ref();
        let in_streets = (viewer.eye.z - EYE_HEIGHT).abs() < 0.5;
        let mut all = Vec::new();
        for (entity, shown) in self.0.iter().filter(|(_, shown)| **shown > 0.0) {
            let (door, place) = (&entities.doors[*entity], entities.places[*entity]);
            let DoorKind::Street(StreetDoor { shape, style }) = door.kind else { continue };
            if place.on != on {
                continue;
            }
            let mut add = |shape: Slat, height: f32| {
                let middle = frame.to_world(shape.middle.extend(0.0)).truncate();
                let along = Vec2::from_angle(frame.heading).rotate(shape.along);
                let shape = Slat { middle, along, ..shape };
                all.push(Uncovered { shape, height, shown: *shown });
            };
            // As deep as the posts.
            let half = Vec2::new(shape.half.x, POST_DEPTH + BEAM_OUT);
            add(Slat { half, ..shape }, frame_height(door, style) + 0.04);
            // Heavy ones swing away from there.
            if let Some(leaf) = door.leaf().filter(|_| door.open > 0.0) {
                add(leaf, leaf.half.x * 2.0 + SILL);
            }
            // In streets the floor is open wherever it is in sight.
            if let Some(burrow) = burrow.filter(|_| !in_streets && style == DoorStyle::Heavy)
                && let Some(floor) = floor_before(burrow, &shape, viewer.eye.truncate())
            {
                add(floor, FLAT);
            }
        }
        all
    }
}

/// The floor from a door to the void, if that is on the same side as `eye`.
fn floor_before(burrow: &Burrow, door: &Slat, eye: Vec2) -> Option<Slat> {
    const STEP: f32 = 0.25;
    /// A bit more than the furthest that doors are from the void.
    const FURTHEST: usize = 48;
    let out = door.along.perp();
    let out = if (eye - door.middle).dot(out) < 0.0 { -out } else { out };
    let is_floor = |at| burrow.floors.iter().any(|floor| floor.contains(at));
    let steps = (1..=FURTHEST).find(|i| !is_floor(door.middle + out * *i as f32 * STEP))?;
    let half = steps as f32 * STEP * 0.5;
    Some(Slat { middle: door.middle + out * half, half: Vec2::new(door.half.x, half), ..*door })
}

/// How high the posts of a door are. They are a bit higher than what covers the streets, or nobody would see the top. The
/// frame of heavy ones goes all around the disk.
fn frame_height(door: &Door, style: DoorStyle) -> f32 {
    let usual = TOP - STREETS + 0.1;
    match door.leaf() {
        Some(leaf) if style == DoorStyle::Heavy => usual.max(SILL + leaf.half.x * 2.0 + BEAM),
        _ => usual,
    }
}

/// Could someone see a door from here, if they looked there? They see all of it or nothing, so that both of
/// its lights always show. It ends what they see, so this is about places in front of it.
fn is_in_sight(space: &Space, door: &StreetDoor, eye: Vec3) -> bool {
    /// Further than any door sticks out while it is shut.
    const IN_FRONT: f32 = 0.42;
    let Slat { middle, along, half } = door.shape;
    let out = along.perp();
    let side = if (eye.truncate() - middle).dot(out) < 0.0 { -out } else { out };
    [0.0, -0.3, 0.3, -0.6, 0.6].iter().any(|off| {
        let at = middle + along * half.x * off + side * IN_FRONT;
        let line = Line::Sight(Cover::Low);
        space.is_clear(eye, at.extend(LIGHT_HEIGHT), line)
    })
}

impl Scene {
    /// Floors dug into something solid, with their walls.
    pub fn add_streets(
        &mut self,
        structure: &Structure,
        viewer: Viewer,
        surfaces: &StreetSurfaces,
    ) {
        let Some(burrow) = &structure.layout.burrow else { return };
        surfaces.add(structure, viewer, &mut self.street_cubes, &mut self.solid_cubes);
        // Everyone has to see what is solid. The rest of it is among the decorations.
        let eye = viewer.eye.truncate();
        let near = burrow.furniture.iter().filter(|piece| piece.shape.distance(eye) < NEAR);
        let seed = structure.layout.seed;
        for part in near.flat_map(|piece| street_furniture::parts(seed, piece, true)) {
            let meshes = if part.round { &mut self.cylinders } else { &mut self.solid_cubes };
            meshes.push(part.shape);
        }
    }

    /// Doors with their posts. What they look like is up to their style.
    pub fn add_street_doors(&mut self, world: &World, on: Entity, in_sight: &DoorsInSight) {
        for (entity, (door, place)) in (&world.entities.doors, &world.entities.places).join() {
            if let DoorKind::Street(street_door) = door.kind
                && place.on == on
                && let Some(wear) = in_sight.0.get(&entity)
            {
                let firsts = [&self.street_cubes, &self.street_cylinders, &self.street_wedges];
                let firsts = firsts.map(Vec::len);
                self.add_street_door(door, &street_door);
                let cubes = self.street_cubes[firsts[0]..].iter_mut();
                let parts = cubes.chain(&mut self.street_cylinders[firsts[1]..]);
                let parts = parts.chain(&mut self.street_wedges[firsts[2]..]);
                parts.for_each(|part| part.wear = *wear);
            }
        }
    }

    fn add_door_box(&mut self, shape: Slat, [from, to]: [f32; 2], color: Vec3, finish: Finish) {
        let (at, size) = (shape.middle.extend(from), (shape.half * 2.0).extend(to - from));
        let yaw = shape.along.to_angle();
        let part = instance(at, size, yaw, color, Layer::StreetDoor);
        self.street_cubes.push(finish.on(part));
    }

    fn add_street_door(&mut self, door: &Door, street_door: &StreetDoor) {
        let StreetDoor { shape, style } = street_door;
        // Higher than what covers the streets, or nobody would see the top.
        let height = TOP - STREETS + 0.02;
        // At once, so that whoever uses it sees that it works.
        let lit = if door.opening { OPEN } else { SHUT };
        for post in street_door.posts() {
            let top = frame_height(door, *style);
            self.add_door_box(post, [0.0, top], FRAME, Finish::Rough);
            let light = Slat { half: post.half * Vec2::new(0.5, 0.6), ..post };
            self.add_door_box(light, [top, top + 0.04], lit, Finish::Plain);
        }
        let threshold = (shape.half * Vec2::new(2.0, 3.6)).extend(0.02);
        let (at, yaw) = (shape.middle.extend(0.0), shape.along.to_angle());
        self.solid_cubes.push(instance(at, threshold, yaw, FRAME * 0.6, Layer::Platform));
        match style {
            DoorStyle::Light => self.add_panels(door, height),
            DoorStyle::Split => self.add_halves(door, shape, height, lit),
            DoorStyle::Heavy => self.add_disk(door, shape, lit),
        }
    }

    /// Two thin panels with a window each.
    fn add_panels(&mut self, door: &Door, height: f32) {
        const PANEL: Vec3 = vec3(0.37, 0.415, 0.43);
        const WINDOW: Vec3 = vec3(0.1, 0.17, 0.2);
        for panel in door.solid() {
            self.add_door_box(panel, [0.0, height], PANEL, Finish::Chipped);
            let window = panel.half * Vec2::new(0.6, 1.0) + Vec2::new(0.0, 0.008);
            self.add_door_box(Slat { half: window, ..panel }, [0.62, 1.12], WINDOW, Finish::Window);
        }
    }

    /// Two halves with a lock across the gap between them. It turns first, and then goes along with one of them.
    fn add_halves(&mut self, door: &Door, shape: &Slat, height: f32, lit: Vec3) {
        const LOCK: Vec3 = vec3(0.5, 0.12, 0.06);
        const HALF: Vec3 = vec3(0.37, 0.25, 0.115);
        for half in door.solid() {
            self.add_door_box(half, [0.0, LOW - LOCK.z], HALF, Finish::Chipped);
            self.add_door_box(half, [LOW, height], HALF, Finish::Chipped);
        }
        let turn = shape.along.to_angle() + door.unlocked() * FRAC_PI_2;
        let pos = shape.middle + shape.along * shape.half.x * door.apart();
        if door.apart() < 0.9 {
            for z in [LOW - LOCK.z, height] {
                let lock = instance(pos.extend(z), LOCK, turn, lit, Layer::StreetDoor);
                self.street_cubes.push(lock);
            }
        }
    }

    /// Like in the bulkhead of a ship. Bars hold it behind the posts until it has turned. It hangs on an
    /// arm on each side, which don't turn with it.
    fn add_disk(&mut self, door: &Door, shape: &Slat, lit: Vec3) {
        const DISK: Vec3 = vec3(0.2, 0.25, 0.22);
        const BAR: Vec3 = vec3(0.55, 0.55, 0.52);
        const ARM: Vec3 = vec3(0.24, 0.25, 0.28);
        /// Of the plates in the corners, out of the door. Its bars go into them a bit.
        const PLATES: [f32; 2] = [-0.19, 0.05];
        let Some(leaf) = door.leaf() else { return };
        // Where the posts end, it starts.
        let [width, thick] = (leaf.half * 2.0).to_array();
        // What is above and below the hole that it closes.
        let sill = Slat { half: Vec2::new(shape.half.x, POST_DEPTH - 0.02), ..*shape };
        self.add_door_box(sill, [0.0, SILL], FRAME, Finish::Rough);
        let beam = Slat { half: Vec2::new(shape.half.x, POST_DEPTH + BEAM_OUT), ..*shape };
        let top = frame_height(door, DoorStyle::Heavy) - 0.03;
        self.add_door_box(beam, [SILL + width - 0.03, top], FRAME * 0.92, Finish::Rough);

        // It is round, so there are plates in all corners, which reach a bit further than its edge.
        const OVERLAP: f32 = 0.05;
        let leg = (width * 0.5 * (SQRT_2 - 1.0) + OVERLAP) * SQRT_2;
        let out = shape.along.perp().extend(0.0);
        for side in [-1.0, 1.0] {
            for up in [-1.0, 1.0] {
                let (inwards, to_middle) = ((shape.along * -side).extend(0.0), Vec3::Z * -up);
                let corner = shape.middle + shape.along * side * width * 0.5;
                let at = corner.extend(SILL + width * (0.5 + up * 0.5))
                    + out * (PLATES[0] + PLATES[1]) * 0.5;
                let size = vec3(leg, leg, (PLATES[1] - PLATES[0]) * 0.5);
                let plate = instance(at, size, 0.0, FRAME * 0.85, Layer::StreetDoor);
                let plate = Finish::Rough.on(plate);
                // Wedges are open at the bottom, so there is one for each side.
                for (x, y) in [(inwards, to_middle), (to_middle, inwards)] {
                    let turned = Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y)));
                    self.street_wedges.push(Instance { rotation: turned.to_array(), ..plate });
                }
            }
        }

        // Along the door, out of it and up.
        let swung = Quat::from_rotation_z(leaf.along.to_angle());
        let turned = swung * Quat::from_rotation_y(door.unlocked() * FRAC_PI_2);
        let middle = leaf.middle.extend(SILL + width * 0.5);
        // What the arms turn around. As deep as they are apart, so that both reach it.
        let hinge = (leaf.middle - leaf.along * width * 0.5).extend(middle.z);
        let knuckle = vec3(0.1, thick + 0.22, 0.34);
        let part = tumbling(hinge, knuckle, swung, ARM, Layer::StreetDoor);
        self.street_cubes.push(Finish::Rough.on(part));
        for side in [-1.0, 1.0] {
            // Cylinders are open at the bottom, so there is one for each side.
            let facing = swung * Quat::from_rotation_x(-FRAC_PI_2 * side);
            let out = swung * Vec3::Y * side;
            let mut round = |size: f32, from: f32, to: f32, color: Vec3, finish: Finish| {
                let size = vec3(size, size, to - from);
                let at = middle + out * (from + to) * 0.5;
                let part = tumbling(at, size, facing, color, Layer::StreetDoor);
                self.street_cylinders.push(finish.on(part));
            };
            round(width, 0.0, thick * 0.5, DISK, Finish::Turned);
            let face = thick * 0.5;
            round(width * 0.78, face, face + 0.025, DISK * 1.35, Finish::Turned);
            round(0.24, face, face + 0.11, ARM, Finish::Brushed);
            round(0.14, face, face + 0.14, lit, Finish::Plain);
            let bar = vec3(width + 0.14, 0.05, 0.12);
            let at = middle + out * (face + 0.035);
            let part = tumbling(at, bar, turned, BAR, Layer::StreetDoor);
            self.street_cubes.push(Finish::Brushed.on(part));
            let to_hinge = swung * Vec3::NEG_X * width * 0.25;
            let arm = vec3(width * 0.5, 0.05, 0.16);
            let at = middle + out * (face + 0.085) + to_hinge;
            let part = tumbling(at, arm, swung, ARM, Layer::StreetDoor);
            self.street_cubes.push(Finish::Rough.on(part));
        }
    }

    /// `walls` is how much of the tall walls is there, from 0 to 1.
    pub fn add_void_edges(&mut self, look: &PassageLook, base: &Frame, eye: Vec3, walls: f32) {
        let eye = base.to_world(eye).truncate();
        /// Like everything solid, see `add_obstacles`.
        const COLOR: Vec3 = vec3(0.36, 0.38, 0.40);
        const THICK: f32 = 0.1;
        let faces = |angle: f32| Vec2::from_angle(angle - base.heading).to_angle() + ANGLE;
        for wall in look.walls.iter().filter(|_| walls > 0.0) {
            let [from, to] = wall.ends;
            let middle = from.midpoint(to);
            if middle.distance(eye) > VIEW_DISTANCE {
                continue;
            }
            let at = base.to_local((middle - wall.out * THICK * 0.5).extend(TOP));
            let size = vec3(from.distance(to), THICK, WALLS);
            // Its +Y is towards the void.
            let yaw = wall.out.to_angle() - FRAC_PI_2 - base.heading;
            let mut shape = instance(at, size, yaw, COLOR, Layer::VoidWall);
            shape.torn[2] = faces(wall.faces);
            shape.opacity = walls;
            self.solid_cubes.push(shape);
        }
        let to_scene = base.rotation().inverse();
        for lamp in look.lamps.iter().filter(|_| walls > 0.0) {
            if lamp.at.distance(eye) > VIEW_DISTANCE {
                continue;
            }
            self.solid_cubes.extend(lamp.parts().into_iter().map(|mut part| {
                part.pos = base.to_local(part.pos);
                part.rotation = (to_scene * Quat::from_array(part.rotation)).to_array();
                part.torn[2] = faces(lamp.faces);
                part.opacity = walls;
                part
            }));
        }
        self.lamps.extend(look.lamps.iter().map(|lamp| Light {
            pos: base.to_local(lamp.light()),
            range: LAMP_RANGE,
            color: LAMP_COLOR * LAMP_POWER,
            turn: LAMP_BOUNCE,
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

    /// All that is uncovered for someone with their eyes here.
    fn uncovered_from(world: &World, eye: Vec3) -> Vec<Uncovered> {
        let entities = &world.entities;
        let networks = entities.structures.iter().filter(|(_, s)| s.tunnels.is_some());
        let found = networks.flat_map(|(on, _)| {
            let frame = &entities.frames[on];
            let eye = frame.to_local(eye);
            let viewer =
                Viewer { deck: 0, floor_z: eye.z - EYE_HEIGHT, eye, camera: eye, yaw: 0.0 };
            let mut doors = DoorsInSight::default();
            doors.update(world, on, viewer, 1.0);
            doors.uncovered(world, on, viewer, frame)
        });
        found.collect()
    }

    #[test]
    fn heavy_doors_are_uncovered_for_those_on_ships() {
        let mut world = World::demo(2);
        world.change_biome(Biome::MaintenanceAccess);
        // Above the roof of the ship.
        let found = uncovered_from(&world, vec3(0.0, 0.0, 4.5));
        let (floors, doors): (Vec<&Uncovered>, Vec<&Uncovered>) =
            found.iter().partition(|one| one.height < 0.1);
        assert!(!doors.is_empty() && floors.len() == doors.len(), "{found:?}");
        for (floor, door) in floors.iter().zip(&doors) {
            assert!(floor.shape.distance(door.shape.middle) < 0.1);
        }
    }

    #[test]
    fn lamps_are_over_the_void_and_only_made_for_this_biome() {
        let mut world = World::demo(1);
        let mut look = None;
        PassageLook::update(&mut look, &world);
        assert!(look.is_none());
        world.change_biome(Biome::MaintenanceAccess);
        PassageLook::update(&mut look, &world);
        let found = look.as_ref().unwrap();
        assert!(found.lamps.len() > 10);
        assert!(found.walls.len() > 100);
        for wall in &found.walls {
            let middle = wall.ends[0].midpoint(wall.ends[1]);
            let is_solid = |at| world.entities.obstacles.values().any(|o| o.shape.contains(at));
            assert!(!is_solid(middle + wall.out * 0.5), "{middle} {}", wall.out);
            let turned = wall.out.angle_to(Vec2::from_angle(wall.faces)).abs();
            assert!(turned < 1.3, "{middle}: {turned}");
        }
        for (i, lamp) in found.lamps.iter().enumerate() {
            let at = lamp.light();
            let mut solid = world.entities.obstacles.values();
            assert!(solid.all(|o| !o.shape.contains(at.truncate())), "{at}");
            let mut others = found.lamps[..i].iter();
            assert!(others.all(|other| other.at.distance(lamp.at) > LAMPS_APART), "{at}");
        }
        world.change_biome(Biome::Towers);
        PassageLook::update(&mut look, &world);
        assert!(look.is_none());
    }

    #[test]
    fn doors_fade_when_they_get_out_of_sight() {
        let mut world = World::demo(2);
        world.change_biome(Biome::MaintenanceAccess);
        let on = world.surfaces().nth(1).unwrap();
        let doors = (&world.entities.doors, &world.entities.places).join();
        let (door, shape) = doors
            .filter(|(_, (_, place))| place.on == on)
            .find_map(|(entity, (door, _))| match door.kind {
                DoorKind::Street(door) => Some((entity, door.shape)),
                DoorKind::Hatch(_) | DoorKind::Automatic(_) => None,
            })
            .unwrap();
        let viewer = |eye: Vec2| {
            let eye = eye.extend(0.7);
            Viewer { deck: 0, floor_z: 0.0, eye, camera: eye + Vec3::Z, yaw: 0.0 }
        };
        // In front of it, and in something solid, from where nothing is seen.
        let near = viewer(shape.middle + shape.along.perp());
        let hidden = viewer(shape.middle + shape.along * 3.0);
        let mut seen = DoorsInSight::default();
        seen.update(&world, on, near, 0.0);
        assert_eq!(seen.0[&door], 1.0, "there at once");
        seen.update(&world, on, hidden, DoorsInSight::TIME * 0.5);
        assert!((seen.0[&door] - 0.5).abs() < 1e-3, "{}", seen.0[&door]);
        seen.update(&world, on, hidden, 1.0);
        assert_eq!(seen.0[&door], 0.0);
        seen.update(&world, on, viewer(shape.middle + NEAR * 3.0), 0.0);
        assert!(seen.0.is_empty());
    }

    #[test]
    fn doors_are_seen_from_both_sides_but_not_from_behind_walls_and_other_doors() {
        let mut world = World::demo(2);
        world.change_biome(Biome::MaintenanceAccess);
        let map = Passages::new(world.sector());
        let (mut rooms, mut all) = (0, 0);
        for on in world.surfaces().skip(1) {
            let frame = &world.entities.frames[on];
            let space = world.space(frame);
            let doors = (&world.entities.doors, &world.entities.places).join();
            let doors: Vec<StreetDoor> = doors
                .filter(|(_, (_, place))| place.on == on)
                .filter_map(|(_, (door, _))| match door.kind {
                    DoorKind::Street(door) => Some(door),
                    DoorKind::Hatch(_) | DoorKind::Automatic(_) => None,
                })
                .collect();
            all += doors.len();
            for door in &doors {
                let seen = [-1.0, 1.0].map(|side| {
                    let eye = door.shape.middle + door.shape.along.perp() * side;
                    let eye = eye.extend(LIGHT_HEIGHT);
                    assert!(is_in_sight(&space, door, eye), "{door:?} from {side}");
                    doors.iter().filter(|other| is_in_sight(&space, other, eye)).count()
                });
                let middle = frame.to_world(door.shape.middle.extend(0.0)).truncate();
                if map.rooms.iter().any(|room| room.door.ends[1].distance(middle) < 0.5) {
                    // They are shut, so from inside of the room there is no other.
                    rooms += 1;
                    assert_eq!(seen[0].min(seen[1]), 1, "{door:?}: {seen:?}");
                }
            }
        }
        assert!(rooms > 30 && all > 100, "{rooms} of {all}");
    }
}
