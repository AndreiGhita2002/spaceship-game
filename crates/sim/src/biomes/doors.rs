//! Doors in the streets of Maintenance Access.

use glam::Vec2;

use super::{Dock, Street, rooms::overlap};
use crate::Slat;

/// How thick doors are.
const THICKNESS: f32 = 0.2;
/// How far they reach into the walls on both sides, so that nobody sees past them.
const INTO_WALLS: f32 = 0.02;
/// Between a door and the street that it is next to.
const FROM_CORNER: f32 = 0.8;
/// Between doors and everything else, like other streets.
const SPACE: f32 = 0.4;

/// A door across a street, this far from its first end.
fn across(street: &Street, at: f32) -> Slat {
    let [from, to] = street.ends;
    let along = (to - from).normalize();
    Slat {
        middle: from + along * at,
        along: along.perp(),
        half: Vec2::new(street.width * 0.5 + INTO_WALLS, THICKNESS * 0.5),
    }
}

/// Just one for now, to try it: in the closest side street to a dock. Floors are those of all streets and rooms.
pub(super) fn first_door(streets: &[Street], docks: &[Dock], floors: &[Slat]) -> Option<Slat> {
    let widest = streets.iter().map(|street| street.width).fold(0.0, f32::max);
    let mouths = streets.iter().filter(|street| street.width < widest).flat_map(|street| {
        let at = widest * 0.5 + FROM_CORNER;
        [at, street.length() - at].map(|at| (street, at))
    });
    let fits = |(street, at): &(&Street, f32)| {
        let door = across(street, *at);
        // Only the street itself is there.
        *at > 0.0
            && *at < street.length()
            && floors.iter().filter(|floor| overlap(&door.grow(SPACE), floor)).count() == 1
    };
    let to_dock = |door: &Slat| {
        docks.iter().map(|dock| dock.opening.distance(door.middle)).fold(f32::INFINITY, f32::min)
    };
    let doors = mouths.filter(fits).map(|(street, at)| across(street, at));
    doors.min_by(|a, b| to_dock(a).total_cmp(&to_dock(b)))
}
