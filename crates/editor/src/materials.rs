//! What single segments of walls look like. Floorplans only say where, and which segment that is depends
//! on how the game cuts the walls.

use std::collections::BTreeSet;

use glam::Vec2;
use sim::{
    BlockKind, Choice, DeckPlan, Floorplan, MachineKind, Material, RoomKind, Segment, WallMaterial,
};

use crate::{
    document::{self, CornerId, OutlineId, edges, follow_edge, tidy},
    geometry::{self, Edge},
};

/// The game takes the closest segment, but not further away than this.
const NEAR_WALL: f32 = 0.5;
/// Where a door or a window was, walls get what is next to them, up to this far away.
const GAP: f32 = 1.6;

/// Of a segment of a deck.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Side {
    pub segment: usize,
    /// On the way from its first end to the second.
    pub left: bool,
}

/// What the left and the right side of a segment look like.
type Looks = [Option<Material>; 2];

/// The segments of each deck.
type Decks = Vec<Vec<Segment>>;

/// The walls of the last floorplans that were asked for.
#[derive(Default)]
pub struct Walls {
    built: Vec<(Floorplan, Result<Decks, String>)>,
}

impl Walls {
    /// Only makes them again after something about them changed.
    pub fn of(&mut self, plan: &Floorplan) -> Result<&Decks, &str> {
        let bare = bare(plan);
        let index = self.built.iter().position(|(plan, _)| *plan == bare);
        let index = index.unwrap_or_else(|| {
            if self.built.len() > 1 {
                _ = self.built.remove(0);
            }
            let decks = bare.walls();
            self.built.push((bare, decks));
            self.built.len() - 1
        });
        self.built[index].1.as_ref().map_err(String::as_str)
    }
}

/// Only what decides where walls are, so that no other mistakes get in the way.
fn bare(plan: &Floorplan) -> Floorplan {
    let mut plan = Floorplan {
        name: String::new(),
        needs: Vec::new(),
        outer_ways: Vec::new(),
        ..plan.clone()
    };
    for deck in &mut plan.decks {
        for room in &mut deck.rooms {
            room.can_be = vec![Choice { kind: RoomKind::Corridor, weight: 1.0 }];
            (room.finish, room.floor) = (None, None);
        }
        // Screens need theirs.
        deck.mounts.retain(|mount| matches!(mount.kind, MachineKind::Camera(_)));
        deck.walls.retain(|wall| wall.kind.is_none());
        deck.materials.clear();
        deck.props.clear();
    }
    plan
}

pub fn edge_of(segment: &Segment) -> Edge {
    let [a, b] = segment.ends;
    Edge { a, b, bend: segment.bend }
}

/// Which way a side faces.
fn facing(segment: &Segment, left: bool) -> Vec2 {
    let normal = edge_of(segment).direction(0.5).perp();
    if left { normal } else { -normal }
}

/// Windows and screens have no material.
pub fn has_material(segment: &Segment) -> bool {
    segment.kind == BlockKind::Wall
}

/// As the game measures it, which only knows straight segments.
fn away([a, b]: [Vec2; 2], from: Vec2) -> f32 {
    Edge { a, b, bend: 0.0 }.closest(from).distance
}

/// Which side the game will use for something in the floorplan, if there is one.
fn side_of(wanted: &WallMaterial, segments: &[Segment]) -> Option<Side> {
    let left = |segment: &Segment| facing(segment, true).dot(wanted.facing.normalize_or_zero());
    // Not those that run across it, however close they are.
    let all = segments.iter().enumerate().filter(|(_, segment)| left(segment).abs() > 0.1);
    let all = all.map(|(i, segment)| (i, away(segment.ends, wanted.at)));
    let (segment, _) =
        all.filter(|(_, away)| *away < NEAR_WALL).min_by(|(_, a), (_, b)| a.total_cmp(b))?;
    Some(Side { segment, left: left(&segments[segment]) > 0.0 })
}

/// What all segments look like.
pub fn looks(deck: &DeckPlan, segments: &[Segment]) -> Vec<Looks> {
    let mut looks = vec![[None; 2]; segments.len()];
    for wanted in &deck.materials {
        if let Some(side) = side_of(wanted, segments) {
            looks[side.segment][usize::from(!side.left)] = Some(wanted.material);
        }
    }
    looks
}

/// The closest side of a wall, on the side of it where the place is.
pub fn side_at(segments: &[Segment], at: Vec2, reach: f32) -> Option<Side> {
    let spots = segments.iter().map(|segment| edge_of(segment).closest(at)).enumerate();
    let (segment, spot) = spots.min_by(|(_, a), (_, b)| a.distance.total_cmp(&b.distance))?;
    let left = edge_of(&segments[segment]).direction(spot.along).perp().dot(at - spot.at) > 0.0;
    (spot.distance < reach).then_some(Side { segment, left })
}

/// All sides that face into a room.
pub fn sides_of_room(
    plan: &Floorplan,
    deck: usize,
    room: usize,
    segments: &[Segment],
) -> Vec<Side> {
    let outline = &plan.decks[deck].rooms[room].outline;
    let polygon = geometry::polygon(outline, 0.05);
    let sides = segments.iter().enumerate().filter(|(_, segment)| has_material(segment));
    let sides = sides.flat_map(|(segment, _)| [true, false].map(|left| Side { segment, left }));
    let inside = |side: &Side| {
        let segment = &segments[side.segment];
        let middle = edge_of(segment).point(0.5);
        let on = geometry::edges(outline).any(|edge| edge.closest(middle).distance < 0.05);
        on && geometry::contains(&polygon, middle + facing(segment, side.left) * 0.1)
    };
    sides.filter(inside).collect()
}

/// `None` makes them look like usual again. There is never more than one entry for each side.
pub fn paint(
    deck: &mut DeckPlan,
    segments: &[Segment],
    sides: &[Side],
    material: Option<Material>,
) {
    let before = looks(deck, segments);
    let changes = |side: &&Side| before[side.segment][usize::from(!side.left)] != material;
    let sides: BTreeSet<Side> = sides.iter().filter(changes).copied().collect();
    deck.materials.retain(|old| side_of(old, segments).is_none_or(|side| !sides.contains(&side)));
    if let Some(material) = material {
        deck.materials.extend(sides.iter().map(|side| entry(segments, *side, material)));
    }
}

fn entry(segments: &[Segment], side: Side, material: Material) -> WallMaterial {
    let segment = &segments[side.segment];
    let at = tidy(edge_of(segment).point(0.5));
    WallMaterial { at, facing: tidy(facing(segment, side.left)), material }
}

/// Is there still a wall for something?
fn at_wall(plan: &Floorplan, deck: usize, at: Vec2) -> bool {
    edges(plan, deck).any(|(_, edge)| edge.closest(at).distance < NEAR_WALL)
}

/// Removes materials of walls that are gone. Those that never had a wall stay, as they are a mistake that
/// someone has to see.
pub fn drop_loose(before: &Floorplan, plan: &mut Floorplan) {
    if before.decks.len() != plan.decks.len() {
        return;
    }
    for deck in 0..plan.decks.len() {
        let gone = |wanted: &WallMaterial| {
            let was = before.decks[deck].materials.contains(wanted);
            was && at_wall(before, deck, wanted.at) && !at_wall(plan, deck, wanted.at)
        };
        let stays: Vec<bool> = plan.decks[deck].materials.iter().map(|m| !gone(m)).collect();
        let mut stays = stays.into_iter();
        plan.decks[deck].materials.retain(|_| stays.next().unwrap_or(true));
    }
}

/// One side of a segment from before a change, where it is now.
struct Piece {
    ends: [Vec2; 2],
    facing: Vec2,
    look: Option<Material>,
}

/// When openings or walls change, walls are cut into other segments. This makes everything look as before
/// again, as far as possible: each new segment gets what was in its place.
pub fn refit(before: &Floorplan, old: &Decks, plan: &mut Floorplan, new: &Decks) {
    if before.decks.len() != plan.decks.len() || bare(before) == bare(plan) {
        return;
    }
    for deck in 0..plan.decks.len() {
        let (old, new) = (&old[deck], &new[deck]);
        let was = looks(&before.decks[deck], old);
        if was.iter().flatten().all(Option::is_none) {
            continue;
        }
        let whole = old.iter().zip(&was).filter(|(segment, _)| has_material(segment));
        let pieces: Vec<Piece> = whole
            .flat_map(|(segment, looks)| {
                [true, false].map(|left| {
                    let (ends, facing) =
                        follow(before, plan, deck, segment.ends, facing(segment, left));
                    Piece { ends, facing, look: looks[usize::from(!left)] }
                })
            })
            .collect();

        let is = looks(&plan.decks[deck], new);
        let mut wanted = is.clone();
        for (segment, looks) in new.iter().zip(&mut wanted) {
            for (look, left) in looks.iter_mut().zip([true, false]) {
                if !has_material(segment) {
                    *look = None;
                } else if let Some(found) = look_of(segment, left, &pieces) {
                    *look = found;
                }
            }
        }
        // Some are now where a door is, for example, and only a wall across is close.
        let near = |m: &WallMaterial| at_wall(plan, deck, m.at);
        let unclear =
            |m: &WallMaterial| side_of(m, new).is_none_or(|s| !has_material(&new[s.segment]));
        let lost = plan.decks[deck].materials.iter().any(|m| near(m) && unclear(m));
        if wanted == is && !lost {
            continue;
        }
        let far = plan.decks[deck].materials.iter().filter(|m| !near(m)).copied();
        let mut materials: Vec<WallMaterial> = far.collect();
        for (segment, looks) in wanted.iter().enumerate() {
            for (look, left) in looks.iter().zip([true, false]) {
                materials.extend(look.map(|look| entry(new, Side { segment, left }, look)));
            }
        }
        plan.decks[deck].materials = materials;
    }
}

/// What a new segment gets from the old ones, or `None` if there was no wall.
fn look_of(segment: &Segment, left: bool, pieces: &[Piece]) -> Option<Option<Material>> {
    let (at, facing) = (edge_of(segment).point(0.5), facing(segment, left));
    let on_wall = |piece: &&Piece| {
        piece.facing.dot(facing) > 0.7 && (piece.ends[0] - at).dot(facing).abs() < 0.3
    };
    let near = pieces.iter().filter(on_wall).map(|piece| (away(piece.ends, at), piece));
    let near: Vec<(f32, &Piece)> = near.filter(|(away, _)| *away < GAP).collect();
    let closest = first(near.iter().copied())?;
    if closest.0 < 0.1 {
        return Some(closest.1.look);
    }
    // There was an opening. Both ends of it have to look the same.
    let ahead =
        |piece: &Piece| (piece.ends[0].midpoint(piece.ends[1]) - at).dot(facing.perp()) > 0.0;
    let one = first(near.iter().copied().filter(|(_, piece)| ahead(piece)));
    let other = first(near.iter().copied().filter(|(_, piece)| !ahead(piece)));
    match (one, other) {
        (Some((_, a)), Some((_, b))) if a.look != b.look => Some(None),
        _ => Some(closest.1.look),
    }
}

fn first<'a>(pieces: impl Iterator<Item = (f32, &'a Piece)>) -> Option<(f32, &'a Piece)> {
    pieces.min_by(|(a, _), (b, _)| a.total_cmp(b))
}

/// Where a side of a segment is after its wall has moved.
fn follow(
    before: &Floorplan,
    plan: &Floorplan,
    deck: usize,
    ends: [Vec2; 2],
    facing: Vec2,
) -> ([Vec2; 2], Vec2) {
    let count = |plan| document::outlines(plan, deck).map(|(_, o)| o.len()).collect::<Vec<_>>();
    if count(before) != count(plan) {
        return (ends, facing);
    }
    let middle = ends[0].midpoint(ends[1]);
    // If only one of the rooms along the wall moved, each side stays with its own. All outlines have
    // their inside on the left.
    let rank = |(id, edge): &(CornerId, Edge)| {
        let own = edge.direction(edge.closest(middle).along).perp().dot(facing) > 0.0;
        match id.outline {
            OutlineId::Hull | OutlineId::RoofPart(_) => 1,
            OutlineId::Room { .. } if own => 0,
            OutlineId::Room { .. } => 2,
        }
    };
    let on = edges(before, deck).filter(|(_, edge)| edge.closest(middle).distance < 0.1);
    let Some((id, old)) = on.min_by_key(rank) else { return (ends, facing) };
    let new = document::edge(plan, id).expect("they have the same edges");
    if old == new {
        return (ends, facing);
    }
    let moved = ends.map(|end| follow_edge(&old, &new, end));
    (moved, turn(&old, &new, middle, facing))
}

/// Which way something on an edge faces after that has changed.
pub fn turn(old: &Edge, new: &Edge, at: Vec2, facing: Vec2) -> Vec2 {
    let was = old.direction(old.closest(at).along);
    let is = new.direction(new.closest(follow_edge(old, new, at)).along);
    tidy(is.rotate(Vec2::new(was.x, -was.y).rotate(facing)))
}

#[cfg(test)]
mod tests {
    use glam::vec2;
    use sim::{Opening, OpeningKind};

    use super::*;
    use crate::document::{move_walls, shared_corners, tests::small_ship};

    fn built(plan: &Floorplan) -> Decks {
        Walls::default().of(plan).unwrap().clone()
    }

    /// Does the game see the same as the editor? It also has to build it.
    fn check(plan: &Floorplan) -> Vec<Vec<Looks>> {
        let (ship, walls) = (plan.build(1).unwrap(), built(plan));
        let mut all = Vec::new();
        for (deck, floor) in ship.decks.iter().enumerate() {
            let segments = &walls[deck];
            let looks = looks(&plan.decks[deck], segments);
            let ends = |segments: &[Segment]| segments.iter().map(|s| s.ends).collect::<Vec<_>>();
            assert_eq!(ends(segments), ends(&floor.segments));
            assert_eq!(looks, floor.segments.iter().map(|s| s.materials).collect::<Vec<_>>());
            all.push(looks);
        }
        all
    }

    /// The bridge of the small ship, with a material on all of its walls.
    fn painted() -> Floorplan {
        let mut plan = small_ship();
        let segments = built(&plan)[0].clone();
        let sides = sides_of_room(&plan, 0, 0, &segments);
        assert!(sides.len() > 8, "{sides:?}");
        paint(&mut plan.decks[0], &segments, &sides, Some(Material::Moss));
        assert_eq!(plan.decks[0].materials.len(), sides.len());
        plan
    }

    fn refitted(before: &Floorplan, change: impl FnOnce(&mut Floorplan)) -> Floorplan {
        let mut plan = before.clone();
        change(&mut plan);
        let new = built(&plan);
        refit(before, &built(before), &mut plan, &new);
        plan
    }

    /// Are all walls of the bridge painted, and nothing else?
    fn is_painted(plan: &Floorplan) -> bool {
        let looks = &check(plan)[0];
        let sides = sides_of_room(plan, 0, 0, &built(plan)[0]);
        let on = |side: &Side| looks[side.segment][usize::from(!side.left)];
        let count = looks.iter().flatten().flatten().count();
        sides.iter().all(|side| on(side) == Some(Material::Moss)) && count == sides.len()
    }

    #[test]
    fn the_game_gives_materials_to_the_same_segments() {
        check(&Floorplan::demo());
        assert!(is_painted(&painted()));
        // Around corners too, where the closest wall can run across. Everywhere else it is a mistake for both.
        let (mut found, mut across) = (0, 0);
        let empty = small_ship();
        let segments = built(&empty)[0].clone();
        for segment in &segments {
            for (end, facing) in segment.ends.into_iter().flat_map(|end| {
                [vec2(1.0, 0.0), vec2(0.0, -1.0), vec2(0.6, 0.8)].map(|facing| (end, facing))
            }) {
                let mut plan = empty.clone();
                let at = end + vec2(0.07, 0.03);
                let wanted = WallMaterial { at, facing, material: Material::Rust };
                plan.decks[0].materials.push(wanted);
                match side_of(&wanted, &segments) {
                    Some(side) => {
                        assert_eq!(
                            plan.walls().unwrap()[0]
                                .iter()
                                .map(|s| s.materials)
                                .collect::<Vec<_>>(),
                            looks(&plan.decks[0], &segments),
                        );
                        let nearest = segments.iter().map(|s| away(s.ends, at)).fold(9.0, f32::min);
                        across += usize::from(away(segments[side.segment].ends, at) > nearest);
                        found += 1;
                    }
                    None => assert!(plan.walls().is_err()),
                }
            }
        }
        assert!(found > 20 && across > 0, "{found} found, {across} not the closest");
    }

    #[test]
    fn painting_again_replaces_what_was_there() {
        let mut plan = painted();
        let segments = built(&plan)[0].clone();
        let side = side_at(&segments, vec2(-5.0, 6.2), 0.5).unwrap();
        let count = plan.decks[0].materials.len();
        paint(&mut plan.decks[0], &segments, &[side], Some(Material::Rust));
        assert_eq!(plan.decks[0].materials.len(), count);
        // The other side is another room.
        let other = side_at(&segments, vec2(-5.0, 5.8), 0.5).unwrap();
        assert_eq!((other.segment, other.left), (side.segment, !side.left));
        paint(&mut plan.decks[0], &segments, &[other], Some(Material::Bone));
        assert_eq!(plan.decks[0].materials.len(), count + 1);
        let looks = check(&plan)[0][side.segment];
        assert!(looks.contains(&Some(Material::Rust)) && looks.contains(&Some(Material::Bone)));
        paint(&mut plan.decks[0], &segments, &[side, other], None);
        assert_eq!(plan.decks[0].materials.len(), count - 1);
    }

    #[test]
    fn materials_stay_when_openings_change() {
        let plan = painted();
        for x in [-5.5, -4.1, 0.3, 3.0, 5.2] {
            let moved = refitted(&plan, |p| p.decks[0].openings[0].at.x = x);
            assert!(is_painted(&moved), "with the door at {x}");
        }
        let open = |kind, x, width| Opening { kind, at: vec2(x, 6.0), width };
        let more =
            refitted(&plan, |p| p.decks[0].openings.push(open(OpeningKind::Window, 4.0, 3.0)));
        assert!(is_painted(&more));
        // Without it, the wall is closed again.
        assert!(is_painted(&refitted(&more, |p| _ = p.decks[0].openings.pop())));
        // A single one doesn't spread.
        let mut single = plan.clone();
        single.decks[0].materials.truncate(1);
        let moved = refitted(&single, |p| p.decks[0].openings[0].at.x = 2.0);
        assert_eq!(check(&moved)[0].iter().flatten().flatten().count(), 1);
    }

    #[test]
    fn materials_go_along_with_their_walls() {
        let plan = painted();
        let corner = CornerId { outline: OutlineId::Room { deck: 0, room: 0 }, index: 0 };
        let at = document::corner(&plan, corner).unwrap().at;
        let moved = refitted(&plan, |p| {
            move_walls(p, &[(shared_corners(&plan, corner), at + vec2(0.0, 0.5))])
        });
        assert!(is_painted(&moved));
        // Bent ones too.
        let wall = |e: &Edge| e.is_straight() && e.a.y == 12.0 && e.b.y == 12.0;
        let (id, _) = edges(&plan, 0).find(|(_, e)| wall(e)).unwrap();
        let bent = refitted(&plan, |p| document::bend_wall(p, id, 0.6, true));
        assert!(is_painted(&bent));
    }

    #[test]
    fn materials_of_walls_that_are_gone_go_too() {
        let mut before = painted();
        let count = before.decks[0].materials.len();
        let wax = |at| WallMaterial { at, facing: Vec2::X, material: Material::Wax };
        // One between the two rooms at the stern, and one that has never had a wall.
        before.decks[0].materials.extend([wax(vec2(1.0, 0.0)), wax(vec2(-3.0, 0.0))]);
        let mut plan = before.clone();
        plan.decks[0].rooms.truncate(1);
        drop_loose(&before, &mut plan);
        assert_eq!(plan.decks[0].materials.len(), count + 1);
        assert_eq!(plan.decks[0].materials[count].at, vec2(-3.0, 0.0));
    }
}
