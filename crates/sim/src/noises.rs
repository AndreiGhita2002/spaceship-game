//! What makes a noise, how far it reaches, and who hears it. The same for players and enemies, and the
//! client shows and plays the same noises. Nothing here is stored: it follows from events and steps.

use std::f32::consts::TAU;

use engine::Entity;
use glam::{Vec2, Vec3};

use crate::{
    BlockKind, Item, Level, Place, World,
    input::{Event, GunNoise},
};

/// How far steps at full speed are heard, in metres, and how much of that is left when crouching.
/// Slower steps are quieter, which comes on top.
const STEP: f32 = 9.0;
const CROUCHED: f32 = 0.25;
/// Landing after a jump or a fall, and things that aren't guns.
const LANDING: f32 = 10.0;
const HIT: f32 = 8.0;
const HANDLING: f32 = 4.0;
const WRENCH: f32 = 12.0;
const BREAKING: f32 = 22.0;
/// What is left of a noise behind a wall, and on another floor.
const THROUGH_WALLS: f32 = 0.6;
const THROUGH_FLOORS: f32 = 0.4;

/// What it sounds like. How to show and play each is up to the client.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NoiseKind {
    Shot(Item),
    /// A bullet hit something solid, or someone.
    Impact {
        flesh: bool,
    },
    Handling(GunNoise),
    Wrench,
    Breaking,
    Step,
    Landing,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Noise {
    pub kind: NoiseKind,
    /// Whose fault it is.
    pub by: Option<Entity>,
    /// Where it comes from.
    pub at: Place,
    /// The height of that, relative to the frame of what it is on.
    pub height: f32,
    /// Where it goes, relative to that frame. `None` is the same to all sides.
    pub dir: Option<Vec2>,
    /// How far it is heard, in metres.
    pub reach: f32,
}

impl World {
    /// The noise that something makes, if it does.
    pub fn noise_of(&self, event: &Event) -> Option<Noise> {
        let noise = |kind, by, (on, deck, at): (Entity, usize, Vec3), dir: Option<Vec3>, reach| {
            let dir = dir.and_then(|dir| dir.truncate().try_normalize());
            let place = Place { on, deck, pos: at.truncate() };
            Noise { kind, by, at: place, height: at.z, dir, reach }
        };
        let noise = match *event {
            // Not where it is aimed, as nobody could hear that.
            Event::Shot { shooter, gun, on, deck, from, .. } => {
                let reach = gun.gun()?.heard;
                noise(NoiseKind::Shot(gun), Some(shooter), (on, deck, from), None, reach)
            }
            Event::Hit { shooter, on, deck, from, to, hit, .. } => {
                let dir = (to - from).normalize_or_zero();
                let flesh = hit.is_some();
                // Chips fly back from walls, and blood out of the other side. It is heard on the side
                // that was hit, and not from inside of the wall.
                let (dir, at) = if flesh { (dir, to) } else { (-dir, to - dir * 0.1) };
                noise(NoiseKind::Impact { flesh }, Some(shooter), (on, deck, at), Some(dir), HIT)
            }
            Event::Gun { person, noise } => {
                self.noise_by(person, NoiseKind::Handling(noise), 1.0, HANDLING)?
            }
            Event::Landed { person } => self.noise_by(person, NoiseKind::Landing, 0.0, LANDING)?,
            Event::Repair { person, on, deck, at, .. } => {
                noise(NoiseKind::Wrench, Some(person), (on, deck, at), None, WRENCH)
            }
            Event::Broke { on, deck, at, by } => {
                noise(NoiseKind::Breaking, by, (on, deck, at), None, BREAKING)
            }
            Event::Impact { .. } => return None,
        };
        Some(noise)
    }

    /// The steps that everyone finished in this tick. Only of people with `Crew`, who could be dangerous or in
    /// danger.
    pub fn steps(&self, tick: u64) -> impl Iterator<Item = Noise> {
        self.entities.crews.entities().filter_map(move |person| {
            let reach = self.step_noise(person, tick)?;
            self.noise_by(person, NoiseKind::Step, 0.0, reach)
        })
    }

    /// `height` is above the floor.
    fn noise_by(&self, by: Entity, kind: NoiseKind, height: f32, reach: f32) -> Option<Noise> {
        let at = *self.entities.places.get(by)?;
        let floor = self.entities.structures.get(at.on)?.nav.height(at.point());
        Some(Noise { kind, by: Some(by), at, height: floor + height, dir: None, reach })
    }

    /// How far a step is heard that someone finished in this tick, in metres.
    fn step_noise(&self, person: Entity, tick: u64) -> Option<f32> {
        let feet = self.entities.feet.get(person)?;
        let landed =
            |foot: &crate::Foot| foot.ticks > 0 && foot.since + u64::from(foot.ticks) == tick;
        feet.0.iter().flatten().any(landed).then_some(())?;
        let speed = self.entities.bodies[person].vel.length();
        Some(self.loudness(person, speed)).filter(|reach| *reach > 0.3)
    }

    /// How far the steps of someone are heard at this speed, in metres.
    fn loudness(&self, person: Entity, speed: f32) -> f32 {
        let top = self.entities.anatomies[person].speed;
        let quiet = if self.entities.bodies[person].crouching { CROUCHED } else { 1.0 };
        STEP * speed / top * quiet
    }

    /// How far steps are heard at most, in metres.
    pub fn running_noise(&self) -> f32 {
        STEP
    }

    /// How far the steps of someone are heard if they walk now, the way they are.
    pub fn walking_noise(&self, person: Entity) -> f32 {
        self.loudness(person, self.speed(person))
    }

    /// Does someone hear a noise at this place that reaches this far? Returns how many metres are left of it.
    pub fn hears(
        &self,
        person: Entity,
        at: Place,
        reach: f32,
        level: &mut Option<Level>,
    ) -> Option<f32> {
        let here = self.entities.places[person];
        let reach = reach * self.entities.anatomies[person].senses.hearing;
        self.entities.structures.get(at.on)?;
        let distance = self.position(here).distance(self.position(at));
        if distance > reach {
            return None;
        }
        let muffled = if !self.same_level(here, at) {
            THROUGH_FLOORS
        } else if !self.clear(person, at, false, level) {
            THROUGH_WALLS
        } else {
            1.0
        };
        Some(reach * muffled - distance).filter(|left| *left >= 0.0)
    }

    /// How far away in each of `rays` directions, starting at 0, someone hears a noise that reaches
    /// this far. Relative to what they are on.
    pub fn hearing_area(&self, person: Entity, reach: f32, rays: usize) -> Vec<f32> {
        let here = self.entities.places[person];
        let reach = reach * self.entities.anatomies[person].senses.hearing;
        let level = self.level(here, &self.entities.frames[here.on]);
        (0..rays)
            .map(|i| {
                let dir = Vec2::from_angle(i as f32 / rays as f32 * TAU);
                let clear = level.raycast(here.pos, dir, reach, BlockKind::blocks_sight);
                clear.max(reach * THROUGH_WALLS)
            })
            .collect()
    }
}
