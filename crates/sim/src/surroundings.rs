//! Everything fixed that ships and debris can hit and the radar can see.

use glam::Vec2;

use crate::{Frame, Slat, geom::ray_circle, megastructure::Column};

/// A box lying flat, turned any way.
pub(crate) struct Slab {
    pub frame: Frame,
    pub shape: Slat,
    /// Heights in the world.
    pub bottom: f32,
    pub top: f32,
}

#[derive(Default)]
pub(crate) struct Surroundings {
    pub columns: Vec<Column>,
    /// See `Biome::wall`.
    pub wall: Option<f32>,
    /// Surfaces and obstacles. These are solid.
    pub slabs: Vec<Slab>,
    /// What stands on them. Only the radar needs these, as they can't be reached without hitting
    /// the surface first.
    pub details: Vec<Slab>,
}

impl Surroundings {
    /// Distance along a level ray at some height, or infinity.
    pub fn raycast(&self, origin: Vec2, dir: Vec2, height: f32) -> f32 {
        let wall = self
            .wall
            .filter(|_| dir.x > 0.0)
            .map(|wall| (wall - origin.x) / dir.x)
            .filter(|distance| *distance >= 0.0);
        let columns = self.columns.iter().filter_map(|c| ray_circle(origin, dir, c.pos, c.radius));
        let slabs = self
            .slabs
            .iter()
            .chain(&self.details)
            .filter(|slab| (slab.bottom..slab.top).contains(&height))
            .filter_map(|slab| {
                let origin = slab.frame.to_local(origin.extend(0.0)).truncate();
                slab.shape.raycast(origin, slab.frame.turn_to_local(dir))
            });
        columns.chain(wall).chain(slabs).fold(f32::INFINITY, f32::min)
    }
}
