//! What is being edited, with its history and its file. Knows nothing about the window.

use std::path::{Path, PathBuf};

use glam::{Vec2, vec2};
use sim::{Corner, DeckPlan, Floorplan, MachineKind, Opening, OpeningKind, RoomKind, RoomPlan};

use crate::geometry::{self, Edge, SAME, same};

/// The hull is the same on all decks, but each room is only on one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutlineId {
    Hull,
    Room { deck: usize, room: usize },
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
    Opening { deck: usize, index: usize },
    Mount { deck: usize, index: usize },
    Prop { deck: usize, index: usize },
    Stairs(usize),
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
    /// None for the hull and stairs, which are on more than one.
    pub fn deck(self) -> Option<usize> {
        match self {
            Self::Outline(id) | Self::Corner(CornerId { outline: id, .. }) | Self::Edge(CornerId { outline: id, .. }) => match id {
                OutlineId::Hull => None,
                OutlineId::Room { deck, .. } => Some(deck),
            },
            Self::Object(
                ObjectId::Opening { deck, .. }
                | ObjectId::Mount { deck, .. }
                | ObjectId::Prop { deck, .. },
            ) => Some(deck),
            Self::Object(ObjectId::Stairs(_)) => None,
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
        OutlineId::Room { deck, room } => {
            plan.decks.get(deck)?.rooms.get(room).map(|r| &r.outline)
        }
    }
}

fn outline_mut(plan: &mut Floorplan, id: OutlineId) -> &mut Vec<Corner> {
    match id {
        OutlineId::Hull => &mut plan.outline,
        OutlineId::Room { deck, room } => &mut plan.decks[deck].rooms[room].outline,
    }
}

pub fn corner(plan: &Floorplan, id: CornerId) -> Option<Corner> {
    outline(plan, id.outline)?.get(id.index).copied()
}

pub fn edge(plan: &Floorplan, id: CornerId) -> Option<Edge> {
    let outline = outline(plan, id.outline)?;
    (id.index < outline.len()).then(|| geometry::edge(outline, id.index))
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

/// The bend is given for those edges that don't go the other way.
pub fn set_bend(plan: &mut Floorplan, edges: &[(CornerId, bool)], bend: f32) {
    for (id, back) in edges {
        outline_mut(plan, id.outline)[id.index].bend = if *back { -bend } else { bend };
    }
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

fn split(outline: &mut Vec<Corner>, index: usize, along: f32) {
    let edge = geometry::edge(outline, index);
    outline[index].bend = edge.bend * along;
    let corner = Corner { at: edge.point(along), bend: edge.bend * (1.0 - along) };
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
fn remove_corner(outline: &mut Vec<Corner>, index: usize) {
    let before = (index + outline.len() - 1) % outline.len();
    let (first, second) = (geometry::edge(outline, before), geometry::edge(outline, index));
    let both = Edge { a: first.a, b: second.b, bend: first.bend + second.bend };
    let smooth = both.closest(first.b).distance < 0.01;
    outline[before].bend = if smooth { both.bend } else { 0.0 };
    outline.remove(index);
}

/// Makes outlines on a deck that touch share their corners, so that they stay together when these are
/// moved: where a corner is in the middle of someone else's edge, that gets one too. Also removes
/// corners that are at the same place as the next one.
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
        while let Some((id, along)) = edges(plan, deck).find_map(|(id, edge)| {
            let spot = edge.closest(at);
            let between = !same(at, edge.a) && !same(at, edge.b);
            (spot.distance < SAME && between).then_some((id, spot.along))
        }) {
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
    plan.decks[deck].rooms.push(RoomPlan { outline, can_be: Vec::new() });
    stitch(plan, deck);
    Some(plan.decks[deck].rooms.len() - 1)
}

fn follow(plan: &Floorplan, deck: usize, points: &[Vec2]) -> Vec<Corner> {
    let bend = |a, b| wall_bend(plan, deck, a, b);
    let next = |i: usize| points[(i + 1) % points.len()];
    points.iter().enumerate().map(|(i, at)| Corner { at: *at, bend: bend(*at, next(i)) }).collect()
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
}

/// Together with the stairs from and to it.
pub fn remove_deck(plan: &mut Floorplan, deck: usize) {
    plan.decks.remove(deck);
    plan.stairs.retain(|s| s.upper_deck != deck && s.upper_deck + 1 != deck);
    plan.stairs.iter_mut().filter(|s| s.upper_deck > deck).for_each(|s| s.upper_deck -= 1);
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

/// Openings are in walls and mounts on the hull, so that is where they go. Others stay.
pub fn settle_object(plan: &Floorplan, id: ObjectId, to: Vec2) -> Vec2 {
    let closest = |deck, hull_only: bool| {
        edges(plan, deck)
            .filter(|(id, _)| !hull_only || id.outline == OutlineId::Hull)
            .map(|(_, edge)| edge.closest(to))
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
            .map_or(to, |spot| spot.at)
    };
    match id {
        ObjectId::Opening { deck, index } => {
            let hatch = |o: &Opening| o.kind == OpeningKind::Hatch;
            closest(deck, plan.decks[deck].openings.get(index).is_some_and(hatch))
        }
        ObjectId::Mount { deck, .. } => closest(deck, true),
        ObjectId::Prop { .. } | ObjectId::Stairs(_) => to,
    }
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
        ObjectId::Mount { deck, index } => plan.decks.get(deck)?.mounts.get(index).map(|m| m.at),
        ObjectId::Prop { deck, index } => {
            plan.decks.get(deck)?.props.get(index).map(|p| p.shape.middle)
        }
        ObjectId::Stairs(index) => plan.stairs.get(index).map(|s| s.rect.center()),
    }
}

pub fn move_object(plan: &mut Floorplan, id: ObjectId, to: Vec2) {
    let to = settle_object(plan, id, to);
    match id {
        ObjectId::Opening { deck, index } => plan.decks[deck].openings[index].at = to,
        ObjectId::Mount { deck, index } => plan.decks[deck].mounts[index].at = to,
        ObjectId::Prop { deck, index } => plan.decks[deck].props[index].shape.middle = to,
        ObjectId::Stairs(index) => {
            let rect = &mut plan.stairs[index].rect;
            let half = rect.size() * 0.5;
            *rect = sim::Rect { min: to - half, max: to + half };
        }
    }
}

pub fn remove_object(plan: &mut Floorplan, id: ObjectId) {
    match id {
        ObjectId::Opening { deck, index } => _ = plan.decks[deck].openings.remove(index),
        ObjectId::Mount { deck, index } => _ = plan.decks[deck].mounts.remove(index),
        ObjectId::Prop { deck, index } => _ = plan.decks[deck].props.remove(index),
        ObjectId::Stairs(index) => _ = plan.stairs.remove(index),
    }
}

/// Turns it by 90 degrees to the left. Openings and mounts turn with their wall.
pub fn turn_object(plan: &mut Floorplan, id: ObjectId) {
    match id {
        ObjectId::Prop { deck, index } => {
            let along = &mut plan.decks[deck].props[index].shape.along;
            *along = along.perp();
        }
        ObjectId::Stairs(index) => {
            let stairs = &mut plan.stairs[index];
            let (middle, half) = (stairs.rect.center(), stairs.rect.size() * 0.5);
            let half = vec2(half.y, half.x);
            stairs.rect = sim::Rect { min: middle - half, max: middle + half };
            stairs.down = stairs.down.perp();
        }
        ObjectId::Opening { .. } | ObjectId::Mount { .. } => {}
    }
}

/// Every camera has its own number, and every turret too. This is the first that is free.
pub fn free_number(plan: &Floorplan, make: fn(u8) -> MachineKind) -> u8 {
    let taken = |kind| plan.decks.iter().flat_map(|d| &d.mounts).any(|m| m.kind == kind);
    (0..u8::MAX).find(|n| !taken(make(*n))).unwrap_or(u8::MAX)
}

/// To start with: a hull of the usual size and one empty deck.
pub fn new_plan() -> Floorplan {
    let corner = |x, y, bend| Corner { at: vec2(x, y), bend };
    Floorplan {
        name: "New ship".into(),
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
    /// As it is in the file.
    saved: Floorplan,
    /// What the file contained when it was read or written last.
    on_disk: Option<String>,
    undo: Vec<Floorplan>,
    redo: Vec<Floorplan>,
}

/// Why something was not saved.
#[derive(Debug, PartialEq)]
pub enum SaveError {
    /// There is something else in the file, which would be lost.
    WouldReplace,
    Failed(String),
}

impl Document {
    pub fn new(plan: Floorplan) -> Self {
        Self {
            settled: plan.clone(),
            saved: plan.clone(),
            plan,
            path: None,
            on_disk: None,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        let failed = |e: &dyn std::fmt::Display| format!("Could not open {}: {e}", path.display());
        let text = std::fs::read_to_string(path).map_err(|e| failed(&e))?;
        let plan = serde_json::from_str(&text).map_err(|e| failed(&e))?;
        let mut document = Self::new(plan);
        document.path = Some(path.into());
        document.on_disk = Some(text);
        Ok(document)
    }

    /// `replace` allows it to overwrite a file that has something else in it than what was read from or
    /// written to it here.
    pub fn save(&mut self, path: &Path, replace: bool) -> Result<(), SaveError> {
        self.settle();
        let failed = |e: std::io::Error| {
            SaveError::Failed(format!("Could not save {}: {e}", path.display()))
        };
        match std::fs::read(path) {
            Ok(found) => {
                let ours = self.path.as_deref() == Some(path)
                    && self.on_disk.as_ref().is_some_and(|text| text.as_bytes() == found);
                if !ours && !replace {
                    return Err(SaveError::WouldReplace);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(failed(e)),
        }
        let mut text =
            serde_json::to_string_pretty(&self.plan).expect("floorplans are serialisable");
        text.push('\n');
        std::fs::write(path, &text).map_err(failed)?;
        self.path = Some(path.into());
        self.on_disk = Some(text);
        self.saved = self.plan.clone();
        Ok(())
    }

    pub fn is_saved(&self) -> bool {
        self.plan == self.saved
    }

    /// Makes everything that changed since the last time one step that can be undone.
    pub fn settle(&mut self) {
        if self.plan != self.settled {
            self.undo.push(std::mem::replace(&mut self.settled, self.plan.clone()));
            self.redo.clear();
        }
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
    use sim::{Mount, Prop, PropKind, Slat, Stairs};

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
        ] {
            let room = add_room(&mut plan, deck, &room).unwrap();
            plan.decks[deck].rooms[room].can_be = can_be;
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
        plan.stairs = vec![Stairs {
            upper_deck: 0,
            rect: sim::Rect::new(vec2(-6.0, -9.0), vec2(-4.0, -4.0)),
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

    /// Is every edge along the hull also an edge of the hull?
    fn is_stitched(plan: &Floorplan) -> bool {
        (0..plan.decks.len()).all(|deck| {
            edges(plan, deck).all(|(id, edge)| {
                let on = geometry::edges(&plan.outline).any(|h| {
                    geometry::bend_along(&h, edge.a, edge.b).is_some_and(|b| {
                        (b - edge.bend).abs() < 1e-3
                    })
                });
                let shared = shared_edges(plan, id);
                !on || shared.iter().any(|(id, _)| id.outline == OutlineId::Hull)
            })
        })
    }

    #[test]
    fn rooms_follow_the_hull_and_share_its_edges() {
        let plan = small_ship();
        let bridge = &plan.decks[0].rooms[0].outline;
        let bends: Vec<f32> = bridge.iter().map(|c| c.bend).collect();
        assert_eq!(bends.iter().filter(|b| **b > 0.7).count(), 2, "{bends:?}");
        // Where the wall between the two rooms meets the stern, on all decks.
        assert!(plan.outline.iter().any(|c| same(c.at, vec2(1.0, -12.0))));
        assert!(is_stitched(&plan));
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
        assert!(is_stitched(&plan));
    }

    #[test]
    fn shared_corners_move_together() {
        let mut plan = small_ship();
        // Of the hull, the bridge, the room behind it, and the one on the deck below.
        let at = vec2(7.0, 6.0);
        let index = plan.outline.iter().position(|c| c.at == at).unwrap();
        let shared = shared_corners(&plan, hull(index));
        assert_eq!(shared.len(), 4);
        move_corners(&mut plan, &shared, vec2(7.5, 6.0));
        assert!(all_outlines(&plan).all(|(_, o)| o.iter().all(|c| c.at != at)));
        assert!(is_stitched(&plan));

        // Inside of the ship, only the same deck matters.
        let inside = vec2(1.0, 6.0);
        plan.decks[1].rooms[0].outline.push(Corner { at: inside, bend: 0.0 });
        let index = plan.decks[0].rooms[1].outline.iter().position(|c| c.at == inside).unwrap();
        let shared = shared_corners(&plan, CornerId { outline: room(0, 1), index });
        assert_eq!(shared.len(), 3);
    }

    #[test]
    fn shared_edges_bend_and_split_together() {
        let mut plan = small_ship();
        let is_wall = |e: &Edge| same(e.a, vec2(1.0, -12.0)) && same(e.b, vec2(1.0, 6.0));
        let (id, _) = edges(&plan, 0).find(|(_, e)| is_wall(e)).unwrap();
        let shared = shared_edges(&plan, id);
        assert_eq!(shared.len(), 2);
        set_bend(&mut plan, &shared, 0.6);
        let bends: Vec<f32> = shared.iter().map(|(id, _)| corner(&plan, *id).unwrap().bend).collect();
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

    #[test]
    fn files_stay_the_same_and_are_not_replaced_silently() {
        let folder = std::env::temp_dir().join(format!("editor-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (path, other) = (folder.join("ship.json"), folder.join("other.json"));
        let mut document = Document::new(small_ship());
        document.save(&path, false).unwrap();
        assert_eq!(Document::open(&path).unwrap().plan, small_ship());

        document.plan.name = "Changed".into();
        assert!(!document.is_saved());
        document.save(&path, false).unwrap();
        assert!(document.is_saved());

        // Someone else wrote to it, or it is another file.
        std::fs::write(&path, "theirs").unwrap();
        std::fs::write(&other, "theirs").unwrap();
        assert_eq!(document.save(&path, false), Err(SaveError::WouldReplace));
        assert_eq!(document.save(&other, false), Err(SaveError::WouldReplace));
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "theirs");
        assert!(Document::open(&path).is_err());
        document.save(&other, true).unwrap();
        assert_eq!(document.path.as_deref(), Some(&*other));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
