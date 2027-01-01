//! Changes to what is on the roof. With `both`, the other side of the ship changes in the same way: what
//! has a mirror image keeps it, and what goes across the middle stays symmetrical.

use std::f32::consts::PI;

use glam::{Vec2, vec2};
use sim::{Corner, Floorplan, RoofEdge, RoofItem, RoofPart};

use crate::{
    document::{self, OutlineId, remove_corner, tidy},
    geometry::{self, SAME, same},
};

/// The mirror image of something.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Twin {
    None,
    /// It goes across the middle.
    Itself,
    Other(usize),
}

pub fn flip(at: Vec2) -> Vec2 {
    vec2(-at.x, at.y)
}

/// Do they have the same corners, wherever they start?
fn same_outline(a: &[Corner], b: &[Corner]) -> bool {
    let fits = |shift: usize| {
        a.iter().zip(b.iter().cycle().skip(shift)).all(|(a, b)| {
            // Rounded separately.
            a.at.distance(b.at) < SAME * 2.0 && (a.bend - b.bend).abs() < 1e-3
        })
    };
    a.len() == b.len() && (0..b.len()).any(fits)
}

fn twin_of_part(plan: &Floorplan, part: usize) -> Twin {
    let parts = &plan.roof.parts;
    let image = document::mirrored(&parts[part].outline);
    if same_outline(&image, &parts[part].outline) {
        return Twin::Itself;
    }
    let mut others = (0..parts.len()).filter(|i| *i != part);
    others.find(|i| same_outline(&image, &parts[*i].outline)).map_or(Twin::None, Twin::Other)
}

/// The mirror image of a part, if that is another one.
pub fn other_side(plan: &Floorplan, part: usize) -> Option<usize> {
    if let Twin::Other(other) = twin_of_part(plan, part) { Some(other) } else { None }
}

fn mirrored_item(item: RoofItem) -> RoofItem {
    RoofItem { at: flip(item.at), turn: -item.turn, ..item }
}

fn twin_of_item(plan: &Floorplan, item: usize) -> Twin {
    let items = &plan.roof.items;
    let image = mirrored_item(items[item]);
    let matches = |other: &RoofItem| {
        // Turning them around changes nothing.
        let turned = (other.turn - image.turn).rem_euclid(PI);
        other.kind == image.kind
            && other.at.distance(image.at) < SAME * 2.0
            && other.size.distance(image.size) < SAME * 2.0
            && turned.min(PI - turned) < 1e-2
    };
    if matches(&items[item]) {
        return Twin::Itself;
    }
    let mut others = (0..items.len()).filter(|i| *i != item);
    others.find(|i| matches(&items[*i])).map_or(Twin::None, Twin::Other)
}

/// `change` also gets whether it has to stay symmetrical.
pub fn change_part(
    plan: &mut Floorplan,
    part: usize,
    both: bool,
    change: impl FnOnce(&mut RoofPart, bool),
) {
    let twin = if both { twin_of_part(plan, part) } else { Twin::None };
    let parts = &mut plan.roof.parts;
    change(&mut parts[part], twin == Twin::Itself);
    if let Twin::Other(other) = twin {
        let outline = document::mirrored(&parts[part].outline);
        parts[other] = RoofPart { outline, ..parts[part].clone() };
    }
}

pub fn change_item(
    plan: &mut Floorplan,
    item: usize,
    both: bool,
    change: impl FnOnce(&mut RoofItem),
) {
    let twin = if both { twin_of_item(plan, item) } else { Twin::None };
    let items = &mut plan.roof.items;
    change(&mut items[item]);
    match twin {
        Twin::Other(other) => items[other] = mirrored_item(items[item]),
        // Those in the middle stay there.
        Twin::Itself => items[item].at.x = 0.0,
        Twin::None => {}
    }
}

/// The corner at the mirror image of another one, in a symmetrical outline.
fn partner(outline: &[Corner], corner: usize) -> usize {
    let away = |i: &usize| outline[*i].at.distance(flip(outline[corner].at));
    (0..outline.len()).min_by(|a, b| away(a).total_cmp(&away(b))).unwrap_or(corner)
}

/// The same for the edge that starts at a corner.
fn partner_edge(outline: &[Corner], edge: usize) -> usize {
    partner(outline, (edge + 1) % outline.len())
}

pub fn move_corners(plan: &mut Floorplan, part: usize, corners: &[usize], by: Vec2, both: bool) {
    change_part(plan, part, both, |part, symmetrical| {
        let outline = &mut part.outline;
        let mut moves: Vec<(usize, Vec2)> = corners.iter().map(|i| (*i, by)).collect();
        if symmetrical {
            let partners: Vec<usize> = corners.iter().map(|i| partner(outline, *i)).collect();
            if partners.iter().any(|partner| corners.contains(partner)) {
                moves.iter_mut().for_each(|(_, by)| by.x = 0.0);
            } else {
                moves.extend(partners.iter().map(|i| (*i, flip(by))));
            }
        }
        moves.into_iter().for_each(|(i, by)| outline[i].at = tidy(outline[i].at + by));
    });
}

/// Together with everything that stands on it.
pub fn move_part(plan: &mut Floorplan, part: usize, by: Vec2, both: bool) {
    let around = geometry::polygon(&plan.roof.parts[part].outline, 0.05);
    let size = geometry::area(&around);
    let is_on = |other: &RoofPart| {
        let polygon = geometry::polygon(&other.outline, 0.05);
        let middle = polygon.iter().sum::<Vec2>() / polygon.len().max(1) as f32;
        geometry::area(&polygon) < size && geometry::contains(&around, middle)
    };
    let parts = plan.roof.parts.iter().enumerate();
    let parts = parts.filter(|(i, other)| *i != part && is_on(other)).map(|(i, _)| i);
    let mut parts: Vec<usize> = [part].into_iter().chain(parts).collect();
    let items = plan.roof.items.iter().enumerate();
    let items = items.filter(|(_, item)| geometry::contains(&around, item.at)).map(|(i, _)| i);
    let mut items: Vec<usize> = items.collect();
    let twin = if both { twin_of_part(plan, part) } else { Twin::None };
    let by = if twin == Twin::Itself { vec2(0.0, by.y) } else { by };
    // What moves as the twin of something else must not move twice.
    while let Some(i) = parts.first().copied() {
        let twin = if both { twin_of_part(plan, i) } else { Twin::None };
        parts.retain(|other| *other != i && Twin::Other(*other) != twin);
        change_part(plan, i, both, |part, symmetrical| {
            let by = if symmetrical { vec2(0.0, by.y) } else { by };
            part.outline.iter_mut().for_each(|corner| corner.at = tidy(corner.at + by));
        });
    }
    while let Some(i) = items.first().copied() {
        let twin = if both { twin_of_item(plan, i) } else { Twin::None };
        items.retain(|other| *other != i && Twin::Other(*other) != twin);
        change_item(plan, i, both, |item| item.at = tidy(item.at + by));
    }
}

/// Only outwards, as parts have to be convex.
pub fn bend(plan: &mut Floorplan, part: usize, edge: usize, bend: f32, both: bool) {
    change_part(plan, part, both, |part, symmetrical| {
        let other = if symmetrical { partner_edge(&part.outline, edge) } else { edge };
        for i in [edge, other] {
            part.outline[i].bend = bend.clamp(0.0, PI);
        }
    });
}

/// Adds a corner on an edge. Returns its number.
pub fn split(plan: &mut Floorplan, part: usize, edge: usize, along: f32, both: bool) -> usize {
    let mut added = edge + 1;
    change_part(plan, part, both, |part, symmetrical| {
        let outline = &mut part.outline;
        let at = geometry::edge(outline, edge).point(along);
        let mut splits = vec![(edge, along)];
        if symmetrical {
            splits.push((partner_edge(outline, edge), 1.0 - along));
        }
        // From the end, so that the numbers and places of the others stay right.
        splits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)));
        if let [(a, far), (b, near)] = splits[..]
            && a == b
        {
            splits[1].1 = near / far;
            if (far - near) * geometry::edge(outline, a).length() < SAME {
                splits.pop();
            }
        }
        splits.iter().for_each(|(edge, along)| document::split(outline, *edge, *along));
        let away = |i: &usize| outline[*i].at.distance(at);
        let closest = (0..outline.len()).min_by(|a, b| away(a).total_cmp(&away(b)));
        added = closest.unwrap_or(added);
    });
    added
}

/// Unless there would be too few left.
pub fn remove_corner_of(plan: &mut Floorplan, part: usize, corner: usize, both: bool) {
    change_part(plan, part, both, |part, symmetrical| {
        let mut corners = vec![corner];
        if symmetrical {
            corners.push(partner(&part.outline, corner));
        }
        corners.sort_by(|a, b| b.cmp(a));
        corners.dedup();
        if part.outline.len() >= corners.len() + 3 {
            corners.into_iter().for_each(|i| remove_corner(&mut part.outline, i));
        }
    });
}

pub fn remove_part(plan: &mut Floorplan, part: usize, both: bool) {
    let twin = if both { twin_of_part(plan, part) } else { Twin::None };
    remove(&mut plan.roof.parts, part, twin);
}

pub fn remove_item(plan: &mut Floorplan, item: usize, both: bool) {
    let twin = if both { twin_of_item(plan, item) } else { Twin::None };
    remove(&mut plan.roof.items, item, twin);
}

fn remove<T>(all: &mut Vec<T>, index: usize, twin: Twin) {
    let mut gone = vec![index];
    if let Twin::Other(other) = twin {
        gone.push(other);
    }
    gone.sort_by(|a, b| b.cmp(a));
    gone.into_iter().for_each(|i| _ = all.remove(i));
}

/// Raises what is between some points, or the smallest convex shape around it. Along the hull, it follows its
/// curves. With `both`, shapes across the middle become symmetrical. Returns its number.
pub fn raise(plan: &mut Floorplan, points: &[Vec2], both: bool) -> Option<usize> {
    let mut points = points.to_vec();
    points.dedup_by(|a, b| same(*a, *b));
    if geometry::area(&points) < 0.0 {
        points.reverse();
    }
    let bend =
        |i: usize| document::wall_bend(plan, 0, points[i], points[(i + 1) % points.len()]).max(0.0);
    let outline = points.iter().enumerate().map(|(i, at)| Corner { at: *at, bend: bend(i) });
    let outline = outline.collect();
    raise_outline(plan, outline, both)
}

/// Like `raise`, with the shape of a room.
pub fn raise_room(plan: &mut Floorplan, deck: usize, room: usize, both: bool) -> Option<usize> {
    let outline = document::outline(plan, OutlineId::Room { deck, room })?.clone();
    raise_outline(plan, outline, both)
}

fn raise_outline(plan: &mut Floorplan, outline: Vec<Corner>, both: bool) -> Option<usize> {
    let across = |outline: &[Corner]| {
        outline.iter().any(|c| c.at.x < -SAME) && outline.iter().any(|c| c.at.x > SAME)
    };
    let mut outline = outline;
    let polygon = geometry::polygon(&outline, 0.15);
    let image = document::mirrored(&outline);
    let uneven = both && across(&outline) && !same_outline(&image, &outline);
    if polygon.len() < 3 || uneven || !geometry::is_convex(&outline) {
        let mut points = polygon;
        if uneven {
            points.extend(geometry::polygon(&image, 0.15));
        }
        outline = convex(points).into_iter().map(|at| Corner { at: tidy(at), bend: 0.0 }).collect();
    }
    if outline.len() < 3 || geometry::area(&geometry::polygon(&outline, 0.1)) < 0.05 {
        return None;
    }
    let edge = RoofEdge::Slope { height: 0.2, width: 0.2 };
    let part = RoofPart { outline, height: 0.8, edge, material: None };
    let parts = &mut plan.roof.parts;
    if both && !across(&part.outline) {
        parts.push(RoofPart { outline: document::mirrored(&part.outline), ..part.clone() });
    }
    parts.push(part);
    Some(parts.len() - 1)
}

/// The smallest convex shape around some points.
fn convex(mut points: Vec<Vec2>) -> Vec<Vec2> {
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    let half = |points: &mut dyn Iterator<Item = Vec2>| {
        let mut half: Vec<Vec2> = Vec::new();
        for at in points {
            while let [.., a, b] = half[..]
                && (b - a).perp_dot(at - b) < 1e-3
            {
                half.pop();
            }
            half.push(at);
        }
        half.pop();
        half
    };
    let mut shape = half(&mut points.iter().copied());
    shape.extend(half(&mut points.iter().rev().copied()));
    shape
}

/// With another one on the other side, unless it is in the middle.
pub fn add_item(plan: &mut Floorplan, item: RoofItem, both: bool) -> usize {
    let items = &mut plan.roof.items;
    if both && item.at.x.abs() > SAME {
        items.push(mirrored_item(item));
    }
    items.push(item);
    items.len() - 1
}

#[cfg(test)]
mod tests {
    use glam::vec3;
    use sim::RoofItemKind;

    use super::*;
    use crate::document::tests::small_ship;

    const LEFT: [Vec2; 4] = [vec2(-5.0, 0.0), vec2(-2.0, 0.0), vec2(-2.0, 3.0), vec2(-5.0, 3.0)];
    const MIDDLE: [Vec2; 4] = [vec2(-1.5, 0.0), vec2(1.5, 0.0), vec2(1.5, 3.0), vec2(-1.5, 3.0)];

    fn corners(plan: &Floorplan, part: usize) -> Vec<Vec2> {
        plan.roof.parts[part].outline.iter().map(|corner| corner.at).collect()
    }

    fn has(plan: &Floorplan, part: usize, x: f32, y: f32) -> bool {
        corners(plan, part).iter().any(|at| same(*at, vec2(x, y)))
    }

    /// Everything has its mirror image, and the game can build it.
    fn check(plan: &Floorplan) {
        for part in 0..plan.roof.parts.len() {
            assert_ne!(twin_of_part(plan, part), Twin::None, "{:?}", plan.roof.parts[part]);
        }
        for item in 0..plan.roof.items.len() {
            assert_ne!(twin_of_item(plan, item), Twin::None);
        }
        assert_eq!(plan.roof_problems(), []);
    }

    #[test]
    fn parts_on_one_side_have_a_twin() {
        let mut plan = small_ship();
        let part = raise(&mut plan, &LEFT, true).unwrap();
        assert_eq!((part, plan.roof.parts.len()), (1, 2));
        assert!(has(&plan, 0, 5.0, 3.0));
        let corner = corners(&plan, part).iter().position(|at| *at == vec2(-5.0, 3.0)).unwrap();
        move_corners(&mut plan, part, &[corner], vec2(-0.5, 1.0), true);
        assert!(has(&plan, 1, -5.5, 4.0) && has(&plan, 0, 5.5, 4.0));
        check(&plan);
        let edge = corners(&plan, part).iter().position(|at| *at == vec2(-5.0, 0.0)).unwrap();
        bend(&mut plan, part, edge, 0.5, true);
        let added = split(&mut plan, part, edge, 0.3, true);
        assert_eq!(corners(&plan, 1).len(), 5);
        check(&plan);
        remove_corner_of(&mut plan, part, added, true);
        assert_eq!([0, 1].map(|part| corners(&plan, part).len()), [4, 4]);
        change_part(&mut plan, 0, true, |part, _| part.height = 1.7);
        assert_eq!(plan.roof.parts[1].height, 1.7);
        check(&plan);
        // Alone.
        change_part(&mut plan, 0, false, |part, _| part.height = 0.7);
        assert_eq!(plan.roof.parts[1].height, 1.7);
        remove_part(&mut plan, 0, true);
        assert!(plan.roof.parts.is_empty());
    }

    #[test]
    fn parts_across_the_middle_stay_symmetrical() {
        let mut plan = small_ship();
        let part = raise(&mut plan, &MIDDLE, true).unwrap();
        assert_eq!(plan.roof.parts.len(), 1);
        move_corners(&mut plan, part, &[1], vec2(0.5, -1.0), true);
        assert!(has(&plan, 0, 2.0, -1.0) && has(&plan, 0, -2.0, -1.0));
        // The edge at the bow is its own mirror image.
        move_corners(&mut plan, part, &[2, 3], vec2(1.0, 1.0), true);
        assert!(has(&plan, 0, 1.5, 4.0) && has(&plan, 0, -1.5, 4.0));
        check(&plan);
        for along in [0.5, 0.2, 0.9] {
            let mut plan = plan.clone();
            let added = split(&mut plan, part, 2, along, true);
            assert_eq!(corners(&plan, 0).len(), if along == 0.5 { 5 } else { 6 });
            assert!((corners(&plan, 0)[added].x - (1.5 - 3.0 * along)).abs() < 1e-3);
            check(&plan);
            remove_corner_of(&mut plan, part, added, true);
            assert_eq!(corners(&plan, 0).len(), 4);
        }
        bend(&mut plan, part, 1, 0.6, true);
        assert_eq!(plan.roof.parts[0].outline.iter().filter(|c| c.bend == 0.6).count(), 2);
        check(&plan);
        // Drawn on both sides, but not the same.
        let mut plan = small_ship();
        raise(&mut plan, &[vec2(-1.0, 0.0), vec2(3.0, 0.0), vec2(0.0, 4.0)], true).unwrap();
        assert!(has(&plan, 0, -3.0, 0.0) && has(&plan, 0, 3.0, 0.0));
        check(&plan);
    }

    #[test]
    fn moving_a_part_takes_along_what_is_on_it() {
        let mut plan = small_ship();
        let part = raise(&mut plan, &LEFT, true).unwrap();
        let small = LEFT.map(|at| vec2(-3.5, 1.5) + (at - vec2(-3.5, 1.5)) * 0.5);
        raise(&mut plan, &small, true).unwrap();
        let size = vec3(0.3, 0.3, 2.0);
        let item = RoofItem { kind: RoofItemKind::Antenna, at: vec2(-3.5, 1.5), turn: 0.3, size };
        add_item(&mut plan, item, true);
        check(&plan);
        move_part(&mut plan, part, vec2(1.0, -2.0), true);
        assert!(has(&plan, 1, -1.0, -2.0) && has(&plan, 0, 1.0, -2.0));
        assert!(has(&plan, 3, -1.75, -1.25) && has(&plan, 2, 1.75, -1.25));
        assert_eq!(plan.roof.items[1].at, vec2(-2.5, -0.5));
        assert_eq!(plan.roof.items[0].at, vec2(2.5, -0.5));
        check(&plan);

        // With two of them on one in the middle.
        let mut plan = small_ship();
        let part = raise(&mut plan, &LEFT.map(|at| vec2(at.x * 2.0 + 7.0, at.y)), true).unwrap();
        for x in [-1.0, 0.0] {
            add_item(&mut plan, RoofItem { at: vec2(x, 1.0), turn: 0.0, ..item }, true);
        }
        move_part(&mut plan, part, vec2(1.0, 1.0), true);
        let places: Vec<Vec2> = plan.roof.items.iter().map(|item| item.at).collect();
        assert_eq!(places, [vec2(1.0, 2.0), vec2(-1.0, 2.0), vec2(0.0, 2.0)]);
        check(&plan);
    }

    #[test]
    fn rooms_can_be_raised_with_their_shape() {
        let mut plan = small_ship();
        // Round, and in the middle.
        raise_room(&mut plan, 0, 0, true).unwrap();
        assert_eq!(plan.roof.parts.len(), 1);
        assert!(plan.roof.parts[0].outline.iter().filter(|c| c.bend > 0.7).count() == 2);
        check(&plan);
        raise_room(&mut plan, 0, 2, false).unwrap();
        assert_eq!(corners(&plan, 1).len(), 4);
        // An L becomes convex.
        let shape = [(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (1.0, 1.0), (1.0, 3.0), (0.0, 3.0)];
        let mut plan = small_ship();
        raise(&mut plan, &shape.map(Vec2::from), false).unwrap();
        assert_eq!(corners(&plan, 0).len(), 5);
        assert_eq!(plan.roof_problems(), []);
        assert_eq!(raise(&mut plan, &[Vec2::ZERO, Vec2::X, Vec2::X * 2.0], true), None);
    }
}
