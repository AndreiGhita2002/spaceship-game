//! What is between two points, in 3D and for everything in the world. Sight, aiming, bullets and noises all ask here,
//! so they agree. What never changes is sorted into a grid once (`Solids`), and nothing is made for each question.

use engine::{Entity, Join};
use glam::{Vec2, Vec3, Vec3Swizzles};

use crate::{
    BlockKind, Condition, DECK_HEIGHT, Door, DoorKind, Frame, Hatch, Layout, OUTER_RUN,
    OUTER_WIDTH, OuterKind, OuterShape, Place, RoofShape, Slat, Stairs, StairsKind, Toughness,
    Tunnels, Walls, World, entities::Plan, geom::ray_circle, shapes,
};

/// Of the grid, in metres.
const CELL: f32 = 2.0;
/// Things on roofs that are narrower than this hide nobody, in metres.
const NARROW: f32 = 0.6;
/// Those who are low keep their heads down, so low walls hide them as if they were this high, in metres. That is
/// higher than the eyes of people, so on the same floor it is always enough. From further up, people look over it.
const HIDING: f32 = 1.75;
/// How far eyes are above the feet, in metres.
const EYES: f32 = 1.2;
/// How far above the feet the middle of those is who may stand somewhere, in metres.
const CHEST: f32 = 1.1;
/// How far above the feet the lowest part of a body is that others look for, in metres.
const SHINS: f32 = 0.3;
/// How thick surfaces are that ships and debris bump into, in metres.
pub(crate) const SURFACE_DEPTH: f32 = 1.0;

/// What a line stands for, which decides what is in its way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Line {
    /// Windows and clutter are not in the way, and stairs have gaps to look through.
    Sight(Cover),
    /// Goes past everything on one ship, for its own turrets.
    Shot { past: Option<Entity> },
    /// What the cursor covers, as it is drawn: ships without their roof and the upper part of their walls for those
    /// on this deck of them, and closed for all others.
    Point { open: Option<(Entity, usize)> },
    /// Only walls. For floors, see `Space::floors`.
    Sound,
}

/// What low walls do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cover {
    /// Everyone sees over them.
    Low,
    /// They hide what is behind them.
    Real,
    /// They hide someone who wants to hide.
    Hiding,
}

/// What a line got to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Met {
    pub distance: f32,
    /// What it belongs to. `None` is something in the surroundings, like a column.
    pub on: Option<Entity>,
    /// The deck on the side that the line came from, or `Layout::ROOF`.
    pub deck: usize,
    pub what: Thing,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Thing {
    /// Its number, as in `Target::Segment`.
    Segment(usize),
    /// A machine or clutter.
    Block(Slat),
    /// Or a door.
    Hatch,
    Floor,
    /// Where people can walk on it.
    Roof,
    /// Steep parts of a roof, and things on it.
    OnRoof,
    Surroundings,
}

/// Something upright on a deck.
#[derive(Clone, Debug, PartialEq)]
struct Upright {
    deck: usize,
    kind: BlockKind,
    shape: Slat,
    bottom: f32,
    /// How high it is, if that isn't the same for all of its kind.
    height: Option<f32>,
    /// The number and toughness of segments of walls.
    segment: Option<(usize, Toughness)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Item {
    Upright(u32),
    /// Of the roof.
    Face(u32),
    Standing(u32),
    /// The number of a door that opens by itself.
    Door(u32),
}

/// Everything in the way on one structure, in a grid.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Solids {
    uprights: Vec<Upright>,
    /// Doorways, and the deck that each is on.
    doors: Vec<(usize, Slat)>,
    /// Around everything.
    min: Vec3,
    max: Vec3,
    size: [usize; 2],
    /// Where each cell starts in `items`, and where the last one ends.
    starts: Vec<u32>,
    items: Vec<Item>,
}

impl Solids {
    pub fn new(
        layout: &Layout,
        roof: Option<&RoofShape>,
        outer: &[OuterShape],
        tunnels: Option<&Tunnels>,
    ) -> Self {
        let mut uprights = Vec::new();
        for (number, (deck, segment)) in layout.segments().enumerate() {
            uprights.push(Upright {
                deck,
                kind: segment.kind,
                shape: segment.shape(),
                bottom: Layout::deck_z(deck),
                height: None,
                segment: Some((number, segment.toughness())),
            });
        }
        for (deck, floor) in layout.decks.iter().enumerate() {
            let bottom = Layout::deck_z(deck);
            uprights.extend(floor.fixed().map(|block| Upright {
                deck,
                kind: block.kind,
                shape: block.shape,
                bottom,
                height: None,
                segment: None,
            }));
        }
        let furniture = layout.burrow.iter().flat_map(|burrow| &burrow.furniture);
        uprights.extend(furniture.map(|piece| Upright {
            deck: 0,
            kind: BlockKind::Furniture,
            shape: piece.shape,
            bottom: 0.0,
            height: Some(piece.kind.height()),
            segment: None,
        }));
        let around = |points: &mut dyn Iterator<Item = Vec2>| {
            points.fold((Vec2::MAX, Vec2::MIN), |(min, max), p| (min.min(p), max.max(p)))
        };
        let slat = |shape: &Slat| around(&mut shape.corners().into_iter());
        let mut all: Vec<(Item, (Vec2, Vec2))> = Vec::new();
        let mut top = if roof.is_some() { DECK_HEIGHT } else { 0.0 };
        for (i, upright) in uprights.iter().enumerate() {
            all.push((Item::Upright(i as u32), slat(&upright.shape)));
            top = top.max(upright.bottom + upright.kind.height().max(HIDING));
        }
        let doors = layout.decks.iter().enumerate();
        let doors: Vec<(usize, Slat)> =
            doors.flat_map(|(deck, floor)| floor.doors.iter().map(move |d| (deck, *d))).collect();
        for (i, (_, door)) in doors.iter().enumerate() {
            all.push((Item::Door(i as u32), slat(door)));
        }
        if let Some(roof) = roof {
            for (i, face) in roof.faces().iter().enumerate() {
                let corners = &mut face.corners.iter().map(|corner| corner.xy());
                all.push((Item::Face(i as u32), around(corners)));
                top = face.corners.iter().fold(top, |top, corner| top.max(corner.z));
            }
            for (i, item) in roof.items().iter().enumerate() {
                all.push((Item::Standing(i as u32), slat(&item.shape)));
                top = top.max(item.top);
            }
        }
        // Floors, ramps and outer stairs aren't in the grid, but inside of it.
        let hatches = layout.decks.iter().flat_map(|deck| &deck.hatches);
        let areas = hatches.map(|hatch| (hatch.ramp().min, hatch.ramp().max));
        let stairs = outer.iter().map(|way| {
            let [start, end] = way.ends();
            let corners =
                [start, end].map(|along| [way.at(along, 0.0), way.at(along, OUTER_WIDTH)]);
            around(&mut corners.into_iter().flatten())
        });
        let hull = around(&mut layout.outline.iter().copied());
        let boxes = all.iter().map(|(_, area)| *area).chain(areas).chain(stairs);
        let (min, max) = boxes.fold(hull, |a, b| (a.0.min(b.0), a.1.max(b.1)));
        // Walls of streets have a grid of their own.
        let walls = tunnels.iter().flat_map(|tunnels| &tunnels.walls).map(slat);
        let (min, max) = walls.fold((min, max), |a, b| (a.0.min(b.0), a.1.max(b.1)));
        if tunnels.is_some() {
            top = top.max(BlockKind::Wall.height());
        }
        let (min, max) = (min - 0.01, max + 0.01);
        let size = ((max - min) / CELL).ceil().max(Vec2::ONE).as_uvec2();
        let size = if all.is_empty() { [1, 1] } else { [size.x as usize, size.y as usize] };
        let mut cells = vec![Vec::new(); size[0] * size[1]];
        for (item, (from, to)) in all {
            let [from, to] = [from - 0.001, to + 0.001].map(|at| cell(at - min, size));
            for y in from[1]..=to[1] {
                (from[0]..=to[0]).for_each(|x| cells[y * size[0] + x].push(item));
            }
        }
        let mut starts = vec![0];
        starts.extend(cells.iter().scan(0, |sum, cell| {
            *sum += cell.len() as u32;
            Some(*sum)
        }));
        let bottom = Layout::deck_z(layout.decks.len().saturating_sub(1));
        Self {
            uprights,
            doors,
            min: min.extend(bottom - SURFACE_DEPTH - 0.01),
            max: max.extend(top + 0.01),
            size,
            starts,
            items: cells.concat(),
        }
    }
}

fn cell(at: Vec2, size: [usize; 2]) -> [usize; 2] {
    let at = at / CELL;
    [(at.x.max(0.0) as usize).min(size[0] - 1), (at.y.max(0.0) as usize).min(size[1] - 1)]
}

/// Everything in the world, as it is now. See `World::space`.
pub struct Space<'a> {
    world: &'a World,
    base: Frame,
    pieces: Vec<Piece<'a>>,
}

struct Piece<'a> {
    on: Entity,
    /// Ships only have thin floors, but surfaces are solid.
    is_ship: bool,
    /// Where it is, and the direction of its X axis.
    pos: Vec3,
    turn: Vec2,
    plan: &'a Plan,
    walls: Option<&'a Walls>,
    doors: Vec<(usize, &'a Door)>,
    /// Of streets, by their numbers. There can be hundreds, so `Tunnels` knows where they are.
    street_doors: Vec<Option<&'a Door>>,
    /// The same for those that open by themselves, which are in the grid.
    automatic: Vec<Option<&'a Door>>,
}

impl World {
    /// For asking what is between points relative to `base`.
    pub fn space(&self, base: &Frame) -> Space<'_> {
        let entities = &self.entities;
        let structures = (&entities.frames, &entities.structures).join();
        let mut pieces: Vec<Piece> = structures
            .map(|(on, (frame, structure))| {
                let frame = frame.seen_from(base);
                let burrow = structure.layout.burrow.as_ref();
                Piece {
                    on,
                    is_ship: entities.ships.has(on),
                    pos: frame.pos,
                    turn: Vec2::from_angle(frame.heading),
                    plan: structure,
                    walls: entities.walls.get(on),
                    doors: Vec::new(),
                    street_doors: vec![None; burrow.map_or(0, |burrow| burrow.doors.len())],
                    automatic: vec![None; structure.solids.doors.len()],
                }
            })
            .collect();
        for (_, (door, place)) in (&entities.doors, &entities.places).join() {
            let Some(piece) = pieces.iter_mut().find(|piece| piece.on == place.on) else {
                continue;
            };
            let doors = match door.kind {
                DoorKind::Hatch(_) => {
                    piece.doors.push((place.deck, door));
                    continue;
                }
                DoorKind::Street(_) => &mut piece.street_doors,
                DoorKind::Automatic(_) => &mut piece.automatic,
            };
            if let Some(there) = doors.get_mut(door.number as usize) {
                *there = Some(door);
            }
        }
        Space { world: self, base: *base, pieces }
    }

    /// Which deck of a ship someone looks into from above, as they are on it and not on its outside.
    pub fn open_deck(&self, person: Entity) -> Option<(Entity, usize)> {
        let place = self.entities.places[person];
        let outside = self.is_outside_ship(person) || self.entities.bodies[person].is_overboard();
        (!outside).then_some((place.on, place.deck))
    }
}

impl World {
    /// Where someone looks from, relative to what they are on.
    pub fn eyes(&self, person: Entity) -> Vec3 {
        self.entities.places[person].pos.extend(self.feet_z(person) + EYES)
    }

    /// Is any part of someone in sight, no matter where `person` looks? `space` is made when it is needed.
    pub(crate) fn has_in_sight<'a>(
        &'a self,
        person: Entity,
        other: Entity,
        cover: Cover,
        space: &mut Option<Space<'a>>,
    ) -> bool {
        let (here, there) = (self.entities.places[person], self.entities.places[other]);
        let (plan, pose) = (&self.entities.anatomies[other], self.pose(other, 0.0));
        let root = plan.root();
        // Those who lie on the floor aren't in it.
        let low = pose.floor.min(self.feet_z(other)) + 0.1;
        let points = [
            pose.at(plan, root.tip),
            pose.at(plan, root.joint.midpoint(root.tip)),
            there.pos.extend(self.feet_z(other) + SHINS),
        ];
        let frames = &self.entities.frames;
        let space = space.get_or_insert_with(|| self.space(&frames[here.on]));
        let eyes = self.eyes(person);
        points.into_iter().any(|at| {
            let at = frames[there.on].to_world(at.with_z(at.z.max(low)));
            space.is_clear(eyes, frames[here.on].to_local(at), Line::Sight(cover))
        })
    }

    /// Would someone see this player or enemy, if they looked there? For what the client shows, by the same rules
    /// as enemies.
    pub fn could_see(&self, person: Entity, other: Entity) -> bool {
        self.has_in_sight(person, other, Cover::Low, &mut None)
    }

    /// Would someone see the chest of whoever stands at `to`, if they stood at `from` and looked there? `space` can be
    /// relative to anything.
    pub(crate) fn would_see(&self, person: Entity, from: Place, to: Place, space: &Space) -> bool {
        let sight = self.entities.anatomies[person].senses.sight;
        let (eyes, chest) =
            (self.position(from) + Vec3::Z * EYES, self.position(to) + Vec3::Z * CHEST);
        let at = |at: Vec3| space.base.to_local(at);
        eyes.distance(chest) < sight
            && space.is_clear(at(eyes), at(chest), Line::Sight(Cover::Real))
    }
}

impl Space<'_> {
    /// Only one structure.
    pub fn only(mut self, on: Entity) -> Self {
        self.pieces.retain(|piece| piece.on == on);
        self
    }

    /// The first thing on the way, up to `max` metres. `dir` must be normalised.
    pub fn cast(&self, from: Vec3, dir: Vec3, max: f32, line: Line) -> Option<Met> {
        let mut closest: Option<Met> = None;
        let mut reach = max;
        for piece in &self.pieces {
            if let Some(met) = piece.cast(from, dir, reach, line) {
                reach = met.distance;
                closest = Some(met);
            }
        }
        if matches!(line, Line::Sight(_) | Line::Shot { .. })
            && let Some(distance) = self.surroundings(from, dir, reach)
        {
            let what = Thing::Surroundings;
            closest = Some(Met { distance, on: None, deck: 0, what });
        }
        closest
    }

    /// How far someone sees in a direction at the same height, up to `max` metres. Only walls count.
    pub fn level(&self, from: Vec3, dir: Vec2, max: f32, cover: Cover) -> f32 {
        let dir = dir.extend(0.0);
        self.pieces.iter().fold(max, |max, piece| {
            piece.cast(from, dir, max, Line::Sight(cover)).map_or(max, |met| met.distance)
        })
    }

    /// Is nothing in between? What is right at the end doesn't count.
    pub fn is_clear(&self, from: Vec3, to: Vec3, line: Line) -> bool {
        const END: f32 = 0.05;
        let (dir, distance) = (to - from).normalize_and_length();
        distance <= END || self.cast(from, dir, distance - END, line).is_none()
    }

    /// How many floors and ceilings are between two points.
    pub fn floors(&self, from: Vec3, to: Vec3) -> u32 {
        let (dir, distance) = (to - from).normalize_and_length();
        let count = |piece: &Piece| {
            let (from, dir) = piece.own(from, dir);
            let floors = piece.planes(from, dir).filter(|(far, _)| *far < distance);
            floors.count() as u32
        };
        self.pieces.iter().map(count).sum()
    }

    /// Distance to obstacles, debris and so on, if they are closer than `max`.
    fn surroundings(&self, from: Vec3, dir: Vec3, max: f32) -> Option<f32> {
        let from = self.base.to_world(from);
        let dir = self.base.turn_to_world(dir.xy()).extend(dir.z);
        let entities = &self.world.entities;
        let flat = dir.xy().length();
        let mut closest = max;
        if flat > 1e-5 {
            let across = dir.xy() / flat;
            for column in entities.columns.values() {
                let far = ray_circle(from.xy(), across, column.pos, column.radius);
                closest = far.map_or(closest, |far| closest.min(far / flat));
            }
        }
        if let Some(wall) = self.world.biome.wall().filter(|wall| dir.x > 1e-5 && from.x <= *wall) {
            closest = closest.min((wall - from.x) / dir.x);
        }
        for obstacle in entities.obstacles.values() {
            let far = obstacle.shape.raycast_box(from, dir, obstacle.bottom, obstacle.top);
            let Some(far) = far.filter(|far| *far < closest) else { continue };
            // Streets are dug into them, and have walls of their own.
            let at = self.base.to_local(from + dir * (far + 0.01));
            let in_street = self.pieces.iter().any(|piece| {
                piece.plan.tunnels.is_some() && piece.is_in_street(piece.own(at, dir).0)
            });
            if !in_street {
                closest = far;
            }
        }
        for debris in entities.debris.values() {
            closest = debris.raycast(from, dir).map_or(closest, |far| closest.min(far));
        }
        (closest < max).then_some(closest)
    }
}

impl Piece<'_> {
    /// Into its own space.
    fn own(&self, from: Vec3, dir: Vec3) -> (Vec3, Vec3) {
        let back = Vec2::new(self.turn.x, -self.turn.y);
        let from = from - self.pos;
        (back.rotate(from.xy()).extend(from.z), back.rotate(dir.xy()).extend(dir.z))
    }

    fn cast(&self, from: Vec3, dir: Vec3, max: f32, line: Line) -> Option<Met> {
        if line == (Line::Shot { past: Some(self.on) }) {
            return None;
        }
        let (from, dir) = self.own(from, dir);
        let solids = &self.plan.solids;
        // Most lines are nowhere near most things.
        let (mut near, mut far) = (0.0_f32, max);
        for axis in 0..3 {
            if dir[axis].abs() < 1e-8 {
                if from[axis] < solids.min[axis] || from[axis] > solids.max[axis] {
                    return None;
                }
                continue;
            }
            let a = (solids.min[axis] - from[axis]) / dir[axis];
            let b = (solids.max[axis] - from[axis]) / dir[axis];
            (near, far) = (near.max(a.min(b)), far.min(a.max(b)));
        }
        if near > far {
            return None;
        }

        let mut ray = Ray { from, dir, line, closest: None, reach: max };
        // Those on a deck don't see anything above it.
        let open = match line {
            Line::Point { open: Some((on, deck)) } if on == self.on => Some(deck),
            _ => None,
        };
        self.cast_flat(&mut ray, open);
        if let Some(tunnels) = &self.plan.tunnels {
            let top = ray.height(BlockKind::Wall, false);
            if let Some(far) = tunnels.raycast_box(ray.from, ray.dir, ray.reach, top) {
                ray.meet(far, Thing::Surroundings, 0);
            }
            let top = ray.height(BlockKind::Hatch, false);
            let hit = |number: usize| {
                let parts = self.street_doors[number]?.solid();
                let hits = parts.filter_map(|part| part.raycast_box(ray.from, ray.dir, 0.0, top));
                hits.reduce(f32::min)
            };
            if let Some(far) = tunnels.raycast_doors(ray.from, ray.dir, ray.reach, hit) {
                ray.meet(far, Thing::Hatch, 0);
            }
        }
        if !solids.items.is_empty() {
            self.cast_grid(&mut ray, open, near, far);
        }
        ray.closest.map(|(what, deck)| Met { distance: ray.reach, on: Some(self.on), deck, what })
    }

    /// The floors that a line crosses, and the deck on the side where it comes from.
    fn planes(&self, from: Vec3, dir: Vec3) -> impl Iterator<Item = (f32, usize)> + '_ {
        let Plan { layout, roof, .. } = self.plan;
        let decks = layout.decks.len();
        // The ceiling of the top deck.
        let ceiling = roof.is_some().then_some(Layout::ROOF);
        let all = (0..decks).chain(ceiling).filter(move |_| dir.z.abs() > 1e-6);
        all.filter_map(move |deck| {
            let far = (Layout::deck_z(deck) - from.z) / dir.z;
            let at = (from + dir * far).xy();
            let hole = |stairs: &Stairs| stairs.upper_deck == deck && stairs.rect.contains(at);
            let crosses = far >= 0.0 && self.is_floor(at) && !layout.stairs.iter().any(hole);
            let below = if deck == Layout::ROOF { 0 } else { (deck + 1).min(decks - 1) };
            crosses.then_some((far, if dir.z > 0.0 { below } else { deck }))
        })
    }

    fn is_floor(&self, at: Vec2) -> bool {
        match &self.plan.nav.grounds {
            Some(grounds) => grounds.is_floor(at, true),
            None => shapes::contains(&self.plan.layout.outline, at),
        }
    }

    /// What streets are dug into is above them too. It isn't drawn, so the cursor doesn't care.
    fn cast_ceiling(&self, ray: &mut Ray) {
        let Some(grounds) = &self.plan.nav.grounds else { return };
        let far = (BlockKind::Wall.height() - ray.from.z) / ray.dir.z;
        if far.is_finite() && far >= 0.0 && grounds.is_floor(ray.at(far).xy(), false) {
            ray.meet(far, Thing::Surroundings, 0);
        }
    }

    /// Is this place, in the space of the structure, in a street?
    fn is_in_street(&self, at: Vec3) -> bool {
        let grounds = self.plan.nav.grounds.as_ref();
        (-0.01..BlockKind::Wall.height() + 0.01).contains(&at.z)
            && grounds.is_some_and(|grounds| grounds.is_floor(at.xy(), true))
    }

    /// Floors, stairs, ramps and hatches.
    fn cast_flat(&self, ray: &mut Ray, open: Option<usize>) {
        let layout = &self.plan.layout;
        if ray.line != Line::Sound {
            // The ceiling isn't drawn, but the roof on it.
            let is_shown = |deck: usize| match open {
                Some(open) => deck != Layout::ROOF && deck >= open,
                None => true,
            };
            if !self.is_ship {
                let hull = Slat::from(layout.hull);
                let solid = match &layout.burrow {
                    Some(burrow) => &burrow.platforms[..],
                    None => std::slice::from_ref(&hull),
                };
                for solid in solid {
                    let side = solid.raycast_box(ray.from, ray.dir, -SURFACE_DEPTH, 0.0);
                    side.into_iter().for_each(|far| ray.meet(far, Thing::Floor, 0));
                }
            }
            for (far, deck) in self.planes(ray.from, ray.dir).filter(|(_, deck)| is_shown(*deck)) {
                ray.meet(far, Thing::Floor, deck);
            }
        }
        if matches!(ray.line, Line::Sight(_) | Line::Shot { .. }) {
            self.cast_ceiling(ray);
        }
        for (deck, door) in &self.doors {
            if open.is_some_and(|open| *deck < open) {
                continue;
            }
            let DoorKind::Hatch(hatch) = &door.kind else { continue };
            let floor = Layout::deck_z(*deck);
            if let Some(shape) = door.solid().next() {
                let top = floor + ray.height(BlockKind::Hatch, self.is_closed(open));
                if let Some(far) = shape.raycast_box(ray.from, ray.dir, floor, top) {
                    ray.meet(far, Thing::Hatch, *deck);
                }
            } else if door.lets_through() && ray.line != Line::Sound {
                self.cast_ramp(ray, hatch, *deck);
            }
        }
        if !matches!(ray.line, Line::Shot { .. } | Line::Point { .. }) {
            return;
        }
        for stairs in &layout.stairs {
            // Ladders are only in the way of people.
            let shown =
                open.is_none_or(|open| stairs.upper_deck >= open || stairs.upper_deck + 1 == open);
            if stairs.kind == StairsKind::Ladder || !shown {
                continue;
            }
            let length = stairs.rect.size().dot(stairs.down.abs());
            let top = Layout::deck_z(stairs.upper_deck);
            let middle = stairs.rect.center().extend(top - DECK_HEIGHT * 0.5);
            let slope = stairs.down * (-DECK_HEIGHT / length);
            let far =
                ray.slope(middle, slope).filter(|far| stairs.rect.contains(ray.at(*far).xy()));
            if let Some(far) = far {
                let lower = ray.at(far).z < middle.z;
                ray.meet(far, Thing::Floor, stairs.upper_deck + usize::from(lower));
            }
        }
        if open.is_some() {
            return;
        }
        for way in self.plan.outer.iter().filter(|way| way.kind == OuterKind::Stairs) {
            let [low, high] = way.heights();
            let ([start, end], half) = (way.ends(), OUTER_RUN * 0.5);
            let slope = way.up * ((high - low) / OUTER_RUN);
            let parts = [
                ([start, -half], low, Vec2::ZERO, way.decks[0]),
                ([-half, half], low.midpoint(high), slope, way.decks[0]),
                ([half, end], high, Vec2::ZERO, way.decks[1]),
            ];
            for ([from, to], z, slope, deck) in parts {
                let Some(far) = ray.slope(way.middle.extend(z), slope) else { continue };
                let off = ray.at(far).xy() - way.middle;
                let (along, out) = (off.dot(way.up), off.dot(way.out));
                if (from..to).contains(&along) && (0.0..OUTER_WIDTH).contains(&out) {
                    ray.meet(far, Thing::Floor, deck);
                }
            }
        }
    }

    fn cast_ramp(&self, ray: &mut Ray, hatch: &Hatch, deck: usize) {
        let far = (Layout::deck_z(deck) - ray.from.z) / ray.dir.z;
        if far.is_finite() && far >= 0.0 && hatch.ramp().contains(ray.at(far).xy()) {
            ray.meet(far, Thing::Floor, deck);
        }
    }

    /// Is it drawn with its roof? Only ships have one.
    fn is_closed(&self, open: Option<usize>) -> bool {
        open.is_none() && self.plan.roof.is_some()
    }

    /// Whatever is upright, and the roof.
    fn cast_grid(&self, ray: &mut Ray, open: Option<usize>, near: f32, far: f32) {
        let solids = &self.plan.solids;
        let (min, size) = (solids.min.xy(), solids.size);
        let start = ray.at(near).xy() - min;
        let mut at = cell(start, size);
        let mut step = [0_isize; 2];
        // How far it is to the next cell, and from there to the one after it.
        let (mut next, mut each) = ([f32::INFINITY; 2], [f32::INFINITY; 2]);
        for axis in 0..2 {
            let dir = ray.dir[axis];
            if dir.abs() > 1e-8 {
                step[axis] = if dir > 0.0 { 1 } else { -1 };
                let edge = (at[axis] + usize::from(dir > 0.0)) as f32 * CELL + min[axis];
                next[axis] = (edge - ray.from[axis]) / dir;
                each[axis] = CELL / dir.abs();
            }
        }
        loop {
            let index = at[1] * size[0] + at[0];
            let items = solids.starts[index] as usize..solids.starts[index + 1] as usize;
            for item in &solids.items[items] {
                self.cast_item(ray, open, *item);
            }
            let axis = usize::from(next[1] < next[0]);
            if next[axis] > far.min(ray.reach) {
                return;
            }
            let to = at[axis] as isize + step[axis];
            if to < 0 || to >= size[axis] as isize {
                return;
            }
            at[axis] = to as usize;
            next[axis] += each[axis];
        }
    }

    fn cast_item(&self, ray: &mut Ray, open: Option<usize>, item: Item) {
        let roof = self.plan.roof.as_ref().filter(|_| open.is_none() && ray.line != Line::Sound);
        match item {
            Item::Face(index) => {
                let Some(face) = roof.map(|roof| &roof.faces()[index as usize]) else { return };
                if let Some(far) = face.raycast(ray.from, ray.dir) {
                    let what = if face.is_walkable() { Thing::Roof } else { Thing::OnRoof };
                    ray.meet(far, what, Layout::ROOF);
                }
            }
            Item::Standing(index) => {
                let Some(item) = roof.map(|roof| &roof.items()[index as usize]) else { return };
                let is_narrow = item.shape.half.min_element() * 2.0 < NARROW;
                if is_narrow && matches!(ray.line, Line::Sight(_)) {
                    return;
                }
                if let Some(far) = item.raycast(ray.from, ray.dir) {
                    ray.meet(far, Thing::OnRoof, Layout::ROOF);
                }
            }
            Item::Door(index) => {
                // Doorways without a door are open.
                let Some(door) = self.automatic[index as usize] else { return };
                let (deck, _) = &self.plan.solids.doors[index as usize];
                if open.is_some_and(|open| *deck < open) {
                    return;
                }
                let floor = Layout::deck_z(*deck);
                let top = floor + ray.height(BlockKind::Hatch, self.is_closed(open));
                for panel in door.solid() {
                    if let Some(far) = panel.raycast_box(ray.from, ray.dir, floor, top) {
                        ray.meet(far, Thing::Hatch, *deck);
                    }
                }
            }
            Item::Upright(index) => {
                let upright = &self.plan.solids.uprights[index as usize];
                let Upright { deck, kind, shape, bottom, segment, .. } = upright;
                let closed = self.is_closed(open);
                let usual = ray.height(*kind, closed);
                let height = upright.height.filter(|_| usual > 0.0).unwrap_or(usual);
                if height <= 0.0 || open.is_some_and(|open| *deck < open) {
                    return;
                }
                let hit = |shape: &Slat, height: f32| {
                    shape.raycast_box(ray.from, ray.dir, *bottom, bottom + height)
                };
                let Some(far) = hit(shape, height).filter(|far| *far < ray.reach) else { return };
                let Some((number, toughness)) = segment else {
                    return ray.meet(far, Thing::Block(*shape), *deck);
                };
                let condition = self.walls.map_or(Condition::Whole, |w| w.of(*number, *toughness));
                if condition == Condition::Whole {
                    return ray.meet(far, Thing::Segment(*number), *deck);
                }
                let first = self.plan.layout.first_segment(*deck);
                let left = self.plan.layout.decks[*deck].segments[number - first].blocks(condition);
                let left = left.iter().filter_map(|block| {
                    let height = ray.height(block.kind, closed);
                    hit(&block.shape, height).filter(|_| height > 0.0)
                });
                if let Some(far) = left.min_by(f32::total_cmp) {
                    ray.meet(far, Thing::Segment(*number), *deck);
                }
            }
        }
    }
}

/// A line in the space of one structure, and what it met so far.
struct Ray {
    from: Vec3,
    dir: Vec3,
    line: Line,
    closest: Option<(Thing, usize)>,
    reach: f32,
}

impl Ray {
    fn at(&self, far: f32) -> Vec3 {
        self.from + self.dir * far
    }

    fn meet(&mut self, far: f32, what: Thing, deck: usize) {
        if far < self.reach {
            (self.reach, self.closest) = (far, Some((what, deck)));
        }
    }

    /// How high something is for this line. 0 is not in the way. `closed` ships have a roof on them.
    fn height(&self, kind: BlockKind, closed: bool) -> f32 {
        match self.line {
            Line::Shot { .. } => kind.height(),
            Line::Point { .. } if closed => kind.height(),
            Line::Point { .. } => kind.shown_height(),
            Line::Sight(Cover::Hiding) if kind == BlockKind::Cover => HIDING,
            Line::Sight(Cover::Real) if kind == BlockKind::Cover => kind.height(),
            Line::Sight(_) | Line::Sound if kind.blocks_sight() => kind.height(),
            Line::Sight(_) | Line::Sound => 0.0,
        }
    }

    /// Distance to a slope through a point. Bullets also hit it from below. `up` is how much higher it is a metre further along.
    fn slope(&self, through: Vec3, up: Vec2) -> Option<f32> {
        let above = self.from.z - through.z - (self.from.xy() - through.xy()).dot(up);
        let change = self.dir.z - self.dir.xy().dot(up);
        let below = matches!(self.line, Line::Shot { .. }) && change > 1e-6 && above <= 0.0;
        (below || change < -1e-6 && above >= 0.0).then(|| above / -change)
    }
}

#[cfg(test)]
mod tests {
    use glam::vec3;

    use super::*;
    use crate::{Block, Rng};

    /// All blocks one after the other, without the grid.
    fn slowly(world: &World, on: Entity, from: Vec3, dir: Vec3) -> f32 {
        let structure = &world.entities.structures[on];
        let decks = 0..structure.layout.decks.len();
        let blocks = decks.flat_map(|deck| {
            let blocks: Vec<Block> = world.blocks(on, deck);
            blocks.into_iter().filter_map(move |block| {
                let floor = Layout::deck_z(deck);
                block.shape.raycast_box(from, dir, floor, floor + block.kind.height())
            })
        });
        let roof = structure.roof.as_ref().and_then(|roof| roof.raycast(from, dir));
        blocks.chain(roof).fold(f32::INFINITY, f32::min)
    }

    #[test]
    fn the_grid_finds_the_same_as_looking_at_everything() {
        let mut world = World::demo(3);
        let on = world.spawn.on;
        for (i, health) in world.entities.walls[on].0.iter_mut().enumerate() {
            *health = [*health, 40, 0][i % 3];
        }
        let space = world.space(&world.entities.frames[on]).only(on);
        let mut rng = Rng(4);
        let mut hits = 0;
        for _ in 0..20000 {
            let mut any = |size: Vec3| {
                vec3(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.range(-1.0, 1.0)) * size
            };
            let from = any(vec3(12.0, 16.0, 6.0));
            let Some(dir) = any(vec3(1.0, 1.0, 0.4)).try_normalize() else { continue };
            let slow = slowly(&world, on, from, dir);
            let met = space.cast(from, dir, 1e4, Line::Shot { past: None });
            let fast = met.map_or(f32::INFINITY, |met| met.distance);
            match met.map(|met| met.what) {
                // Those aren't in the other one.
                Some(Thing::Floor | Thing::Hatch | Thing::Surroundings) => {
                    assert!(fast < slow + 1e-3, "{from} {dir}: {fast} and {slow}");
                }
                _ => {
                    hits += 1;
                    let same = slow == fast || (slow - fast).abs() < 1e-2;
                    assert!(same, "{from} {dir}: {fast} and {slow}, {met:?}");
                }
            }
        }
        assert!(hits > 5000, "{hits}");
    }

    #[test]
    fn nothing_gets_through_floors_and_roofs() {
        let world = World::demo(3);
        let on = world.spawn.on;
        let space = world.space(&world.entities.frames[on]);
        let shape = &world.entities.structures[on].layout.outline;
        let mut rng = Rng(9);
        for _ in 0..5000 {
            let pos = Vec2::new(rng.range(-5.5, 5.5), rng.range(-9.5, 9.0));
            if shapes::nearest(shape, pos).distance > -0.3 {
                continue;
            }
            for (from, to) in [(8.0, 1.0), (1.0, 8.0), (-3.0, -1.0)] {
                let [from, to] = [from, to].map(|z| pos.extend(z));
                let hole = world.entities.structures[on].layout.stairs_at(0, pos).is_some();
                for line in [Line::Shot { past: None }, Line::Sight(Cover::Low)] {
                    let open = space.is_clear(from, to, line);
                    assert!(!open || hole && from.z < 0.0, "{from} to {to}, {line:?}");
                }
            }
        }
    }
}
