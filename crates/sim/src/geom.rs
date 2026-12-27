use glam::{Vec2, Vec3};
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

    /// The same for a box standing on this rectangle, between two heights.
    pub fn raycast_box(&self, origin: Vec3, dir: Vec3, bottom: f32, top: f32) -> Option<f32> {
        let (mut near, mut far) = (0.0_f32, f32::INFINITY);
        let (min, max) = (self.min.extend(bottom), self.max.extend(top));
        for axis in 0..3 {
            let (o, d) = (origin[axis], dir[axis]);
            if d.abs() < 1e-8 {
                if o < min[axis] || o > max[axis] {
                    return None;
                }
            } else {
                let (a, b) = ((min[axis] - o) / d, (max[axis] - o) / d);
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

/// Distance along a ray to everything within `radius` of the line from `a` to `b`. `dir` must be
/// normalised. Returns 0 if the origin is inside.
pub fn ray_capsule(origin: Vec3, dir: Vec3, a: Vec3, b: Vec3, radius: f32) -> Option<f32> {
    let (line, from_a) = (b - a, origin - a);
    let along = (from_a.dot(line) / line.length_squared().max(1e-9)).clamp(0.0, 1.0);
    if from_a.distance(line * along) <= radius {
        return Some(0.0);
    }
    // The round side.
    let (ll, ld, lo) = (line.length_squared(), line.dot(dir), line.dot(from_a));
    let qa = ll - ld * ld;
    let qb = ll * from_a.dot(dir) - lo * ld;
    let qc = ll * (from_a.length_squared() - radius * radius) - lo * lo;
    let h = qb * qb - qa * qc;
    if qa > 1e-9 && h >= 0.0 {
        let t = (-qb - h.sqrt()) / qa;
        if t >= 0.0 && (0.0..=ll).contains(&(lo + t * ld)) {
            return Some(t);
        }
    }
    // The ends.
    let ball = |center: Vec3| {
        let to_center = center - origin;
        let along = to_center.dot(dir);
        let h = radius * radius - (to_center - dir * along).length_squared();
        (h >= 0.0 && along >= 0.0).then(|| along - h.sqrt())
    };
    [ball(a), ball(b)].into_iter().flatten().min_by(f32::total_cmp)
}

#[cfg(test)]
mod tests {
    use glam::vec3;

    use super::*;

    #[test]
    fn rays_hit_the_side_and_the_ends_of_capsules() {
        let hit = |origin, dir: Vec3| {
            ray_capsule(origin, dir.normalize(), Vec3::ZERO, Vec3::Z * 2.0, 0.5)
        };
        assert_eq!(hit(vec3(-3.0, 0.0, 1.0), Vec3::X), Some(2.5));
        assert_eq!(hit(vec3(0.0, 0.0, 5.0), Vec3::NEG_Z), Some(2.5));
        assert!((hit(vec3(-3.0, 0.0, -0.4), Vec3::X).unwrap() - 2.7).abs() < 1e-5);
        assert_eq!(hit(vec3(-3.0, 0.0, 2.6), Vec3::X), None);
        assert_eq!(hit(vec3(-3.0, 0.0, 1.0), Vec3::NEG_X), None, "behind");
        assert_eq!(hit(vec3(0.1, 0.0, 1.0), Vec3::X), Some(0.0), "inside");
    }
}
