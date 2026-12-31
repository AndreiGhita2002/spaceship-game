//! Finds mistakes in floorplans. They can still be saved.

use glam::Vec2;
use sim::{Floorplan, MachineKind, OpeningKind, RoomKind, WALL_THICKNESS};

use crate::{
    document::{ObjectId, OutlineId, Selection, edges},
    geometry::{self, SAME},
};

/// Sharing less than this is not worth mentioning, in square metres.
const SLACK: f32 = 0.1;

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub text: String,
    /// What to show for it.
    pub at: Option<Selection>,
}

pub fn problems(plan: &Floorplan) -> Vec<Problem> {
    let mut found = Vec::new();
    let mut add = |text: String, at: Option<Selection>| found.push(Problem { text, at });

    let hull = geometry::polygon(&plan.outline, 0.03);
    let hull_id = Selection::Outline(OutlineId::Hull);
    if let Some(mistake) = mistake(&plan.outline, &hull) {
        add(format!("The hull {mistake}"), Some(hull_id));
    } else if !geometry::is_convex(&plan.outline) {
        add("The hull is not convex".into(), Some(hull_id));
    }

    if plan.decks.is_empty() {
        add("There are no decks".into(), None);
    }
    for (deck, floor) in plan.decks.iter().enumerate() {
        let shapes: Vec<Vec<Vec2>> =
            floor.rooms.iter().map(|r| geometry::polygon(&r.outline, 0.03)).collect();
        for (room, plan) in floor.rooms.iter().enumerate() {
            let at = Some(Selection::Outline(OutlineId::Room { deck, room }));
            let name = format!("Room {room} on deck {deck}");
            if plan.can_be.is_empty() {
                add(format!("{name} can't be anything"), at);
            }
            let shape = &shapes[room];
            if let Some(mistake) = mistake(&plan.outline, shape) {
                add(format!("{name} {mistake}"), at);
                continue;
            }
            if geometry::area(shape) - geometry::overlap(shape, &hull) > SLACK {
                add(format!("{name} sticks out of the hull"), at);
            }
            for (other, shape) in shapes.iter().enumerate().skip(room + 1) {
                if geometry::overlap(&shapes[room], shape) > SLACK {
                    add(format!("{name} overlaps with room {other}"), at);
                }
            }
        }

        for (id, edge) in edges(plan, deck) {
            // The hull is on all decks, but is only mentioned once.
            if edge.chord() < SAME && (deck == 0 || id.outline != OutlineId::Hull) {
                add("Two corners are at the same place".into(), Some(Selection::Edge(id)));
            }
        }

        for (index, opening) in floor.openings.iter().enumerate() {
            let at = Some(Selection::Object(ObjectId::Opening { deck, index }));
            let name = format!("{:?} {index} on deck {deck}", opening.kind);
            let hatch = opening.kind == OpeningKind::Hatch;
            let spots = edges(plan, deck).map(|(id, edge)| (id, edge, edge.closest(opening.at)));
            let on: Vec<_> = spots.filter(|(.., s)| s.distance < WALL_THICKNESS * 0.5).collect();
            let on_hull = on.iter().any(|(id, ..)| id.outline == OutlineId::Hull);
            if on.is_empty() {
                add(format!("{name} is not in a wall"), at);
            } else if hatch && !on_hull {
                add(format!("{name} is not in the hull"), at);
            } else if on.iter().all(|(_, edge, spot)| {
                let left = spot.along.min(1.0 - spot.along) * edge.length();
                left + 0.01 < opening.width * 0.5
            }) {
                add(format!("{name} is too wide for its place in the wall"), at);
            } else if hatch
                && !on.iter().any(|(_, edge, _)| {
                    edge.is_straight() && edge.direction(0.0).abs().min_element() < 1e-3
                })
            {
                add(format!("{name} is not in a straight wall along X or Y"), at);
            }
        }

        for (index, mount) in floor.mounts.iter().enumerate() {
            let at = Some(Selection::Object(ObjectId::Mount { deck, index }));
            match mount.kind {
                MachineKind::Engine => {}
                MachineKind::Camera(_) | MachineKind::Turret(_) => {
                    let before = plan.decks[..deck].iter().flat_map(|d| &d.mounts);
                    let mut before = before.chain(&floor.mounts[..index]);
                    if before.any(|m| m.kind == mount.kind) {
                        add(format!("There are two of {:?}", mount.kind), at);
                    }
                }
                kind => add(format!("{kind:?} can't be on the outside"), at),
            }
        }

        for (index, prop) in floor.props.iter().enumerate() {
            let inside = prop.shape.corners().iter().all(|c| geometry::contains(&hull, *c));
            if !inside {
                let at = Some(Selection::Object(ObjectId::Prop { deck, index }));
                add(format!("{:?} {index} on deck {deck} sticks out of the hull", prop.kind), at);
            }
        }
    }

    for (index, stairs) in plan.stairs.iter().enumerate() {
        let at = Some(Selection::Object(ObjectId::Stairs(index)));
        if stairs.upper_deck + 1 >= plan.decks.len() {
            add(format!("Stairs {index} have no deck below them"), at);
        }
        if !stairs.rect.corners().iter().all(|c| geometry::contains(&hull, *c)) {
            add(format!("Stairs {index} stick out of the hull"), at);
        }
        if (stairs.down.length() - 1.0).abs() > 1e-3 || stairs.down.abs().min_element() > 1e-3 {
            add(format!("Stairs {index} don't go along X or Y"), at);
        }
    }

    for kind in unmet_needs(plan) {
        add(format!("There are not enough rooms for everything needed: {kind:?} is left over"), None);
    }
    found
}

/// What makes an outline impossible.
fn mistake(outline: &[sim::Corner], polygon: &[Vec2]) -> Option<&'static str> {
    if outline.len() < 3 {
        Some("has less than three corners")
    } else if geometry::crosses_itself(polygon) {
        Some("crosses itself")
    } else if geometry::area(polygon) < 0.0 {
        Some("is clockwise")
    } else {
        None
    }
}

/// What is left after giving a room to as many needs as possible.
fn unmet_needs(plan: &Floorplan) -> Vec<RoomKind> {
    let rooms: Vec<&[RoomKind]> =
        plan.decks.iter().flat_map(|d| &d.rooms).map(|r| &r.can_be[..]).collect();
    // Which need each room is for.
    let mut taken = vec![None; rooms.len()];
    let place = |need: usize, taken: &mut Vec<Option<usize>>| {
        find_room(&plan.needs, &rooms, need, taken, &mut vec![false; rooms.len()])
    };
    (0..plan.needs.len()).filter(|n| !place(*n, &mut taken)).map(|n| plan.needs[n]).collect()
}

/// Gives a need a room, if necessary by moving others.
fn find_room(
    needs: &[RoomKind],
    rooms: &[&[RoomKind]],
    need: usize,
    taken: &mut Vec<Option<usize>>,
    tried: &mut Vec<bool>,
) -> bool {
    for room in 0..rooms.len() {
        if tried[room] || !rooms[room].contains(&needs[need]) {
            continue;
        }
        tried[room] = true;
        if taken[room].is_none_or(|other| find_room(needs, rooms, other, taken, tried)) {
            taken[room] = Some(need);
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use glam::vec2;
    use sim::Corner;

    use super::*;
    use crate::document::{self, tests::small_ship};

    /// Changes the small ship, and gives what is then wrong with it.
    fn after(change: impl FnOnce(&mut Floorplan)) -> String {
        let mut plan = small_ship();
        change(&mut plan);
        problems(&plan).into_iter().map(|p| p.text + "\n").collect()
    }

    #[test]
    fn good_ships_have_no_problems() {
        assert_eq!(after(|_| {}), "");
        assert_eq!(problems(&document::new_plan()), []);
    }

    #[test]
    fn mistakes_in_outlines_are_found() {
        let dent = |plan: &mut Floorplan| {
            plan.outline.insert(1, Corner { at: vec2(-3.0, -11.0), bend: 0.0 });
        };
        assert!(after(dent).contains("The hull is not convex"));
        assert!(after(|p| p.outline.reverse()).contains("The hull"));
        assert!(after(|p| p.outline.truncate(2)).contains("The hull has less"));
        assert!(after(|p| p.decks[0].rooms[1].outline.reverse()).contains("is clockwise"));
        assert!(after(|p| p.decks[0].rooms[1].outline.swap(0, 1)).contains("crosses itself"));
        let push = |p: &mut Floorplan, by| {
            p.decks[0].rooms[2].outline.iter_mut().for_each(|c| c.at.x += by);
        };
        assert_eq!(after(|p| push(p, -0.5)).lines().next(), Some("Room 1 on deck 0 overlaps with room 2"));
        assert!(after(|p| push(p, 0.5)).contains("Room 2 on deck 0 sticks out of the hull"));
    }

    #[test]
    fn mistakes_with_objects_are_found() {
        let open = |i: usize, x, y| {
            after(move |p| p.decks[0].openings[i].at = vec2(x, y))
        };
        assert!(open(0, 4.0, 0.0).contains("Door 0 on deck 0 is not in a wall"));
        assert!(open(3, 1.0, 0.0).contains("not in the hull"));
        assert!(open(3, 7.0, 5.5).contains("too wide"));
        assert!(after(|p| p.stairs[0].upper_deck = 1).contains("no deck below"));
        assert!(after(|p| p.decks[0].props[0].shape.middle.x = 7.0).contains("sticks out"));
        assert!(after(|p| p.decks[0].mounts[0].kind = MachineKind::Battery).contains("outside"));
        assert!(after(|p| p.decks[0].mounts[0].kind = MachineKind::Camera(0)).contains("two of"));
    }

    #[test]
    fn needs_get_a_room_each() {
        use RoomKind::*;
        // The cargo has to move, so that the healing tube fits.
        assert_eq!(after(|p| p.needs = vec![Medbay, Quarters]), "");
        assert!(after(|p| p.needs = vec![Medbay, Cargo]).contains("Cargo is left over"));
        assert!(after(|p| p.needs = vec![Gunnery]).contains("Gunnery is left over"));
        let more = |p: &mut Floorplan| {
            p.needs = vec![Cargo, Medbay];
            p.decks[0].rooms[1].can_be = vec![Cargo];
        };
        assert_eq!(after(more), "");
        assert!(after(|p| p.decks[0].rooms[1].can_be.clear()).contains("can't be anything"));
    }
}
