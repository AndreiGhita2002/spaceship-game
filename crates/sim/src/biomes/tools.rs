//! What the biomes use to fill their sectors.

use glam::{Vec2, vec2};

use super::Edge;
use crate::{Cell, Cells, Obstacle, Rect, Rng, SectorNode, Slat, sector_plan::Exit};

/// Nothing is this close to the straight line from the entrance to an exit, so ships fit through.
const ROUTE: f32 = 24.0;
/// Nor this close to the entrance, or to the middle of an exit.
const CLEARING: f32 = 45.0;
/// Between obstacles, so that ships fit through there too.
const GAP: f32 = 30.0;
/// Of the walls around sectors, and of `Sketch::fill_solid`. All the same, so that it looks like one piece.
pub const SOLID_TOP: f32 = 5.0;
/// Of all obstacles.
const BOTTOM: f32 = -60.0;

/// A sector that is being filled. Whatever is added with its methods leaves the way to all exits free.
pub(crate) struct Sketch<'a> {
    pub node: SectorNode,
    pub bounds: Rect,
    pub exits: &'a [Exit],
    /// Only for what is in the sector, so using it more or less doesn't change the route.
    pub rng: Rng,
    boxes: Vec<Rect>,
    solid: Vec<Rect>,
}

impl<'a> Sketch<'a> {
    pub fn new(node: SectorNode, bounds: Rect, exits: &'a [Exit], rng: Rng) -> Self {
        Self { node, bounds, exits, rng, boxes: Vec::new(), solid: Vec::new() }
    }

    /// Makes everything solid that isn't void. Whoever made the map has to leave a way to the exits.
    pub fn fill_solid(&mut self, cells: &Cells) {
        self.solid.extend(cells.boxes(Cell::Solid));
    }

    /// Adds a solid box, unless ships could get stuck because of it. Says if it did.
    #[expect(dead_code, reason = "for biomes that aren't filled yet")]
    pub fn try_box(&mut self, new: Rect) -> bool {
        let inside = self.bounds.contains(new.min - GAP) && self.bounds.contains(new.max + GAP);
        let apart = self.boxes.iter().all(|other| !overlap(new.grow(GAP), *other));
        let fits =
            inside && apart && self.exits.iter().all(|exit| leaves_way(new, exit.area.center()));
        if fits {
            self.boxes.push(new);
        }
        fits
    }

    pub fn finish(mut self, edge: Edge) -> Vec<Obstacle> {
        let walls = edge.thickness().map(|thickness| edge_walls(self.bounds, thickness));
        let walls = walls.into_iter().flatten().chain(self.solid).map(|rect| (rect, SOLID_TOP));
        let rng = &mut self.rng;
        // Not all the same, and low enough for the camera to look over them.
        let boxes = self.boxes.into_iter().map(|rect| (rect, rng.range(3.0, 6.0)));
        let all = walls.chain(boxes);
        all.map(|(rect, top)| Obstacle { shape: Slat::from(rect), bottom: BOTTOM, top }).collect()
    }
}

/// Just outside of the bounds.
fn edge_walls(Rect { min, max }: Rect, thickness: f32) -> [Rect; 4] {
    let (low, high) = (min - thickness, max + thickness);
    [
        Rect::new(low, vec2(high.x, min.y)),
        Rect::new(vec2(low.x, max.y), high),
        Rect::new(vec2(low.x, min.y), vec2(min.x, max.y)),
        Rect::new(vec2(max.x, min.y), vec2(high.x, max.y)),
    ]
}

fn overlap(a: Rect, b: Rect) -> bool {
    a.min.cmplt(b.max).all() && b.min.cmplt(a.max).all()
}

/// Can ships still fly straight from the entrance to an exit?
fn leaves_way(obstacle: Rect, exit: Vec2) -> bool {
    let shape = Slat::from(obstacle);
    if shape.distance(Vec2::ZERO) < CLEARING || shape.distance(exit) < CLEARING {
        return false;
    }
    let (dir, length) = exit.normalize_and_length();
    !shape.grow(ROUTE).raycast(Vec2::ZERO, dir).is_some_and(|distance| distance < length)
}

/// Random numbers from 0 to 1 which change smoothly from place to place.
pub(crate) struct Noise {
    min: Vec2,
    scale: f32,
    width: i32,
    values: Vec<f32>,
}

impl Noise {
    /// `scale` is about how large areas with similar numbers are, in metres.
    pub fn new(area: Rect, scale: f32, rng: &mut Rng) -> Self {
        let size = (area.size() / scale).floor().as_ivec2() + 2;
        let values = (0..size.x * size.y).map(|_| rng.unit()).collect();
        Self { min: area.min, scale, width: size.x, values }
    }

    /// Only for places in the area.
    pub fn at(&self, pos: Vec2) -> f32 {
        let pos = (pos - self.min) / self.scale;
        let (corner, part) = (pos.floor().as_ivec2(), pos.fract());
        let at = |x, y| self.values[((corner.y + y) * self.width + corner.x + x) as usize];
        let low = at(0, 0) + (at(1, 0) - at(0, 0)) * part.x;
        let high = at(0, 1) + (at(1, 1) - at(0, 1)) * part.x;
        low + (high - low) * part.y
    }
}
