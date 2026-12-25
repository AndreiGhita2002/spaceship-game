//! Placeholder megastructure: an endless field of huge towers below the flight plane, generated
//! from the seed on demand so it never needs saving or sending, and columns that cross the plane.

use glam::{Vec2, Vec3, vec3};
use serde::{Deserialize, Serialize};

/// An obstacle that reaches from the abyss to far above the flight plane.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Column {
    pub pos: Vec2,
    pub radius: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tower {
    /// Centre of the top face, in world space.
    pub top: Vec3,
    /// Extents, going down from `top`.
    pub size: Vec3,
    /// 0..1, for visual variety.
    pub shade: f32,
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
    let mut state = seed ^ ((x as u32 as u64) << 32 | y as u32 as u64);
    let mut rand = || {
        // splitmix64
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    };
    let width = vec3(18.0 + 30.0 * rand(), 18.0 + 30.0 * rand(), 0.0);
    let top_z = -14.0 - 130.0 * rand();
    Tower {
        top: vec3((x as f32 + rand()) * CELL, (y as f32 + rand()) * CELL, top_z),
        size: width.with_z(top_z - ABYSS_Z),
        shade: rand(),
    }
}
