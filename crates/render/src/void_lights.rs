//! What lights the void of Maintenance Access: big lamps along its edge, far from each other. Worked out again from the
//! sector, as it never changes and isn't in the world.

use std::f32::consts::FRAC_PI_2;

use glam::{Quat, Vec2, Vec3, vec2, vec3};
use sim::{Frame, Passages};

use crate::{
    passages::TOP,
    scene::{Instance, LAMP_COLOR, Layer, Light, Scene, VIEW_DISTANCE, tumbling},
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
        vec![
            on_edge(vec3(0.0, -arm, self.up * 0.5), vec3(arm, arm, self.up + arm)),
            on_edge(vec3(0.0, self.reach * 0.5 - arm, self.up), vec3(arm, self.reach, arm)),
            on_panel(0.0, vec3(self.size.x, THICK, self.size.y), METAL, Layer::Outside),
            on_panel(THICK * 0.5, vec3(glass.x, 0.04, glass.y), self.color, Layer::OutsideGlow),
        ]
    }
}

/// Something that gives off light, in the world.
struct Fixture {
    at: Vec2,
    light: Option<Light>,
    parts: Vec<Instance>,
}

/// All of them in a sector.
pub struct VoidLights(Vec<Fixture>);

impl VoidLights {
    pub fn new(map: &Passages) -> Self {
        Self(big_lamps(map))
    }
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
                let panel = Panel { at, out, size, reach: 1.1, up: 0.9, color: WARM };
                let light = Light {
                    pos: (at + out * LIGHT.x).extend(LIGHT.y),
                    range: 75.0,
                    color: LAMP_COLOR * 2.0,
                    turn: BOUNCE,
                };
                all.push(Fixture { at, light: Some(light), parts: panel.parts() });
            }
        }
    }
    all
}

impl Scene {
    pub fn add_void_lights(&mut self, lights: &VoidLights, base: &Frame, eye: Vec3) {
        let eye = base.to_world(eye).truncate();
        let to_scene = base.rotation().inverse();
        for fixture in &lights.0 {
            if let Some(light) = &fixture.light {
                self.lamps.push(Light { pos: base.to_local(light.pos), ..*light });
            }
            if fixture.at.distance(eye) < VIEW_DISTANCE {
                self.solid_cubes.extend(fixture.parts.iter().map(|part| {
                    let rotation = to_scene * Quat::from_array(part.rotation);
                    let pos = base.to_local(part.pos);
                    Instance { pos, rotation: rotation.to_array(), ..*part }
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
}
