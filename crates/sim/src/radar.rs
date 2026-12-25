use std::{collections::BTreeSet, f32::consts::TAU};

use glam::{Vec2, vec2};
use serde::{Deserialize, Serialize};

use crate::{DT, Ship, geom::ray_circle, megastructure::Column};

/// Half the width of the area scanned in manual mode, in radians.
const MANUAL_HALF_SECTOR: f32 = 0.35;
/// Seconds for a full turn in automatic mode.
const AUTO_PERIOD: f32 = 4.0;
/// Seconds to sweep the manual sector there and back.
const MANUAL_PERIOD: f32 = 1.2;
const RAYS_PER_TICK: u32 = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RadarMode {
    /// Turns all the way round, with nobody needed.
    #[default]
    Auto,
    /// Sweeps a narrow area, further out. Stays where it was last pointed.
    Manual,
    Off,
}

impl RadarMode {
    pub fn range(self) -> f32 {
        match self {
            Self::Auto => 100.0,
            Self::Manual => 160.0,
            Self::Off => 0.0,
        }
    }
}

/// Finds things that cross the flight plane and remembers where they were.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Radar {
    pub mode: RadarMode,
    /// Middle of the manual scan area. Ship-local angle from +X.
    pub aim: f32,
    /// Where in its sweep the beam is, 0..1.
    phase: f32,
    /// World grid cells where something was detected. This is the environment map.
    echoes: BTreeSet<(i32, i32)>,
}

impl Radar {
    /// Size of an echo in metres.
    pub const CELL: f32 = 4.0;

    pub(crate) fn step(&mut self, ship: &Ship, columns: &[Column]) {
        let period = match self.mode {
            RadarMode::Auto => AUTO_PERIOD,
            RadarMode::Manual => MANUAL_PERIOD,
            RadarMode::Off => return,
        };
        let origin = ship.pos.truncate();
        for _ in 0..RAYS_PER_TICK {
            self.phase = (self.phase + DT / period / RAYS_PER_TICK as f32).fract();
            let dir = Vec2::from_angle(self.beam() + ship.heading);
            let hit = columns
                .iter()
                .filter_map(|c| ray_circle(origin, dir, c.pos, c.radius))
                .fold(f32::INFINITY, f32::min);
            if hit <= self.mode.range() {
                let cell = ((origin + dir * hit) / Self::CELL).floor();
                self.echoes.insert((cell.x as i32, cell.y as i32));
            }
        }
    }

    /// Direction the beam points now. Ship-local angle from +X.
    pub fn beam(&self) -> f32 {
        match self.mode {
            // Clockwise, like the real thing.
            RadarMode::Auto | RadarMode::Off => -self.phase * TAU,
            RadarMode::Manual => {
                let there_and_back = 1.0 - (self.phase * 2.0 - 1.0).abs();
                self.aim + (there_and_back * 2.0 - 1.0) * MANUAL_HALF_SECTOR
            }
        }
    }

    /// Everything detected so far, as world positions.
    pub fn echoes(&self) -> impl Iterator<Item = Vec2> {
        self.echoes.iter().map(|&(x, y)| (vec2(x as f32, y as f32) + 0.5) * Self::CELL)
    }
}
