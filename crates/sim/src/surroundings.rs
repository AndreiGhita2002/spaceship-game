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
    /// How far it is out of everything solid along a level ray. For what is inside, like in tunnels.
    fn way_out(&self, origin: Vec2, dir: Vec2, height: f32) -> f32 {
        /// Longer than anything solid.
        const LONG: f32 = 3000.0;
        let local = |slab: &Slab, at: Vec2| slab.frame.to_local(at.extend(0.0)).truncate();
        let mut way = 0.0;
        // From one box to the next.
        for _ in 0..200 {
            let at = origin + dir * way;
            let inside = self.slabs.iter().find(|slab| {
                (slab.bottom..slab.top).contains(&height) && slab.shape.contains(local(slab, at))
            });
            let Some(slab) = inside else { break };
            let back = slab.frame.turn_to_local(-dir);
            let left = slab.shape.raycast(local(slab, at + dir * LONG), back).unwrap_or(LONG);
            way += LONG - left + 0.01;
        }
        way
    }

    /// Distance along a level ray at some height, or infinity. Whatever is solid around its start isn't in the way.
    pub fn raycast(&self, origin: Vec2, dir: Vec2, height: f32) -> f32 {
        let wall = self
            .wall
            .filter(|_| dir.x > 0.0)
            .map(|wall| (wall - origin.x) / dir.x)
            .filter(|distance| *distance >= 0.0);
        let columns = self.columns.iter().filter_map(|c| ray_circle(origin, dir, c.pos, c.radius));
        let way_out = self.way_out(origin, dir, height);
        let slabs = self
            .slabs
            .iter()
            .chain(&self.details)
            .filter(|slab| (slab.bottom..slab.top).contains(&height))
            .filter_map(|slab| {
                let origin = slab.frame.to_local((origin + dir * way_out).extend(0.0)).truncate();
                let distance = slab.shape.raycast(origin, slab.frame.turn_to_local(dir))?;
                Some(way_out + distance)
            });
        columns.chain(wall).chain(slabs).fold(f32::INFINITY, f32::min)
    }
}
