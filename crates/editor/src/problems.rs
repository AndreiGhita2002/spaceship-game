//! Finds mistakes in floorplans. They can still be saved. The game has its own check, which only finds
//! the first one: this finds all of them, and where they are.

use glam::Vec2;
use sim::{
    Choice, Fitting, Floorplan, MachineKind, Opening, OpeningKind, RoomKind, StairsKind,
    WALL_THICKNESS,
};

use crate::{
    document::{
        self, ObjectId, OutlineId, Selection, cameras, edges, opening_width, span_at, turrets,
    },
    geometry::{self, SAME},
    panels::{fitting_name, opening_name},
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
            let name = format!("{} {index} on deck {deck}", opening_name(opening.kind));
            let hatch = opening.kind == OpeningKind::Hatch;
            // Where rooms meet, their edges lie on each other.
            let on: Vec<_> = edges(plan, deck)
                .filter(|(_, edge)| edge.closest(opening.at).distance < WALL_THICKNESS * 0.5)
                .collect();
            let on_hull = on.iter().any(|(id, ..)| id.outline == OutlineId::Hull);
            let Some(span) = span_at(plan, deck, opening.at).filter(|_| !on.is_empty()) else {
                add(format!("{name} is not in a wall"), at);
                continue;
            };
            let straight = |edge: &geometry::Edge| {
                edge.is_straight() && edge.direction(0.0).abs().min_element() < 1e-3
            };
            if hatch && !on_hull {
                add(format!("{name} is not in the hull"), at);
            } else if hatch && !on.iter().any(|(_, edge)| straight(edge)) {
                add(format!("{name} is not in a straight wall along X or Y"), at);
            } else if span.edge.is_straight() && opening.fitted(span.length()).is_none() {
                add(format!("{name} is wider than its wall"), at);
            }
            if let OpeningKind::Screen { camera, facing } = opening.kind {
                if !cameras(plan).any(|(_, number)| number == camera) {
                    add(format!("{name} shows camera {camera}, which isn't there"), at);
                }
                if span.edge.direction(span.spot.along).perp_dot(facing).abs() < 0.1 {
                    add(format!("{name} doesn't face a side of its wall"), at);
                }
            }
            // The game would move them apart from corners, but not from each other.
            let width = |opening: &Opening| opening_width(plan, deck, opening);
            let crowded = |other: &Opening| {
                let near = |at| span.edge.closest(at).distance < SAME;
                let apart = other.at.distance(opening.at);
                near(other.at)
                    && near(opening.at)
                    && apart < (width(other) + width(opening)) * 0.5 - SAME
            };
            if floor.openings[..index].iter().any(crowded) {
                add(format!("{name} overlaps with another one"), at);
            }
        }

        for (index, mount) in floor.mounts.iter().enumerate() {
            let at = Some(Selection::Object(ObjectId::Mount { deck, index }));
            match mount.kind {
                MachineKind::Engine | MachineKind::Thruster => {}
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

        for (index, mut fitting) in floor.fittings.iter().copied().enumerate() {
            let at = Some(Selection::Object(ObjectId::Fitting { deck, index }));
            let name = format!("{} {index} on deck {deck}", fitting_name(&fitting));
            if !fitting.shape().corners().iter().all(|c| geometry::contains(&hull, *c)) {
                add(format!("{name} sticks out of the hull"), at);
            }
            let Some(number) = fitting.turret().copied() else { continue };
            if !turrets(plan).any(|turret| turret == number) {
                add(format!("{name} is for turret {number}, which isn't there"), at);
            }
            let before = plan.decks[..deck].iter().flat_map(|d| &d.fittings);
            let mut before = before.chain(&floor.fittings[..index]).copied();
            let is_seat = |f: &Fitting| matches!(f, Fitting::Station(_));
            if is_seat(&fitting)
                && before.any(|mut f| is_seat(&f) && f.turret().is_some_and(|n| *n == number))
            {
                add(format!("{name} is not the only one for turret {number}"), at);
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
        let name = match stairs.kind {
            StairsKind::Stairs => format!("Stairs {index}"),
            StairsKind::Ladder => format!("The ladder (stairs {index})"),
        };
        if stairs.upper_deck + 1 >= plan.decks.len() {
            add(format!("{name} has no deck below"), at);
        }
        if !stairs.rect.corners().iter().all(|c| geometry::contains(&hull, *c)) {
            add(format!("{name} sticks out of the hull"), at);
        }
        if (stairs.down.length() - 1.0).abs() > 1e-3 || stairs.down.abs().min_element() > 1e-3 {
            add(format!("{name} doesn't go along X or Y"), at);
        }
    }

    for deck in 0..plan.decks.len() {
        for (index, material) in plan.decks[deck].materials.iter().enumerate() {
            let away = span_at(plan, deck, material.at).map_or(f32::INFINITY, |s| s.spot.distance);
            if away > WALL_THICKNESS {
                let at = Some(Selection::Object(ObjectId::Material { deck, index }));
                add(format!("{:?} on deck {deck} is not at a wall", material.material), at);
            }
        }
        for (index, wall) in plan.decks[deck].walls.iter().enumerate() {
            let away = span_at(plan, deck, wall.at).map_or(f32::INFINITY, |s| s.spot.distance);
            if away > WALL_THICKNESS * 0.5 {
                let at = Some(Selection::Object(ObjectId::Wall { deck, index }));
                add(format!("Wall choice {index} on deck {deck} is not at a wall"), at);
            }
            let to_hull = document::closest_wall(plan, deck, true, wall.at).distance(wall.at);
            if wall.kind.is_none() && to_hull < WALL_THICKNESS * 0.5 {
                let at = Some(Selection::Object(ObjectId::Wall { deck, index }));
                add(format!("The hull needs a wall on deck {deck}"), at);
            }
        }
    }

    if hull.len() > 2 && geometry::is_convex(&plan.outline) {
        for (index, mut text) in plan.outer_problems() {
            text[..1].make_ascii_uppercase();
            add(text, Some(Selection::Object(ObjectId::Outer(index))));
        }
        for (place, mut text) in plan.roof_problems() {
            text[..1].make_ascii_uppercase();
            add(text, crate::roof::selection(place));
        }
    }

    for kind in unmet_needs(plan) {
        add(
            format!("There are not enough rooms for everything needed: {kind:?} is left over"),
            None,
        );
    }
    // The room that it means is probably in the list already, but this is what the game goes by.
    if let Some(text) = plan.problem() {
        found.push(Problem { text: format!("The game can't build it: {text}"), at: None });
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
    let rooms: Vec<&[Choice]> =
        plan.decks.iter().flat_map(|d| &d.rooms).map(|r| &r.can_be[..]).collect();
    let needs = plan.needs_from_rooms();
    // Which need each room is for.
    let mut taken = vec![None; rooms.len()];
    let place = |need: usize, taken: &mut Vec<Option<usize>>| {
        find_room(&needs, &rooms, need, taken, &mut vec![false; rooms.len()])
    };
    (0..needs.len()).filter(|n| !place(*n, &mut taken)).map(|n| needs[n]).collect()
}

/// Gives a need a room, if necessary by moving others.
fn find_room(
    needs: &[RoomKind],
    rooms: &[&[Choice]],
    need: usize,
    taken: &mut Vec<Option<usize>>,
    tried: &mut Vec<bool>,
) -> bool {
    for room in 0..rooms.len() {
        if tried[room] || !rooms[room].iter().any(|c| c.kind == needs[need]) {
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
        assert_eq!(
            after(|p| push(p, -0.5)).lines().next(),
            Some("Room 1 on deck 0 overlaps with room 2")
        );
        assert!(after(|p| push(p, 0.5)).contains("Room 2 on deck 0 sticks out of the hull"));
    }

    #[test]
    fn mistakes_with_objects_are_found() {
        let open = |i: usize, x, y| after(move |p| p.decks[0].openings[i].at = vec2(x, y));
        assert!(open(0, 4.0, 0.0).contains("Door 0 on deck 0 is not in a wall"));
        assert!(open(3, 1.0, 0.0).contains("not in the hull"));
        let wide = |kind| {
            after(move |p| {
                p.decks[0].openings[1].width = 19.0;
                p.decks[0].openings[1].kind = kind;
            })
        };
        assert!(wide(OpeningKind::Window).contains("wider than its wall"));
        assert_eq!(wide(OpeningKind::Door), "", "doors fit themselves into their walls");
        // Hatches fit themselves into short walls, but not into any.
        let hatch = |length: f32| {
            after(move |p| {
                let on_edge = Corner { at: vec2(7.0, -12.0 + length), bend: 0.0 };
                p.outline.insert(2, on_edge);
                p.decks[0].openings[3].at.y = -11.5;
            })
        };
        assert!(!hatch(1.5).contains("wider than its wall"));
        assert!(hatch(1.2).contains("wider than its wall"));
        let twice = |p: &mut Floorplan| {
            let door = p.decks[0].openings[1];
            p.decks[0].openings.push(door);
        };
        assert!(after(twice).contains("Door 4 on deck 0 overlaps"));
        assert!(after(|p| p.stairs[0].upper_deck = 1).contains("no deck below"));
        assert!(after(|p| p.decks[0].props[0].shape.middle.x = 7.0).contains("sticks out"));
        assert!(after(|p| p.decks[0].mounts[0].kind = MachineKind::Battery).contains("outside"));
        assert!(after(|p| p.decks[0].mounts[0].kind = MachineKind::Camera(0)).contains("two of"));
    }

    #[test]
    fn screens_without_a_camera_are_found() {
        let screen = |p: &mut Floorplan, camera, facing| {
            let kind = OpeningKind::Screen { camera, facing };
            p.decks[0].openings.push(Opening { kind, at: vec2(-5.0, 6.0), width: 2.0 });
        };
        assert_eq!(after(|p| screen(p, 0, Vec2::Y)), "");
        assert!(after(|p| screen(p, 3, Vec2::Y)).contains("Screen 4 on deck 0 shows camera 3"));
        assert!(after(|p| screen(p, 0, Vec2::X)).contains("doesn't face"));
        let mut plan = small_ship();
        screen(&mut plan, 0, Vec2::Y);
        plan.decks[0].mounts.pop();
        assert!(matches!(problems(&plan)[0].at, Some(Selection::Object(_))));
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
            p.decks[0].rooms[1].can_be = vec![Choice { kind: Cargo, weight: 1.0 }];
        };
        assert_eq!(after(more), "");
        // Then it is a corridor.
        assert_eq!(after(|p| p.decks[0].rooms[1].can_be.clear()), "");
    }
}
