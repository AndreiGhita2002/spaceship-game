//! Builds ships from floorplans: finds all walls, decides what the rooms are, and lets `furnish.rs`
//! fill them.

use glam::Vec2;

use crate::{
    Choice, Corner, Deck, DeckPlan, Finish, Fitting, Floorplan, Gates, Hatch, Layout, MachineKind,
    MachineSpot, Mount, NavPoint, Opening, OpeningKind, Prop, PropKind, Rect, Rng, Roof, RoofPlace,
    RoofShape, Room, RoomKind, Segment, Slat, StationKind, StationSpot, WALL_THICKNESS, WallChoice,
    WallKind, WallMaterial,
    furnish::furnish,
    layout::{Gap, SEGMENT},
    shapes,
};

/// Points closer than this are the same, in metres. People and editors aren't more precise.
pub(crate) const SAME: f32 = 0.02;
/// Openings can be this far from their wall.
const NEAR_WALL: f32 = 0.5;
/// How often to try again with other places when something doesn't fit, before giving up.
const ATTEMPTS: u64 = 30;
/// How often to choose all rooms again until the ship has what it needs.
const DRAWS: usize = 500;
/// Of engines: along the hull and out of it.
const ENGINE: Vec2 = Vec2::new(1.8, 2.05);

/// A straight piece of an outline. Curves are many of them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Edge {
    pub ends: [Vec2; 2],
    /// Like `Segment::bend`. Not 0 for pieces of curves, which are one segment each.
    pub bend: f32,
}

impl Edge {
    pub fn along(&self) -> Vec2 {
        (self.ends[1] - self.ends[0]).normalize_or_zero()
    }

    pub fn length(&self) -> f32 {
        self.ends[0].distance(self.ends[1])
    }

    pub fn middle(&self) -> Vec2 {
        self.ends[0].midpoint(self.ends[1])
    }

    fn distance(&self, p: Vec2) -> f32 {
        let along = (p - self.ends[0]).dot(self.along()).clamp(0.0, self.length());
        p.distance(self.ends[0] + self.along() * along)
    }

    fn is_same(&self, other: &Self) -> bool {
        let same = |a: Vec2, b: Vec2| a.distance(b) < SAME;
        let ([a, b], [c, d]) = (self.ends, other.ends);
        same(a, c) && same(b, d) || same(a, d) && same(b, c)
    }
}

/// All edges of an outline, with curves cut into pieces.
pub(crate) fn trace(outline: &[Corner]) -> Vec<Edge> {
    let next = outline.iter().cycle().skip(1);
    let edges = outline.iter().zip(next).flat_map(|(corner, next)| {
        let (a, b, bend) = (corner.at, next.at, corner.bend);
        if bend.abs() < 1e-3 {
            return vec![Edge { ends: [a, b], bend: 0.0 }];
        }
        let radius = a.distance(b) * 0.5 / (bend * 0.5).sin();
        let out = (b - a).normalize_or_zero().perp();
        let center = a.midpoint(b) + out * radius * (bend * 0.5).cos();
        let count = (radius * bend / SEGMENT).round().max(1.0);
        let at = |i: f32| center + Vec2::from_angle(bend * i / count).rotate(a - center);
        let piece = |i| Edge { ends: [at(i as f32), at((i + 1) as f32)], bend: bend / count };
        (0..count as usize).map(piece).collect()
    });
    edges.collect()
}

pub(crate) fn points(edges: &[Edge]) -> Vec<Vec2> {
    edges.iter().map(|edge| edge.ends[0]).collect()
}

fn signed_area(outline: &[Vec2]) -> f32 {
    shapes::edges(outline).map(|(a, b)| a.perp_dot(b)).sum::<f32>() * 0.5
}

/// A ship that is being built, see `Floorplan::start_building`.
#[derive(Clone, Debug)]
pub struct Building {
    plan: Floorplan,
    seed: u64,
    /// How many failed so far.
    attempt: u64,
}

impl Building {
    /// Tries once, and returns the ship, or what is wrong once it gave up. That is the last time that it
    /// should be called.
    pub fn advance(&mut self) -> Option<Result<Layout, String>> {
        let Self { plan, seed, attempt } = self;
        if *attempt == 0
            && let Err(problem) = plan.check()
        {
            return Some(Err(problem));
        }
        let result = plan.attempt(*seed, Rng::of(*seed, *attempt));
        *attempt += 1;
        (result.is_ok() || *attempt >= ATTEMPTS).then_some(result)
    }
}

impl Floorplan {
    /// What is wrong with it, if anything. Furniture that doesn't fit is only found by `build`.
    pub fn problem(&self) -> Option<String> {
        self.check().err()
    }

    /// All that is wrong with its roof, as long as the hull works.
    pub fn roof_problems(&self) -> Vec<(RoofPlace, String)> {
        self.roof.problems(&points(&trace(&self.outline)))
    }

    /// Where rooms end without a wall.
    pub(crate) fn open_walls(&self, deck: usize) -> Vec<Edge> {
        let plan = &self.decks[deck];
        // Usually there are none.
        if plan.walls.iter().all(|wall| wall.kind.is_some()) {
            return Vec::new();
        }
        let walls = find_walls(plan, &trace(&self.outline));
        let chosen = choose_walls(plan, &walls).unwrap_or_default();
        let open = walls.into_iter().zip(chosen).filter(|(_, chosen)| *chosen == Some(None));
        open.map(|(wall, _)| wall).collect()
    }

    /// The hull in straight pieces.
    pub(crate) fn hull_points(&self) -> Vec<Vec2> {
        points(&trace(&self.outline))
    }

    /// How its roof will be, whatever the rooms become. It has to have no `problem`.
    pub fn roof_shape(&self) -> RoofShape {
        self.roof.shape(&points(&trace(&self.outline)))
    }

    /// Replaces its roof with one that was made up. The same seed gives the same one again.
    pub fn suggest_roof(&mut self, seed: u64) {
        self.roof = Roof::idea(&points(&trace(&self.outline)), seed);
    }

    /// Can a ship that was made from it before have its roof as well?
    pub fn fits_roof(&self, ship: &Layout) -> bool {
        points(&trace(&self.outline)) == ship.outline && self.roof_problems().is_empty()
    }

    fn check(&self) -> Result<(), String> {
        let hull = points(&trace(&self.outline));
        if hull.len() < 3 || self.decks.is_empty() {
            return Err("there has to be a hull and a deck".into());
        }
        let turns = |(i, p): (usize, &Vec2)| {
            let (next, after) = (hull[(i + 1) % hull.len()], hull[(i + 2) % hull.len()]);
            (next - *p).perp_dot(after - next)
        };
        if signed_area(&hull) <= 0.0 || hull.iter().enumerate().map(turns).any(|t| t < -1e-3) {
            return Err("the hull has to be convex and counter-clockwise".into());
        }
        for (number, deck) in self.decks.iter().enumerate() {
            for (i, room) in deck.rooms.iter().enumerate() {
                let fail = |what| Err(format!("room {i} on deck {number} {what}"));
                let edges = trace(&room.outline);
                let outline = points(&edges);
                if outline.len() < 3 || signed_area(&outline) <= 0.0 {
                    return fail("has to be counter-clockwise");
                }
                if !room.can_be.iter().all(|choice| choice.weight > 0.0 && choice.weight < 1e6) {
                    return fail("needs weights above 0");
                }
                let out = |p: &Vec2| shapes::nearest(&hull, *p).distance;
                if outline.iter().any(|p| out(p) > SAME) {
                    return fail("sticks out of the hull");
                }
                // Then there would be two walls right next to each other.
                let hull_edges = trace(&self.outline);
                let beside = |edge: &Edge| {
                    let points = [edge.ends[0], edge.middle(), edge.ends[1]];
                    let on_hull = |hull: &Edge| points.iter().all(|p| hull.distance(*p) < SAME);
                    points.iter().all(|p| out(p).abs() < 0.2) && !hull_edges.iter().any(on_hull)
                };
                // Straight across a curve, or the other way around.
                let differs = |(a, b): (&Corner, &Corner)| {
                    let same = |p: &Corner, q: &Corner| p.at.distance(q.at) < SAME;
                    let next = self.outline.iter().cycle().skip(1);
                    let mut hull = self.outline.iter().zip(next);
                    hull.any(|(c, d)| same(a, c) && same(b, d) && (a.bend - c.bend).abs() > 1e-3)
                };
                let mut corners = room.outline.iter().zip(room.outline.iter().cycle().skip(1));
                if edges.iter().any(beside) || corners.any(differs) {
                    return fail("doesn't follow the hull exactly");
                }
            }
        }
        let mounts = || self.decks.iter().flat_map(|deck| &deck.mounts);
        for opening in self.decks.iter().flat_map(|deck| &deck.openings) {
            if let OpeningKind::Screen { camera, .. } = opening.kind
                && !mounts().any(|mount| mount.kind == MachineKind::Camera(camera))
            {
                let at = opening.at;
                return Err(format!("the screen at {at} shows camera {camera}, which isn't there"));
            }
        }
        for (i, mount) in mounts().enumerate() {
            let numbered = matches!(mount.kind, MachineKind::Camera(_) | MachineKind::Turret(_));
            if numbered && mounts().skip(i + 1).any(|other| other.kind == mount.kind) {
                return Err(format!("there is more than one {:?}", mount.kind));
            }
        }
        for mut fitting in self.decks.iter().flat_map(|deck| deck.fittings.iter().copied()) {
            let at = fitting.at();
            if !fitting.shape().corners().iter().all(|p| shapes::contains(&hull, *p)) {
                return Err(format!("what is at {at} sticks out of the hull"));
            }
            if let Some(number) = fitting.turret().copied()
                && !mounts().any(|mount| mount.kind == MachineKind::Turret(number))
            {
                return Err(format!("what is at {at} is for turret {number}, which isn't there"));
            }
            if let Fitting::Machine(MachineSpot { kind, .. }) = fitting
                && !matches!(kind, MachineKind::Battery | MachineKind::LifeSupport)
            {
                return Err(format!("the {kind:?} at {at} can't be in a room"));
            }
        }
        for stairs in &self.stairs {
            if stairs.upper_deck + 1 >= self.decks.len() {
                return Err("there are stairs without a deck below".into());
            }
            if !stairs.rect.corners().iter().all(|p| shapes::contains(&hull, *p)) {
                return Err("there are stairs outside of the hull".into());
            }
        }
        if let Some((_, problem)) = self.outer_problems().into_iter().next() {
            return Err(problem);
        }
        self.roof_problems().into_iter().next().map_or(Ok(()), |(_, problem)| Err(problem))
    }

    /// Makes a ship. The same seed always makes the same one, and others have different rooms.
    pub fn build(&self, seed: u64) -> Result<Layout, String> {
        let mut building = self.start_building(seed);
        loop {
            if let Some(result) = building.advance() {
                return result;
            }
        }
    }

    /// Like `build`, but in small parts, for programs that have to do other things in between.
    pub fn start_building(&self, seed: u64) -> Building {
        Building { plan: self.clone(), seed, attempt: 0 }
    }

    /// Only the segments of wall, for each deck. That is much quicker than `build`, and also works when
    /// things don't fit into rooms or can't be reached. They are the same ones for every seed, but
    /// their `WallKind` and `wear` can depend on what rooms become.
    pub fn walls(&self) -> Result<Vec<Vec<Segment>>, String> {
        self.check()?;
        let rooms = self.decks.iter().flat_map(|deck| &deck.rooms);
        let kinds =
            rooms.map(|room| room.can_be.first().map_or(RoomKind::Corridor, |c| c.kind)).collect();
        Ok(self.decks(kinds)?.into_iter().map(|deck| deck.segments).collect())
    }

    fn attempt(&self, seed: u64, mut rng: Rng) -> Result<Layout, String> {
        let decks = self.decks(self.choose_rooms(&mut rng)?)?;
        let hull = points(&trace(&self.outline));
        let mut layout = Layout { seed, ..Layout::new(hull, decks) };
        layout.stairs = self.stairs.clone();
        layout.outer_ways = self.outer_ways.clone();
        layout.roof = Some(self.roof.clone());
        furnish(&mut layout, self, &mut rng)?;
        is_reachable(&layout, &self.decks.iter().map(|d| d.rooms.len()).collect::<Vec<_>>())?;
        Ok(layout)
    }

    /// With everything that doesn't depend on chance. `kinds` is what each room is, for all decks in order.
    fn decks(&self, kinds: Vec<RoomKind>) -> Result<Vec<Deck>, String> {
        let mut kinds = kinds.into_iter();
        let hull = trace(&self.outline);
        let mut decks = Vec::new();
        let automatic = self.automatic_thrusters(&hull);
        for (number, plan) in self.decks.iter().enumerate() {
            let mut deck = Deck { props: plan.props.clone(), ..Deck::default() };
            for (room, kind) in plan.rooms.iter().zip(&mut kinds) {
                let finish = room.finish.unwrap_or(kind.finish());
                let outline = points(&trace(&room.outline));
                deck.rooms.push(Room { kind, finish, floor: room.floor, outline });
            }
            // After those of the floorplan, which keep their numbers.
            for outline in self.corridors(number) {
                let kind = RoomKind::Corridor;
                deck.rooms.push(Room { kind, finish: kind.finish(), floor: None, outline });
            }
            build_walls(&mut deck, plan, &hull, self.hull)?;
            for mount in plan.mounts.iter().chain(&automatic[number]) {
                let nearest = shapes::nearest(&points(&hull), mount.at);
                // Not `normal`, which is imprecise that close to the edge.
                let wall = hull
                    .iter()
                    .min_by(|a, b| a.distance(nearest.at).total_cmp(&b.distance(nearest.at)));
                let facing = -wall.expect("there is a hull").along().perp();
                match mount.kind {
                    MachineKind::Camera(number) => deck.camera(number, nearest.at, facing),
                    MachineKind::Turret(number) => deck.turret(number, nearest.at, facing),
                    MachineKind::Thruster => deck.thruster(nearest.at, facing),
                    kind => {
                        let middle = nearest.at + facing * (WALL_THICKNESS + ENGINE.y) * 0.5;
                        let shape = Slat { middle, along: facing.perp(), half: ENGINE * 0.5 };
                        deck.machines.push(MachineSpot { kind, shape });
                    }
                }
            }
            for fitting in &plan.fittings {
                match *fitting {
                    Fitting::Station(station) => deck.stations.push(station),
                    Fitting::Display(display) => deck.displays.push(display),
                    Fitting::Machine(machine) => deck.machines.push(machine),
                }
            }
            let lockers = plan.props.iter().filter(|prop| prop.kind == PropKind::Locker);
            for Prop { shape, .. } in lockers {
                // On their left side, like those that are placed automatically, or else behind them.
                let front = shape.along.perp() * (shape.half.y + 0.55);
                let room = deck.room_at(shape.middle);
                let inside = |at: &Vec2| room.is_some() && deck.room_at(*at) == room;
                let sides = [shape.middle + front, shape.middle - front];
                let pos = sides.into_iter().find(inside).unwrap_or(sides[0]);
                deck.stations.push(StationSpot { kind: StationKind::Locker, pos });
            }
            decks.push(deck);
        }
        Ok(decks)
    }

    /// For floorplans without thrusters, by deck: one on each side towards the bow and the stern, on the
    /// deck with the engines. They stay away from openings and other mounts if there is space.
    fn automatic_thrusters(&self, hull: &[Edge]) -> Vec<Vec<Mount>> {
        let mut found = vec![Vec::new(); self.decks.len()];
        let has = |deck: &DeckPlan, kind| deck.mounts.iter().any(|mount| mount.kind == kind);
        if self.decks.iter().any(|deck| has(deck, MachineKind::Thruster)) {
            return found;
        }
        let engines = self.decks.iter().position(|deck| has(deck, MachineKind::Engine));
        let number = engines.unwrap_or(self.decks.len() - 1);
        let deck = &self.decks[number];
        // Each with the way it points. Not at corners.
        let mut spots = Vec::new();
        for edge in hull {
            let out = -edge.along().perp();
            let count = if edge.bend == 0.0 { (edge.length() / 0.5) as usize } else { 0 };
            let inner = (1..count).map(|i| edge.ends[0] + edge.along() * 0.5 * i as f32);
            let ends_far = |p: &Vec2| edge.ends.iter().all(|end| end.distance(*p) > 0.7);
            spots.extend(inner.filter(ends_far).chain([edge.middle()]).map(|at| (at, out)));
        }
        let is_clear = |at: Vec2| {
            deck.openings.iter().all(|o| o.at.distance(at) > o.width * 0.5 + 0.7)
                && deck.mounts.iter().all(|mount| mount.at.distance(at) > 1.8)
                && !self.has_outer_way(number, at)
        };
        for (side, end) in [(-1.0, 1.0), (1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)] {
            // Where it turns the ship most.
            let best = |sideways: f32, clear: bool| {
                let fits = spots.iter().filter(|(at, out)| {
                    out.x * side > sideways && at.x * side > 0.0 && (!clear || is_clear(*at))
                });
                let torque = |(at, out): &(Vec2, Vec2)| out.perp_dot(*at) * side * end;
                fits.max_by(|a, b| torque(a).total_cmp(&torque(b)))
            };
            let spot = best(0.8, true).or(best(0.8, false)).or(best(0.0, false));
            found[number]
                .extend(spot.map(|(at, _)| Mount { kind: MachineKind::Thruster, at: *at }));
        }
        found
    }

    /// What each room is, for all decks in order.
    fn choose_rooms(&self, rng: &mut Rng) -> Result<Vec<RoomKind>, String> {
        let rooms = || self.decks.iter().flat_map(|deck| &deck.rooms);
        let options: Vec<&[Choice]> = rooms().map(|room| &room.can_be[..]).collect();
        let mounts = self.decks.iter().flat_map(|deck| &deck.mounts);
        let turrets = mounts.filter(|m| matches!(m.kind, MachineKind::Turret(_))).count();
        let count = |kinds: &[RoomKind], kind| kinds.iter().filter(|k| **k == kind).count();
        let mut needs = self.needs_from_rooms();
        let needed = |kind| needs.iter().filter(|need| **need == kind).count();
        // Trying until it fits keeps the chances as they were meant, apart from what is needed.
        for _ in 0..DRAWS {
            let kinds: Vec<RoomKind> = options.iter().map(|options| draw(options, rng)).collect();
            // Without a turret, gunners have nothing to do.
            let gunneries = rooms().zip(&kinds);
            let gunneries = gunneries.filter(|(r, k)| !r.handmade && **k == RoomKind::Gunnery);
            let useful = gunneries.count() <= turrets;
            if useful && needs.iter().all(|kind| count(&kinds, *kind) >= needed(*kind)) {
                return Ok(kinds);
            }
        }
        // Too unlikely, so what is needed goes first.
        let fits = |kind: &RoomKind, options: &[Choice]| options.iter().any(|o| o.kind == *kind);
        needs.sort_by_key(|kind| options.iter().filter(|o| fits(kind, o)).count());
        let mut chosen = vec![None; options.len()];
        if !assign(&needs, &options, &mut chosen, rng) {
            return Err("there aren't enough rooms for everything that the ship needs".into());
        }
        let rooms = chosen.into_iter().zip(options);
        Ok(rooms.map(|(kind, options)| kind.unwrap_or_else(|| draw(options, rng))).collect())
    }
}

fn draw(options: &[Choice], rng: &mut Rng) -> RoomKind {
    if options.is_empty() {
        return RoomKind::Corridor;
    }
    let mut left = rng.unit() * options.iter().map(|option| option.weight).sum::<f32>();
    let found = options.iter().find(|option| {
        left -= option.weight;
        left < 0.0
    });
    found.unwrap_or(&options[options.len() - 1]).kind
}

/// Gives each of `needs` a random room that can be it. False if that is impossible.
fn assign(
    needs: &[RoomKind],
    options: &[&[Choice]],
    chosen: &mut [Option<RoomKind>],
    rng: &mut Rng,
) -> bool {
    let Some((kind, others)) = needs.split_first() else { return true };
    let first = rng.below(options.len().max(1) as u32) as usize;
    for i in (0..options.len()).map(|i| (first + i) % options.len()) {
        if chosen[i].is_none() && options[i].iter().any(|option| option.kind == *kind) {
            chosen[i] = Some(*kind);
            if assign(others, options, chosen, rng) {
                return true;
            }
            chosen[i] = None;
        }
    }
    false
}

/// All walls of a deck, each only once. Those of the hull are first, and go around it.
fn find_walls(plan: &DeckPlan, hull: &[Edge]) -> Vec<Edge> {
    let rooms = plan.rooms.iter().flat_map(|room| trace(&room.outline));
    let edges: Vec<Edge> = hull.iter().copied().chain(rooms).collect();
    let corners: Vec<Vec2> = edges.iter().flat_map(|edge| edge.ends).collect();
    let mut walls: Vec<Edge> = Vec::new();
    for edge in &edges {
        // Where other walls start, so that both rooms at a wall have the same pieces of it.
        let along = |p: &Vec2| (*p - edge.ends[0]).dot(edge.along());
        let splits = |p: &&Vec2| {
            let inside = along(p) > SAME && along(p) < edge.length() - SAME;
            edge.bend == 0.0 && inside && edge.distance(**p) < SAME
        };
        let mut stops: Vec<Vec2> = corners.iter().filter(splits).copied().collect();
        stops.sort_by(|a, b| along(a).total_cmp(&along(b)));
        stops.dedup_by(|a, b| a.distance(*b) < SAME);
        stops.insert(0, edge.ends[0]);
        stops.push(edge.ends[1]);
        for ends in stops.windows(2) {
            let piece = Edge { ends: [ends[0], ends[1]], ..*edge };
            if piece.length() > SAME && !walls.iter().any(|wall| wall.is_same(&piece)) {
                walls.push(piece);
            }
        }
    }
    walls
}

/// The number of the wall that something at this place belongs to.
fn closest_wall(walls: &[Edge], at: Vec2) -> Option<usize> {
    let away = |i: &usize| walls[*i].distance(at);
    let closest = (0..walls.len()).min_by(|a, b| away(a).total_cmp(&away(b)));
    closest.filter(|i| away(i) < NEAR_WALL)
}

/// What the floorplan says about each of its walls, where it says anything.
fn choose_walls(plan: &DeckPlan, walls: &[Edge]) -> Result<Vec<Option<Option<WallKind>>>, String> {
    let mut chosen: Vec<Option<Option<WallKind>>> = vec![None; walls.len()];
    for WallChoice { at, kind } in &plan.walls {
        let number = closest_wall(walls, *at).ok_or(format!("there is no wall at {at}"))?;
        chosen[number] = Some(*kind);
        // The other pieces of the same curve, as far as the next wall that meets it.
        for step in [1, walls.len() - 1] {
            let mut last = number;
            loop {
                let next = (last + step) % walls.len();
                let joint = [0, 1]
                    .map(|end| walls[last].ends[end])
                    .into_iter()
                    .find(|end| walls[next].ends.iter().any(|other| other.distance(*end) < SAME));
                let alone = |p: Vec2| {
                    let ends = walls.iter().flat_map(|wall| wall.ends);
                    ends.filter(|end| end.distance(p) < SAME).count() == 2
                };
                let curved = walls[last].bend != 0.0 && walls[next].bend != 0.0;
                if next == number || !curved || !joint.is_some_and(alone) {
                    break;
                }
                chosen[next] = Some(*kind);
                last = next;
            }
        }
    }
    Ok(chosen)
}

fn build_walls(
    deck: &mut Deck,
    plan: &DeckPlan,
    hull: &[Edge],
    hull_kind: WallKind,
) -> Result<(), String> {
    let walls = find_walls(plan, hull);
    let closest = |at: Vec2| closest_wall(&walls, at);
    let chosen = choose_walls(plan, &walls)?;
    let is_open = |i: usize| chosen[i] == Some(None);
    let room_edges: Vec<Vec<Edge>> = plan.rooms.iter().map(|room| trace(&room.outline)).collect();
    let mut openings: Vec<Vec<Opening>> = vec![Vec::new(); walls.len()];
    for opening in &plan.openings {
        let fail = |what| Err(format!("the {:?} at {} {what}", opening.kind, opening.at));
        let Some(closest) = closest(opening.at) else { return fail("isn't at a wall") };
        let wall = walls[closest];
        if is_open(closest) {
            // People walk through there anyway.
            if opening.kind == OpeningKind::Door {
                continue;
            }
            return fail("needs a wall");
        }
        if wall.bend != 0.0 {
            // All pieces of the curve that it covers.
            let half = opening.width * 0.5;
            for (wall, openings) in walls.iter().zip(&mut openings) {
                if wall.bend != 0.0 && wall.middle().distance(opening.at) <= half {
                    openings.push(*opening);
                }
            }
            // At least one, however narrow it is.
            if openings[closest].is_empty() {
                openings[closest].push(*opening);
            }
        } else if let Some(width) = opening.fitted(wall.length()) {
            openings[closest].push(Opening { width, ..*opening });
        } else {
            return fail("is wider than its wall");
        }
        if let OpeningKind::Screen { facing, .. } = opening.kind
            && wall.along().perp_dot(facing).abs() < 0.1
        {
            return fail("has to face one side of its wall");
        }
        if opening.kind == OpeningKind::Hatch {
            let out = -wall.along().perp();
            let on_hull = hull.iter().any(|h| h.distance(wall.middle()) < SAME);
            if wall.bend != 0.0 || !on_hull || out.abs().max_element() < 0.9999 {
                return fail("has to be in a straight part of the hull along X or Y");
            }
        }
    }
    for (i, (wall, openings)) in walls.iter().zip(&mut openings).enumerate() {
        let beside = |edges: &[Edge]| edges.iter().any(|edge| edge.distance(wall.middle()) < SAME);
        if is_open(i) {
            if beside(hull) {
                return Err(format!("the hull needs a wall at {}", wall.middle()));
            }
            continue;
        }
        let rooms = deck.rooms.iter().zip(&room_edges).filter(|(_, edges)| beside(edges));
        let finishes: Vec<Finish> = rooms.map(|(room, _)| room.finish).collect();
        let wear = finishes.iter().map(|finish| finish.wear).reduce(f32::max);
        let kinds = finishes.iter().map(|finish| finish.wall);
        let kinds = kinds.chain(beside(hull).then_some(hull_kind));
        let kind = chosen[i].flatten().or(kinds.max()).unwrap_or_default();
        let first = deck.segments.len();
        let finish = |deck: &mut Deck| {
            for segment in &mut deck.segments[first..] {
                segment.wall = kind;
                segment.wear = wear.unwrap_or(segment.wear);
            }
        };
        if wall.bend != 0.0 {
            // One segment, so it is all or nothing.
            let gap = openings.first().map(|opening| gap(opening, wall, 0.0, wall.length()));
            let curve = wall.bend / wall.length();
            let at = |along: f32| wall.ends[0] + wall.along() * along;
            deck.wall([0.0, wall.length()], [false; 2], curve, &Vec::from_iter(gap), at);
            finish(deck);
            // Each piece of a curve made its own door, but together they are only one.
            if let [.., before, last] = deck.doors[..]
                && let [[start, joint], [next, end]] = [before, last].map(|door| door.ends())
                && i > 0
                && walls[i - 1].bend != 0.0
                && joint.distance(next) < SAME
            {
                deck.doors.truncate(deck.doors.len() - 2);
                deck.doors.push(Slat::between(start, end, last.half.y * 2.0));
            }
            continue;
        }
        let (start, along, length) = (wall.ends[0], wall.along(), wall.length());
        let middle = |opening: &Opening| middle(opening, wall);
        openings.sort_by(|a, b| middle(a).total_cmp(&middle(b)));
        let mut gaps = Vec::new();
        let mut last = -SAME;
        for opening in openings.iter() {
            let (at, half) = (middle(opening), opening.width.min(length) * 0.5);
            if at - half < last - SAME {
                return Err(format!("something is in the way of the opening at {}", opening.at));
            }
            last = at + half;
            gaps.push(gap(opening, wall, at - half, last));
            if opening.kind == OpeningKind::Hatch {
                let outwards = -along.perp().round();
                let (at, out) = (start + along * at, outwards * WALL_THICKNESS * 0.5);
                let rect = Rect::new(at - along * half - out, at + along * half + out);
                deck.hatches.push(Hatch { rect, outwards });
            }
        }
        // Walls get longer at corners to close them, but not where another one goes straight on.
        let corner = |end: usize| {
            let here = wall.ends[end];
            let away = |other: &Edge| {
                let [a, b] = other.ends;
                let from =
                    |a: Vec2, b: Vec2| (a.distance(here) < SAME).then(|| (b - a).normalize());
                from(a, b).or(from(b, a))
            };
            let others = walls.iter().enumerate().filter(|(j, _)| *j != i && !is_open(*j));
            let others: Vec<Vec2> = others.filter_map(|(_, other)| away(other)).collect();
            let own = away(wall).unwrap_or(along);
            let straight = |a: Vec2| others.iter().any(|b| a.dot(*b) < -0.95);
            !others.is_empty() && !straight(own) && !others.iter().any(|a| straight(*a))
        };
        deck.wall([0.0, length], [corner(0), corner(1)], 0.0, &gaps, |s| start + along * s);
        finish(deck);
    }
    for WallMaterial { at, facing, material } in &plan.materials {
        let away =
            |segment: &Segment| Edge { ends: segment.ends, bend: segment.bend }.distance(*at);
        let left = |segment: &Segment| segment.shape().along.perp().dot(facing.normalize_or_zero());
        // Not those that run across it: at corners, they can be just as close.
        let segments = deck.segments.iter_mut();
        let segments = segments.filter(|s| away(s) < NEAR_WALL && left(s).abs() > 0.1);
        let closest = segments.min_by(|a, b| away(a).total_cmp(&away(b)));
        let segment = closest
            .ok_or(format!("there is no wall at {at} with a side for the {material:?} there"))?;
        segment.materials[if left(segment) > 0.0 { 0 } else { 1 }] = Some(*material);
    }
    // On curves, each segment made its own.
    deck.screens.dedup_by(|next, screen| {
        let same = next.camera == screen.camera && next.left == screen.left;
        let joined = same
            && next.first == screen.first + screen.count
            && deck.segments[next.first].bend != 0.0;
        if joined {
            screen.count += next.count;
        }
        joined
    });
    Ok(())
}

/// How far along its straight wall the middle of an opening is: not too close to the ends.
fn middle(opening: &Opening, wall: &Edge) -> f32 {
    let half = opening.width.min(wall.length()) * 0.5;
    (opening.at - wall.ends[0]).dot(wall.along()).clamp(half, wall.length() - half)
}

/// Where an opening in the hull really is, and how wide, if it is in a straight wall.
pub(crate) fn place_in_hull(
    plan: &DeckPlan,
    hull: &[Edge],
    opening: &Opening,
) -> Option<(Vec2, f32)> {
    let walls = find_walls(plan, hull);
    let away = |wall: &Edge| wall.distance(opening.at);
    let wall = walls.iter().min_by(|a, b| away(a).total_cmp(&away(b)))?;
    let width = opening.fitted(wall.length()).filter(|_| wall.bend == 0.0)?;
    let at = wall.ends[0] + wall.along() * middle(&Opening { width, ..*opening }, wall);
    Some((at, width))
}

fn gap(opening: &Opening, wall: &Edge, from: f32, to: f32) -> Gap {
    match opening.kind {
        OpeningKind::Window => Gap::Window(from, to),
        OpeningKind::Door => Gap::Door(from, to),
        OpeningKind::Hatch => Gap::Open(from, to),
        OpeningKind::Screen { camera, facing } => {
            Gap::Monitor(from, to, camera, wall.along().perp_dot(facing) > 0.0)
        }
    }
}

/// Can people get to all stations, and into all rooms? `number_of_rooms` is how many were drawn on each deck.
fn is_reachable(layout: &Layout, number_of_rooms: &[usize]) -> Result<(), String> {
    let nav = layout.nav_mesh();
    if !nav.is_connected() {
        // Say where, as seen from the first station, or else the first light.
        let decks = || layout.decks.iter().enumerate();
        let start = decks().find_map(|(deck, floor)| {
            floor.stations.first().map(|station| NavPoint { deck, pos: station.pos })
        });
        let light =
            || decks().find_map(|(deck, d)| Some(NavPoint { deck, pos: *d.lights.first()? }));
        let start = start.or_else(light);
        for (deck, floor) in decks() {
            for (i, room) in floor.rooms.iter().enumerate() {
                let light = floor.lights.iter().find(|at| shapes::encloses(&room.outline, **at));
                let (Some(start), Some(light)) = (start, light) else { continue };
                let to = NavPoint { deck, pos: *light };
                if nav.path(nav.nearest(start), nav.nearest(to), &Gates::CLOSED).is_none() {
                    let kind = room.kind;
                    if number_of_rooms.get(deck).is_some_and(|count| i >= *count) {
                        return Err(format!(
                            "the corridor at {light} on deck {deck} can't be reached"
                        ));
                    }
                    return Err(format!("room {i} on deck {deck} ({kind:?}) can't be reached"));
                }
            }
        }
        return Err("some places can't be reached, maybe where there is no room".into());
    }
    for (number, deck) in layout.decks.iter().enumerate() {
        for station in &deck.stations {
            let near = nav.nearest(NavPoint { deck: number, pos: station.pos });
            if near.pos.distance(station.pos) > 0.6 {
                return Err(format!("nobody gets to the {:?}", station.kind));
            }
        }
    }
    Ok(())
}
