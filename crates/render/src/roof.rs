//! Draws the roofs of ships, from the faces that the sim says they have.

use glam::{Mat3, Quat, Vec3, vec3};
use sim::{Material, Roof, RoofFace, RoofShape};

use crate::scene::{Instance, Layer, Scene, instance, worn};

/// Of the plates that it is made of. They only reach down, so what is on a roof stands on it.
const THICKNESS: f32 = 0.05;
/// How far plates reach past their edges, so that no gaps show between them.
const OVERLAP: f32 = 0.004;
const COLOR: Vec3 = vec3(0.3, 0.32, 0.36);
const WEAR: f32 = 0.6;

impl Scene {
    /// In the space of its ship.
    pub fn add_roof(&mut self, roof: &Roof, shape: &RoofShape, layer: Layer) {
        for face in shape.faces() {
            let part = face.part.and_then(|part| roof.parts.get(part));
            let material = part.map_or(roof.material, |part| part.material);
            self.add_roof_face(face, material, layer);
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
    use sim::{Floorplan, Structure};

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
}
