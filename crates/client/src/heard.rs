//! How noises look and sound to the player. What the player hears without seeing it is drawn as a shape
//! that spreads: see `heard_shape` in `scene.wgsl`. Hard and harsh sounds are kiki, with spikes, and soft
//! and dull ones are buba, with round waves. A new noise needs a `NoiseKind` in the sim, and a line in
//! `Voice::of`. How large it gets follows from how far it is heard.

use std::f32::consts::PI;

use glam::{Vec3, vec3};
use sim::{Entity, GunNoise, Noise, NoiseKind, Rng};

use crate::{
    scene::{Instance, Layer, ON_OTHER_LEVEL, instance},
    sighting::Sighting,
    sounds::Sound,
};

/// Anything in between works too.
const KIKI: f32 = 1.0;
const BUBA: f32 = 0.0;

/// Seconds that they last: buba and kiki.
const LIFE: [f32; 2] = [0.65, 0.34];
/// How large the shape of a noise is that is heard one metre away, in metres. Four times as far makes it
/// twice as large.
const SIZE: f32 = 0.34;
/// How far noises with a direction spread to each side, in radians: buba and kiki.
const SPREAD: [f32; 2] = [0.95, 0.75];
/// Those also reach further than the ones that go everywhere.
const DIRECTED: f32 = 1.8;
/// The same noises this close to each other, in seconds and metres, are only one, like the pellets of a
/// shotgun.
const SAME: (f32, f32) = (0.05, 0.8);
/// The oldest ones disappear.
const MAX: usize = 80;

/// What a kind of noise is like.
pub struct Voice {
    pub sound: Sound,
    pub volume: f32,
    /// 1 is normal. Faster is also higher.
    pub speed: f32,
    /// `KIKI` or `BUBA`.
    sharp: f32,
    color: Vec3,
}

impl Voice {
    pub fn of(kind: NoiseKind) -> Self {
        let voice = |sound, volume, sharp, color| Self { sound, volume, speed: 1.0, sharp, color };
        let fire = vec3(1.0, 0.8, 0.45);
        let metal = vec3(0.75, 0.85, 1.0);
        let dull = vec3(0.68, 0.7, 0.74);
        match kind {
            NoiseKind::Shot(gun) => voice(Sound::shot(gun), 1.0, KIKI, fire),
            NoiseKind::Impact { flesh: false } => voice(Sound::Metal, 0.5, KIKI, metal),
            NoiseKind::Impact { flesh: true } => {
                voice(Sound::Flesh, 0.9, BUBA, vec3(0.85, 0.16, 0.13))
            }
            NoiseKind::Handling(noise) => {
                let sound = match noise {
                    GunNoise::Empty => Sound::Empty,
                    GunNoise::Reload => Sound::Reload,
                    GunNoise::Shell => Sound::Shell,
                    GunNoise::Loaded => Sound::Loaded,
                };
                voice(sound, 0.4, KIKI, metal * 0.8)
            }
            NoiseKind::Wrench => voice(Sound::Wrench, 0.7, KIKI, metal),
            NoiseKind::Breaking => voice(Sound::Break, 1.0, KIKI, metal),
            NoiseKind::Door { opens } => {
                let speed = if opens { 1.1 } else { 0.9 };
                Self { speed, ..voice(Sound::Door, 0.35, 0.3, dull) }
            }
            NoiseKind::Step => voice(Sound::Step, 0.3, BUBA, dull),
            NoiseKind::Landing => Self { speed: 0.75, ..voice(Sound::Step, 0.5, BUBA, dull) },
        }
    }
}

struct Wave {
    noise: Noise,
    /// 0..1, less if it barely reaches the player.
    clear: f32,
    /// Those from other floors that are out of sight are drawn on this one, everywhere.
    sighting: Sighting,
    /// Relative to what the noise is on.
    at: Vec3,
    seed: f32,
    age: f32,
}

impl Wave {
    fn life(&self) -> f32 {
        between(LIFE, Voice::of(self.noise.kind).sharp)
    }
}

pub struct Heard {
    waves: Vec<Wave>,
    rng: Rng,
}

impl Default for Heard {
    fn default() -> Self {
        Self { waves: Vec::new(), rng: Rng(11) }
    }
}

impl Heard {
    pub fn update(&mut self, dt: f32) {
        self.waves.iter_mut().for_each(|wave| wave.age += dt);
        self.waves.retain(|wave| wave.age < wave.life());
    }

    /// `height` is where to draw it, relative to what it is on.
    pub fn add(&mut self, noise: Noise, clear: f32, sighting: Sighting, height: f32) {
        let at = noise.at.pos.extend(height);
        let same = |wave: &Wave| {
            wave.noise.kind == noise.kind
                && wave.noise.at.on == noise.at.on
                && wave.age < SAME.0
                && wave.at.distance(at) < SAME.1
        };
        if self.waves.iter().any(same) {
            return;
        }
        if self.waves.len() >= MAX {
            self.waves.remove(0);
        }
        let seed = self.rng.range(0.0, 50.0);
        self.waves.push(Wave { noise, clear, sighting, at, seed, age: 0.0 });
    }

    /// Everything on one thing, in its space.
    pub fn draw(&self, on: Entity) -> impl Iterator<Item = Instance> {
        self.waves.iter().filter(move |wave| wave.noise.at.on == on).map(|wave| {
            let voice = Voice::of(wave.noise.kind);
            let age = wave.age / wave.life();
            let (radius, spread, turn) = match wave.noise.dir {
                Some(dir) => (DIRECTED, between(SPREAD, voice.sharp), dir.to_angle()),
                None => (1.0, PI, 0.0),
            };
            let radius = radius * SIZE * wave.noise.reach.sqrt();
            // Newer ones are above older ones, as they would flicker at the same height.
            let at = wave.at + Vec3::Z * (1.0 - age) * 0.08;
            let size = vec3(radius * 2.0, radius * 2.0, 0.01);
            Instance {
                opacity: 0.35 + 0.65 * wave.clear,
                wear: match wave.sighting {
                    Sighting::Level => 0.0,
                    Sighting::Clear => ON_OTHER_LEVEL,
                    Sighting::Screens | Sighting::Hidden => 1.0,
                },
                torn: [voice.sharp, spread, wave.seed, age],
                ..instance(at, size, turn, voice.color, Layer::Heard)
            }
        })
    }

    /// How high they are drawn, and if that is because they come from another floor.
    #[cfg(test)]
    pub fn heights(&self) -> Vec<(f32, bool)> {
        self.waves.iter().map(|wave| (wave.at.z, !wave.sighting.is_seen())).collect()
    }

    #[cfg(test)]
    pub fn kinds(&self) -> Vec<NoiseKind> {
        self.waves.iter().map(|wave| wave.noise.kind).collect()
    }
}

fn between([buba, kiki]: [f32; 2], sharp: f32) -> f32 {
    buba + (kiki - buba) * sharp
}
