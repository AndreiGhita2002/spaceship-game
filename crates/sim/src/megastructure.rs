//! Placeholder megastructure: an endless field of huge towers below the flight plane, generated
//! from the seed on demand so it never needs saving or sending, and columns that cross the plane.

use glam::{Vec2, Vec3, vec2, vec3};
use serde::{Deserialize, Serialize};

use crate::{Frame, Rng, Slat};

/// What kind of place a sector is. What that means is in `biomes`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Biome {
    /// Dark, dusty towers with lamps on them.
    #[default]
    Towers,
    /// A flat concrete plain, with the sun shining through a broken ceiling high above.
    Concrete,
    /// Outside the megastructure, next to one of its walls, with nothing but stars beyond.
    Space,
    /// Nothing at all, for testing. This and the next two are for sectors, and the ones above only
    /// to look at.
    Debug,
    /// Open space, with some rocks drifting around.
    Outside,
    /// Passages for whoever kept the megastructure running.
    MaintenanceAccess,
}

impl Biome {
    pub const ALL: [Self; 6] = [
        Self::Towers,
        Self::Concrete,
        Self::Space,
        Self::Debug,
        Self::Outside,
        Self::MaintenanceAccess,
    ];

    /// The columns in this biome.
    pub fn columns(self) -> Vec<Column> {
        match self {
            // Off the starboard bow: visible from the bridge, and in radar range.
            Self::Towers => vec![Column { pos: vec2(22.0, 60.0), radius: 7.0 }],
            _ => Vec::new(),
        }
    }

    /// Can people breathe outside? If not, ships lose air through holes.
    pub fn breathable(self) -> bool {
        self != Self::Space
    }

    /// Where the landing platform is. Its near edge is beside the ship at the start, level with the
    /// lower deck. The biomes of sectors have none.
    pub fn landing(self) -> Option<Frame> {
        let has_one = matches!(self, Self::Towers | Self::Concrete | Self::Space);
        has_one.then(|| Frame::at(vec3(16.5, 4.0, LANDING_Z)))
    }

    /// Some biomes have an endless wall along the Y axis. Everything past this X is solid.
    pub fn wall(self) -> Option<f32> {
        (self == Self::Space).then_some(WALL_X)
    }
}

/// Just under the ship's lower deck, so that its ramp rests on it.
pub const LANDING_Z: f32 = -2.6;

/// To starboard of where the ship starts.
const WALL_X: f32 = 26.0;
/// Where the wall in the space biome ends, though some parts hang lower.
pub const WALL_BOTTOM: f32 = -36.0;

/// Height of the plain in the concrete biome.
pub const GROUND_Z: f32 = -140.0;

/// An obstacle that reaches from the abyss to far above the flight plane.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Column {
    pub pos: Vec2,
    pub radius: f32,
}

/// A solid box, turned any way. It has to cross the flight plane, as ships hit it at any height.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Obstacle {
    pub shape: Slat,
    /// Heights in the world.
    pub bottom: f32,
    pub top: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tower {
    /// Centre of the top face, in world space.
    pub top: Vec3,
    /// Extents, going down from `top`.
    pub size: Vec3,
    /// 0..1, for visual variety.
    pub shade: f32,
    /// Towers with lights on them have a number from 0 to 1, for choosing the colour.
    pub lamp: Option<f32>,
}

const CELL: f32 = 55.0;
/// Every tower and column starts here.
pub const ABYSS_Z: f32 = -260.0;

/// All towers in the grid cells within `radius` of `around`.
pub fn towers_near(seed: u64, around: Vec3, radius: f32) -> impl Iterator<Item = Tower> {
    let cell = |v: f32| (v / CELL).floor() as i32;
    let (x0, x1) = (cell(around.x - radius), cell(around.x + radius));
    let (y0, y1) = (cell(around.y - radius), cell(around.y + radius));
    (y0..=y1).flat_map(move |y| (x0..=x1).map(move |x| tower(seed, x, y)))
}

fn tower(seed: u64, x: i32, y: i32) -> Tower {
    let mut rng = Rng(seed ^ ((x as u32 as u64) << 32 | y as u32 as u64));
    let mut rand = || rng.unit();
    let width = vec3(18.0 + 30.0 * rand(), 18.0 + 30.0 * rand(), 0.0);
    let top_z = -14.0 - 130.0 * rand();
    Tower {
        top: vec3((x as f32 + rand()) * CELL, (y as f32 + rand()) * CELL, top_z),
        size: width.with_z(top_z - ABYSS_Z),
        shade: rand(),
        lamp: (rand() < 0.45).then(rand),
    }
}
