//! Roofs of ships: the hull, rounded or slanted along its edge, with raised parts and other things on
//! it. How people get around on them is in `roof_walk.rs`. What rooms became must never change them, as that
//! would show from outside what is where.

use glam::{Vec2, Vec3, Vec3Swizzles};
use serde::{Deserialize, Serialize};

use crate::{
    Corner, DECK_HEIGHT, Material, Slat,
    shapes::{self, Shape},
    shipwright::{points, trace},
};

/// Of a round edge, from the rim up. Each is flat.
const STRIPS: usize = 4;
/// Corners that turn less than this, in radians, are on a straight edge.
const STRAIGHT: f32 = 2e-3;
/// Distances smaller than this are rounding errors, in metres.
const TOLERANCE: f32 = 1e-4;
/// Corners closer than this are the same one.
const SAME: f32 = 4e-3;
/// Nothing smaller is left over, in square metres.
const SLIVER: f32 = 1e-4;

/// What a roof is like from its rim inwards. The height of a place only depends on how far it is from
/// the closest edge.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum RoofEdge {
    /// Level with the rim.
    Flat,
    /// Narrow ones are bevels. Where they are too wide for the outline, they meet in a ridge.
    Slope { height: f32, width: f32 },
    /// Steepest at the rim, where it is twice as steep as a `Slope` of the same size.
    Round { height: f32, width: f32 },
}

impl RoofEdge {
    /// Its height and width.
    pub fn size(&self) -> Vec2 {
        match *self {
            Self::Flat => Vec2::ZERO,
            Self::Slope { height, width } | Self::Round { height, width } => {
                Vec2::new(height, width)
            }
        }
    }

    fn problem(&self, highest: f32) -> Option<String> {
        let Vec2 { x: height, y: width } = self.size();
        if !(0.0..=highest + 1e-3).contains(&height) {
            return Some(format!("has to be 0 to {highest} m high"));
        }
        let flat = *self == Self::Flat;
        let widths = 0.05..=Roof::WIDEST;
        (!flat && !widths.contains(&width))
            .then(|| format!("has to be 0.05 to {} m wide", Roof::WIDEST))
    }

    /// How far from the rim and how high above it the flat strips start and end.
    fn steps(&self) -> Vec<Vec2> {
        let Vec2 { x: height, y: width } = self.size();
        let count = match self {
            Self::Flat => 0,
            Self::Slope { .. } => 1,
            Self::Round { .. } => STRIPS,
        };
        let step = |i: usize| {
            let along = i as f32 / count.max(1) as f32;
            let up = if count > 1 { along * (2.0 - along) } else { along };
            Vec2::new(width * along, height * up)
        };
        (0..=count).map(step).collect()
    }
}

/// It starts at the outline of the floors, at `DECK_HEIGHT` above the top deck.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Roof {
    pub edge: RoofEdge,
    /// `None` is worn metal.
    pub material: Option<Material>,
    pub parts: Vec<RoofPart>,
    pub items: Vec<RoofItem>,
}

impl Default for Roof {
    fn default() -> Self {
        let edge = RoofEdge::Round { height: 0.8, width: 1.8 };
        Self { edge, material: None, parts: Vec::new(), items: Vec::new() }
    }
}

/// Something raised, with upright sides below its edge. It can stand on another one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoofPart {
    /// Convex and counter-clockwise, like the hull.
    pub outline: Vec<Corner>,
    /// Of its top, above the highest place that it stands on.
    pub height: f32,
    /// Its height is a part of `height`.
    pub edge: RoofEdge,
    pub material: Option<Material>,
}

/// Something on the roof that isn't for walking on.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoofItem {
    pub kind: RoofItemKind,
    pub at: Vec2,
    /// In radians. With 0, its length is along X.
    pub turn: f32,
    /// Length, width and height.
    pub size: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoofItemKind {
    Antenna,
    Vent,
    Spire,
    Dome,
    Pipe,
}

/// A flat piece of a roof, in the space of its ship.
#[derive(Clone, Debug, PartialEq)]
pub struct RoofFace {
    /// Convex, and counter-clockwise when seen from outside. Next to each other on the same part, they
    /// have the same corners.
    pub corners: Vec<Vec3>,
    pub normal: Vec3,
    /// Upright, around a raised part. All others can be seen from above.
    pub side: bool,
    /// Which of `Roof::parts` it belongs to, or `None` for the hull.
    pub part: Option<usize>,
}

impl RoofFace {
    /// People can walk on everything that isn't steeper than this, in radians.
    pub const STEEPEST: f32 = 0.79;

    pub fn is_walkable(&self) -> bool {
        self.normal.z >= Self::STEEPEST.cos()
    }

    /// Distance along a line, only from outside.
    pub(crate) fn raycast(&self, origin: Vec3, dir: Vec3) -> Option<f32> {
        let Self { corners, normal, .. } = self;
        let speed = -dir.dot(*normal);
        let distance = (origin - corners[0]).dot(*normal) / speed;
        if speed < 1e-6 || distance < 0.0 {
            return None;
        }
        let at = origin + dir * distance;
        let next = corners.iter().cycle().skip(1);
        let mut edges = corners.iter().zip(next);
        edges.all(|(a, b)| (b - a).cross(at - a).dot(*normal) >= -1e-4).then_some(distance)
    }

    /// Of tops.
    pub(crate) fn height(&self, at: Vec2) -> f32 {
        let from = self.corners[0];
        from.z - (at - from.xy()).dot(self.normal.xy()) / self.normal.z
    }

    /// From above.
    fn shape(&self) -> Shape {
        self.corners.iter().map(|corner| corner.xy()).collect()
    }

    /// How far a point is inside, from above. Below 0 outside.
    fn inside(&self, at: Vec2) -> f32 {
        let next = self.corners.iter().cycle().skip(1);
        let edges = self.corners.iter().zip(next);
        let depth =
            |(a, b): (&Vec3, &Vec3)| (b.xy() - a.xy()).normalize_or_zero().perp_dot(at - a.xy());
        edges.map(depth).fold(f32::INFINITY, f32::min)
    }
}

/// What a `Roof` looks like on a hull.
#[derive(Clone, Debug, PartialEq)]
pub struct RoofShape {
    faces: Vec<RoofFace>,
    items: Vec<Standing>,
}

/// An item, as a box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Standing {
    pub shape: Slat,
    pub bottom: f32,
    pub top: f32,
}

impl Standing {
    /// Distance along a line. It goes down into the roof, which isn't level.
    pub(crate) fn raycast(&self, origin: Vec3, dir: Vec3) -> Option<f32> {
        self.shape.raycast_box(origin, dir, self.bottom - 1.0, self.top)
    }
}

impl Roof {
    /// For the outline of a hull. Parts that aren't above it are left out.
    pub fn shape(&self, outline: &[Vec2]) -> RoofShape {
        let mut faces = cover(outline, &self.edge, DECK_HEIGHT, None);
        let outlines = self.parts.iter().map(|part| points(&trace(&part.outline))).enumerate();
        // Whatever is on another one is smaller.
        let mut outlines: Vec<(usize, Shape)> = outlines.collect();
        outlines.sort_by(|(_, a), (_, b)| shapes::area(b).total_cmp(&shapes::area(a)));
        for (number, outline) in outlines {
            if outline.len() < 3 {
                continue;
            }
            let part = &self.parts[number];
            let mut base = f32::NEG_INFINITY;
            let mut left = Vec::new();
            for face in &faces {
                if face.side {
                    left.push(face.clone());
                    continue;
                }
                let (under, around) = shapes::cut(&face.shape(), &outline);
                let Some(under) = under else {
                    left.push(face.clone());
                    continue;
                };
                base = under.iter().map(|at| face.height(*at)).fold(base, f32::max);
                left.extend(around.into_iter().map(|piece| {
                    let corners = piece.into_iter().map(|at| at.extend(face.height(at)));
                    RoofFace { corners: corners.collect(), ..face.clone() }
                }));
            }
            if base == f32::NEG_INFINITY {
                continue;
            }
            let rim = (base + part.height - part.edge.size().x).max(base);
            // From straight below, which can't be higher than what is there in between, as roofs are
            // never hollow.
            let below = |at: Vec2| height_at(&faces, at, 0.05).map_or(DECK_HEIGHT, |(z, _)| z);
            for (a, b) in shapes::edges(&straightened(&outline)) {
                let corners =
                    vec![a.extend(below(a)), b.extend(below(b)), b.extend(rim), a.extend(rim)];
                left.extend(face(corners, true, Some(number)));
            }
            left.extend(cover(&outline, &part.edge, rim, Some(number)));
            faces = left;
        }
        let mut shape = RoofShape { faces, items: Vec::new() };
        let items = self.items.iter().filter_map(|item| {
            let (bottom, _) = shape.at(item.at)?;
            let half = item.size.xy() * 0.5;
            let slat = Slat { middle: item.at, along: Vec2::from_angle(item.turn), half };
            Some(Standing { shape: slat, bottom, top: bottom + item.size.z })
        });
        shape.items = items.collect();
        shape
    }
}

/// The part of a roof that something is wrong with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoofPlace {
    /// The roof itself, without anything on it.
    Hull,
    Part(usize),
    Item(usize),
}

impl Roof {
    /// How high it can be, in metres.
    pub const HIGHEST: f32 = 4.0;
    /// And together with what is on it.
    pub const HIGHEST_ITEM: f32 = 8.0;
    /// The widest edge, and the largest items.
    pub const WIDEST: f32 = 20.0;
    pub const LOWEST_PART: f32 = 0.1;
    /// Larger roofs can have more, in proportion to their area.
    const MOST_PARTS: usize = 32;
    const MOST_ITEMS: usize = 64;
    const AREA_FOR_MOST: f32 = 300.0;

    /// Everything that is wrong with it on a hull, and where.
    pub fn problems(&self, hull: &[Vec2]) -> Vec<(RoofPlace, String)> {
        let mut found = Vec::new();
        let mut add = |at, text: String| found.push((at, text));
        let size = (shapes::area(hull).abs() / Self::AREA_FOR_MOST).max(1.0);
        let [parts, items] =
            [Self::MOST_PARTS, Self::MOST_ITEMS].map(|most| (most as f32 * size) as usize);
        if self.parts.len() > parts || self.items.len() > items {
            let text = format!("a roof can have {parts} raised parts and {items} items at most");
            // The shape takes too long with any number of them.
            return vec![(RoofPlace::Hull, text)];
        }
        if let Some(problem) = self.edge.problem(Self::HIGHEST) {
            add(RoofPlace::Hull, format!("the edge of the roof {problem}"));
        }
        let outlines: Vec<Shape> =
            self.parts.iter().map(|part| points(&trace(&part.outline))).collect();
        let out = |shape: &Shape, at: &Vec2| shapes::nearest(shape, *at).distance > 0.02;
        for (i, (part, outline)) in self.parts.iter().zip(&outlines).enumerate() {
            let mut fail = |problem: &str| {
                add(RoofPlace::Part(i), format!("raised part {i} of the roof {problem}"));
            };
            let corners = straightened(outline);
            let turns = |i: usize| {
                let [a, b, c] = [i, i + 1, i + 2].map(|i| corners[i % corners.len()]);
                (b - a).perp_dot(c - b)
            };
            let convex = corners.len() > 2 && (0..corners.len()).all(|i| turns(i) > 0.0);
            // One that goes around twice also turns to the left everywhere.
            let around: f32 = if convex {
                let turn = |i: usize| {
                    let [a, b, c] = [i, i + 1, i + 2].map(|i| corners[i % corners.len()]);
                    (b - a).angle_to(c - b)
                };
                (0..corners.len()).map(turn).sum()
            } else {
                0.0
            };
            if !convex || around > 7.0 || shapes::area(&corners) < 0.05 {
                fail("has to be convex and counter-clockwise");
                continue;
            }
            if outline.iter().any(|at| out(&hull.to_vec(), at)) {
                fail("sticks out of the hull");
            }
            if !(Self::LOWEST_PART..=Self::HIGHEST).contains(&part.height) {
                let (low, high) = (Self::LOWEST_PART, Self::HIGHEST);
                fail(&format!("has to be {low} to {high} m high"));
            } else if let Some(problem) = part.edge.problem(part.height) {
                fail(&format!("has an edge that {problem}"));
            }
            for (j, other) in outlines.iter().enumerate().take(i) {
                if other.len() < 3 || shapes::area(other) < 0.05 {
                    continue;
                }
                let shared = shapes::cut(outline, other).0.map_or(0.0, |both| shapes::area(&both));
                let within = |a: &Shape, b: &Shape| !a.iter().any(|at| out(b, at));
                if shared > 0.02 && !within(outline, other) && !within(other, outline) {
                    fail(&format!("overlaps with part {j}, but only a part of it is on it"));
                }
            }
        }
        if !found.is_empty() {
            return found;
        }

        let shape = self.shape(hull);
        let high = |face: &&RoofFace| {
            face.corners.iter().any(|at| at.z > DECK_HEIGHT + Self::HIGHEST + 1e-3)
        };
        if let Some(face) = shape.faces().iter().filter(|face| !face.side).find(high) {
            let at = face.part.map_or(RoofPlace::Hull, RoofPlace::Part);
            found.push((at, format!("the roof is higher than {} m there", Self::HIGHEST)));
        }
        for (i, item) in self.items.iter().enumerate() {
            let mut fail = |problem: String| {
                let kind = item.kind;
                found.push((
                    RoofPlace::Item(i),
                    format!("item {i} of the roof ({kind:?}) {problem}"),
                ));
            };
            let sizes = 0.05..=Self::WIDEST;
            let Some((height, _)) = shape.at(item.at) else {
                fail("isn't on it".into());
                continue;
            };
            if !item.size.to_array().iter().all(|size| sizes.contains(size))
                || !item.turn.is_finite()
            {
                fail(format!("has to be 0.05 to {} m large", Self::WIDEST));
            } else if height + item.size.z > DECK_HEIGHT + Self::HIGHEST_ITEM + 1e-3 {
                fail(format!("is higher than {} m", Self::HIGHEST_ITEM));
            }
        }
        found
    }
}

impl RoofShape {
    pub fn faces(&self) -> &[RoofFace] {
        &self.faces
    }

    /// How high it is at a place, in the space of the ship, and which way it faces there.
    pub fn at(&self, pos: Vec2) -> Option<(f32, Vec3)> {
        height_at(&self.faces, pos, 1e-3)
    }

    pub fn items(&self) -> &[Standing] {
        &self.items
    }

    /// How high whatever is at a place reaches, items as well.
    pub fn top_at(&self, pos: Vec2) -> Option<f32> {
        let items = self.items.iter().filter(|item| item.shape.contains(pos));
        Some(items.map(|item| item.top).fold(self.at(pos)?.0, f32::max))
    }

    /// Distance along a line from outside to its surface or to an item.
    pub fn raycast(&self, origin: Vec3, dir: Vec3) -> Option<f32> {
        let faces = self.faces.iter().filter_map(|face| face.raycast(origin, dir));
        let items = self.items.iter().filter_map(|item| item.raycast(origin, dir));
        faces.chain(items).min_by(f32::total_cmp)
    }

    /// Of its highest place, without items.
    pub fn top(&self) -> f32 {
        let corners = self.faces.iter().flat_map(|face| &face.corners);
        corners.map(|corner| corner.z).fold(DECK_HEIGHT, f32::max)
    }

    /// The height of a box over the same area that has as much in it.
    pub fn average(&self) -> f32 {
        let tops = self.faces.iter().filter(|face| !face.side);
        let sums = tops.map(|face| {
            let (shape, count) = (face.shape(), face.corners.len() as f32);
            let middle = shape.iter().sum::<Vec2>() / count;
            Vec2::new(face.height(middle), 1.0) * shapes::area(&shape)
        });
        let Vec2 { x: volume, y: area } = sums.sum();
        if area > 0.0 { volume / area } else { DECK_HEIGHT }
    }
}

fn height_at(faces: &[RoofFace], at: Vec2, margin: f32) -> Option<(f32, Vec3)> {
    let tops = faces.iter().filter(|face| !face.side && face.inside(at) >= -margin);
    tops.map(|face| (face.height(at), face.normal)).max_by(|a, b| a.0.total_cmp(&b.0))
}

fn face(mut corners: Vec<Vec3>, side: bool, part: Option<usize>) -> Option<RoofFace> {
    corners.dedup_by(|a, b| a.distance(*b) < SAME);
    while corners.len() > 1 && corners[0].distance(corners[corners.len() - 1]) < SAME {
        corners.pop();
    }
    let first = *corners.first()?;
    // Twice its area.
    let sum: Vec3 =
        corners[1..].windows(2).map(|pair| (pair[0] - first).cross(pair[1] - first)).sum();
    let normal = sum.normalize_or_zero();
    (sum.length() > SLIVER * 2.0).then_some(RoofFace { corners, normal, side, part })
}

/// Without the corners that don't turn.
fn straightened(outline: &[Vec2]) -> Shape {
    let mut corners: Shape = outline.to_vec();
    corners.dedup_by(|a, b| a.distance(*b) < SAME);
    let mut i = 0;
    while corners.len() > 3 && i < corners.len() {
        let count = corners.len();
        let [before, here, next] = [i + count - 1, i, i + 1].map(|i| corners[i % count]);
        if (here - before).angle_to(next - here).abs() < STRAIGHT {
            corners.remove(i);
        } else {
            i += 1;
        }
    }
    corners
}

/// What is left where `inside` isn't below 0. It has to be linear.
fn clip(shape: &[Vec2], inside: impl Fn(Vec2) -> f32) -> Shape {
    let mut left = Shape::new();
    for (a, b) in shapes::edges(shape) {
        let (at_a, at_b) = (inside(a), inside(b));
        if at_a >= -TOLERANCE {
            left.push(a);
        }
        if at_a.min(at_b) < -TOLERANCE && at_a.max(at_b) > TOLERANCE {
            left.push(a.lerp(b, at_a / (at_a - at_b)));
        }
    }
    left
}

/// Covers a convex outline, with its rim at some height.
fn cover(outline: &[Vec2], edge: &RoofEdge, rim: f32, part: Option<usize>) -> Vec<RoofFace> {
    let outline = straightened(outline);
    let edges: Vec<(Vec2, Vec2)> =
        shapes::edges(&outline).map(|(a, b)| (a, (b - a).normalize_or_zero().perp())).collect();
    let depth = |(from, inwards): (Vec2, Vec2), at: Vec2| (at - from).dot(inwards);
    let mut shapes: Vec<Vec<Vec3>> = Vec::new();
    let steps = edge.steps();
    for own in &edges {
        // Where no other edge is closer.
        let others = edges.iter().filter(|other| *other != own);
        let closest = others.fold(outline.clone(), |shape, other| {
            clip(&shape, |at| depth(*other, at) - depth(*own, at))
        });
        for pair in steps.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            let strip = clip(&closest, |at| depth(*own, at) - from.x);
            let strip = clip(&strip, |at| to.x - depth(*own, at));
            let height = |at: Vec2| {
                let along = (depth(*own, at) - from.x) / (to.x - from.x).max(TOLERANCE);
                rim + from.y + (to.y - from.y) * along.clamp(0.0, 1.0)
            };
            shapes.push(strip.into_iter().map(|at| at.extend(height(at))).collect());
        }
    }
    let end = steps[steps.len() - 1];
    let middle =
        edges.iter().fold(outline.clone(), |shape, own| clip(&shape, |at| depth(*own, at) - end.x));
    shapes.push(middle.into_iter().map(|at| at.extend(rim + end.y)).collect());

    // Rounding must not keep corners from being the same.
    let mut known: Vec<Vec3> = outline.iter().map(|at| at.extend(rim)).collect();
    for corner in shapes.iter_mut().flatten() {
        match known.iter().find(|known| known.distance(*corner) < SAME) {
            Some(same) => *corner = *same,
            None => known.push(*corner),
        }
    }
    shapes.into_iter().filter_map(|corners| face(corners, false, part)).collect()
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use glam::vec2;

    use super::*;
    use crate::{Floorplan, Layout, Rng};

    fn round(height: f32, width: f32) -> RoofEdge {
        RoofEdge::Round { height, width }
    }

    fn corners(points: &[(f32, f32)]) -> Vec<Corner> {
        points.iter().map(|(x, y)| Corner { at: vec2(*x, *y), bend: 0.0 }).collect()
    }

    fn part(points: &[(f32, f32)], height: f32) -> RoofPart {
        let edge = RoofEdge::Slope { height: 0.3, width: 0.4 };
        RoofPart { outline: corners(points), height, edge, material: None }
    }

    fn hulls() -> Vec<Shape> {
        let square = vec![vec2(-4.0, -4.0), vec2(4.0, -4.0), vec2(4.0, 4.0), vec2(-4.0, 4.0)];
        let circle = (0..40).map(|i| Vec2::from_angle(i as f32 / 40.0 * TAU) * 7.0).collect();
        // With a corner that doesn't turn.
        let mut long: Shape = square.iter().map(|at| *at * vec2(0.6, 3.0)).collect();
        long.insert(1, vec2(0.3, -12.0));
        let ships = [Floorplan::demo().build(1).unwrap(), Layout::demo()];
        let ships = ships.into_iter().map(|ship| ship.outline);
        ships.chain([square, circle, long]).collect()
    }

    fn edges() -> [RoofEdge; 7] {
        let slope = |height, width| RoofEdge::Slope { height, width };
        // The last ones are too wide for some or all.
        [
            RoofEdge::Flat,
            slope(0.5, 0.3),
            slope(1.0, 2.0),
            slope(2.0, 9.0),
            round(0.8, 1.8),
            round(1.0, 4.0),
            round(4.0, 20.0),
        ]
    }

    #[test]
    fn faces_are_flat_convex_and_cover_the_hull() {
        for (hull, edge) in hulls().iter().flat_map(|hull| edges().map(|edge| (hull, edge))) {
            let roof = Roof { edge, ..Roof::default() }.shape(hull);
            let mut area = 0.0;
            for face in roof.faces() {
                area += shapes::area(&face.shape());
                assert!(face.normal.z > 0.1 && !face.side, "{edge:?}: {face:?}");
                let count = face.corners.len();
                for (i, corner) in face.corners.iter().enumerate() {
                    let off = (*corner - face.corners[0]).dot(face.normal);
                    assert!(off.abs() < 0.01, "{edge:?}: {off} m off a plane");
                    let [a, b] = [1, 2].map(|j| face.corners[(i + j) % count].xy());
                    let turn = (a - corner.xy()).perp_dot(b - a);
                    assert!(turn > -0.01, "{edge:?}: {turn}, {face:?}");
                }
            }
            let all = shapes::area(hull);
            assert!((area - all).abs() < all * 2e-3, "{edge:?}: {area} of {all}");
        }
    }

    #[test]
    fn faces_share_their_edges_with_no_gaps() {
        for (hull, edge) in hulls().iter().flat_map(|hull| edges().map(|edge| (hull, edge))) {
            let roof = Roof { edge, ..Roof::default() }.shape(hull);
            let pairs = |face: &RoofFace| -> Vec<(Vec3, Vec3)> {
                let next = face.corners.iter().copied().cycle().skip(1);
                face.corners.iter().copied().zip(next).collect()
            };
            let all: Vec<(Vec3, Vec3)> = roof.faces().iter().flat_map(pairs).collect();
            for (a, b) in &all {
                let at_rim = [a, b].iter().all(|at| {
                    at.z == DECK_HEIGHT && shapes::nearest(hull, at.xy()).distance.abs() < 0.01
                });
                let shared = all.contains(&(*b, *a));
                assert!(shared != at_rim, "{edge:?}: {a} to {b}, shared: {shared}");
            }
        }
    }

    #[test]
    fn the_height_is_that_of_the_faces_and_depends_on_the_distance_to_the_rim() {
        let mut rng = Rng(3);
        for (hull, edge) in hulls().iter().flat_map(|hull| edges().map(|edge| (hull, edge))) {
            let roof = Roof { edge, ..Roof::default() }.shape(hull);
            for _ in 0..200 {
                let at = vec2(rng.range(-9.0, 9.0), rng.range(-14.0, 14.0));
                let deep = -shapes::nearest(hull, at).distance;
                let Some((height, normal)) = roof.at(at) else {
                    assert!(deep < 0.01, "nothing at {at}");
                    continue;
                };
                assert!(normal.is_normalized() && deep > -0.01);
                let steps = edge.steps();
                let pair = steps.windows(2).find(|pair| (pair[0].x..pair[1].x).contains(&deep));
                let expected = match pair {
                    Some([a, b]) => a.y + (b.y - a.y) * (deep - a.x) / (b.x - a.x),
                    _ if deep < 0.0 => 0.0,
                    _ => steps[steps.len() - 1].y,
                };
                let height = height - DECK_HEIGHT;
                assert!((height - expected).abs() < 0.02, "{edge:?}: {height} for {expected}");
            }
        }
    }

    #[test]
    fn the_usual_roof_can_be_walked_on_from_rim_to_rim() {
        for hull in hulls() {
            let roof = Roof::default().shape(&hull);
            assert!(roof.faces().iter().all(RoofFace::is_walkable));
            assert!((roof.top() - DECK_HEIGHT - 0.8).abs() < 1e-3);
            assert!(roof.average() > DECK_HEIGHT + 0.4 && roof.average() < roof.top());
        }
    }

    #[test]
    fn mistakes_are_found_and_belong_to_what_is_wrong() {
        let square = &hulls()[2];
        let problem = |change: &dyn Fn(&mut Roof)| {
            let parts = vec![
                part(&[(-2.0, -2.0), (2.0, -2.0), (2.0, 2.0), (-2.0, 2.0)], 1.0),
                part(&[(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)], 0.7),
            ];
            let size = Vec3::new(0.3, 0.3, 3.0);
            let item = RoofItem { kind: RoofItemKind::Spire, at: Vec2::ZERO, turn: 0.0, size };
            let mut roof = Roof { parts, items: vec![item], ..Roof::default() };
            change(&mut roof);
            roof.problems(square).into_iter().next().map(|(at, _)| at)
        };
        use RoofPlace::*;
        assert_eq!(problem(&|_| {}), None);
        assert_eq!(problem(&|roof| roof.edge = round(f32::NAN, 1.0)), Some(Hull));
        assert_eq!(problem(&|roof| roof.edge = round(1.0, 0.0)), Some(Hull));
        assert_eq!(problem(&|roof| roof.edge = round(4.5, 9.0)), Some(Hull));
        assert_eq!(problem(&|roof| roof.parts[0].outline.reverse()), Some(Part(0)));
        assert_eq!(problem(&|roof| roof.parts[0].outline[0].at = vec2(1.5, 1.5)), Some(Part(0)));
        assert_eq!(problem(&|roof| roof.parts[1].outline.clear()), Some(Part(1)));
        assert_eq!(problem(&|roof| roof.parts[1].outline[0].at.x = -3.0), Some(Part(1)));
        assert_eq!(problem(&|roof| roof.parts[0].outline[0].at.x = -5.0), Some(Part(0)));
        assert_eq!(
            problem(&|roof| roof.parts[1].height = 0.2),
            Some(Part(1)),
            "less than its edge"
        );
        assert_eq!(problem(&|roof| roof.parts[1].height = 3.0), Some(Part(1)), "4.8 m in total");
        assert_eq!(problem(&|roof| roof.items[0].at.x = 5.0), Some(Item(0)));
        assert_eq!(problem(&|roof| roof.items[0].size.z = 7.0), Some(Item(0)));
        assert_eq!(problem(&|roof| roof.items[0].size.x = 0.0), Some(Item(0)));
        assert_eq!(problem(&|roof| roof.items = vec![roof.items[0]; 65]), Some(Hull));
    }

    #[test]
    fn raised_parts_stand_on_what_is_below_them() {
        let hull = &hulls()[2];
        // The smaller one on top is first, and starts on the edge of the hull.
        let parts = vec![
            part(&[(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)], 0.7),
            part(&[(-2.0, -2.0), (2.0, -2.0), (2.0, 2.0), (-2.0, 2.0)], 1.5),
            part(&[(3.0, -3.0), (3.9, -3.0), (3.9, 3.0), (3.0, 3.0)], 1.0),
            part(&[(30.0, 0.0), (31.0, 0.0), (31.0, 1.0)], 1.0),
        ];
        let roof = Roof { parts, ..Roof::default() }.shape(hull);
        let height = |x, y| roof.at(vec2(x, y)).unwrap().0 - DECK_HEIGHT;
        assert!((height(0.0, 0.0) - 3.0).abs() < 0.01);
        assert!((height(1.4, 0.0) - 2.3).abs() < 0.01);
        assert!((height(2.1, 0.0) - 0.8).abs() < 0.01);
        assert!((roof.top() - DECK_HEIGHT - 3.0).abs() < 0.01);
        // Above the highest place under it, which is at its inner side.
        assert!(height(3.45, 0.0) > 1.5, "{}", height(3.45, 0.0));
        let area = roof.faces().iter().filter(|f| !f.side).map(|f| shapes::area(&f.shape()));
        assert!((area.sum::<f32>() - 64.0).abs() < 0.1, "nothing is there twice");
        assert!(roof.faces().iter().all(|face| face.part != Some(3)));
        for face in roof.faces().iter().filter(|face| face.side) {
            assert!(face.normal.z.abs() < 1e-3 && face.corners.len() >= 3);
            let middle = face.corners.iter().sum::<Vec3>() / face.corners.len() as f32;
            // Outside of it is lower, and inside is higher.
            let beside = |by: f32| roof.at(middle.xy() + face.normal.xy() * by).unwrap().0;
            assert!(beside(0.05) < middle.z + 0.1 && beside(-0.05) > middle.z, "{face:?}");
            let low = face.corners.iter().map(|corner| corner.z).fold(f32::INFINITY, f32::min);
            assert!(low <= beside(0.02) + 0.02, "there is a gap below it");
        }
    }
}
