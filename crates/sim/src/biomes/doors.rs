//! Doors in the streets of Maintenance Access.

use glam::Vec2;

use super::{Dock, Street, rooms::overlap};
use crate::{DoorStyle, Slat, StreetDoor, doors::POST};

/// How thick doors are.
const THICKNESS: f32 = 0.2;
/// How far they reach into the walls on both sides, so that nobody sees past them.
const INTO_WALLS: f32 = 0.02;
/// Between a door and the street that it is next to.
const FROM_CORNER: f32 = 0.8;
/// Between doors and everything else, like other streets.
const SPACE: f32 = 0.4;
/// Between doors.
const APART: f32 = 4.0;

/// A door across a street, this far from its first or last end. Heavy ones swing away from there.
fn across(street: &Street, from_last: bool, at: f32, style: DoorStyle) -> StreetDoor {
    let [mut from, mut to] = street.ends;
    if from_last {
        (from, to) = (to, from);
    }
    let along = (to - from).normalize();
    let half = Vec2::new(street.width * 0.5 + INTO_WALLS, THICKNESS * 0.5);
    let shape = Slat { middle: from + along * at, along: -along.perp(), half };
    StreetDoor { shape, style }
}

/// Just one of each style for now, to try them: in the side streets closest to a dock. Floors are those of all streets
/// and rooms.
pub(super) fn first_doors(streets: &[Street], docks: &[Dock], floors: &[Slat]) -> Vec<StreetDoor> {
    let widest = streets.iter().map(|street| street.width).fold(0.0, f32::max);
    let at = widest * 0.5 + FROM_CORNER;
    let to_dock = |door: &StreetDoor| {
        let to = |dock: &Dock| dock.opening.distance(door.shape.middle);
        docks.iter().map(to).fold(f32::INFINITY, f32::min)
    };
    let mut doors: Vec<StreetDoor> = Vec::new();
    for style in [DoorStyle::Split, DoorStyle::Light, DoorStyle::Heavy] {
        let sides = streets.iter().filter(|street| street.width < widest);
        let sides = sides.flat_map(|street| [false, true].map(|last| (street, last)));
        let found = sides.filter_map(|(street, last)| {
            let door = across(street, last, at, style);
            let out = door.shape.along.perp();
            // All that it needs, also to swing.
            let (back, front) = (THICKNESS * 0.5 + SPACE, POST.x + door.swing() + SPACE);
            let middle = door.shape.middle;
            let ends = [middle - out * back, middle + out * front];
            let needs = Slat::between(ends[0], ends[1], door.shape.half.x * 2.0 + SPACE * 2.0);
            // Only the street itself is there.
            let fits = at + front < street.length()
                && floors.iter().filter(|floor| overlap(&needs, floor)).count() == 1
                && doors.iter().all(|other| other.shape.middle.distance(middle) > APART);
            fits.then_some(door)
        });
        doors.extend(found.min_by(|a, b| to_dock(a).total_cmp(&to_dock(b))));
    }
    doors
}
