//! What lights the void of Maintenance Access: big lamps along its edge, far from each other, and small ones with coloured
//! markers where streets reach it. Worked out again from the sector, as it never changes and isn't in the world.

use std::f32::consts::FRAC_PI_2;

use glam::{Quat, Vec2, Vec3, vec2, vec3};
use sim::{Cell, Dock, Frame, Passages, Rect, Rng, Slat, Street, World};

use crate::{
    passages::{STREETS, TOP},
    scene::{Instance, LAMP_COLOR, Layer, Light, Scene, VIEW_DISTANCE, instance, tumbling},
    street_lamps::power,
};

/// At least this far between the big lamps, in metres. In between it is dark.
const BIG_APART: f32 = 75.0;
/// From them to openings and docks, which have lights of their own.
const BIG_TO_OPENING: f32 = 9.0;
/// The edge is cut into pieces that are at most this long, with room for one lamp each.
const PIECE: f32 = 12.0;
/// How much of the light of lamps comes back from everything around. See `lamp_light` in scene.wgsl.
const BOUNCE: f32 = 0.1;

const METAL: Vec3 = vec3(0.24, 0.25, 0.26);
const WARM: Vec3 = vec3(1.0, 0.95, 0.84);
const WHITE: Vec3 = vec3(0.86, 0.93, 1.0);
/// Of markers at docks. Those at other openings are white. Red, amber and green are only for doors.
const BLUE: Vec3 = vec3(0.16, 0.42, 1.0);
/// Glass without light.
const DARK: Vec3 = vec3(0.1, 0.11, 0.12);

/// How much of it still works. Nobody has looked after these for a long time.
#[derive(Clone, Copy, PartialEq)]
enum State {
    Missing,
    Dead,
    /// With how often it flickers, see `power`.
    Lit(f32),
}

impl State {
    fn any(rng: &mut Rng, is_unlit: bool) -> Self {
        let (luck, fault) = (rng.unit(), rng.range(0.2, 1.0));
        match luck {
            ..0.12 => Self::Missing,
            ..0.25 => Self::Dead,
            _ if is_unlit => Self::Dead,
            ..0.33 => Self::Lit(fault),
            _ => Self::Lit(0.0),
        }
    }

    /// The colour and layer of its glass.
    fn glass(self, color: Vec3) -> (Vec3, Layer) {
        match self {
            Self::Lit(_) => (color, Layer::OutsideGlow),
            Self::Missing | Self::Dead => (DARK, Layer::Outside),
        }
    }

    fn fault(self) -> f32 {
        if let Self::Lit(fault) = self { fault } else { 0.0 }
    }
}

/// A flat panel on an arm, which stands on the edge of what is solid and shines over the void.
struct Panel {
    /// On the edge.
    at: Vec2,
    /// Towards the void.
    out: Vec2,
    /// Width and height.
    size: Vec2,
    /// From the edge to its middle, and how far that is above `TOP`.
    reach: f32,
    up: f32,
    color: Vec3,
    state: State,
}

impl Panel {
    /// In the world. What glows is `Layer::OutsideGlow`.
    fn parts(&self) -> Vec<Instance> {
        /// Up a bit, so that the camera sees the glass.
        const TILT: f32 = 0.35;
        const THICK: f32 = 0.16;
        let turn = Quat::from_rotation_z(self.out.to_angle() - FRAC_PI_2);
        let tilted = turn * Quat::from_rotation_x(TILT);
        let edge = self.at.extend(TOP);
        let middle = edge + turn * vec3(0.0, self.reach, self.up);
        let arm = self.size.x * 0.12;
        let on_edge = |at, size| tumbling(edge + turn * at, size, turn, METAL, Layer::Outside);
        let on_panel = |y: f32, size: Vec3, color, layer| {
            tumbling(middle + tilted * vec3(0.0, y, 0.0), size, tilted, color, layer)
        };
        let glass = self.size * 0.9;
        let (color, layer) = self.state.glass(self.color);
        vec![
            on_edge(vec3(0.0, -arm, self.up * 0.5), vec3(arm, arm, self.up + arm)),
            on_edge(vec3(0.0, self.reach * 0.5 - arm, self.up), vec3(arm, self.reach, arm)),
            on_panel(0.0, vec3(self.size.x, THICK, self.size.y), METAL, Layer::Outside),
            on_panel(THICK * 0.5, vec3(glass.x, 0.04, glass.y), color, layer),
        ]
    }
}

/// Something that gives off light, in the world.
struct Fixture {
    at: Vec2,
    light: Option<Light>,
    parts: Vec<Instance>,
    /// How often it flickers, or 0.
    fault: f32,
}

/// All of them in a sector.
pub struct VoidLights(Vec<Fixture>);

impl VoidLights {
    pub fn new(map: &Passages, world: &World) -> Self {
        /// For random numbers of their own.
        const PURPOSE: u64 = 0x_4C16 << 32;
        let seed = world.sector().seed;
        let mut all = big_lamps(map);
        for (i, opening) in map.streets.openings.iter().enumerate() {
            let mut rng = Rng::of(seed, PURPOSE | i as u64);
            let Some(street) = map.streets.streets.iter().find(|s| s.ends[1] == *opening) else {
                continue;
            };
            let dock = map.streets.docks.iter().find(|dock| dock.opening == *opening);
            // At some places nothing works anymore.
            let is_unlit = rng.unit() < 0.12;
            let place = Place { world, street, dock, is_unlit };
            place.add_lamp(&mut rng, &mut all);
            match dock {
                Some(dock) => place.add_edge_markers(map, dock, &mut rng, &mut all),
                None => place.add_markers(&mut rng, &mut all),
            }
        }
        Self(all)
    }
}

/// Where a street reaches the void.
struct Place<'a> {
    world: &'a World,
    street: &'a Street,
    dock: Option<&'a Dock>,
    is_unlit: bool,
}

impl Place<'_> {
    /// Out of the street.
    fn out(&self) -> Vec2 {
        let [from, to] = self.street.ends;
        self.dock.map_or((to - from).normalize(), |dock| dock.platform.along.perp())
    }

    /// The wall beside the opening, `beside` metres from its side: where it is, and which way it faces. To the left if that
    /// is above 0.
    fn wall(&self, beside: f32) -> Option<(Vec2, Vec2)> {
        /// Look from as far in front of it as this, and as far.
        const BEFORE: f32 = 2.5;
        const REACH: f32 = 7.0;
        let out = self.out();
        let off = (self.street.width * 0.5 + beside.abs()) * beside.signum();
        let from = self.street.ends[1] + out * BEFORE + out.perp() * off;
        wall_at(self.world, from, -out, REACH)
    }

    fn add_lamp(&self, rng: &mut Rng, all: &mut Vec<Fixture>) {
        let state = State::any(rng, self.is_unlit);
        if state == State::Missing {
            return;
        }
        let beside = if self.dock.is_some() { 1.0 } else { 1.3 };
        let side = if rng.unit() < 0.5 { 1.0 } else { -1.0 };
        let Some((at, out)) = self.wall(beside * side).or_else(|| self.wall(-beside * side)) else {
            return;
        };
        let (size, range, strength) = match self.dock {
            Some(_) => (vec2(1.5, 0.75), 24.0, 0.75),
            None => (vec2(0.95, 0.5), 15.0, 0.55),
        };
        let reach = size.x * 0.4;
        let panel = Panel { at, out, size, reach, up: size.y * 0.5, color: WHITE, state };
        let light = Light {
            pos: (at + out * 1.4).extend(TOP + 0.8),
            range,
            color: WHITE * strength,
            turn: BOUNCE,
        };
        all.push(Fixture {
            at,
            light: (state != State::Dead).then_some(light),
            parts: panel.parts(),
            fault: state.fault(),
        });
    }

    /// One on each side, on top of the wall.
    fn add_markers(&self, rng: &mut Rng, all: &mut Vec<Fixture>) {
        for side in [-0.35, 0.35] {
            let state = State::any(rng, self.is_unlit);
            if let Some((at, out)) = self.wall(side) {
                let shape =
                    Slat { middle: at - out * 0.14, along: out.perp(), half: Vec2::splat(0.14) };
                all.extend(marker(&shape, [TOP, TOP + 0.14], WHITE, state));
            }
        }
    }

    /// Along the edges of the platform of a dock, where there is nothing beside it. They are almost flat, as people walk over them.
    fn add_edge_markers(&self, map: &Passages, dock: &Dock, rng: &mut Rng, all: &mut Vec<Fixture>) {
        const APART: f32 = 1.6;
        /// The sides of the edge.
        const HALF: Vec2 = vec2(0.2, 0.08);
        let Slat { middle, along, half } = dock.platform;
        let out = along.perp();
        // Each edge with its middle, where it goes, half of its length, and what is outside of it.
        let edges = [
            (middle + out * half.y, along, half.x, out),
            (middle + along * half.x, out, half.y, along),
            (middle - along * half.x, out, half.y, -along),
        ];
        for (middle, along, half, out) in edges {
            let count = (half * 2.0 / APART).round();
            for i in 0..count as usize {
                let at = middle + along * ((i as f32 + 0.5) / count * 2.0 - 1.0) * half;
                let state = State::any(rng, self.is_unlit);
                if map.cells.at(at + out * 0.5) == Cell::Void {
                    // A bit further than the platform, so that it also shows from the side.
                    let shape = Slat { middle: at - out * (HALF.y - 0.04), along, half: HALF };
                    all.extend(marker(&shape, [STREETS - 0.12, STREETS + 0.04], BLUE, state));
                }
            }
        }
    }
}

/// A small light, or what is left of it.
fn marker(shape: &Slat, [from, to]: [f32; 2], color: Vec3, state: State) -> Option<Fixture> {
    let (color, layer) = state.glass(color);
    let size = (shape.half * 2.0).extend(to - from);
    let part = instance(shape.middle.extend(from), size, shape.along.to_angle(), color, layer);
    (state != State::Missing).then(|| Fixture {
        at: shape.middle,
        light: None,
        parts: vec![part],
        fault: state.fault(),
    })
}

/// The closest wall of any streets, and which way it faces.
fn wall_at(world: &World, from: Vec2, dir: Vec2, reach: f32) -> Option<(Vec2, Vec2)> {
    let entities = &world.entities;
    let mut found: Option<(f32, Vec2)> = None;
    for (on, structure) in entities.structures.iter() {
        let Some(tunnels) = &structure.tunnels else { continue };
        let frame = &entities.frames[on];
        let start = frame.to_local(from.extend(0.0)).truncate();
        let way = frame.turn_to_local(dir);
        let end = start + way * reach;
        for i in tunnels.near(Rect { min: start.min(end), max: start.max(end) }) {
            let wall = &tunnels.walls[i];
            let Some(far) = wall.raycast(start, way).filter(|far| *far < reach) else { continue };
            if found.is_none_or(|(closest, _)| far < closest) {
                let out = wall.along.perp();
                found =
                    Some((far, frame.turn_to_world(if out.dot(way) > 0.0 { -out } else { out })));
            }
        }
    }
    found.map(|(far, out)| (from + dir * far, out))
}

/// Rather in the middle of long walls than between corners.
fn big_lamps(map: &Passages) -> Vec<Fixture> {
    /// In front of the edge, and how high.
    const LIGHT: Vec2 = vec2(3.0, 0.8);
    let edges = map.cells.edges();
    let pieces: Vec<(f32, Vec2, Vec2)> = edges
        .iter()
        .flat_map(|([from, to], out)| {
            let length = from.distance(*to);
            let count = (length / PIECE).ceil();
            let middle = move |i: usize| from.lerp(*to, (i as f32 + 0.5) / count);
            (0..count as usize).map(move |i| (length / count, middle(i), *out))
        })
        .collect();
    let mut all: Vec<Fixture> = Vec::new();
    for shortest in [8.0, 3.9] {
        for &(_, at, out) in pieces.iter().filter(|(length, ..)| *length > shortest) {
            let streets = &map.streets;
            let is_free = all.iter().all(|other| other.at.distance(at) > BIG_APART)
                && streets.openings.iter().all(|pos| pos.distance(at) > BIG_TO_OPENING)
                && streets.docks.iter().all(|d| d.platform.distance(at) > BIG_TO_OPENING);
            if is_free {
                let size = vec2(3.4, 1.7);
                let panel = Panel {
                    at,
                    out,
                    size,
                    reach: 1.1,
                    up: 0.9,
                    color: WARM,
                    state: State::Lit(0.0),
                };
                let light = Light {
                    pos: (at + out * LIGHT.x).extend(LIGHT.y),
                    range: 75.0,
                    color: LAMP_COLOR * 2.0,
                    turn: BOUNCE,
                };
                all.push(Fixture { at, light: Some(light), parts: panel.parts(), fault: 0.0 });
            }
        }
    }
    all
}

impl Scene {
    /// `time` is the clock of the world, for those that flicker.
    pub fn add_void_lights(&mut self, lights: &VoidLights, base: &Frame, eye: Vec3, time: f32) {
        let eye = base.to_world(eye).truncate();
        let to_scene = base.rotation().inverse();
        for fixture in &lights.0 {
            let power = power(fixture.fault, time);
            if let Some(light) = &fixture.light {
                let (pos, color) = (base.to_local(light.pos), light.color * power);
                self.lamps.push(Light { pos, color, ..*light });
            }
            if fixture.at.distance(eye) < VIEW_DISTANCE {
                self.solid_cubes.extend(fixture.parts.iter().map(|part| {
                    let rotation = to_scene * Quat::from_array(part.rotation);
                    let pos = base.to_local(part.pos);
                    Instance {
                        pos,
                        rotation: rotation.to_array(),
                        color: part.color * power,
                        ..*part
                    }
                }));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use sim::{Biome, World};

    use super::*;

    #[test]
    fn big_lamps_are_over_the_void_and_far_apart() {
        let mut world = World::demo(1);
        world.change_biome(Biome::MaintenanceAccess);
        let found = big_lamps(&Passages::new(world.sector()));
        assert!(found.len() > 10, "{}", found.len());
        for (i, lamp) in found.iter().enumerate() {
            let at = lamp.light.as_ref().unwrap().pos.truncate();
            assert!(world.entities.obstacles.values().all(|o| !o.shape.contains(at)), "{at}");
            assert!(found[..i].iter().all(|other| other.at.distance(lamp.at) > BIG_APART));
        }
    }

    #[test]
    fn most_openings_have_lights_beside_them_and_some_are_broken() {
        let (mut places, mut lamps, mut markers, mut dead, mut flickering) = (0, 0, 0, 0, 0);
        for seed in 1..=4 {
            let mut world = World::demo(seed);
            world.change_biome(Biome::MaintenanceAccess);
            let map = Passages::new(world.sector());
            let lights = VoidLights::new(&map, &world).0;
            let small = &lights[big_lamps(&map).len()..];
            places += map.streets.openings.len();
            for one in small {
                let is_marker = one.parts.len() == 1;
                let works =
                    one.parts.iter().any(|part| part.layer == Layer::OutsideGlow as u8 as f32);
                lamps += usize::from(!is_marker);
                markers += usize::from(is_marker);
                dead += usize::from(!works);
                flickering += usize::from(one.fault > 0.0);
                assert!(is_marker || works == one.light.is_some());
                // Nothing stands in the way, apart from what is flat.
                let is_flat = one.parts.iter().all(|part| part.pos.z < STREETS);
                let blocks = |street: &Street| {
                    Slat::between(street.ends[0], street.ends[1], street.width).contains(one.at)
                };
                assert!(is_flat || !map.streets.streets.iter().any(blocks), "{seed}: {}", one.at);
            }
            // Where there are more, those that are furthest away get lost.
            for opening in &map.streets.openings {
                let reaches =
                    |light: &&Light| light.pos.truncate().distance(*opening) < light.range;
                let count = lights.iter().filter_map(|one| one.light.as_ref()).filter(reaches);
                let count = count.count();
                assert!(count <= crate::scene::MAX_LIGHTS, "{seed}: {count} at {opening}");
            }
        }
        println!(
            "{places} places, {lamps} lamps, {markers} markers, {dead} dead, {flickering} flickering"
        );
        // About one in eight is missing.
        assert!(lamps * 10 > places * 8, "{lamps} of {places}");
        let share = dead as f32 / (lamps + markers) as f32;
        assert!((0.1..0.4).contains(&share), "{share}");
        assert!(flickering > 0);
    }
}
