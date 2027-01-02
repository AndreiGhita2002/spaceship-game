//! Turns streets, rooms and docks that belong together into something that people can walk on.

use std::collections::BTreeMap;

use glam::Vec2;

use super::{Passages, rooms::overlap};
use crate::{
    AGENT_RADIUS, Biome, Burrow, Cell, Deck, Frame, Layout, Rect, SectorNode, Slat, Street,
    burrow::{around, without},
    grid::Grid,
    megastructure::LANDING_Z,
    shapes,
};

/// Between ceiling lights, in metres.
const LIGHTS_APART: f32 = 11.0;
/// How far the space at openings and around platforms reaches, for falling.
const OPEN: f32 = 1.5;
/// Networks know the edge of the void this far around them. Further than ceiling lights reach.
const TO_CLIFF: f32 = 10.0;

/// Everything that people can walk to from each other. Numbers of what is in `Passages`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Network {
    pub streets: Vec<usize>,
    pub rooms: Vec<usize>,
    pub docks: Vec<usize>,
}

fn find(parts: &mut [usize], mut i: usize) -> usize {
    while parts[i] != i {
        parts[i] = parts[parts[i]];
        i = parts[i];
    }
    i
}

impl SectorNode {
    /// What people can walk on outside of ships. The one closest to the entrance comes first.
    pub(crate) fn floors(self) -> Vec<(Frame, Layout)> {
        if self.biome != Biome::MaintenanceAccess {
            return Vec::new();
        }
        Passages::new(self).floors()
    }
}

impl Passages {
    /// The one with the dock that is closest to the entrance comes first.
    pub fn networks(&self) -> Vec<Network> {
        let streets = &self.streets.streets;
        let key = |pos: Vec2| pos.to_array().map(f32::to_bits);
        let mut parts: Vec<usize> = (0..streets.len()).collect();
        let mut at_corner: BTreeMap<[u32; 2], usize> = BTreeMap::new();
        for (i, street) in streets.iter().enumerate() {
            for end in street.ends {
                let other = *at_corner.entry(key(end)).or_insert(i);
                let (a, b) = (find(&mut parts, i), find(&mut parts, other));
                parts[a] = b;
            }
        }
        let mut networks: BTreeMap<usize, Network> = BTreeMap::new();
        for i in 0..streets.len() {
            networks.entry(find(&mut parts, i)).or_default().streets.push(i);
        }
        for (i, dock) in self.streets.docks.iter().enumerate() {
            let part = find(&mut parts, at_corner[&key(dock.opening)]);
            networks.entry(part).or_default().docks.push(i);
        }
        for (i, room) in self.rooms.iter().enumerate() {
            let from = room.door.ends[0];
            let away =
                |street: &Street| street.floor().distance(from).max(line_distance(street, from));
            let closest = (0..streets.len())
                .min_by(|a, b| away(&streets[*a]).total_cmp(&away(&streets[*b])))
                .expect("rooms are at streets");
            networks.entry(find(&mut parts, closest)).or_default().rooms.push(i);
        }
        let mut networks: Vec<Network> = networks.into_values().collect();
        let distance = |network: &Network| {
            let docks = network.docks.iter().map(|dock| self.streets.docks[*dock].opening);
            docks.map(|pos| pos.distance(self.entrance)).fold(f32::INFINITY, f32::min)
        };
        networks.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
        networks
    }

    /// One for each network: where it is, and what it is like. Its origin is at its dock closest to the entrance.
    pub(crate) fn floors(&self) -> Vec<(Frame, Layout)> {
        let networks = self.networks();
        let mut burrows: Vec<Burrow> =
            networks.iter().map(|network| self.burrow(network)).collect();
        for (burrow, doors) in burrows.iter_mut().zip(&self.doors) {
            burrow.doors.clone_from(doors);
        }
        self.share_cliffs(&mut burrows);
        networks.iter().zip(burrows).map(|(network, burrow)| self.place(network, burrow)).collect()
    }

    /// Each part of the edge of the void belongs to the networks close to it, with holes for the streets and docks of
    /// all of them. Otherwise they would close each other.
    fn share_cliffs(&self, burrows: &mut [Burrow]) {
        if burrows.is_empty() {
            return;
        }
        let all = burrows.iter().enumerate();
        let floors: Vec<(usize, Slat)> =
            all.flat_map(|(i, burrow)| burrow.all_floors().map(move |floor| (i, *floor))).collect();
        let grid = Grid::new(&Vec::from_iter(floors.iter().map(|(_, floor)| around(floor))));
        for ([a, b], _) in self.cells.edges() {
            let (dir, length) = (b - a).normalize_and_length();
            let near = grid.near(Rect { min: a.min(b), max: a.max(b) }.grow(0.1));
            for [a, b] in without(a, dir, length, near.iter().map(|i| &floors[*i].1)) {
                let part = Slat::between(a, b, 0.0);
                let near = grid.near(Rect { min: a.min(b), max: a.max(b) }.grow(TO_CLIFF));
                let near = near.into_iter().map(|i| &floors[i]);
                let near = near.filter(|(_, floor)| overlap(&part.grow(TO_CLIFF), floor));
                let mut owners: Vec<usize> = near.map(|(i, _)| *i).collect();
                owners.sort_unstable();
                owners.dedup();
                if owners.is_empty() {
                    // It still has to be somewhere, as people see it from afar.
                    owners.push(0);
                }
                owners.into_iter().for_each(|i| burrows[i].cliffs.push([a, b]));
            }
        }
    }

    /// Its floors in the space of the world, without doors, and the cliffs around them.
    pub(super) fn burrow(&self, network: &Network) -> Burrow {
        let docks: Vec<_> = network.docks.iter().map(|i| self.streets.docks[*i]).collect();
        let streets: Vec<Street> =
            network.streets.iter().map(|i| self.streets.streets[*i]).collect();
        let rooms: Vec<_> = network.rooms.iter().map(|i| &self.rooms[*i]).collect();

        // Wide ones first, as those behind get cut into pieces.
        let mut widest = streets.clone();
        widest.sort_by(|a, b| b.width.total_cmp(&a.width));
        let mut burrow = Burrow {
            floors: rooms.iter().map(|room| room.shape).collect(),
            platforms: docks.iter().map(|dock| dock.platform).collect(),
            cliffs: Vec::new(),
            open: Vec::new(),
            shut: Vec::new(),
            doors: Vec::new(),
            furniture: rooms.iter().flat_map(|room| &room.furniture).copied().collect(),
        };
        burrow.floors.extend(widest.iter().map(Street::floor));
        burrow.floors.extend(rooms.iter().map(|room| {
            // Doors end at the edges, but the middle of a person has to get further, on both sides.
            let [from, to] = room.door.ends;
            let out = (to - from).normalize();
            // They start in the middle of the street, which can be narrow.
            let from = from - out * (AGENT_RADIUS + 0.1);
            let to = to + out * (AGENT_RADIUS * 2.0 + 0.2);
            Slat::between(from, to, room.door.width)
        }));
        burrow.open.extend(docks.iter().map(|dock| {
            let out = dock.platform.along.perp();
            let reach =
                (dock.platform.middle - dock.opening).dot(out) + dock.platform.half.y + OPEN;
            Slat {
                middle: dock.opening + out * reach * 0.5,
                along: dock.platform.along,
                half: Vec2::new(dock.platform.half.x + OPEN, reach * 0.5),
            }
        }));
        for street in &streets {
            let [from, to] = street.ends;
            if self.streets.openings.contains(&to) && docks.iter().all(|dock| dock.opening != to) {
                let end = to + (to - from).normalize() * (street.width * 0.5 + OPEN);
                burrow.open.push(Slat::between(to, end, street.width + OPEN * 2.0));
            }
        }
        burrow.shut = self.solid_edges(&burrow);
        burrow
    }

    /// The space around openings is wider than they are, so some of it is solid.
    fn solid_edges(&self, burrow: &Burrow) -> Vec<[Vec2; 2]> {
        const STEP: f32 = 0.05;
        let mut found = Vec::new();
        for floor in burrow.all_floors() {
            let reach = |open: &Slat| overlap(&open.grow(0.1), floor);
            let near: Vec<&Slat> = burrow.open.iter().filter(|open| reach(open)).collect();
            if near.is_empty() {
                continue;
            }
            for (a, b) in shapes::edges(&floor.corners()) {
                let (dir, length) = (b - a).normalize_and_length();
                let count = (length / STEP).ceil() as usize;
                let at = |i: usize| a + dir * (length * i as f32 / count as f32);
                let is_shut = |i: usize| {
                    let pos = at(i) - dir.perp() * 0.02;
                    self.cells.at(pos) == Cell::Solid && near.iter().any(|open| open.contains(pos))
                };
                let mut start = None;
                for i in 0..=count {
                    if is_shut(i) {
                        start = start.or(Some(i));
                    }
                    if let Some(from) = start.filter(|_| i == count || !is_shut(i)) {
                        // A step further on both sides, so that no gap is left.
                        found.push([at(from.saturating_sub(1)), at(i)]);
                        start = None;
                    }
                }
            }
        }
        found.retain(|[a, b]| a != b);
        found
    }

    /// Moves it to its place in the world, and adds lights.
    fn place(&self, network: &Network, mut burrow: Burrow) -> (Frame, Layout) {
        let docks = || network.docks.iter().map(|i| self.streets.docks[*i]);
        let streets = || network.streets.iter().map(|i| self.streets.streets[*i]);
        let away = |pos: &Vec2| pos.distance(self.entrance);
        let nearest = docks().map(|dock| dock.opening).min_by(|a, b| away(a).total_cmp(&away(b)));
        let origin = nearest.or(streets().next().map(|street| street.ends[0])).unwrap_or_default();

        let rooms = network.rooms.iter().map(|i| self.rooms[*i].shape.middle);
        let mut lights: Vec<Vec2> = rooms.collect();
        let along = streets().flat_map(|street| {
            let count = (street.length() / 2.0).ceil() as usize;
            (0..count)
                .map(move |i| street.ends[0].lerp(street.ends[1], (i as f32 + 0.5) / count as f32))
        });
        for pos in docks().map(|dock| dock.platform.middle).chain(along) {
            if lights.iter().all(|other| other.distance(pos) > LIGHTS_APART) {
                lights.push(pos);
            }
        }

        let slats = [&mut burrow.floors, &mut burrow.platforms, &mut burrow.open];
        burrow.doors.iter_mut().for_each(|door| door.shape.middle -= origin);
        burrow.furniture.iter_mut().for_each(|piece| piece.shape.middle -= origin);
        slats.into_iter().flatten().for_each(|slat| slat.middle -= origin);
        burrow.cliffs.iter_mut().chain(&mut burrow.shut).flatten().for_each(|end| *end -= origin);
        lights.iter_mut().for_each(|light| *light -= origin);
        let layout = Layout::dug(burrow, Deck { lights, ..Deck::default() });
        (Frame::at(origin.extend(LANDING_Z)), layout)
    }
}

/// From the line in the middle of a street.
pub(super) fn line_distance(street: &Street, pos: Vec2) -> f32 {
    let [a, b] = street.ends;
    let along = (pos - a).dot(b - a) / a.distance_squared(b);
    a.lerp(b, along.clamp(0.0, 1.0)).distance(pos)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Gates, Structure};

    fn all() -> impl Iterator<Item = (u64, Passages)> {
        let node = |seed| SectorNode { seed, biome: Biome::MaintenanceAccess, depth: 0 };
        (0..25).map(move |seed| (seed, Passages::new(node(seed))))
    }

    #[test]
    fn everything_belongs_to_one_network_and_people_can_walk_all_over_it() {
        for (seed, map) in all() {
            let networks = map.networks();
            let count = |of: fn(&Network) -> usize| networks.iter().map(of).sum::<usize>();
            assert_eq!(count(|n| n.streets.len()), map.streets.streets.len(), "{seed}");
            assert_eq!(count(|n| n.rooms.len()), map.rooms.len(), "{seed}");
            assert_eq!(count(|n| n.docks.len()), map.streets.docks.len(), "{seed}");
            for (network, (frame, layout)) in networks.iter().zip(map.floors()) {
                let nav = Structure::new(layout).nav.clone();
                let mut reached = vec![false; nav.polygons.len()];
                let start = nav.floor_at(glam::Vec3::ZERO, 0.1, &Gates::OPEN).expect("a dock");
                // Right between two polygons, rounding can leave a place in neither of them.
                let around = [Vec2::ZERO, Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y].map(|to| to * 1e-3);
                let number = |at: Vec2| {
                    let mut near = around.iter().map(|off| at + off);
                    let there = near.find_map(|at| nav.floor_at(at.extend(0.0), 0.1, &Gates::OPEN));
                    nav.polygon_at(there.unwrap_or_else(|| panic!("{seed}: no floor at {at}")))
                        .unwrap()
                };
                let mut next = vec![number(start.pos)];
                while let Some(i) = next.pop() {
                    if !std::mem::replace(&mut reached[i], true) {
                        next.extend(nav.links[i].iter().map(|link| link.to));
                    }
                }
                let streets = network.streets.iter().map(|i| map.streets.streets[*i]);
                let middles = streets.map(|street| street.ends[0].midpoint(street.ends[1]));
                let rooms = network.rooms.iter().map(|i| map.rooms[*i].shape.middle);
                for pos in middles.chain(rooms) {
                    let at = pos - frame.pos.truncate();
                    assert!(reached[number(at)], "{seed}: nobody gets to {pos}");
                }
            }
        }
    }

    #[test]
    fn rooms_have_walls_all_around_except_at_doors() {
        for (seed, map) in all().take(10) {
            let networks = map.networks();
            let (frame, layout) = map.floors().swap_remove(0);
            let structure = Structure::new(layout);
            let tunnels = structure.tunnels.as_ref().unwrap();
            for room in networks[0].rooms.iter().map(|i| &map.rooms[*i]) {
                let middle = room.shape.middle - frame.pos.truncate();
                let mut out = 0;
                for i in 0..360 {
                    let dir = Vec2::from_angle((i as f32).to_radians());
                    let distance = tunnels.raycast(middle, dir, 1000.0);
                    // The slow way finds the same.
                    let all = tunnels.walls.iter().filter_map(|wall| wall.raycast(middle, dir));
                    let slow = all.fold(1000.0, f32::min);
                    assert!((distance - slow).abs() < 0.01, "{seed}: {distance} and {slow}");
                    let end = room.shape.middle + dir * distance;
                    out += usize::from(!room.shape.grow(0.1).contains(end));
                }
                assert!((1..100).contains(&out), "{seed}: {out} of 360 get out");
            }
        }
    }
}
