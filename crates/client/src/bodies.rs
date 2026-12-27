//! Makes bodies move smoothly, and turns them into boxes. Where the bones are is up to the sim; this
//! only adds what doesn't matter for the game.

use std::collections::BTreeMap;

use glam::{Mat3, Quat, Vec2, Vec3, vec3};
use sim::{Anatomy, BodyPlan, Entity, Limb, Parts, PlayerId, Pose, Role, World};

use crate::scene::{Instance, Layer, held_item, tumbling};

/// How a body was drawn last, relative to where it is and where it looks.
struct Settling {
    height: f32,
    tilt: Quat,
    ends: Vec<Vec3>,
}

/// So that bodies ease into another posture, like when they start to crawl.
#[derive(Default)]
pub struct Motions(BTreeMap<Entity, Settling>);

impl Motions {
    /// The pose to draw. `now` is as in `World::pose`, and `hurt` is 0..1.
    pub fn pose(&mut self, world: &World, person: Entity, now: f32, hurt: f32, dt: f32) -> Pose {
        let entities = &world.entities;
        let body = &entities.bodies[person];
        let mut pose = world.pose(person, now);
        let ground = pose.floor + body.height;
        let yaw = Quat::from_rotation_z(body.facing);
        let feet = &entities.feet[person].0;

        let to_body = |pivot: Vec3, end: Vec3| yaw.inverse() * (end - pivot);
        let target = Settling {
            height: pose.pivot.z - ground,
            tilt: yaw.inverse() * pose.turn,
            ends: pose.ends.iter().map(|end| to_body(pose.pivot, *end)).collect(),
        };
        let Some(last) = self.0.get_mut(&person).filter(|last| last.ends.len() == feet.len())
        else {
            self.0.insert(person, target);
            return pose;
        };
        let ease = |speed: f32| 1.0 - (-dt * speed).exp();
        let speed = if world.alive(person) { 14.0 } else { 7.0 };
        last.height += (target.height - last.height) * ease(speed);
        last.tilt = last.tilt.slerp(target.tilt, ease(speed)).normalize();
        for (i, (last, target)) in last.ends.iter_mut().zip(&target.ends).enumerate() {
            // What stands on the floor must not slide.
            let speed = if feet[i].is_some() { 60.0 } else { 18.0 };
            *last = last.lerp(*target, ease(speed));
        }

        let lift = last.height - target.height;
        pose.pivot.z += lift;
        pose.hold.z += lift;
        pose.turn = yaw * last.tilt;
        for (i, end) in pose.ends.iter_mut().enumerate() {
            if feet[i].is_none() {
                *end = pose.pivot + yaw * last.ends[i];
            }
        }
        if world.alive(person) {
            // Breathing, each in their own time.
            let time = (world.tick as f32 + now) * sim::DT + person.0 as f32;
            pose.pivot.z += (time * 1.8).sin() * 0.006;
            pose.turn *= Quat::from_rotation_y((time * 1.8).sin() * 0.012 - hurt * 0.2);
        }
        pose
    }

    /// Forgets those who are gone.
    pub fn tidy(&mut self, world: &World) {
        self.0.retain(|person, _| world.entities.bodies.has(*person));
    }
}

/// How to draw a body.
#[derive(Clone, Copy)]
pub struct Look {
    pub color: Vec3,
    pub layer: Layer,
}

impl Look {
    /// `hurt` is 0..1 and flashes white.
    pub fn new(player: Option<PlayerId>, layer: Layer, alive: bool, hurt: f32) -> Self {
        let color = player.map_or(vec3(0.75, 0.1, 0.08), crew_color);
        let color = if alive { color } else { color * 0.45 };
        Self { color: color.lerp(Vec3::splat(1.5), hurt), layer }
    }
}

/// Boxes for all bones. `sides` is what is to the left of the body, and of its legs.
pub fn boxes(plan: &BodyPlan, limbs: &[Limb], sides: [Vec3; 2], look: Look) -> Vec<Instance> {
    let mut boxes = Vec::new();
    for limb in limbs {
        let part = &plan.parts[limb.part];
        let side = sides[usize::from(part.role == Role::Leg)];
        let shade = match part.role {
            Role::Rigid if limb.part == 0 => 1.0,
            Role::Rigid => 0.8,
            Role::Leg => 0.55,
            Role::Arm => 0.7,
        };
        let color = look.color * shade;
        for (i, (ends, bone)) in limb.points.windows(2).zip(&part.bones).enumerate() {
            let size = bone.width.extend(ends[0].distance(ends[1]));
            let turn = along(ends[1] - ends[0], side);
            let color = color * (1.0 - 0.12 * i as f32);
            boxes.push(tumbling(ends[0].midpoint(ends[1]), size, turn, color, look.layer));
        }
        if part.end != Vec3::ZERO
            && let [.., before, tip] = limb.points[..]
        {
            // Feet stay level, and point where the body looks.
            let forward = side.cross(Vec3::Z).truncate().normalize_or(Vec2::X);
            let turn = match part.role {
                Role::Leg if (before - tip).normalize_or(Vec3::Z).z > 0.5 => {
                    Quat::from_rotation_z(forward.to_angle())
                }
                Role::Leg => along(before - tip, side),
                _ => along(tip - before, side),
            };
            let ahead =
                turn * Vec3::X * part.end.x * if part.role == Role::Leg { 0.25 } else { 0.0 };
            boxes.push(tumbling(tip + ahead, part.end, turn, color * 0.7, look.layer));
        }
    }
    boxes
}

/// Turns z towards `dir`, and keeps y to the side.
fn along(dir: Vec3, side: Vec3) -> Quat {
    let z = dir.normalize_or(Vec3::Z);
    // Bones that point sideways have the same width both ways.
    let side = if z.dot(side).abs() > 0.95 { z.any_orthonormal_vector() } else { side };
    let x = side.cross(z).normalize();
    Quat::from_mat3(&Mat3::from_cols(x, z.cross(x), z))
}

/// Someone, with whatever they hold.
pub fn person(world: &World, person: Entity, pose: &Pose, look: Look) -> Vec<Instance> {
    let entities = &world.entities;
    let (plan, parts) = (&entities.anatomies[person], &entities.parts[person]);
    let facing = entities.bodies[person].facing;
    let yaw = Quat::from_rotation_z(facing);
    let hips = pose.hips * Vec3::Y;
    let sides = [yaw * Vec3::Y, hips.with_z(0.0).normalize_or(Vec3::Y)];
    let mut all = boxes(plan, &pose.limbs(plan, parts), sides, look);
    let Some(crew) = entities.crews.get(person).filter(|_| world.alive(person)) else {
        return all;
    };
    if let Some(item) = crew.held() {
        let (size, color) = held_item(item);
        // Guns jump back when they shoot, and point down while they are loaded.
        let (mut back, mut up) = (0.0, 0.0);
        if let Some(gun) = item.gun() {
            let ready_in = crew.shooting.ready_at as f32 - world.tick as f32;
            let since = gun.pause - ready_in * sim::DT;
            if crew.shooting.shots() > 0 && since >= 0.0 {
                let kick = (gun.kick * 1.4).min(0.6) * (-since * 16.0).exp();
                (back, up) = (kick * 0.35, kick);
            }
            if crew.shooting.reloading.is_some() {
                up -= 0.7;
            }
        }
        let turn = yaw * Quat::from_rotation_y(-up);
        let pos = pose.hold + turn * Vec3::X * (size.x * 0.25 - back);
        all.push(tumbling(pos, size, turn, color, look.layer));
    }
    if let Some(piece) = crew.carrying
        && let Some(what) = entities.pieces.get(piece)
    {
        let (plan, parts) = (&entities.anatomies[piece], &entities.parts[piece]);
        let turn = yaw * Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let limbs = what.limbs(plan, parts, pose.hold, turn);
        let look = Look::new(what.player, look.layer, true, 0.0);
        all.extend(boxes(plan, &limbs, [Vec3::Z; 2], look));
    }
    all
}

/// Something that came off.
pub fn piece(world: &World, piece: Entity, now: f32, layer: Layer) -> Vec<Instance> {
    let entities = &world.entities;
    let Some(limbs) = world.piece_limbs(piece, now) else { return Vec::new() };
    let look = Look::new(entities.pieces[piece].player, layer, true, 0.0);
    boxes(&entities.anatomies[piece], &limbs, [Vec3::Z; 2], look)
}

/// The resting body from the front, for the HUD: lines from joint to tip, sideways and up in metres,
/// with their thickness. In the order of the parts.
pub fn outline(plan: &Anatomy) -> Vec<Vec<(Vec2, Vec2, f32)>> {
    // Creatures that are longer than high are clearer from above.
    let from_above = plan.parts.iter().map(|part| part.joint.z).fold(0.0, f32::max) < 0.8;
    let flat = |p: Vec3| if from_above { Vec2::new(-p.y, p.x) } else { Vec2::new(-p.y, p.z) };
    let limbs = Pose::rest(plan).limbs(plan, &Parts::whole(plan));
    let lines = |limb: &Limb| {
        let bones = limb.points.windows(2).zip(&plan.parts[limb.part].bones);
        bones.map(|(ends, bone)| (flat(ends[0]), flat(ends[1]), bone.width.y)).collect()
    };
    limbs.iter().map(lines).collect()
}

/// So that players can tell each other apart.
fn crew_color(player: PlayerId) -> Vec3 {
    let colors = [
        vec3(0.25, 0.5, 0.95),
        vec3(0.95, 0.65, 0.15),
        vec3(0.3, 0.8, 0.4),
        vec3(0.75, 0.4, 0.9),
        vec3(0.2, 0.8, 0.85),
        vec3(0.9, 0.45, 0.6),
    ];
    colors[player.0 as usize % colors.len()]
}
