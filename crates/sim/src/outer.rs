//! Ways up on the outside of the hull: rungs, and stairs along the wall.

use engine::Entity;
use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::{
    AGENT_RADIUS, Floorplan, Layout, MachineKind, NavPolygon, OpeningKind, Place, Slat,
    WALL_THICKNESS, World,
    entities::Plan,
    shapes::{self, Shape},
    shipwright::{place_in_hull, trace},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OuterKind {
    /// Climbed faster than the rest of the hull, and easier to hold on to.
    #[default]
    Rungs,
    /// A slope to walk on, only along straight walls. Ends that are close to each other, or to the ramp of a hatch,
    /// are connected.
    Stairs,
}

impl OuterKind {
    pub const ALL: [Self; 2] = [Self::Rungs, Self::Stairs];
}

/// A way on the outside of the hull, from one deck up to the next one, or to the roof.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OuterWay {
    pub kind: OuterKind,
    /// The deck where it ends, or the roof if there is none.
    pub upper_deck: Option<usize>,
    /// The middle. It goes to the closest point of the hull.
    pub at: Vec2,
    /// Do stairs go up clockwise around the ship, as seen from above?
    pub clockwise: bool,
}

/// How long the slope of outer stairs is, seen from above, in metres.
pub const OUTER_RUN: f32 = 2.8;
/// How far they stick out of the hull, from the outline.
pub const OUTER_WIDTH: f32 = 1.5;
/// How long the level parts at their ends are, if they don't lead anywhere else.
const LANDING: f32 = 0.7;
/// Things to connect with are looked for this far from the ends of stairs, in metres.
const JOIN: f32 = 3.0;
/// Where the middle of a body can be on them, from the outline.
const INNER: f32 = 0.45;
const OUTER: f32 = OUTER_WIDTH - 0.2;
/// Half the width of rungs, as they look, and how far beside them people still get hold of them.
pub const RUNG_WIDTH: f32 = 0.35;
const BESIDE: f32 = 0.6;
/// Half of how much of the wall machines on it take up.
const ENGINE: f32 = 0.9;
const SMALL: f32 = 0.45;

/// Where an `OuterWay` is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OuterShape {
    pub kind: OuterKind,
    /// On the outline of the hull.
    pub middle: Vec2,
    /// Along the hull, the way that stairs go up.
    pub up: Vec2,
    /// Away from the hull.
    pub out: Vec2,
    /// The deck below, and that above, or `Layout::ROOF`.
    pub decks: [usize; 2],
    /// How long the level parts at the lower and the upper end are.
    pub landings: [f32; 2],
    /// Which of them lead to something else, and have no railing at the end.
    pub joined: [bool; 2],
    /// The ramp of this hatch, among those of the deck, is right behind the end.
    ramps: [Option<usize>; 2],
}

impl OuterWay {
    /// The deck below, and that above, or `Layout::ROOF`.
    pub fn decks(&self) -> [usize; 2] {
        self.upper_deck.map_or([0, Layout::ROOF], |deck| [deck + 1, deck])
    }

    /// `outline` is that of the hull, as points.
    pub fn shape(&self, outline: &[Vec2]) -> OuterShape {
        let closest = |(a, b): (Vec2, Vec2)| {
            let along = (self.at - a).dot(b - a) / a.distance_squared(b).max(1e-9);
            (a.lerp(b, along.clamp(0.0, 1.0)), (b - a).normalize_or(Vec2::X))
        };
        let near = shapes::edges(outline)
            .map(closest)
            .min_by(|a, b| a.0.distance(self.at).total_cmp(&b.0.distance(self.at)));
        let (middle, along) = near.unwrap_or((self.at, Vec2::X));
        OuterShape {
            kind: self.kind,
            middle,
            up: if self.clockwise { -along } else { along },
            out: -along.perp(),
            decks: self.decks(),
            landings: [LANDING; 2],
            joined: [false; 2],
            ramps: [None; 2],
        }
    }
}

impl OuterShape {
    /// Along the hull and away from it.
    pub fn at(&self, along: f32, out: f32) -> Vec2 {
        self.middle + self.up * along + self.out * out
    }

    /// How far to both sides of the middle it goes along the hull, with the level parts.
    pub fn ends(&self) -> [f32; 2] {
        match self.kind {
            OuterKind::Rungs => [-RUNG_WIDTH, RUNG_WIDTH],
            OuterKind::Stairs => {
                [-OUTER_RUN * 0.5 - self.landings[0], OUTER_RUN * 0.5 + self.landings[1]]
            }
        }
    }

    /// Height of its ends.
    pub fn heights(&self) -> [f32; 2] {
        self.decks.map(Layout::deck_z)
    }

    /// Seen from above: the slope, or the rungs.
    pub fn slat(&self) -> Slat {
        let width = if self.kind == OuterKind::Rungs { 0.4 } else { OUTER_WIDTH };
        let half = Vec2::new(self.ends()[1].min(OUTER_RUN * 0.5), width * 0.5);
        Slat { middle: self.at(0.0, half.y), along: self.up, half }
    }

    /// Counter-clockwise, between these distances along the hull and away from it.
    fn piece(&self, along: [f32; 2], out: [f32; 2]) -> Shape {
        let mut shape = vec![
            self.at(along[0], out[0]),
            self.at(along[1], out[0]),
            self.at(along[1], out[1]),
            self.at(along[0], out[1]),
        ];
        if (shape[1] - shape[0]).perp_dot(shape[2] - shape[1]) < 0.0 {
            shape.reverse();
        }
        shape
    }

    /// What others bump into.
    fn solid(&self) -> Option<Shape> {
        (self.kind == OuterKind::Stairs).then(|| self.piece(self.ends(), [0.0, OUTER_WIDTH]))
    }

    /// Is something that is at `pos` on the slope or beside it, or on one of the level parts?
    fn covers(&self, pos: Vec2) -> bool {
        let off = pos - self.middle;
        let [start, end] = self.ends();
        (start - 0.05..end + 0.05).contains(&off.dot(self.up))
            && (0.0..OUTER_WIDTH).contains(&off.dot(self.out))
    }

    fn floor(&self, gate: impl Fn(usize, usize) -> u32) -> Vec<NavPolygon> {
        if self.kind == OuterKind::Rungs {
            return Vec::new();
        }
        let [low, high] = self.heights();
        let half = OUTER_RUN * 0.5;
        let height = |pos: Vec2| {
            let t = (pos - self.middle).dot(self.up) / OUTER_RUN + 0.5;
            low + (high - low) * t.clamp(0.0, 1.0)
        };
        let polygon = |deck, shape: Shape, gates| NavPolygon {
            deck,
            gates,
            corners: shape.into_iter().map(|pos| pos.extend(height(pos))).collect(),
        };
        let slope = [INNER, OUTER];
        let mut floor = vec![
            polygon(self.decks[0], self.piece([-half, 0.0], slope), vec![]),
            polygon(self.decks[1], self.piece([0.0, half], slope), vec![]),
        ];
        let [start, end] = self.ends();
        for (side, along, further) in [
            (0, [start, -half], [start - AGENT_RADIUS, start]),
            (1, [half, end], [end, end + AGENT_RADIUS]),
        ] {
            let deck = self.decks[side];
            // The floor of the roof starts right at the rim.
            let inner = if deck == Layout::ROOF { 0.0 } else { INNER };
            if along[1] - along[0] > 0.01 {
                floor.push(polygon(deck, self.piece(along, [inner, OUTER]), vec![]));
            }
            if let Some(hatch) = self.ramps[side] {
                // Bodies on ramps stay away from the sides, unless there is something to go on to.
                let gates = vec![gate(deck, hatch)];
                floor.push(polygon(deck, self.piece(further, [INNER, OUTER]), gates));
            }
        }
        floor
    }
}

impl Layout {
    pub fn outer_shapes(&self) -> Vec<OuterShape> {
        let shapes: Vec<OuterShape> =
            self.outer_ways.iter().map(|way| way.shape(&self.outline)).collect();
        let tip = |shape: &OuterShape, side: usize| {
            shape.at(if side == 0 { -OUTER_RUN * 0.5 } else { OUTER_RUN * 0.5 }, 0.0)
        };
        let mut joined = shapes.clone();
        for (i, shape) in joined.iter_mut().enumerate() {
            if shape.kind == OuterKind::Rungs {
                continue;
            }
            for side in [0, 1] {
                let (at, deck) = (tip(shape, side), shape.decks[side]);
                let ahead = if side == 0 { -shape.up } else { shape.up };
                let same_wall = |pos: Vec2, out: Vec2| {
                    out.dot(shape.out) > 0.999 && (pos - at).dot(shape.out).abs() < WALL_THICKNESS
                };
                let near = |far: &f32| (-0.01..JOIN).contains(far);
                let others = shapes
                    .iter()
                    .enumerate()
                    .filter(|(other, shape)| *other != i && shape.kind == OuterKind::Stairs);
                let others = others.flat_map(|(_, other)| {
                    let ends = [0, 1].into_iter().filter(|end| other.decks[*end] == deck);
                    ends.map(|end| tip(other, end)).filter(|tip| same_wall(*tip, other.out))
                });
                // They meet in the middle.
                let others = others.map(|tip| (tip - at).dot(ahead)).filter(near);
                let others = others.map(|far| (far * 0.5, None));
                let hatches = self.decks.get(deck).into_iter().flat_map(|deck| &deck.hatches);
                let hatches = hatches.enumerate().filter_map(|(number, hatch)| {
                    let corners = hatch.passage().corners();
                    let far = corners.map(|corner| (corner - at).dot(ahead));
                    let far = far.into_iter().fold(f32::MAX, f32::min) - AGENT_RADIUS;
                    let beside = same_wall(hatch.rect.center(), hatch.outwards) && near(&far);
                    beside.then_some((far, Some(number)))
                });
                let closest = others.chain(hatches).min_by(|a, b| a.0.total_cmp(&b.0));
                if let Some((far, ramp)) = closest {
                    (shape.landings[side], shape.ramps[side]) = (far.max(0.0), ramp);
                    shape.joined[side] = true;
                }
            }
        }
        joined
    }

    /// The floors of outer stairs. Those up on the roof are at the end.
    pub(crate) fn outer_floor(&self) -> (Vec<NavPolygon>, Vec<NavPolygon>) {
        let gate = |deck: usize, hatch: usize| {
            let before: usize = self.decks[..deck].iter().map(|deck| deck.hatches.len()).sum();
            (self.segments().count() + before + hatch) as u32
        };
        let floors = self.outer_shapes().into_iter().flat_map(|shape| shape.floor(gate));
        floors.partition(|polygon| polygon.deck != Self::ROOF)
    }

    /// What others bump into.
    pub(crate) fn outer_shell(&self) -> impl Iterator<Item = Shape> {
        self.outer_shapes().into_iter().filter_map(|shape| shape.solid())
    }
}

impl Plan {
    /// Is that place on stairs outside of the hull?
    pub(crate) fn is_on_outer_stairs(&self, place: Place) -> bool {
        let stairs = self.outer.iter().filter(|shape| shape.kind == OuterKind::Stairs);
        stairs.filter(|shape| shape.decks.contains(&place.deck)).any(|s| s.covers(place.pos))
    }

    /// Are there rungs beside someone who hangs at `pos`, with their feet at this height?
    pub(crate) fn has_rungs(&self, pos: Vec2, feet: f32) -> bool {
        self.rungs_beside(pos, feet, BESIDE).is_some()
    }

    /// How far someone is beside the middle of rungs, up to `reach`, along the hull.
    pub(crate) fn rungs_beside(&self, pos: Vec2, feet: f32, reach: f32) -> Option<Vec2> {
        let rungs = self.outer.iter().filter(|shape| shape.kind == OuterKind::Rungs);
        let near = rungs.filter_map(|shape| {
            let (off, [low, high]) = (pos - shape.middle, shape.heights());
            let along = off.dot(shape.up);
            (along.abs() < reach
                && (-0.1..2.2).contains(&off.dot(shape.out))
                // Also from the floor at the top.
                && (low - 1.4..high + 0.4).contains(&feet))
            .then_some(shape.up * along)
        });
        near.min_by(|a, b| a.length().total_cmp(&b.length()))
    }

    /// Someone on outer stairs who wants to go to `goal`, where there are none. Is there a wall?
    pub(crate) fn is_beside_wall(&self, goal: Vec2) -> bool {
        shapes::nearest(&self.layout.outline, goal).distance < INNER - 0.01
    }
}

impl World {
    /// Standing on the outside of a ship: on its roof, or on outer stairs.
    pub fn is_outside_ship(&self, person: Entity) -> bool {
        self.entities.places.get(person).is_some_and(|place| {
            place.deck == Layout::ROOF
                || self.entities.structures[place.on].is_on_outer_stairs(*place)
                    && !self.entities.bodies[person].is_overboard()
        })
    }

    /// Railings keep those on outer stairs who only walk. Crouching or jumping, they get over them, and those who are
    /// thrown do as well.
    pub(crate) fn is_held_by_railing(&self, person: Entity) -> bool {
        let (place, body) = (self.entities.places[person], &self.entities.bodies[person]);
        self.in_control(person)
            && !body.crouching
            && !body.in_air()
            && self.entities.structures[place.on].is_on_outer_stairs(place)
    }

    /// Holding on to rungs, and not only to the hull.
    pub fn is_on_rungs(&self, person: Entity) -> bool {
        let Some(climb) = self.entities.bodies.get(person).and_then(|body| body.climb) else {
            return false;
        };
        let place = self.entities.places[person];
        self.entities.structures[place.on].has_rungs(place.pos, climb.z)
    }
}

impl Floorplan {
    /// All that is wrong with its outer ways, and the number of each, as long as the hull works.
    pub fn outer_problems(&self) -> Vec<(usize, String)> {
        let (outline, shapes) = (self.hull_points(), self.outer_shapes());
        let hull = trace(&self.outline);
        let mut found = Vec::new();
        for (i, (way, shape)) in self.outer_ways.iter().zip(&shapes).enumerate() {
            let name = match way.kind {
                OuterKind::Rungs => format!("rungs {i}"),
                OuterKind::Stairs => format!("outer stairs {i}"),
            };
            let mut fail = |what: &str| found.push((i, format!("{name} {what}")));
            if !way.at.is_finite() {
                fail("are nowhere");
                continue;
            }
            if shape.decks[0] >= self.decks.len() {
                fail("have no deck below");
                continue;
            }
            let straight = |along: &f32| {
                shapes::nearest(&outline, shape.at(*along, 0.0)).distance.abs() < 0.05
            };
            if way.kind == OuterKind::Stairs && !shape.ends().iter().all(straight) {
                fail("need a longer straight wall");
            }
            // Where it is as high as each deck.
            let [low, high] = shape.decks;
            let (half, ends) = (OUTER_RUN * 0.5, shape.ends());
            let beside = |deck| match way.kind {
                OuterKind::Rungs => (deck == low).then_some(ends),
                OuterKind::Stairs if deck == low => Some([ends[0], half]),
                OuterKind::Stairs => (deck == high).then_some([half, ends[1]]),
            };
            let overlaps = |deck: usize, at: Vec2, half: f32, wall: bool| {
                let Some(mut range) = beside(deck) else { return false };
                if wall {
                    // The level parts leave openings free.
                    let slope = [ends[0].max(-OUTER_RUN * 0.5), ends[1].min(OUTER_RUN * 0.5)];
                    if deck != low {
                        return false;
                    }
                    range = slope;
                }
                let off = at - shape.middle;
                let along = off.dot(shape.up);
                off.dot(shape.out).abs() < 0.3
                    && along + half > range[0] + 0.01
                    && along - half < range[1] - 0.01
            };
            for (deck, floor) in self.decks.iter().enumerate() {
                for mount in &floor.mounts {
                    let half = match mount.kind {
                        MachineKind::Engine => ENGINE,
                        // Small enough to climb over.
                        MachineKind::Camera(_) => 0.15,
                        _ => SMALL,
                    };
                    let at = shapes::nearest(&outline, mount.at).at;
                    if overlaps(deck, at, half, false) {
                        fail(match mount.kind {
                            MachineKind::Engine => "overlap with an engine",
                            MachineKind::Camera(_) => "overlap with a camera",
                            MachineKind::Turret(_) => "overlap with a turret",
                            MachineKind::Thruster => "overlap with a thruster",
                            _ => "overlap with a machine",
                        });
                    }
                }
                for opening in &floor.openings {
                    let what = match opening.kind {
                        OpeningKind::Hatch => "overlap with a hatch",
                        OpeningKind::Window => "overlap with a window",
                        _ => continue,
                    };
                    let near = shapes::nearest(&outline, opening.at);
                    if near.distance.abs() > 0.1 {
                        continue;
                    }
                    let place = place_in_hull(floor, &hull, opening);
                    let (at, width) = place.unwrap_or((near.at, opening.width));
                    if overlaps(deck, at, width * 0.5, true) {
                        fail(what);
                    }
                }
            }
            for (other, there) in shapes.iter().enumerate().take(i) {
                let [from, to] = match there.kind {
                    OuterKind::Rungs => there.ends(),
                    OuterKind::Stairs => [-half, half],
                };
                let middle = there.at((from + to) * 0.5, 0.0);
                if there.decks[0] == low && overlaps(low, middle, (to - from) * 0.5, true) {
                    fail(&format!("overlap with outer way {other}"));
                }
            }
        }
        found
    }

    /// Are there outer ways next to this place on a deck?
    pub(crate) fn has_outer_way(&self, deck: usize, at: Vec2) -> bool {
        self.outer_shapes().into_iter().any(|shape| {
            let off = at - shape.middle;
            let [start, end] = shape.ends();
            shape.decks[0] == deck
                && off.dot(shape.out).abs() < 0.3
                && (start - SMALL..end + SMALL).contains(&off.dot(shape.up))
        })
    }

    /// Where all of them are, for the editor.
    pub fn outer_shapes(&self) -> Vec<OuterShape> {
        let outline = self.hull_points();
        self.outer_ways.iter().map(|way| way.shape(&outline)).collect()
    }
}
