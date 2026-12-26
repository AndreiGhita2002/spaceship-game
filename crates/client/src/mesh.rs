//! Placeholder meshes. All of them fill a 1x1x1 box standing on z = 0, centred in x and y.

use std::f32::consts::{PI, TAU};

use bytemuck::{Pod, Zeroable};
use glam::{Vec3, vec3};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Vertex {
    pub pos: Vec3,
    pub normal: Vec3,
    /// Distance along a curved surface, so that patterns on it aren't stretched, as a multiple of
    /// the width of the mesh. Below 0 on flat surfaces, where the shader works it out.
    pub arc: f32,
}

const FLAT: f32 = -1.0;

type Mesh = (Vec<Vertex>, Vec<u16>);

pub fn cube() -> Mesh {
    let mut mesh: Mesh = Default::default();
    for normal in [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z] {
        let u = if normal.z == 0.0 { Vec3::Z } else { Vec3::X };
        let v = normal.cross(u);
        let corners = [-u - v, u - v, u + v, -u + v];
        let base = mesh.0.len() as u16;
        mesh.0.extend(corners.map(|c| Vertex {
            pos: (normal + c) * 0.5 + vec3(0.0, 0.0, 0.5),
            normal,
            arc: FLAT,
        }));
        mesh.1.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
    }
    mesh
}

pub fn cylinder() -> Mesh {
    const SIDES: u16 = 24;
    let rim = |i: u16| {
        let (sin, cos) = (i as f32 / SIDES as f32 * TAU).sin_cos();
        vec3(cos, sin, 0.0)
    };
    let mut mesh: Mesh = Default::default();
    for i in 0..SIDES {
        let (a, b) = (rim(i), rim(i + 1));
        let base = mesh.0.len() as u16;
        let (pa, pb, up) = (a * 0.5, b * 0.5, Vec3::Z);
        let [start, end] = [i, i + 1].map(|i| i as f32 / SIDES as f32 * PI);
        let vertices = [(pa, a, start), (pb, b, end), (pb + up, b, end), (pa + up, a, start)];
        mesh.0.extend(vertices.map(|(pos, normal, arc)| Vertex { pos, normal, arc }));
        // Caps are fans around the centre. The bottom one is never visible from above.
        mesh.0.extend([up, pa + up, pb + up].map(|pos| Vertex { pos, normal: up, arc: FLAT }));
        mesh.1.extend([0, 1, 2, 0, 2, 3, 4, 5, 6].map(|i| base + i));
    }
    mesh
}

/// Smooth, unlike the others. Its arcs go around it, and are only the right length at the middle.
pub fn sphere() -> Mesh {
    const AROUND: u16 = 64;
    const RINGS: u16 = 32;
    let mut mesh: Mesh = Default::default();
    for ring in 0..=RINGS {
        let (across, up) = (ring as f32 / RINGS as f32 * PI).sin_cos();
        for i in 0..=AROUND {
            let turn = i as f32 / AROUND as f32;
            let (sin, cos) = (turn * TAU).sin_cos();
            let normal = vec3(cos * across, sin * across, -up);
            let pos = normal * 0.5 + vec3(0.0, 0.0, 0.5);
            mesh.0.push(Vertex { pos, normal, arc: turn * PI });
        }
    }
    let row = AROUND + 1;
    for ring in 0..RINGS {
        for i in 0..AROUND {
            let a = ring * row + i;
            // At the poles, one of the two triangles would have no area.
            if ring > 0 {
                mesh.1.extend([a, a + 1, a + row + 1]);
            }
            if ring < RINGS - 1 {
                mesh.1.extend([a, a + row + 1, a + row]);
            }
        }
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangles_face_their_normals() {
        for (vertices, indices) in [cube(), cylinder(), sphere()] {
            for tri in indices.chunks(3) {
                let [a, b, c] = [0, 1, 2].map(|i| vertices[tri[i] as usize]);
                let facing = (b.pos - a.pos).cross(c.pos - a.pos);
                assert!(facing.dot(a.normal) > 0.0);
            }
        }
    }
}
