//! Convex polygons lying flat, counter-clockwise: cutting them up, and what is close to them.

use glam::Vec2;

pub type Shape = Vec<Vec2>;

/// Distances smaller than this, in metres, are rounding errors.
const TOLERANCE: f32 = 1e-4;
/// Nothing smaller than this is left over, in square metres.
const SLIVER: f32 = 1e-4;

pub fn edges(shape: &[Vec2]) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
    shape.iter().copied().zip(shape.iter().copied().cycle().skip(1))
}

pub fn contains(shape: &[Vec2], p: Vec2) -> bool {
    !shape.is_empty() && edges(shape).all(|(a, b)| (b - a).perp_dot(p - a) >= 0.0)
}

pub fn area(shape: &[Vec2]) -> f32 {
    edges(shape).map(|(a, b)| (a - shape[0]).perp_dot(b - shape[0])).sum::<f32>() * 0.5
}

/// Without points that are the same, or nothing if there is hardly anything left.
fn tidy(mut shape: Shape) -> Option<Shape> {
    shape.dedup_by(|a, b| a.distance(*b) < TOLERANCE);
    while shape.len() > 1 && shape[0].distance(shape[shape.len() - 1]) < TOLERANCE {
        shape.pop();
    }
    (shape.len() > 2 && area(&shape) > SLIVER).then_some(shape)
}

/// The parts to the left and to the right of a line.
fn split(shape: &[Vec2], (a, b): (Vec2, Vec2)) -> [Option<Shape>; 2] {
    let along = (b - a).normalize();
    let side = |p: Vec2| along.perp_dot(p - a);
    if shape.iter().all(|p| side(*p) > -TOLERANCE) {
        return [Some(shape.to_vec()), None];
    }
    if shape.iter().all(|p| side(*p) < TOLERANCE) {
        return [None, Some(shape.to_vec())];
    }
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for (p, q) in edges(shape) {
        let (at_p, at_q) = (side(p), side(q));
        if at_p > -TOLERANCE {
            left.push(p);
        }
        if at_p < TOLERANCE {
            right.push(p);
        }
        if at_p.min(at_q) <= -TOLERANCE && at_p.max(at_q) >= TOLERANCE {
            let crossing = p.lerp(q, at_p / (at_p - at_q));
            left.push(crossing);
            right.push(crossing);
        }
    }
    [tidy(left), tidy(right)]
}

/// Is there space between the boxes around them? Then they don't overlap.
pub fn far_apart(a: &[Vec2], b: &[Vec2]) -> bool {
    let around = |shape: &[Vec2]| {
        shape.iter().fold((Vec2::MAX, Vec2::MIN), |(min, max), p| (min.min(*p), max.max(*p)))
    };
    let ((min, max), (low, high)) = (around(a), around(b));
    max.cmplt(low).any() || high.cmplt(min).any()
}

/// What is inside of `cutter`, and pieces of what is outside.
pub fn cut(shape: &[Vec2], cutter: &[Vec2]) -> (Option<Shape>, Vec<Shape>) {
    let mut left = shape.to_vec();
    let mut outside = Vec::new();
    for edge in edges(cutter) {
        let [inside, off] = split(&left, edge);
        outside.extend(off);
        match inside {
            Some(inside) => left = inside,
            // They don't overlap, so it can stay in one piece.
            None => return (None, vec![shape.to_vec()]),
        }
    }
    (Some(left), outside)
}

/// The parts outside of all `cutters`.
pub fn cut_all<'a>(shapes: Vec<Shape>, cutters: impl IntoIterator<Item = &'a Shape>) -> Vec<Shape> {
    cutters.into_iter().fold(shapes, |shapes, cutter| {
        // Most are nowhere near it.
        if shapes.iter().all(|shape| far_apart(shape, cutter)) {
            return shapes;
        }
        let mut left = Vec::with_capacity(shapes.len() + 4);
        for shape in shapes {
            if far_apart(&shape, cutter) {
                left.push(shape);
            } else {
                left.extend(cut(&shape, cutter).1);
            }
        }
        left
    })
}

/// Like `contains`, for shapes that aren't convex too.
pub fn encloses(outline: &[Vec2], p: Vec2) -> bool {
    let crosses = |(a, b): &(Vec2, Vec2)| {
        (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x)
    };
    edges(outline).filter(crosses).count() % 2 == 1
}

/// Cuts a shape that doesn't have to be convex into triangles.
pub fn triangles(outline: &[Vec2]) -> Vec<Shape> {
    let mut left = outline.to_vec();
    let mut found = Vec::new();
    while left.len() > 3 {
        let count = left.len();
        // A corner that can be cut off, because it is convex and no other one is in the way.
        let ear = (0..count).find(|i| {
            let around = [(i + count - 1) % count, *i, (i + 1) % count];
            let corners = around.map(|i| left[i]);
            // Outlines that were cut open come by the same corner twice.
            let other = |j: &usize| !around.contains(j) && !corners.contains(&left[*j]);
            let blocked = (0..count).filter(other).any(|j| contains(&corners, left[j]));
            area(&corners) > SLIVER && !blocked
        });
        // Only if it crosses itself, or if what is left is a line.
        let Some(ear) = ear else { break };
        found.push(vec![left[(ear + count - 1) % count], left[ear], left[(ear + 1) % count]]);
        left.remove(ear);
    }
    found.extend(tidy(left).filter(|rest| rest.len() == 3));
    found
}

/// Where the edge of a shape is closest to a point.
pub struct Nearest {
    pub at: Vec2,
    /// Out of the shape, towards the point if that is outside.
    pub normal: Vec2,
    /// Below 0 inside.
    pub distance: f32,
}

pub fn nearest(shape: &[Vec2], p: Vec2) -> Nearest {
    let inside = contains(shape, p);
    let on_edge = |(a, b): (Vec2, Vec2)| {
        let along = (p - a).dot(b - a) / a.distance_squared(b);
        let at = a.lerp(b, along.clamp(0.0, 1.0));
        let out = -(b - a).perp().normalize();
        let normal = if inside { out } else { (p - at).normalize_or(out) };
        Nearest { at, normal, distance: p.distance(at) * if inside { -1.0 } else { 1.0 } }
    };
    let closest = edges(shape).map(on_edge);
    closest.min_by(|a, b| a.distance.abs().total_cmp(&b.distance.abs())).expect("it has edges")
}

/// How far two shapes overlap, and which way the first one has to go back along: `normal` points
/// from it into the other.
pub fn overlap(ours: &[Vec2], theirs: &[Vec2]) -> Option<(f32, Vec2)> {
    // They are apart if they are along the normal of any of their edges. If they aren't, the
    // quickest way out is where they overlap least.
    let out = |(a, b): (Vec2, Vec2)| -(b - a).perp().normalize();
    let normals = edges(ours).map(out).chain(edges(theirs).map(|edge| -out(edge)));
    let depths = normals.map(|normal| {
        let front = ours.iter().map(|c| c.dot(normal)).fold(f32::NEG_INFINITY, f32::max);
        let back = theirs.iter().map(|c| c.dot(normal)).fold(f32::INFINITY, f32::min);
        (front - back, normal)
    });
    depths.min_by(|a, b| a.0.total_cmp(&b.0)).filter(|(depth, _)| *depth > 0.0)
}

#[cfg(test)]
mod tests {
    use glam::vec2;

    use super::*;

    #[test]
    fn cutting_keeps_the_area_and_separates_inside_from_outside() {
        let square = vec![vec2(0.0, 0.0), vec2(4.0, 0.0), vec2(4.0, 4.0), vec2(0.0, 4.0)];
        let diamond = vec![vec2(3.0, 1.0), vec2(5.0, 3.0), vec2(3.0, 5.0), vec2(1.0, 3.0)];
        let (inside, outside) = cut(&square, &diamond);
        let inside = inside.unwrap();
        let total = area(&inside) + outside.iter().map(|s| area(s)).sum::<f32>();
        assert!((total - 16.0).abs() < 1e-3, "{total}");
        assert!(contains(&inside, vec2(3.0, 3.0)));
        assert!(!outside.iter().any(|s| contains(s, vec2(3.0, 3.0))));
        let far: Shape = diamond.iter().map(|p| *p + 9.0).collect();
        assert_eq!(cut(&square, &far), (None, vec![square]));
    }

    #[test]
    fn triangles_cover_shapes_that_are_not_convex() {
        // An L, with a corner in the middle of an edge.
        let corners =
            [(0.0, 0.0), (2.0, 0.0), (4.0, 0.0), (4.0, 1.0), (1.0, 1.0), (1.0, 3.0), (0.0, 3.0)];
        let shape: Shape = corners.map(|(x, y)| vec2(x, y)).to_vec();
        let pieces = triangles(&shape);
        assert!((pieces.iter().map(|p| area(p)).sum::<f32>() - 6.0).abs() < 1e-3);
        assert!(!pieces.iter().any(|p| contains(p, vec2(2.0, 2.0))));
        assert!(encloses(&shape, vec2(0.5, 2.5)) && !encloses(&shape, vec2(2.0, 2.0)));
    }

    #[test]
    fn nearest_works_from_both_sides() {
        let square = vec![vec2(0.0, 0.0), vec2(4.0, 0.0), vec2(4.0, 4.0), vec2(0.0, 4.0)];
        let out = nearest(&square, vec2(6.0, 2.0));
        assert_eq!((out.at, out.normal, out.distance), (vec2(4.0, 2.0), Vec2::X, 2.0));
        let within = nearest(&square, vec2(3.5, 2.0));
        assert_eq!((within.at, within.normal, within.distance), (vec2(4.0, 2.0), Vec2::X, -0.5));
    }
}
