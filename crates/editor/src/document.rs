//! What is being edited, with its history and its file. Knows nothing about the window.

use std::path::{Path, PathBuf};

use glam::{Vec2, vec2};
use sim::{
    Corner, DeckPlan, Fitting, Floorplan, MachineKind, Opening, OpeningKind, OuterWay, RoomKind,
    RoomPlan, Slat, Stairs, StairsKind, WALL_THICKNESS, WallChoice, WallKind,
};

use crate::{
    files::Copy,
    geometry::{self, Edge, SAME, Spot, same},
    materials,
};

/// The hull is the same on all decks, but each room is only on one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutlineId {
    Hull,
    Room { deck: usize, room: usize },
    RoofPart(usize),
}

/// A corner, or the edge that starts there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CornerId {
    pub outline: OutlineId,
    pub index: usize,
}

/// Things on a deck that have a place, but aren't outlines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectId {
    Opening {
        deck: usize,
        index: usize,
    },
    /// A wall that isn't what the rooms next to it say: `WallChoice`.
    Wall {
        deck: usize,
        index: usize,
    },
    Mount {
        deck: usize,
        index: usize,
    },
    Prop {
        deck: usize,
        index: usize,
    },
    /// Stations, displays and machines in rooms.
    Fitting {
        deck: usize,
        index: usize,
    },
    Stairs(usize),
    /// Rungs or stairs on the outside.
    Outer(usize),
    RoofItem(usize),
    /// Of a side of a segment. These are painted, and only selected when they are a problem.
    Material {
        deck: usize,
        index: usize,
    },
}

/// Anything in a floorplan that can be selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    Outline(OutlineId),
    Corner(CornerId),
    Edge(CornerId),
    Object(ObjectId),
}

impl Selection {
    pub fn is_on_roof(self) -> bool {
        matches!(self.outline(), Some(OutlineId::RoofPart(_)))
            || matches!(self, Self::Object(ObjectId::RoofItem(_)))
    }

    /// None for the hull and stairs, which are on more than one, and the roof.
    pub fn deck(self) -> Option<usize> {
        match self {
            Self::Outline(id)
            | Self::Corner(CornerId { outline: id, .. })
            | Self::Edge(CornerId { outline: id, .. }) => match id {
                OutlineId::Hull | OutlineId::RoofPart(_) => None,
                OutlineId::Room { deck, .. } => Some(deck),
            },
            Self::Object(
                ObjectId::Opening { deck, .. }
                | ObjectId::Wall { deck, .. }
                | ObjectId::Mount { deck, .. }
                | ObjectId::Prop { deck, .. }
                | ObjectId::Fitting { deck, .. }
                | ObjectId::Material { deck, .. },
            ) => Some(deck),
            Self::Object(ObjectId::Stairs(_) | ObjectId::Outer(_) | ObjectId::RoofItem(_)) => None,
        }
    }

    pub fn outline(self) -> Option<OutlineId> {
        match self {
            Self::Outline(id) => Some(id),
            Self::Corner(id) | Self::Edge(id) => Some(id.outline),
            Self::Object(_) => None,
        }
    }

    pub fn exists(self, plan: &Floorplan) -> bool {
        match self {
            Self::Outline(id) => outline(plan, id).is_some(),
            Self::Corner(id) | Self::Edge(id) => corner(plan, id).is_some(),
            Self::Object(id) => object_place(plan, id).is_some(),
        }
    }
}

/// The outlines on a deck, the hull first.
pub fn outlines(plan: &Floorplan, deck: usize) -> impl Iterator<Item = (OutlineId, &[Corner])> {
    let rooms = plan.decks.get(deck).map_or(&[][..], |deck| &deck.rooms);
    let rooms = rooms.iter().enumerate();
    std::iter::once((OutlineId::Hull, &plan.outline[..]))
        .chain(rooms.map(move |(room, r)| (OutlineId::Room { deck, room }, &r.outline[..])))
}

fn all_outlines(plan: &Floorplan) -> impl Iterator<Item = (OutlineId, &[Corner])> {
    let rooms = (0..plan.decks.len()).flat_map(|deck| outlines(plan, deck).skip(1));
    std::iter::once((OutlineId::Hull, &plan.outline[..])).chain(rooms)
}

pub fn outline(plan: &Floorplan, id: OutlineId) -> Option<&Vec<Corner>> {
    match id {
        OutlineId::Hull => Some(&plan.outline),
        OutlineId::Room { deck, room } => plan.decks.get(deck)?.rooms.get(room).map(|r| &r.outline),
        OutlineId::RoofPart(part) => plan.roof.parts.get(part).map(|part| &part.outline),
    }
}

fn outline_mut(plan: &mut Floorplan, id: OutlineId) -> &mut Vec<Corner> {
    match id {
        OutlineId::Hull => &mut plan.outline,
        OutlineId::Room { deck, room } => &mut plan.decks[deck].rooms[room].outline,
        OutlineId::RoofPart(part) => &mut plan.roof.parts[part].outline,
    }
}

pub fn corner(plan: &Floorplan, id: CornerId) -> Option<Corner> {
    outline(plan, id.outline)?.get(id.index).copied()
}

pub fn edge(plan: &Floorplan, id: CornerId) -> Option<Edge> {
    let outline = outline(plan, id.outline)?;
    (id.index < outline.len()).then(|| geometry::edge(outline, id.index))
}

fn all_edges(plan: &Floorplan) -> impl Iterator<Item = (CornerId, Edge)> {
    all_outlines(plan).flat_map(|(id, outline)| {
        let edges = geometry::edges(outline).enumerate();
        edges.map(move |(index, edge)| (CornerId { outline: id, index }, edge))
    })
}

/// Every edge on a deck, the hull first.
pub fn edges(plan: &Floorplan, deck: usize) -> impl Iterator<Item = (CornerId, Edge)> {
    outlines(plan, deck).flat_map(|(id, outline)| {
        let edges = geometry::edges(outline).enumerate();
        edges.map(move |(index, edge)| (CornerId { outline: id, index }, edge))
    })
}

/// Outlines that share something with one: what is on the hull is shared by all decks, and the rest
/// only by the rooms of one.
fn sharing(plan: &Floorplan, id: OutlineId, on_hull: bool) -> Vec<(OutlineId, &[Corner])> {
    match id {
        OutlineId::Room { deck, .. } if !on_hull => outlines(plan, deck).skip(1).collect(),
        // What is on the roof stands for itself.
        OutlineId::RoofPart(part) => vec![(id, &plan.roof.parts[part].outline)],
        _ => all_outlines(plan).collect(),
    }
}

/// All corners at the same place, including this one.
pub fn shared_corners(plan: &Floorplan, id: CornerId) -> Vec<CornerId> {
    let Some(at) = corner(plan, id).map(|c| c.at) else { return Vec::new() };
    let on_hull = plan.outline.iter().any(|c| same(c.at, at));
    let mut found = Vec::new();
    for (outline, corners) in sharing(plan, id.outline, on_hull) {
        let here = corners.iter().enumerate().filter(|(_, c)| same(c.at, at));
        found.extend(here.map(|(index, _)| CornerId { outline, index }));
    }
    found
}

/// All edges between the same two corners, and whether they go the other way. Includes this one.
pub fn shared_edges(plan: &Floorplan, id: CornerId) -> Vec<(CornerId, bool)> {
    let Some(this) = edge(plan, id) else { return Vec::new() };
    let matches = |other: Edge| {
        if same(this.a, other.a) && same(this.b, other.b) {
            Some(false)
        } else if same(this.a, other.b) && same(this.b, other.a) {
            Some(true)
        } else {
            None
        }
    };
    let on_hull = geometry::edges(&plan.outline).any(|e| matches(e).is_some());
    let mut found = Vec::new();
    for (outline, corners) in sharing(plan, id.outline, on_hull) {
        for (index, other) in geometry::edges(corners).enumerate() {
            found.extend(matches(other).map(|back| (CornerId { outline, index }, back)));
        }
    }
    found
}

pub fn move_corners(plan: &mut Floorplan, corners: &[CornerId], to: Vec2) {
    for id in corners {
        outline_mut(plan, id.outline)[id.index].at = to;
    }
}

/// Moves corners together with everything on the walls that move because of it: objects, and also
/// corners where other walls meet them.
pub fn move_walls(plan: &mut Floorplan, moves: &[(Vec<CornerId>, Vec2)]) {
    // All corners that are in the middle of a straight wall, which one, and how far along.
    let mut held: Vec<(CornerId, CornerId, Vec2)> = Vec::new();
    for (wall, edge) in all_edges(plan) {
        if !edge.is_straight() || edge.chord() < SAME {
            continue;
        }
        for (outline, corners) in sharing(plan, wall.outline, wall.outline == OutlineId::Hull) {
            for (index, corner) in corners.iter().enumerate() {
                let id = CornerId { outline, index };
                let by_hand = moves.iter().any(|(corners, _)| corners.contains(&id));
                if !by_hand && inside(&edge, corner.at).is_some() {
                    held.push((id, wall, corner.at));
                }
            }
        }
    }
    let before = plan.clone();
    for (corners, to) in moves {
        move_corners(plan, corners, *to);
    }
    // Walls that meet a wall that meets one that moves, and so on.
    for _ in 0..4 {
        for (id, wall, at) in &held {
            let old = edge(&before, *wall).expect("nothing was added");
            let now = edge(plan, *wall).expect("nothing was removed");
            if old != now {
                move_corners(plan, &[*id], follow_edge(&old, &now, *at));
            }
        }
    }
    let walls: Vec<(CornerId, Edge)> = all_edges(plan).collect();
    for (wall, now) in walls {
        let old = edge(&before, wall).expect("it has the same edges");
        if old != now {
            carry(&before, plan, wall.outline, &old, &now);
        }
    }
}

/// Where something on an edge is after that has changed. It doesn't slide along straight edges when only
/// their ends move, so that other walls stay at right angles.
pub fn follow_edge(old: &Edge, new: &Edge, at: Vec2) -> Vec2 {
    let along = old.direction(0.0);
    let length = (new.b - new.a).dot(along);
    if old.is_straight() && new.is_straight() && length > new.chord() * 0.2 {
        tidy(new.point(((at - new.a).dot(along) / length).clamp(0.0, 1.0)))
    } else {
        tidy(new.point(old.closest(at).along))
    }
}

/// Rounds to a tenth of a millimetre, so that files don't get numbers like 2.0000005.
pub fn tidy(at: Vec2) -> Vec2 {
    (at * 1e4).round() / 1e4
}

/// How far along an edge something is, if it is on it and not at one of its ends.
fn inside(edge: &Edge, at: Vec2) -> Option<f32> {
    let spot = edge.closest(at);
    let between = !same(at, edge.a) && !same(at, edge.b);
    (spot.distance < SAME && between).then_some(spot.along)
}

/// Moves objects along with their wall.
fn carry(before: &Floorplan, plan: &mut Floorplan, wall: OutlineId, old: &Edge, new: &Edge) {
    let hull = wall == OutlineId::Hull;
    for (deck, (was, now)) in before.decks.iter().zip(&mut plan.decks).enumerate() {
        if matches!(wall, OutlineId::Room { deck: d, .. } if d != deck) {
            continue;
        }
        let place = |was: Vec2, now: &mut Vec2| {
            if old.closest(was).distance < 0.05 {
                *now = follow_edge(old, new, was);
            }
        };
        for (a, b) in was.openings.iter().zip(&mut now.openings) {
            place(a.at, &mut b.at);
            if let (
                OpeningKind::Screen { facing, .. },
                OpeningKind::Screen { facing: new_facing, .. },
            ) = (a.kind, &mut b.kind)
                && old.closest(a.at).distance < 0.05
            {
                // It turns with its wall.
                *new_facing = materials::turn(old, new, a.at, facing);
            }
        }
        for (a, b) in was.materials.iter().zip(&mut now.materials) {
            if old.closest(a.at).distance < 0.05 {
                b.facing = materials::turn(old, new, a.at, a.facing);
            }
            place(a.at, &mut b.at);
        }
        was.walls.iter().zip(&mut now.walls).for_each(|(a, b)| place(a.at, &mut b.at));
        if hull {
            was.mounts.iter().zip(&mut now.mounts).for_each(|(a, b)| place(a.at, &mut b.at));
        }
    }
    if hull {
        for (was, now) in before.outer_ways.iter().zip(&mut plan.outer_ways) {
            if old.closest(was.at).distance < 0.05 {
                now.at = follow_edge(old, new, was.at);
            }
        }
    }
}

/// Only for these edges. The bend is for those that don't go the other way.
fn set_bend(plan: &mut Floorplan, edges: &[(CornerId, bool)], bend: f32) {
    for (id, back) in edges {
        outline_mut(plan, id.outline)[id.index].bend = if *back { -bend } else { bend };
    }
}

/// Bends an edge, and everything that shares it. Where other walls meet it, it gets corners, because
/// rooms only fit against a round wall that has the same pieces.
pub fn bend_wall(plan: &mut Floorplan, id: CornerId, bend: f32, together: bool) {
    let Some(old) = edge(plan, id) else { return };
    let new = Edge { bend, ..old };
    if !together {
        return set_bend(plan, &[(id, false)], bend);
    }
    let before = plan.clone();
    let shared = shared_edges(plan, id);
    let on_hull = shared.iter().any(|(id, _)| id.outline == OutlineId::Hull);
    let mut stops: Vec<f32> = sharing(plan, id.outline, on_hull)
        .iter()
        .flat_map(|(_, corners)| corners.iter().filter_map(|c| inside(&old, c.at)))
        .collect();
    stops.sort_by(f32::total_cmp);
    stops.dedup_by(|a, b| same(old.point(*a), old.point(*b)));
    // From the end, so that what is left keeps its number.
    let mut end = 1.0;
    for stop in stops.iter().rev() {
        let left = shared_edges(plan, id);
        split_edges(plan, &left, stop / end);
        end = *stop;
    }
    let ends: Vec<f32> = [0.0].into_iter().chain(stops).chain([1.0]).collect();
    // All of them have to be found before anything moves.
    let find = |i| {
        let piece = CornerId { index: id.index + i, ..id };
        (shared_edges(plan, piece), shared_corners(plan, piece))
    };
    let pieces: Vec<_> = (0..ends.len() - 1).map(find).collect();
    for (i, (edges, corners)) in pieces.iter().enumerate() {
        set_bend(plan, edges, bend * (ends[i + 1] - ends[i]));
        if i > 0 {
            move_corners(plan, corners, tidy(new.point(ends[i])));
        }
    }
    carry(&before, plan, if on_hull { OutlineId::Hull } else { id.outline }, &old, &new);
}

/// Adds a corner on the way along some edges, without changing their shape. `along` is for those that
/// don't go the other way.
pub fn split_edges(plan: &mut Floorplan, edges: &[(CornerId, bool)], along: f32) {
    let mut edges = edges.to_vec();
    // From the last to the first, so that the numbers of the others stay right.
    edges.sort_by_key(|(id, _)| std::cmp::Reverse(id.index));
    for (id, back) in edges {
        split(outline_mut(plan, id.outline), id.index, if back { 1.0 - along } else { along });
    }
}

pub fn split(outline: &mut Vec<Corner>, index: usize, along: f32) {
    let edge = geometry::edge(outline, index);
    outline[index].bend = edge.bend * along;
    let corner = Corner { at: tidy(edge.point(along)), bend: edge.bend * (1.0 - along) };
    outline.insert(index + 1, corner);
}

/// Outlines keep at least three corners.
pub fn remove_corners(plan: &mut Floorplan, corners: &[CornerId]) {
    let mut corners = corners.to_vec();
    corners.sort_by_key(|id| std::cmp::Reverse(id.index));
    for id in corners {
        let outline = outline_mut(plan, id.outline);
        if outline.len() > 3 {
            remove_corner(outline, id.index);
        }
    }
}

/// If the corner was only a place on an arc or a line, the shape stays.
pub fn remove_corner(outline: &mut Vec<Corner>, index: usize) {
    let before = (index + outline.len() - 1) % outline.len();
    let (first, second) = (geometry::edge(outline, before), geometry::edge(outline, index));
    let both = Edge { a: first.a, b: second.b, bend: first.bend + second.bend };
    let smooth = both.closest(first.b).distance < 0.01;
    outline[before].bend = if smooth { both.bend } else { 0.0 };
    outline.remove(index);
}

/// Where a corner is in the middle of a round wall, that gets one too, on all sides: rooms only fit
/// there if they have the same edges. Straight walls don't need it, and it would cut openings of other
/// decks into pieces. Also removes corners that are at the same place as the next one.
pub fn stitch(plan: &mut Floorplan, deck: usize) {
    let ids: Vec<OutlineId> = outlines(plan, deck).map(|(id, _)| id).collect();
    for id in &ids {
        let outline = outline_mut(plan, *id);
        let mut index = 0;
        while index < outline.len() && outline.len() > 3 {
            if geometry::edge(outline, index).chord() < SAME {
                outline.remove(index);
            } else {
                index += 1;
            }
        }
    }
    let corners: Vec<Vec2> =
        outlines(plan, deck).flat_map(|(_, outline)| outline.iter().map(|c| c.at)).collect();
    for at in corners {
        // The first of the edges it is on also finds the same edges on other decks.
        let on = |(id, edge): (CornerId, Edge)| {
            inside(&edge, at).filter(|_| !edge.is_straight()).map(|along| (id, along))
        };
        loop {
            let found = edges(plan, deck).find_map(on);
            let Some((id, along)) = found else { break };
            let shared = shared_edges(plan, id);
            split_edges(plan, &shared, along);
        }
    }
}

/// Adds a room and returns its number. Its edges follow the walls that are already there.
pub fn add_room(plan: &mut Floorplan, deck: usize, points: &[Vec2]) -> Option<usize> {
    let mut points = points.to_vec();
    points.dedup_by(|a, b| same(*a, *b));
    if points.len() > 1 && same(points[0], points[points.len() - 1]) {
        points.pop();
    }
    if points.len() < 3 || deck >= plan.decks.len() {
        return None;
    }
    let mut outline = follow(plan, deck, &points);
    if geometry::area(&geometry::polygon(&outline, 0.1)) < 0.0 {
        points.reverse();
        outline = follow(plan, deck, &points);
    }
    plan.decks[deck].rooms.push(RoomPlan {
        outline,
        can_be: Vec::new(),
        finish: None,
        floor: None,
        handmade: false,
    });
    stitch(plan, deck);
    Some(plan.decks[deck].rooms.len() - 1)
}

fn follow(plan: &Floorplan, deck: usize, points: &[Vec2]) -> Vec<Corner> {
    let bend = |a, b| wall_bend(plan, deck, a, b);
    let next = |i: usize| points[(i + 1) % points.len()];
    points.iter().enumerate().map(|(i, at)| Corner { at: *at, bend: bend(*at, next(i)) }).collect()
}

/// What is on the edges of an outline.
fn is_on(outline: &[Corner], at: Vec2) -> bool {
    geometry::edges(outline).any(|edge| edge.closest(at).distance < 0.05)
}

/// The sides of walls that belong to an outline face into it. Works for places on it.
fn faces_into(outline: &[Corner], at: Vec2, facing: Vec2) -> bool {
    let polygon = geometry::polygon(outline, 0.05);
    is_on(outline, at) && geometry::contains(&polygon, at + facing.normalize_or_zero() * 0.1)
}

/// Moves a room away from its neighbours, which stay as they are. It takes along what is in it, and what
/// is only on its own walls.
pub fn move_room(plan: &mut Floorplan, deck: usize, room: usize, by: Vec2) {
    let this = OutlineId::Room { deck, room };
    let Some(old) = outline(plan, this).cloned() else { return };
    let others: Vec<Vec<Corner>> =
        outlines(plan, deck).filter(|(id, _)| *id != this).map(|(_, o)| o.to_vec()).collect();
    let own = |at: Vec2| is_on(&old, at) && !others.iter().any(|other| is_on(other, at));
    let polygon = geometry::polygon(&old, 0.05);
    let step = |at: &mut Vec2| *at = tidy(*at + by);

    let deck = &mut plan.decks[deck];
    deck.rooms[room].outline.iter_mut().for_each(|corner| step(&mut corner.at));
    let props = deck.props.iter_mut().map(|prop| &mut prop.shape.middle);
    props.filter(|at| geometry::contains(&polygon, **at)).for_each(step);
    for fitting in deck.fittings.iter_mut().filter(|f| geometry::contains(&polygon, f.at())) {
        fitting.move_to(tidy(fitting.at() + by));
        tidy_fitting(fitting);
    }
    deck.openings.iter_mut().map(|o| &mut o.at).filter(|at| own(**at)).for_each(step);
    deck.walls.iter_mut().map(|w| &mut w.at).filter(|at| own(**at)).for_each(step);
    let materials = deck.materials.iter_mut().filter(|m| faces_into(&old, m.at, m.facing));
    materials.for_each(|m| step(&mut m.at));
}

/// Is a room only on one side of the line from the stern to the bow?
pub fn can_mirror(plan: &Floorplan, deck: usize, room: usize) -> bool {
    let corners = outline(plan, OutlineId::Room { deck, room });
    corners.is_some_and(|corners| {
        let polygon = geometry::polygon(corners, 0.05);
        polygon.iter().all(|p| p.x < SAME) || polygon.iter().all(|p| p.x > -SAME)
    })
}

/// The same outline on the other side of the ship. It goes backwards, to be counter-clockwise again.
pub fn mirrored(outline: &[Corner]) -> Vec<Corner> {
    // Each edge starts where it has ended.
    let before = |i: usize| outline[(i + outline.len() - 1) % outline.len()].bend;
    let flip = |at: Vec2| tidy(vec2(-at.x, at.y));
    let corners = (0..outline.len()).rev();
    corners.map(|i| Corner { at: flip(outline[i].at), bend: before(i) }).collect()
}

/// Makes the same room again on the other side of the ship, with everything in it and on its walls. What
/// is there already stays. Returns its number.
pub fn mirror_room(plan: &mut Floorplan, deck: usize, room: usize) -> Option<usize> {
    if !can_mirror(plan, deck, room) {
        return None;
    }
    let flip = |at: Vec2| vec2(-at.x, at.y);
    let floor = &mut plan.decks[deck];
    let mut new = floor.rooms[room].clone();
    let old = new.outline.clone();
    let polygon = geometry::polygon(&old, 0.05);
    new.outline = mirrored(&old);
    floor.rooms.push(new);

    let mut props = floor.props.clone();
    props.retain(|prop| geometry::contains(&polygon, prop.shape.middle));
    floor.props.extend(props.into_iter().map(|prop| {
        let Slat { middle, along, half } = prop.shape;
        sim::Prop { shape: Slat { middle: flip(middle), along: flip(along), half }, ..prop }
    }));
    let mut fittings = floor.fittings.clone();
    fittings.retain(|fitting| geometry::contains(&polygon, fitting.at()));
    for mut fitting in fittings {
        fitting.move_to(flip(fitting.at()));
        if let Fitting::Machine(machine) = &mut fitting {
            machine.shape.along = flip(machine.shape.along);
        }
        add_fitting(plan, deck, fitting);
    }
    let floor = &mut plan.decks[deck];
    let mut openings = floor.openings.clone();
    openings.retain(|o| is_on(&old, o.at));
    for mut opening in openings {
        opening.at = flip(opening.at);
        if let OpeningKind::Screen { facing, .. } = &mut opening.kind {
            *facing = flip(*facing);
        }
        if !floor.openings.iter().any(|o| o.at.distance(opening.at) < opening.width * 0.5) {
            floor.openings.push(opening);
        }
    }
    let mut walls = floor.walls.clone();
    walls.retain(|w| is_on(&old, w.at) && w.at.x.abs() > SAME);
    floor.walls.extend(walls.into_iter().map(|w| sim::WallChoice { at: flip(w.at), ..w }));
    let mut materials = floor.materials.clone();
    materials.retain(|m| faces_into(&old, m.at, m.facing));
    floor.materials.extend(materials.into_iter().map(|m| sim::WallMaterial {
        at: flip(m.at),
        facing: flip(m.facing),
        ..m
    }));
    let made = floor.rooms.len() - 1;
    stitch(plan, deck);
    Some(made)
}

/// Cuts a room in two, from one place on its walls to another. Both halves can be the same as before.
/// Returns the number of the new one.
pub fn cut_room(
    plan: &mut Floorplan,
    deck: usize,
    from: Vec2,
    to: Vec2,
) -> Result<usize, &'static str> {
    let on =
        |outline: &[Corner], at| geometry::edges(outline).any(|e| e.closest(at).distance < SAME);
    let floor = &mut plan.decks[deck];
    let across = |outline: &[Corner]| {
        let polygon = geometry::polygon(outline, 0.03);
        on(outline, from) && on(outline, to) && geometry::contains(&polygon, from.midpoint(to))
    };
    let room = floor.rooms.iter().position(|room| across(&room.outline));
    let room = room.ok_or("Rooms can only be cut from one of their walls to another")?;
    let mut outline = floor.rooms[room].outline.clone();
    for at in [from, to] {
        let edge = geometry::edges(&outline).position(|edge| inside(&edge, at).is_some());
        if let (false, Some(index)) = (outline.iter().any(|c| same(c.at, at)), edge) {
            let along = geometry::edge(&outline, index).closest(at).along;
            split(&mut outline, index, along);
        }
    }
    let find = |at| outline.iter().position(|corner| same(corner.at, at));
    let (Some(start), Some(end)) = (find(from), find(to)) else {
        return Err("Rooms can only be cut from one of their walls to another");
    };
    let half = |first: usize, last: usize| {
        let count = (last + outline.len() - first) % outline.len() + 1;
        let mut half: Vec<Corner> =
            outline.iter().cycle().skip(first).take(count).copied().collect();
        half[count - 1].bend = 0.0;
        half
    };
    let halves = [half(start, end), half(end, start)];
    let works = |half: &Vec<Corner>| {
        let polygon = geometry::polygon(half, 0.03);
        half.len() > 2 && !geometry::crosses_itself(&polygon) && geometry::area(&polygon) > 0.1
    };
    if !halves.iter().all(works) {
        return Err("One half would not be a room");
    }
    let [one, other] = halves;
    let new = RoomPlan { outline: other, ..floor.rooms[room].clone() };
    floor.rooms[room].outline = one;
    floor.rooms.push(new);
    let made = floor.rooms.len() - 1;
    stitch(plan, deck);
    Ok(made)
}

/// How an edge between two points has to bend to follow a wall that both are on. Otherwise 0.
pub fn wall_bend(plan: &Floorplan, deck: usize, a: Vec2, b: Vec2) -> f32 {
    edges(plan, deck).find_map(|(_, edge)| geometry::bend_along(&edge, a, b)).unwrap_or(0.0)
}

/// Below another deck.
pub fn add_deck(plan: &mut Floorplan, above: usize) {
    let new = (above + 1).min(plan.decks.len());
    plan.decks.insert(new, DeckPlan::default());
    plan.stairs.iter_mut().filter(|s| s.upper_deck >= new).for_each(|s| s.upper_deck += 1);
    let above = plan.outer_ways.iter_mut().filter_map(|way| way.upper_deck.as_mut());
    above.filter(|deck| **deck >= new).for_each(|deck| *deck += 1);
}

/// Together with the stairs from and to it.
pub fn remove_deck(plan: &mut Floorplan, deck: usize) {
    plan.decks.remove(deck);
    plan.stairs.retain(|s| s.upper_deck != deck && s.upper_deck + 1 != deck);
    plan.stairs.iter_mut().filter(|s| s.upper_deck > deck).for_each(|s| s.upper_deck -= 1);
    plan.outer_ways.retain(|way| !way.decks().contains(&deck));
    let above = plan.outer_ways.iter_mut().filter_map(|way| way.upper_deck.as_mut());
    above.filter(|above| **above > deck).for_each(|above| *above -= 1);
}

pub fn set_need(plan: &mut Floorplan, kind: RoomKind, count: usize) {
    while plan.needs.iter().filter(|k| **k == kind).count() < count {
        plan.needs.push(kind);
    }
    while plan.needs.iter().filter(|k| **k == kind).count() > count {
        let last = plan.needs.iter().rposition(|k| *k == kind).expect("there is at least one");
        plan.needs.remove(last);
    }
}

/// The piece of a wall between the two places where it meets others, on one deck. Only that much of it
/// can be one thing.
#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub edge: Edge,
    /// Where it starts and ends along the edge.
    pub ends: [f32; 2],
    /// Where the closest place to what was asked for is.
    pub spot: Spot,
}

impl Span {
    pub fn length(&self) -> f32 {
        self.edge.length() * (self.ends[1] - self.ends[0])
    }
}

/// The closest wall. The game cuts walls in the same way.
pub fn span_at(plan: &Floorplan, deck: usize, at: Vec2) -> Option<Span> {
    let spots = edges(plan, deck).map(|(_, edge)| (edge, edge.closest(at)));
    // Of those that lie on each other, the piece between all of their corners.
    let (edge, spot) = spots.min_by(|(_, a), (_, b)| a.distance.total_cmp(&b.distance))?;
    let corners = edges(plan, deck).filter_map(|(_, other)| inside(&edge, other.a));
    let mut ends = [0.0_f32, 1.0_f32];
    for along in corners {
        if along <= spot.along {
            ends[0] = ends[0].max(along);
        } else {
            ends[1] = ends[1].min(along);
        }
    }
    Some(Span { edge, ends, spot })
}

/// The pieces of an edge between the places where it meets other walls, as parts of it.
fn pieces(plan: &Floorplan, deck: usize, edge: &Edge) -> Vec<[f32; 2]> {
    let mut stops: Vec<f32> =
        edges(plan, deck).filter_map(|(_, other)| inside(edge, other.a)).collect();
    stops.extend([0.0, 1.0]);
    stops.sort_by(f32::total_cmp);
    stops.dedup_by(|a, b| (*a - *b) * edge.length() < SAME);
    stops.windows(2).map(|ends| [ends[0], ends[1]]).collect()
}

/// Which piece of an edge a wall choice is for, if any.
fn piece_of(
    plan: &Floorplan,
    deck: usize,
    edge: &Edge,
    pieces: &[[f32; 2]],
    at: Vec2,
) -> Option<usize> {
    let spot = edge.closest(at);
    let closest = span_at(plan, deck, at)?.spot.distance;
    // Not those of a wall across its end.
    let own = spot.distance < closest + SAME && spot.distance < WALL_THICKNESS * 0.5;
    pieces.iter().position(|[from, to]| own && (*from..=*to).contains(&spot.along))
}

/// What was chosen for each piece of an edge, on one deck. The first None is for those without a
/// choice, which are what the rooms say.
pub fn wall_kinds(plan: &Floorplan, deck: usize, edge: &Edge) -> Vec<Option<Option<WallKind>>> {
    let pieces = pieces(plan, deck, edge);
    let mut kinds = vec![None; pieces.len()];
    for wall in &plan.decks[deck].walls {
        if let Some(piece) = piece_of(plan, deck, edge, &pieces, wall.at) {
            kinds[piece] = Some(wall.kind);
        }
    }
    kinds
}

/// For the whole length of an edge.
pub fn set_wall_kind(
    plan: &mut Floorplan,
    deck: usize,
    edge: &Edge,
    kind: Option<Option<WallKind>>,
) {
    let pieces = pieces(plan, deck, edge);
    let walls = std::mem::take(&mut plan.decks[deck].walls);
    let others = walls.into_iter().filter(|w| piece_of(plan, deck, edge, &pieces, w.at).is_none());
    let mut walls: Vec<WallChoice> = others.collect();
    if let Some(kind) = kind {
        // Beside the middle, as the handle that bends it is there.
        let place = |[from, to]: &[f32; 2]| tidy(edge.point(from + (to - from) * 0.3));
        walls.extend(pieces.iter().map(|piece| WallChoice { at: place(piece), kind }));
    }
    plan.decks[deck].walls = walls;
}

/// Is any part of this edge in the hull?
pub fn is_on_hull(plan: &Floorplan, deck: usize, edge: &Edge) -> bool {
    pieces(plan, deck, edge).iter().any(|[from, to]| {
        let middle = edge.point((from + to) * 0.5);
        geometry::edges(&plan.outline).any(|hull| hull.closest(middle).distance < SAME)
    })
}

/// How wide an opening is in the game: hatches and doors get narrower in short walls.
pub fn opening_width(plan: &Floorplan, deck: usize, opening: &Opening) -> f32 {
    let span = span_at(plan, deck, opening.at).filter(|span| span.edge.is_straight());
    span.and_then(|span| opening.fitted(span.length())).unwrap_or(opening.width)
}

/// The closest place on a wall, or only on the hull.
pub fn closest_wall(plan: &Floorplan, deck: usize, hull_only: bool, to: Vec2) -> Vec2 {
    edges(plan, deck)
        .filter(|(id, _)| !hull_only || id.outline == OutlineId::Hull)
        .map(|(_, edge)| edge.closest(to))
        .min_by(|a, b| a.distance.total_cmp(&b.distance))
        .map_or(to, |spot| tidy(spot.at))
}

/// Is there an outline on this deck with this place in it? The smallest one, and the hull last.
pub fn outline_at(plan: &Floorplan, deck: usize, at: Vec2) -> Option<OutlineId> {
    let shapes = outlines(plan, deck).map(|(id, o)| (id, geometry::polygon(o, 0.1)));
    let mut inside: Vec<_> = shapes.filter(|(_, shape)| geometry::contains(shape, at)).collect();
    inside.sort_by(|(_, a), (_, b)| geometry::area(a).abs().total_cmp(&geometry::area(b).abs()));
    let room = inside.iter().find(|(id, _)| *id != OutlineId::Hull);
    room.or(inside.first()).map(|(id, _)| *id)
}

pub fn object_place(plan: &Floorplan, id: ObjectId) -> Option<Vec2> {
    match id {
        ObjectId::Opening { deck, index } => {
            plan.decks.get(deck)?.openings.get(index).map(|o| o.at)
        }
        ObjectId::Wall { deck, index } => plan.decks.get(deck)?.walls.get(index).map(|w| w.at),
        ObjectId::Mount { deck, index } => plan.decks.get(deck)?.mounts.get(index).map(|m| m.at),
        ObjectId::Prop { deck, index } => {
            plan.decks.get(deck)?.props.get(index).map(|p| p.shape.middle)
        }
        ObjectId::Fitting { deck, index } => {
            plan.decks.get(deck)?.fittings.get(index).map(Fitting::at)
        }
        ObjectId::Stairs(index) => plan.stairs.get(index).map(|s| s.rect.center()),
        ObjectId::Outer(index) => plan.outer_ways.get(index).map(|way| way.at),
        ObjectId::RoofItem(index) => plan.roof.items.get(index).map(|item| item.at),
        ObjectId::Material { deck, index } => {
            plan.decks.get(deck)?.materials.get(index).map(|m| m.at)
        }
    }
}

/// Openings only go to walls, and mounts to the hull.
pub fn move_object(plan: &mut Floorplan, id: ObjectId, to: Vec2) {
    match id {
        ObjectId::Opening { deck, index } => {
            let hatch = plan.decks[deck].openings[index].kind == OpeningKind::Hatch;
            let at = closest_wall(plan, deck, hatch, to);
            let mut kind = plan.decks[deck].openings[index].kind;
            if let OpeningKind::Screen { facing, .. } = &mut kind {
                *facing = face_along(plan, deck, at, *facing).unwrap_or(face(plan, deck, at, to));
            }
            let opening = &mut plan.decks[deck].openings[index];
            (opening.at, opening.kind) = (at, kind);
        }
        ObjectId::Wall { deck, index } => {
            plan.decks[deck].walls[index].at = closest_wall(plan, deck, false, to);
        }
        ObjectId::Mount { deck, index } => {
            plan.decks[deck].mounts[index].at = closest_wall(plan, deck, true, to);
        }
        ObjectId::Prop { deck, index } => plan.decks[deck].props[index].shape.middle = to,
        ObjectId::Fitting { deck, index } => {
            let fitting = &mut plan.decks[deck].fittings[index];
            fitting.move_to(to);
            tidy_fitting(fitting);
        }
        ObjectId::Stairs(index) => {
            let rect = &mut plan.stairs[index].rect;
            let half = rect.size() * 0.5;
            *rect = sim::Rect { min: tidy(to - half), max: tidy(to + half) };
        }
        ObjectId::Outer(index) => {
            plan.outer_ways[index].at = tidy(closest_wall(plan, 0, true, to));
        }
        ObjectId::RoofItem(index) => plan.roof.items[index].at = tidy(to),
        ObjectId::Material { deck, index } => {
            let at = closest_wall(plan, deck, false, to);
            let facing = plan.decks[deck].materials[index].facing;
            let facing = face_along(plan, deck, at, facing).unwrap_or(face(plan, deck, at, to));
            let material = &mut plan.decks[deck].materials[index];
            (material.at, material.facing) = (at, facing);
        }
    }
}

pub fn remove_object(plan: &mut Floorplan, id: ObjectId) {
    match id {
        ObjectId::Opening { deck, index } => _ = plan.decks[deck].openings.remove(index),
        ObjectId::Wall { deck, index } => _ = plan.decks[deck].walls.remove(index),
        ObjectId::Mount { deck, index } => _ = plan.decks[deck].mounts.remove(index),
        ObjectId::Prop { deck, index } => _ = plan.decks[deck].props.remove(index),
        ObjectId::Fitting { deck, index } => _ = plan.decks[deck].fittings.remove(index),
        ObjectId::Stairs(index) => _ = plan.stairs.remove(index),
        ObjectId::Outer(index) => _ = plan.outer_ways.remove(index),
        ObjectId::RoofItem(index) => _ = plan.roof.items.remove(index),
        ObjectId::Material { deck, index } => _ = plan.decks[deck].materials.remove(index),
    }
}

fn tidy_fitting(fitting: &mut Fitting) {
    if let Fitting::Display(display) = fitting {
        let sim::Rect { min, max } = display.rect;
        display.rect = sim::Rect { min: tidy(min), max: tidy(max) };
    }
}

/// The numbers of all turrets, on all decks.
pub fn turrets(plan: &Floorplan) -> impl Iterator<Item = u8> {
    plan.decks.iter().flat_map(|deck| &deck.mounts).filter_map(|mount| match mount.kind {
        MachineKind::Turret(number) => Some(number),
        _ => None,
    })
}

/// Seats and displays of turrets go to the first one without such a thing, or else to the first one.
pub fn add_fitting(plan: &mut Floorplan, deck: usize, mut fitting: Fitting) -> usize {
    let all: Vec<Fitting> = plan.decks.iter().flat_map(|deck| &deck.fittings).copied().collect();
    let same = std::mem::discriminant(&fitting);
    if let Some(number) = fitting.turret() {
        let taken = |turret: &u8| {
            let mut others = all.iter().copied().filter(|f| std::mem::discriminant(f) == same);
            others.any(|mut other| other.turret().is_some_and(|number| *number == *turret))
        };
        let free = turrets(plan).find(|turret| !taken(turret));
        *number = free.or(turrets(plan).next()).unwrap_or(0);
    }
    tidy_fitting(&mut fitting);
    plan.decks[deck].fittings.push(fitting);
    plan.decks[deck].fittings.len() - 1
}

/// Of the usual size for their kind.
pub fn new_stairs(kind: StairsKind, upper_deck: usize, middle: Vec2, down: Vec2) -> Stairs {
    let mut stairs = Stairs::ladder(upper_deck, middle, down);
    if kind == StairsKind::Stairs {
        let half = down.perp().abs() + down.abs() * 2.5;
        stairs.rect = sim::Rect { min: middle - half, max: middle + half };
    }
    let rect = sim::Rect { min: tidy(stairs.rect.min), max: tidy(stairs.rect.max) };
    Stairs { kind, rect, ..stairs }
}

/// Turns it by 90 degrees to the left. Openings and mounts turn with their wall, but screens can be on
/// the other side of it.
pub fn turn_object(plan: &mut Floorplan, id: ObjectId) {
    match id {
        ObjectId::Prop { deck, index } => {
            let along = &mut plan.decks[deck].props[index].shape.along;
            *along = along.perp();
        }
        ObjectId::Fitting { deck, index } => {
            let fitting = &mut plan.decks[deck].fittings[index];
            fitting.turn();
            tidy_fitting(fitting);
        }
        ObjectId::Stairs(index) => {
            let stairs = &mut plan.stairs[index];
            let (middle, half) = (stairs.rect.center(), stairs.rect.size() * 0.5);
            let half = vec2(half.y, half.x);
            stairs.rect = sim::Rect { min: tidy(middle - half), max: tidy(middle + half) };
            stairs.down = stairs.down.perp();
        }
        ObjectId::Opening { deck, index } => {
            if let OpeningKind::Screen { facing, .. } = &mut plan.decks[deck].openings[index].kind {
                *facing = -*facing;
            }
        }
        ObjectId::Material { deck, index } => {
            let facing = &mut plan.decks[deck].materials[index].facing;
            *facing = -*facing;
        }
        // Outer stairs only go along the hull.
        ObjectId::Outer(index) => plan.outer_ways[index].clockwise ^= true,
        ObjectId::RoofItem(index) => plan.roof.items[index].turn += std::f32::consts::FRAC_PI_2,
        ObjectId::Wall { .. } | ObjectId::Mount { .. } => {}
    }
}

/// Adds the mirror image of an outer way on the other side of the ship.
pub fn mirror_outer(plan: &mut Floorplan, index: usize) -> usize {
    let way = plan.outer_ways[index];
    let at = tidy(closest_wall(plan, 0, true, way.at * vec2(-1.0, 1.0)));
    plan.outer_ways.push(OuterWay { at, clockwise: !way.clockwise, ..way });
    plan.outer_ways.len() - 1
}

/// Every camera has its own number, and every turret too. This is the first that is free. Those of
/// cameras that are gone aren't, as long as there are screens for them: these would suddenly show
/// something else.
pub fn free_number(plan: &Floorplan, make: fn(u8) -> MachineKind) -> u8 {
    let taken = |kind| {
        let used = matches!(kind, MachineKind::Camera(n) if !screens_of(plan, n).is_empty());
        used || plan.decks.iter().flat_map(|d| &d.mounts).any(|m| m.kind == kind)
    };
    (0..u8::MAX).find(|n| !taken(make(*n))).unwrap_or(u8::MAX)
}

/// All cameras, on all decks, with their numbers.
pub fn cameras(plan: &Floorplan) -> impl Iterator<Item = (ObjectId, u8)> {
    plan.decks.iter().enumerate().flat_map(|(deck, floor)| {
        floor.mounts.iter().enumerate().filter_map(move |(index, mount)| match mount.kind {
            MachineKind::Camera(number) => Some((ObjectId::Mount { deck, index }, number)),
            _ => None,
        })
    })
}

/// All screens that show a camera, on all decks.
pub fn screens_of(plan: &Floorplan, number: u8) -> Vec<ObjectId> {
    let openings = plan.decks.iter().enumerate().flat_map(|(deck, floor)| {
        let openings = floor.openings.iter().enumerate();
        openings.map(move |(index, opening)| (ObjectId::Opening { deck, index }, opening.kind))
    });
    let shows = |kind| matches!(kind, OpeningKind::Screen { camera, .. } if camera == number);
    openings.filter(|(_, kind)| shows(*kind)).map(|(id, _)| id).collect()
}

/// Which camera a screen shows, or none if it isn't a screen.
pub fn camera_of(plan: &Floorplan, id: ObjectId) -> Option<u8> {
    let ObjectId::Opening { deck, index } = id else { return None };
    match plan.decks.get(deck)?.openings.get(index)?.kind {
        OpeningKind::Screen { camera, .. } => Some(camera),
        _ => None,
    }
}

pub fn bind(plan: &mut Floorplan, screen: ObjectId, number: u8) {
    if let ObjectId::Opening { deck, index } = screen
        && let OpeningKind::Screen { camera, .. } = &mut plan.decks[deck].openings[index].kind
    {
        *camera = number;
    }
}

/// Gives a camera or turret another number, and its screens or seats too. If something else has that number, they
/// are swapped.
pub fn renumber(plan: &mut Floorplan, deck: usize, index: usize, new: MachineKind) {
    let old = std::mem::replace(&mut plan.decks[deck].mounts[index].kind, new);
    let find = |plan: &Floorplan, kind| {
        let mut all = plan.decks.iter().enumerate().flat_map(|(d, floor)| {
            floor.mounts.iter().enumerate().map(move |(i, mount)| (d, i, mount.kind))
        });
        all.find(|(d, i, k)| *k == kind && (*d, *i) != (deck, index)).map(|(d, i, _)| (d, i))
    };
    // Two with the same number can only come from a file. Then nobody knows whose the screens are.
    if old == new || find(plan, old).is_some() {
        return;
    }
    let other = find(plan, new);
    if let (MachineKind::Camera(old), MachineKind::Camera(new)) = (old, new) {
        let (ours, theirs) = (screens_of(plan, old), screens_of(plan, new));
        ours.into_iter().for_each(|screen| bind(plan, screen, new));
        if other.is_some() {
            theirs.into_iter().for_each(|screen| bind(plan, screen, old));
        }
    }
    if let (MachineKind::Turret(old), MachineKind::Turret(new)) = (old, new) {
        let fittings = plan.decks.iter_mut().flat_map(|deck| &mut deck.fittings);
        for number in fittings.filter_map(Fitting::turret) {
            if *number == old {
                *number = new;
            } else if *number == new && other.is_some() {
                *number = old;
            }
        }
    }
    if let Some((deck, index)) = other {
        plan.decks[deck].mounts[index].kind = old;
    }
}

/// Which way a screen in the closest wall faces, to be seen from a place. In the hull it always faces
/// inwards.
pub fn face(plan: &Floorplan, deck: usize, wall: Vec2, from: Vec2) -> Vec2 {
    let Some(span) = span_at(plan, deck, wall) else { return Vec2::Y };
    let left = span.edge.direction(span.spot.along).perp();
    let hull = geometry::edges(&plan.outline).map(|e| e.closest(wall)).any(|s| s.distance < SAME);
    // The edges of all outlines have the inside on their left, but only that of the hull matters.
    let right = !hull && (from - wall).dot(left) < 0.0;
    tidy(if right { -left } else { left })
}

/// The same side as before, unless that is along the wall.
fn face_along(plan: &Floorplan, deck: usize, wall: Vec2, facing: Vec2) -> Option<Vec2> {
    let span = span_at(plan, deck, wall)?;
    let left = span.edge.direction(span.spot.along).perp();
    let side = facing.dot(left);
    (side.abs() > 0.1).then(|| tidy(left * side.signum()))
}

/// A new screen shows a camera that has none yet, or else the first. If there aren't any, it needs one.
pub fn new_screen(plan: &Floorplan, facing: Vec2) -> OpeningKind {
    let unused = cameras(plan).find(|(_, number)| screens_of(plan, *number).is_empty());
    let camera = unused.or(cameras(plan).next()).map(|(_, number)| number);
    let camera = camera.unwrap_or_else(|| free_number(plan, MachineKind::Camera));
    OpeningKind::Screen { camera, facing }
}

/// To start with: a hull of the usual size and one empty deck.
pub fn new_plan() -> Floorplan {
    let corner = |x, y, bend| Corner { at: vec2(x, y), bend };
    Floorplan {
        name: "New ship".into(),
        hull: WallKind::Reinforced,
        outline: vec![
            corner(-7.0, -12.0, 0.0),
            corner(7.0, -12.0, 0.0),
            corner(7.0, 6.0, 0.8),
            corner(3.0, 12.0, 0.0),
            corner(-3.0, 12.0, 0.8),
            corner(-7.0, 6.0, 0.0),
        ],
        decks: vec![DeckPlan::default()],
        ..Default::default()
    }
}

pub struct Document {
    /// Change it freely, and call `settle` when that is done.
    pub plan: Floorplan,
    pub path: Option<PathBuf>,
    /// As it was after the last finished change.
    settled: Floorplan,
    /// As it is in the file, if it was ever saved.
    saved: Option<Floorplan>,
    /// What the file contained when it was read or written last.
    on_disk: Option<String>,
    undo: Vec<Floorplan>,
    redo: Vec<Floorplan>,
}

impl Document {
    pub fn new(plan: Floorplan) -> Self {
        Self {
            settled: plan.clone(),
            saved: Some(plan.clone()),
            plan,
            path: None,
            on_disk: None,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    /// From what is in a file.
    pub fn opened(path: &Path, text: String) -> Result<Self, String> {
        let plan = Floorplan::from_file(&text);
        let plan = plan.map_err(|e| format!("Could not open {}: {e}", path.display()))?;
        let mut document = Self::new(plan);
        document.path = Some(path.into());
        document.on_disk = Some(text);
        Ok(document)
    }

    /// From a copy of something that was never saved.
    pub fn restored(copy: &Copy) -> Result<Self, String> {
        let plan = Floorplan::from_file(&copy.text)?;
        let path = copy.name.as_ref().map(PathBuf::from);
        // It is not the same as anything that is saved.
        Ok(Self { path, saved: None, ..Self::new(plan) })
    }

    /// Is this what was read from there, or written to it?
    pub fn is_from(&self, path: &Path, found: &[u8]) -> bool {
        self.path.as_deref() == Some(path)
            && self.on_disk.as_ref().is_some_and(|text| text.as_bytes() == found)
    }

    pub fn saved_to(&mut self, path: &Path, text: String) {
        self.path = Some(path.into());
        self.on_disk = Some(text);
        self.saved = Some(self.plan.clone());
    }

    pub fn is_saved(&self) -> bool {
        self.saved.as_ref() == Some(&self.plan)
    }

    /// Makes everything that changed since the last time one step that can be undone.
    pub fn settle(&mut self) {
        if self.plan != self.settled {
            self.undo.push(std::mem::replace(&mut self.settled, self.plan.clone()));
            self.redo.clear();
        }
    }

    /// As it was before the change that is being made now.
    pub fn settled(&self) -> &Floorplan {
        &self.settled
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || self.plan != self.settled
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        self.settle();
        if let Some(plan) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.plan, plan));
            self.settled = self.plan.clone();
        }
    }

    pub fn redo(&mut self) {
        self.settle();
        if let Some(plan) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.plan, plan));
            self.settled = self.plan.clone();
        }
    }
}

#[cfg(test)]
pub mod tests {
    use sim::{Choice, Mount, Opening, Prop, PropKind};

    use super::*;

    /// A small ship with everything in it: a bridge along the round bow, and two rooms behind it.
    pub fn small_ship() -> Floorplan {
        let mut plan = new_plan();
        plan.name = "Small ship".into();
        add_deck(&mut plan, 0);
        let points = |list: &[(f32, f32)]| list.iter().map(|&p| p.into()).collect::<Vec<Vec2>>();
        for (deck, room, can_be) in [
            (
                0,
                points(&[(-7.0, 6.0), (7.0, 6.0), (3.0, 12.0), (-3.0, 12.0)]),
                vec![RoomKind::Bridge],
            ),
            (
                0,
                points(&[(-7.0, -12.0), (1.0, -12.0), (1.0, 6.0), (-7.0, 6.0)]),
                vec![RoomKind::Corridor],
            ),
            (
                0,
                points(&[(1.0, -12.0), (7.0, -12.0), (7.0, 6.0), (1.0, 6.0)]),
                vec![RoomKind::Cargo, RoomKind::Medbay],
            ),
            (
                1,
                points(&[(-7.0, -12.0), (7.0, -12.0), (7.0, 6.0), (-7.0, 6.0)]),
                vec![RoomKind::Engineering, RoomKind::LifeSupport, RoomKind::Quarters],
            ),
            (
                1,
                points(&[(-7.0, 6.0), (7.0, 6.0), (3.0, 12.0), (-3.0, 12.0)]),
                vec![RoomKind::Corridor],
            ),
        ] {
            let room = add_room(&mut plan, deck, &room).unwrap();
            let choice = |kind| Choice { kind, weight: 10.0 };
            plan.decks[deck].rooms[room].can_be = can_be.into_iter().map(choice).collect();
        }
        plan.needs = vec![RoomKind::Bridge, RoomKind::Engineering];
        let deck = &mut plan.decks[0];
        let opening = |kind, x, y, width| Opening { kind, at: vec2(x, y), width };
        deck.openings = vec![
            opening(OpeningKind::Door, -2.0, 6.0, 1.8),
            opening(OpeningKind::Door, 1.0, 0.0, 1.8),
            opening(OpeningKind::Window, 0.0, 12.0, 3.0),
            opening(OpeningKind::Hatch, 7.0, -4.0, 2.6),
        ];
        deck.mounts = vec![
            Mount { kind: MachineKind::Engine, at: vec2(-3.0, -12.0) },
            Mount { kind: MachineKind::Turret(0), at: vec2(-7.0, 0.0) },
            Mount { kind: MachineKind::Camera(0), at: vec2(3.0, 12.0) },
        ];
        let along = Vec2::from_angle(0.4);
        let shape = Slat { middle: vec2(4.0, -8.0), along, half: vec2(0.6, 0.6) };
        deck.props = vec![Prop { kind: PropKind::Crate, shape }];
        plan.decks[1].openings = vec![opening(OpeningKind::Door, 0.0, 6.0, 1.8)];
        plan.stairs = vec![Stairs {
            kind: StairsKind::Stairs,
            upper_deck: 0,
            rect: sim::Rect::new(vec2(-6.85, -9.0), vec2(-5.35, -4.0)),
            down: Vec2::NEG_Y,
        }];
        plan
    }

    fn hull(index: usize) -> CornerId {
        CornerId { outline: OutlineId::Hull, index }
    }

    fn room(deck: usize, room: usize) -> OutlineId {
        OutlineId::Room { deck, room }
    }

    /// The game's own check, which includes that rooms follow the hull exactly.
    fn fits(plan: &Floorplan) -> bool {
        let mut plan = plan.clone();
        for room in plan.decks.iter_mut().flat_map(|d| &mut d.rooms) {
            room.can_be = vec![Choice { kind: RoomKind::Corridor, weight: 1.0 }];
        }
        plan.problem().is_none()
    }

    #[test]
    fn rooms_follow_the_hull() {
        let plan = small_ship();
        let bridge = &plan.decks[0].rooms[0].outline;
        let bends: Vec<f32> = bridge.iter().map(|c| c.bend).collect();
        assert_eq!(bends.iter().filter(|b| **b > 0.7).count(), 2, "{bends:?}");
        // The straight stern is not cut where the wall between the two rooms meets it.
        assert_eq!(plan.outline.len(), 6);
        assert!(fits(&plan), "{:?}", plan.problem());
        plan.build(1).unwrap();
    }

    #[test]
    fn a_part_of_a_bent_edge_keeps_its_shape() {
        let mut plan = new_plan();
        let arc = edge(&plan, hull(2)).unwrap();
        let (a, b) = (arc.point(0.25), arc.point(0.75));
        // Drawn clockwise, so it has to be turned around.
        add_room(&mut plan, 0, &[b, a, vec2(0.0, 0.0)]).unwrap();
        assert_eq!(plan.outline.len(), 8);
        for i in 0..=10 {
            let at = arc.point(i as f32 / 10.0);
            let off = geometry::edges(&plan.outline).map(|e| e.closest(at).distance);
            assert!(off.fold(f32::INFINITY, f32::min) < 1e-3);
        }
        let outline = &plan.decks[0].rooms[0].outline;
        assert!(geometry::area(&geometry::polygon(outline, 0.1)) > 0.0);
        assert!(outline.iter().any(|c| (c.bend - 0.4).abs() < 1e-3), "{outline:?}");
        assert!(fits(&plan), "{:?}", plan.problem());
    }

    #[test]
    fn shared_corners_move_together() {
        let mut plan = small_ship();
        // Of the hull, the bridge, the room behind it, and the two on the deck below.
        let at = vec2(7.0, 6.0);
        let index = plan.outline.iter().position(|c| c.at == at).unwrap();
        let shared = shared_corners(&plan, hull(index));
        assert_eq!(shared.len(), 5);
        move_walls(&mut plan, &[(shared, vec2(7.5, 6.0))]);
        assert!(all_outlines(&plan).all(|(_, o)| o.iter().all(|c| c.at != at)));
        assert!(fits(&plan), "{:?}", plan.problem());

        // Inside of the ship, only the same deck matters.
        let inside = vec2(1.0, 6.0);
        plan.decks[1].rooms[0].outline.push(Corner { at: inside, bend: 0.0 });
        let index = plan.decks[0].rooms[1].outline.iter().position(|c| c.at == inside).unwrap();
        let shared = shared_corners(&plan, CornerId { outline: room(0, 1), index });
        assert_eq!(shared.len(), 2);
    }

    #[test]
    fn what_is_on_a_wall_follows_it() {
        let mut plan = small_ship();
        // The stern goes back by 1 m, with the end of the wall between the two rooms and the engine.
        let corners = [vec2(-7.0, -12.0), vec2(7.0, -12.0)].map(|at| {
            let index = plan.outline.iter().position(|c| c.at == at).unwrap();
            (shared_corners(&plan, hull(index)), at - Vec2::Y)
        });
        move_walls(&mut plan, &corners);
        let has = |at| plan.decks[0].rooms[1].outline.iter().any(|c| same(c.at, at));
        assert!(has(vec2(1.0, -13.0)));
        assert_eq!(plan.decks[0].mounts[0].at, vec2(-3.0, -13.0));
        // This wall only got longer, so its door stays.
        assert_eq!(plan.decks[0].openings[1].at, vec2(1.0, 0.0));
        assert!(fits(&plan), "{:?}", plan.problem());
    }

    #[test]
    fn walls_that_others_meet_can_be_bent() {
        let mut plan = small_ship();
        // The stern, which the wall between the two rooms meets.
        bend_wall(&mut plan, hull(0), 0.6, true);
        assert_eq!(plan.outline.len(), 7);
        assert!((plan.outline[0].bend + plan.outline[1].bend - 0.6).abs() < 1e-4);
        assert!(plan.outline[1].at.y < -12.5, "{}", plan.outline[1].at);
        assert!(plan.decks[0].mounts[0].at.y < -12.5);
        assert!(fits(&plan), "{:?}", plan.problem());
        plan.build(1).unwrap();
    }

    #[test]
    fn shared_edges_bend_and_split_together() {
        let mut plan = small_ship();
        let is_wall = |e: &Edge| same(e.a, vec2(1.0, -12.0)) && same(e.b, vec2(1.0, 6.0));
        let (id, _) = edges(&plan, 0).find(|(_, e)| is_wall(e)).unwrap();
        let shared = shared_edges(&plan, id);
        assert_eq!(shared.len(), 2);
        bend_wall(&mut plan, id, 0.6, true);
        let bends: Vec<f32> =
            shared.iter().map(|(id, _)| corner(&plan, *id).unwrap().bend).collect();
        assert_eq!(bends, [0.6, -0.6]);

        let middle = edge(&plan, id).unwrap().point(0.25);
        split_edges(&mut plan, &shared, 0.25);
        let new = CornerId { index: id.index + 1, ..id };
        assert!(same(corner(&plan, new).unwrap().at, middle));
        let shared = shared_corners(&plan, new);
        assert_eq!(shared.len(), 2);
        // Removing it again leaves the wall as it was.
        remove_corners(&mut plan, &shared);
        let wall = edge(&plan, id).unwrap();
        assert!(is_wall(&wall) && (wall.bend - 0.6).abs() < 1e-3);
    }

    #[test]
    fn stairs_follow_their_decks() {
        let mut plan = small_ship();
        add_deck(&mut plan, 1);
        plan.stairs.push(Stairs { upper_deck: 1, ..plan.stairs[0] });
        add_deck(&mut plan, 0);
        assert_eq!(plan.stairs.iter().map(|s| s.upper_deck).collect::<Vec<_>>(), [0, 2]);
        remove_deck(&mut plan, 1);
        assert_eq!(plan.stairs.iter().map(|s| s.upper_deck).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn rooms_move_with_what_is_in_them() {
        let mut plan = small_ship();
        // An own window at the stern end of the cargo hold, and paint on both sides of its wall.
        let side = |x| sim::WallMaterial {
            at: vec2(1.0, -5.0),
            facing: vec2(x, 0.0),
            material: sim::Material::Rust,
        };
        plan.decks[0].materials = vec![side(1.0), side(-1.0)];
        let before = plan.clone();
        move_room(&mut plan, 0, 2, vec2(3.0, 1.0));
        let (old, new) = (&before.decks[0], &plan.decks[0]);
        for (a, b) in old.rooms[2].outline.iter().zip(&new.rooms[2].outline) {
            assert!(same(a.at + vec2(3.0, 1.0), b.at));
        }
        assert_eq!(new.rooms[..2], old.rooms[..2]);
        assert!(same(new.props[0].shape.middle, vec2(7.0, -7.0)));
        // The door belongs to the corridor as well, so it stays, and the paint on that side too.
        assert_eq!(new.openings, old.openings);
        assert_eq!(new.materials[0].at, vec2(4.0, -4.0));
        assert_eq!(new.materials[1], old.materials[1]);
    }

    #[test]
    fn rooms_can_be_copied_to_the_other_side() {
        let mut plan = small_ship();
        plan.decks[0].rooms.truncate(1);
        assert_eq!(mirror_room(&mut plan, 0, 0), None, "the bridge is on both sides");
        // Along the bow, with a round wall.
        let corners = [vec2(1.0, 6.0), vec2(7.0, 6.0), vec2(3.0, 12.0), vec2(1.0, 12.0)];
        plan.decks[0].rooms.clear();
        let room = add_room(&mut plan, 0, &corners).unwrap();
        plan.decks[0].props[0].shape.middle = vec2(3.0, 8.0);
        let door = Opening { kind: OpeningKind::Door, at: vec2(1.0, 9.0), width: 1.8 };
        plan.decks[0].openings = vec![door];
        let copy = mirror_room(&mut plan, 0, room).unwrap();
        let corners = &plan.decks[0].rooms[copy].outline;
        assert!(corners.iter().any(|c| same(c.at, vec2(-7.0, 6.0))));
        assert!(geometry::area(&geometry::polygon(corners, 0.05)) > 0.0);
        // On the round wall of the hull, exactly.
        assert_eq!(shared_edges(&plan, hull(4)).len(), 3);
        assert_eq!(plan.decks[0].openings[1].at, vec2(-1.0, 9.0));
        assert_eq!(plan.decks[0].props[1].shape.middle, vec2(-3.0, 8.0));
    }

    #[test]
    fn rooms_can_be_cut_in_two() {
        let mut plan = small_ship();
        let area = |plan: &Floorplan, room: usize| {
            geometry::area(&geometry::polygon(&plan.decks[0].rooms[room].outline, 0.02))
        };
        let bridge = area(&plan, 0);
        // From the round part of the bow to a corner, and then a plain rectangle.
        let round = tidy(edge(&plan, hull(2)).unwrap().point(0.5));
        let new = cut_room(&mut plan, 0, round, vec2(-7.0, 6.0)).unwrap();
        assert!((area(&plan, 0) + area(&plan, new) - bridge).abs() < 0.01);
        assert_eq!(plan.decks[0].rooms[new].can_be, plan.decks[0].rooms[0].can_be);
        assert!(fits_walls(&plan));
        cut_room(&mut plan, 0, vec2(1.0, -3.0), vec2(7.0, -3.0)).unwrap();
        assert!((area(&plan, 2) + area(&plan, 4) - 6.0 * 18.0).abs() < 0.01);
        assert!(fits_walls(&plan));

        let before = plan.clone();
        assert!(cut_room(&mut plan, 0, vec2(1.0, -2.0), vec2(1.0, 3.0)).is_err(), "along a wall");
        assert!(cut_room(&mut plan, 0, vec2(-7.0, 0.0), vec2(7.0, 0.0)).is_err(), "two rooms");
        assert_eq!(plan, before);
    }

    /// Without looking at doors.
    fn fits_walls(plan: &Floorplan) -> bool {
        let problems = crate::problems::problems(plan);
        problems.iter().all(|p| p.text.contains("The game") || p.text.contains("left over"))
            && plan.problem().is_none_or(|p| p.contains("reached"))
    }

    #[test]
    fn files_of_the_first_version_can_be_opened() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../sim/tests/files");
        let document = crate::desktop::open(&folder.join("floorplan-1.json")).unwrap();
        assert!(document.is_saved() && !document.plan.stairs.is_empty());
        assert!(document.plan.stairs.iter().all(|s| s.kind == StairsKind::Stairs));
        assert!(document.plan.decks.iter().all(|d| d.materials.is_empty()));
        assert_eq!(crate::problems::problems(&document.plan), []);
    }

    #[test]
    fn openings_and_mounts_stay_on_walls() {
        let mut plan = small_ship();
        let door = ObjectId::Opening { deck: 0, index: 1 };
        move_object(&mut plan, door, vec2(1.7, 2.0));
        assert_eq!(object_place(&plan, door), Some(vec2(1.0, 2.0)));
        let hatch = ObjectId::Opening { deck: 0, index: 3 };
        move_object(&mut plan, hatch, vec2(1.7, 2.0));
        assert_eq!(object_place(&plan, hatch), Some(vec2(7.0, 2.0)));
        assert_eq!(free_number(&plan, MachineKind::Turret), 1);
    }

    /// With a screen between the bridge and the room behind it, which shows camera 0.
    fn with_screen() -> (Floorplan, ObjectId) {
        let mut plan = small_ship();
        let at = vec2(-5.0, 6.0);
        let kind = new_screen(&plan, face(&plan, 0, at, vec2(-5.0, 7.0)));
        plan.decks[0].openings.push(Opening { kind, at, width: 2.0 });
        (plan, ObjectId::Opening { deck: 0, index: 4 })
    }

    fn facing(plan: &Floorplan, id: ObjectId) -> Vec2 {
        let ObjectId::Opening { deck, index } = id else { panic!("not a screen") };
        let kind = plan.decks[deck].openings[index].kind;
        let OpeningKind::Screen { facing, .. } = kind else { panic!("not a screen") };
        facing
    }

    #[test]
    fn screens_stay_with_their_camera() {
        let (mut plan, screen) = with_screen();
        assert_eq!(camera_of(&plan, screen), Some(0));
        plan.build(1).unwrap();
        plan.decks[1].mounts.push(Mount { kind: MachineKind::Camera(1), at: vec2(0.0, -12.0) });
        let kind = new_screen(&plan, Vec2::Y);
        plan.decks[1].openings.push(Opening { kind, at: vec2(-4.0, 6.0), width: 2.0 });
        let other = ObjectId::Opening { deck: 1, index: 1 };
        assert_eq!(camera_of(&plan, other), Some(1), "the camera without a screen");

        renumber(&mut plan, 0, 2, MachineKind::Camera(7));
        assert_eq!((camera_of(&plan, screen), camera_of(&plan, other)), (Some(7), Some(1)));
        // They are swapped, and both screens still show the same as before.
        renumber(&mut plan, 0, 2, MachineKind::Camera(1));
        assert_eq!((camera_of(&plan, screen), camera_of(&plan, other)), (Some(1), Some(7)));
        assert_eq!(plan.decks[1].mounts[0].kind, MachineKind::Camera(7));
        assert_eq!(plan.problem(), None);

        // The screen of one that is gone doesn't get the next one by accident.
        remove_object(&mut plan, ObjectId::Mount { deck: 0, index: 2 });
        assert_eq!(camera_of(&plan, screen), Some(1));
        assert_eq!(free_number(&plan, MachineKind::Camera), 0);
        renumber(&mut plan, 1, 0, MachineKind::Camera(0));
        assert_eq!(free_number(&plan, MachineKind::Camera), 2);
    }

    #[test]
    fn screens_face_one_side_of_their_wall() {
        let (mut plan, screen) = with_screen();
        assert_eq!(facing(&plan, screen), Vec2::Y);
        turn_object(&mut plan, screen);
        assert_eq!(facing(&plan, screen), Vec2::NEG_Y);
        // To the wall between the other two rooms, from starboard.
        move_object(&mut plan, screen, vec2(1.3, -5.0));
        assert_eq!(facing(&plan, screen), Vec2::X);
        // On the hull only the inside makes sense.
        assert_eq!(face(&plan, 0, vec2(7.0, 0.0), vec2(9.0, 0.0)), Vec2::NEG_X);

        // It turns together with its wall.
        let (id, _) = edges(&plan, 0)
            .find(|(_, e)| same(e.a, vec2(1.0, -12.0)) && same(e.b, vec2(1.0, 6.0)))
            .unwrap();
        let corners = shared_corners(&plan, id);
        move_walls(&mut plan, &[(corners, vec2(-3.0, -12.0))]);
        let wall = vec2(4.0, 18.0).normalize();
        assert!(facing(&plan, screen).dot(wall).abs() < 1e-3, "{}", facing(&plan, screen));
        assert!(facing(&plan, screen).x > 0.9);
        assert!(plan.decks[0].openings[4].at.x < 1.0);
    }

    #[test]
    fn changes_can_be_undone_and_redone() {
        let mut document = Document::new(small_ship());
        document.plan.name = "A".into();
        document.plan.name = "B".into();
        document.settle();
        document.settle();
        document.plan.name = "C".into();
        document.undo();
        assert_eq!(document.plan.name, "B");
        document.undo();
        assert_eq!(document.plan.name, "Small ship");
        assert!(!document.can_undo() && document.is_saved());
        document.redo();
        document.redo();
        assert_eq!(document.plan.name, "C");
        document.undo();
        document.plan.name = "D".into();
        document.settle();
        assert!(!document.can_redo());
    }
}
