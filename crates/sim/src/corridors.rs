//! Finds what is left between the rooms of a floorplan. Whatever is enclosed by walls and isn't a room is a
//! corridor. Nobody has to draw those, and they change by themselves when rooms do.

use std::collections::BTreeSet;

use glam::Vec2;

use crate::{
    Floorplan, RoomKind,
    shapes::{self, encloses},
    shipwright::{Edge, SAME, points, trace},
};

/// Smaller gaps are mistakes and not corridors, in square metres.
const SMALLEST: f32 = 0.5;

impl Floorplan {
    /// The outlines of all enclosed spaces on a deck that are no rooms. Curves are cut into straight pieces.
    /// Around a room that stands alone, the outline goes to it, around it, and back along the same line.
    pub fn corridors(&self, deck: usize) -> Vec<Vec<Vec2>> {
        let Some(deck) = self.decks.get(deck) else { return Vec::new() };
        let rooms: Vec<Vec<Edge>> = deck.rooms.iter().map(|room| trace(&room.outline)).collect();
        let walls = trace(&self.outline).into_iter().chain(rooms.iter().flatten().copied());
        let rooms: Vec<Vec<Vec2>> = rooms.iter().map(|edges| points(edges)).collect();
        let is_corridor = |space: &Vec<Vec2>| {
            let pieces = shapes::triangles(space);
            let largest = pieces.iter().max_by(|a, b| shapes::area(a).total_cmp(&shapes::area(b)));
            let Some(largest) = largest else { return false };
            let middle = largest.iter().sum::<Vec2>() / largest.len() as f32;
            shapes::area(space) > SMALLEST && !rooms.iter().any(|room| encloses(room, middle))
        };
        spaces(walls.map(|edge| edge.ends)).into_iter().filter(is_corridor).collect()
    }

    /// What has to be among the choices of rooms. Corridors that are there anyway are left out: those that nobody
    /// drew, and rooms without any choice.
    pub fn needs_from_rooms(&self) -> Vec<RoomKind> {
        let mut needs = self.needs.clone();
        if needs.contains(&RoomKind::Corridor) {
            let drawn = self.decks.iter().flat_map(|deck| &deck.rooms);
            let drawn = drawn.filter(|room| room.can_be.is_empty()).count();
            let others = (0..self.decks.len()).map(|deck| self.corridors(deck).len());
            let found = others.sum::<usize>() + drawn;
            for _ in 0..found {
                let Some(met) = needs.iter().position(|kind| *kind == RoomKind::Corridor) else {
                    break;
                };
                needs.remove(met);
            }
        }
        needs
    }
}

/// Everything that is enclosed by lines, counter-clockwise. Those with something in them that touches
/// nothing else are cut open up to there.
fn spaces(lines: impl Iterator<Item = [Vec2; 2]>) -> Vec<Vec<Vec2>> {
    let (corners, lines) = connect(&lines.collect::<Vec<_>>());
    // Where lines go from each corner, counter-clockwise.
    let mut ways: Vec<Vec<usize>> = vec![Vec::new(); corners.len()];
    for [a, b] in &lines {
        ways[*a].push(*b);
        ways[*b].push(*a);
    }
    for (from, to) in ways.iter_mut().enumerate() {
        let angle = |to: &usize| (corners[*to] - corners[from]).to_angle();
        to.sort_by(|a, b| angle(a).total_cmp(&angle(b)));
    }
    // Along each line in both directions, always turning left as far as possible.
    let mut left: BTreeSet<[usize; 2]> =
        lines.iter().flat_map(|[a, b]| [[*a, *b], [*b, *a]]).collect();
    let (mut spaces, mut islands) = (Vec::new(), Vec::new());
    while let Some(first) = left.pop_first() {
        let (mut around, mut way) = (vec![corners[first[0]]], first);
        loop {
            let [from, at] = way;
            let others = &ways[at];
            let back = others.iter().position(|to| *to == from).expect("lines go both ways");
            way = [at, others[(back + others.len() - 1) % others.len()]];
            if !left.remove(&way) {
                break;
            }
            around.push(corners[at]);
        }
        let around = without_straight_corners(around);
        // Around the outside of something it is clockwise.
        let area = shapes::area(&around);
        if area > 0.0 {
            spaces.push((around, area, Vec::new()));
        } else if area < 0.0 {
            islands.push(around);
        }
    }
    for island in islands {
        // It touches nothing that it is in, so any of its corners will do.
        let size = shapes::area(&island).abs();
        let around = spaces.iter_mut().filter(|(space, area, _)| {
            *area > size && !space.contains(&island[0]) && encloses(space, island[0])
        });
        if let Some((.., inside)) = around.min_by(|a, b| a.1.total_cmp(&b.1)) {
            inside.push(island);
        }
    }
    spaces.into_iter().map(|(space, _, islands)| cut_open(space, islands)).collect()
}

/// Cuts lines wherever they meet, and finds all corners. Each line is between two of those.
fn connect(lines: &[[Vec2; 2]]) -> (Vec<Vec2>, BTreeSet<[usize; 2]>) {
    let mut corners: Vec<Vec2> = Vec::new();
    let mut number = |at: Vec2| {
        corners.iter().position(|corner| corner.distance(at) < SAME).unwrap_or_else(|| {
            corners.push(at);
            corners.len() - 1
        })
    };
    let mut found = BTreeSet::new();
    for line in lines {
        let [a, b] = *line;
        let (along, length) = (b - a).normalize_and_length();
        if length < SAME {
            continue;
        }
        let mut stops = vec![a, b];
        for other in lines {
            let on_line = |p: &&Vec2| {
                let at = (**p - a).dot(along);
                at > 0.0 && at < length && along.perp_dot(**p - a).abs() < SAME
            };
            stops.extend(other.iter().filter(on_line));
            stops.extend(crossing(*line, *other));
        }
        stops.sort_by(|p, q| (*p - a).dot(along).total_cmp(&(*q - a).dot(along)));
        let stops: Vec<usize> = stops.into_iter().map(&mut number).collect();
        for pair in stops.windows(2).filter(|pair| pair[0] != pair[1]) {
            found.insert([pair[0].min(pair[1]), pair[0].max(pair[1])]);
        }
    }
    (corners, found)
}

/// Where two lines cross, but not where one only ends at the other.
fn crossing([a, b]: [Vec2; 2], [c, d]: [Vec2; 2]) -> Option<Vec2> {
    let side = |p: Vec2, q: Vec2, r: Vec2| (q - p).perp_dot(r - p);
    let (from, to) = (side(c, d, a), side(c, d, b));
    let apart = from * to < 0.0 && side(a, b, c) * side(a, b, d) < 0.0;
    apart.then(|| a.lerp(b, from / (from - to)))
}

fn without_straight_corners(outline: Vec<Vec2>) -> Vec<Vec2> {
    let count = outline.len();
    let turns = |i: &usize| {
        let (before, at) = (outline[(i + count - 1) % count], outline[*i]);
        let (along, on) = ((at - before).normalize_or_zero(), outline[(i + 1) % count] - at);
        along.dot(on) < 0.0 || along.perp_dot(on.normalize_or_zero()).abs() > 1e-3
    };
    (0..count).filter(turns).map(|i| outline[i]).collect()
}

/// Makes one outline out of a space and what stands in it, which has to be clockwise.
fn cut_open(mut space: Vec<Vec2>, mut islands: Vec<Vec<Vec2>>) -> Vec<Vec2> {
    while !islands.is_empty() {
        let is_free = |line: [Vec2; 2]| {
            let mut edges =
                shapes::edges(&space).chain(islands.iter().flat_map(|i| shapes::edges(i)));
            !edges.any(|(a, b)| crossing(line, [a, b]).is_some())
        };
        let mut cuts = Vec::new();
        for (number, island) in islands.iter().enumerate() {
            for (to, there) in island.iter().enumerate() {
                let near = space.iter().enumerate();
                cuts.extend(near.map(|(from, here)| (here.distance(*there), from, number, to)));
            }
        }
        cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let cut = cuts.into_iter().find(|(_, from, number, to)| {
            let (here, there) = (space[*from], islands[*number][*to]);
            opens_towards(&space, *from, there)
                && opens_towards(&islands[*number], *to, here)
                && is_free([here, there])
        });
        // Only when walls are in a mess. Then it is better to have too much than nothing.
        let Some((_, from, number, to)) = cut else { break };
        let mut island = islands.remove(number);
        island.rotate_left(to);
        island.push(island[0]);
        island.push(space[from]);
        space.splice(from + 1..from + 1, island);
    }
    space
}

/// Does a line from a corner of an outline start on its inside? That is the left side of its edges.
fn opens_towards(outline: &[Vec2], corner: usize, to: Vec2) -> bool {
    let count = outline.len();
    let at = outline[corner];
    let (before, next) = (outline[(corner + count - 1) % count], outline[(corner + 1) % count]);
    let turn = |to: Vec2| {
        let angle = (next - at).angle_to(to - at);
        if angle < 0.0 { angle + std::f32::consts::TAU } else { angle }
    };
    let all = turn(before);
    // All around at the end of a line.
    turn(to) > 1e-4 && (turn(to) < all - 1e-4 || all < 1e-4)
}

#[cfg(test)]
mod tests {
    use glam::vec2;

    use super::*;
    use crate::{Choice, Corner, DeckPlan, RoomPlan};

    fn square(low: Vec2, high: Vec2) -> Vec<Corner> {
        let corners = [low, vec2(high.x, low.y), high, vec2(low.x, high.y)];
        corners.map(|at| Corner { at, bend: 0.0 }).to_vec()
    }

    /// Ten metres to each side, with these rooms.
    fn plan(rooms: &[[(f32, f32); 2]]) -> Floorplan {
        let rooms = rooms.iter().map(|[low, high]| RoomPlan {
            outline: square((*low).into(), (*high).into()),
            can_be: vec![Choice { kind: RoomKind::Cargo, weight: 1.0 }],
            finish: None,
            floor: None,
            handmade: false,
        });
        Floorplan {
            outline: square(Vec2::splat(-10.0), Vec2::splat(10.0)),
            decks: vec![DeckPlan { rooms: rooms.collect(), ..Default::default() }],
            ..Default::default()
        }
    }

    /// How large they are, and whether their triangles cover them.
    fn areas(plan: &Floorplan) -> Vec<f32> {
        let mut areas: Vec<f32> = Vec::new();
        for outline in plan.corridors(0) {
            let area = shapes::area(&outline);
            let pieces = shapes::triangles(&outline);
            let covered = pieces.iter().map(|piece| shapes::area(piece)).sum::<f32>();
            assert!((area - covered).abs() < 0.01, "{covered} of {area}: {outline:?}");
            areas.push((area * 10.0).round() / 10.0);
        }
        areas.sort_by(f32::total_cmp);
        areas
    }

    #[test]
    fn what_is_between_rooms_is_a_corridor() {
        assert_eq!(areas(&plan(&[])), [400.0], "nothing but the hull");
        assert_eq!(areas(&plan(&[[(-10.0, -10.0), (10.0, 10.0)]])), [0.0; 0]);
        // Rooms at both sides, of different lengths.
        let sides = [
            [(-10.0, -10.0), (-1.0, 0.0)],
            [(-10.0, 0.0), (-1.0, 10.0)],
            [(1.0, -10.0), (10.0, 3.0)],
            [(1.0, 3.0), (10.0, 10.0)],
        ];
        assert_eq!(areas(&plan(&sides)), [40.0]);
        // A room across it makes two.
        let across = [(-1.0, 0.0), (1.0, 3.0)];
        assert_eq!(areas(&plan(&[&sides[..], &[across]].concat())), [14.0, 20.0]);
        // Tiny gaps are no corridors.
        assert_eq!(areas(&plan(&[[(-10.0, -10.0), (10.0, 9.98)]])), [0.0; 0]);
    }

    #[test]
    fn corridors_go_around_rooms_that_stand_alone() {
        let alone = [[(-5.0, -5.0), (-2.0, 5.0)], [(2.0, -5.0), (5.0, 5.0)]];
        assert_eq!(areas(&plan(&alone)), [340.0]);
        // Touching each other, or the hull only with a corner.
        let more = [[(-2.0, -1.0), (0.0, 1.0)], [(0.0, 1.0), (1.0, 2.0)]];
        let plan = plan(&[&alone[..], &more].concat());
        assert_eq!(areas(&plan), [335.0]);
        let [corridor] = &plan.corridors(0)[..] else { panic!("only one") };
        for (at, inside) in [((0.0, 0.5), true), ((3.0, 0.0), false), ((-1.0, 0.3), false)] {
            assert_eq!(encloses(corridor, vec2(at.0 + 0.1, at.1)), inside, "{at:?}");
        }
    }

    #[test]
    fn overlapping_rooms_are_not_corridors() {
        let rooms = [[(-10.0, -10.0), (2.0, 2.0)], [(0.0, 0.0), (10.0, 10.0)]];
        assert_eq!(areas(&plan(&rooms)), [80.0, 80.0]);
    }

    #[test]
    fn corridors_are_enough_where_one_is_needed() {
        let mut plan = plan(&[[(-10.0, -10.0), (10.0, 0.0)]]);
        plan.needs = vec![RoomKind::Corridor, RoomKind::Cargo, RoomKind::Corridor];
        assert_eq!(plan.needs_from_rooms(), [RoomKind::Cargo, RoomKind::Corridor]);
        plan.decks[0].rooms[0].can_be.clear();
        assert_eq!(plan.needs_from_rooms(), [RoomKind::Cargo]);
    }
}
