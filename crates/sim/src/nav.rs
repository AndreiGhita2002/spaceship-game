//! Where crew can stand, how they move and how they find their way. This knows nothing about walls,
//! rooms or how the ship looks: whatever makes a layout also has to say where its floor is.
//!
//! The mesh is where the *middle* of a body can be, so it already keeps `AGENT_RADIUS` away from
//! walls, and moving on it is only a matter of following a point.

use std::{cmp::Reverse, collections::BinaryHeap};

use glam::{Vec2, Vec3, Vec3Swizzles};
use serde::{Deserialize, Serialize};

/// The widest body that fits everywhere on the mesh.
pub const AGENT_RADIUS: f32 = 0.4;
/// Floors that meet with a bigger difference in height than this are not connected.
const MAX_STEP: f32 = 0.1;
/// Distances smaller than this, in metres, are rounding errors.
const TOLERANCE: f32 = 1e-3;

/// A place on the ship. Its height comes from the mesh.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct NavPoint {
    pub deck: usize,
    pub pos: Vec2,
}

/// A flat piece of floor, which can slope. Curved floors are made of many of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NavPolygon {
    pub deck: usize,
    /// Convex, and counter-clockwise when seen from above. In ship-local space.
    pub corners: Vec<Vec3>,
}

/// Part of a polygon's edge where one can cross into another polygon.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct NavLink {
    pub to: usize,
    edge: usize,
    /// The ends, in the same order as the corners.
    pub ends: [Vec2; 2],
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NavMesh {
    pub polygons: Vec<NavPolygon>,
    /// For each polygon, the ways out of it.
    pub links: Vec<Vec<NavLink>>,
}

impl NavPolygon {
    fn edges(&self) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
        let next = self.corners.iter().cycle().skip(1);
        self.corners.iter().zip(next).map(|(a, b)| (a.xy(), b.xy()))
    }

    fn contains(&self, p: Vec2) -> bool {
        self.edges().all(|(a, b)| (b - a).perp_dot(p - a) >= 0.0)
    }

    /// The point on it closest to `p`, seen from above.
    fn closest(&self, p: Vec2) -> Vec2 {
        if self.contains(p) {
            return p;
        }
        let on_edges = self.edges().map(|(a, b)| closest_on_line(a, b, p));
        on_edges.min_by(|a, b| a.distance_squared(p).total_cmp(&b.distance_squared(p))).unwrap_or(p)
    }

    fn height(&self, p: Vec2) -> f32 {
        let first = self.corners[0];
        // Summed over the whole polygon, as some corners may be in a straight line.
        let normal: Vec3 =
            self.corners.windows(2).map(|c| (c[0] - first).cross(c[1] - first)).sum();
        first.z - normal.xy().dot(p - first.xy()) / normal.z
    }
}

impl NavMesh {
    /// Connects polygons wherever their edges touch, even if only partly.
    pub fn new(polygons: Vec<NavPolygon>) -> Self {
        let links = (0..polygons.len())
            .map(|from| {
                let others = (0..polygons.len()).filter(|to| *to != from);
                others.flat_map(|to| find_links(&polygons, from, to)).collect()
            })
            .collect();
        Self { polygons, links }
    }

    /// The polygon under a place, or else the closest one on that deck, and the closest point on it.
    fn locate(&self, at: NavPoint) -> Option<(usize, Vec2)> {
        let on_deck = self.polygons.iter().enumerate().filter(|(_, p)| p.deck == at.deck);
        on_deck
            .map(|(i, polygon)| (i, polygon.closest(at.pos)))
            .min_by(|a, b| a.1.distance_squared(at.pos).total_cmp(&b.1.distance_squared(at.pos)))
    }

    /// The closest place to stand on the same deck.
    pub fn nearest(&self, at: NavPoint) -> NavPoint {
        self.locate(at).map_or(at, |(_, pos)| NavPoint { pos, ..at })
    }

    /// Height of the floor, or of the closest bit of it.
    pub fn height(&self, at: NavPoint) -> f32 {
        self.locate(at).map_or(0.0, |(i, pos)| self.polygons[i].height(pos))
    }

    /// Moves along the floor, sliding along its edges. Anyone not on the floor is first put back.
    pub fn walk(&self, from: NavPoint, step: Vec2) -> NavPoint {
        let Some((mut current, mut pos)) = self.locate(from) else { return from };
        let mut left = step;
        let mut tried = vec![current];
        // Each round crosses into another polygon or turns along a wall. Running out only means
        // stopping early.
        for _ in 0..24 {
            if left.length_squared() < 1e-12 {
                break;
            }
            // Where the step leaves this polygon.
            let exit = self.polygons[current]
                .edges()
                .enumerate()
                .filter_map(|(i, (a, b))| {
                    let along = (b - a).normalize();
                    let speed = -along.perp_dot(left);
                    let until_edge = along.perp_dot(pos - a);
                    // Ignores edges it is moving away from or along.
                    (speed > left.length() * 1e-5)
                        .then(|| ((until_edge / speed).max(0.0), i, along))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let Some((time, edge, along)) = exit.filter(|exit| exit.0 < 1.0) else {
                pos += left;
                break;
            };
            pos += left * time;
            left *= 1.0 - time;
            let link = self.links[current].iter().find(|link| {
                let [a, b] = link.ends;
                let reach = (pos - a).dot(along);
                link.edge == edge && reach > -TOLERANCE && reach < a.distance(b) + TOLERANCE
            });
            if let Some(link) = link {
                current = link.to;
                continue;
            }
            // At the very edge of a polygon, the way ahead may be open from the one beside it.
            let beside = self.links[current].iter().find(|link| {
                let [a, b] = link.ends;
                closest_on_line(a, b, pos).distance(pos) < TOLERANCE && !tried.contains(&link.to)
            });
            if let Some(link) = beside {
                current = link.to;
                tried.push(current);
                continue;
            }
            left = along * left.dot(along);
            // Never bounce back out of a corner.
            if left.dot(step) <= 0.0 {
                break;
            }
        }
        NavPoint { deck: self.polygons[current].deck, pos }
    }

    /// Corners to walk to, one after the other, to get to `to` by a short way. The last one is `to`,
    /// or the closest place to it. `None` if there is no way.
    pub fn path(&self, from: NavPoint, to: NavPoint) -> Option<Vec<NavPoint>> {
        let (start, start_pos) = self.locate(from)?;
        let (goal, goal_pos) = self.locate(to)?;
        let route = self.route(start, start_pos, goal, goal_pos)?;
        Some(self.pull_tight(start_pos, &route, NavPoint { pos: goal_pos, ..to }))
    }

    /// Links to go through to get from one polygon to another: A*, using the middles of the links.
    fn route(&self, start: usize, from: Vec2, goal: usize, to: Vec2) -> Option<Vec<NavLink>> {
        /// Lengths in millimetres, because floats can't be sorted.
        fn mm(length: f32) -> u64 {
            (length * 1000.0) as u64
        }
        #[derive(Clone)]
        struct Reached {
            cost: f32,
            pos: Vec2,
            by: Option<(usize, NavLink)>,
        }
        let mut reached: Vec<Option<Reached>> = vec![None; self.polygons.len()];
        reached[start] = Some(Reached { cost: 0.0, pos: from, by: None });
        let mut open = BinaryHeap::from([Reverse((mm(from.distance(to)), start))]);
        let mut done = vec![false; self.polygons.len()];
        while let Some(Reverse((_, current))) = open.pop() {
            if current == goal {
                break;
            }
            if std::mem::replace(&mut done[current], true) {
                continue;
            }
            let Some(Reached { cost, pos, .. }) = reached[current].clone() else { continue };
            for link in &self.links[current] {
                let middle = link.ends[0].midpoint(link.ends[1]);
                let cost = cost + pos.distance(middle);
                if !done[link.to] && reached[link.to].as_ref().is_none_or(|r| cost < r.cost) {
                    let by = Some((current, *link));
                    reached[link.to] = Some(Reached { cost, pos: middle, by });
                    open.push(Reverse((mm(cost + middle.distance(to)), link.to)));
                }
            }
        }
        let mut route = Vec::new();
        let mut at = goal;
        while let Some((previous, link)) = reached[at].as_ref()?.by {
            route.push(link);
            at = previous;
        }
        route.reverse();
        Some(route)
    }

    /// Pulls a route tight like a string, leaving only the corners it bends around. This is the
    /// "simple stupid funnel algorithm".
    fn pull_tight(&self, from: Vec2, route: &[NavLink], to: NavPoint) -> Vec<NavPoint> {
        // Going out through an edge, its second end is on the left.
        let mut gates: Vec<_> = route
            .iter()
            .map(|link| (link.ends[1], link.ends[0], self.polygons[link.to].deck))
            .collect();
        gates.push((to.pos, to.pos, to.deck));

        let mut path = Vec::new();
        let mut apex = from;
        let (mut left, mut right) = (gates[0].0, gates[0].1);
        let (mut left_at, mut right_at) = (0, 0);
        let mut i = 0;
        while i < gates.len() {
            let (new_left, new_right, _) = gates[i];
            // Which side of `a` is `b` on, seen from the apex? Above 0 is left.
            let side = |a: Vec2, b: Vec2| (a - apex).perp_dot(b - apex);
            let mut corner = None;
            if side(right, new_right) >= 0.0 {
                if apex == right || side(left, new_right) < 0.0 {
                    (right, right_at) = (new_right, i);
                } else {
                    corner = Some((left, left_at));
                }
            }
            if corner.is_none() && side(left, new_left) <= 0.0 {
                if apex == left || side(right, new_left) > 0.0 {
                    (left, left_at) = (new_left, i);
                } else {
                    corner = Some((right, right_at));
                }
            }
            if let Some((pos, at)) = corner {
                path.push(NavPoint { deck: gates[at].2, pos });
                // Start again from the corner.
                (apex, left, right) = (pos, pos, pos);
                (left_at, right_at) = (at, at);
                i = at;
            }
            i += 1;
        }
        path.push(to);
        path.dedup();
        path
    }

    /// Are all parts of the floor connected?
    pub fn is_connected(&self) -> bool {
        let mut found = vec![false; self.polygons.len()];
        let mut open = vec![0];
        while let Some(i) = open.pop() {
            if i < found.len() && !std::mem::replace(&mut found[i], true) {
                open.extend(self.links[i].iter().map(|link| link.to));
            }
        }
        found.iter().all(|found| *found)
    }
}

fn closest_on_line(a: Vec2, b: Vec2, p: Vec2) -> Vec2 {
    let along = (p - a).dot(b - a) / a.distance_squared(b);
    a.lerp(b, along.clamp(0.0, 1.0))
}

fn find_links(polygons: &[NavPolygon], from: usize, to: usize) -> Vec<NavLink> {
    let (a, b) = (&polygons[from], &polygons[to]);
    let mut links = Vec::new();
    for (edge, (start, end)) in a.edges().enumerate() {
        let along = (end - start).normalize();
        for (other_start, other_end) in b.edges() {
            let apart = |p: Vec2| along.perp_dot(p - start).abs();
            // Edges that touch run in opposite directions.
            if (other_end - other_start).dot(along) >= 0.0
                || apart(other_start).max(apart(other_end)) > TOLERANCE
            {
                continue;
            }
            let near = (other_end - start).dot(along).max(0.0);
            let far = (other_start - start).dot(along).min(start.distance(end));
            let ends = [start + along * near, start + along * far];
            let level = |p: Vec2| (a.height(p) - b.height(p)).abs() <= MAX_STEP;
            if far - near > TOLERANCE && ends.into_iter().all(level) {
                links.push(NavLink { to, edge, ends });
            }
        }
    }
    links
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{PI, TAU};

    use glam::vec2;

    use super::*;
    use crate::{Rng, ShipLayout};

    /// A ring shaped corridor, that climbs along one half of it and drops along the other.
    fn ring() -> NavMesh {
        const PARTS: usize = 40;
        let corner = |i: usize, radius: f32| {
            let angle = (i % PARTS) as f32 / PARTS as f32 * TAU;
            (Vec2::from_angle(angle) * radius).extend(angle.sin())
        };
        // Triangles, as the corners of a twisted square aren't in one plane.
        let triangles = |i: usize| {
            let [a, b, c, d] =
                [corner(i, 4.0), corner(i, 6.0), corner(i + 1, 6.0), corner(i + 1, 4.0)];
            [vec![a, b, c], vec![a, c, d]].map(|corners| NavPolygon { deck: 0, corners })
        };
        NavMesh::new((0..PARTS).flat_map(triangles).collect())
    }

    fn follow(nav: &NavMesh, from: NavPoint, path: &[NavPoint]) -> NavPoint {
        let mut at = nav.nearest(from);
        for corner in path {
            for _ in 0..2000 {
                let left = corner.pos - at.pos;
                at = nav.walk(at, left.clamp_length_max(0.05));
                if at.pos.distance(corner.pos) < 0.01 {
                    break;
                }
            }
        }
        at
    }

    #[test]
    fn curved_and_sloped_floors_work() {
        let nav = ring();
        assert!(nav.is_connected());
        // Always walking straight ahead slides around the inside of the outer wall.
        let mut at = NavPoint { deck: 0, pos: vec2(5.0, 0.0) };
        for i in 0..2000 {
            let ahead = at.pos.perp().normalize();
            at = nav.walk(at, ahead * 0.05);
            let radius = at.pos.length();
            assert!((3.9..=6.001).contains(&radius), "left the ring at {i}: {at:?}");
            let slope = at.pos.y / radius;
            assert!((nav.height(at) - slope).abs() < 0.02, "wrong height at {at:?}");
        }
        // The way to the other side bends around the hole.
        let (from, to) = (vec2(5.0, 0.0), vec2(-5.0, 0.1));
        let path =
            nav.path(NavPoint { deck: 0, pos: from }, NavPoint { deck: 0, pos: to }).unwrap();
        let mut length = 0.0;
        let mut last = from;
        for corner in &path {
            length += last.distance(corner.pos);
            last = corner.pos;
        }
        assert!(length > 10.0 && length < 5.0 * PI, "{length}");
    }

    #[test]
    fn every_path_through_the_ship_can_be_walked() {
        let nav = ShipLayout::demo().nav_mesh();
        assert!(nav.is_connected());
        let mut rng = Rng(3);
        let mut place = || {
            let deck = (rng.unit() * 2.0) as usize;
            nav.nearest(NavPoint { deck, pos: vec2(rng.range(-6.0, 6.0), rng.range(-10.0, 10.0)) })
        };
        for _ in 0..1000 {
            let (from, to) = (place(), place());
            let path = nav.path(from, to).unwrap();
            let end = follow(&nav, from, &path);
            assert!(
                end.pos.distance(to.pos) < 0.02,
                "{from:?} to {to:?} by {path:?} got to {end:?}"
            );
            assert!((nav.height(end) - nav.height(to)).abs() < 0.02);
        }
    }

    #[test]
    fn walking_at_random_never_leaves_the_floor() {
        let layout = ShipLayout::demo();
        let nav = layout.nav_mesh();
        let mut rng = Rng(5);
        let mut at = NavPoint { deck: 0, pos: vec2(0.0, 6.5) };
        let mut decks = [false; 2];
        let mut dir = Vec2::ZERO;
        for i in 0..60_000 {
            if i % 40 == 0 {
                dir = Vec2::from_angle(rng.range(0.0, TAU));
            }
            let next = nav.walk(at, dir * 0.07);
            assert!(next.pos.distance(at.pos) < 0.08, "jumped from {at:?} to {next:?}");
            at = next;
            decks[at.deck] = true;
            for block in &layout.decks[at.deck].blocks {
                let gap = at.pos.distance(at.pos.clamp(block.rect.min, block.rect.max));
                assert!(gap > AGENT_RADIUS - 0.01, "{at:?} is too close to {block:?}");
            }
        }
        assert_eq!(decks, [true; 2]);
    }

    #[test]
    fn no_way_is_not_a_path() {
        let square = |x: f32, z: f32| NavPolygon {
            deck: 0,
            corners: [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
                .map(|(dx, y)| Vec3::new(x + dx, y, z))
                .to_vec(),
        };
        let at = |x| NavPoint { deck: 0, pos: vec2(x, 0.5) };
        let step = NavMesh::new(vec![square(0.0, 0.0), square(1.0, 0.05)]);
        assert_eq!(step.path(at(0.5), at(1.5)), Some(vec![at(1.5)]));
        let ledge = NavMesh::new(vec![square(0.0, 0.0), square(1.0, 1.0)]);
        assert_eq!(ledge.path(at(0.5), at(1.5)), None);
        assert_eq!(ledge.walk(at(0.5), Vec2::X), at(1.0));
    }
}
