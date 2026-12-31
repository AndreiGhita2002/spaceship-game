use std::{collections::BTreeSet, f32::consts::TAU};

use engine::Component;
use glam::{Vec2, vec2};
use serde::{Deserialize, Serialize};

use crate::{DT, Debris, Frame, TICK_RATE, surroundings::Surroundings};

/// Half the width of the area scanned in manual mode, in radians.
const MANUAL_HALF_SECTOR: f32 = 0.35;
/// Seconds for a full turn in automatic mode.
const AUTO_PERIOD: f32 = 2.5;
/// Seconds to sweep the manual sector there and back.
const MANUAL_PERIOD: f32 = 1.2;
/// The same for the radars of turrets.
const DIRECTED_HALF_SECTOR: f32 = 0.16;
const DIRECTED_PERIOD: f32 = 0.8;
const RAYS_PER_TICK: u32 = 10;
/// About as far apart as those of a full turn. All points on moving things are sent every time.
const DIRECTED_RAYS_PER_TICK: u32 = 3;
/// A little more than the angle between rays, in radians.
const RAY_WIDTH: f32 = 0.005;
/// How long moving things stay on the map if the beam doesn't come back. Longer than a full turn.
const CONTACT_TICKS: u64 = 4 * TICK_RATE as u64;
/// Contacts older than this are from an earlier sweep.
const SWEEP_TICKS: u64 = 10;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RadarMode {
    /// Turns all the way round, with nobody needed.
    #[default]
    Auto,
    /// Sweeps a narrow area, further out. Stays where it was last pointed.
    Manual,
    /// Only for turrets: sweeps an even narrower area, where the barrel points.
    Directed,
    Off,
}

impl RadarMode {
    pub fn range(self) -> f32 {
        match self {
            Self::Auto => 100.0,
            Self::Manual => 160.0,
            // As far as shells fly.
            Self::Directed => 150.0,
            Self::Off => 0.0,
        }
    }
}

/// A point on the environment map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blip {
    /// In the world.
    pub pos: Vec2,
    /// Index into `Radar::HEIGHTS`.
    pub level: usize,
    /// 1 was seen just now, 0 is about to be forgotten.
    pub freshness: f32,
}

/// The exact point where the beam hit something that can move.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Contact {
    pos: Vec2,
    level: usize,
    seen_at: u64,
}

/// Finds things that cross the flight plane and remembers where they were.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Radar {
    pub mode: RadarMode,
    /// Middle of the manual scan area. Ship-local angle from +X.
    pub aim: f32,
    /// Where in its sweep the beam is, 0..1.
    phase: f32,
    /// World grid cells where the surface of something fixed was detected, and the level it was
    /// seen at. Never forgotten.
    echoes: BTreeSet<(i32, i32, usize)>,
    /// Points on moving things. The beam replaces them each time it passes.
    contacts: Vec<Contact>,
}

impl Radar {
    /// Size of an echo in metres. The grid only stops the same spot being stored repeatedly.
    pub const CELL: f32 = 0.5;
    /// The beam is several level rays, this far above the flight plane, so that it can tell
    /// uneven surfaces apart. The lowest is just under the lower deck, to find places to land.
    pub const HEIGHTS: [f32; 3] = [-2.7, -0.9, 0.9];

    /// For when the surroundings are replaced.
    pub(crate) fn forget_echoes(&mut self) {
        self.echoes.clear();
    }

    pub(crate) fn step(
        &mut self,
        tick: u64,
        frame: &Frame,
        surroundings: &Surroundings,
        debris: &[Debris],
    ) {
        self.contacts.retain(|c| tick < c.seen_at + CONTACT_TICKS);
        let period = match self.mode {
            RadarMode::Auto => AUTO_PERIOD,
            RadarMode::Manual => MANUAL_PERIOD,
            RadarMode::Directed => DIRECTED_PERIOD,
            RadarMode::Off => return,
        };
        let origin = frame.pos.truncate();
        let rays = match self.mode {
            RadarMode::Directed => DIRECTED_RAYS_PER_TICK,
            _ => RAYS_PER_TICK,
        };
        for _ in 0..rays {
            self.phase = (self.phase + DT / period / rays as f32).fract();
            let dir = Vec2::from_angle(self.beam() + frame.heading);
            for (level, height) in Self::HEIGHTS.into_iter().enumerate() {
                self.cast(tick, origin, dir, level, height, surroundings, debris);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn cast(
        &mut self,
        tick: u64,
        origin: Vec2,
        dir: Vec2,
        level: usize,
        height: f32,
        surroundings: &Surroundings,
        debris: &[Debris],
    ) {
        let fixed = surroundings.raycast(origin, dir, height);
        let moving = debris
            .iter()
            .filter_map(|d| d.raycast(origin.extend(height), dir.extend(0.0)))
            .fold(f32::INFINITY, f32::min);
        // Whatever is closer hides the rest.
        let reach = fixed.min(moving).min(self.mode.range());

        // The beam sees that things have left where they were on the last sweep.
        self.contacts.retain(|c| {
            let offset = c.pos - origin;
            let is_old = c.seen_at + SWEEP_TICKS < tick;
            let in_beam = c.level == level && dir.angle_to(offset).abs() < RAY_WIDTH;
            !(is_old && in_beam && offset.length() <= reach + 1.0)
        });

        let pos = origin + dir * reach;
        if moving == reach {
            self.contacts.push(Contact { pos, level, seen_at: tick });
        } else if fixed == reach {
            let cell = (pos / Self::CELL).floor();
            self.echoes.insert((cell.x as i32, cell.y as i32, level));
        }
    }

    /// From one side to the other and back, -1..1.
    fn swing(&self) -> f32 {
        1.0 - (self.phase * 2.0 - 1.0).abs() * 2.0
    }

    /// Direction the beam points now. Ship-local angle from +X.
    pub fn beam(&self) -> f32 {
        match self.mode {
            // Clockwise, like the real thing.
            RadarMode::Auto | RadarMode::Off => -self.phase * TAU,
            RadarMode::Manual => self.aim + self.swing() * MANUAL_HALF_SECTOR,
            RadarMode::Directed => self.aim + self.swing() * DIRECTED_HALF_SECTOR,
        }
    }

    /// Points where moving things were last seen.
    pub fn contacts(&self, tick: u64) -> impl Iterator<Item = Blip> {
        self.contacts.iter().map(move |c| {
            let age = tick.saturating_sub(c.seen_at) as f32 / CONTACT_TICKS as f32;
            Blip { pos: c.pos, level: c.level, freshness: (1.0 - age).max(0.0) }
        })
    }

    /// Points on the surfaces of everything fixed that was ever detected.
    pub fn echoes(&self) -> impl Iterator<Item = Blip> {
        self.echoes.iter().map(|&(x, y, level)| {
            let pos = (vec2(x as f32, y as f32) + 0.5) * Self::CELL;
            Blip { pos, level, freshness: 1.0 }
        })
    }
}

/// The echoes only ever grow, except when all are forgotten, and there can be thousands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RadarPatch {
    mode: RadarMode,
    aim: f32,
    phase: f32,
    contacts: Vec<Contact>,
    forget: bool,
    new_echoes: Vec<(i32, i32, usize)>,
}

impl Component for Radar {
    type Patch = RadarPatch;

    fn diff(&self, old: &Self) -> Option<RadarPatch> {
        if self == old {
            return None;
        }
        let forget = !old.echoes.is_subset(&self.echoes);
        let new_echoes = match forget {
            true => self.echoes.iter().copied().collect(),
            false => self.echoes.difference(&old.echoes).copied().collect(),
        };
        let contacts = self.contacts.clone();
        let Self { mode, aim, phase, .. } = *self;
        Some(RadarPatch { mode, aim, phase, contacts, forget, new_echoes })
    }

    fn apply(&mut self, patch: RadarPatch) {
        if patch.forget {
            self.echoes.clear();
        }
        self.echoes.extend(patch.new_echoes);
        (self.mode, self.aim, self.phase) = (patch.mode, patch.aim, patch.phase);
        self.contacts = patch.contacts;
    }
}
