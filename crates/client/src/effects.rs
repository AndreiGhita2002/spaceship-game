//! Short-lived things that only the client knows: what bullets leave behind.

use std::f32::consts::TAU;

use glam::{Quat, Vec3, vec3};
use sim::{Bullet, Entity, Item, Place, Rng, World};

use crate::scene::{Instance, Layer, instance, tumbling};

const GRAVITY: f32 = 9.8;
/// Bullets come out of the barrel this far from where they start.
const BARREL: f32 = 0.75;
/// How much of the way of a bullet is seen at once, in metres.
const STREAK: f32 = 2.6;
const TRAIL_TIME: f32 = 0.22;
const FLASH_TIME: f32 = 0.055;
/// How long holes stay.
const HOLE_TIME: f32 = 30.0;
/// The oldest ones disappear.
const MAX_EFFECTS: usize = 500;

enum Kind {
    /// Where a bullet flew.
    Trail { to: Vec3 },
    /// Fire at the barrel, in this direction.
    Flash { dir: Vec3, size: f32 },
    /// Flies and falls. Sparks glow.
    Bit { vel: Vec3, size: f32, color: Vec3, glows: bool, floor: f32 },
    /// Left where a bullet hit, or where blood landed.
    Stain { size: Vec3, color: Vec3 },
}

/// In the space of the frame of what it is on.
struct Effect {
    on: Entity,
    deck: usize,
    at: Vec3,
    kind: Kind,
    age: f32,
    life: f32,
}

pub struct Effects {
    all: Vec<Effect>,
    rng: Rng,
}

impl Default for Effects {
    fn default() -> Self {
        Self { all: Vec::new(), rng: Rng(7) }
    }
}

impl Effects {
    pub fn update(&mut self, dt: f32) {
        for effect in &mut self.all {
            effect.age += dt;
            if let Kind::Bit { vel, floor, .. } = &mut effect.kind {
                vel.z -= GRAVITY * dt;
                effect.at += *vel * dt;
                if effect.at.z < *floor {
                    effect.at.z = *floor;
                    *vel = vec3(vel.x * 0.4, vel.y * 0.4, vel.z.abs() * 0.3);
                }
            }
        }
        self.all.retain(|effect| effect.age < effect.life);
        let extra = self.all.len().saturating_sub(MAX_EFFECTS);
        self.all.drain(..extra);
    }

    fn add(&mut self, on: Entity, deck: usize, at: Vec3, life: f32, kind: Kind) {
        self.all.push(Effect { on, deck, at, kind, age: 0.0, life });
    }

    pub fn shot(&mut self, on: Entity, deck: usize, from: Vec3, dir: Vec3, gun: Item) {
        let size = match gun {
            Item::Shotgun => 1.5,
            Item::Rifle => 1.1,
            _ => 0.8,
        } * self.rng.range(0.8, 1.2);
        self.add(on, deck, from + dir * BARREL, FLASH_TIME, Kind::Flash { dir, size });
    }

    /// `floor` is the height of the floor there.
    pub fn hit(&mut self, place: Place, from: Vec3, to: Vec3, flesh: bool, floor: f32) {
        let (on, deck) = (place.on, place.deck);
        let dir = (to - from).normalize_or(Vec3::X);
        if from.distance(to) > BARREL {
            self.add(on, deck, from + dir * BARREL, TRAIL_TIME, Kind::Trail { to });
        }
        let count = if flesh { 9 } else { 7 };
        for _ in 0..count {
            let mut any = || self.rng.range(-1.0, 1.0);
            let any = vec3(any(), any(), any());
            let kind = if flesh {
                // Out of the back, mostly.
                let vel = dir * 2.6 + any * 1.7 + Vec3::Z;
                let color = vec3(0.35, 0.01, 0.01);
                Kind::Bit { vel, size: 0.06, color, glows: false, floor }
            } else {
                let vel = -dir * 2.5 + any * 3.5 + Vec3::Z * 1.5;
                Kind::Bit { vel, size: 0.03, color: vec3(2.0, 1.3, 0.4), glows: true, floor }
            };
            let life = if flesh { 0.8 } else { 0.28 } * self.rng.range(0.5, 1.2);
            self.add(on, deck, to, life, kind);
        }
        let (at, size, color) = if flesh {
            let out = self.rng.range(0.2, 0.9);
            let at = (to + dir * out).with_z(floor + 0.012);
            let wide = self.rng.range(0.1, 0.28);
            (at, vec3(wide, wide * self.rng.range(0.6, 1.0), 0.01), vec3(0.22, 0.01, 0.01))
        } else {
            (to - dir * 0.01, Vec3::splat(0.055), Vec3::splat(0.015))
        };
        self.add(on, deck, at, HOLE_TIME, Kind::Stain { size, color });
    }

    /// Bright flashes: what they are on, and which deck, where, and how strong.
    pub fn flashes(&self) -> impl Iterator<Item = (Entity, usize, Vec3, f32)> {
        self.all.iter().filter_map(|effect| match effect.kind {
            Kind::Flash { size, .. } => {
                Some((effect.on, effect.deck, effect.at, size * (1.0 - effect.age / effect.life)))
            }
            _ => None,
        })
    }

    /// Everything on one thing, at the level of the player.
    pub fn draw(&self, view: &World, on: Entity, me: Place) -> Vec<Instance> {
        let here = |effect: &&Effect| {
            let deck = effect.deck;
            effect.on == on && view.same_level(me, Place { on, deck, pos: effect.at.truncate() })
        };
        let mut boxes = Vec::new();
        for effect in self.all.iter().filter(here) {
            let left = 1.0 - effect.age / effect.life;
            let at = effect.at;
            match effect.kind {
                Kind::Trail { to } => {
                    // White hot at first, and then only smoke.
                    let hot = (1.0 - effect.age / 0.06).max(0.0);
                    let smoke = vec3(0.5, 0.48, 0.46) * (0.4 + 0.6 * left);
                    let color = smoke.lerp(vec3(2.6, 2.0, 1.0), hot);
                    let width = 0.014 * left + 0.03 * hot;
                    boxes.push(line(at, to, width, color, Layer::Glow));
                }
                Kind::Flash { dir, size } => {
                    let color = vec3(3.0, 2.3, 1.1);
                    for (turn, long, wide) in
                        [(0.0, 0.6, 0.12), (0.6, 0.3, 0.07), (-0.6, 0.3, 0.07)]
                    {
                        let dir = Quat::from_rotation_z(turn) * dir;
                        let to = at + dir * long * size * left.sqrt();
                        boxes.push(line(at, to, wide * size, color, Layer::Glow));
                    }
                }
                Kind::Bit { vel, size, color, glows, .. } => {
                    let size = size * left.sqrt();
                    if glows {
                        let tail = at - vel * 0.025;
                        boxes.push(line(tail, at, size, color, Layer::Glow));
                    } else {
                        let color = color * 0.8;
                        boxes.push(instance(at, Vec3::splat(size), 0.0, color, Layer::Creature));
                    }
                }
                Kind::Stain { size, color } => {
                    let size = size * (left * 8.0).min(1.0);
                    let turn = (at.x * 37.0 + at.y * 91.0) % TAU;
                    let low = at - Vec3::Z * size.z * 0.5;
                    boxes.push(instance(low, size, turn, color, Layer::Creature));
                }
            }
        }
        boxes
    }
}

/// A bullet in flight. `now` is as in `Bullet::at`.
pub fn bullet(bullet: &Bullet, tick: u64, now: f32) -> Option<Instance> {
    let (tip, dir) = (bullet.at(tick, now), bullet.vel.normalize_or(Vec3::X));
    let flown = tip.distance(bullet.from) - BARREL;
    let tail = tip - dir * flown.min(STREAK);
    (flown > 0.0).then(|| line(tail, tip, 0.045, vec3(3.0, 2.4, 1.2), Layer::Glow))
}

fn line(from: Vec3, to: Vec3, width: f32, color: Vec3, layer: Layer) -> Instance {
    let turn = Quat::from_rotation_arc(Vec3::X, (to - from).normalize_or(Vec3::X));
    tumbling(from.midpoint(to), vec3(from.distance(to), width, width), turn, color, layer)
}
