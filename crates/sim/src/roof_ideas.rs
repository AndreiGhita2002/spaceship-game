//! Makes up a roof for a hull, as a start for whoever designs a ship. It only knows the hull and a seed of
//! its own, so it can't give away what the rooms are. The left and the right side are the same.

use std::f32::consts::FRAC_PI_2;

use glam::{Vec2, Vec3, vec2, vec3};

use crate::{
    Corner, Rng, Roof, RoofEdge, RoofItem, RoofItemKind, RoofPart,
    shapes::{self, Shape},
};

/// To 0.1 m, so that they are easy to change later.
fn tidy(value: f32) -> f32 {
    (value * 10.0).round() / 10.0
}

/// How far a hull reaches to both sides of its middle, at the closest place between two others.
fn half_width(hull: &[Vec2], from: f32, to: f32) -> f32 {
    let steps = 0..=8;
    let widths = steps.map(|i| {
        let y = from + (to - from) * i as f32 / 8.0;
        let mut reach = [0.0_f32; 2];
        for (a, b) in shapes::edges(hull) {
            if (a.y - y) * (b.y - y) <= 0.0 && a.y != b.y {
                let x = a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y);
                reach[usize::from(x > 0.0)] = reach[usize::from(x > 0.0)].max(x.abs());
            }
        }
        reach[0].min(reach[1])
    });
    widths.fold(f32::MAX, f32::min)
}

/// A rectangle with its corners cut off.
fn block(min: Vec2, max: Vec2, cut: Vec2) -> Vec<Corner> {
    let corners = [
        vec2(min.x + cut.x, min.y),
        vec2(max.x - cut.x, min.y),
        vec2(max.x, min.y + cut.y),
        vec2(max.x, max.y - cut.y),
        vec2(max.x - cut.x, max.y),
        vec2(min.x + cut.x, max.y),
        vec2(min.x, max.y - cut.y),
        vec2(min.x, min.y + cut.y),
    ];
    let mut corners: Vec<Vec2> = corners.map(|at| vec2(tidy(at.x), tidy(at.y))).to_vec();
    corners.dedup();
    corners.into_iter().map(|at| Corner { at, bend: 0.0 }).collect()
}

fn mirrored(outline: &[Corner]) -> Vec<Corner> {
    // All edges are straight.
    let flip = |corner: &Corner| Corner { at: vec2(-corner.at.x, corner.at.y), bend: 0.0 };
    outline.iter().rev().map(flip).collect()
}

/// Leaves out whatever doesn't fit.
struct Idea<'a> {
    hull: &'a [Vec2],
    roof: Roof,
}

impl Idea<'_> {
    fn part(&mut self, outline: Vec<Corner>, height: f32, edge: RoofEdge) -> bool {
        let before = self.roof.parts.len();
        let across = outline.iter().any(|c| c.at.x > 0.0) && outline.iter().any(|c| c.at.x < 0.0);
        let part = RoofPart { outline, height: tidy(height), edge, material: None };
        if !across {
            let outline = mirrored(&part.outline);
            self.roof.parts.push(RoofPart { outline, ..part.clone() });
        }
        self.roof.parts.push(part);
        let fits = self.roof.problems(self.hull).is_empty();
        if !fits {
            self.roof.parts.truncate(before);
        }
        fits
    }

    fn item(&mut self, kind: RoofItemKind, at: Vec2, turn: f32, size: Vec3) {
        let before = self.roof.items.len();
        let (at, size) = (vec2(tidy(at.x), tidy(at.y)), size.to_array().map(tidy).into());
        let item = RoofItem { kind, at, turn, size };
        let around = size.truncate().max_element() * 0.5;
        let near = |other: &RoofItem| {
            other.at.distance(at) < around + other.size.truncate().max_element() * 0.5
        };
        if self.roof.items.iter().any(near) {
            return;
        }
        if at.x != 0.0 {
            self.roof.items.push(RoofItem { at: vec2(-at.x, at.y), turn: -turn, ..item });
        }
        self.roof.items.push(item);
        if !self.roof.problems(self.hull).is_empty() {
            self.roof.items.truncate(before);
        }
    }
}

impl Roof {
    /// The same for the same hull and seed.
    pub fn idea(hull: &[Vec2], seed: u64) -> Self {
        let mut rng = Rng::of(seed, 1);
        let hull: Shape = hull.to_vec();
        let min = hull.iter().copied().reduce(Vec2::min).unwrap_or_default();
        let max = hull.iter().copied().reduce(Vec2::max).unwrap_or_default();
        let length = max.y - min.y;
        let widest = (max.x - min.x) * 0.5;
        let (height, width) =
            (tidy(rng.range(0.4, 1.2)), tidy(widest * rng.range(0.15, 0.4)).max(0.3));
        let edge = if rng.unit() < 0.6 {
            RoofEdge::Round { height, width }
        } else {
            RoofEdge::Slope { height, width }
        };
        let mut idea = Idea { hull: &hull, roof: Self { edge, ..Self::default() } };
        // Of raised parts.
        let slanted = rng.unit() < 0.6;
        let bevel = |height: f32, width: f32| {
            let (height, width) = (tidy(height), tidy(width).max(0.1));
            if slanted {
                RoofEdge::Slope { height, width }
            } else {
                RoofEdge::Round { height, width }
            }
        };

        // A spine along the middle, and smaller blocks on top of it.
        let mut from = min.y + length * rng.range(0.1, 0.25);
        let mut to = max.y - length * rng.range(0.15, 0.45);
        let mut half = half_width(&hull, from, to) * rng.range(0.35, 0.6);
        let spine = half;
        let mut top = vec2(0.0, (from + to) * 0.5);
        for _ in 0..=rng.below(3) {
            if half < 0.5 || to - from < 1.0 {
                break;
            }
            let cut = vec2(half * rng.range(0.0, 0.6), (to - from) * rng.range(0.05, 0.2));
            let outline = block(vec2(-half, from), vec2(half, to), cut);
            let height = rng.range(0.6, 1.5);
            if !idea.part(outline, height, bevel(height * rng.range(0.2, 0.7), half * 0.25)) {
                break;
            }
            top.y = (from + to) * 0.5;
            // The next one is at the stern end of it more often.
            let (length, start) = (to - from, rng.unit() * rng.unit());
            let share = rng.range(0.3, 0.6);
            from += length * (0.08 + (0.84 - share) * start);
            to = from + length * share;
            half *= rng.range(0.55, 0.8);
        }

        // Blocks to both sides.
        for _ in 0..rng.below(4) {
            let size = vec2(rng.range(1.0, 2.2), rng.range(2.0, length * 0.35));
            let from = rng.range(min.y, max.y - size.y);
            let room = half_width(&hull, from, from + size.y);
            let inner = spine + 0.3 + (room - spine - size.x - 0.6).max(0.0) * rng.unit();
            let cut = vec2(size.x, size.y) * rng.range(0.0, 0.3);
            let outline = block(vec2(inner, from), vec2(inner + size.x, from + size.y), cut);
            let height = rng.range(0.5, 1.2);
            idea.part(outline, height, bevel(height * 0.5, 0.2));
        }

        // Something tall on the highest place, and then smaller things.
        let tall = rng.range(2.0, 4.0);
        let wide = rng.range(0.6, 1.2);
        match rng.below(4) {
            0 => idea.item(RoofItemKind::Antenna, top, 0.0, vec3(0.3, 0.3, tall)),
            1 => idea.item(RoofItemKind::Dome, top, 0.0, vec3(wide, wide, wide * 0.5) * 1.5),
            _ => idea.item(RoofItemKind::Spire, top, 0.0, vec3(wide, wide, tall)),
        }
        for _ in 0..2 + rng.below(6) {
            let at = vec2(rng.range(0.0, widest), rng.range(min.y, max.y));
            let turn = if rng.unit() < 0.7 { FRAC_PI_2 } else { 0.0 };
            // Not where someone climbs up over the rim.
            if shapes::nearest(&hull, at).distance > -1.2 {
                continue;
            }
            match rng.below(4) {
                0 => {
                    let size = vec3(0.3, 0.3, rng.range(1.5, 3.0));
                    idea.item(RoofItemKind::Antenna, at, 0.0, size);
                }
                1 => {
                    let size = vec3(rng.range(2.0, 5.0), 0.3, 0.3);
                    idea.item(RoofItemKind::Pipe, at, turn, size);
                }
                _ => {
                    let size = vec3(rng.range(0.8, 1.4), rng.range(0.6, 0.9), rng.range(0.4, 0.7));
                    idea.item(RoofItemKind::Vent, at, turn, size);
                }
            }
        }
        idea.roof
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;
    use crate::Layout;

    #[test]
    fn ideas_work_on_any_hull() {
        let circle = (0..24).map(|i| Vec2::from_angle(i as f32 / 24.0 * TAU) * 5.0).collect();
        let small = vec![vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0)];
        // Beside the middle, and more to one side.
        let aside: Shape = small.iter().map(|at| *at * 4.0 + vec2(9.0, 0.0)).collect();
        let uneven = vec![vec2(-2.0, -8.0), vec2(6.0, -8.0), vec2(4.0, 8.0), vec2(-3.0, 5.0)];
        let mut counts = [0; 2];
        for hull in [Layout::demo().outline, circle, small, aside, uneven] {
            let turn = hull[0].perp_dot(hull[1]);
            for seed in 0..100 {
                let roof = Roof::idea(&hull, seed);
                assert_eq!(roof.problems(&hull), [], "{seed} {turn}");
                assert_eq!(roof, Roof::idea(&hull, seed));
                counts[0] += roof.parts.len();
                counts[1] += roof.items.len();
            }
        }
        println!("{counts:?} parts and items on 500 roofs");
        assert!(counts[0] > 700 && counts[1] > 700, "{counts:?}");
    }
}
