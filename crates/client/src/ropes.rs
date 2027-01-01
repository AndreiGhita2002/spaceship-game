//! Draws the ropes of climbers, and their hooks. Placeholders.

use glam::{Quat, Vec3, vec3};
use sim::{Entity, World};

use crate::scene::{Instance, Layer, tumbling};

const ROPE: Vec3 = vec3(0.95, 0.55, 0.15);
const HOOK: Vec3 = vec3(0.75, 0.75, 0.8);
const THICKNESS: f32 = 0.035;
/// Pieces of the part that hangs loose.
const PIECES: usize = 8;

/// The rope of someone, in the space of what it is on. `to` is where it is tied to them.
pub fn boxes(world: &World, person: Entity, to: Vec3, layer: Layer) -> Vec<Instance> {
    let Some(rope) = world.entities.ropes.get(person) else { return Vec::new() };
    let Some(last) = rope.hooks.last() else { return Vec::new() };
    let mut boxes = Vec::new();
    let mut piece = |from: Vec3, to: Vec3| {
        let way = to - from;
        let turn = Quat::from_rotation_arc(Vec3::Z, way.normalize_or(Vec3::Z));
        let size = vec3(THICKNESS, THICKNESS, way.length() + THICKNESS * 0.5);
        boxes.push(tumbling(from.midpoint(to), size, turn, ROPE, layer));
    };
    // The ends of hooks, clear of the wall.
    let eye = |hook: &sim::Hook| hook.at + (hook.out * 0.08).extend(0.0);
    rope.hooks.windows(2).for_each(|pair| piece(eye(&pair[0]), eye(&pair[1])));
    let from = eye(last);
    // The more slack there is, the lower it hangs.
    let sag = match rope.caught {
        Some(caught) => {
            let slack = (caught.length - last.at.distance(to)).max(0.0);
            (slack * from.distance(to)).sqrt().min(1.5) * 0.6
        }
        None => 0.12 * from.distance(to),
    };
    let point = |i: usize| {
        let t = i as f32 / PIECES as f32;
        from.lerp(to, t) - Vec3::Z * sag * 4.0 * t * (1.0 - t)
    };
    (0..PIECES).for_each(|i| piece(point(i), point(i + 1)));
    for hook in &rope.hooks {
        let turn = Quat::from_rotation_z(hook.out.to_angle());
        let at = hook.at + (hook.out * 0.04).extend(0.0);
        boxes.push(tumbling(at, vec3(0.12, 0.1, 0.1), turn, HOOK, layer));
    }
    boxes
}
