//! Turns world state into boxes and cylinders to draw. Everything is in the space of a `Frame`,
//! as `Scene::within` says. Outside of that, it is the one of whatever the local player stands on, but
//! with the heights of the megastructure.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec2, Vec3, Vec3Swizzles, vec3};
use sim::{
    Biome, BlockKind, DECK_HEIGHT, Door, Entity, Frame, Hatch, Item, Join, Layout, NavMesh,
    NavPoint, PlayerId, Rect, Rng, Stairs, World, megastructure,
};

use crate::displays;

/// What happens to an instance when the player can't see it. Values match `scene.wgsl`.
#[derive(Clone, Copy, PartialEq)]
pub enum Layer {
    /// Drawn dimmed, as if remembered.
    Ship = 0,
    /// Hidden.
    Creature = 1,
    /// Drawn as `Unseen` says.
    Outside = 2,
    /// Always fully drawn.
    Always = 3,
    /// A deck the player isn't on, so it is always dimmed.
    OtherDeck = 4,
    /// Hidden like `Creature`, but gives off its own light.
    Glow = 5,
    /// Like `Outside`, but gives off its own light.
    OutsideGlow = 6,
    /// Like `Outside`, but with a concrete surface.
    Ground = 7,
    /// Like `Outside`, but it moves, so it is hidden instead of dimmed.
    Drifting = 8,
    /// Like `Outside`, but with the surface of the megastructure's outer wall.
    Wall = 9,
    /// Always fully drawn, in the same light everywhere, for looking at materials.
    Sample = 10,
    /// Like `Outside`, but for walking on: lit by lamp posts, and seen like the ship from up close.
    Platform = 11,
}

/// What a surface is made of. The shader draws them: values match `materials.wgsl`.
#[derive(Clone, Copy, PartialEq)]
pub enum Material {
    /// Just a colour.
    Plain = 0,
    /// Painted plates. Uses the colour of the instance and how worn it is.
    WornMetal = 1,
    /// Some of the paint, in the colour of the instance, is left.
    Rust = 2,
    Steel = 3,
    Verdigris = 4,
    Brass = 5,
    Bone = 6,
    Flesh = 7,
    Chitin = 8,
    StainedGlass = 9,
    Wax = 10,
    Ember = 11,
    // In `walls.wgsl`.
    Concrete = 12,
    GlassBlocks = 13,
    Planks = 14,
    Graffiti = 15,
    Moss = 16,
    Rug = 17,
    Mosaic = 18,
    TreadPlate = 19,
    ScrapedPaint = 20,
    PeelingPlaster = 21,
    Mould = 22,
    CrackedPaint = 23,
    StationTiles = 24,
    RustSheet = 25,
    MetalStrips = 26,
    PinkPlaster = 27,
}

/// The ones on show in debug mode, in rows of `PER_ROW`.
const SAMPLES: [(Material, &str); 27] = [
    (Material::GlassBlocks, "GLASS BLOCKS"),
    (Material::Planks, "PLANKS"),
    (Material::Concrete, "CONCRETE"),
    (Material::Graffiti, "GRAFFITI"),
    (Material::Moss, "MOSS"),
    (Material::Rug, "RUG"),
    (Material::Mosaic, "MOSAIC"),
    (Material::TreadPlate, "TREAD PLATE"),
    (Material::ScrapedPaint, "SCRAPED PAINT"),
    (Material::PeelingPlaster, "PLASTER"),
    (Material::Mould, "MOULD"),
    (Material::CrackedPaint, "CRACKED PAINT"),
    (Material::StationTiles, "TILES"),
    (Material::RustSheet, "RUST SHEET"),
    (Material::MetalStrips, "METAL STRIPS"),
    (Material::PinkPlaster, "PINK PLASTER"),
    (Material::WornMetal, "WORN METAL"),
    (Material::Rust, "RUST"),
    (Material::Steel, "STEEL"),
    (Material::Verdigris, "VERDIGRIS"),
    (Material::Brass, "BRASS"),
    (Material::Bone, "BONE"),
    (Material::Flesh, "FLESH"),
    (Material::Chitin, "CHITIN"),
    (Material::StainedGlass, "STAINED GLASS"),
    (Material::Wax, "WAX"),
    (Material::Ember, "EMBER"),
];

/// Colours that belong to a biome.
pub struct Palette {
    /// For `Unseen::Flat`. Measured: the average colour of the outside with everything visible.
    pub unseen: Vec3,
    /// For `Unseen::Dimmed`: what a white surface looks like out of sight.
    pub remembered: Vec3,
}

pub fn palette(biome: Biome) -> Palette {
    match biome {
        Biome::Towers => {
            Palette { unseen: vec3(0.206, 0.153, 0.166), remembered: vec3(0.62, 0.58, 0.66) }
        }
        Biome::Concrete => {
            Palette { unseen: vec3(0.525, 0.513, 0.489), remembered: vec3(0.50, 0.53, 0.60) }
        }
        Biome::Space => {
            Palette { unseen: vec3(0.449, 0.417, 0.375), remembered: vec3(0.50, 0.53, 0.60) }
        }
    }
}

/// Something that lights up what is around it.
#[derive(Clone, Copy)]
pub struct Light {
    pub pos: Vec3,
    /// Nothing further away than this is lit.
    pub range: f32,
    pub color: Vec3,
    /// How much the frame that it belongs to is turned. Only matters if it has a light map.
    pub turn: f32,
}

/// Must match `common.wgsl`.
pub const MAX_LIGHTS: usize = 16;
/// Things with a `Frame` of their own that can be drawn at once, plus one. Must match `common.wgsl`.
pub const MAX_FRAMES: usize = 8;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Instance {
    /// Centre of the bottom face.
    pub pos: Vec3,
    pub layer: f32,
    pub size: Vec3,
    /// Below 1 dissolves the instance.
    pub opacity: f32,
    /// Quaternion, around `pos`.
    pub rotation: [f32; 4],
    pub color: Vec3,
    /// A `Material`.
    pub material: f32,
    /// 0..1, for the materials that use it.
    pub wear: f32,
    /// See `Scene::within`.
    pub frame: f32,
}

#[derive(Default)]
pub struct Scene {
    /// Drawn first.
    pub solid_cubes: Vec<Instance>,
    /// Drawn after everything solid, because creatures fade at the edge of vision.
    pub cubes: Vec<Instance>,
    pub cylinders: Vec<Instance>,
    pub spheres: Vec<Instance>,
    /// On the megastructure.
    pub lamps: Vec<Light>,
    /// On the ship's ceilings, in the same order as `vision::light_maps`.
    pub ceiling_lights: Vec<Light>,
}

/// Eyes, guns and the mouse cursor all work at this height above the floor.
pub const EYE_HEIGHT: f32 = 0.7;
/// Just under the deck above.
pub const CEILING_LIGHT_HEIGHT: f32 = 2.15;
const FLOOR_DEPTH: f32 = 0.25;
const WALL_HEIGHT: f32 = 1.3;
const WALL_COLOR: Vec3 = vec3(0.42, 0.45, 0.5);
const WALL_WEAR: f32 = 0.65;
/// Of ceiling lights and lamp posts.
pub const LAMP_COLOR: Vec3 = vec3(1.0, 0.88, 0.7);
/// Columns end far above anything the camera can see.
const COLUMN_TOP: f32 = 120.0;
/// How far away towers are drawn. Fog hides the edge.
pub const VIEW_DISTANCE: f32 = 520.0;

pub fn instance(pos: Vec3, size: Vec3, yaw: f32, color: Vec3, layer: Layer) -> Instance {
    Instance {
        pos,
        layer: layer as u8 as f32,
        size,
        opacity: 1.0,
        rotation: Quat::from_rotation_z(yaw).to_array(),
        color,
        material: Material::Plain as u8 as f32,
        wear: 0.0,
        frame: 0.0,
    }
}

/// Like `instance`, but turned in any direction around its `center`.
fn tumbling(center: Vec3, size: Vec3, rotation: Quat, color: Vec3, layer: Layer) -> Instance {
    let bottom = center - rotation * Vec3::Z * (size.z * 0.5);
    Instance { rotation: rotation.to_array(), ..instance(bottom, size, 0.0, color, layer) }
}

fn on_deck(rect: Rect, z: f32, height: f32, color: Vec3, layer: Layer) -> Instance {
    instance(rect.center().extend(z), rect.size().extend(height), 0.0, color, layer)
}

fn worn(wear: f32, instance: Instance) -> Instance {
    let material = if wear > 0.0 { Material::WornMetal } else { Material::Plain };
    Instance { material: material as u8 as f32, wear, ..instance }
}

/// Where the local player is looking from, compared to something with decks.
#[derive(Clone, Copy)]
pub struct Viewer {
    /// The one at their height, even if they aren't on it.
    pub deck: usize,
    /// Height of the floor they stand on, which is between decks when on stairs.
    pub floor_z: f32,
}

impl Viewer {
    /// 0..1. Decks above dissolve as the viewer goes down the stairs.
    fn deck_opacity(&self, deck: usize) -> f32 {
        let decks_below = (Layout::deck_z(deck) - self.floor_z) / DECK_HEIGHT;
        let t = ((decks_below - 0.25) / 0.4).clamp(0.0, 1.0);
        1.0 - t * t * (3.0 - 2.0 * t)
    }
}

/// The parts of `rect` left after cutting `hole` out of it.
fn cut_out(rect: Rect, hole: Rect) -> Vec<Rect> {
    let hole = Rect { min: hole.min.max(rect.min), max: hole.max.min(rect.max) };
    if hole.size().cmple(Vec2::ZERO).any() {
        return vec![rect];
    }
    let pieces = [
        Rect { min: rect.min, max: Vec2::new(rect.max.x, hole.min.y) },
        Rect { min: Vec2::new(rect.min.x, hole.max.y), max: rect.max },
        Rect { min: Vec2::new(rect.min.x, hole.min.y), max: Vec2::new(hole.min.x, hole.max.y) },
        Rect { min: Vec2::new(hole.max.x, hole.min.y), max: Vec2::new(rect.max.x, hole.max.y) },
    ];
    pieces.into_iter().filter(|r| r.size().cmpgt(Vec2::ZERO).all()).collect()
}

impl Scene {
    /// Everything that `add` adds is placed in one of the frames of the `Picture`, and moves with it.
    pub fn within(&mut self, frame: usize, add: impl FnOnce(&mut Self)) {
        let first = self.instances().map(|instances| instances.len());
        add(self);
        for (instances, first) in self.instances().into_iter().zip(first) {
            instances[first..].iter_mut().for_each(|instance| instance.frame = frame as f32);
        }
    }

    fn instances(&mut self) -> [&mut Vec<Instance>; 4] {
        [&mut self.solid_cubes, &mut self.cubes, &mut self.cylinders, &mut self.spheres]
    }

    /// In the ship's own frame.
    pub fn add_ship(&mut self, world: &World, ship: Entity, viewer: Viewer) {
        let layout = &world.entities.structures[ship].layout;
        for deck in 0..layout.decks.len() {
            let opacity = viewer.deck_opacity(deck);
            if opacity > 0.0 {
                let first = self.solid_cubes.len();
                self.add_deck(world, ship, deck, viewer);
                self.solid_cubes[first..].iter_mut().for_each(|i| i.opacity = opacity);
            }
        }
        for stairs in &layout.stairs {
            self.add_stairs(stairs, viewer);
        }
    }

    /// A surface outside, in its own frame.
    pub fn add_platform(&mut self, layout: &Layout) {
        const DEPTH: f32 = 1.0;
        let layer = Layer::Platform;
        let color = vec3(0.34, 0.33, 0.32);
        self.solid_cubes.push(worn(0.8, on_deck(layout.hull, -DEPTH, DEPTH, color, layer)));
        for (index, deck) in layout.decks.iter().enumerate() {
            let z = Layout::deck_z(index);
            for block in &deck.blocks {
                let (height, color, wear) = look(block.kind);
                self.solid_cubes.push(worn(wear, on_deck(block.rect, z, height, color, layer)));
            }
            for light in &deck.lights {
                let post = vec3(0.14, 0.14, CEILING_LIGHT_HEIGHT);
                let color = vec3(0.2, 0.2, 0.22);
                self.cylinders.push(instance(light.extend(z), post, 0.0, color, layer));
                let lamp = vec3(0.4, 0.4, 0.12);
                let pos = light.extend(z + CEILING_LIGHT_HEIGHT);
                self.cylinders.push(instance(pos, lamp, 0.0, LAMP_COLOR, Layer::OutsideGlow));
            }
        }
    }

    /// It is hinged at the bottom, and folds outwards.
    fn add_hatch(&mut self, door: &Door, z: f32, layer: Layer) {
        const THICKNESS: f32 = 0.12;
        let Hatch { rect, outwards } = door.hatch;
        let open = door.open * door.open * (3.0 - 2.0 * door.open);
        let ramp = door.hatch.ramp();
        // From the inside of the wall, so that there is no gap to step over.
        let full_length = ((ramp.size() + rect.size()) * outwards.abs()).element_sum();
        let length = WALL_HEIGHT + (full_length - WALL_HEIGHT) * open;
        let width = (rect.size() * outwards.perp().abs()).element_sum();
        let hinge = rect.center() - outwards * rect.size() * 0.5 * (2.0 * open - 1.0);
        let (sin, cos) = (open * FRAC_PI_2).sin_cos();
        let up = (outwards * sin).extend(cos);
        // Its own up direction points along the panel.
        let rotation = Quat::from_axis_angle(outwards.perp().extend(0.0), open * FRAC_PI_2)
            * Quat::from_rotation_z(outwards.to_angle());
        let size = vec3(THICKNESS, width, length);
        let inwards = (rotation * Vec3::X) * -THICKNESS * 0.5;
        let middle = hinge.extend(z) + up * length * 0.5 + inwards.with_z(-THICKNESS * 0.45 * sin);
        let color = vec3(0.62, 0.42, 0.14);
        self.solid_cubes.push(worn(0.5, tumbling(middle, size, rotation, color, layer)));
    }

    fn add_deck(&mut self, world: &World, ship: Entity, index: usize, viewer: Viewer) {
        let layout = &world.entities.structures[ship].layout;
        let deck = &layout.decks[index];
        let z = Layout::deck_z(index);
        let layer = if index == viewer.deck { Layer::Ship } else { Layer::OtherDeck };

        let mut floor = vec![layout.hull];
        for stairs in layout.stairs.iter().filter(|s| s.upper_deck == index) {
            floor = floor.into_iter().flat_map(|r| cut_out(r, stairs.rect)).collect();
        }
        for rect in floor {
            let color = vec3(0.23, 0.24, 0.27);
            let floor = on_deck(rect, z - FLOOR_DEPTH, FLOOR_DEPTH, color, layer);
            self.solid_cubes.push(worn(0.6, floor));
        }

        for block in &deck.blocks {
            let (mut height, color, wear) = look(block.kind);
            // Seen from above, a deck is closed off by the ceiling its walls reach up to.
            if index > viewer.deck && matches!(block.kind, BlockKind::Wall | BlockKind::Window) {
                height = DECK_HEIGHT - FLOOR_DEPTH;
            }
            self.solid_cubes.push(worn(wear, on_deck(block.rect, z, height, color, layer)));
            // The hull sticks out past the floor, so it needs something to join it to the deck below.
            let from_middle = (block.rect.center() - layout.hull.center()).abs();
            if (from_middle - layout.hull.size() * 0.5).abs().min_element() < 0.01 {
                let below = z - FLOOR_DEPTH;
                let skirt = on_deck(block.rect, below, FLOOR_DEPTH, WALL_COLOR, layer);
                self.solid_cubes.push(worn(WALL_WEAR, skirt));
            }
        }
        let entities = &world.entities;
        for (_, (door, place)) in (&entities.doors, &entities.places).join() {
            if place.on == ship && place.deck == index {
                self.add_hatch(door, z, layer);
            }
        }
        for (_, (station, place)) in (&entities.stations, &entities.places).join() {
            if place.on != ship || place.deck != index {
                continue;
            }
            let in_use = station.user.is_some();
            let color = if in_use { vec3(0.2, 0.9, 0.3) } else { vec3(0.9, 0.7, 0.1) };
            let pad = Rect::new(place.pos - 0.35, place.pos + 0.35);
            self.solid_cubes.push(on_deck(pad, z, 0.04, color, layer));
            if index == viewer.deck {
                self.add_station_label(station.kind, place.pos, z);
            }
        }
        for display in &deck.displays {
            self.solid_cubes
                .push(Instance { layer: layer as u8 as f32, ..displays::background(display, z) });
            if index == viewer.deck {
                self.add_display_contents(world, ship, display, z);
            }
        }
    }

    fn add_stairs(&mut self, stairs: &Stairs, viewer: Viewer) {
        // Nothing to see of stairs that are entirely above.
        if stairs.upper_deck + 1 < viewer.deck {
            return;
        }
        let connected = [stairs.upper_deck, stairs.upper_deck + 1].contains(&viewer.deck);
        let layer = if connected { Layer::Ship } else { Layer::OtherDeck };
        const STEPS: usize = 10;
        // Full width across, one step long.
        let size = stairs.rect.size() * (1.0 - stairs.down.abs() * (1.0 - 1.0 / STEPS as f32));
        for i in 0..STEPS {
            let progress = (i as f32 + 0.5) / STEPS as f32;
            let offset = stairs.down * stairs.rect.size() * (progress - 0.5);
            let center = stairs.rect.center() + offset;
            let top = Layout::deck_z(stairs.upper_deck) - progress * DECK_HEIGHT;
            let tread = Rect::new(center - size * 0.5, center + size * 0.5);
            let color = vec3(0.5, 0.45, 0.32);
            self.solid_cubes.push(worn(0.45, on_deck(tread, top - 0.12, 0.12, color, layer)));
        }
    }

    /// `base` is the space of the scene.
    pub fn add_outside(&mut self, world: &World, base: &Frame, camera: Vec3) {
        if world.biome == Biome::Concrete {
            // The shader draws all the detail, and works out the shadows of the ceiling.
            let size = vec3(5000.0, 5000.0, 1.0);
            let pos = Vec3::Z * (megastructure::GROUND_Z - size.z);
            self.solid_cubes.push(instance(pos, size, 0.0, Vec3::splat(0.66), Layer::Ground));
            return;
        }
        if let Some(wall) = world.biome.wall() {
            self.add_wall(world, base, wall, camera);
            return;
        }
        for tower in megastructure::towers_near(world.seed, base.pos, VIEW_DISTANCE) {
            let bottom = base.to_local(tower.top - Vec3::Z * tower.size.z);
            let color = vec3(0.30, 0.33, 0.40).lerp(vec3(0.50, 0.38, 0.30), tower.shade);
            let mut add = |pos, size, color, layer| {
                self.solid_cubes.push(instance(pos, size, -base.heading, color, layer));
            };
            add(bottom, tower.size, color, Layer::Outside);
            // Something on the roof gives a sense of scale and speed.
            let roof = bottom + Vec3::Z * tower.size.z;
            let housing = tower.size * vec3(0.3, 0.3, 0.0);
            add(roof, housing + Vec3::Z * 3.0, color * 0.8, Layer::Outside);
            let Some(lamp) = tower.lamp else { continue };
            let glow = match lamp {
                0.0..0.6 => vec3(1.0, 0.62, 0.25),
                0.6..0.85 => vec3(0.45, 0.75, 1.0),
                _ => vec3(1.0, 0.2, 0.12),
            };
            // Strips of light all the way round, further apart as they go down.
            for depth in [8.0, 26.0, 62.0] {
                let size = tower.size.with_z(0.0) + vec3(0.5, 0.5, 0.6);
                add(roof - Vec3::Z * depth, size, glow, Layer::OutsideGlow);
            }
            // One big lamp on a wall, below the roof.
            let mut rng = Rng((lamp * 1e6) as u64);
            let side = [Vec3::X, Vec3::Y, Vec3::NEG_X, Vec3::NEG_Y][(rng.unit() * 4.0) as usize];
            let depth = rng.range(12.0, 22.0);
            let along = side.yxz().abs();
            let wall = side * tower.size * 0.5 - Vec3::Z * depth;
            let on_wall = |out: f32| roof + base.rotation().inverse() * (wall + side * out);
            let size = along * tower.size * 0.4 + side.abs() * 1.6 + Vec3::Z * 3.0;
            add(on_wall(0.8), size, glow * 1.4, Layer::OutsideGlow);
            let pos = on_wall(7.0) + Vec3::Z * 1.5;
            self.lamps.push(Light { pos, range: 75.0, color: glow, turn: 0.0 });
        }
    }

    /// The outside of the megastructure. The shader draws the detail on it.
    fn add_wall(&mut self, world: &World, base: &Frame, wall: f32, camera: Vec3) {
        const STRIP: f32 = 14.0;
        const THICKNESS: f32 = 600.0;
        // When the camera would be inside the wall, cut it off below the ship to look over it.
        let camera_x = base.to_world(camera).x;
        let in_front = ((wall - camera_x) / 25.0).clamp(0.0, 1.0);
        let top = -4.0 + 600.0 * in_front * in_front;
        let mut add = |y: f32, width: f32, bottom: f32| {
            let start = base.to_local(vec3(wall + THICKNESS * 0.5, y, bottom));
            let size = vec3(THICKNESS, width, top - bottom);
            let color = vec3(0.60, 0.57, 0.53);
            self.solid_cubes.push(instance(start, size, -base.heading, color, Layer::Wall));
        };
        add(base.pos.y, 6000.0, megastructure::WALL_BOTTOM);
        // Uneven bits hanging off the bottom.
        let first = ((base.pos.y - VIEW_DISTANCE) / STRIP).floor() as i32;
        let last = ((base.pos.y + VIEW_DISTANCE) / STRIP).ceil() as i32;
        for i in first..=last {
            let mut rng = Rng(world.seed ^ (i as u32 as u64) << 20);
            let depth = 1.0 + 26.0 * rng.unit().powi(2);
            let width = STRIP * rng.range(0.4, 1.0);
            add(i as f32 * STRIP, width, megastructure::WALL_BOTTOM - depth);
        }
    }

    pub fn add_columns(&mut self, world: &World, base: &Frame) {
        for column in world.entities.columns.values() {
            let base = base.to_local(column.pos.extend(megastructure::ABYSS_Z));
            let size = vec3(column.radius * 2.0, column.radius * 2.0, COLUMN_TOP - base.z);
            let color = vec3(0.55, 0.42, 0.36);
            self.cylinders.push(instance(base, size, 0.0, color, Layer::Outside));
            // Warning lights around it.
            let glow = vec3(1.0, 0.2, 0.12);
            for z in [-4.0, -30.0, -70.0] {
                let size = vec3(size.x + 0.6, size.y + 0.6, 0.6);
                self.cylinders.push(instance(base.with_z(z), size, 0.0, glow, Layer::OutsideGlow));
                self.lamps.push(Light {
                    pos: base.with_z(z),
                    range: 45.0,
                    color: glow * 0.4,
                    turn: 0.0,
                });
            }
        }
    }

    /// Keeps only the lamps closest to the player, as the shaders can't handle all of them.
    pub fn pick_lamps(&mut self, eye: Vec3) {
        self.lamps.sort_by(|a, b| a.pos.distance(eye).total_cmp(&b.pos.distance(eye)));
        let Some(first_dropped) = self.lamps.get(MAX_LIGHTS) else { return };
        // Fade out by the distance where lamps get dropped, so they never pop.
        let limit = first_dropped.pos.distance(eye);
        self.lamps.truncate(MAX_LIGHTS);
        for lamp in &mut self.lamps {
            lamp.color *= ((1.0 - lamp.pos.distance(eye) / limit) * 5.0).min(1.0);
        }
    }

    pub fn add_debris(&mut self, world: &World, base: &Frame) {
        let to_scene = base.rotation().inverse();
        for debris in world.entities.debris.values() {
            if world.biome.wall().is_some_and(|wall| debris.pos.x > wall) {
                continue; // inside the wall
            }
            let middle = base.to_local(debris.pos.extend(0.0));
            let tint = Rng(debris.shape.into()).unit();
            let color = vec3(0.45, 0.47, 0.5).lerp(vec3(0.55, 0.33, 0.2), tint);
            for (part, shade) in debris.parts().iter().zip([1.0, 0.8, 1.2, 0.6]) {
                self.solid_cubes.push(tumbling(
                    middle + to_scene * part.center,
                    part.size,
                    to_scene * part.rotation,
                    color * shade,
                    Layer::Drifting,
                ));
            }
        }
    }

    /// A sphere of every material, beside the ship on the port side. Not part of the world.
    pub fn add_material_samples(&mut self, time: f32) {
        // Exactly six metal plates around.
        const DIAMETER: f32 = 12.0 / PI;
        const SPACING: f32 = 5.6;
        const PER_ROW: usize = 4;
        // The first four rows stand apart from the rest.
        const FIRST_BLOCK: usize = 4;
        // Leaning away from the camera, so that it looks at their sides and not at the poles.
        let lean = Quat::from_axis_angle(Vec2::from_angle(CAMERA_YAW).extend(0.0), -0.65);
        let rotation = lean * Quat::from_rotation_z(time * 0.2 - CAMERA_YAW);
        for (i, (material, name)) in SAMPLES.into_iter().enumerate() {
            let (row, column) = (i / PER_ROW, (i % PER_ROW) as f32);
            let gap = if row < FIRST_BLOCK { 0.0 } else { 3.0 };
            let along = (PER_ROW as f32 - 1.0) * 0.5 - column;
            let center = vec3(-12.0 - row as f32 * SPACING - gap, along * SPACING, -1.0);
            let size = Vec3::splat(DIAMETER);
            self.spheres.push(Instance {
                material: material as u8 as f32,
                wear: WALL_WEAR,
                ..tumbling(center, size, rotation, WALL_COLOR, Layer::Sample)
            });
            self.add_sample_label(name, center - Vec3::Z * DIAMETER * 0.5);
        }
    }

    /// In the frame of what they stand on. `floor_z` is relative to it, and `camera_yaw` too.
    /// `hurt` is 0..1 and flashes the body white.
    pub fn add_person(&mut self, world: &World, person: Entity, look: PersonLook) {
        let PersonLook { floor_z, is_local, hurt, camera_yaw } = look;
        let entities = &world.entities;
        let (body, place) = (&entities.bodies[person], entities.places[person]);
        let (health, crew) = (&entities.healths[person], entities.crews.get(person));
        let layer = if is_local { Layer::Always } else { Layer::Creature };
        let color = crew.map_or(vec3(0.85, 0.06, 0.05), |crew| crew_color(crew.player));
        let color = color.lerp(Vec3::splat(1.5), hurt);
        let width = body.radius * 2.0;
        let at = |forward: f32, side: f32, z: f32| {
            let offset = Vec2::from_angle(body.facing).rotate(Vec2::new(forward, side));
            (place.pos + offset).extend(floor_z + z)
        };

        if !health.alive() {
            let size = vec3(width * 1.3, width * 1.3, 0.15);
            self.cylinders.push(instance(at(0.0, 0.0, 0.0), size, 0.0, color * 0.35, layer));
            return;
        }

        let size = vec3(width, width, 1.1);
        self.cylinders.push(instance(at(0.0, 0.0, 0.0), size, body.facing, color, layer));
        let nose = vec3(0.2, 0.25, 0.2);
        let nose_pos = at(body.radius, 0.0, 0.75);
        self.cubes.push(instance(nose_pos, nose, body.facing, color * 0.5, layer));

        if let Some(item) = crew.and_then(|crew| crew.held()) {
            let (size, color) = held_item(item);
            let pos = at(body.radius + size.x * 0.3, -0.25, EYE_HEIGHT - size.z * 0.5);
            self.cubes.push(instance(pos, size, body.facing, color, layer));
        }

        let health = health.now / health.max;
        if health < 1.0 {
            let bar = |fill: f32, z: f32, color| {
                let left_aligned = Vec2::from_angle(camera_yaw) * (fill - 1.0) * 0.5;
                let pos = (place.pos + left_aligned).extend(floor_z + z);
                instance(pos, vec3(fill, 0.16, 0.02), camera_yaw, color, layer)
            };
            self.cubes.push(bar(1.0, 1.6, Vec3::splat(0.05)));
            self.cubes.push(bar(health, 1.63, vec3(0.2, 0.9, 0.2)));
        }
    }

    /// Outlines of the navmesh of one deck, and brighter lines where its polygons are connected.
    pub fn add_nav(&mut self, nav: &NavMesh, deck: usize) {
        let mut line = |a: Vec3, b: Vec3, width: f32, lift: f32, color| {
            let size = vec3(a.distance(b), width, 0.01);
            let rotation = Quat::from_rotation_arc(Vec3::X, (b - a).normalize());
            let middle = a.midpoint(b) + Vec3::Z * lift;
            self.cubes.push(tumbling(middle, size, rotation, color, Layer::Glow));
        };
        for (polygon, links) in nav.polygons.iter().zip(&nav.links) {
            if polygon.deck != deck {
                continue;
            }
            let next = polygon.corners.iter().cycle().skip(1);
            for (a, b) in polygon.corners.iter().zip(next) {
                line(*a, *b, 0.05, 0.06, vec3(1.0, 0.35, 0.1));
            }
            for link in links {
                let [a, b] = link.ends.map(|pos| pos.extend(nav.height(NavPoint { deck, pos })));
                line(a, b, 0.06, 0.08, vec3(0.2, 0.8, 1.0));
            }
        }
    }

    pub fn add_tracer(&mut self, from: Vec2, to: Vec2, z: f32, strength: f32) {
        let mid = ((from + to) * 0.5).extend(z);
        let size = vec3(from.distance(to), 0.05 * strength, 0.05);
        let yaw = (to - from).to_angle();
        self.cubes.push(instance(mid, size, yaw, vec3(2.0, 1.6, 0.5), Layer::Glow));
    }
}

/// How to draw a person.
pub struct PersonLook {
    pub floor_z: f32,
    pub is_local: bool,
    pub hurt: f32,
    pub camera_yaw: f32,
}

/// So that players can tell each other apart.
fn crew_color(player: PlayerId) -> Vec3 {
    let colors = [
        vec3(0.25, 0.5, 0.95),
        vec3(0.95, 0.65, 0.15),
        vec3(0.3, 0.8, 0.4),
        vec3(0.75, 0.4, 0.9),
        vec3(0.2, 0.8, 0.85),
        vec3(0.9, 0.45, 0.6),
    ];
    colors[player.0 as usize % colors.len()]
}

/// Height, colour and wear.
fn look(kind: BlockKind) -> (f32, Vec3, f32) {
    match kind {
        BlockKind::Wall | BlockKind::Hatch => (WALL_HEIGHT, WALL_COLOR, WALL_WEAR),
        BlockKind::Window => (0.35, vec3(0.2, 0.75, 0.9), 0.0),
        BlockKind::Furniture => (0.6, vec3(0.45, 0.33, 0.2), 0.36),
        BlockKind::Railing => (0.55, vec3(0.75, 0.6, 0.15), 0.38),
    }
}

pub fn held_item(item: Item) -> (Vec3, Vec3) {
    match item {
        Item::Wrench => (vec3(0.45, 0.1, 0.1), vec3(0.6, 0.6, 0.65)),
        Item::Gun => (vec3(0.6, 0.12, 0.15), vec3(0.08, 0.08, 0.1)),
        Item::Scanner => (vec3(0.25, 0.25, 0.1), vec3(0.1, 0.7, 0.5)),
        Item::Medkit => (vec3(0.25, 0.35, 0.2), vec3(0.9, 0.9, 0.9)),
        Item::Flare => (vec3(0.35, 0.08, 0.08), vec3(1.0, 0.35, 0.1)),
    }
}

/// How far the view is turned: up on screen is halfway between the bow and
/// starboard, so the bow points to the upper left.
pub const CAMERA_YAW: f32 = -FRAC_PI_4;
/// Narrow, so the view is nearly parallel but the megastructure keeps some depth.
const CAMERA_FOV: f32 = 0.35;

/// Looks at a point from an isometric-style angle.
pub struct Camera {
    pub eye: Vec3,
    pub view_proj: Mat4,
}

impl Camera {
    /// `half_height` is how many metres fit between the centre and the top of the screen.
    /// `elevation` is the angle above the horizon: true isometric is about 35 degrees.
    /// `yaw` is usually `CAMERA_YAW`.
    pub fn new(focus: Vec3, half_height: f32, elevation: f32, yaw: f32, aspect: f32) -> Self {
        let distance = half_height / (CAMERA_FOV * 0.5).tan();
        let up_screen = Vec2::from_angle(yaw).rotate(Vec2::Y);
        let (sin, cos) = elevation.sin_cos();
        let eye = focus + (-up_screen * cos).extend(sin) * distance;
        let view = glam::camera::rh::view::look_at_mat4(eye, focus, (up_screen * sin).extend(cos));
        let proj = glam::camera::rh::proj::directx::perspective(
            CAMERA_FOV,
            aspect,
            distance * 0.2,
            distance + 1500.0,
        );
        Self { eye, view_proj: proj * view }
    }

    /// Where a screen position (-1..1, y up) hits the horizontal plane at `z`.
    pub fn pick(&self, ndc: Vec2, z: f32) -> Vec2 {
        let far = self.view_proj.inverse().project_point3(ndc.extend(0.5));
        let t = (z - self.eye.z) / (far.z - self.eye.z);
        self.eye.lerp(far, t).truncate()
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::*;
    use glam::vec2;

    #[test]
    fn pick_inverts_projection() {
        // Straight down is the case where a careless up vector breaks.
        for elevation in [0.6, FRAC_PI_2] {
            let camera = Camera::new(vec3(3.0, -2.0, EYE_HEIGHT), 8.0, elevation, CAMERA_YAW, 1.6);
            let point = vec2(3.0, 1.0);
            let ndc = camera.view_proj.project_point3(point.extend(EYE_HEIGHT));
            assert!(camera.pick(ndc.truncate(), EYE_HEIGHT).distance(point) < 1e-2);
            assert!(ndc.x < 0.0 && ndc.y > 0.0, "the bow points up and left");
        }
    }

    #[test]
    fn cut_out_removes_exactly_the_hole() {
        let area = |r: &Rect| r.size().x * r.size().y;
        let floor = Rect::new(vec2(0.0, 0.0), vec2(10.0, 8.0));
        let inside = Rect::new(vec2(2.0, 3.0), vec2(4.0, 6.0));
        let pieces = cut_out(floor, inside);
        assert_eq!(pieces.iter().map(area).sum::<f32>(), 80.0 - 6.0);
        assert!(!pieces.iter().any(|r| r.contains(inside.center())));

        let outside = Rect::new(vec2(20.0, 0.0), vec2(21.0, 1.0));
        assert_eq!(cut_out(floor, outside), [floor]);
    }

    #[test]
    fn decks_above_hide_and_decks_below_do_not() {
        let on = |deck| Viewer { deck, floor_z: Layout::deck_z(deck) };
        assert_eq!([0, 1].map(|d| on(0).deck_opacity(d)), [1.0, 1.0]);
        assert_eq!([0, 1].map(|d| on(1).deck_opacity(d)), [0.0, 1.0]);
    }
}
