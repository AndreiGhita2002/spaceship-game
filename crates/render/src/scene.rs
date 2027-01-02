//! Turns world state into boxes and cylinders to draw. Everything is in the space of a `Frame`,
//! as `Scene::within` says. Outside of that, it is the one of whatever the local player stands on, but
//! with the heights of the megastructure.

use std::{
    f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU},
    sync::Arc,
};

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec2, Vec3, Vec3Swizzles, vec2, vec3};
use sim::{
    Biome, BlockKind, Condition, DECK_HEIGHT, DoorKind, Entity, Finish, FloorKind, Frame, Hatch,
    Join, Layout, LightKind, Machine, MachineKind, Material, Mood, NavMesh, NavPoint, OUTER_RUN,
    OUTER_WIDTH, OuterKind, OuterShape, RUNG_WIDTH, Rect, Rng, Segment, Ship, Slat, Stairs,
    StairsKind, StationKind, TURRET_BARREL, TURRET_HEIGHT, WALL_THICKNESS, WallKind, World,
    megastructure,
};

use crate::feeds::Feed;
use crate::passages::{self, DoorsInSight, Uncovered};
use crate::street_surfaces::StreetSurfaces;
use crate::{
    decor::Decorations,
    displays::{self, PanelId},
};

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
    /// Only drawn where the player can't see: what they hear from there. See `heard.rs`. `torn` is the
    /// shape, see `heard_shape`, and with `wear` it is drawn everywhere.
    Heard = 12,
    /// Like `Ship`, but `Scene::screens` can be put on it later, see `post.wgsl`.
    Screen = 13,
    /// Always fully drawn, and not lit. For debugging.
    Overlay = 14,
    /// Ships that the player isn't on, for those who are outside too: see `Scene::add_hull`.
    Hull = 15,
    /// Like `Outside`, for what streets are dug into. It is left out where the player sees a street behind it.
    Solid = 16,
    /// Like `Platform`, but left out where the player only sees what is behind it.
    StreetWall = 17,
    /// Seen as a whole by whoever is in front of it. Only its lowest part stays where it would cover what the player sees.
    StreetDoor = 18,
    /// Hangs on a `StreetWall`, and is drawn wherever that is. Its +Y points away from the wall, and `torn` starts with how
    /// far it is from it.
    StreetDetail = 19,
    /// Hangs from the ceiling of streets, which is higher than what is drawn of them. Only above floors that the player sees.
    /// Has to be among `Decorations::hanging`, so that it never covers people.
    StreetHanging = 20,
}

/// Instead of `Instance::wear`, for `Layer::Creature`, `Glow` and `Heard`: they are on another level, where the player sees
/// them if they look that way. The map of what is in sight doesn't matter. Must match `scene.wgsl`.
pub const ON_OTHER_LEVEL: f32 = 3.0;
/// The same, but only cameras see them.
pub const ON_SCREENS: f32 = 4.0;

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

/// Something that lights up what is around it.
#[derive(Clone, Copy)]
pub struct Light {
    pub pos: Vec3,
    /// Nothing further away than this is lit. Negative for those outside, which no floors are in the way of.
    pub range: f32,
    pub color: Vec3,
    /// How much the frame that it belongs to is turned, if it has a light map. For `Scene::lamps`, which have none, it is how
    /// much of their light comes back from everything around, 0..1.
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
    /// How much it turns to the left from one end to the other, in radians. Only for walls.
    pub bend: f32,
    /// What is missing. See `tear` in `scene.wgsl`. Only for walls.
    pub torn: [f32; 4],
}

#[derive(Default)]
pub struct Scene {
    /// See `decor.rs`. Only sent to the graphics card when this is another `Arc`.
    pub decorations: Arc<Decorations>,
    /// Drawn first.
    pub solid_cubes: Vec<Instance>,
    /// Walls and floors of streets, see `street_surfaces.rs`.
    pub street_cubes: Vec<Instance>,
    /// Of doors there.
    pub street_cylinders: Vec<Instance>,
    pub street_wedges: Vec<Instance>,
    /// Drawn after everything solid, because creatures fade at the edge of vision.
    pub cubes: Vec<Instance>,
    pub cylinders: Vec<Instance>,
    /// What is on the displays, lowest first. Drawn as sharp as the screen is, even if the scene isn't.
    pub screens: Vec<Instance>,
    pub spheres: Vec<Instance>,
    /// Can be bent and have holes.
    pub walls: Vec<Instance>,
    /// Those made of more than worn metal, which are slower to draw. See `fs_material`.
    pub material_walls: Vec<Instance>,
    /// What the player sees through screens.
    pub feeds: Vec<Feed>,
    /// Halves of boxes, for floors of any shape.
    pub wedges: Vec<Instance>,
    pub material_wedges: Vec<Instance>,
    /// On the megastructure.
    pub lamps: Vec<Light>,
    /// The closest doors in sight, at most `MAX_UNCOVERED`.
    pub uncovered: Vec<Uncovered>,
    /// On the ship's ceilings, in the same order as `vision::light_maps`.
    pub ceiling_lights: Vec<Light>,
}

/// What the camera looks at, above the floor.
pub const EYE_HEIGHT: f32 = 0.7;
/// Just under the deck above.
pub const CEILING_LIGHT_HEIGHT: f32 = 2.15;
const FLOOR_DEPTH: f32 = 0.25;
const WALL_COLOR: Vec3 = vec3(0.42, 0.45, 0.5);
const WALL_WEAR: f32 = 0.65;
/// More than there are materials, to fit two into one number. Must match `scene.wgsl`.
const SIDES: f32 = 64.0;
/// Of ceiling lights and lamp posts.
/// Between lamps on long obstacles, in metres.
const LAMP_SPACING: f32 = 60.0;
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
        bend: 0.0,
        torn: [0.0; 4],
    }
}

/// Like `instance`, but turned in any direction around its `center`.
pub fn tumbling(center: Vec3, size: Vec3, rotation: Quat, color: Vec3, layer: Layer) -> Instance {
    let bottom = center - rotation * Vec3::Z * (size.z * 0.5);
    Instance { rotation: rotation.to_array(), ..instance(bottom, size, 0.0, color, layer) }
}

fn on_deck(rect: Rect, z: f32, height: f32, color: Vec3, layer: Layer) -> Instance {
    instance(rect.center().extend(z), rect.size().extend(height), 0.0, color, layer)
}

pub fn worn(wear: f32, instance: Instance) -> Instance {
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
    /// Where they look from, and the camera, relative to it.
    pub eye: Vec3,
    pub camera: Vec3,
    /// How far the view is turned, as in `Camera::new`, compared to it.
    pub yaw: f32,
}

impl Viewer {
    /// Would what is written towards starboard be upside down? Then it is turned around.
    pub fn flips_text(&self) -> bool {
        self.yaw.cos() < 0.0
    }

    /// 0..1. Decks above dissolve as the viewer goes down the stairs.
    pub fn deck_opacity(&self, deck: usize) -> f32 {
        let decks_below = (Layout::deck_z(deck) - self.floor_z) / DECK_HEIGHT;
        let t = ((decks_below - 0.25) / 0.4).clamp(0.0, 1.0);
        1.0 - t * t * (3.0 - 2.0 * t)
    }
}

/// Placeholders.
pub fn light_color(kind: LightKind) -> Vec3 {
    match kind {
        LightKind::White => LAMP_COLOR,
        LightKind::Warm => vec3(1.0, 0.68, 0.38),
        LightKind::Red => vec3(1.0, 0.4, 0.28),
        LightKind::Dim => LAMP_COLOR * 0.55,
    }
}

/// Around its middle, wherever that is after bending it.
pub fn wall(
    segment: &Segment,
    z: f32,
    height: f32,
    color: Vec3,
    wear: f32,
    layer: Layer,
) -> Instance {
    let shape = segment.shape();
    let (mut middle, mut length) = (shape.middle, shape.half.x * 2.0);
    if segment.bend != 0.0 {
        let radius = segment.length() * 0.5 / (segment.bend * 0.5).sin();
        // It is longer than the straight line, and goes past it on the right.
        length = radius * segment.bend;
        middle -= shape.along.perp() * radius * (1.0 - (segment.bend * 0.5).cos());
    }
    let size = vec3(length, WALL_THICKNESS, height);
    let straight = instance(middle.extend(z), size, shape.along.to_angle(), color, layer);
    Instance { bend: segment.bend, ..worn(wear, straight) }
}

/// Anything low that is solid.
fn clutter(shape: Slat, kind: BlockKind, z: f32, layer: Layer) -> Instance {
    let (height, color, wear) = look(kind);
    let size = (shape.half * 2.0).extend(height);
    worn(wear, instance(shape.middle.extend(z), size, shape.along.to_angle(), color, layer))
}

/// 0..1, for things that don't get enough power.
fn flicker(time: f32) -> f32 {
    let wave = (time * 23.0).sin() + (time * 37.0).sin() + (time * 5.3).sin();
    (0.5 + wave * 0.4).clamp(0.0, 1.0)
}

/// How bright the ceiling lights of a ship are, by how well its batteries work.
pub fn room_light(world: &World, ship: Entity) -> f32 {
    match Condition::of(world.working(ship, MachineKind::Battery)) {
        Condition::Whole => 1.0,
        Condition::Damaged => 0.5 + 0.3 * flicker(displays::seconds(world)),
        // Something has to be left to see the way to it.
        Condition::Destroyed => 0.3,
    }
}

/// How hard the engines of a ship seem to work, 0..1. In fine mode only its speed shows that.
fn thrust(world: &World, ship: Entity) -> f32 {
    let Some(Ship { mode, throttle, .. }) = world.entities.ships.get(ship) else { return 0.0 };
    let frame = &world.entities.frames[ship];
    // Sideways is up to the thrusters.
    let speed = frame.turn_to_local(frame.vel.truncate()).y.abs() / mode.top_speed();
    throttle.max(speed * 0.5).clamp(0.0, 1.0)
}

/// Green, yellow or red. `state` is 0..1.
pub fn condition_color(state: f32) -> Vec3 {
    match Condition::of(state) {
        Condition::Whole => vec3(0.25, 0.9, 0.4),
        Condition::Damaged => vec3(1.0, 0.65, 0.15),
        Condition::Destroyed => vec3(1.0, 0.15, 0.1),
    }
}

impl Scene {
    /// Everything that `add` adds is placed in one of the frames of the `Picture`, and moves with it.
    pub fn within(&mut self, frame: usize, add: impl FnOnce(&mut Self)) {
        let first = self.instances().map(|instances| instances.len());
        let first_feed = self.feeds.len();
        add(self);
        for (instances, first) in self.instances().into_iter().zip(first) {
            instances[first..].iter_mut().for_each(|instance| instance.frame = frame as f32);
        }
        self.feeds[first_feed..].iter_mut().for_each(|feed| feed.frame = frame);
    }

    /// Everything that `add` adds is partly dissolved.
    pub fn fading(&mut self, opacity: f32, add: impl FnOnce(&mut Self)) {
        let first = self.instances().map(|instances| instances.len());
        add(self);
        for (instances, first) in self.instances().into_iter().zip(first) {
            instances[first..].iter_mut().for_each(|instance| instance.opacity *= opacity);
        }
    }

    fn instances(&mut self) -> [&mut Vec<Instance>; 12] {
        [
            &mut self.street_cubes,
            &mut self.street_cylinders,
            &mut self.street_wedges,
            &mut self.solid_cubes,
            &mut self.cubes,
            &mut self.cylinders,
            &mut self.screens,
            &mut self.spheres,
            &mut self.walls,
            &mut self.material_walls,
            &mut self.wedges,
            &mut self.material_wedges,
        ]
    }

    /// In the ship's own frame.
    pub fn add_ship(&mut self, world: &World, ship: Entity, viewer: Viewer) {
        let layout = &world.entities.structures[ship].layout;
        for deck in 0..layout.decks.len() {
            let opacity = viewer.deck_opacity(deck);
            if opacity > 0.0 {
                self.fading(opacity, |scene| scene.add_deck(world, ship, deck, viewer));
            }
        }
        for stairs in &layout.stairs {
            // They belong to the lower deck, too.
            let opacity = viewer.deck_opacity(stairs.upper_deck + 1);
            if opacity > 0.0 {
                self.fading(opacity, |scene| scene.add_stairs(stairs, viewer));
            }
        }
        for way in &world.entities.structures[ship].outer {
            let deck = way.decks[0];
            let opacity = viewer.deck_opacity(deck);
            if opacity > 0.0 {
                let layer = if deck == viewer.deck { Layer::Ship } else { Layer::OtherDeck };
                self.fading(opacity, |scene| scene.add_outer_way(way, layer));
            }
        }
    }

    /// A ship as it is from outside: closed, so that nobody sees what is where. For those who are on
    /// another ship it is like everything else `Outside`, and otherwise it is `Hull`.
    pub fn add_hull(&mut self, world: &World, ship: Entity, layer: Layer) {
        let entities = &world.entities;
        let layout = &entities.structures[ship].layout;
        let top = DECK_HEIGHT - FLOOR_DEPTH;
        for (index, deck) in layout.decks.iter().enumerate() {
            let z = Layout::deck_z(index);
            // Only seen through open hatches and holes, so not what rooms there are.
            for (shape, _) in &entities.structures[ship].floors[index] {
                self.add_floor(shape, z, Finish::default(), None, layer);
            }
            self.add_walls(world, ship, index, layer, Some(top), &[]);
            for (entity, (machine, place)) in (&entities.machines, &entities.places).join() {
                let outside = !layout.covers(machine.shape.middle);
                if place.on == ship && place.deck == index && outside {
                    self.add_machine(world, ship, (entity, machine), z, layer);
                }
            }
            for (_, (door, place)) in (&entities.doors, &entities.places).join() {
                if let DoorKind::Hatch(hatch) = door.kind
                    && (place.on, place.deck) == (ship, index)
                {
                    self.add_hatch(hatch, door.open, z, layer);
                }
            }
            for hatch in &deck.hatches {
                // Hatches are as low as walls usually look.
                let shown = BlockKind::Hatch.shown_height();
                let above = on_deck(hatch.rect, z + shown, DECK_HEIGHT - shown, WALL_COLOR, layer);
                self.solid_cubes.push(worn(WALL_WEAR, above));
            }
        }
        for way in &entities.structures[ship].outer {
            self.add_outer_way(way, layer);
        }
        if let Some((roof, shape)) =
            layout.roof.as_ref().zip(entities.structures[ship].roof.as_ref())
        {
            self.add_roof(roof, shape, layer);
        }
        let edge = layout.decks.first().into_iter().flat_map(|deck| &deck.segments);
        for segment in edge.filter(|segment| segment.hull) {
            // A bit higher than the rim of the roof, or both would be at the same height.
            let height = FLOOR_DEPTH + 0.02;
            self.walls.push(wall(segment, top, height, WALL_COLOR, WALL_WEAR, layer));
        }
    }

    /// A surface outside, in its own frame. It also dissolves for those who fall past it.
    pub fn add_platform(
        &mut self,
        world: &World,
        platform: Entity,
        viewer: Viewer,
        doors: &DoorsInSight,
        surfaces: &StreetSurfaces,
    ) {
        let opacity = viewer.deck_opacity(0);
        if opacity > 0.0 {
            self.fading(opacity, |scene| {
                scene.add_surface(world, platform, viewer, doors, surfaces);
            });
        }
    }

    fn add_surface(
        &mut self,
        world: &World,
        platform: Entity,
        viewer: Viewer,
        doors: &DoorsInSight,
        surfaces: &StreetSurfaces,
    ) {
        let layout = &world.entities.structures[platform].layout;
        if layout.burrow.is_some() {
            self.add_streets(&world.entities.structures[platform], viewer, surfaces);
            return self.add_street_doors(world, platform, doors);
        }
        const DEPTH: f32 = 1.0;
        let layer = Layer::Platform;
        let color = vec3(0.34, 0.33, 0.32);
        self.solid_cubes.push(worn(0.8, on_deck(layout.hull, -DEPTH, DEPTH, color, layer)));
        for (index, deck) in layout.decks.iter().enumerate() {
            let z = Layout::deck_z(index);
            self.add_walls(world, platform, index, layer, None, &[]);
            for block in deck.fixed() {
                self.solid_cubes.push(clutter(block.shape, block.kind, z, layer));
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
    fn add_hatch(&mut self, hatch: Hatch, open: f32, z: f32, layer: Layer) {
        const THICKNESS: f32 = 0.12;
        let Hatch { rect, outwards } = hatch;
        let open = open * open * (3.0 - 2.0 * open);
        let ramp = hatch.ramp();
        // From the inside of the wall, so that there is no gap to step over.
        let full_length = ((ramp.size() + rect.size()) * outwards.abs()).element_sum();
        let height = BlockKind::Hatch.shown_height();
        let length = height + (full_length - height) * open;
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

        for (shape, room) in &world.entities.structures[ship].floors[index] {
            let room = room.map(|room| &deck.rooms[room]);
            let finish = room.map(|room| room.finish).unwrap_or_default();
            self.add_floor(shape, z, finish, room.and_then(|room| room.floor), layer);
        }
        // Seen from above, a deck is closed off by the ceiling its walls reach up to.
        let closed = (index > viewer.deck).then_some(DECK_HEIGHT - FLOOR_DEPTH);
        let clear = if index == viewer.deck { self.add_feeds(world, ship, viewer) } else { vec![] };
        self.add_walls(world, ship, index, layer, closed, &clear);
        for prop in &deck.props {
            self.solid_cubes.push(clutter(prop.shape, BlockKind::Furniture, z, layer));
        }
        let machines = (&world.entities.machines, &world.entities.places).join();
        for (entity, (machine, place)) in machines {
            if place.on == ship && place.deck == index {
                self.add_machine(world, ship, (entity, machine), z, layer);
            }
        }
        let entities = &world.entities;
        for (_, (door, place)) in (&entities.doors, &entities.places).join() {
            if (place.on, place.deck) != (ship, index) {
                continue;
            }
            match door.kind {
                DoorKind::Hatch(hatch) => self.add_hatch(hatch, door.open, z, layer),
                DoorKind::Automatic(_) => {
                    let height = closed.unwrap_or(BlockKind::Hatch.shown_height());
                    for panel in door.solid() {
                        let size = (panel.half * 2.0).extend(height);
                        let (at, turn) = (panel.middle.extend(z), panel.along.to_angle());
                        let color = vec3(0.3, 0.5, 0.52);
                        self.solid_cubes.push(worn(0.4, instance(at, size, turn, color, layer)));
                    }
                }
                // Only outside of ships, see `passages.rs`.
                DoorKind::Street(_) => {}
            }
        }
        for (entity, (station, place)) in (&entities.stations, &entities.places).join() {
            if place.on != ship || place.deck != index {
                continue;
            }
            let in_use = station.user.is_some();
            let color = if in_use { vec3(0.2, 0.9, 0.3) } else { vec3(0.9, 0.7, 0.1) };
            let pad = Rect::new(place.pos - 0.35, place.pos + 0.35);
            self.solid_cubes.push(on_deck(pad, z, 0.04, color, layer));
            let at = place.pos.extend(z);
            match station.kind {
                StationKind::Helm => self.add_seat(at, 0.0, layer),
                StationKind::Turret(number) => {
                    // Facing the same way as the turret on the hull.
                    let turret = world.turret(ship, number);
                    let along = turret.map(|turret| entities.machines[turret].shape.along);
                    self.add_seat(at, along.map_or(0.0, Vec2::to_angle), layer);
                }
                StationKind::Healer => self.add_tube(at, in_use, layer),
                StationKind::Printer => {
                    let printing = entities.printers.get(entity).and_then(|p| p.printing);
                    self.add_printer(at, printing.map(|(_, progress)| progress), layer);
                }
                StationKind::Radar | StationKind::Locker => {}
            }
            if index == viewer.deck {
                self.add_station_label(station.kind, place.pos, z, viewer.flips_text());
            }
        }
        for number in 0..deck.panels.len() {
            let id = PanelId { on: ship, deck: index, index: number };
            self.add_panel(world, id, index == viewer.deck, layer);
        }
        for display in &deck.displays {
            // Only those on this deck have contents.
            let layer = if index == viewer.deck { Layer::Screen } else { layer };
            self.solid_cubes
                .push(Instance { layer: layer as u8 as f32, ..displays::background(display, z) });
            if index == viewer.deck {
                self.add_display_contents(world, ship, display, z, viewer.flips_text());
            }
        }
    }

    /// Placeholder. With a yaw of 0 it faces the bow.
    fn add_seat(&mut self, at: Vec3, yaw: f32, layer: Layer) {
        let mut part = |offset: Vec3, size: Vec3| {
            let at = at + Vec2::from_angle(yaw).rotate(offset.truncate()).extend(offset.z);
            let color = vec3(0.32, 0.22, 0.16);
            self.solid_cubes.push(worn(0.4, instance(at, size, yaw, color, layer)));
        };
        part(vec3(0.0, -0.45, 0.0), vec3(0.8, 0.16, 1.15));
        part(vec3(-0.42, -0.12, 0.0), vec3(0.12, 0.6, 0.5));
        part(vec3(0.42, -0.12, 0.0), vec3(0.12, 0.6, 0.5));
    }

    /// Placeholder for the healing tube.
    fn add_tube(&mut self, at: Vec3, in_use: bool, layer: Layer) {
        let base = vec3(1.3, 1.3, 0.06);
        self.cylinders.push(instance(at, base, 0.0, vec3(0.5, 0.52, 0.55), layer));
        let light = if in_use { vec3(0.3, 1.0, 0.8) } else { vec3(0.08, 0.3, 0.26) };
        let ring = vec3(1.1, 1.1, 0.03);
        self.cylinders.push(instance(at + Vec3::Z * 0.06, ring, 0.0, light, Layer::Glow));
        let glass = instance(at, vec3(1.3, 1.3, 1.9), 0.0, vec3(0.5, 0.8, 0.85), layer);
        self.cylinders.push(Instance { opacity: 0.25, ..glass });
    }

    /// Placeholder. `progress` is 0..1.
    fn add_printer(&mut self, at: Vec3, progress: Option<f32>, layer: Layer) {
        let mut part = |offset: Vec3, size: Vec3, color: Vec3, layer: Layer| {
            self.solid_cubes.push(instance(at + offset, size, 0.0, color, layer));
        };
        let color = vec3(0.45, 0.42, 0.36);
        for x in [-0.7, 0.7] {
            part(vec3(x, 0.0, 0.0), vec3(0.2, 0.3, 2.0), color, layer);
        }
        part(vec3(0.0, 0.45, 0.0), vec3(1.6, 0.2, 0.9), color, layer);
        if let Some(progress) = progress {
            // It goes up as the new body does.
            let bar = vec3(1.2, 0.05, 0.05);
            part(vec3(0.0, 0.0, 0.1 + 1.7 * progress), bar, vec3(1.0, 0.5, 0.2), Layer::Glow);
        }
    }

    /// A convex piece of the floor.
    fn add_floor(
        &mut self,
        shape: &[Vec2],
        z: f32,
        finish: Finish,
        material: Option<Material>,
        layer: Layer,
    ) {
        /// They overlap a bit, so that no gaps show between them.
        const OVERLAP: f32 = 0.004;
        // Placeholders.
        let color = match finish.floor {
            FloorKind::Plates => vec3(0.23, 0.24, 0.27),
            FloorKind::Grating => vec3(0.15, 0.15, 0.16),
            FloorKind::Tiles => vec3(0.4, 0.43, 0.43),
            FloorKind::Carpet => vec3(0.3, 0.16, 0.14),
        };
        let wedges = if material.is_some() { &mut self.material_wedges } else { &mut self.wedges };
        let mut add = |corner: Vec2, a: Vec2, b: Vec2| {
            // Along x and y of the wedge.
            let (x, y) = (a - corner, b - corner);
            let along = x.normalize_or_zero();
            let size = Vec2::new(x.length(), y.length());
            if size.min_element() < 1e-3 {
                return;
            }
            let corner = corner - (along + along.perp()) * OVERLAP;
            let size = (size + OVERLAP * 4.0).extend(FLOOR_DEPTH);
            let pos = corner.extend(z - FLOOR_DEPTH);
            let mut wedge = worn(finish.wear, instance(pos, size, along.to_angle(), color, layer));
            if let Some(material) = material {
                wedge.material = material as u8 as f32;
            }
            wedges.push(wedge);
        };
        for pair in shape[1..].windows(2) {
            // Two triangles with a right angle, on both sides of the height of this one.
            let corners = [shape[0], pair[0], pair[1]];
            let side = |i: usize| (corners[(i + 1) % 3], corners[(i + 2) % 3]);
            let length = |i: &usize| side(*i).0.distance(side(*i).1);
            let top = (0..3).max_by(|a, b| length(a).total_cmp(&length(b))).unwrap_or(0);
            let (top, (a, b)) = (corners[top], side(top));
            let foot = a + (b - a) * ((top - a).dot(b - a) / a.distance_squared(b));
            add(foot, b, top);
            add(foot, top, a);
        }
    }

    /// `height` is for those that aren't cut off, and `clear` are the screens that people see through.
    fn add_walls(
        &mut self,
        world: &World,
        on: Entity,
        deck: usize,
        layer: Layer,
        height: Option<f32>,
        clear: &[usize],
    ) {
        let (layout, walls) = (&world.entities.structures[on].layout, &world.entities.walls[on]);
        let z = Layout::deck_z(deck);
        let conditions = walls.conditions(layout).skip(layout.first_segment(deck));
        let conditions: Vec<Condition> = conditions.collect();
        let segments = &layout.decks[deck].segments;
        // From outside, nobody sees the others.
        let closed = matches!(layer, Layer::Hull | Layer::Outside);
        for (i, (segment, condition)) in segments.iter().zip(&conditions).enumerate() {
            if closed && !segment.hull {
                continue;
            }
            let (mut shown, mut color, mut wear) = look(segment.kind);
            if segment.kind == BlockKind::Wall {
                wear = segment.wear;
                // Placeholders.
                color *= match segment.wall {
                    WallKind::Partition => vec3(1.15, 1.02, 0.85),
                    WallKind::Standard => Vec3::ONE,
                    WallKind::Reinforced => vec3(0.75, 0.78, 0.85),
                };
            }
            if clear.contains(&i) {
                // As low as windows, to look over it.
                (shown, color) = (BlockKind::Window.shown_height(), vec3(0.45, 0.36, 0.85));
            }
            let size = height.unwrap_or(shown);
            // Whole walls hold on to pieces of those that are gone.
            let held = |end: Vec2| {
                segments.iter().zip(&conditions).enumerate().any(|(j, (other, condition))| {
                    i != j
                        && *condition != Condition::Destroyed
                        && other.ends.iter().any(|other| other.distance(end) < 0.01)
                })
            };
            let torn = match condition {
                Condition::Whole => [0.0; 4],
                Condition::Damaged => {
                    let mut torn = [0.0; 4];
                    for (hole, torn) in segment.holes().iter().zip(torn.chunks_mut(2)) {
                        torn.copy_from_slice(&[hole.at, hole.half]);
                    }
                    torn
                }
                Condition::Destroyed => {
                    let mut rng = Rng((segment.middle().element_sum() * 977.0) as i64 as u64);
                    let ends = segment.ends.map(|end| {
                        let stub = rng.range(0.16, 0.42);
                        if held(end) { stub } else { 0.0 }
                    });
                    [ends[0], -1.0, ends[1], 0.0]
                }
            };
            if torn != [0.0, -1.0, 0.0, 0.0] {
                let wall = Instance { torn, ..wall(segment, z, size, color, wear, layer) };
                self.add_segment(segment, wall);
            }
            // The hull sticks out past the floor, so it needs something to join it to the deck below.
            if segment.hull && world.entities.ships.has(on) {
                let below = z - FLOOR_DEPTH;
                let wall = wall(segment, below, FLOOR_DEPTH, WALL_COLOR, WALL_WEAR, layer);
                self.add_segment(segment, wall);
            }
        }
    }

    fn add_segment(&mut self, segment: &Segment, wall: Instance) {
        if segment.kind != BlockKind::Wall || segment.materials == [None; 2] {
            return self.walls.push(wall);
        }
        let [left, right] = segment.materials.map(|m| m.unwrap_or(Material::WornMetal) as u8);
        // See `side_material` in the shader.
        let material = f32::from(left) + SIDES * (f32::from(right) + 1.0);
        self.material_walls.push(Instance { material, ..wall });
    }

    /// Placeholders.
    fn add_machine(
        &mut self,
        world: &World,
        on: Entity,
        (entity, machine): (Entity, &Machine),
        z: f32,
        layer: Layer,
    ) {
        let (shape, state) = (machine.shape, machine.state());
        let (yaw, size) = (shape.along.to_angle(), shape.half * 2.0);
        let time = displays::seconds(world);
        // Broken ones flicker, and those that are gone are dark.
        let works = match Condition::of(state) {
            Condition::Whole => 1.0,
            Condition::Damaged => 0.35 + 0.35 * flicker(time),
            Condition::Destroyed => 0.0,
        };
        let shade = 0.35 + 0.65 * state;
        let mut add = |offset: Vec3, size: Vec3, color: Vec3, layer: Layer| {
            let pos = (shape.middle + shape.along.rotate(offset.truncate())).extend(z + offset.z);
            let wear = if layer == Layer::Glow { 0.0 } else { 1.0 - 0.5 * state };
            self.solid_cubes.push(worn(wear, instance(pos, size, yaw, color, layer)));
        };
        match machine.kind {
            MachineKind::Engine => {
                let color = vec3(0.36, 0.36, 0.4) * shade;
                add(Vec3::Y * 0.3, vec3(size.x, size.y - 0.6, 1.7), color, layer);
                let nozzle = vec3(size.x * 0.75, 0.6, 1.2);
                let back = -size.y * 0.5 + 0.3;
                add(vec3(0.0, back, 0.25), nozzle, color * 0.55, layer);
                if works > 0.0 {
                    let power = works * thrust(world, on);
                    let flame = vec3(size.x * 0.5, 0.15 + 2.4 * power, 0.7);
                    let color = vec3(1.0, 0.55, 0.2) * (0.35 + 1.4 * power);
                    add(vec3(0.0, back - 0.3 - flame.y * 0.5, 0.5), flame, color, Layer::Glow);
                }
            }
            MachineKind::Camera(_) => {
                let color = vec3(0.4, 0.41, 0.44) * shade;
                add(vec3(0.0, -size.y * 0.3, 0.9), vec3(0.1, 0.1, 0.35), color * 0.6, layer);
                add(Vec3::Z * 1.2, vec3(size.x * 0.7, size.y, 0.26), color, layer);
                let lens = vec3(0.16, 0.06, 0.16);
                add(vec3(0.0, size.y * 0.5, 1.25), lens, Vec3::splat(0.03), layer);
                if works > 0.0 && (time * 0.8).fract() < 0.5 {
                    let color = condition_color(state) * works;
                    add(Vec3::Z * 1.46, Vec3::splat(0.07), color, Layer::Glow);
                }
            }
            MachineKind::LifeSupport => {
                let color = vec3(0.3, 0.38, 0.42) * shade;
                add(Vec3::ZERO, size.extend(0.8), color, layer);
                for x in [-0.3, 0.3] {
                    let tank = vec3(size.x * 0.32, size.y * 0.7, 0.3);
                    add(vec3(size.x * x, 0.0, 0.8), tank, color * 1.4, layer);
                }
                if works > 0.0 {
                    // Breathing.
                    let pulse = 0.6 + 0.4 * (time * 1.5).sin();
                    let light = vec3(0.14, size.y * 0.7, 0.05);
                    add(Vec3::Z * 0.8, light, condition_color(state) * works * pulse, Layer::Glow);
                }
            }
            MachineKind::Turret(_) => {
                let color = vec3(0.42, 0.4, 0.36) * shade;
                add(Vec3::ZERO, size.extend(1.0), color, layer);
                let yaw = world.turret_aim(entity);
                let dir = Vec2::from_angle(yaw);
                let mut part = |out: f32, size: Vec3| {
                    let height = z + TURRET_HEIGHT - size.z * 0.5;
                    let pos = (shape.middle + dir * out).extend(height);
                    let wear = 1.0 - 0.5 * state;
                    self.solid_cubes.push(worn(wear, instance(pos, size, yaw, color, layer)));
                };
                part(0.0, vec3(0.6, 0.5, 0.4));
                part(TURRET_BARREL * 0.5, vec3(TURRET_BARREL, 0.14, 0.14));
            }
            MachineKind::Thruster => {
                const HEIGHT: f32 = 0.75;
                let color = vec3(0.4, 0.38, 0.33) * shade;
                let inner = vec3(size.x, size.y * 0.6, 0.6);
                add(vec3(0.0, -size.y * 0.2, HEIGHT), inner, color, layer);
                let nozzle = vec3(size.x * 0.6, size.y * 0.4, 0.4);
                add(vec3(0.0, size.y * 0.3, HEIGHT + 0.1), nozzle, color * 0.5, layer);
                let ships = &world.entities.ships;
                let fires = ships.get(on).map_or(0.0, |ship| ship.steering.fires(&shape));
                if works * fires > 0.05 {
                    // Those that help only a little should be seen too.
                    let power = works * (0.4 + 0.6 * fires);
                    // Two puffs, wider and dimmer further out.
                    let puff = 0.85 + 0.15 * (time * 40.0).sin();
                    let color = vec3(0.55, 0.85, 1.0) * (0.4 + power);
                    let mut from = size.y * 0.5;
                    for (length, width, bright) in [(0.5, 0.26, 1.0), (0.8, 0.4, 0.45)] {
                        let size = vec3(width, length * power * puff, width);
                        let at = vec3(0.0, from + size.y * 0.5, HEIGHT + 0.3 - width * 0.5);
                        add(at, size, color * bright, Layer::Glow);
                        from += size.y;
                    }
                }
            }
            MachineKind::Battery => {
                let color = vec3(0.3, 0.34, 0.27) * shade;
                add(Vec3::ZERO, size.extend(1.1), color, layer);
                // As many lights as there is health left.
                const LIGHTS: usize = 4;
                let color = condition_color(state) * works.max(0.25);
                for i in 0..LIGHTS {
                    if state * LIGHTS as f32 > i as f32 {
                        let x = ((i as f32 + 0.5) / LIGHTS as f32 - 0.5) * size.x;
                        let light = vec3(size.x / LIGHTS as f32 - 0.14, size.y * 0.5, 0.03);
                        add(vec3(x, 0.0, 1.1), light, color, Layer::Glow);
                    }
                }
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
        if stairs.kind == StairsKind::Ladder {
            return self.add_ladder(stairs, layer);
        }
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

    fn add_ladder(&mut self, ladder: &Stairs, layer: Layer) {
        const RUNGS: usize = 9;
        const THICK: f32 = 0.06;
        let color = vec3(0.5, 0.45, 0.32);
        let top = Layout::deck_z(ladder.upper_deck);
        let side = ladder.down.perp();
        let width = ladder.rect.size().dot(side.abs());
        // At the slope that people climb.
        let at = |progress: f32, aside: f32| {
            let along = ladder.down * ladder.rect.size() * (progress - 0.5);
            let pos = ladder.rect.center() + along + side * aside;
            pos.extend(top - progress * DECK_HEIGHT - THICK)
        };
        let mut add = |a: Vec3, b: Vec3| {
            let rotation = Quat::from_rotation_arc(Vec3::Z, (b - a).normalize());
            let size = vec3(THICK, THICK, a.distance(b));
            let bar = tumbling(a.midpoint(b), size, rotation, color, layer);
            self.solid_cubes.push(worn(0.45, bar));
        };
        let half = width * 0.5 - THICK;
        for aside in [-half, half] {
            add(at(1.0, aside), at(0.0, aside));
        }
        for i in 0..RUNGS {
            let progress = (i as f32 + 0.5) / RUNGS as f32;
            add(at(progress, -half), at(progress, half));
        }
    }

    /// Placeholders: bars, and steps with a handrail.
    fn add_outer_way(&mut self, way: &OuterShape, layer: Layer) {
        const THICK: f32 = 0.06;
        let color = vec3(0.5, 0.45, 0.32);
        let [low, high] = way.heights();
        let skin = WALL_THICKNESS * 0.5;
        let mut bar = |a: Vec3, b: Vec3| {
            let rotation = Quat::from_rotation_arc(Vec3::Z, (b - a).normalize());
            let size = vec3(THICK, THICK, a.distance(b));
            let bar = tumbling(a.midpoint(b), size, rotation, color, layer);
            self.solid_cubes.push(worn(0.45, bar));
        };
        if way.kind == OuterKind::Rungs {
            const RUNGS: usize = 7;
            let out = skin + 0.12;
            for along in [-RUNG_WIDTH, RUNG_WIDTH] {
                let rail = way.at(along, out);
                bar(rail.extend(low), rail.extend(high));
            }
            for i in 0..RUNGS {
                let z = low + (high - low) * (i as f32 + 0.5) / RUNGS as f32;
                bar(way.at(-RUNG_WIDTH, out).extend(z), way.at(RUNG_WIDTH, out).extend(z));
            }
            return;
        }
        // Along the outer edge, as high as low walls.
        let ([start, end], half) = (way.ends(), OUTER_RUN * 0.5);
        let rail = [(start, low), (-half, low), (half, high), (end, high)];
        let rail = rail.map(|(along, z)| way.at(along, OUTER_WIDTH - THICK).extend(z + 0.8));
        for ends in rail.windows(2).filter(|ends| ends[0].distance(ends[1]) > 0.05) {
            bar(ends[0], ends[1]);
        }
        for post in rail {
            bar(post - Vec3::Z * 0.8, post);
        }
        for (joined, end) in way.joined.into_iter().zip([rail[0], rail[3]]) {
            if !joined {
                let wall = way.out * (OUTER_WIDTH - THICK - skin);
                bar(end, end - wall.extend(0.0));
            }
        }
        const STEPS: usize = 9;
        let mut slab = |from: f32, to: f32, top: f32| {
            let size = vec3(to - from, OUTER_WIDTH - skin, 0.1);
            let pos = way.at((from + to) * 0.5, (OUTER_WIDTH + skin) * 0.5).extend(top - size.z);
            let slab = instance(pos, size, way.up.to_angle(), color, layer);
            self.solid_cubes.push(worn(0.45, slab));
        };
        for i in 0..STEPS {
            let step = |i: usize| i as f32 / STEPS as f32;
            let at = |i: usize| (step(i) - 0.5) * OUTER_RUN;
            slab(at(i), at(i + 1), low + (high - low) * (step(i) + step(1) * 0.5));
        }
        if start < -half - 0.01 {
            slab(start, -half, low);
        }
        if end > half + 0.01 {
            slab(half, end, high);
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
        if world.biome != Biome::Towers {
            return; // only obstacles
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

    /// Placeholder boxes, some with a strip of light around them. Those of Maintenance Access are only
    /// parts of something larger, and get their light from `passages.rs`.
    pub fn add_obstacles(&mut self, world: &World, base: &Frame) {
        let bounds = world.biome.bounds();
        let whole = world.biome != Biome::MaintenanceAccess;
        for (id, obstacle) in &world.entities.obstacles {
            let mut rng = Rng::of(world.seed, id.0.into());
            let shape = obstacle.shape;
            let yaw = shape.along.to_angle() - base.heading;
            let at = |z: f32| base.to_local(shape.middle.extend(z));
            // Low enough to look into its streets. Ships bump into all of it.
            let (top, layer) = match whole {
                true => (obstacle.top, Layer::Outside),
                false => (passages::TOP, Layer::Solid),
            };
            let size = (shape.half * 2.0).extend(top - obstacle.bottom);
            let is_edge = !bounds.contains(shape.middle);
            let rust = if is_edge || !whole { 0.0 } else { rng.unit() };
            let color = vec3(0.36, 0.38, 0.40).lerp(vec3(0.46, 0.36, 0.28), rust);
            self.solid_cubes.push(instance(at(obstacle.bottom), size, yaw, color, layer));
            if !whole || !is_edge && rng.unit() < 0.3 {
                continue;
            }
            let (z, strip) = (obstacle.top - 2.0, size.with_z(0.0) + vec3(0.5, 0.5, 0.8));
            self.solid_cubes.push(instance(at(z), strip, yaw, LAMP_COLOR, Layer::OutsideGlow));
            if is_edge {
                self.add_edge_lamps(bounds, shape, obstacle.top, base);
                continue;
            }
            // Above it, so that it lights up its roof and whatever is around.
            let long = if shape.half.x >= shape.half.y {
                shape.along * size.x
            } else {
                shape.along.perp() * size.y
            };
            let count = (long.length() / LAMP_SPACING).ceil();
            for i in 0..count as usize {
                let along = long * ((i as f32 + 0.5) / count - 0.5);
                let pos = at(obstacle.top + 9.0) + base.turn_to_local(along).extend(0.0);
                self.lamps.push(Light { pos, range: 90.0, color: LAMP_COLOR * 1.5, turn: 0.0 });
            }
        }
    }

    /// Along the side of it that faces the sector, however thick it is.
    fn add_edge_lamps(&mut self, bounds: Rect, wall: Slat, top: f32, base: &Frame) {
        let Rect { min, max } = bounds;
        let corners = [min, vec2(max.x, min.y), max, vec2(min.x, max.y)];
        for (from, to) in corners.into_iter().zip(corners.into_iter().cycle().skip(1)) {
            if wall.distance(from.midpoint(to)) > 0.1 {
                continue;
            }
            let count = (from.distance(to) / LAMP_SPACING).ceil();
            for i in 0..count as usize {
                let pos = from.lerp(to, (i as f32 + 0.5) / count).extend(top + 9.0);
                let color = LAMP_COLOR * 1.5;
                self.lamps.push(Light { pos: base.to_local(pos), range: 90.0, color, turn: 0.0 });
            }
        }
    }

    /// Keeps only the lamps closest to the player, as the shaders can't handle all of them.
    pub fn pick_lamps(&mut self, eye: Vec3) {
        // From where they still reach. Small ones must not push out big ones that are further away.
        let far = |lamp: &Light| lamp.pos.distance(eye) - lamp.range;
        self.lamps.sort_by(|a, b| far(a).total_cmp(&far(b)));
        let Some(first_dropped) = self.lamps.get(MAX_LIGHTS) else { return };
        // Fade out by the distance where lamps get dropped, so they never pop.
        let (limit, fade) = (far(first_dropped), first_dropped.pos.distance(eye) * 0.2);
        self.lamps.truncate(MAX_LIGHTS);
        for lamp in &mut self.lamps {
            lamp.color *= ((limit - far(lamp)) / fade).min(1.0);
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
    pub fn add_material_samples(&mut self, time: f32, camera_yaw: f32) {
        // Exactly six metal plates around.
        const DIAMETER: f32 = 12.0 / PI;
        const SPACING: f32 = 5.6;
        const PER_ROW: usize = 4;
        // The first four rows stand apart from the rest.
        const FIRST_BLOCK: usize = 4;
        // Leaning away from the camera, so that it looks at their sides and not at the poles.
        let lean = Quat::from_axis_angle(Vec2::from_angle(camera_yaw).extend(0.0), -0.65);
        let rotation = lean * Quat::from_rotation_z(time * 0.2 - camera_yaw);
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
            self.add_sample_label(name, center - Vec3::Z * DIAMETER * 0.5, camera_yaw);
        }
    }

    /// Drawn like creatures: after everything solid.
    pub fn add_boxes(&mut self, boxes: Vec<Instance>) {
        self.cubes.extend(boxes);
    }

    /// How healthy someone is, 0..1, above their head. `camera_yaw` is relative to the frame.
    pub fn add_health_bar(&mut self, at: Vec3, health: f32, camera_yaw: f32, layer: Layer) {
        for (fill, lift, color) in
            [(1.0, 0.0, Vec3::splat(0.05)), (health, 0.03, vec3(0.2, 0.9, 0.2))]
        {
            let left_aligned = Vec2::from_angle(camera_yaw) * (fill - 1.0) * 0.5;
            let pos = at + left_aligned.extend(lift);
            self.cubes.push(instance(pos, vec3(fill, 0.16, 0.02), camera_yaw, color, layer));
        }
    }

    /// A mark over the head of someone who knows that something is wrong: "!" if they are fighting,
    /// and otherwise "?", which fills with colour as they notice someone.
    pub fn add_alarm(
        &mut self,
        at: Vec3,
        sure: f32,
        fighting: bool,
        camera_yaw: f32,
        layer: Layer,
    ) {
        let right = Vec2::from_angle(camera_yaw);
        // Sideways and up from the bottom of the mark, and how wide and high.
        let (strokes, color): (&[[f32; 4]], Vec3) = match fighting {
            true => (&[[0.0, 0.0, 0.13, 0.12], [0.0, 0.2, 0.13, 0.42]], vec3(2.4, 0.25, 0.12)),
            false => (
                &[
                    [0.0, 0.0, 0.12, 0.12],
                    [0.0, 0.18, 0.12, 0.14],
                    [0.06, 0.28, 0.24, 0.1],
                    [0.13, 0.34, 0.1, 0.18],
                    [0.0, 0.5, 0.36, 0.1],
                    [-0.13, 0.42, 0.1, 0.12],
                ],
                vec3(1.1, 1.1, 0.9).lerp(vec3(2.4, 1.1, 0.1), sure),
            ),
        };
        for [aside, up, width, height] in strokes {
            let pos = at + (right * *aside).extend(*up);
            self.cubes.push(instance(pos, vec3(*width, 0.06, *height), camera_yaw, color, layer));
        }
    }

    /// For debugging: what an enemy sees and hears, relative to what they are on. `low` is whether
    /// the player hides behind low walls, and `noise` how far their steps are heard.
    pub fn add_senses(&mut self, world: &World, enemy: Entity, low: bool, noise: f32) {
        let mind = &world.entities.minds[enemy];
        let place = world.entities.places[enemy];
        let floor = |pos: Vec2, on: Entity| {
            let nav = &world.entities.structures[on].nav;
            pos.extend(nav.height(NavPoint { deck: place.deck, pos }) + 0.08)
        };
        let middle = floor(place.pos, place.on);
        let color = match mind.mood {
            Mood::Calm => vec3(0.75, 0.85, 0.25),
            Mood::Searching => vec3(1.0, 0.55, 0.1),
            Mood::Fighting(_) => vec3(1.0, 0.12, 0.08),
        };
        let mut line = |a: Vec3, b: Vec3, width: f32, color: Vec3| {
            let Some(dir) = (b - a).try_normalize() else { return };
            let size = vec3(a.distance(b), width, 0.01);
            let turn = Quat::from_rotation_arc(Vec3::X, dir);
            self.cubes.push(tumbling(a.midpoint(b), size, turn, color, Layer::Overlay));
        };

        let rim: Vec<Vec3> = world
            .sight_area(enemy, low, 41)
            .into_iter()
            .map(|(dir, far)| middle + (dir * far).extend(0.0))
            .collect();
        rim.iter().for_each(|end| line(middle, *end, 0.02, color * 0.6));
        rim.windows(2).for_each(|ends| line(ends[0], ends[1], 0.06, color));
        line(middle, rim[0], 0.06, color);
        line(middle, rim[rim.len() - 1], 0.06, color);

        // Where they think the player is.
        if let Some(there) = mind.suspect.filter(|there| there.on == place.on) {
            let at = floor(there.pos, there.on);
            line(middle, at, 0.03, vec3(0.9, 0.3, 0.9));
            let size = vec3(0.35, 0.35, 1.5);
            self.cubes.push(Instance {
                opacity: 0.6,
                ..instance(at, size, FRAC_PI_4, vec3(0.9, 0.3, 0.9), Layer::Overlay)
            });
        }
        self.add_hearing(world, enemy, noise, vec3(0.2, 0.6, 1.0));
    }

    /// From where someone hears a noise that reaches this far. In the space of what they are on.
    pub fn add_hearing(&mut self, world: &World, person: Entity, noise: f32, color: Vec3) {
        const RAYS: usize = 72;
        let place = world.entities.places[person];
        let floor = world.entities.structures[place.on].nav.height(place.point());
        let middle = place.pos.extend(floor + 0.1);
        let rim: Vec<Vec3> = (world.hearing_area(person, noise, RAYS).iter().enumerate())
            .map(|(i, far)| {
                middle + (Vec2::from_angle(i as f32 / RAYS as f32 * TAU) * *far).extend(0.0)
            })
            .collect();
        for (i, end) in rim.iter().enumerate() {
            let next = rim[(i + 1) % RAYS];
            let size = vec3(end.distance(next), 0.05, 0.01);
            let turn = Quat::from_rotation_arc(Vec3::X, (next - end).normalize_or(Vec3::X));
            self.cubes.push(tumbling(end.midpoint(next), size, turn, color, Layer::Overlay));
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
}

/// Height, colour and wear.
fn look(kind: BlockKind) -> (f32, Vec3, f32) {
    let (color, wear) = match kind {
        BlockKind::Wall | BlockKind::Hatch => (WALL_COLOR, WALL_WEAR),
        BlockKind::Window => (vec3(0.2, 0.75, 0.9), 0.0),
        // Without a picture.
        BlockKind::Screen => (vec3(0.17, 0.18, 0.21), 0.4),
        BlockKind::Cover => (vec3(0.5, 0.44, 0.3), WALL_WEAR),
        BlockKind::Furniture | BlockKind::Machine | BlockKind::Breach => {
            (vec3(0.45, 0.33, 0.2), 0.36)
        }
    };
    (kind.shown_height(), color, wear)
}

/// How far the view is usually turned: up on screen is halfway between the bow and
/// starboard, so the bow points to the upper left.
pub const CAMERA_YAW: f32 = -FRAC_PI_4;
/// Narrow, so the view is nearly parallel but the megastructure keeps some depth.
pub const CAMERA_FOV: f32 = 0.35;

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
        Self::wide(focus, half_height, elevation, yaw, aspect, CAMERA_FOV)
    }

    /// The same, but sees `fov` radians from the bottom to the top. Wider views are from closer, and have more depth.
    pub fn wide(
        focus: Vec3,
        half_height: f32,
        elevation: f32,
        yaw: f32,
        aspect: f32,
        fov: f32,
    ) -> Self {
        let distance = half_height / (fov * 0.5).tan();
        let up_screen = Vec2::from_angle(yaw).rotate(Vec2::Y);
        let (sin, cos) = elevation.sin_cos();
        let eye = focus + (-up_screen * cos).extend(sin) * distance;
        let view = glam::camera::rh::view::look_at_mat4(eye, focus, (up_screen * sin).extend(cos));
        let proj = glam::camera::rh::proj::directx::perspective(
            fov,
            aspect,
            distance * 0.2,
            distance + 1500.0,
        );
        Self { eye, view_proj: proj * view }
    }

    fn beyond(&self, ndc: Vec2) -> Vec3 {
        self.view_proj.inverse().project_point3(ndc.extend(0.5))
    }

    /// The direction from the camera to what is at a screen position.
    pub fn ray(&self, ndc: Vec2) -> Vec3 {
        (self.beyond(ndc) - self.eye).normalize()
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::*;
    use glam::vec2;

    #[test]
    fn rays_invert_projection() {
        // Straight down is the case where a careless up vector breaks.
        for elevation in [0.6, FRAC_PI_2] {
            let camera = Camera::new(vec3(3.0, -2.0, EYE_HEIGHT), 8.0, elevation, CAMERA_YAW, 1.6);
            let point = vec2(3.0, 1.0);
            let ndc = camera.view_proj.project_point3(point.extend(EYE_HEIGHT));
            let ray = camera.ray(ndc.truncate());
            let hit = camera.eye + ray * ((EYE_HEIGHT - camera.eye.z) / ray.z);
            assert!(hit.truncate().distance(point) < 1e-2);
            assert!(ndc.x < 0.0 && ndc.y > 0.0, "the bow points up and left");
        }
    }

    #[test]
    fn floors_cover_exactly_their_shape() {
        let mut scene = Scene::default();
        let shape =
            [vec2(0.0, 0.0), vec2(5.0, 0.0), vec2(6.0, 2.0), vec2(3.0, 4.0), vec2(0.0, 3.0)];
        scene.add_floor(&shape, 0.0, Finish::default(), None, Layer::Ship);
        // By how much they overlap, twice.
        let size = |i: &Instance| (i.size.x - 0.016) * (i.size.y - 0.016) * 0.5;
        let area: f32 = scene.wedges.iter().map(size).sum();
        assert!((area - 18.5).abs() < 0.01, "{area}");
    }

    #[test]
    fn bent_walls_go_from_one_end_to_the_other() {
        let layout = Layout::demo();
        let mut bent = layout.segments().filter(|(_, segment)| segment.bend != 0.0);
        let segment = bent.next().unwrap().1;
        let wall = wall(segment, 0.0, 1.0, Vec3::ONE, 0.0, Layer::Ship);
        for (end, side) in segment.ends.iter().zip([-0.5, 0.5]) {
            // As in the shader.
            let (sin, cos) = (side * wall.bend).sin_cos();
            let radius = wall.size.x / wall.bend;
            let own = vec3(sin * radius, radius - cos * radius, 0.0);
            let at = wall.pos + Quat::from_array(wall.rotation) * own;
            assert!(at.truncate().distance(*end) < 1e-3, "{at} and {end}");
        }
    }

    #[test]
    fn decks_above_hide_and_decks_below_do_not() {
        let on = |deck| Viewer {
            deck,
            floor_z: Layout::deck_z(deck),
            eye: Vec3::ZERO,
            camera: Vec3::ZERO,
            yaw: 0.0,
        };
        assert_eq!([0, 1].map(|d| on(0).deck_opacity(d)), [1.0, 1.0]);
        assert_eq!([0, 1].map(|d| on(1).deck_opacity(d)), [0.0, 1.0]);
    }
}
