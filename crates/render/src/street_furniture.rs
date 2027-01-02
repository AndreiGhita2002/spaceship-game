//! What stands around in rooms of streets, see `FurnitureKind`. All of it is solid, so everyone has to see it: the large parts
//! are `Detail::Off`, which are drawn no matter what the setting for decorations is. Only the rest are decorations. All
//! of them are placeholders.

use std::f32::consts::TAU;

use glam::{Quat, Vec2, Vec3, vec2, vec3};
use sim::{Furniture, FurnitureKind, Rng, Slat, Structure};

use crate::{
    decor::Detail,
    scene::{Layer, instance, tumbling},
    street_decor::{Made, rng_at},
    street_pipes::{COPPER, DARK, GREY, PAINTED, STEEL, accent},
};

const BOARD: Vec3 = vec3(0.235, 0.23, 0.215);
/// Of boxes and drums. Dull, as only the lights of doors stand out.
const BOXES: [Vec3; 4] = [
    vec3(0.27, 0.262, 0.245),
    vec3(0.22, 0.26, 0.24),
    vec3(0.24, 0.26, 0.3),
    vec3(0.36, 0.36, 0.34),
];
/// Small lights on instruments. Never red, amber or green, like those of doors.
const LIGHTS: [Vec3; 2] = [vec3(0.55, 0.75, 0.95), vec3(0.85, 0.88, 0.9)];
const DIAL: Vec3 = vec3(0.5, 0.5, 0.47);

/// The decorations of all furniture.
pub fn add(structure: &Structure, made: &mut Vec<Made>) {
    for piece in structure.layout.burrow.iter().flat_map(|burrow| &burrow.furniture) {
        made.append(&mut parts(structure.layout.seed, piece, false));
    }
}

/// Either what is always drawn of a piece, or its decorations. Always the same in the same place.
pub fn parts(seed: u64, piece: &Furniture, solid: bool) -> Vec<Made> {
    let Furniture { kind, shape } = *piece;
    let color = accent(seed, shape.middle, 60).unwrap_or(STEEL * 0.85);
    let mut model = Model { shape, made: Vec::new(), solid, color, high: kind.height() };
    let mut rng = rng_at(seed, shape.middle, 61);
    match kind {
        FurnitureKind::Shelf => model.shelf(&mut rng),
        FurnitureKind::Cabinets => model.cabinets(&mut rng),
        FurnitureKind::Bench => model.bench(&mut rng),
        FurnitureKind::Tank => model.tank(),
        FurnitureKind::Pump => model.pump(),
        FurnitureKind::Transformer => model.transformer(),
        FurnitureKind::Crates => model.crates(&mut rng),
        FurnitureKind::Drums => model.drums(&mut rng),
    }
    model.made
}

struct Model {
    shape: Slat,
    made: Vec<Made>,
    /// Only those that are `Detail::Off`, or only the others. The first are worked out in every frame.
    solid: bool,
    color: Vec3,
    high: f32,
}

/// Places are along it, towards its front, and up, from the middle of its floor. Sizes are the same way.
impl Model {
    fn is_wanted(&self, detail: Detail) -> bool {
        self.solid == (detail == Detail::Off)
    }

    fn pos(&self, at: Vec3) -> Vec3 {
        let Slat { middle, along, .. } = self.shape;
        (middle + along * at.x + along.perp() * at.y).extend(at.z)
    }

    /// `at` is the middle of its lower side.
    fn cuboid(&mut self, detail: Detail, at: Vec3, size: Vec3, color: Vec3) {
        self.turned(detail, at, size, 0.0, color);
    }

    fn turned(&mut self, detail: Detail, at: Vec3, size: Vec3, turn: f32, color: Vec3) {
        if !self.is_wanted(detail) {
            return;
        }
        let yaw = self.shape.along.to_angle() + turn;
        let shape = instance(self.pos(at), size, yaw, color, Layer::Platform);
        self.made.push(Made { detail, round: false, shape });
    }

    fn upright(&mut self, detail: Detail, at: Vec3, wide: f32, high: f32, color: Vec3) {
        if !self.is_wanted(detail) {
            return;
        }
        let size = vec3(wide, wide, high);
        let shape = instance(self.pos(at), size, 0.0, color, Layer::Platform);
        self.made.push(Made { detail, round: true, shape });
    }

    /// A lying cylinder around its middle, which is `at`, along it or towards its front. It is open at one end, so
    /// there is one for each half.
    fn lying(
        &mut self,
        detail: Detail,
        at: Vec3,
        (thick, length): (f32, f32),
        out: bool,
        color: Vec3,
    ) {
        if !self.is_wanted(detail) {
            return;
        }
        let yaw = Quat::from_rotation_z(self.shape.along.to_angle());
        let dir = if out { Vec3::Y } else { Vec3::X };
        for side in [-1.0, 1.0] {
            let rotation = yaw * Quat::from_rotation_arc(Vec3::Z, dir * side);
            let middle = self.pos(at + dir * side * length * 0.25);
            let size = vec3(thick, thick, length * 0.5);
            let shape = tumbling(middle, size, rotation, color, Layer::Platform);
            self.made.push(Made { detail, round: true, shape });
        }
    }

    fn box_color(&self, rng: &mut Rng) -> Vec3 {
        BOXES[rng.below(BOXES.len() as u32) as usize] * rng.range(0.8, 1.1)
    }

    fn shelf(&mut self, rng: &mut Rng) {
        const POST: f32 = 0.045;
        let size = self.shape.half * 2.0;
        let corner = self.shape.half - POST * 0.5;
        for x in [-corner.x, corner.x] {
            for y in [-corner.y, corner.y] {
                self.cuboid(Detail::Off, vec3(x, y, 0.0), vec3(POST, POST, self.high), STEEL);
            }
        }
        let boards = [0.1, 0.46, 0.82];
        for (n, up) in boards.into_iter().enumerate() {
            let board = vec3(size.x - 0.02, size.y - 0.02, 0.03);
            self.cuboid(Detail::Off, vec3(0.0, 0.0, up), board, BOARD);
            let edge = vec3(size.x - POST * 2.0, 0.02, 0.05);
            self.cuboid(Detail::Medium, vec3(0.0, corner.y, up - 0.01), edge, self.color);
            // What is left of what was there.
            let mut at = -corner.x + POST;
            while at < corner.x - 0.15 {
                let item = vec3(rng.range(0.14, 0.34), rng.range(0.2, 0.34), rng.range(0.1, 0.27));
                let (chance, turn) = (rng.unit(), rng.range(-0.15, 0.15));
                let color = self.box_color(rng);
                if at + item.x < corner.x - POST && chance < 0.5 {
                    let place = vec3(at + item.x * 0.5, rng.range(-0.04, 0.03), up + 0.03);
                    let detail = if n == 2 { Detail::Low } else { Detail::Medium };
                    if chance < 0.12 {
                        let wide = item.x.min(0.2);
                        self.upright(detail, place, wide, item.z, color);
                    } else {
                        self.turned(detail, place, item, turn, color);
                        let lid = vec3(item.x + 0.015, item.y + 0.015, 0.025);
                        let top = place.with_z(place.z + item.z - 0.02);
                        self.turned(Detail::High, top, lid, turn, color * 0.8);
                    }
                }
                at += item.x + rng.range(0.03, 0.2);
            }
        }
        // Against falling over.
        let brace = vec3(size.x - POST, 0.012, 0.035);
        self.cuboid(Detail::Medium, vec3(0.0, -corner.y, 0.66), brace, GREY);
    }

    fn cabinets(&mut self, rng: &mut Rng) {
        let size = self.shape.half * 2.0;
        let count = (size.x / 0.62).round().max(1.0) as usize;
        let wide = size.x / count as f32;
        let front = self.shape.half.y - 0.03;
        let plinth = vec3(size.x, size.y - 0.08, 0.08);
        self.cuboid(Detail::Off, vec3(0.0, 0.0, 0.0), plinth, DARK);
        for n in 0..count {
            let x = (n as f32 + 0.5) * wide - self.shape.half.x;
            let body = vec3(wide - 0.012, size.y - 0.06, self.high - 0.08);
            self.cuboid(Detail::Off, vec3(x, 0.0, 0.08), body, self.color);
            // Cables leave at the top, and go into the wall.
            let slot = vec3(wide - 0.2, 0.12, 0.012);
            self.cuboid(Detail::Low, vec3(x, 0.08, self.high - 0.002), slot, DARK);
            let cable = vec3(x - 0.1, -0.12, self.high);
            self.upright(Detail::Medium, cable, 0.09, 0.05, DARK * 1.6);
            self.upright(Detail::Medium, cable + Vec3::X * 0.16, 0.06, 0.035, COPPER);
            if rng.unit() < 0.3 {
                self.open_cabinet(x, wide, front, rng);
            } else {
                self.closed_cabinet(x, wide, front, rng);
            }
        }
    }

    fn closed_cabinet(&mut self, x: f32, wide: f32, front: f32, rng: &mut Rng) {
        let door = vec3(wide - 0.07, 0.02, self.high - 0.17);
        self.cuboid(Detail::Low, vec3(x, front, 0.12), door, self.color * 1.15);
        let handle = vec3(0.025, 0.03, 0.14);
        let at = vec3(x + wide * 0.5 - 0.09, front + 0.02, 0.5);
        self.cuboid(Detail::Medium, at, handle, DARK * 2.0);
        // A panel with instruments.
        let panel = vec3(wide - 0.2, 0.015, 0.2);
        self.cuboid(Detail::Low, vec3(x, front + 0.012, 0.8), panel, DARK * 1.3);
        for n in 0..3 {
            let at = vec3(x + (n as f32 - 1.0) * 0.11, front + 0.022, 0.88);
            if rng.unit() < 0.5 {
                self.lying(Detail::Medium, at + Vec3::Z * 0.04, (0.08, 0.02), true, DIAL);
            } else {
                let light = LIGHTS[rng.below(2) as usize] * rng.range(0.25, 1.0);
                self.cuboid(Detail::Medium, at, vec3(0.03, 0.015, 0.03), light);
            }
        }
        for slot in 0..4 {
            let at = vec3(x, front + 0.011, 0.2 + slot as f32 * 0.05);
            self.cuboid(Detail::High, at, vec3(wide - 0.24, 0.006, 0.018), DARK);
        }
    }

    /// Without its door, so that the boards with electronics show.
    fn open_cabinet(&mut self, x: f32, wide: f32, front: f32, rng: &mut Rng) {
        let hole = vec3(wide - 0.1, 0.01, self.high - 0.2);
        self.cuboid(Detail::Low, vec3(x, front, 0.13), hole, DARK * 0.5);
        for row in 0..4 {
            let up = 0.17 + row as f32 * 0.22;
            let rack = vec3(wide - 0.12, 0.02, 0.17);
            self.cuboid(Detail::Medium, vec3(x, front + 0.006, up), rack, GREY * 0.6);
            for card in 0..6 {
                let at = x + (card as f32 - 2.5) * (wide - 0.16) / 6.0;
                if rng.unit() < 0.8 {
                    let card = vec3(0.045, 0.014, 0.14);
                    let color = BOXES[1] * rng.range(0.6, 1.1);
                    self.cuboid(Detail::High, vec3(at, front + 0.02, up + 0.015), card, color);
                }
                if rng.unit() < 0.35 {
                    let light = LIGHTS[rng.below(2) as usize] * rng.range(0.3, 1.0);
                    let at = vec3(at, front + 0.03, up + 0.12);
                    self.cuboid(Detail::High, at, Vec3::splat(0.014), light);
                }
            }
        }
    }

    fn bench(&mut self, rng: &mut Rng) {
        let size = self.shape.half * 2.0;
        let top = vec3(size.x, size.y, 0.06);
        self.cuboid(Detail::Off, vec3(0.0, 0.0, self.high - 0.06), top, BOARD * 1.15);
        for side in [-1.0, 1.0] {
            let leg = vec3(0.06, size.y - 0.08, self.high - 0.06);
            self.cuboid(Detail::Off, vec3(side * (self.shape.half.x - 0.08), 0.0, 0.0), leg, STEEL);
        }
        let low = vec3(size.x - 0.2, size.y - 0.14, 0.03);
        self.cuboid(Detail::Off, vec3(0.0, 0.0, 0.16), low, GREY * 0.8);
        let drawers = vec3(0.42, size.y - 0.1, 0.36);
        let side = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
        let x = side * (self.shape.half.x - 0.33);
        self.cuboid(Detail::Low, vec3(x, 0.0, self.high - 0.42), drawers, self.color);
        for n in 0..3 {
            let at = vec3(x, self.shape.half.y - 0.045, self.high - 0.4 + n as f32 * 0.115);
            self.cuboid(Detail::Medium, at, vec3(0.38, 0.012, 0.1), self.color * 1.2);
            let handle = at + vec3(0.0, 0.01, 0.05);
            self.cuboid(Detail::High, handle, vec3(0.14, 0.015, 0.018), DARK * 2.0);
        }
        // A vice at the other end.
        let vice = vec3(-side * (self.shape.half.x - 0.25), self.shape.half.y - 0.12, self.high);
        self.cuboid(Detail::Medium, vice, vec3(0.14, 0.2, 0.06), DARK * 2.0);
        for y in [-0.07, 0.05] {
            self.cuboid(Detail::Medium, vice + vec3(0.0, y, 0.06), vec3(0.16, 0.04, 0.08), GREY);
        }
        self.cuboid(Detail::Low, vec3(x, -0.08, self.high), vec3(0.3, 0.2, 0.15), BOXES[2]);
        let rag = vec3(rng.range(-0.15, 0.15), -0.05, self.high);
        self.turned(Detail::Medium, rag, vec3(0.3, 0.2, 0.012), rng.range(-0.6, 0.6), BOXES[3]);
    }

    fn tank(&mut self) {
        let wide = self.shape.half.x * 2.0;
        self.cuboid(Detail::Off, Vec3::ZERO, vec3(wide, wide, 0.06), DARK * 1.5);
        self.upright(Detail::Off, Vec3::Z * 0.06, wide - 0.1, self.high - 0.16, self.color);
        self.upright(Detail::Off, Vec3::Z * (self.high - 0.1), wide - 0.24, 0.06, self.color * 1.1);
        for up in [0.2, 0.72] {
            self.upright(Detail::Low, Vec3::Z * up, wide - 0.07, 0.05, GREY * 0.7);
        }
        self.upright(Detail::Low, Vec3::Z * (self.high - 0.04), 0.26, 0.04, GREY);
        for n in 0..6 {
            let at = Vec2::from_angle(n as f32 * TAU / 6.0) * 0.1;
            self.upright(Detail::High, at.extend(self.high), 0.03, 0.015, DARK * 1.6);
        }
        let front = self.shape.half.y - 0.05;
        self.cuboid(Detail::Medium, vec3(0.0, front, 0.35), vec3(0.06, 0.03, 0.36), DIAL);
        // Into the wall behind it.
        let pipe = vec3(0.2, -0.3, self.high - 0.16);
        self.lying(Detail::Medium, pipe, (0.1, 0.5), true, COPPER);
    }

    fn pump(&mut self) {
        let size = self.shape.half * 2.0;
        self.cuboid(Detail::Off, Vec3::ZERO, vec3(size.x, size.y, 0.12), DARK * 1.6);
        // The motor, with fins.
        let motor = vec3(-0.36, 0.0, 0.42);
        self.lying(Detail::Off, motor, (0.5, 0.72), false, self.color);
        for n in 0..5 {
            let at = motor + Vec3::X * (n as f32 - 2.0) * 0.12;
            self.lying(Detail::Medium, at, (0.55, 0.03), false, self.color * 0.75);
        }
        self.cuboid(Detail::Low, vec3(-0.36, 0.0, 0.64), vec3(0.24, 0.2, 0.12), GREY);
        self.lying(Detail::Low, vec3(0.1, 0.0, 0.42), (0.12, 0.3), false, GREY * 1.2);
        // What it turns.
        self.lying(Detail::Off, vec3(0.45, 0.0, 0.42), (0.58, 0.28), false, PAINTED);
        self.lying(Detail::Low, vec3(0.63, 0.0, 0.42), (0.26, 0.2), false, PAINTED * 1.2);
        self.upright(Detail::Off, vec3(0.45, 0.0, 0.6), 0.2, self.high - 0.6, PAINTED);
        self.upright(Detail::Low, vec3(0.45, 0.0, self.high - 0.05), 0.3, 0.05, GREY);
        for x in [-0.6, -0.12, 0.45] {
            let foot = vec3(0.09, 0.5, 0.16);
            self.cuboid(Detail::Medium, vec3(x, 0.0, 0.1), foot, DARK * 1.8);
        }
    }

    fn transformer(&mut self) {
        let size = self.shape.half * 2.0;
        self.cuboid(Detail::Off, Vec3::ZERO, vec3(size.x, size.y, 0.08), DARK * 1.5);
        let body = vec3(size.x - 0.24, size.y - 0.26, self.high - 0.26);
        self.cuboid(Detail::Off, vec3(0.0, 0.0, 0.08), body, self.color);
        self.cuboid(
            Detail::Off,
            vec3(0.0, 0.0, self.high - 0.18),
            vec3(body.x + 0.06, body.y + 0.06, 0.05),
            self.color * 1.15,
        );
        // To keep it cool.
        for n in 0..8 {
            let x = (n as f32 - 3.5) * body.x / 8.0;
            let fin = vec3(0.035, size.y - 0.06, self.high - 0.42);
            self.cuboid(Detail::Low, vec3(x, 0.0, 0.14), fin, self.color * 0.8);
        }
        for x in [-0.3, 0.0, 0.3] {
            self.upright(Detail::Off, vec3(x, 0.0, self.high - 0.13), 0.1, 0.13, DIAL);
            for up in [0.1, 0.06] {
                let at = vec3(x, 0.0, self.high - up);
                self.upright(Detail::Medium, at, 0.14, 0.018, DIAL * 0.8);
            }
        }
        let plate = vec3(0.3, self.shape.half.y - 0.03, 0.5);
        self.cuboid(Detail::Medium, plate, vec3(0.22, 0.03, 0.15), BOXES[3]);
    }

    fn crates(&mut self, rng: &mut Rng) {
        let size = self.shape.half * 2.0;
        // They stand on a pallet.
        for y in [-1.0, 0.0, 1.0] {
            let beam = vec3(size.x, 0.1, 0.09);
            self.cuboid(Detail::Low, vec3(0.0, y * (size.y * 0.5 - 0.05), 0.0), beam, BOARD * 0.8);
        }
        self.cuboid(Detail::Off, vec3(0.0, 0.0, 0.09), vec3(size.x, size.y, 0.03), BOARD);
        let left = rng.range(0.5, 0.62);
        let parts = [(-0.5 * (size.x - left), left), (0.5 * left, size.x - left)];
        for (n, (x, wide)) in parts.into_iter().enumerate() {
            let high = if n == 0 { self.high - 0.12 } else { rng.range(0.28, 0.45) };
            let color = self.box_color(rng);
            let size = vec3(wide - 0.05, size.y - 0.12, high);
            let at = vec3(x, 0.0, 0.12);
            self.cuboid(Detail::Off, at, size, color);
            for side in [-1.0, 1.0] {
                let strap = vec3(0.04, size.y + 0.015, high + 0.008);
                let at = at + Vec3::X * side * size.x * 0.28;
                self.cuboid(Detail::Medium, at, strap, color * 0.65);
            }
        }
    }

    fn drums(&mut self, rng: &mut Rng) {
        let wide = self.shape.half.y * 2.0;
        let count = (self.shape.half.x * 2.0 / wide).round().max(1.0) as usize;
        for n in 0..count {
            let x = (n as f32 + 0.5) * wide - self.shape.half.x;
            let color = self.box_color(rng);
            self.upright(Detail::Off, vec3(x, 0.0, 0.0), wide - 0.06, self.high - 0.02, color);
            for up in [0.0, 0.25, 0.5, self.high - 0.05] {
                let rim = vec3(x, 0.0, up);
                self.upright(Detail::Low, rim, wide - 0.03, 0.035, color * 0.8);
            }
            self.upright(
                Detail::Low,
                vec3(x, 0.0, self.high - 0.01),
                wide - 0.12,
                0.01,
                color * 0.7,
            );
            let plug = vec2(0.14, 0.0).rotate(Vec2::from_angle(rng.range(0.0, TAU)));
            let at = vec3(x + plug.x, plug.y, self.high);
            self.upright(Detail::Medium, at, 0.07, 0.02, DARK * 2.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::*;

    #[test]
    fn furniture_is_as_large_as_it_is_solid() {
        for kind in FurnitureKind::ALL {
            for n in 0..20 {
                let half = match kind {
                    FurnitureKind::Shelf => vec2(0.9, 0.22),
                    FurnitureKind::Cabinets => vec2(0.62, 0.25),
                    FurnitureKind::Drums => vec2(0.6, 0.3),
                    FurnitureKind::Tank => vec2(0.45, 0.45),
                    FurnitureKind::Crates => vec2(0.55, 0.4),
                    FurnitureKind::Pump => vec2(0.85, 0.4),
                    FurnitureKind::Transformer => vec2(0.65, 0.4),
                    FurnitureKind::Bench => vec2(0.8, 0.31),
                };
                let middle = vec2(n as f32, 3.0);
                let shape = Slat { middle, along: Vec2::from_angle(n as f32 * FRAC_PI_2), half };
                let parts = [true, false].map(|solid| parts(7, &Furniture { kind, shape }, solid));
                let parts = parts.into_iter().flatten().collect::<Vec<_>>();
                assert!(parts.iter().any(|part| part.detail == Detail::Off), "{kind:?}");
                let (mut low, mut high, mut area) = (f32::MAX, 0.0_f32, vec2(0.0, 0.0));
                for Made { shape: part, detail, .. } in parts {
                    let turn = Quat::from_array(part.rotation);
                    for i in 0..8 {
                        let side = |bit: usize| if i >> bit & 1 == 0 { -0.5 } else { 0.5 };
                        let corner = vec3(side(0), side(1), side(2) + 0.5) * part.size;
                        let at = part.pos + turn * corner;
                        let off = at.truncate() - middle;
                        let own = vec2(off.dot(shape.along), off.dot(shape.along.perp())).abs();
                        // Pipes and cables can go into the wall.
                        let past = (own - half).max_element();
                        assert!(past < 0.15, "{kind:?} sticks out {past} m");
                        if detail == Detail::Off {
                            assert!(past < 0.01, "{kind:?} isn't solid {past} m further out");
                            area = area.max(own);
                            (low, high) = (low.min(at.z), high.max(at.z));
                        }
                        assert!(at.z < 1.25, "{kind:?} is higher than walls are drawn");
                    }
                }
                // Nobody bumps into something that they can't see.
                assert!((half - area).max_element() < 0.06, "{kind:?}: {area} of {half}");
                assert!(low < 0.1 && (high - kind.height()).abs() < 0.08, "{kind:?}: {low} {high}");
            }
        }
    }
}
