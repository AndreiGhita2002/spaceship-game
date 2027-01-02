//! How those without a player get around: over everything that people can walk on, also from a platform over the
//! ramp of a ship and up onto its roof.
//!
//! Ships move, so where one gets from one thing to another is worked out whenever somebody plans, and never
//! saved. Each corner of a `Route` belongs to what it is on, and moves along.

use std::{cell::OnceCell, cmp::Reverse, collections::BinaryHeap};

use engine::{Entity, Join};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::{
    Frame, Gates, Layout, NavLink, NavMesh, NavPoint, Place, Rng, TICK_RATE, World,
    world::STEP_HEIGHT,
};

/// Only one in so many ticks is for planning, a different one for each person, so that not all of them do it at once.
const TURNS: u64 = 3;
/// They plan again when the place where they want to go has moved this far, in metres.
const MOVED: f32 = 1.0;
/// Places further apart in height than this are on different floors, in metres.
const FLOORS: f32 = 1.0;
/// Seconds after which they look again whether there is a way now.
const RETRY: f32 = 3.0;
/// They walk around corners from this far away, and closer where they step onto something else, in metres.
const CORNER: f32 = 0.3;
const STEP: f32 = 0.08;
/// They slow down when they are this close to a corner, in metres.
pub(crate) const SLOWING: f32 = 0.15;
/// How far onto the other thing they go before they turn, in metres.
const ONTO: [f32; 4] = [0.35, 0.2, 0.1, 0.03];
/// Places further than this from any floor can't be walked to, in metres.
const OFF_FLOOR: f32 = 0.7;
/// Those who can't get to someone look for a place where they could see them. They look at so many of them.
const VIEWS: usize = 10;
/// Best is this far away, for each metre that the other one is higher.
const VIEW_ANGLE: f32 = 2.5;
/// How far those walk who can't get back to where they patrol, in metres.
const STROLL: [f32; 2] = [2.0, 12.0];

/// The way to somewhere.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Route {
    /// Those that are left. The next one is first.
    pub corners: Vec<Place>,
    /// Where it was planned to go. `None` before the first plan.
    pub goal: Option<Place>,
    /// Does it get there? Otherwise it goes to some other place, or nowhere.
    pub whole: bool,
    pub planned: u64,
    /// Whoever isn't at the next corner by this tick, or at the end by that one, is stuck.
    corner_by: u64,
    pub end_by: u64,
}

impl Route {
    /// Does it end somewhere else, as there is no way to where it should go?
    pub(crate) fn falls_short(&self) -> bool {
        self.goal.is_some() && !self.whole
    }
}

/// What to do if there is no way.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Otherwise {
    /// Go where one would see the place.
    Look,
    /// Walk around here.
    Stroll,
}

/// Where one can step from one thing onto another, at this moment.
#[derive(Clone, Copy, Debug)]
struct Crossing {
    /// What it starts on, and the number of the polygon there.
    on: Entity,
    polygon: usize,
    from: Vec2,
    to: Place,
    onto: usize,
}

/// What everyone who plans in the same tick can share.
#[derive(Default)]
pub(crate) struct Ways {
    crossings: OnceCell<Vec<Crossing>>,
}

/// Something with floors, while looking for a way.
struct Ground<'a> {
    on: Entity,
    frame: &'a Frame,
    nav: &'a NavMesh,
    gates: Gates,
    /// Number of its first polygon, when counting those of all.
    first: usize,
}

impl Ground<'_> {
    fn world(&self, pos: Vec2) -> Vec2 {
        self.frame.pos.truncate() + self.frame.turn_to_world(pos)
    }
}

#[derive(Clone, Copy)]
enum By {
    Link(NavLink),
    Crossing(Crossing),
}

#[derive(Clone, Copy)]
struct Reached {
    /// Metres from the start.
    cost: f32,
    /// In the space of what it is on.
    pos: Vec2,
    by: Option<(usize, By)>,
}

/// Everything that was found while looking for a way.
struct Search<'a> {
    grounds: Vec<Ground<'a>>,
    start: Vec2,
    reached: Vec<Option<Reached>>,
}

impl Search<'_> {
    fn ground(&self, node: usize) -> &Ground<'_> {
        let after = self.grounds.partition_point(|ground| ground.first <= node);
        &self.grounds[after - 1]
    }

    /// The corners on the way to a place on one of the polygons that were reached.
    fn corners(&self, end: usize, to: NavPoint) -> Vec<Place> {
        let mut steps = Vec::new();
        let mut node = end;
        while let Some((before, by)) = self.reached[node].and_then(|reached| reached.by) {
            steps.push((before, by));
            node = before;
        }
        let (mut corners, mut from) = (Vec::new(), self.start);
        let mut links = Vec::new();
        let mut leg = |ground: &Ground, from: Vec2, links: &mut Vec<NavLink>, to: NavPoint| {
            let points = ground.nav.pull_tight(from, links, to);
            corners.extend(points.iter().map(|at| Place {
                on: ground.on,
                deck: at.deck,
                pos: at.pos,
            }));
            links.clear();
        };
        let mut arrived: Vec<Place> = Vec::new();
        for (before, by) in steps.into_iter().rev() {
            match by {
                By::Link(link) => links.push(link),
                By::Crossing(Crossing { polygon, from: at, to, .. }) => {
                    let ground = self.ground(before);
                    let deck = ground.nav.polygons[polygon].deck;
                    leg(ground, from, &mut links, NavPoint { deck, pos: at });
                    arrived.push(to);
                    from = to.pos;
                }
            }
        }
        leg(self.ground(end), from, &mut links, to);
        // Those right after stepping onto something come before the first one on it.
        let mut all: Vec<Place> = Vec::with_capacity(corners.len() + arrived.len());
        let mut arrived = arrived.into_iter();
        for (i, corner) in corners.iter().enumerate() {
            if i > 0 && corners[i - 1].on != corner.on {
                all.extend(arrived.next());
            }
            all.push(*corner);
        }
        all
    }
}

fn ticks(seconds: f32) -> u64 {
    (seconds * TICK_RATE as f32) as u64
}

impl World {
    /// Are two places on the same floor and this close to each other, whatever they are on?
    pub(crate) fn is_near(&self, a: Place, b: Place, by: f32) -> bool {
        if a.on == b.on && a.pos.distance(b.pos) >= by {
            return false;
        }
        let off = self.position(a) - self.position(b);
        off.truncate().length() < by && off.z.abs() < FLOORS
    }

    /// Where a place is, relative to what someone stands on.
    fn seen_from(&self, here: Place, place: Place) -> Vec2 {
        if here.on == place.on {
            return place.pos;
        }
        let frames = &self.entities.frames;
        frames[here.on].to_local(frames[place.on].to_world(place.pos.extend(0.0))).truncate()
    }

    /// Which way to walk to get to a place, 0..1 of their speed, over anything that people can walk on. `None` once
    /// they are there, or at the end of a route that goes somewhere else. `pace` is how fast they go, compared to how
    /// fast they can.
    pub(crate) fn way(
        &self,
        person: Entity,
        to: Place,
        route: &mut Route,
        pace: f32,
        otherwise: Otherwise,
        ways: &Ways,
    ) -> Option<Vec2> {
        let (here, tick) = (self.entities.places[person], self.tick);
        let there = if otherwise == Otherwise::Look { THERE } else { 1e-3 };
        if self.is_near(here, to, there) {
            return None;
        }
        let known = |goal: Place| self.entities.structures.has(goal.on);
        let moved = !route.goal.is_some_and(|goal| known(goal) && self.is_near(goal, to, MOVED));
        let late = tick > route.corner_by && !route.corners.is_empty();
        let retry = !route.whole && tick > route.planned + ticks(RETRY);
        let retry = retry && otherwise == Otherwise::Look;
        if moved || late || retry || !self.can_follow(here, route) {
            if (tick + u64::from(person.0)).is_multiple_of(TURNS) {
                let speed = self.speed(person) * pace;
                let new = self.plan(person, to, speed, otherwise, ways);
                if moved || late || new.whole || route.corners.is_empty() {
                    *route = new;
                } else {
                    // They stay with the place that they chose.
                    route.planned = tick;
                }
            } else if moved && route.corners.is_empty() || !self.can_follow(here, route) {
                // They wait for their turn, which isn't the same as being there.
                return Some(Vec2::ZERO);
            }
        }
        self.pass_corners(person, route, pace);
        let corner = *route.corners.first()?;
        let left = self.seen_from(here, corner) - here.pos;
        // Half a metre beside a place with a view, there may be none.
        let there = if route.whole { there } else { there.min(CORNER * 0.5) };
        if route.corners.len() == 1 && corner.on == here.on && left.length() < there {
            return None;
        }
        // Slower right before it, to not miss it.
        Some((left / SLOWING).clamp_length_max(1.0))
    }

    /// Is the next corner still beside where they are, or on the same thing? Ships can leave.
    fn can_follow(&self, here: Place, route: &Route) -> bool {
        if route.corners.iter().any(|corner| !self.entities.structures.has(corner.on)) {
            return false;
        }
        let beside = |a: Place, b: Place| {
            let off = self.position(a) - self.position(b);
            off.truncate().length() < ONTO[0] + CORNER * 2.0 && off.z.abs() < STEP_HEIGHT * 2.0
        };
        let on_way = |from: Place, to: Place| from.on == to.on || beside(from, to);
        let next = route.corners.first().is_none_or(|corner| on_way(here, *corner));
        // Only the next step to something else, as those after it can still change.
        let step = route.corners.windows(2).find(|pair| pair[0].on != pair[1].on);
        next && step.is_none_or(|pair| on_way(pair[0], pair[1]))
    }

    /// Forgets the corners where they are already.
    fn pass_corners(&self, person: Entity, route: &mut Route, pace: f32) {
        let here = self.entities.places[person];
        let nav = &self.entities.structures[here.on].nav;
        while let [corner, next, ..] = route.corners[..] {
            let crosses = next.on != corner.on;
            let close = if crosses { STEP } else { CORNER };
            if corner.on != here.on || !self.is_near(here, corner, close) {
                break;
            }
            // Not before the next corner can be reached in a straight line, or they get stuck at this one.
            if !crosses {
                let end = nav.walk(here.point(), next.pos - here.pos, &self.gates(here.on));
                if !self.is_near(here.at(end), next, 0.02) {
                    break;
                }
            }
            route.corners.remove(0);
            route.corner_by = self.due(person, here, next, pace);
        }
    }

    /// Where someone gets to on their route within some time, without doing any steps.
    pub(crate) fn leap(&self, person: Entity, route: &mut Route, pace: f32, seconds: f32) -> Place {
        let mut here = self.entities.places[person];
        let speed = self.speed(person) * pace;
        let (layout, mut left) = (&self.entities.structures[here.on].layout, seconds);
        while let Some(corner) = route.corners.first().copied().filter(|to| to.on == here.on) {
            let way = corner.pos - here.pos;
            let stairs = |place: Place| layout.stairs_at(place.deck, place.pos);
            let speed = stairs(here).map_or(speed, |stairs| speed.min(stairs.fastest()));
            // In short bits, as stairs can begin anywhere.
            let bit = way.clamp_length_max((speed * left).min(0.25));
            if speed * left < 1e-3 {
                break;
            }
            left -= bit.length() / speed;
            let next = self.walk(here, bit);
            let stuck = next.pos.distance(here.pos) < bit.length() * 0.5;
            here = next;
            if way.distance(bit) < 1e-3 || stuck {
                route.corners.remove(0);
                let next = route.corners.first().copied();
                route.corner_by = next.map_or(0, |next| self.due(person, here, next, pace));
            }
        }
        here
    }

    /// By when someone should have walked in a straight line, even if something held them up a bit.
    fn due(&self, person: Entity, from: Place, to: Place, pace: f32) -> u64 {
        let far = self.position(from).distance(self.position(to));
        let mut speed = (self.speed(person) * pace).max(0.2);
        let on = &self.entities.structures[to.on].layout;
        for place in [from, to] {
            if let Some(stairs) = on.stairs_at(place.deck, place.pos) {
                speed = speed.min(stairs.fastest());
            }
        }
        self.tick + ticks(1.0 + 1.6 * far / speed)
    }

    fn plan(
        &self,
        person: Entity,
        to: Place,
        speed: f32,
        otherwise: Otherwise,
        ways: &Ways,
    ) -> Route {
        let here = self.entities.places[person];
        // Someone could be hanging beside a floor.
        let is_on_floor = || {
            let nav = &self.entities.structures[to.on].nav;
            let floor = nav.locate(to.point(), &self.gates(to.on));
            floor.is_some_and(|(_, pos)| pos.distance(to.pos) < OFF_FLOOR)
        };
        let goal = (otherwise == Otherwise::Stroll || is_on_floor()).then_some(to);
        // Usually that is enough.
        let mut found = None;
        if here.on == to.on && goal.is_some() {
            let (search, end) = self.explore(here, goal, vec![here.on], &[]);
            found = end.map(|(node, at)| (search.corners(node, at), true));
        }
        if found.is_none() {
            let all = self.entities.structures.entities().collect();
            let (search, end) = self.explore(here, goal, all, self.crossings(ways));
            found = match end {
                Some((node, at)) => Some((search.corners(node, at), true)),
                None => {
                    let end = match otherwise {
                        Otherwise::Look => self.viewpoint(person, &search, to),
                        Otherwise::Stroll => self.stroll(person, &search),
                    };
                    end.map(|(node, at)| (search.corners(node, at), false))
                }
            };
        }
        let (corners, whole) = found.unwrap_or_default();
        let mut far = 0.0;
        let mut last = here;
        for corner in &corners {
            far += self.position(last).distance(self.position(*corner));
            last = *corner;
        }
        let corner_by = corners
            .first()
            .map_or(0, |next| self.due(person, here, *next, speed / self.speed(person)));
        Route {
            corners,
            goal: Some(to),
            whole,
            planned: self.tick,
            corner_by,
            end_by: self.tick + ticks(3.0 + 1.6 * far / speed.max(0.2)),
        }
    }

    /// Looks for a way over some of the things with floors: A*, using the middles of what connects the polygons. If
    /// there is one, returns the last polygon and where on it to go. Otherwise, everything that can be reached was.
    fn explore(
        &self,
        from: Place,
        to: Option<Place>,
        over: Vec<Entity>,
        crossings: &[Crossing],
    ) -> (Search<'_>, Option<(usize, NavPoint)>) {
        /// Lengths in millimetres, because floats can't be sorted.
        fn mm(length: f32) -> u64 {
            (length * 1000.0) as u64
        }
        let mut count = 0;
        let mut grounds = Vec::new();
        for on in over {
            let (frame, nav) = (&self.entities.frames[on], &self.entities.structures[on].nav);
            grounds.push(Ground { on, frame, nav, gates: self.gates(on), first: count });
            count += nav.polygons.len();
        }
        let mut search = Search { grounds, start: from.pos, reached: vec![None; count] };
        let locate = |place: Place| {
            let ground = search.grounds.iter().find(|ground| ground.on == place.on)?;
            let (polygon, pos) = ground.nav.locate(place.point(), &ground.gates)?;
            Some((ground.first + polygon, pos))
        };
        let Some((start, start_pos)) = locate(from) else { return (search, None) };
        let goal = to.and_then(locate);
        let goal_at = to.and_then(|to| search.grounds.iter().find(|ground| ground.on == to.on));
        // Without a goal, they go everywhere.
        let goal_at = goal_at.zip(goal).map(|(ground, (_, pos))| ground.world(pos));
        let left = |at: Vec2| goal_at.map_or(0.0, |goal| goal.distance(at));

        let mut reached = std::mem::take(&mut search.reached);
        reached[start] = Some(Reached { cost: 0.0, pos: start_pos, by: None });
        let mut done = vec![false; count];
        let mut open = BinaryHeap::from([Reverse((0, start))]);
        while let Some(Reverse((_, current))) = open.pop() {
            if goal.is_some_and(|(goal, _)| goal == current) {
                break;
            }
            if std::mem::replace(&mut done[current], true) {
                continue;
            }
            let Some(Reached { cost, pos, .. }) = reached[current] else { continue };
            let ground = search.ground(current);
            let here = ground.world(pos);
            let mut reach = |node: usize, by: By, middle: Vec2, pos: Vec2| {
                let cost = cost + here.distance(middle);
                if !done[node] && reached[node].is_none_or(|reached| cost < reached.cost) {
                    reached[node] = Some(Reached { cost, pos, by: Some((current, by)) });
                    open.push(Reverse((mm(cost + left(middle)), node)));
                }
            };
            for link in &ground.nav.links[current - ground.first] {
                if ground.gates.lets_into(&ground.nav.polygons[link.to]) {
                    let middle = link.ends[0].midpoint(link.ends[1]);
                    reach(ground.first + link.to, By::Link(*link), ground.world(middle), middle);
                }
            }
            for crossing in crossings {
                if crossing.on == ground.on && ground.first + crossing.polygon == current {
                    let mut grounds = search.grounds.iter();
                    let Some(onto) = grounds.find(|other| other.on == crossing.to.on) else {
                        continue;
                    };
                    let node = onto.first + crossing.onto;
                    let middle = onto.world(crossing.to.pos);
                    reach(node, By::Crossing(*crossing), middle, crossing.to.pos);
                }
            }
        }
        let end = goal.filter(|(node, _)| reached[*node].is_some());
        search.reached = reached;
        let end = end.zip(to).map(|((node, pos), to)| (node, NavPoint { deck: to.deck, pos }));
        (search, end)
    }

    /// Everywhere that `World::walk` steps from one thing onto another now.
    fn crossings<'a>(&self, ways: &'a Ways) -> &'a [Crossing] {
        ways.crossings.get_or_init(|| {
            let all: Vec<_> = (&self.entities.frames, &self.entities.structures)
                .join()
                .map(|(on, (frame, structure))| {
                    let nav = &structure.nav;
                    (on, frame, nav, self.gates(on), nav.bounds())
                })
                .collect();
            let mut crossings = Vec::new();
            for (on, frame, nav, gates, bounds) in &all {
                for (other, onto, other_nav, other_gates, other_bounds) in &all {
                    if on == other {
                        continue;
                    }
                    let area = box_in(onto, frame, *other_bounds);
                    if apart(area, *bounds) {
                        continue;
                    }
                    let near = other_nav.within(box_in(frame, onto, *bounds), other_gates);
                    let floor = |pos: Vec2, height: f32| {
                        let at = onto.to_local(frame.to_world(pos.extend(height)));
                        let on_it = near.iter().find(|i| {
                            let polygon = &other_nav.polygons[**i];
                            polygon.contains(at.truncate())
                                && (polygon.height(at.truncate()) - at.z).abs() <= STEP_HEIGHT
                        });
                        on_it.map(|i| (*i, at.truncate()))
                    };
                    nav.rim(area, gates, |polygon, pos, out, height| {
                        if floor(pos + out * 0.01, height).is_none() {
                            return false;
                        }
                        let mut further = ONTO.iter();
                        let end = further.find_map(|far| floor(pos + out * *far, height));
                        let Some((number, at)) = end else { return false };
                        let deck = other_nav.polygons[number].deck;
                        let to = Place { on: *other, deck, pos: at };
                        crossings.push(Crossing { on: *on, polygon, from: pos, to, onto: number });
                        true
                    });
                }
            }
            crossings
        })
    }

    /// Of the places that can be reached, one from which someone would probably see another place.
    fn viewpoint(&self, person: Entity, search: &Search, to: Place) -> Option<(usize, NavPoint)> {
        let target = self.position(to);
        let sight = self.entities.anatomies[person].senses.sight;
        let mut places = self.reached_places(search, Rng(self.seed ^ u64::from(person.0)));
        // Far enough away to look over the edge of a roof, but not far to walk.
        let score = |(place, _, cost): &(Place, usize, f32)| {
            let off = target - self.position(*place);
            let best = (off.z.max(0.0) * VIEW_ANGLE).min(sight * 0.8);
            (off.truncate().length() - best).abs() + cost * 0.2
        };
        let mut scores: Vec<(f32, usize)> =
            places.iter().enumerate().map(|(i, place)| (score(place), i)).collect();
        scores.sort_by(|a, b| a.0.total_cmp(&b.0));
        let space = self.space(&self.entities.frames[to.on]);
        let mut closest = scores.iter().take(VIEWS);
        let sees = closest.find(|(_, i)| self.would_see(person, places[*i].0, to, &space));
        let (_, best) = *sees.or(scores.first())?;
        let (place, node, _) = places.swap_remove(best);
        Some((node, place.point()))
    }

    /// Somewhere to walk to for someone who has nowhere to go.
    pub(crate) fn somewhere(&self, person: Entity, ways: &Ways) -> Place {
        let here = self.entities.places[person];
        let all = self.entities.structures.entities().collect();
        let (search, _) = self.explore(here, None, all, self.crossings(ways));
        let found = self.stroll(person, &search);
        found.map_or(here, |(node, at)| Place {
            on: search.ground(node).on,
            deck: at.deck,
            pos: at.pos,
        })
    }

    /// Somewhere close to where someone is.
    fn stroll(&self, person: Entity, search: &Search) -> Option<(usize, NavPoint)> {
        let mut rng = Rng(self.seed ^ self.tick ^ (u64::from(person.0) << 32));
        let [near, far] = STROLL;
        let mut places = self.reached_places(search, Rng(rng.bits()));
        places.retain(|(_, _, cost)| (near..far).contains(cost));
        if places.is_empty() {
            return None;
        }
        let (place, node, _) = places[rng.below(places.len() as u32) as usize];
        Some((node, place.point()))
    }

    /// One place on each polygon that was reached, with its number and how far it is. Not in gates, and not on the way
    /// up or down somewhere.
    fn reached_places(&self, search: &Search, mut rng: Rng) -> Vec<(Place, usize, f32)> {
        let mut places = Vec::new();
        for (node, reached) in search.reached.iter().enumerate() {
            let Some(reached) = reached else { continue };
            let ground = search.ground(node);
            let polygon = &ground.nav.polygons[node - ground.first];
            let structure = &self.entities.structures[ground.on];
            let middle = polygon.corners.iter().sum::<Vec3>() / polygon.corners.len() as f32;
            let corner = polygon.corners[rng.below(polygon.corners.len() as u32) as usize];
            let pos = middle.lerp(corner, rng.unit() * 0.8).truncate();
            let place = Place { on: ground.on, deck: polygon.deck, pos };
            let on_stairs = structure.layout.stairs_at(place.deck, pos).is_some()
                || structure.is_on_outer_stairs(place) && polygon.deck != Layout::ROOF;
            if polygon.gates.is_empty() && !on_stairs {
                places.push((place, node, reached.cost + reached.pos.distance(pos)));
            }
        }
        places
    }
}

/// How close is close enough for those who only want to look, in metres.
const THERE: f32 = 0.6;

/// A box around another one that is in the space of `from`, in that of `to`.
fn box_in(from: &Frame, to: &Frame, (min, max): (Vec3, Vec3)) -> (Vec3, Vec3) {
    let corners = [(min.x, min.y), (max.x, min.y), (max.x, max.y), (min.x, max.y)];
    let corners = corners.map(|(x, y)| to.to_local(from.to_world(Vec3::new(x, y, min.z))));
    let low = corners.into_iter().reduce(Vec3::min).unwrap_or_default();
    let high = corners.into_iter().reduce(Vec3::max).unwrap_or_default();
    let margin = Vec3::splat(STEP_HEIGHT);
    (low - margin, high.with_z(low.z + max.z - min.z) + margin)
}

fn apart(a: (Vec3, Vec3), b: (Vec3, Vec3)) -> bool {
    a.1.cmplt(b.0).any() || b.1.cmplt(a.0).any()
}
