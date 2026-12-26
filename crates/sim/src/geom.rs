use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Axis-aligned rectangle on the deck.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub min: Vec2,
    pub max: Vec2,
}

impl Rect {
    pub fn new(a: Vec2, b: Vec2) -> Self {
        Self { min: a.min(b), max: a.max(b) }
    }

    pub fn center(&self) -> Vec2 {
        (self.min + self.max) * 0.5
    }

    pub fn size(&self) -> Vec2 {
        self.max - self.min
    }

    /// Counter-clockwise.
    pub fn corners(&self) -> [Vec2; 4] {
        [self.min, Vec2::new(self.max.x, self.min.y), self.max, Vec2::new(self.min.x, self.max.y)]
    }

    pub fn grow(&self, by: f32) -> Self {
        Self { min: self.min - by, max: self.max + by }
    }

    pub fn contains(&self, p: Vec2) -> bool {
        p.cmpge(self.min).all() && p.cmple(self.max).all()
    }

    /// Distance along a ray to this rectangle. `dir` must be normalised.
    /// Returns 0 if the origin is inside.
    pub fn raycast(&self, origin: Vec2, dir: Vec2) -> Option<f32> {
        let (mut near, mut far) = (0.0_f32, f32::INFINITY);
        for axis in 0..2 {
            let (o, d) = (origin[axis], dir[axis]);
            let (lo, hi) = (self.min[axis], self.max[axis]);
            if d.abs() < 1e-8 {
                if o < lo || o > hi {
                    return None;
                }
            } else {
                let (a, b) = ((lo - o) / d, (hi - o) / d);
                near = near.max(a.min(b));
                far = far.min(a.max(b));
            }
        }
        (near <= far).then_some(near)
    }

    /// Moves a circle out of this rectangle if they overlap.
    pub fn push_out(&self, center: Vec2, radius: f32) -> Vec2 {
        let closest = center.clamp(self.min, self.max);
        let delta = center - closest;
        let dist = delta.length();
        if dist >= radius {
            return center;
        }
        if dist > 1e-6 {
            return closest + delta * (radius / dist);
        }
        // Centre is inside: leave by the nearest side.
        let exits = [
            (center.x - self.min.x, Vec2::new(self.min.x - radius, center.y)),
            (self.max.x - center.x, Vec2::new(self.max.x + radius, center.y)),
            (center.y - self.min.y, Vec2::new(center.x, self.min.y - radius)),
            (self.max.y - center.y, Vec2::new(center.x, self.max.y + radius)),
        ];
        exits.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1
    }
}

/// Distance along a ray to a circle. `dir` must be normalised.
pub fn ray_circle(origin: Vec2, dir: Vec2, center: Vec2, radius: f32) -> Option<f32> {
    let to_center = center - origin;
    let along = to_center.dot(dir);
    let miss_sq = to_center.length_squared() - along * along;
    let half_chord_sq = radius * radius - miss_sq;
    if along < 0.0 || half_chord_sq < 0.0 {
        return None;
    }
    Some((along - half_chord_sq.sqrt()).max(0.0))
}
