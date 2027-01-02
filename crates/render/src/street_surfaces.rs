//! What the walls and floors of streets are made of: each section of a network has a look of its own, and it changes at the
//! heavy doors between them, so that people notice where they are. How they look is in `streets.wgsl`.

use std::f32::consts::FRAC_PI_2;

use glam::{Vec2, Vec3, vec3};
use sim::{BlockKind, DoorStyle, Slat, StreetDoor, Structure};

use crate::{
    passages::NEAR,
    scene::{Instance, Layer, Viewer, instance},
    street_decor::rng_at,
    street_lamps::{StreetLight, TINTS},
    street_pipes::ROOM,
};

/// How far people see into walls, so there must be something.
const BELOW_WALLS: f32 = 0.35;
/// Square metres. What is smaller is only the space between a heavy door and the void.
const SMALL: f32 = 60.0;

/// Their numbers must match `streets.wgsl`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Look {
    /// Large and smooth.
    Panels,
    Pressed,
    Plated,
    Painted,
    /// Strips that lie over each other.
    Lapped,
    Ribbed,
}

impl Look {
    const ALL: [Self; 6] =
        [Self::Panels, Self::Pressed, Self::Plated, Self::Painted, Self::Lapped, Self::Ribbed];

    /// Only where nothing else is drawn, like at the top of walls.
    fn color(self) -> Vec3 {
        match self {
            Self::Panels => vec3(0.34, 0.35, 0.36),
            Self::Pressed => vec3(0.26, 0.27, 0.29),
            Self::Plated => vec3(0.27, 0.28, 0.3),
            Self::Painted => vec3(0.35, 0.36, 0.35),
            Self::Lapped => vec3(0.29, 0.3, 0.3),
            Self::Ribbed => vec3(0.3, 0.31, 0.32),
        }
    }
}

/// A part of a floor that is in one section.
#[derive(Clone, Copy, Debug)]
struct Piece {
    shape: Slat,
    section: usize,
    platform: bool,
}

/// The sections of a network of streets.
pub struct Sections {
    pieces: Vec<Piece>,
    /// Of each section, and the direction that its floor is laid in.
    looks: Vec<(Look, f32)>,
    /// The colour of its lamps.
    tints: Vec<Vec3>,
}

/// Cuts it where the heavy doors in it are.
fn cut(shape: Slat, doors: &[StreetDoor], reach: f32) -> Vec<Slat> {
    let mut ends = vec![-shape.half.x, shape.half.x];
    for StreetDoor { shape: door, .. } in doors {
        let off = door.middle - shape.middle;
        let (at, side) = (off.dot(shape.along), off.dot(shape.along.perp()).abs());
        let is_across = door.along.dot(shape.along).abs() < 0.1;
        if is_across && at.abs() < shape.half.x && side < shape.half.y + reach {
            ends.push(at);
        }
    }
    ends.sort_by(f32::total_cmp);
    let parts = ends.windows(2).filter(|ends| ends[1] - ends[0] > 1e-3);
    let parts = parts.map(|ends| Slat {
        middle: shape.middle + shape.along * (ends[0] + ends[1]) * 0.5,
        half: Vec2::new((ends[1] - ends[0]) * 0.5, shape.half.y),
        ..shape
    });
    parts.collect()
}

/// Do they have more than an edge in common?
fn overlap(a: &Slat, b: &Slat) -> bool {
    let axes = [a.along, a.along.perp(), b.along, b.along.perp()];
    axes.iter().all(|axis| {
        let reach = |slat: &Slat| {
            slat.half.x * slat.along.dot(*axis).abs()
                + slat.half.y * slat.along.perp().dot(*axis).abs()
        };
        (a.middle - b.middle).dot(*axis).abs() < reach(a) + reach(b) - 0.02
    })
}

impl Sections {
    pub fn new(structure: &Structure) -> Option<(Self, Vec<StreetDoor>)> {
        let burrow = structure.layout.burrow.as_ref()?;
        let heavy = burrow.doors.iter().filter(|door| door.style == DoorStyle::Heavy);
        let heavy: Vec<StreetDoor> = heavy.copied().collect();
        let floors = burrow.floors.iter().flat_map(|floor| cut(*floor, &heavy, 0.0));
        let floors = floors.map(|shape| (shape, false));
        let platforms = burrow.platforms.iter().map(|shape| (*shape, true));
        let unknown = usize::MAX;
        let pieces = floors.chain(platforms);
        let pieces = pieces.map(|(shape, platform)| Piece { shape, section: unknown, platform });
        let mut pieces: Vec<Piece> = pieces.collect();

        // Whatever touches belongs together.
        let mut areas: Vec<f32> = Vec::new();
        for first in 0..pieces.len() {
            if pieces[first].section != unknown {
                continue;
            }
            let section = areas.len();
            areas.push(0.0);
            pieces[first].section = section;
            let mut next = vec![first];
            while let Some(i) = next.pop() {
                let here = pieces[i].shape;
                areas[section] += here.half.element_product() * 4.0;
                for (other, piece) in pieces.iter_mut().enumerate() {
                    if piece.section == unknown && overlap(&here, &piece.shape) {
                        piece.section = section;
                        next.push(other);
                    }
                }
            }
        }

        let mut new = Self { pieces, looks: Vec::new(), tints: Vec::new() };
        let beside: Vec<[usize; 2]> = heavy
            .iter()
            .map(|door| {
                [-1.0, 1.0].map(|side| {
                    new.section_at(door.shape.middle + door.shape.along.perp() * side * 0.5)
                })
            })
            .collect();
        let mut looks: Vec<Option<Look>> = vec![None; areas.len()];
        let is_small = |section: &usize| areas[*section] < SMALL;
        let (small, large): (Vec<usize>, Vec<usize>) = (0..areas.len()).partition(is_small);
        let others = |looks: &[Option<Look>], section: usize| -> Vec<Look> {
            let pairs = beside.iter().filter(|pair| pair.contains(&section));
            pairs.flatten().filter_map(|other| looks[*other]).collect()
        };
        for section in large {
            let others = others(&looks, section);
            // Those that are elsewhere in the network only come again when there are no more.
            let uses = |look: Look| looks.iter().flatten().filter(|other| **other == look).count();
            let free = Look::ALL.into_iter().filter(|look| !others.contains(look));
            let free: Vec<Look> = free.collect();
            let fewest = free.iter().map(|look| uses(*look)).min().unwrap_or(0);
            let mut best: Vec<Look> =
                free.into_iter().filter(|look| uses(*look) == fewest).collect();
            if best.is_empty() {
                best = Look::ALL.to_vec();
            }
            // By where it is, or all networks would start with the same one.
            let first = new.pieces.iter().find(|piece| piece.section == section);
            let at = first.map_or(Vec2::ZERO, |piece| piece.shape.middle);
            let mut rng = rng_at(structure.layout.seed, at, 70);
            looks[section] = Some(best[rng.below(best.len() as u32) as usize]);
        }
        for section in small {
            let plated = !others(&looks, section).contains(&Look::Plated);
            looks[section] = Some(if plated { Look::Plated } else { Look::Panels });
        }
        let looks = looks.into_iter().enumerate();
        new.looks =
            looks.map(|(i, look)| (look.unwrap_or(Look::Panels), new.direction(i))).collect();
        let mut tints: Vec<Option<usize>> = vec![None; areas.len()];
        for section in 0..areas.len() {
            // Not the same as behind any of its doors, if possible.
            let pairs = beside.iter().filter(|pair| pair.contains(&section));
            let others: Vec<usize> = pairs.flatten().filter_map(|other| tints[*other]).collect();
            let free: Vec<usize> = (0..TINTS.len()).filter(|i| !others.contains(i)).collect();
            let first = new.pieces.iter().find(|piece| piece.section == section);
            let at = first.map_or(Vec2::ZERO, |piece| piece.shape.middle);
            let pick = rng_at(structure.layout.seed, at, 81).below(TINTS.len() as u32) as usize;
            tints[section] = Some(free.get(pick % free.len().max(1)).copied().unwrap_or(pick));
        }
        new.tints = tints.into_iter().map(|tint| TINTS[tint.unwrap_or(0)]).collect();
        Some((new, heavy))
    }

    pub fn tint_at(&self, pos: Vec2) -> Vec3 {
        self.tints.get(self.section_at(pos)).copied().unwrap_or(Vec3::ONE)
    }

    /// That of most of its floor. All of it is laid the same way, as streets lie over each other where they meet.
    fn direction(&self, section: usize) -> f32 {
        let mut found: Vec<(f32, f32)> = Vec::new();
        for Piece { shape, .. } in self.pieces.iter().filter(|piece| piece.section == section) {
            let angle = shape.along.to_angle().rem_euclid(FRAC_PI_2);
            let area = shape.half.element_product();
            let same = |other: f32| {
                let off = (other - angle).abs();
                off.min(FRAC_PI_2 - off) < 0.02
            };
            match found.iter_mut().find(|(other, _)| same(*other)) {
                Some((_, total)) => *total += area,
                None => found.push((angle, area)),
            }
        }
        found.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map_or(0.0, |(angle, _)| angle)
    }

    /// That of the closest floor.
    fn section_at(&self, pos: Vec2) -> usize {
        let away = |piece: &&Piece| piece.shape.distance(pos);
        let closest = self.pieces.iter().min_by(|a, b| away(a).total_cmp(&away(b)));
        closest.map_or(0, |piece| piece.section)
    }
}

/// The walls and floors of one network. They never change.
struct Made {
    structure: Structure,
    floors: Vec<(Slat, Instance)>,
    walls: Vec<(Slat, Instance)>,
    /// Below the floors. Plain.
    below: Vec<(Slat, Instance)>,
    /// In the same order as in the layout.
    lights: Vec<StreetLight>,
}

impl Made {
    fn new(structure: &Structure) -> Self {
        let mut made = Self {
            structure: structure.clone(),
            floors: Vec::new(),
            walls: Vec::new(),
            below: Vec::new(),
            lights: Vec::new(),
        };
        let Some((sections, heavy)) = Sections::new(structure) else { return made };
        made.lights = StreetLight::all(structure, &sections);
        let cube = |shape: Slat, [bottom, top]: [f32; 2], color: Vec3, layer: Layer| {
            let size = (shape.half * 2.0).extend(top - bottom);
            instance(shape.middle.extend(bottom), size, shape.along.to_angle(), color, layer)
        };
        let of = |section: usize, cube: Instance| {
            let (look, angle) = sections.looks[section];
            Instance { material: look as u8 as f32, wear: angle, color: look.color(), ..cube }
        };
        for Piece { shape, section, platform } in &sections.pieces {
            let is_room = !platform && shape.half.y > ROOM;
            // Rooms have a direction of their own. A bit higher, so that they cover the ends of streets.
            let top = if is_room { 0.001 } else { 0.0 };
            let heights = [if *platform { -1.0 } else { -0.5 }, top];
            let mut floor = of(*section, cube(*shape, heights, Vec3::ONE, Layer::Platform));
            if is_room {
                floor.wear = shape.along.to_angle();
            }
            made.floors.push((*shape, floor));
            if !platform {
                let wider = shape.grow(BELOW_WALLS);
                let color = vec3(0.1, 0.1, 0.095);
                made.below.push((wider, cube(wider, [-0.5, -0.03], color, Layer::Platform)));
            }
        }
        let height = BlockKind::Wall.shown_height();
        for wall in structure.tunnels.iter().flat_map(|tunnels| &tunnels.walls[..tunnels.inside]) {
            for shape in cut(*wall, &heavy, 0.2) {
                let inside = shape.middle + shape.along.perp() * (shape.half.y + 0.1);
                let wall = cube(shape, [0.0, height], Vec3::ONE, Layer::StreetWall);
                made.walls.push((shape, of(sections.section_at(inside), wall)));
            }
        }
        made
    }
}

/// Remembers them, as they are the same in every frame.
#[derive(Default)]
pub struct StreetSurfaces(Vec<Made>);

impl StreetSurfaces {
    /// For one network of streets, which has to be known before it is drawn.
    pub fn update(&mut self, structure: &Structure) {
        if self.0.iter().all(|made| made.structure != *structure) {
            // More are never close.
            if self.0.len() >= 8 {
                self.0.remove(0);
            }
            self.0.push(Made::new(structure));
        }
    }

    /// Those of a network that is known, and otherwise none.
    pub fn lights(&self, structure: &Structure) -> &[StreetLight] {
        let made = self.0.iter().find(|made| made.structure == *structure);
        made.map_or(&[], |made| &made.lights)
    }

    /// Those close by, for `Scene::street_cubes`, and what is plain.
    pub fn add(
        &self,
        structure: &Structure,
        viewer: Viewer,
        cubes: &mut Vec<Instance>,
        plain: &mut Vec<Instance>,
    ) {
        let Some(made) = self.0.iter().find(|made| made.structure == *structure) else { return };
        let eye = viewer.eye.truncate();
        let is_near = |(shape, _): &&(Slat, Instance)| shape.distance(eye) < NEAR;
        plain.extend(made.below.iter().filter(is_near).map(|(_, cube)| *cube));
        cubes.extend(made.floors.iter().filter(is_near).map(|(_, cube)| *cube));
        // Only those facing the camera, as the others would cover the streets.
        let faces = |(wall, _): &&(Slat, Instance)| {
            wall.along.perp().dot(viewer.camera.truncate() - wall.middle) > 0.0
        };
        cubes.extend(made.walls.iter().filter(is_near).filter(faces).map(|(_, cube)| *cube));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use sim::{Biome, World};

    use super::*;

    #[test]
    fn looks_only_change_at_heavy_doors() {
        let (mut changes, mut same, mut seen) = (0, 0, BTreeSet::new());
        for seed in 1..=6 {
            let mut world = World::demo(seed);
            world.change_biome(Biome::MaintenanceAccess);
            for on in world.surfaces() {
                let structure = &world.entities.structures[on];
                let Some((sections, heavy)) = Sections::new(structure) else { continue };
                let look = |pos: Vec2| sections.looks[sections.section_at(pos)].0;
                for (i, a) in sections.pieces.iter().enumerate() {
                    for b in &sections.pieces[..i] {
                        assert!(a.section == b.section || !overlap(&a.shape, &b.shape), "{seed}");
                    }
                }
                for StreetDoor { shape, .. } in &heavy {
                    let sides = [-0.5, 0.5].map(|off| shape.middle + shape.along.perp() * off);
                    let differs = look(sides[0]) != look(sides[1]);
                    *(if differs { &mut changes } else { &mut same }) += 1;
                }
                seen.extend(sections.looks.iter().map(|(look, _)| *look));
                // All of the walls are still there.
                let made = Made::new(structure);
                let tunnels = structure.tunnels.as_ref().unwrap();
                let length = |walls: &mut dyn Iterator<Item = &Slat>| -> f32 {
                    walls.map(|wall| wall.half.x).sum()
                };
                let before = length(&mut tunnels.walls[..tunnels.inside].iter());
                let after = length(&mut made.walls.iter().map(|(wall, _)| wall));
                assert!((before - after).abs() < before * 1e-3, "{seed}: {before} {after}");
            }
        }
        println!("{changes} doors between different looks, {same} between the same");
        assert_eq!(seen.len(), Look::ALL.len());
        assert!(same * 10 < changes, "{same} {changes}");
    }
}
