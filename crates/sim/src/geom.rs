use glam::{Vec2, Vec2Swizzles, Vec3};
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
}

/// A rectangle turned any way.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slat {
    pub middle: Vec2,
    /// Unit vector in the direction of its length.
    pub along: Vec2,
    /// Half of its length and width.
    pub half: Vec2,
}

impl From<Rect> for Slat {
    fn from(rect: Rect) -> Self {
        Self { middle: rect.center(), along: Vec2::X, half: rect.size() * 0.5 }
    }
}

impl Slat {
    /// Around the line between two points.
    pub fn between(a: Vec2, b: Vec2, width: f32) -> Self {
        let (along, length) = (b - a).normalize_and_length();
        Self { middle: a.midpoint(b), along, half: Vec2::new(length, width) * 0.5 }
    }

    /// The middles of both ends, along it.
    pub fn ends(&self) -> [Vec2; 2] {
        [-1.0, 1.0].map(|side| self.middle + self.along * self.half.x * side)
    }

    /// The same as a `Rect`, if it isn't slanted.
    pub(crate) fn straight(&self) -> Option<Rect> {
        let half = if self.along.y.abs() < 1e-6 {
            self.half
        } else if self.along.x.abs() < 1e-6 {
            self.half.yx()
        } else {
            return None;
        };
        Some(Rect { min: self.middle - half, max: self.middle + half })
    }

    fn own(&self) -> Rect {
        Rect { min: -self.half, max: self.half }
    }

    fn turn_in(&self, dir: Vec2) -> Vec2 {
        Vec2::new(self.along.dot(dir), self.along.perp_dot(dir))
    }

    /// Counter-clockwise.
    pub fn corners(&self) -> [Vec2; 4] {
        self.own().corners().map(|corner| self.middle + self.along.rotate(corner))
    }

    pub fn grow(&self, by: f32) -> Self {
        Self { half: self.half + by, ..*self }
    }

    pub fn contains(&self, p: Vec2) -> bool {
        self.own().contains(self.turn_in(p - self.middle))
    }

    /// The point in it that is closest to `p`.
    pub fn closest(&self, p: Vec2) -> Vec2 {
        let own = self.turn_in(p - self.middle).clamp(-self.half, self.half);
        self.middle + self.along.rotate(own)
    }

    /// 0 inside.
    pub fn distance(&self, p: Vec2) -> f32 {
        let p = self.turn_in(p - self.middle);
        p.distance(p.clamp(-self.half, self.half))
    }

    /// Like `Rect::raycast`.
    pub fn raycast(&self, origin: Vec2, dir: Vec2) -> Option<f32> {
        // Most are nowhere near.
        let to = self.middle - origin;
        if dir.perp_dot(to).abs() > self.half.element_sum() {
            return None;
        }
        self.own().raycast(-self.turn_in(to), self.turn_in(dir))
    }

    /// Like `Rect::raycast_box`.
    pub fn raycast_box(&self, origin: Vec3, dir: Vec3, bottom: f32, top: f32) -> Option<f32> {
        let from = self.turn_in(origin.truncate() - self.middle).extend(origin.z);
        self.own().raycast_box(from, self.turn_in(dir.truncate()).extend(dir.z), bottom, top)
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
    fn turned_rectangles_work_like_straight_ones() {
        let rect = Rect::new(Vec2::new(2.0, -1.0), Vec2::new(3.0, 5.0));
        let turn = Vec2::from_angle(0.7);
        let slat = Slat::from(rect);
        let turned = Slat { middle: turn.rotate(slat.middle), along: turn, ..slat };
        for angle in 0..60 {
            let dir = Vec2::from_angle(angle as f32 * 0.1);
            let (a, b) =
                (rect.raycast(Vec2::ZERO, dir), turned.raycast(Vec2::ZERO, turn.rotate(dir)));
            assert_eq!(a.is_some(), b.is_some(), "{angle}");
            assert!((a.unwrap_or(0.0) - b.unwrap_or(0.0)).abs() < 1e-3);
        }
        assert!((turned.distance(Vec2::ZERO) - 2.0).abs() < 1e-5);
        let upright = Slat::between(Vec2::ZERO, Vec2::Y * 4.0, 1.0).straight();
        assert_eq!(upright, Some(Rect::new(Vec2::new(-0.5, 0.0), Vec2::new(0.5, 4.0))));
    }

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
