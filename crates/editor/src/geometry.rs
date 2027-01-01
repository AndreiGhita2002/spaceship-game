//! The shapes of outlines. Every edge can be bent, so nothing here is only about straight lines.

use glam::{Vec2, vec2};
use sim::Corner;

/// Closer than this is the same place, in metres.
pub const SAME: f32 = 1e-3;
/// Edges that bend less than this, in radians, count as straight.
const STRAIGHT: f32 = 1e-4;

pub fn same(a: Vec2, b: Vec2) -> bool {
    a.distance(b) < SAME
}

/// The part of an outline between two corners. It is an arc if it is bent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub a: Vec2,
    pub b: Vec2,
    /// See `Corner::bend`.
    pub bend: f32,
}

/// Where something is along an edge.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub at: Vec2,
    /// From 0 at the start of the edge to 1 at its end.
    pub along: f32,
    pub distance: f32,
}

impl Edge {
    pub fn chord(&self) -> f32 {
        self.a.distance(self.b)
    }

    pub fn length(&self) -> f32 {
        if self.is_straight() { self.chord() } else { (self.radius() * self.bend).abs() }
    }

    pub fn is_straight(&self) -> bool {
        self.bend.abs() < STRAIGHT
    }

    /// Negative for those that turn right.
    pub fn radius(&self) -> f32 {
        self.chord() / (2.0 * (self.bend * 0.5).sin())
    }

    /// From 0 at the start to 1 at the end.
    pub fn point(&self, along: f32) -> Vec2 {
        if self.is_straight() {
            return self.a.lerp(self.b, along);
        }
        // The line from the start to there is also a chord of the circle.
        let stretch = (self.bend * along * 0.5).sin() / (self.bend * 0.5).sin();
        let turn = Vec2::from_angle(self.bend * (along - 1.0) * 0.5);
        self.a + turn.rotate(self.b - self.a) * stretch
    }

    /// Which way it goes there. A unit vector, unless the edge has no length.
    pub fn direction(&self, along: f32) -> Vec2 {
        Vec2::from_angle(self.bend * (along - 0.5)).rotate((self.b - self.a).normalize_or_zero())
    }

    pub fn closest(&self, to: Vec2) -> Spot {
        let line = self.b - self.a;
        let along = if self.is_straight() {
            ((to - self.a).dot(line) / line.length_squared().max(1e-12)).clamp(0.0, 1.0)
        } else {
            // Circles of edges that are almost straight are too large for `f32`.
            let (a, b, bend) = (self.a.as_dvec2(), self.b.as_dvec2(), f64::from(self.bend));
            let half = (b - a) * 0.5;
            let center = a + half + half.perp() / (bend * 0.5).tan();
            let turned = (a - center).angle_to(to.as_dvec2() - center) * bend.signum();
            let turned = turned.rem_euclid(std::f64::consts::TAU);
            if to.as_dvec2().distance(center) < 1e-9 || turned.is_nan() {
                0.5
            } else if turned <= bend.abs() {
                (turned / bend.abs()) as f32
            } else if to.distance(self.a) < to.distance(self.b) {
                0.0
            } else {
                1.0
            }
        };
        let at = self.point(along);
        Spot { at, along, distance: at.distance(to) }
    }

    /// The bend that makes the middle of the edge go through the line parallel to it at a point.
    pub fn bend_through(&self, point: Vec2) -> f32 {
        let line = self.b - self.a;
        let length = line.length().max(SAME);
        let out = -(point - self.a.midpoint(self.b)).dot(line.perp()) / length;
        4.0 * (2.0 * out / length).atan()
    }

    /// Points along it, without the last one.
    fn points(&self, step: f32) -> impl Iterator<Item = Vec2> + '_ {
        let count = if self.is_straight() { 1 } else { (self.bend.abs() / step).ceil() as usize };
        (0..count).map(move |i| self.point(i as f32 / count as f32))
    }
}

pub fn edge(outline: &[Corner], index: usize) -> Edge {
    let (from, to) = (outline[index], outline[(index + 1) % outline.len()]);
    Edge { a: from.at, b: to.at, bend: from.bend }
}

pub fn edges(outline: &[Corner]) -> impl Iterator<Item = Edge> + '_ {
    (0..outline.len()).map(|i| edge(outline, i))
}

/// The outline as a polygon of straight lines, with a corner at least every `step` radians.
pub fn polygon(outline: &[Corner], step: f32) -> Vec<Vec2> {
    let mut points: Vec<Vec2> = Vec::new();
    for edge in edges(outline) {
        points.extend(edge.points(step));
    }
    points
}

/// Positive if it is counter-clockwise.
pub fn area(polygon: &[Vec2]) -> f32 {
    lines(polygon).map(|(a, b)| a.perp_dot(b)).sum::<f32>() * 0.5
}

fn lines(polygon: &[Vec2]) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
    (0..polygon.len()).map(|i| (polygon[i], polygon[(i + 1) % polygon.len()]))
}

pub fn contains(polygon: &[Vec2], p: Vec2) -> bool {
    spans(polygon, p.y).iter().any(|span| p.x >= span[0] && p.x <= span[1])
}

/// Where a line along X at this height is inside of a polygon, from left to right.
fn spans(polygon: &[Vec2], y: f32) -> Vec<[f32; 2]> {
    let mut found: Vec<f32> = lines(polygon)
        .filter(|(a, b)| (a.y <= y) != (b.y <= y))
        .map(|(a, b)| a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x))
        .collect();
    found.sort_by(f32::total_cmp);
    found.as_chunks().0.to_vec()
}

/// Heights to look at to measure polygons. They are odd, so that they rarely hit corners.
fn heights(polygon: &[Vec2], step: f32) -> impl Iterator<Item = f32> + use<> {
    let low = polygon.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
    let high = polygon.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
    let count = if low < high { ((high - low) / step).ceil() as usize } else { 0 };
    (0..count).map(move |i| low + (i as f32 + 0.4937) * (high - low) / count as f32)
}

/// Roughly how much of the area of two polygons is in both, in square metres. Overlaps that are only a
/// few centimetres wide don't count.
pub fn overlap(a: &[Vec2], b: &[Vec2]) -> f32 {
    const STEP: f32 = 0.05;
    let mut sum = 0.0;
    for y in heights(a, STEP) {
        let others = spans(b, y);
        for span in spans(a, y) {
            for other in &others {
                let width = span[1].min(other[1]) - span[0].max(other[0]);
                sum += if width > STEP { width * STEP } else { 0.0 };
            }
        }
    }
    sum
}

/// A place well inside, for a label.
pub fn label_spot(polygon: &[Vec2]) -> Vec2 {
    let middle = bounds(polygon.iter().copied()).map_or(Vec2::ZERO, |b| b.center());
    let mut best = (f32::NEG_INFINITY, middle);
    for y in heights(polygon, 0.25) {
        for span in spans(polygon, y) {
            // Rather in the middle, if several are as wide.
            let score = span[1] - span[0] - (y - middle.y).abs() * 1.5;
            if score > best.0 {
                best = (score, Vec2::new(span[0].midpoint(span[1]), y));
            }
        }
    }
    best.1
}

/// The same, but beside these boxes if possible. `half` is half of the size of the label.
pub fn free_spot(polygon: &[Vec2], taken: &[sim::Rect], half: Vec2) -> Vec2 {
    let best = label_spot(polygon);
    let fits = |at: Vec2| {
        let inside =
            contains(polygon, at - vec2(half.x, 0.0)) && contains(polygon, at + vec2(half.x, 0.0));
        let free = |rect: &sim::Rect| {
            (at - half).cmpge(rect.max).any() || (at + half).cmple(rect.min).any()
        };
        inside && taken.iter().all(free)
    };
    let Some(all) = bounds(polygon.iter().copied()).filter(|_| !fits(best)) else { return best };
    let steps = (all.size() / 0.4).ceil();
    let spots = (0..=steps.y as usize)
        .flat_map(|y| (0..=steps.x as usize).map(move |x| vec2(x as f32, y as f32) * 0.4));
    let spots = spots.map(|by| all.min + by).filter(|at| fits(*at));
    spots.min_by(|a, b| a.distance(best).total_cmp(&b.distance(best))).unwrap_or(best)
}

/// Do any two sides that are not next to each other touch?
pub fn crosses_itself(polygon: &[Vec2]) -> bool {
    let sides: Vec<_> = lines(polygon).collect();
    (0..sides.len()).any(|i| {
        (i + 2..sides.len())
            .filter(|j| i + sides.len() - j > 1)
            .any(|j| segments_touch(sides[i], sides[j]))
    })
}

fn segments_touch((a, b): (Vec2, Vec2), (c, d): (Vec2, Vec2)) -> bool {
    let side = |p: Vec2, q: Vec2, r: Vec2| (q - p).perp_dot(r - p);
    let apart = |s: f32, t: f32| (s > 0.0 && t > 0.0) || (s < 0.0 && t < 0.0);
    let boxes = a.min(b).cmple(c.max(d)).all() && c.min(d).cmple(a.max(b)).all();
    boxes && !apart(side(a, b, c), side(a, b, d)) && !apart(side(c, d, a), side(c, d, b))
}

/// Expects it to be counter-clockwise, and not to cross itself. Corners may be in the middle of a wall.
pub fn is_convex(outline: &[Corner]) -> bool {
    const SLACK: f32 = 1e-3;
    let edges: Vec<Edge> = edges(outline).filter(|e| e.chord() > SAME).collect();
    (0..edges.len()).all(|i| {
        let (here, next) = (edges[i], edges[(i + 1) % edges.len()]);
        here.bend > -SLACK && here.direction(1.0).perp_dot(next.direction(0.0)) > -SLACK
    })
}

/// Cuts a polygon into triangles, by cutting off one corner after the other.
pub fn triangles(polygon: &[Vec2]) -> Vec<[Vec2; 3]> {
    let mut left = polygon.to_vec();
    if area(polygon) < 0.0 {
        left.reverse();
    }
    let mut found = Vec::new();
    while left.len() > 3 {
        let count = left.len();
        let around = |i: usize| [left[(i + count - 1) % count], left[i], left[(i + 1) % count]];
        let ear = (0..count).find(|i| {
            let [a, b, c] = around(*i);
            (b - a).perp_dot(c - b) > 0.0
                && !left.iter().any(|p| ![a, b, c].contains(p) && in_triangle([a, b, c], *p))
        });
        // Those that remain are flat, or the polygon crosses itself.
        let flat = |i: &usize| {
            let [a, b, c] = around(*i);
            (b - a).perp_dot(c - b).abs() < 1e-6
        };
        let Some(cut) = ear.or_else(|| (0..count).find(flat)) else { return found };
        found.push(around(cut));
        left.remove(cut);
    }
    if let [a, b, c] = left[..] {
        found.push([a, b, c]);
    }
    found
}

fn in_triangle([a, b, c]: [Vec2; 3], p: Vec2) -> bool {
    [(a, b), (b, c), (c, a)].iter().all(|(from, to)| (to - from).perp_dot(p - from) >= 0.0)
}

/// The bend of the part of an edge between two points, or none if they aren't both on it. It gives new
/// edges the shape of those that are already there.
pub fn bend_along(whole: &Edge, a: Vec2, b: Vec2) -> Option<f32> {
    let (from, to) = (whole.closest(a), whole.closest(b));
    (from.distance < SAME && to.distance < SAME).then_some(whole.bend * (to.along - from.along))
}

/// The smallest rectangle around some points.
pub fn bounds(points: impl IntoIterator<Item = Vec2>) -> Option<sim::Rect> {
    points
        .into_iter()
        .map(|p| sim::Rect { min: p, max: p })
        .reduce(|a, b| sim::Rect { min: a.min.min(b.min), max: a.max.max(b.max) })
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, PI};

    use super::*;

    fn straight(points: &[(f32, f32)]) -> Vec<Corner> {
        points.iter().map(|&(x, y)| Corner { at: vec2(x, y), bend: 0.0 }).collect()
    }

    #[test]
    fn bent_edges_are_arcs_around_the_agreed_center() {
        for bend in [-3.0, -1.0, -0.01, 0.01, 0.5, FRAC_PI_2, PI, 4.0] {
            let edge = Edge { a: vec2(1.0, 2.0), b: vec2(4.0, -1.0), bend };
            let radius = edge.chord() / (2.0 * (bend * 0.5).sin());
            let across = (edge.b - edge.a).normalize().perp();
            let center = edge.a.midpoint(edge.b) + across * radius * (bend * 0.5).cos();
            for i in 0..=8 {
                let along = i as f32 / 8.0;
                let expected = center + Vec2::from_angle(bend * along).rotate(edge.a - center);
                assert!(edge.point(along).distance(expected) < 2e-3, "{bend} {along}");
                let spot = edge.closest(edge.point(along));
                assert!((spot.along - along).abs() < 2e-3, "{bend}: {along} is not {spot:?}");
            }
            assert!((edge.bend_through(edge.point(0.5)) - bend).abs() < 1e-3);
        }
    }

    #[test]
    fn turning_left_bulges_to_the_right() {
        let edge = Edge { a: vec2(0.0, 0.0), b: vec2(2.0, 0.0), bend: PI };
        assert!(edge.point(0.5).distance(vec2(1.0, -1.0)) < 1e-5);
        assert!(edge.direction(0.0).distance(vec2(0.0, -1.0)) < 1e-5);
        assert!((edge.length() - PI).abs() < 1e-5);
        assert!(edge.closest(vec2(-1.0, 3.0)).along == 0.0);
    }

    #[test]
    fn convex_outlines_are_recognised() {
        let mut outline = straight(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (2.0, 4.0), (0.0, 4.0)]);
        assert!(is_convex(&outline));
        outline[1].bend = 0.5;
        assert!(is_convex(&outline));
        outline[1].bend = -0.5;
        assert!(!is_convex(&outline));
        outline[1].bend = 0.0;
        outline[3].at.y = 3.0;
        assert!(!is_convex(&outline));
    }

    #[test]
    fn crossings_are_found() {
        let points = |list: &[(f32, f32)]| polygon(&straight(list), 0.1);
        assert!(!crosses_itself(&points(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)])));
        assert!(crosses_itself(&points(&[(0.0, 0.0), (1.0, 1.0), (1.0, 0.0), (0.0, 1.0)])));
    }

    #[test]
    fn overlaps_ignore_shared_walls() {
        let mut a = straight(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)]);
        let mut b = straight(&[(4.0, 0.0), (8.0, 0.0), (8.0, 4.0), (4.0, 4.0)]);
        a[1].bend = 0.8;
        b[3].bend = -0.8;
        let measure = |a: &[Corner], b: &[Corner]| overlap(&polygon(a, 0.03), &polygon(b, 0.03));
        assert!(measure(&a, &b) < 0.01);
        b[3].bend = 0.0;
        assert!(measure(&a, &b) > 0.5);
        assert!((measure(&b, &b) - 16.0).abs() < 0.1);
    }

    #[test]
    fn triangles_cover_shapes_that_are_not_convex() {
        let l =
            [(0.0, 0.0), (4.0, 0.0), (4.0, 1.0), (1.0, 1.0), (1.0, 4.0), (0.0, 4.0), (0.0, 2.0)];
        let l = polygon(&straight(&l), 0.1);
        let sum: f32 = triangles(&l).iter().map(|t| area(t)).sum();
        assert!((sum - area(&l)).abs() < 1e-4);
        assert!(contains(&l, label_spot(&l)));
        assert!(!contains(&l, vec2(3.0, 3.0)));
    }
}
