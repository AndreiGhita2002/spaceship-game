//! Short-lived things that only the client knows: what bullets leave behind.

use std::f32::consts::TAU;

use glam::{Quat, Vec3, vec3};
use sim::{Bullet, Entity, GRAVITY, Item, Place, Rng};

use crate::{
    held::{Held, MEET, Muzzle},
    scene::{Instance, Layer, instance, tumbling},
};

/// Without a gun to be seen, bullets appear this far from where they start.
const BARREL: f32 = 0.75;
/// How much of the way of a bullet is seen at once, in metres.
const STREAK: f32 = 2.6;
const TRAIL_TIME: f32 = 0.22;
const FLASH_TIME: f32 = 0.055;
/// How far the rings of impacts out of sight grow, in metres.
const RING: f32 = 1.1;
const RING_TIME: f32 = 0.4;
const BURST_TIME: f32 = 0.14;
/// How long holes stay.
const HOLE_TIME: f32 = 30.0;
/// The oldest ones disappear.
const MAX_EFFECTS: usize = 500;

enum Kind {
    /// Where a bullet flew. Without `shooter` once it is known where the muzzle was.
    Trail { shooter: Option<Entity>, to: Vec3 },
    /// Fire at the barrel of someone, in this direction.
    Flash { shooter: Entity, dir: Vec3, size: f32 },
    /// Flies and falls. Sparks glow.
    Bit { vel: Vec3, size: f32, color: Vec3, glows: bool, floor: f32 },
    /// Left where a bullet hit, or where blood landed.
    Stain { size: Vec3, color: Vec3 },
    /// An impact out of sight: a ring that grows.
    Ring { color: Vec3, size: f32 },
    /// A shot out of sight, the same to all sides.
    Burst { size: f32 },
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

    /// Flashes stay at the muzzle, and trails start where it was. Call this once the guns are drawn:
    /// bullets can arrive before that.
    pub fn follow(&mut self, held: &Held) {
        for effect in &mut self.all {
            match &mut effect.kind {
                Kind::Flash { shooter, dir, .. } => {
                    if let Some(muzzle) = held.muzzle(*shooter).filter(|m| m.on == effect.on) {
                        (effect.at, *dir) = (muzzle.at, muzzle.dir);
                    }
                }
                Kind::Trail { shooter, to } => {
                    let Some(shooter) = shooter.take() else { continue };
                    let dir = (*to - effect.at).normalize_or(Vec3::X);
                    effect.at = start(effect.on, effect.at, dir, held.shot_from(shooter));
                    // The gun can reach past it.
                    if (*to - effect.at).dot(dir) <= 0.0 {
                        effect.life = 0.0;
                    }
                }
                _ => {}
            }
        }
        self.all.retain(|effect| effect.age < effect.life);
    }

    pub fn shot(
        &mut self,
        shooter: Entity,
        place: (Entity, usize),
        from: Vec3,
        dir: Vec3,
        gun: Item,
    ) {
        let (on, deck) = place;
        let size = match gun {
            Item::Shotgun => 1.5,
            Item::Rifle => 1.1,
            _ => 0.8,
        } * self.rng.range(0.8, 1.2);
        self.add(on, deck, from + dir * BARREL, FLASH_TIME, Kind::Flash { shooter, dir, size });
        // Around the shooter, so that it doesn't tell where they aim.
        self.add(on, deck, from, BURST_TIME, Kind::Burst { size });
    }

    /// A step out of sight. `loud` is 0..1.
    pub fn step(&mut self, (on, deck): (Entity, usize), at: Vec3, loud: f32) {
        let size = 0.2 + 0.35 * loud;
        self.add(on, deck, at, RING_TIME, Kind::Ring { color: vec3(0.5, 0.52, 0.55), size });
    }

    /// `floor` is the height of the floor there.
    pub fn hit(
        &mut self,
        shooter: Entity,
        place: Place,
        from: Vec3,
        to: Vec3,
        flesh: bool,
        floor: f32,
    ) {
        let (on, deck) = (place.on, place.deck);
        let dir = (to - from).normalize_or(Vec3::X);
        self.add(on, deck, from, TRAIL_TIME, Kind::Trail { shooter: Some(shooter), to });
        // The many bullets of one shot sound like one.
        let same = |other: &Effect| {
            matches!(other.kind, Kind::Ring { .. })
                && other.age < 0.05
                && other.on == on
                && other.at.distance(to) < RING * 0.7
        };
        if !self.all.iter().any(same) {
            let color = if flesh { vec3(0.75, 0.16, 0.13) } else { vec3(0.75, 0.8, 0.9) };
            self.add(on, deck, to, RING_TIME, Kind::Ring { color, size: RING });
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

    /// Something solid was hit so hard that pieces fly off. `strength` is 1 for a wall that breaks.
    pub fn debris(&mut self, (on, deck): (Entity, usize), at: Vec3, strength: f32, floor: f32) {
        self.add(on, deck, at, RING_TIME, Kind::Ring { color: vec3(0.75, 0.8, 0.9), size: RING });
        for i in 0..(8.0 + 34.0 * strength) as usize {
            let mut any = || self.rng.range(-1.0, 1.0);
            let any = vec3(any(), any(), any());
            let (at, vel) =
                (at + any * 0.6 * strength, any * (2.0 + 2.5 * strength) + Vec3::Z * 1.5);
            // Mostly sparks, but walls also come apart.
            let glows = strength < 0.5 || i % 3 > 0;
            let (size, color) = match glows {
                true => (0.035, vec3(2.0, 1.3, 0.4)),
                false => (0.13, vec3(0.2, 0.21, 0.24)),
            };
            let life = if glows { 0.4 } else { 2.5 } * self.rng.range(0.5, 1.2);
            self.add(on, deck, at, life, Kind::Bit { vel, size, color, glows, floor });
        }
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

    /// Everything on one thing that is at a place that `shows`.
    pub fn draw(&self, on: Entity, shows: impl Fn(Place, Vec3) -> bool) -> Vec<Instance> {
        let here = |effect: &&Effect| {
            let place = |at: Vec3| Place { on, deck: effect.deck, pos: at.truncate() };
            let end = match effect.kind {
                Kind::Trail { to, .. } => to,
                _ => effect.at,
            };
            effect.on == on && [effect.at, end].into_iter().any(|at| shows(place(at), at))
        };
        let mut boxes = Vec::new();
        for effect in self.all.iter().filter(here) {
            let left = 1.0 - effect.age / effect.life;
            let at = effect.at;
            match effect.kind {
                Kind::Trail { to, .. } => {
                    // White hot at first, and then only smoke.
                    let hot = (1.0 - effect.age / 0.06).max(0.0);
                    let smoke = vec3(0.5, 0.48, 0.46) * (0.4 + 0.6 * left);
                    let color = smoke.lerp(vec3(2.6, 2.0, 1.0), hot);
                    let width = 0.014 * left + 0.03 * hot;
                    boxes.push(line(at, to, width, color, Layer::Glow));
                }
                Kind::Flash { dir, size, .. } => {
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
                Kind::Ring { color, size } => {
                    // Fast at first.
                    let radius = size * (1.0 - left * left);
                    boxes.push(heard(at, radius, 0.6, color, left));
                }
                Kind::Burst { size } => {
                    let color = vec3(1.0, 0.85, 0.55);
                    boxes.push(heard(at, 0.9 * size * (1.3 - 0.3 * left), 0.0, color, left));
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

/// Where a bullet that flies from `from` is seen first.
fn start(on: Entity, from: Vec3, dir: Vec3, muzzle: Option<Muzzle>) -> Vec3 {
    muzzle.filter(|muzzle| muzzle.on == on).map_or(from + dir * BARREL, |muzzle| muzzle.at)
}

/// A bullet in flight. `now` is as in `Bullet::at`. It leaves the muzzle, and soon joins its real path.
pub fn bullet(bullet: &Bullet, muzzle: Option<Muzzle>, tick: u64, now: f32) -> Option<Instance> {
    let (from, dir) = (bullet.from, bullet.vel.normalize_or(Vec3::X));
    let start = start(bullet.on, from, dir, muzzle);
    let first = (start - from).dot(dir);
    let aside = start - (from + dir * first);
    let seen = |flown: f32| {
        let joined = ((flown - first) / (MEET - first).max(0.5)).clamp(0.0, 1.0);
        from + dir * flown + aside * (1.0 - joined)
    };
    let tip = bullet.at(tick, now).distance(from);
    let tail = (tip - STREAK).max(first);
    (tip > first).then(|| line(seen(tail), seen(tip), 0.045, vec3(3.0, 2.4, 1.2), Layer::Glow))
}

/// A flat, round shape. `hollow` is 0 for a spot, or where the inside of a ring starts, 0..1.
fn heard(at: Vec3, radius: f32, hollow: f32, color: Vec3, strength: f32) -> Instance {
    let size = vec3(radius * 2.0, radius * 2.0, 0.01);
    // Newer ones are above older ones, as they would flicker at the same height.
    let at = at + Vec3::Z * strength * 0.08;
    let flat = instance(at, size, 0.0, color, Layer::Heard);
    Instance { wear: hollow, opacity: strength, ..flat }
}

fn line(from: Vec3, to: Vec3, width: f32, color: Vec3, layer: Layer) -> Instance {
    let turn = Quat::from_rotation_arc(Vec3::X, (to - from).normalize_or(Vec3::X));
    tumbling(from.midpoint(to), vec3(from.distance(to), width, width), turn, color, layer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::held::Holding;

    #[test]
    fn trails_start_at_the_muzzle_even_if_the_bullet_arrives_first() {
        let (ship, shooter) = (Entity(1), Entity(2));
        let (mut effects, mut held) = (Effects::default(), Held::default());
        let (from, to, hand) = (Vec3::Z, vec3(3.0, 0.0, 0.0), vec3(0.42, 0.1, 1.0));
        let dir = (to - from).normalize();
        held.shoot(shooter, hand, from, dir, 0.0, 0.4);
        effects.shot(shooter, (ship, 0), from, dir, Item::Rifle);
        let place = Place { on: ship, deck: 0, pos: to.truncate() };
        effects.hit(shooter, place, from, to, false, 0.0);
        let item = Item::Rifle;
        let holding = Holding {
            person: shooter,
            on: ship,
            item,
            hand,
            facing: 0.0,
            reloading: false,
            wobble: 0.0,
        };
        held.draw(&holding, Layer::Always);
        effects.follow(&held);
        let muzzle = held.muzzle(shooter).unwrap();
        let mut found = 0;
        for effect in &effects.all {
            if matches!(effect.kind, Kind::Trail { .. } | Kind::Flash { .. }) {
                assert_eq!(effect.at, muzzle.at);
                found += 1;
            }
        }
        assert_eq!(found, 2);
    }
}
