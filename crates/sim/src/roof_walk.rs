//! People on the roofs of ships: where they can walk, and how they get over what is in the way.

use engine::{Entity, Join};
use glam::{Vec2, Vec3, Vec3Swizzles};

use crate::{
    AGENT_RADIUS, Block, BlockKind, Body, Climb, Gates, Layout, NavPoint, NavPolygon, OUTER_WIDTH,
    Place, RoofFace, RoofShape, Slat, WALL_THICKNESS, World,
    entities::Plan,
    limbs::Fall,
    nav::MAX_STEP,
    shapes::{self, Shape},
    systems::move_to,
};

/// Between places that are looked at, in metres.
const LOOK: f32 = 0.05;
/// How far people look for a floor beside or behind something, in metres.
const BESIDE: f32 = 1.0;
/// The same for those who climb over things. Nobody should be stuck between large items.
const ACROSS: f32 = 6.0;
/// How far from the rim people get up onto the roof, if there is space, in metres.
const ONTO: f32 = 0.35;
/// Those who stand on the roof see over what is lower than this, in metres.
const EYES: f32 = 1.2;
/// Items narrower than this hide nobody, in metres.
const NARROW: f32 = 0.6;

/// Beside an edge, on the right side of it, as deep as bodies.
fn beside(a: Vec2, b: Vec2) -> Shape {
    let along = (b - a).normalize_or_zero() * AGENT_RADIUS;
    let out = -along.perp();
    vec![a - along, a - along + out, b + along + out, b + along]
}

impl RoofShape {
    /// Where people can walk on it: everything that isn't too steep, or too close to something higher.
    pub(crate) fn floor(&self) -> Vec<NavPolygon> {
        // What keeps bodies out, and how high it is.
        let mut solid: Vec<(Shape, f32)> = Vec::new();
        for item in self.items() {
            solid.push((item.shape.grow(AGENT_RADIUS).corners().to_vec(), item.top));
        }
        for face in self.faces().iter().filter(|face| !face.is_walkable()) {
            let top = face.corners.iter().map(|corner| corner.z).fold(f32::MIN, f32::max);
            if face.side {
                solid.push((beside(face.corners[0].xy(), face.corners[1].xy()), top));
                continue;
            }
            // The lower end of a steep slope.
            let down = face.normal.xy().normalize_or_zero();
            for (a, b) in face.corners.iter().zip(face.corners.iter().cycle().skip(1)) {
                let along = (b.xy() - a.xy()).normalize_or_zero();
                if -along.perp().dot(down) > 0.7 {
                    solid.push((beside(a.xy(), b.xy()), top));
                }
            }
        }
        let mut polygons = Vec::new();
        for face in self.faces().iter().filter(|face| face.is_walkable()) {
            let shape: Shape = face.corners.iter().map(|corner| corner.xy()).collect();
            let higher = solid.iter().filter(|(area, top)| {
                let over = shapes::cut(&shape, area).0;
                over.is_some_and(|over| {
                    over.iter().any(|at| face.height(*at) < top - MAX_STEP - 1e-3)
                })
            });
            for piece in shapes::cut_all(vec![shape.clone()], higher.map(|(area, _)| area)) {
                let corners = piece.into_iter().map(|at| at.extend(face.height(at))).collect();
                polygons.push(NavPolygon { deck: Layout::ROOF, gates: Vec::new(), corners });
            }
        }
        polygons
    }
}

impl Plan {
    /// The floor of the roof at exactly this place, and its height.
    pub(crate) fn roof_floor(&self, pos: Vec2) -> Option<(NavPoint, f32)> {
        let (height, _) = self.roof.as_ref()?.at(pos)?;
        let point = self.nav.floor_at(pos.extend(height), MAX_STEP, Gates::CLOSED)?;
        (point.deck == Layout::ROOF).then_some((point, height))
    }

    /// The highest floor under a point, and its height. Nobody falls through the roof: where there is no floor on it,
    /// they get to the closest one.
    pub(crate) fn floor_below(&self, pos: Vec3, gates: Gates) -> Option<(NavPoint, f32)> {
        let height =
            self.roof.as_ref().and_then(|roof| roof.at(pos.xy())).map(|(height, _)| height);
        if height.is_some_and(|height| pos.z > height - 0.3) {
            let exact = self.roof_floor(pos.xy());
            return exact.or_else(|| self.nav.nearest_below(pos, Layout::ROOF));
        }
        self.nav.floor_below(pos, gates)
    }

    /// For someone who hangs beside the hull: how high the wall is there, and where they get onto the roof.
    pub(crate) fn way_up(&self, pos: Vec2) -> (f32, Option<NavPoint>) {
        let rim = Layout::deck_z(Layout::ROOF);
        let Some(roof) = &self.roof else { return (rim, None) };
        let near = shapes::nearest(&self.layout.outline, pos);
        let mut height = rim;
        let mut found = None;
        let mut steep = 0.0;
        for i in 0.. {
            let depth = 0.02 + i as f32 * LOOK;
            if depth - steep > BESIDE || found.is_some() && depth > ONTO {
                break;
            }
            let at = near.at - near.normal * depth;
            let Some((here, normal)) = roof.at(at) else { break };
            if depth < WALL_THICKNESS + LOOK && found.is_none() {
                height = height.max(here);
            }
            match self.roof_floor(at) {
                Some((point, _)) => found = Some(point),
                None if found.is_some() => break,
                None if normal.z < RoofFace::STEEPEST.cos() => steep = depth,
                None => {}
            }
        }
        (height, found)
    }
}

impl World {
    /// On the roof of a ship, or on something on it.
    pub fn is_on_roof(&self, person: Entity) -> bool {
        self.entities.places.get(person).is_some_and(|place| place.deck == Layout::ROOF)
    }

    /// What people on the roof can't look over. `eyes` is how high theirs are, compared to the ship.
    pub(crate) fn roof_blocks(&self, on: Entity, eyes: f32) -> Vec<Block> {
        let Some(roof) = &self.entities.structures[on].roof else { return Vec::new() };
        let wall = |shape| Block { shape, kind: BlockKind::Wall };
        let high =
            |face: &&RoofFace| face.side && face.corners.iter().any(|corner| corner.z > eyes);
        let sides = roof.faces().iter().filter(high);
        let sides =
            sides.map(|face| Slat::between(face.corners[0].xy(), face.corners[1].xy(), 0.02));
        let items = roof
            .items()
            .iter()
            .filter(|item| item.top > eyes && item.shape.half.min_element() * 2.0 > NARROW);
        sides.chain(items.map(|item| item.shape)).map(wall).collect()
    }

    /// Eyes of someone who stands there, compared to what they are on.
    pub(crate) fn eyes_at(&self, place: Place) -> f32 {
        self.entities.structures[place.on].nav.height(place.point()) + EYES
    }

    /// What happens to someone on the roof at `edge` who goes on to `goal`, where they can't walk. `None` if something
    /// is in the way, and otherwise where they get to below. Those who go over the rim are `Fall::Out`.
    pub(crate) fn over_roof_edge(&self, edge: Place, goal: Vec2) -> Option<(Place, Fall)> {
        let structure = &self.entities.structures[edge.on];
        let (roof, z) = (structure.roof.as_ref()?, structure.nav.height(edge.point()));
        let ahead = (goal - edge.pos).normalize_or_zero();
        // Down a steep slope, or as high as it is here, where something further ahead keeps bodies away.
        let slopes = roof.at(goal).is_some_and(|(_, normal)| {
            normal.z < RoofFace::STEEPEST.cos() && normal.xy().dot(ahead) > 0.0
        });
        let lowest = if slopes { z + MAX_STEP } else { z - MAX_STEP - 1e-3 };
        if roof.top_at(goal).is_some_and(|top| top > lowest) {
            return None;
        }
        let mut steep = 0.0;
        for i in 1.. {
            let far = i as f32 * LOOK;
            if far - steep > BESIDE {
                break;
            }
            let at = edge.pos + ahead * far;
            let (Some((_, normal)), Some(top)) = (roof.at(at), roof.top_at(at)) else {
                return Some((Place { pos: at, ..edge }, Fall::Out(ahead)));
            };
            if top > z + MAX_STEP {
                break;
            }
            if let Some((point, height)) = self.entities.structures[edge.on].roof_floor(at) {
                return (height < z).then_some((edge.at(point), Fall::Onto(z - height)));
            }
            if normal.z < RoofFace::STEEPEST.cos() {
                steep = far;
            }
        }
        None
    }

    /// Where someone on the roof gets by climbing over what is in the way in this direction, if something is.
    fn way_over(&self, person: Entity, dir: Vec2) -> Option<Place> {
        let from = self.entities.places[person];
        let dir = dir.try_normalize().filter(|_| from.deck == Layout::ROOF)?;
        let structure = &self.entities.structures[from.on];
        let start = structure.nav.walk(from.point(), dir * 0.3, Gates::CLOSED);
        let went = (start.pos - from.pos).dot(dir);
        if went > 0.2 {
            return None;
        }
        let mut blocked = false;
        for i in 1..(ACROSS / LOOK) as usize {
            let at = from.pos + dir * (went.max(0.0) + i as f32 * LOOK);
            match structure.roof_floor(at) {
                // Not right at the edge.
                Some(_) if blocked => {
                    let further = structure.roof_floor(at + dir * 0.2);
                    let (point, _) = further.or_else(|| structure.roof_floor(at))?;
                    return Some(from.at(point));
                }
                Some(_) => {}
                // Those on outer stairs are still beside the roof.
                None if structure.roof.as_ref()?.at(at).is_none() => {
                    if blocked || i as f32 * LOOK > OUTER_WIDTH {
                        return None;
                    }
                }
                None => blocked = true,
            }
        }
        None
    }

    /// Could someone on the roof climb onto or over something beside them?
    pub fn can_climb_up(&self, person: Entity) -> bool {
        self.is_on_roof(person)
            && self.in_control(person)
            && !self.is_climbing(person)
            && (0..8).any(|i| {
                let dir = Vec2::from_angle(i as f32 * std::f32::consts::FRAC_PI_4);
                self.way_over(person, dir).is_some()
            })
    }

    /// Climbs over what is in front of someone on the roof. Returns whether there is something.
    pub(crate) fn climb_up(&mut self, person: Entity, movement: Vec2) -> bool {
        let body = &self.entities.bodies[person];
        if body.in_air() || body.climb.is_some() {
            return false;
        }
        let ahead = if movement.length() > 0.1 { movement } else { Vec2::from_angle(body.facing) };
        let Some(to) = self.way_over(person, ahead) else { return false };
        self.free_a_hand(person);
        self.scramble(person, to);
        true
    }

    /// Starts getting to another place on the roof, over what is in between.
    pub(crate) fn scramble(&mut self, person: Entity, to: Place) {
        let z = self.feet_z(person);
        let from = self.entities.places[person];
        let body = &mut self.entities.bodies[person];
        let ahead = (to.pos - from.pos).normalize_or(Vec2::from_angle(body.facing));
        body.climb = Some(Climb { z, out: -ahead, into: Some(to) });
        body.rise = 0.0;
        self.hover(person, from, z);
    }

    /// One tick of getting onto the roof, or over something on it: up, across, and down. Returns whether they are
    /// there.
    pub(crate) fn go_over(&mut self, person: Entity, climb: Climb, to: Place, step: f32) -> bool {
        let from = self.entities.places[person];
        let structure = &self.entities.structures[to.on];
        let floor = structure.nav.height(to.point());
        let (way, left) = (to.pos - from.pos).normalize_and_length();
        let above = |far: f32| {
            let at = from.pos + way * far.min(left);
            structure.roof.as_ref().and_then(|roof| roof.top_at(at)).unwrap_or(floor)
        };
        let highest = (0..=9).map(|i| above(i as f32 * LOOK)).fold(floor, f32::max);
        let mut z = climb.z;
        let mut pos = from.pos;
        if z < highest - 0.02 && left > 1e-3 {
            z = (z + step).min(highest);
        } else if left > 1e-3 {
            pos += way * step.min(left);
        } else {
            z = if z > floor { (z - step).max(floor) } else { (z + step).min(floor) };
        }
        if pos == from.pos && z == climb.z {
            move_to(self, person, to);
            let body = &mut self.entities.bodies[person];
            (body.climb, body.height, body.rise, body.vel) = (None, 0.0, 0.0, Vec2::ZERO);
            return true;
        }
        self.hover(person, Place { pos, ..from }, z);
        self.entities.bodies[person].climb = Some(Climb { z, ..climb });
        false
    }

    /// Knocks down whoever stands on the roof or the outer stairs of a ship that hit something.
    pub(crate) fn shake_roof(&mut self, ship: Entity, push: impl Fn(Vec2) -> Vec2) {
        let standing = (&self.entities.bodies, &self.entities.places).join();
        let standing =
            standing.filter(|(_, (body, place))| place.on == ship && !body.is_overboard());
        let standing: Vec<(Entity, Vec2, bool)> = standing
            .filter(|(person, _)| self.is_outside_ship(*person))
            .map(|(person, (Body { crouching, .. }, place))| (person, push(place.pos), *crouching))
            .collect();
        for (person, push, braced) in standing {
            if push.length() > BALANCE[usize::from(braced)] {
                self.knock_down(person, push, 0.15 * push.length());
            }
        }
    }
}

/// People on the roof are knocked down by more than this, in metres per second, and braced ones by more than that.
const BALANCE: [f32; 2] = [3.0, 5.0];
