//! What people hold: how it looks and moves, and where shots come out of it. The sim knows nothing
//! about this. There, bullets start in the middle of the shooter, so that guns can't reach through
//! walls.

use std::collections::BTreeMap;

use glam::{Quat, Vec3, vec3};
use sim::{Entity, Item};

use crate::scene::{Instance, Layer, tumbling};

/// Where the drawn path of bullets meets the real one, in metres from the shooter.
pub const MEET: f32 = 4.0;
/// How long guns keep pointing where they shot, and how long they take to go back.
const POINTING: f32 = 0.15;
const LOWERING: f32 = 0.25;
/// How long tools take to go back up after hitting something.
const SWING: f32 = 0.35;

/// It points along +X, and is held at the origin.
#[derive(Clone, Copy)]
pub struct Model {
    pub middle: Vec3,
    pub size: Vec3,
    pub color: Vec3,
}

impl Model {
    pub fn new(item: Item) -> Self {
        let (size, color) = match item {
            Item::Pistol => (vec3(0.34, 0.08, 0.13), vec3(0.08, 0.08, 0.1)),
            Item::Rifle => (vec3(0.85, 0.08, 0.14), vec3(0.09, 0.11, 0.08)),
            Item::Shotgun => (vec3(0.75, 0.13, 0.12), vec3(0.16, 0.09, 0.05)),
            // Nobody holds these.
            Item::Turret => (vec3(0.5, 0.2, 0.2), Vec3::splat(0.2)),
            Item::Wrench => (vec3(0.5, 0.1, 0.06), vec3(0.5, 0.2, 0.12)),
        };
        Self { middle: Vec3::X * size.x * 0.25, size, color }
    }

    /// All corners. Whatever models are made of later, this is all that finding the muzzle needs.
    fn points(&self) -> impl Iterator<Item = Vec3> {
        let corner = |i: u8| {
            let side = |bit: u8| if i & bit == 0 { -0.5 } else { 0.5 };
            self.middle + self.size * vec3(side(1), side(2), side(4))
        };
        (0..8).map(corner)
    }

    pub fn muzzle(&self) -> Vec3 {
        muzzle(self.points())
    }
}

/// The middle of whatever is furthest ahead.
fn muzzle(points: impl Iterator<Item = Vec3>) -> Vec3 {
    let points: Vec<Vec3> = points.collect();
    let front = points.iter().map(|p| p.x).fold(f32::MIN, f32::max);
    let tip = points.iter().filter(|p| p.x > front - 0.01);
    let (low, high) = tip.fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
    if points.is_empty() { Vec3::ZERO } else { low.midpoint(high).with_x(front) }
}

/// Relative to the frame of what its owner is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Muzzle {
    pub on: Entity,
    pub at: Vec3,
    pub dir: Vec3,
}

struct Shot {
    dir: Vec3,
    kick: f32,
    age: f32,
    /// Where the muzzle was. Not known until the gun is drawn.
    from: Option<Muzzle>,
}

/// Someone holding something, to be drawn.
pub struct Holding {
    pub person: Entity,
    pub on: Entity,
    pub item: Item,
    pub hand: Vec3,
    pub facing: f32,
    pub reloading: bool,
    /// Up, in radians.
    pub wobble: f32,
}

/// Guns snap to where they shoot, and jump back.
#[derive(Default)]
pub struct Held {
    shots: BTreeMap<Entity, Shot>,
    /// Seconds since someone last hit something with a tool.
    swings: BTreeMap<Entity, f32>,
    /// Of the guns that were drawn in this frame.
    muzzles: BTreeMap<Entity, Muzzle>,
}

impl Held {
    pub fn update(&mut self, dt: f32) {
        self.muzzles.clear();
        self.shots.values_mut().for_each(|shot| shot.age += dt);
        self.shots.retain(|_, shot| shot.age < 1.0);
        self.swings.values_mut().for_each(|age| *age += dt);
        self.swings.retain(|_, age| *age < SWING);
    }

    pub fn swing(&mut self, who: Entity) {
        self.swings.insert(who, 0.0);
    }

    /// Bullets fly from `from`, and the gun is at `hand`. `floor` is the height of the floor.
    pub fn shoot(&mut self, who: Entity, hand: Vec3, from: Vec3, dir: Vec3, floor: f32, kick: f32) {
        // Shots at the floor don't get far enough to meet further away.
        let down = if dir.z < 0.0 { (floor - from.z) / dir.z } else { f32::MAX };
        let to_goal = (from + dir * down.clamp(0.0, MEET) - hand).normalize_or(dir);
        // Right at their feet, the gun is already past the goal.
        let dir = if to_goal.dot(dir) > 0.5 { to_goal } else { dir };
        self.shots.insert(who, Shot { dir, kick, age: 0.0, from: None });
    }

    pub fn draw(&mut self, holding: &Holding, layer: Layer) -> Instance {
        let model = Model::new(holding.item);
        let mut turn =
            Quat::from_rotation_z(holding.facing) * Quat::from_rotation_y(-holding.wobble);
        let mut back = 0.0;
        if holding.reloading {
            turn *= Quat::from_rotation_y(0.7);
        }
        if let Some(age) = self.swings.get(&holding.person)
            && holding.item.gun().is_none()
        {
            // Up and down again. The hit is at the start.
            let up = (age / SWING * std::f32::consts::PI).sin();
            turn *= Quat::from_rotation_y(0.35 - 1.3 * up);
        }
        let shot = self.shots.get_mut(&holding.person).filter(|_| holding.item.gun().is_some());
        if let Some(shot) = &shot {
            let level = shot.dir.truncate().length();
            let yaw = if level > 1e-3 { shot.dir.truncate().to_angle() } else { holding.facing };
            let pitch = Quat::from_rotation_y(-shot.dir.z.atan2(level));
            let lowered = ((shot.age - POINTING) / LOWERING).clamp(0.0, 1.0);
            turn = (Quat::from_rotation_z(yaw) * pitch).slerp(turn, lowered);
            // The bullet has left before the gun moves.
            let kick = (shot.kick * 1.4).min(0.6) * (shot.age / 0.03).min(1.0);
            let kick = kick * (-shot.age * 16.0).exp();
            back = kick * 0.35;
            turn *= Quat::from_rotation_y(-kick);
        }
        let place = |point: Vec3| holding.hand + turn * (point - Vec3::X * back);
        if holding.item.gun().is_some() {
            let muzzle = Muzzle { on: holding.on, at: place(model.muzzle()), dir: turn * Vec3::X };
            self.muzzles.insert(holding.person, muzzle);
            if let Some(shot) = shot {
                shot.from.get_or_insert(muzzle);
            }
        }
        tumbling(place(model.middle), model.size, turn, model.color, layer)
    }

    /// Now, if the gun is drawn.
    pub fn muzzle(&self, person: Entity) -> Option<Muzzle> {
        self.muzzles.get(&person).copied()
    }

    /// When the last shot left it.
    pub fn shot_from(&self, person: Entity) -> Option<Muzzle> {
        self.shots.get(&person)?.from
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn muzzles_are_at_the_front_of_any_model() {
        // A thick body, and a thin barrel above its middle.
        let body = [vec3(-0.2, -0.1, -0.2), vec3(0.3, 0.1, 0.1)];
        let barrel = [vec3(0.0, -0.02, 0.04), vec3(0.7, -0.02, 0.04), vec3(0.7, 0.02, 0.08)];
        let found = muzzle(body.into_iter().chain(barrel));
        assert!(found.distance(vec3(0.7, 0.0, 0.06)) < 1e-5, "{found}");
    }

    #[test]
    fn guns_point_where_they_shoot() {
        let mut held = Held::default();
        let person = Entity(1);
        for item in [Item::Pistol, Item::Rifle, Item::Shotgun] {
            for dir in [vec3(1.0, 0.2, 0.0), vec3(0.2, 1.0, -0.5), vec3(-1.0, 0.1, 0.3)] {
                let (from, dir) = (Vec3::Z, dir.normalize());
                let ahead = dir.with_z(0.0).normalize();
                let hand = from + ahead * 0.42;
                let floor = 0.0;
                held.shoot(person, hand, from, dir, floor, 0.4);
                let facing = ahead.truncate().to_angle();
                let holding = Holding {
                    person,
                    on: Entity(0),
                    item,
                    hand,
                    facing,
                    reloading: false,
                    wobble: 0.0,
                };
                held.draw(&holding, Layer::Always);
                let muzzle = held.shot_from(person).unwrap();
                assert_eq!(held.muzzle(person), Some(muzzle));
                // The barrel leads to the path of the bullet.
                let reach = if dir.z < 0.0 { MEET.min(-1.0 / dir.z) } else { MEET };
                let goal = from + dir * reach;
                let off = (goal - muzzle.at).normalize().dot(muzzle.dir);
                assert!(off > 0.9999, "{item:?} {dir} {off}");
                // Afterwards it moves, but the shot still came from there.
                held.update(0.05);
                held.draw(&holding, Layer::Always);
                assert!(held.muzzle(person).unwrap().at.distance(muzzle.at) > 0.01);
                assert_eq!(held.shot_from(person), Some(muzzle));
            }
        }
    }
}
