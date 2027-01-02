//! Where crew can stand, how they move and how they find their way. This knows nothing about walls,
//! rooms or how the ship looks: whatever makes a layout also has to say where its floor is.
//!
//! The mesh is where the *middle* of a body can be, so it already keeps `AGENT_RADIUS` away from
//! walls, and moving on it is only a matter of following a point.

use std::{cmp::Reverse, collections::BinaryHeap};

use glam::{Vec2, Vec3, Vec3Swizzles};
use serde::{Deserialize, Serialize};

use crate::{Layout, Rect, Slat, burrow::Grounds, grid::Grid};

/// The widest body that fits everywhere on the mesh.
pub const AGENT_RADIUS: f32 = 0.4;
/// Floors that meet with a bigger difference in height than this are not connected.
pub(crate) const MAX_STEP: f32 = 0.1;
/// Distances smaller than this, in metres, are rounding errors.
const TOLERANCE: f32 = 1e-3;
/// Meshes with more polygons than this have a `Grid`.
const LARGE: usize = 600;

/// A place on some floor. Its height comes from the mesh.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct NavPoint {
    pub deck: usize,
    pub pos: Vec2,
}

/// A flat piece of floor, which can slope. Curved floors are made of many of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NavPolygon {
    pub deck: usize,
    /// Can only be entered while all of these are open.
    pub gates: Vec<u32>,
    /// Convex, and counter-clockwise when seen from above. In the space of its `Frame`.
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

/// Which gates of a mesh are open. The mesh itself never changes. Gates are hatches and doors, and
/// pieces of wall that can be destroyed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Gates {
    all: bool,
    /// A bit for each, as far as the last one that is open. So it is empty most of the time.
    open: Vec<u64>,
}

impl Gates {
    pub const CLOSED: Self = Self { all: false, open: Vec::new() };
    pub const OPEN: Self = Self { all: true, open: Vec::new() };

    pub fn open(&mut self, gate: u32) {
        let place = gate as usize / 64;
        if place >= self.open.len() {
            self.open.resize(place + 1, 0);
        }
        self.open[place] |= 1 << (gate % 64);
    }

    pub fn is_open(&self, gate: u32) -> bool {
        self.all
            || self.open.get(gate as usize / 64).is_some_and(|some| some >> (gate % 64) & 1 == 1)
    }

    pub(crate) fn lets_into(&self, polygon: &NavPolygon) -> bool {
        polygon.gates.iter().all(|gate| self.is_open(*gate))
    }
}

/// Where the floor has ended and nothing is in the way, so people can fall.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ledge {
    /// At the height of the floor it is beside.
    pub area: NavPolygon,
    /// There may be nothing below. Otherwise it is a hole above another floor.
    pub outside: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NavMesh {
    pub polygons: Vec<NavPolygon>,
    /// For each polygon, the ways out of it.
    pub links: Vec<Vec<NavLink>>,
    pub ledges: Vec<Ledge>,
    /// Only for large ones, where looking at every polygon takes too long.
    #[serde(skip)]
    pub(crate) grid: Option<Grid>,
    /// For floors that are dug into something: how people walk there. Then polygons are only for finding the way.
    #[serde(skip)]
    pub(crate) grounds: Option<Grounds>,
}

impl NavPolygon {
    fn around(&self) -> Rect {
        let corners = || self.corners.iter().map(|corner| corner.xy());
        Rect {
            min: corners().reduce(Vec2::min).unwrap_or_default(),
            max: corners().reduce(Vec2::max).unwrap_or_default(),
        }
    }

    fn edges(&self) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
        let next = self.corners.iter().cycle().skip(1);
        self.corners.iter().zip(next).map(|(a, b)| (a.xy(), b.xy()))
    }

    /// With a margin for rounding errors.
    fn bounds(&self) -> (Vec2, Vec2) {
        let corners = || self.corners.iter().map(|corner| corner.xy());
        let min = corners().fold(Vec2::INFINITY, Vec2::min);
        let max = corners().fold(Vec2::NEG_INFINITY, Vec2::max);
        (min - TOLERANCE * 2.0, max + TOLERANCE * 2.0)
    }

    pub(crate) fn middle(&self) -> Vec2 {
        self.corners.iter().sum::<Vec3>().truncate() / self.corners.len() as f32
    }

    pub(crate) fn contains(&self, p: Vec2) -> bool {
        self.edges().all(|(a, b)| (b - a).perp_dot(p - a) >= 0.0)
    }

    /// The point on it closest to `p`, seen from above.
    pub(crate) fn closest(&self, p: Vec2) -> Vec2 {
        if self.contains(p) {
            return p;
        }
        let on_edges = self.edges().map(|(a, b)| closest_on_line(a, b, p));
        on_edges.min_by(|a, b| a.distance_squared(p).total_cmp(&b.distance_squared(p))).unwrap_or(p)
    }

    pub(crate) fn height(&self, p: Vec2) -> f32 {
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
        let mut mesh = Self::default();
        if polygons.len() > LARGE {
            let areas: Vec<Rect> = polygons.iter().map(NavPolygon::around).collect();
            let grid = Grid::new(&areas);
            let links = (0..polygons.len()).map(|from| {
                let near = grid.near(areas[from].grow(TOLERANCE)).into_iter();
                let others = near.filter(|to| *to != from);
                others.flat_map(|to| find_links(&polygons, from, to)).collect()
            });
            mesh.links = links.collect();
            (mesh.polygons, mesh.grid) = (polygons, Some(grid));
        } else {
            mesh.add(polygons);
        }
        mesh
    }

    /// Connects more of them to each other, and to those that are already there.
    pub(crate) fn add(&mut self, polygons: Vec<NavPolygon>) {
        if polygons.is_empty() {
            return;
        }
        if self.grid.take().is_some() {
            // It only knows those that it was made of.
            let all = [std::mem::take(&mut self.polygons), polygons].concat();
            (self.polygons, self.links, self.grid) = {
                let Self { polygons, links, grid, .. } = Self::new(all);
                (polygons, links, grid)
            };
            return;
        }
        let old = self.polygons.len();
        self.polygons.extend(polygons);
        self.links.resize(self.polygons.len(), Vec::new());
        // Most are nowhere near each other.
        let boxes: Vec<(Vec2, Vec2)> = self.polygons.iter().map(NavPolygon::bounds).collect();
        for new in old..self.polygons.len() {
            let (min, max) = boxes[new];
            for other in 0..new {
                let (low, high) = boxes[other];
                if max.cmplt(low).any() || high.cmplt(min).any() {
                    continue;
                }
                self.links[new].extend(find_links(&self.polygons, new, other));
                self.links[other].extend(find_links(&self.polygons, other, new));
            }
        }
    }

    /// Without the roof, which has to be what was added last.
    pub(crate) fn without_roof(&self) -> Self {
        let inside = self.polygons.iter().position(|polygon| polygon.deck == Layout::ROOF);
        let count = inside.unwrap_or(self.polygons.len());
        let keep = |links: &Vec<NavLink>| {
            links.iter().filter(|link| link.to < count).copied().collect::<Vec<_>>()
        };
        Self {
            polygons: self.polygons[..count].to_vec(),
            links: self.links[..count].iter().map(keep).collect(),
            ledges: self.ledges.clone(),
            ..Self::default()
        }
    }

    /// The polygons that could be at this place.
    fn at(&self, pos: Vec2) -> impl Iterator<Item = &NavPolygon> {
        let area = Rect { min: pos, max: pos };
        near(&self.grid, self.polygons.len(), area).map(|i| &self.polygons[i])
    }

    #[cfg(test)]
    pub fn polygon_at(&self, at: NavPoint) -> Option<usize> {
        self.locate(at, &Gates::CLOSED).map(|(i, _)| i)
    }

    /// The polygon under a place, or else the closest one on that deck, and the closest point on it.
    pub(crate) fn locate(&self, at: NavPoint, gates: &Gates) -> Option<(usize, Vec2)> {
        if self.grid.is_some() {
            for reach in [0.5, 4.0, 32.0] {
                let area = Rect { min: at.pos, max: at.pos }.grow(reach);
                let found = self.closest(at, gates, near(&self.grid, 0, area));
                // Anything closer would have been in the area too.
                if let Some((i, pos)) = found.filter(|(_, pos)| pos.distance(at.pos) <= reach) {
                    return Some((i, pos));
                }
            }
        }
        self.closest(at, gates, 0..self.polygons.len())
    }

    fn closest(
        &self,
        at: NavPoint,
        gates: &Gates,
        among: impl Iterator<Item = usize>,
    ) -> Option<(usize, Vec2)> {
        let polygons = among.map(|i| (i, &self.polygons[i]));
        let on_deck = polygons.filter(|(_, p)| p.deck == at.deck && gates.lets_into(p));
        let mut closest: Option<(usize, Vec2, f32)> = None;
        for (i, polygon) in on_deck {
            let pos = polygon.closest(at.pos);
            let distance = pos.distance_squared(at.pos);
            if closest.is_none_or(|(.., best)| distance < best) {
                closest = Some((i, pos, distance));
                if distance == 0.0 {
                    break;
                }
            }
        }
        closest.map(|(i, pos, _)| (i, pos))
    }

    /// The closest place to stand on the same deck, but not in a gate.
    pub fn nearest(&self, at: NavPoint) -> NavPoint {
        self.locate(at, &Gates::CLOSED).map_or(at, |(_, pos)| NavPoint { pos, ..at })
    }

    /// Height of the floor, or of the closest bit of it.
    pub fn height(&self, at: NavPoint) -> f32 {
        self.locate(at, &Gates::OPEN).map_or(0.0, |(i, pos)| self.polygons[i].height(pos))
    }

    /// The floor at exactly this place, if there is one at about this height.
    pub fn floor_at(&self, pos: Vec3, tolerance: f32, gates: &Gates) -> Option<NavPoint> {
        let found = self.at(pos.xy()).find(|polygon| {
            gates.lets_into(polygon)
                && polygon.contains(pos.xy())
                && (polygon.height(pos.xy()) - pos.z).abs() <= tolerance
        })?;
        Some(NavPoint { deck: found.deck, pos: pos.xy() })
    }

    /// The closest place to a point on a deck that isn't higher than it, and its height.
    pub(crate) fn nearest_below(&self, pos: Vec3, deck: usize) -> Option<(NavPoint, f32)> {
        let polygons = self.polygons.iter().filter(|polygon| polygon.deck == deck);
        let places = polygons.map(|polygon| {
            let at = polygon.closest(pos.xy());
            (NavPoint { deck, pos: at }, polygon.height(at))
        });
        let effort = |(at, height): &(NavPoint, f32)| {
            at.pos.distance(pos.xy()) + if *height > pos.z + MAX_STEP { 100.0 } else { 0.0 }
        };
        places.min_by(|a, b| effort(a).total_cmp(&effort(b)))
    }

    /// The ledge at this place, for someone at this height.
    pub fn ledge_at(&self, at: NavPoint, height: f32, gates: &Gates) -> Option<&Ledge> {
        self.ledges.iter().find(|Ledge { area, .. }| {
            area.deck == at.deck
                && gates.lets_into(area)
                && area.contains(at.pos)
                && (area.height(at.pos) - height).abs() <= MAX_STEP
        })
    }

    /// The highest floor under a point, and its height.
    pub fn floor_below(&self, pos: Vec3, gates: &Gates) -> Option<(NavPoint, f32)> {
        self.at(pos.xy())
            .filter(|polygon| gates.lets_into(polygon) && polygon.contains(pos.xy()))
            .map(|polygon| {
                (NavPoint { deck: polygon.deck, pos: pos.xy() }, polygon.height(pos.xy()))
            })
            .filter(|(_, height)| *height < pos.z - MAX_STEP)
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// Around all of it, also what is behind gates.
    pub(crate) fn bounds(&self) -> (Vec3, Vec3) {
        let corners = || self.polygons.iter().flat_map(|polygon| &polygon.corners);
        let min = corners().fold(Vec3::INFINITY, |min, corner| min.min(*corner));
        (min, corners().fold(Vec3::NEG_INFINITY, |max, corner| max.max(*corner)))
    }

    /// The numbers of those polygons that are at least partly in a box.
    pub(crate) fn within(&self, (min, max): (Vec3, Vec3), gates: &Gates) -> Vec<usize> {
        let near = |polygon: &NavPolygon| {
            let corners = || polygon.corners.iter().copied();
            let low = corners().fold(Vec3::INFINITY, Vec3::min);
            let high = corners().fold(Vec3::NEG_INFINITY, Vec3::max);
            gates.lets_into(polygon) && low.cmple(max).all() && high.cmpge(min).all()
        };
        (0..self.polygons.len()).filter(|i| near(&self.polygons[*i])).collect()
    }

    /// Goes along the edges in a box where one can't walk on. `found` gets a polygon, a place on its edge, the
    /// direction out of it and the height, and says whether that is of any use. Then it isn't asked about those right beside it.
    pub(crate) fn rim(
        &self,
        area: (Vec3, Vec3),
        gates: &Gates,
        mut found: impl FnMut(usize, Vec2, Vec2, f32) -> bool,
    ) {
        /// Between places, and between those that are of use, in metres.
        const STEP: f32 = 0.2;
        const APART: f32 = 1.2;
        for number in self.within(area, gates) {
            let polygon = &self.polygons[number];
            for (edge, (a, b)) in polygon.edges().enumerate() {
                let length = a.distance(b);
                if length < STEP * 0.5 {
                    continue;
                }
                let along = (b - a) / length;
                let count = (length / STEP).ceil();
                let place = |i: f32| a + along * length * (i + 0.5) / count;
                let within = |at: Vec2| at.cmpge(area.0.xy()).all() && at.cmple(area.1.xy()).all();
                let links = || self.links[number].iter().filter(|link| link.edge == edge);
                let goes_on = |at: Vec2| {
                    links().any(|link| {
                        let [from, to] = link.ends.map(|end| (end - a).dot(along));
                        (from..=to).contains(&(at - a).dot(along))
                            && gates.lets_into(&self.polygons[link.to])
                    })
                };
                let mut next = 0.0;
                for i in 0..count as usize {
                    let at = place(i as f32);
                    if i as f32 * STEP < next || !within(at) || goes_on(at) {
                        continue;
                    }
                    if found(number, at, -along.perp(), polygon.height(at)) {
                        next = i as f32 * STEP + APART;
                    }
                }
            }
        }
    }

    /// Moves along the floor, sliding along its edges. Anyone not on the floor is first put back.
    pub fn walk(&self, from: NavPoint, step: Vec2, gates: &Gates) -> NavPoint {
        self.walk_around(from, step, gates, &[])
    }

    /// The same, but not through these either. They only matter in a `Burrow`.
    pub(crate) fn walk_around(
        &self,
        from: NavPoint,
        step: Vec2,
        gates: &Gates,
        leaves: &[Slat],
    ) -> NavPoint {
        if let Some(grounds) = &self.grounds {
            return NavPoint { pos: grounds.walk(from.pos, step, gates, leaves), ..from };
        }
        let Some((mut current, mut pos)) = self.locate(from, gates) else { return from };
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
            let ways = || {
                self.links[current].iter().filter(|link| gates.lets_into(&self.polygons[link.to]))
            };
            let link = ways().find(|link| {
                let [a, b] = link.ends;
                let reach = (pos - a).dot(along);
                // Around a corner, not back to where it came from.
                let at_end = reach < TOLERANCE || reach > a.distance(b) - TOLERANCE;
                link.edge == edge
                    && reach > -TOLERANCE
                    && reach < a.distance(b) + TOLERANCE
                    && !(at_end && tried.contains(&link.to))
            });
            if let Some(link) = link {
                current = link.to;
                continue;
            }
            // At the very edge of a polygon, the way ahead may be open from the one beside it.
            let beside = ways().find(|link| {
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
    pub fn path(&self, from: NavPoint, to: NavPoint, gates: &Gates) -> Option<Vec<NavPoint>> {
        let start = self.locate(from, gates)?;
        let goal = self.locate(to, gates)?;
        let (start_pos, goal_pos) = (start.1, goal.1);
        let route = self.route(start, goal, gates)?;
        Some(self.pull_tight(start_pos, &route, NavPoint { pos: goal_pos, ..to }))
    }

    /// Links to go through to get from one polygon to another: A*, using the middles of the links.
    fn route(
        &self,
        (start, from): (usize, Vec2),
        (goal, to): (usize, Vec2),
        gates: &Gates,
    ) -> Option<Vec<NavLink>> {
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
                if !gates.lets_into(&self.polygons[link.to]) {
                    continue;
                }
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
    pub(crate) fn pull_tight(&self, from: Vec2, route: &[NavLink], to: NavPoint) -> Vec<NavPoint> {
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

    /// Are all parts of the floor connected, without opening anything? It doesn't matter for the roof, as people
    /// climb there.
    pub fn is_connected(&self) -> bool {
        // Those behind gates count as found.
        let found = self.polygons.iter().map(|p| !p.gates.is_empty() || p.deck == Layout::ROOF);
        let mut found: Vec<bool> = found.collect();
        let mut open = Vec::from_iter(found.iter().position(|found| !found));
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

/// The numbers of what could be in an area, out of so many. All of them, without a grid.
fn near(grid: &Option<Grid>, count: usize, area: Rect) -> impl Iterator<Item = usize> + use<> {
    let found = grid.as_ref().map(|grid| grid.near(area));
    let all = if found.is_some() { 0..0 } else { 0..count };
    found.into_iter().flatten().chain(all)
}

fn find_links(polygons: &[NavPolygon], from: usize, to: usize) -> Vec<NavLink> {
    let (a, b) = (&polygons[from], &polygons[to]);
    let mut links = Vec::new();
    for (edge, (start, end)) in a.edges().enumerate() {
        let along = (end - start).normalize();
        for (other_start, other_end) in b.edges() {
            // Edges that touch run in opposite directions.
            let other_along = (other_end - other_start).normalize();
            if other_along.dot(along) > -0.99 {
                continue;
            }
            let near = (other_end - start).dot(along).max(0.0);
            let far = (other_start - start).dot(along).min(start.distance(end));
            let ends = [start + along * near, start + along * far];
            // Only where they are beside each other: rounding errors turn short edges a bit, so further
            // away they can be apart.
            let touch = |p: Vec2| other_along.perp_dot(p - other_start).abs() <= TOLERANCE;
            let level = |p: Vec2| (a.height(p) - b.height(p)).abs() <= MAX_STEP + TOLERANCE;
            if far - near > TOLERANCE && ends.into_iter().all(|p| touch(p) && level(p)) {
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
    use crate::Rng;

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
            [vec![a, b, c], vec![a, c, d]].map(|corners| NavPolygon {
                deck: 0,
                gates: Vec::new(),
                corners,
            })
        };
        NavMesh::new((0..PARTS).flat_map(triangles).collect())
    }

    fn square(x: f32, z: f32) -> NavPolygon {
        NavPolygon {
            deck: 0,
            gates: Vec::new(),
            corners: [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
                .map(|(dx, y)| Vec3::new(x + dx, y, z))
                .to_vec(),
        }
    }

    fn follow(nav: &NavMesh, from: NavPoint, path: &[NavPoint]) -> NavPoint {
        let mut at = nav.nearest(from);
        for corner in path {
            for _ in 0..2000 {
                let left = corner.pos - at.pos;
                at = nav.walk(at, left.clamp_length_max(0.05), &Gates::CLOSED);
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
            at = nav.walk(at, ahead * 0.05, &Gates::CLOSED);
            let radius = at.pos.length();
            assert!((3.9..=6.001).contains(&radius), "left the ring at {i}: {at:?}");
            let slope = at.pos.y / radius;
            assert!((nav.height(at) - slope).abs() < 0.02, "wrong height at {at:?}");
        }
        // The way to the other side bends around the hole.
        let (from, to) = (vec2(5.0, 0.0), vec2(-5.0, 0.1));
        let path = nav
            .path(NavPoint { deck: 0, pos: from }, NavPoint { deck: 0, pos: to }, &Gates::CLOSED)
            .unwrap();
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
        let nav = Layout::demo().nav_mesh();
        assert!(nav.is_connected());
        let mut rng = Rng(3);
        let mut place = || {
            let deck = (rng.unit() * 2.0) as usize;
            nav.nearest(NavPoint { deck, pos: vec2(rng.range(-6.0, 6.0), rng.range(-10.0, 10.0)) })
        };
        for _ in 0..1000 {
            let (from, to) = (place(), place());
            let path = nav.path(from, to, &Gates::CLOSED).unwrap();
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
        let layout = Layout::demo();
        let nav = layout.nav_mesh();
        let mut rng = Rng(5);
        let mut at = NavPoint { deck: 0, pos: vec2(0.0, 6.5) };
        let mut decks = [false; 2];
        let mut dir = Vec2::ZERO;
        for i in 0..60_000 {
            if i % 40 == 0 {
                dir = Vec2::from_angle(rng.range(0.0, TAU));
            }
            let next = nav.walk(at, dir * 0.07, &Gates::CLOSED);
            assert!(next.pos.distance(at.pos) < 0.08, "jumped from {at:?} to {next:?}");
            at = next;
            decks[at.deck] = true;
            for block in layout.decks[at.deck].blocks() {
                let gap = block.shape.distance(at.pos);
                assert!(gap > AGENT_RADIUS - 0.01, "{at:?} is too close to {block:?}");
            }
        }
        assert_eq!(decks, [true; 2]);
    }

    #[test]
    fn large_meshes_can_grow() {
        let strip = |from: usize, to: usize| {
            let square = |i: usize| {
                let corner = |x: usize, y: f32| Vec3::new((i + x) as f32, y, 0.0);
                let corners = vec![corner(0, 0.0), corner(1, 0.0), corner(1, 1.0), corner(0, 1.0)];
                NavPolygon { deck: 0, gates: Vec::new(), corners }
            };
            (from..to).map(square).collect::<Vec<_>>()
        };
        let mut nav = NavMesh::new(strip(0, LARGE + 1));
        nav.add(strip(LARGE + 1, LARGE + 4));
        let at = |x: usize| NavPoint { deck: 0, pos: Vec2::new(x as f32 + 0.5, 0.5) };
        assert!(nav.grid.is_some());
        assert_eq!(nav.polygon_at(at(LARGE + 3)), Some(LARGE + 3));
        assert!(nav.path(at(0), at(LARGE + 3), &Gates::CLOSED).is_some());
    }

    #[test]
    fn no_way_is_not_a_path() {
        let at = |x| NavPoint { deck: 0, pos: vec2(x, 0.5) };
        let step = NavMesh::new(vec![square(0.0, 0.0), square(1.0, 0.05)]);
        assert_eq!(step.path(at(0.5), at(1.5), &Gates::CLOSED), Some(vec![at(1.5)]));
        let ledge = NavMesh::new(vec![square(0.0, 0.0), square(1.0, 1.0)]);
        assert_eq!(ledge.path(at(0.5), at(1.5), &Gates::CLOSED), None);
        assert_eq!(ledge.walk(at(0.5), Vec2::X, &Gates::CLOSED), at(1.0));
    }

    #[test]
    fn gates_only_let_people_through_while_open() {
        let mut door = square(1.0, 0.0);
        door.gates = vec![3, 200];
        let nav = NavMesh::new(vec![square(0.0, 0.0), door, square(2.0, 0.0)]);
        let at = |x| NavPoint { deck: 0, pos: vec2(x, 0.5) };
        let mut open = Gates::CLOSED;
        open.open(3);
        assert_eq!(nav.walk(at(0.5), vec2(2.0, 0.0), &open), at(1.0), "it needs both");
        open.open(200);
        assert_eq!(nav.walk(at(0.5), vec2(2.0, 0.0), &Gates::CLOSED), at(1.0));
        assert_eq!(nav.walk(at(0.5), vec2(2.0, 0.0), &open), at(2.5));
        assert_eq!(nav.path(at(0.5), at(2.5), &Gates::CLOSED), None);
        assert!(nav.path(at(0.5), at(2.5), &open).is_some());
        assert_eq!(nav.floor_at(at(1.5).pos.extend(0.0), 0.1, &Gates::CLOSED), None);
        assert_eq!(nav.floor_at(at(1.5).pos.extend(0.0), 0.1, &open), Some(at(1.5)));
    }
}
