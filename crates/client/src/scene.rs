//! Turns world state into boxes and cylinders to draw. Everything is in ship-local space.

use std::f32::consts::FRAC_PI_4;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec2, Vec3, Vec4, vec3};
use sim::{BlockKind, Entity, EntityKind, Item, Rect, World, megastructure};

/// What happens to an instance when the player can't see it. Values match `scene.wgsl`.
#[derive(Clone, Copy, PartialEq)]
pub enum Layer {
    /// Drawn dimmed, as if remembered.
    Ship = 0,
    /// Hidden.
    Creature = 1,
    /// Black, unless piloting.
    Outside = 2,
    /// Always fully drawn.
    Always = 3,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Instance {
    /// Centre of the bottom face.
    pub pos: Vec3,
    pub yaw: f32,
    pub size: Vec3,
    pub layer: f32,
    pub color: Vec4,
}

#[derive(Default)]
pub struct Scene {
    /// Drawn first.
    pub solid_cubes: Vec<Instance>,
    /// Drawn after everything solid, because creatures fade at the edge of vision.
    pub cubes: Vec<Instance>,
    pub cylinders: Vec<Instance>,
}

pub const EYE_HEIGHT: f32 = 0.7;
const WALL_HEIGHT: f32 = 1.3;
/// How far away towers are drawn. Fog hides the edge.
pub const VIEW_DISTANCE: f32 = 520.0;

fn instance(pos: Vec3, size: Vec3, yaw: f32, color: Vec3, layer: Layer) -> Instance {
    Instance { pos, yaw, size, layer: layer as u8 as f32, color: color.extend(1.0) }
}

fn on_deck(rect: Rect, z: f32, height: f32, color: Vec3) -> Instance {
    let size = rect.size().extend(height);
    instance(rect.center().extend(z), size, 0.0, color, Layer::Ship)
}

impl Scene {
    pub fn add_ship(&mut self, world: &World) {
        let layout = &world.layout;
        self.solid_cubes.push(on_deck(layout.hull, -0.6, 0.6, vec3(0.23, 0.24, 0.27)));
        for block in &layout.blocks {
            let (height, color) = match block.kind {
                BlockKind::Wall => (WALL_HEIGHT, vec3(0.42, 0.45, 0.5)),
                BlockKind::Window => (0.35, vec3(0.2, 0.75, 0.9)),
                BlockKind::Furniture => (0.6, vec3(0.45, 0.33, 0.2)),
            };
            self.solid_cubes.push(on_deck(block.rect, 0.0, height, color));
        }
        for station in &layout.stations {
            let color =
                if world.pilot.is_some() { vec3(0.2, 0.9, 0.3) } else { vec3(0.9, 0.7, 0.1) };
            let pad = Rect::new(station.pos - 0.35, station.pos + 0.35);
            self.solid_cubes.push(on_deck(pad, 0.0, 0.04, color));
        }
    }

    pub fn add_outside(&mut self, world: &World) {
        let ship = &world.ship;
        for tower in megastructure::towers_near(world.seed, ship.pos, VIEW_DISTANCE) {
            let base = ship.to_local(tower.top - Vec3::Z * tower.size.z);
            let color = vec3(0.30, 0.33, 0.40).lerp(vec3(0.50, 0.38, 0.30), tower.shade);
            let mut add = |pos, size, color| {
                self.solid_cubes.push(instance(pos, size, -ship.heading, color, Layer::Outside));
            };
            add(base, tower.size, color);
            // A lit block on the roof gives a sense of scale and speed.
            let roof = base + Vec3::Z * tower.size.z;
            add(roof, tower.size * vec3(0.3, 0.3, 0.0) + Vec3::Z * 3.0, vec3(1.6, 1.1, 0.5));
        }
    }

    /// `hurt` is 0..1 and flashes the body white.
    pub fn add_entity(&mut self, entity: &Entity, is_local: bool, hurt: f32) {
        let layer = if is_local { Layer::Always } else { Layer::Creature };
        let color = match entity.kind {
            EntityKind::Crew(_) => vec3(0.25, 0.5, 0.95),
            EntityKind::Npc(_) => vec3(0.85, 0.06, 0.05),
        };
        let color = color.lerp(Vec3::splat(1.5), hurt);
        let width = entity.radius * 2.0;
        let at = |forward: f32, side: f32, z: f32| {
            let offset = Vec2::from_angle(entity.facing).rotate(Vec2::new(forward, side));
            (entity.pos + offset).extend(z)
        };

        if !entity.alive() {
            let size = vec3(width * 1.3, width * 1.3, 0.15);
            self.cylinders.push(instance(at(0.0, 0.0, 0.0), size, 0.0, color * 0.35, layer));
            return;
        }

        let size = vec3(width, width, 1.1);
        self.cylinders.push(instance(at(0.0, 0.0, 0.0), size, entity.facing, color, layer));
        let nose = vec3(0.2, 0.25, 0.2);
        let nose_pos = at(entity.radius, 0.0, 0.75);
        self.cubes.push(instance(nose_pos, nose, entity.facing, color * 0.5, layer));

        if let EntityKind::Crew(crew) = &entity.kind
            && let Some(item) = crew.held()
        {
            let (size, color) = held_item(item);
            let pos = at(entity.radius + size.x * 0.3, -0.25, EYE_HEIGHT - size.z * 0.5);
            self.cubes.push(instance(pos, size, entity.facing, color, layer));
        }

        let health = entity.health / entity.max_health;
        if health < 1.0 {
            let bar = |fill: f32, z: f32, color| {
                let left_aligned = Vec2::from_angle(CAMERA_YAW) * (fill - 1.0) * 0.5;
                let pos = (entity.pos + left_aligned).extend(z);
                instance(pos, vec3(fill, 0.16, 0.02), CAMERA_YAW, color, layer)
            };
            self.cubes.push(bar(1.0, 1.6, Vec3::splat(0.05)));
            self.cubes.push(bar(health, 1.63, vec3(0.2, 0.9, 0.2)));
        }
    }

    pub fn add_tracer(&mut self, from: Vec2, to: Vec2, strength: f32) {
        let mid = ((from + to) * 0.5).extend(EYE_HEIGHT);
        let size = vec3(from.distance(to), 0.05 * strength, 0.05);
        let yaw = (to - from).to_angle();
        self.cubes.push(instance(mid, size, yaw, vec3(2.0, 1.6, 0.5), Layer::Creature));
    }
}

pub fn held_item(item: Item) -> (Vec3, Vec3) {
    match item {
        Item::Wrench => (vec3(0.45, 0.1, 0.1), vec3(0.6, 0.6, 0.65)),
        Item::Gun => (vec3(0.6, 0.12, 0.15), vec3(0.08, 0.08, 0.1)),
        Item::Scanner => (vec3(0.25, 0.25, 0.1), vec3(0.1, 0.7, 0.5)),
        Item::Medkit => (vec3(0.25, 0.35, 0.2), vec3(0.9, 0.9, 0.9)),
        Item::Flare => (vec3(0.35, 0.08, 0.08), vec3(1.0, 0.35, 0.1)),
    }
}

/// How far the view is turned: up on screen is halfway between the bow and
/// starboard, so the bow points to the upper left.
pub const CAMERA_YAW: f32 = -FRAC_PI_4;
/// Narrow, so the view is nearly parallel but the megastructure keeps some depth.
const CAMERA_FOV: f32 = 0.35;

/// Looks at a point on the deck from an isometric-style angle.
pub struct Camera {
    pub eye: Vec3,
    pub view_proj: Mat4,
}

impl Camera {
    /// `half_height` is how many metres fit between the centre and the top of the screen.
    /// `elevation` is the angle above the horizon: true isometric is about 35 degrees.
    pub fn new(focus: Vec2, half_height: f32, elevation: f32, aspect: f32) -> Self {
        let focus = focus.extend(EYE_HEIGHT);
        let distance = half_height / (CAMERA_FOV * 0.5).tan();
        let up_screen = Vec2::from_angle(CAMERA_YAW).rotate(Vec2::Y);
        let (sin, cos) = elevation.sin_cos();
        let eye = focus + (-up_screen * cos).extend(sin) * distance;
        let view = glam::camera::rh::view::look_at_mat4(eye, focus, (up_screen * sin).extend(cos));
        let proj = glam::camera::rh::proj::directx::perspective(
            CAMERA_FOV,
            aspect,
            distance * 0.2,
            distance + 1500.0,
        );
        Self { eye, view_proj: proj * view }
    }

    /// Where a screen position (-1..1, y up) hits the horizontal plane at `z`.
    pub fn pick(&self, ndc: Vec2, z: f32) -> Vec2 {
        let far = self.view_proj.inverse().project_point3(ndc.extend(0.5));
        let t = (z - self.eye.z) / (far.z - self.eye.z);
        self.eye.lerp(far, t).truncate()
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::*;
    use glam::vec2;

    #[test]
    fn pick_inverts_projection() {
        // Straight down is the case where a careless up vector breaks.
        for elevation in [0.6, FRAC_PI_2] {
            let camera = Camera::new(vec2(3.0, -2.0), 8.0, elevation, 1.6);
            let point = vec2(3.0, 1.0);
            let ndc = camera.view_proj.project_point3(point.extend(EYE_HEIGHT));
            assert!(camera.pick(ndc.truncate(), EYE_HEIGHT).distance(point) < 1e-2);
            assert!(ndc.x < 0.0 && ndc.y > 0.0, "the bow points up and left");
        }
    }
}
