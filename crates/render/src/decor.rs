//! Decorations: pipes, vents and other things on the walls and floors of ships that nothing in the game
//! depends on. The sim doesn't know them. Every client makes the same ones from the seed of the
//! `Layout`, and shows as many as the `Detail` setting says. All of them are placeholders.
//!
//! Those of streets are in `street_decor.rs`.
//!
//! They must never matter to players: thin, and nothing that looks like cover or hides anything.

use std::sync::Arc;

use glam::{IVec2, Vec2, Vec3, vec2, vec3};
use sim::{
    BlockKind, Condition, Entity, Layout, Rng, Room, RoomKind, Segment, Slat, Structure,
    WALL_THICKNESS, World,
};

use crate::{
    scene::{Instance, Layer, Viewer, instance, worn},
    street_decor::{self, Made},
    street_lamps::Drip,
};

/// How many decorations to show. Each has all of those before it, so nothing moves when it changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Detail {
    Off,
    Low,
    #[default]
    Medium,
    High,
}

impl Detail {
    pub const ALL: [Self; 4] = [Self::Off, Self::Low, Self::Medium, Self::High];

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

/// Nothing sticks out of walls or floors further than this, in metres.
const THICKEST: f32 = 0.14;
/// The top of walls as players see them, see `BlockKind::shown_height`.
const WALL_TOP: f32 = 1.3;
/// Of streets, only those close to the player are shown. It is worked out again whenever they get to another square of this
/// size.
const PART: f32 = 8.0;
/// Tries for each square metre of floor.
const FLOOR_TRIES: f32 = 0.35;

#[derive(Clone)]
struct Decoration {
    /// The least detail that shows it.
    detail: Detail,
    /// Is it a cylinder, and not a box?
    round: bool,
    /// The one it hangs on, among those of the deck. It is gone when that is damaged.
    segment: Option<usize>,
    /// Only makes sense on walls that are cut off.
    on_top: bool,
    /// On the hull, so people outside see it too.
    outside: bool,
    /// On the roof, which is only there when the ship is closed.
    closed: bool,
    /// In the space of the ship, but at the height of its deck.
    shape: Instance,
}

/// What there is in a kind of room. Placeholders, for Iulia to replace.
struct Recipe {
    /// Along all walls, above each other: height, thickness and colour.
    pipes: &'static [(f32, f32, Vec3)],
    /// How likely these are on each segment of wall.
    vents: f32,
    boxes: f32,
    /// How likely each try is to put a plate on the floor.
    plates: f32,
}

const COPPER: Vec3 = vec3(0.5, 0.3, 0.18);
const STEEL: Vec3 = vec3(0.45, 0.47, 0.5);
const PAINTED: Vec3 = vec3(0.5, 0.2, 0.15);
const DARK: Vec3 = vec3(0.09, 0.09, 0.1);

fn recipe(kind: RoomKind) -> Recipe {
    let (pipes, vents, boxes, plates): (&[(f32, f32, Vec3)], _, _, _) = match kind {
        RoomKind::Corridor => (&[(1.05, 0.09, STEEL), (0.9, 0.06, COPPER)], 0.25, 0.15, 0.3),
        RoomKind::Bridge => (&[(0.12, 0.07, STEEL)], 0.15, 0.3, 0.2),
        RoomKind::Engineering => {
            (&[(1.0, 0.13, COPPER), (0.8, 0.1, STEEL), (0.64, 0.06, PAINTED)], 0.2, 0.5, 0.7)
        }
        RoomKind::LifeSupport => {
            (&[(0.95, 0.13, STEEL), (0.75, 0.13, STEEL), (0.6, 0.05, COPPER)], 0.6, 0.2, 0.5)
        }
        RoomKind::Gunnery => (&[(0.2, 0.1, PAINTED), (1.1, 0.05, STEEL)], 0.1, 0.4, 0.3),
        RoomKind::Medbay => (&[(1.1, 0.05, STEEL)], 0.35, 0.2, 0.1),
        RoomKind::Quarters => (&[(1.12, 0.05, COPPER)], 0.2, 0.1, 0.0),
        RoomKind::Cargo => (&[(1.05, 0.1, PAINTED), (0.12, 0.08, STEEL)], 0.15, 0.2, 0.5),
        // Connections for whatever will be there.
        RoomKind::EmptySystem => (&[(0.3, 0.1, COPPER), (1.05, 0.06, STEEL)], 0.1, 0.6, 0.2),
    };
    Recipe { pipes, vents, boxes, plates }
}

/// Collects those of one deck.
struct Maker<'a> {
    layout: &'a Layout,
    deck: usize,
    made: Vec<Decoration>,
}

/// One side of a segment.
#[derive(Clone, Copy)]
struct Side<'a> {
    number: usize,
    segment: &'a Segment,
    left: bool,
}

/// The same for streets, which are all on one deck.
fn make_all(structure: &Structure) -> Vec<Vec<Decoration>> {
    if structure.tunnels.is_none() {
        return make(&structure.layout);
    }
    let made =
        street_decor::make(structure).into_iter().map(|Made { detail, round, shape }| Decoration {
            detail,
            round,
            segment: None,
            on_top: false,
            outside: false,
            closed: false,
            shape,
        });
    vec![made.collect()]
}

/// All decorations of a ship, by deck.
fn make(layout: &Layout) -> Vec<Vec<Decoration>> {
    let decks = 0..layout.decks.len();
    let mut made: Vec<_> =
        decks.map(|deck| Maker { layout, deck, made: Vec::new() }.run()).collect();
    let details = [Detail::Low, Detail::Medium, Detail::High].into_iter().cycle();
    let plates = crate::roof::plates(layout).into_iter().zip(details);
    let plates = plates.map(|(shape, detail)| Decoration {
        detail,
        round: false,
        segment: None,
        on_top: false,
        outside: true,
        closed: true,
        shape,
    });
    if let Some(deck) = made.first_mut() {
        deck.extend(plates);
    }
    made
}

impl<'a> Maker<'a> {
    fn run(mut self) -> Vec<Decoration> {
        let deck = &self.layout.decks[self.deck];
        for (number, segment) in deck.segments.iter().enumerate() {
            if segment.kind != BlockKind::Wall {
                continue;
            }
            for left in [true, false] {
                let side = Side { number, segment, left };
                let at = segment.middle() + side.out() * 0.4;
                let rng = self.rng(number * 2 + usize::from(left));
                match deck.room_at(at) {
                    Some(room) => self.inside(side, room, rng),
                    None if segment.hull && !self.layout.covers(at) => self.outside(side, rng),
                    None => {}
                }
            }
            if !deck.rooms.is_empty() {
                self.cable(Side { number, segment, left: true });
            }
        }
        for (number, room) in deck.rooms.iter().enumerate() {
            let rng = self.rng(1 << 20 | number);
            self.floor(room, rng);
        }
        self.made
    }

    /// Each place has its own numbers, so that changing one leaves the others as they are.
    fn rng(&self, place: usize) -> Rng {
        Rng::of(self.layout.seed, (self.deck as u64) << 32 | place as u64)
    }

    fn on_wall(&mut self, detail: Detail, side: Side, at: Vec2, size: Vec3, look: (Vec3, Layer)) {
        let shape = side.place(at, size, look);
        let segment = Some(side.number);
        self.made.push(Decoration {
            detail,
            round: false,
            segment,
            on_top: false,
            outside: false,
            closed: false,
            shape,
        });
    }

    fn inside(&mut self, side: Side, room: &Room, mut rng: Rng) {
        let deck = &self.layout.decks[self.deck];
        let Recipe { pipes, vents, boxes, .. } = recipe(room.kind);
        let panel = |panel: &sim::Panel| panel.segment == side.number && panel.left == side.left;
        if deck.panels.iter().any(panel) {
            return;
        }
        let length = side.segment.length();
        let details = [Detail::Low, Detail::Medium, Detail::High];
        for ((height, thickness, color), detail) in pipes.iter().zip(details) {
            let size = vec3(f32::INFINITY, *thickness, *thickness);
            self.on_wall(detail, side, vec2(0.0, *height), size, (*color, Layer::Ship));
            // Holds it.
            let size = vec3(0.07, thickness + 0.01, thickness + 0.07);
            self.on_wall(Detail::High, side, vec2(0.0, height - 0.035), size, (DARK, Layer::Ship));
        }
        // Below the pipes, or above those at the floor.
        let low = pipes.iter().map(|pipe| pipe.0).filter(|z| *z > 0.45).fold(WALL_TOP, f32::min);
        let bottom = if pipes.iter().any(|pipe| pipe.0 < 0.45) { 0.35 } else { 0.1 };
        let (vent, chest) = (rng.unit() < vents, rng.unit() < boxes);
        let spot = rng.range(-0.2, 0.2);
        let height = (low - bottom - 0.05).min(0.4);
        if length < 1.1 || height < 0.12 {
            return;
        }
        if vent {
            let at = vec2(spot, bottom);
            self.on_wall(Detail::Low, side, at, vec3(0.6, 0.03, height), (STEEL, Layer::Ship));
            for i in 0..3 {
                let z = bottom + height * (0.17 + 0.25 * i as f32);
                let size = vec3(0.48, 0.045, height * 0.13);
                self.on_wall(Detail::Medium, side, vec2(spot, z), size, (DARK, Layer::Ship));
            }
        } else if chest {
            let at = vec2(spot, bottom);
            let size = vec3(rng.range(0.25, 0.45), 0.11, height * rng.range(0.7, 1.0));
            self.on_wall(Detail::Medium, side, at, size, (PAINTED * 0.8, Layer::Ship));
            let colors = [vec3(0.2, 0.9, 0.4), vec3(1.0, 0.6, 0.15), vec3(0.3, 0.6, 1.0)];
            let color = colors[rng.below(3) as usize];
            let light = at + vec2(size.x * 0.25, size.z * 0.7);
            self.on_wall(Detail::High, side, light, vec3(0.04, 0.13, 0.04), (color, Layer::Glow));
        }
    }

    /// On the hull. Nothing there may look like a machine.
    fn outside(&mut self, side: Side, mut rng: Rng) {
        let machines = &self.layout.decks[self.deck].machines;
        let near = |shape: &Slat| shape.distance(side.segment.middle()) < side.segment.length();
        if machines.iter().any(|machine| near(&machine.shape)) {
            return;
        }
        let details = [Detail::Low, Detail::Medium, Detail::High];
        for detail in details {
            let size = vec3(rng.range(0.3, 0.9), rng.range(0.04, THICKEST), rng.range(0.1, 0.45));
            let room = (side.segment.length() - size.x).max(0.0) * 0.5;
            let at = vec2(rng.range(-room, room), rng.range(0.0, WALL_TOP - 0.1 - size.z));
            if rng.unit() < 0.6 {
                self.on_wall(detail, side, at, size, (STEEL * 0.8, Layer::Ship));
                self.made.last_mut().expect("it was just added").outside = true;
            }
        }
    }

    /// Along the top, which is most of what players see of walls.
    fn cable(&mut self, side: Side) {
        let segment = Some(side.number);
        for (detail, across, color) in
            [(Detail::Medium, 0.07, DARK), (Detail::High, 0.0, COPPER * 0.6)]
        {
            let size = vec3(f32::INFINITY, 0.045, 0.03);
            // Back from the surface to where it goes.
            let mut shape = side.place(vec2(0.0, WALL_TOP), size, (color, Layer::Ship));
            let back = WALL_THICKNESS * 0.5 + size.y * 0.5 - across;
            shape.pos -= (side.out() * back).extend(0.0);
            shape.size.x += side.turning() * back;
            self.made.push(Decoration {
                detail,
                round: false,
                segment,
                on_top: true,
                outside: false,
                closed: false,
                shape,
            });
        }
    }

    fn floor(&mut self, room: &Room, mut rng: Rng) {
        let deck = &self.layout.decks[self.deck];
        let min = room.outline.iter().copied().reduce(Vec2::min).unwrap_or_default();
        let max = room.outline.iter().copied().reduce(Vec2::max).unwrap_or_default();
        let tries = ((max - min).element_product() * FLOOR_TRIES) as usize;
        let mut taken: Vec<Slat> = deck.displays.iter().map(|d| d.rect.into()).collect();
        taken.extend(self.layout.stairs.iter().map(|stairs| Slat::from(stairs.rect)));
        taken.extend(deck.stations.iter().map(|station| Slat {
            middle: station.pos,
            along: Vec2::X,
            half: Vec2::splat(0.7),
        }));
        taken.extend(deck.fixed().map(|block| block.shape));
        for _ in 0..tries {
            let middle = vec2(rng.range(min.x, max.x), rng.range(min.y, max.y));
            let half = vec2(rng.range(0.25, 0.6), rng.range(0.2, 0.35));
            let (upright, chance, kind) = (rng.below(2) == 1, rng.unit(), rng.below(3));
            let shape = Slat { middle, along: if upright { Vec2::Y } else { Vec2::X }, half };
            // Twice as far as its corners, to stay out of the walls.
            let around = shape.grow(0.25).corners();
            let inside = around.iter().all(|c| deck.room_at(*c).is_some_and(|r| r == room));
            let near = |other: &Slat| other.distance(middle) < half.length() + 0.1;
            if chance > recipe(room.kind).plates || !inside || taken.iter().any(near) {
                continue;
            }
            taken.push(shape);
            let mut add = |detail, offset: f32, half: Vec2, height, color| {
                let at = middle + shape.along * offset;
                let size = (half * 2.0).extend(height);
                let plate =
                    instance(at.extend(0.0), size, shape.along.to_angle(), color, Layer::Ship);
                let shape = worn(room.finish.wear, plate);
                self.made.push(Decoration {
                    detail,
                    round: false,
                    segment: None,
                    on_top: false,
                    outside: false,
                    closed: false,
                    shape,
                });
            };
            if kind == 0 {
                add(Detail::Low, 0.0, half, 0.012, STEEL * 0.7);
            } else {
                // A grate.
                add(Detail::Low, 0.0, half, 0.008, DARK);
                let bars = (half.x * 2.0 / 0.12) as usize;
                for i in 0..bars {
                    let offset = ((i as f32 + 0.5) / bars as f32 - 0.5) * half.x * 2.0;
                    let bar = vec2(0.02, half.y);
                    add(Detail::High, offset, bar, 0.018, STEEL * 0.7);
                }
            }
        }
    }
}

impl Side<'_> {
    /// Away from the wall.
    fn out(&self) -> Vec2 {
        let left = self.segment.shape().along.perp();
        if self.left { left } else { -left }
    }

    /// How much shorter things on this side of a round wall get with each metre away from its middle.
    fn turning(&self) -> f32 {
        if self.left { self.segment.bend } else { -self.segment.bend }
    }

    /// Something that touches the wall. `at` is from the middle along the wall, and up. Its size is along
    /// the wall, out of it and up. Those that are infinitely long go from one end to the other, and
    /// follow round walls.
    fn place(&self, at: Vec2, size: Vec3, (color, layer): (Vec3, Layer)) -> Instance {
        let out = (WALL_THICKNESS + size.y) * 0.5;
        let wall = crate::scene::wall(self.segment, at.y, size.z, color, self.segment.wear, layer);
        let along = self.segment.shape().along;
        let pos = wall.pos + (self.out() * out + along * at.x).extend(0.0);
        let glows = layer == Layer::Glow;
        let wall = if glows { Instance { material: 0.0, wear: 0.0, ..wall } } else { wall };
        if size.x.is_finite() {
            return Instance { pos, size, bend: 0.0, ..wall };
        }
        let length = wall.size.x - self.turning() * out;
        Instance { pos, size: vec3(length, size.y, size.z), ..wall }
    }
}

/// One of the things that are drawn, and how the player sees it.
pub struct Shown<'a> {
    pub on: Entity,
    pub frame: usize,
    pub viewer: Viewer,
    pub structure: &'a Structure,
    /// Only from outside, see `Scene::add_hull`.
    pub hull: Option<Layer>,
}

/// What the instances depend on.
#[derive(PartialEq)]
struct Key {
    on: Entity,
    frame: usize,
    deck: usize,
    /// Of each deck.
    opacity: Vec<f32>,
    detail: Detail,
    hull: Option<Layer>,
    conditions: Vec<Condition>,
    /// In streets, which part of them the player is in.
    part: Option<IVec2>,
}

/// Those to draw right now, by which mesh they use.
#[derive(Default)]
pub struct Decorations {
    pub cubes: Vec<Instance>,
    pub cylinders: Vec<Instance>,
    /// Boxes and cylinders below the ceiling of streets, from the lowest to the highest. They are drawn in this order, as
    /// they don't cover anything by themselves.
    pub hanging: [Vec<Instance>; 2],
    /// What drips close to the player, and in which network. They are among the cubes too.
    pub drips: Vec<(Entity, Drip)>,
}

/// Remembers the decorations, as they are the same in almost every frame.
#[derive(Default)]
pub struct Decorator {
    made: Vec<(Structure, Vec<Vec<Decoration>>)>,
    keys: Vec<Key>,
    shown: Arc<Decorations>,
}

impl Decorator {
    /// Those of the last time.
    pub fn shown(&self) -> Arc<Decorations> {
        self.shown.clone()
    }

    /// Always the same `Arc` while nothing has changed.
    pub fn get(&mut self, world: &World, shown: &[Shown], detail: Detail) -> Arc<Decorations> {
        let decorated = |shown: &&Shown| {
            detail != Detail::Off
                && (shown.structure.layout.decks.iter().any(|d| !d.rooms.is_empty())
                    || shown.structure.tunnels.is_some())
        };
        let shown: Vec<&Shown> = shown.iter().filter(decorated).collect();
        let keys = shown.iter().map(|Shown { on, frame, viewer, structure, hull }| Key {
            on: *on,
            frame: *frame,
            deck: viewer.deck,
            opacity: (0..structure.layout.decks.len()).map(|d| viewer.deck_opacity(d)).collect(),
            detail,
            hull: *hull,
            conditions: world.entities.walls[*on].conditions(&structure.layout).collect(),
            part: structure
                .tunnels
                .is_some()
                .then(|| (viewer.eye.truncate() / PART).floor().as_ivec2()),
        });
        let keys: Vec<Key> = keys.collect();
        let known = self.made.len();
        self.made.retain(|(structure, _)| shown.iter().any(|shown| shown.structure == structure));
        let mut changed = self.made.len() != known || keys != self.keys;
        for shown in &shown {
            if !self.made.iter().any(|(structure, _)| structure == shown.structure) {
                self.made.push((shown.structure.clone(), make_all(shown.structure)));
                changed = true;
            }
        }
        if changed {
            let mut decorations = Decorations::default();
            for (key, shown) in keys.iter().zip(&shown) {
                let made = self.made.iter().find(|(structure, _)| structure == shown.structure);
                let decks = made.map(|(_, decks)| &decks[..]).unwrap_or_default();
                add(&mut decorations, decks, &shown.structure.layout, key);
            }
            self.shown = decorations.into();
            self.keys = keys;
        }
        self.shown.clone()
    }
}

fn add(out: &mut Decorations, decks: &[Vec<Decoration>], layout: &Layout, key: &Key) {
    for (deck, decorations) in decks.iter().enumerate() {
        let here = deck == key.deck || key.hull.is_some() || key.part.is_some();
        let is_near = |decoration: &Decoration| {
            key.part.is_none_or(|part| {
                let middle = (part.as_vec2() + 0.5) * PART;
                let range = street_decor::range(decoration.detail);
                decoration.shape.pos.truncate().distance_squared(middle) < range * range
            })
        };
        let opacity = if key.hull.is_some() { 1.0 } else { key.opacity[deck] };
        // Those below are far away and dim.
        let detail = if here { key.detail } else { key.detail.min(Detail::Low) };
        let first = layout.first_segment(deck);
        let whole = |segment: usize| key.conditions[first + segment] == Condition::Whole;
        let shown = decorations.iter().filter(|decoration| {
            decoration.detail <= detail
                && opacity > 0.0
                && (here || !decoration.on_top)
                && (key.hull.is_none() || decoration.outside)
                && (key.hull.is_some() || !decoration.closed)
                && decoration.segment.is_none_or(whole)
                && is_near(decoration)
        });
        for Decoration { shape, round, .. } in shown {
            if key.part.is_some() {
                out.drips.extend(Drip::of(shape).map(|drip| (key.on, drip)));
            }
            // Marks on walls and floors are faint themselves.
            let opacity = opacity * shape.opacity;
            let mut shape = Instance { frame: key.frame as f32, opacity, ..*shape };
            shape.pos.z += Layout::deck_z(deck);
            if let Some(hull) = key.hull {
                shape.layer = hull as u8 as f32;
            } else if !here && shape.layer == Layer::Ship as u8 as f32 {
                shape.layer = Layer::OtherDeck as u8 as f32;
            }
            let hangs = shape.layer == Layer::StreetHanging as u8 as f32;
            let meshes = match (hangs, *round) {
                (true, round) => &mut out.hanging[usize::from(round)],
                (false, true) => &mut out.cylinders,
                (false, false) => &mut out.cubes,
            };
            meshes.push(shape);
        }
    }
}

#[cfg(test)]
mod tests {
    use sim::Floorplan;

    use super::*;

    fn count(decks: &[Vec<Decoration>], detail: Detail) -> usize {
        decks.iter().flatten().filter(|decoration| decoration.detail <= detail).count()
    }

    #[test]
    fn everyone_makes_the_same_and_more_detail_adds_more() {
        let layout = Floorplan::demo().build(1).unwrap();
        let (a, b) = (make(&layout), make(&layout));
        let bytes = |decks: &[Vec<Decoration>]| -> Vec<u8> {
            let shapes = decks.iter().flatten().map(|decoration| decoration.shape);
            shapes.flat_map(|shape| bytemuck::bytes_of(&shape).to_vec()).collect()
        };
        assert_eq!(bytes(&a), bytes(&b));
        let counts = Detail::ALL.map(|detail| count(&a, detail));
        println!("{counts:?}");
        assert!(counts[0] == 0 && counts.windows(2).all(|pair| pair[0] < pair[1]), "{counts:?}");
        assert!(counts[3] < 5000);
        let other = make(&Floorplan::demo().build(2).unwrap());
        assert_ne!(bytes(&a), bytes(&other));
    }

    #[test]
    fn they_are_too_thin_to_matter() {
        for seed in 0..5 {
            let layout = Floorplan::demo().build(seed).unwrap();
            for (deck, decorations) in make(&layout).iter().enumerate() {
                for Decoration { segment, closed, shape, .. } in decorations {
                    if *closed {
                        assert!(shape.size.z <= THICKEST);
                    } else if segment.is_some() {
                        assert!(shape.size.y <= THICKEST + 0.01, "{:?}", shape.size);
                        assert!(shape.pos.z + shape.size.z < WALL_TOP + 0.05);
                    } else {
                        assert!(shape.size.z < 0.03);
                        let on_stairs = |s: &sim::Stairs| s.rect.contains(shape.pos.truncate());
                        assert!(!layout.stairs.iter().any(on_stairs), "deck {deck}");
                    }
                }
            }
        }
    }

    #[test]
    fn they_only_change_when_something_happens() {
        let mut world = World::with_ship(1, Floorplan::demo().build(1).unwrap());
        let ship = world.spawn.on;
        let mut decorator = Decorator::default();
        let mut get = |world: &World| {
            let structure = &world.entities.structures[ship];
            let viewer =
                Viewer { deck: 0, floor_z: 0.0, eye: Vec3::Z, camera: Vec3::Z * 9.0, yaw: 0.0 };
            let shown = Shown { on: ship, frame: 1, viewer, structure, hull: None };
            decorator.get(world, &[shown], Detail::High)
        };
        let first = get(&world);
        assert!(!first.cubes.is_empty());
        assert!(Arc::ptr_eq(&first, &get(&world.clone())));
        world.entities.walls[ship].0.iter_mut().for_each(|health| *health = 0);
        let after = get(&world);
        assert!(
            after.cubes.len() < first.cubes.len() && !after.cubes.is_empty(),
            "those on the floor stay"
        );
    }
}
