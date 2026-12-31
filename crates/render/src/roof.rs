//! Draws the roofs of ships, from the faces that the sim says they have.

use glam::{Mat3, Quat, Vec2, Vec3, vec2, vec3};
use sim::{Layout, Material, Rng, Roof, RoofFace, RoofItem, RoofItemKind, RoofShape};

use crate::scene::{Instance, Layer, Scene, instance, worn};

/// Of the plates that it is made of. They only reach down, so what is on a roof stands on it.
const THICKNESS: f32 = 0.05;
/// How far plates reach past their edges, so that no gaps show between them.
const OVERLAP: f32 = 0.004;
const COLOR: Vec3 = vec3(0.3, 0.32, 0.36);
const WEAR: f32 = 0.6;
const ITEM_COLOR: Vec3 = vec3(0.4, 0.38, 0.34);
/// How many tries there are to put a plate on each square metre.
const PLATES: f32 = 0.5;
/// So that nobody could hide behind them.
const THICKEST_PLATE: f32 = 0.08;

impl Scene {
    /// In the space of its ship.
    pub fn add_roof(&mut self, roof: &Roof, shape: &RoofShape, layer: Layer) {
        for face in shape.faces() {
            let part = face.part.and_then(|part| roof.parts.get(part));
            let material = part.map_or(roof.material, |part| part.material);
            self.add_roof_face(face, material, layer);
        }
        for item in &roof.items {
            self.add_roof_item(item, shape, layer);
        }
    }

    /// Ugly placeholders, only boxes and cylinders.
    fn add_roof_item(&mut self, item: &RoofItem, shape: &RoofShape, layer: Layer) {
        let Some((height, _)) = shape.at(item.at) else { return };
        // On slopes they reach down to the lowest of their corners.
        let corners = corners_of(item.at, item.turn, item.size.truncate() * 0.5);
        let heights = corners.iter().filter_map(|at| shape.at(*at)).map(|(height, _)| height);
        let sunk = height - heights.fold(height, f32::min);
        let size = item.size;
        // Along, across and up from where it stands.
        let place = |at: Vec3, size: Vec3, color: Vec3| {
            let at = item.at.extend(height) + Quat::from_rotation_z(item.turn) * at;
            worn(WEAR, instance(at, size, item.turn, color, layer))
        };
        let up = |from: f32, to: f32| (Vec3::Z * from, to - from);
        // A tapering one, as steps.
        let steps = |count: usize, width: &dyn Fn(f32) -> f32| -> Vec<Instance> {
            let step = |i: usize| {
                let [low, high] = [i, i + 1].map(|i| size.z * i as f32 / count as f32);
                let (at, tall) = up(if i == 0 { -sunk } else { low }, high);
                let wide = size.truncate() * width((i as f32 + 0.5) / count as f32);
                place(at, wide.extend(tall), ITEM_COLOR)
            };
            (0..count).map(step).collect()
        };
        match item.kind {
            RoofItemKind::Antenna => {
                let (at, tall) = up(-sunk, size.z);
                let thin = size.truncate() * 0.3;
                self.cylinders.push(place(at, thin.extend(tall), ITEM_COLOR));
                for (high, wide) in [(0.6, 1.0), (0.85, 0.7)] {
                    let bar = vec3(size.x * 3.0 * wide, size.y * 0.2, 0.05);
                    self.solid_cubes.push(place(Vec3::Z * size.z * high, bar, ITEM_COLOR));
                }
            }
            RoofItemKind::Vent => {
                let (at, tall) = up(-sunk, size.z);
                self.solid_cubes.push(place(at, size.with_z(tall), ITEM_COLOR));
                for i in 0..3 {
                    let at = vec3(0.0, 0.0, size.z * (0.2 + 0.25 * i as f32));
                    let slit = vec3(size.x * 0.8, size.y + 0.03, size.z * 0.12);
                    self.solid_cubes.push(place(at, slit, ITEM_COLOR * 0.3));
                }
            }
            RoofItemKind::Spire => self.cylinders.extend(steps(6, &|up| 1.0 - up)),
            RoofItemKind::Dome => self.cylinders.extend(steps(5, &|up| (1.0 - up * up).sqrt())),
            RoofItemKind::Pipe => {
                let raised = size.z * 0.25;
                let pipe = vec3(size.x, size.y, size.z - raised);
                self.solid_cubes.push(place(Vec3::Z * raised, pipe, ITEM_COLOR));
                for end in [-0.4, 0.4] {
                    let (at, tall) = up(-sunk, raised);
                    let foot = vec3(size.y * 0.5, size.y * 0.8, tall);
                    self.solid_cubes.push(place(
                        at + Vec3::X * size.x * end,
                        foot,
                        ITEM_COLOR * 0.6,
                    ));
                }
            }
        }
    }

    fn add_roof_face(&mut self, face: &RoofFace, material: Option<Material>, layer: Layer) {
        // Worn metal is much quicker to draw.
        let wedges = if material.is_some() { &mut self.material_wedges } else { &mut self.wedges };
        let number = material.map(|material| material as u8 as f32);
        // Two triangles with a right angle for each, on both sides of its height.
        for pair in face.corners[1..].windows(2) {
            let corners = [face.corners[0], pair[0], pair[1]];
            let side = |i: usize| (corners[(i + 1) % 3], corners[(i + 2) % 3]);
            let length = |i: &usize| side(*i).0.distance(side(*i).1);
            let top = (0..3).max_by(|a, b| length(a).total_cmp(&length(b))).unwrap_or(0);
            let (top, (a, b)) = (corners[top], side(top));
            let foot = a + (b - a) * ((top - a).dot(b - a) / a.distance_squared(b));
            for (x, y) in [(b, top), (top, a)] {
                if let Some(wedge) = wedge(foot, x, y, face.normal, layer) {
                    let material = number.unwrap_or(wedge.material);
                    wedges.push(Instance { material, ..wedge });
                }
            }
        }
    }
}

fn corners_of(middle: Vec2, turn: f32, half: Vec2) -> [Vec2; 4] {
    let along = Vec2::from_angle(turn);
    let corner = |x: f32, y: f32| middle + along * half.x * x + along.perp() * half.y * y;
    [corner(1.0, 1.0), corner(-1.0, 1.0), corner(-1.0, -1.0), corner(1.0, -1.0)]
}

/// Thin plates all over it. They only depend on the seed and the roof, not on what is below.
pub fn plates(layout: &Layout) -> Vec<Instance> {
    let Some(roof) = &layout.roof else { return Vec::new() };
    let mut plates = Vec::new();
    // `decor.rs` uses the numbers of decks.
    let mut rng = Rng::of(layout.seed, 0x_4007 << 48);
    for face in roof.shape(&layout.outline).faces().iter().filter(|face| !face.side) {
        let corners = &face.corners;
        let next = |i: usize| corners[(i + 1) % corners.len()];
        let length = |i: &usize| corners[*i].distance(next(*i));
        let longest = (0..corners.len()).max_by(|a, b| length(a).total_cmp(&length(b)));
        let Some(longest) = longest else { continue };
        let along = (next(longest) - corners[longest]).normalize();
        let across = face.normal.cross(along);
        let flat = |at: &Vec3| vec2((at - corners[0]).dot(along), (at - corners[0]).dot(across));
        let shape: Vec<Vec2> = corners.iter().map(flat).collect();
        let min = shape.iter().copied().fold(Vec2::MAX, Vec2::min);
        let max = shape.iter().copied().fold(Vec2::MIN, Vec2::max);
        let inside = |at: Vec2| {
            (0..shape.len()).all(|i| {
                let (a, b) = (shape[i], shape[(i + 1) % shape.len()]);
                (b - a).perp_dot(at - a) >= 0.0
            })
        };
        let size = max - min;
        for _ in 0..(size.x * size.y * PLATES).ceil() as usize {
            let half = vec2(rng.range(0.2, 0.9), rng.range(0.1, 0.5));
            let middle = vec2(rng.range(min.x, max.x), rng.range(min.y, max.y));
            let thickness = rng.range(0.02, THICKEST_PLATE);
            let shade = rng.range(0.75, 1.15);
            if !corners_of(middle, 0.0, half).into_iter().all(inside) {
                continue;
            }
            let at = corners[0] + along * middle.x + across * middle.y;
            let rotation = Quat::from_mat3(&Mat3::from_cols(along, across, face.normal));
            let size = (half * 2.0).extend(thickness);
            let plate = worn(WEAR, instance(at, size, 0.0, COLOR * shade, Layer::Hull));
            plates.push(Instance { rotation: rotation.normalize().to_array(), ..plate });
        }
    }
    plates
}

/// With its right angle at `corner`. The others follow counter-clockwise.
fn wedge(corner: Vec3, x: Vec3, y: Vec3, normal: Vec3, layer: Layer) -> Option<Instance> {
    let (width, length) = (corner.distance(x), corner.distance(y));
    if width.min(length) < 1e-3 {
        return None;
    }
    let along = (x - corner) / width;
    let across = normal.cross(along);
    let pos = corner - (along + across) * OVERLAP - normal * THICKNESS;
    let size = vec3(width + OVERLAP * 4.0, length + OVERLAP * 4.0, THICKNESS);
    let rotation = Quat::from_mat3(&Mat3::from_cols(along, across, normal)).normalize();
    let flat = worn(WEAR, instance(pos, size, 0.0, COLOR, layer));
    Some(Instance { rotation: rotation.to_array(), ..flat })
}

#[cfg(test)]
mod tests {
    use sim::{Floorplan, RoofEdge, RoofPart, Structure};

    use super::*;

    #[test]
    fn plates_cover_exactly_the_faces() {
        let structure = Structure::new(Floorplan::demo().build(1).unwrap());
        let (roof, shape) =
            (structure.layout.roof.as_ref().unwrap(), structure.roof.as_ref().unwrap());
        let mut scene = Scene::default();
        scene.add_roof(roof, shape, Layer::Hull);
        println!("{} faces, {} wedges", shape.faces().len(), scene.wedges.len());
        assert!(scene.wedges.len() < 500, "it is sent in every frame");
        let mut area = 0.0;
        for wedge in &scene.wedges {
            let size = wedge.size - vec3(1.0, 1.0, 0.0) * OVERLAP * 4.0;
            let rotation = Quat::from_array(wedge.rotation);
            area += size.x * size.y * 0.5;
            // A place on its top, as in the shader.
            let middle = wedge.pos + rotation * (wedge.size * vec3(0.3, 0.3, 1.0));
            let (height, normal) = shape.at(middle.truncate()).unwrap();
            assert!((height - middle.z).abs() < 0.05, "{height} at {middle}");
            assert!(rotation.mul_vec3(Vec3::Z).dot(normal) > 0.9);
        }
        let faces = shape.faces().iter().map(|face| {
            let first = face.corners[0];
            let parts = face.corners[1..].windows(2);
            parts.map(|p| (p[0] - first).cross(p[1] - first).length() * 0.5).sum::<f32>()
        });
        let faces: f32 = faces.sum();
        assert!((area - faces).abs() < faces * 0.01, "{area} of {faces}");
    }

    #[test]
    fn plates_and_items_stand_on_the_roof() {
        let mut plan = Floorplan::demo();
        let corners = [(-3.0, -5.0), (3.0, -5.0), (3.0, 2.0), (-3.0, 2.0)];
        let outline = corners.map(|at| sim::Corner { at: at.into(), bend: 0.0 }).to_vec();
        let edge = RoofEdge::Slope { height: 0.5, width: 0.6 };
        plan.roof.parts = vec![RoofPart { outline, height: 1.0, edge, material: None }];
        let kinds = [
            RoofItemKind::Antenna,
            RoofItemKind::Vent,
            RoofItemKind::Spire,
            RoofItemKind::Dome,
            RoofItemKind::Pipe,
        ];
        let item = |(i, kind)| {
            let (at, size) = (vec2(i as f32 * 1.6 - 3.0, -4.7), vec3(1.0, 0.8, 1.2));
            RoofItem { kind, at, turn: 0.4, size }
        };
        plan.roof.items = kinds.into_iter().enumerate().map(item).collect();
        let layout = plan.build(1).unwrap();
        let shape = layout.roof.as_ref().unwrap().shape(&layout.outline);
        let made = plates(&layout);
        println!("{} plates", made.len());
        assert!((20..300).contains(&made.len()));
        for plate in &made {
            let (height, normal) = shape.at(plate.pos.truncate()).unwrap();
            assert!((height - plate.pos.z).abs() < 1e-2);
            assert!(Quat::from_array(plate.rotation).mul_vec3(Vec3::Z).dot(normal) > 0.999);
        }
        // Rooms make no difference.
        let mut other = layout.clone();
        other.decks.iter_mut().for_each(|deck| deck.rooms.clear());
        assert_eq!(plates(&other).len(), made.len());

        let mut scene = Scene::default();
        scene.add_roof(layout.roof.as_ref().unwrap(), &shape, Layer::Hull);
        let shapes = scene.solid_cubes.iter().chain(&scene.cylinders);
        for thing in shapes {
            let top = shape.at(thing.pos.truncate()).unwrap().0.max(shape.top());
            assert!(thing.pos.z + thing.size.z < top + 1.3 && thing.size.min_element() > 0.0);
        }
    }
}
