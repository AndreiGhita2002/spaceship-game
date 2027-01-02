//! Shows the ship as it is in the game, with the renderer of the game.

use std::sync::Arc;

use eframe::{
    egui::{
        Color32, Event, MouseWheelUnit, PointerButton, Rect, Response, TextureId, Ui,
        mutex::RwLock, pos2,
    },
    egui_wgpu, wgpu,
};
use glam::{Vec2, vec2};
use render::{
    decor::{Decorator, Detail, Shown},
    look::Look,
    picture::{Picture, Unseen, clock, room_lights},
    renderer::Renderer,
    scene::{CAMERA_YAW, Camera, EYE_HEIGHT, Layer, Scene, Viewer},
    street_surfaces::StreetSurfaces,
    vision::{LightMaps, RAYS, Vision},
};
use sim::{DECK_HEIGHT, Entity, Frame, Layout, RoofShape, TICK_RATE, World};

use crate::roof_handles::Lens;

/// Smooth on egui, and without the conversion of sRGB, like the window of the game.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// The angle of the game above the horizon.
const ELEVATION: f32 = 50.0;
/// What it looks at, when it is closed.
const ABOVE_ROOF: f32 = DECK_HEIGHT + EYE_HEIGHT;
/// Above everything that can be on a roof.
const HIGHEST: f32 = 15.0;
/// Radians for each point that the mouse moves.
const TURNING: f32 = 0.006;

/// What egui draws with.
#[derive(Clone)]
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub egui: Arc<RwLock<egui_wgpu::Renderer>>,
}

impl Gpu {
    pub fn of(state: &egui_wgpu::RenderState) -> Self {
        let egui_wgpu::RenderState { device, queue, renderer, .. } = state;
        Self { device: device.clone(), queue: queue.clone(), egui: renderer.clone() }
    }
}

/// How someone looks at the ship.
struct Eye {
    /// In the middle of the picture.
    focus: Vec2,
    /// Metres from there to the top.
    half_height: f32,
    elevation: f32,
    yaw: f32,
}

impl Eye {
    fn on(layout: &Layout, aspect: f32) -> Self {
        let size = layout.hull.size();
        // It is seen from a corner.
        let across = (size.x + size.y) * 0.5_f32.sqrt();
        Self {
            focus: layout.hull.center(),
            half_height: (across * 0.52).max(across * 0.6 / aspect),
            elevation: ELEVATION.to_radians(),
            yaw: CAMERA_YAW,
        }
    }

    /// Drags of the left or middle button move it, and those of the right one turn it. The wheel zooms, as
    /// pinching does.
    fn control(&mut self, ui: &Ui, response: &Response) {
        let drag = response.drag_delta();
        let metre = response.rect.height() / (2.0 * self.half_height);
        if response.dragged_by(PointerButton::Secondary) {
            self.yaw -= drag.x * TURNING;
            self.elevation = (self.elevation + drag.y * TURNING).clamp(0.3, 1.55);
        } else {
            self.pan(vec2(drag.x, drag.y) / metre);
        }
        if !response.hovered() {
            return;
        }
        let (events, pinch) = ui.input(|i| (i.events.clone(), i.zoom_delta()));
        let mut zoom = pinch;
        for event in events {
            let Event::MouseWheel { unit, delta, modifiers, .. } = event else { continue };
            match unit {
                MouseWheelUnit::Point if modifiers.command => {}
                MouseWheelUnit::Point => self.pan(vec2(delta.x, delta.y) / metre),
                _ => zoom = 1.15_f32.powf(delta.y),
            }
        }
        self.half_height = (self.half_height / zoom).clamp(2.0, 2000.0);
    }

    /// The floor follows the mouse. `by` is in metres on the screen, with y down.
    fn pan(&mut self, by: Vec2) {
        let on_floor = vec2(-by.x, by.y / self.elevation.sin());
        self.focus += Vec2::from_angle(self.yaw).rotate(on_floor);
    }
}

struct Canvas {
    renderer: Renderer,
    /// The picture, which egui shows.
    texture: wgpu::Texture,
    id: TextureId,
}

/// The ship in a world of its own, where nothing happens.
struct Stage {
    world: World,
    ship: Entity,
}

#[derive(Default)]
pub struct ShipView {
    gpu: Option<Gpu>,
    canvas: Option<Canvas>,
    stage: Option<Stage>,
    eye: Option<Eye>,
    /// Shows it closed, as from outside.
    pub roof: bool,
    /// Without shadows and dark corners.
    pub full_bright: bool,
    decorator: Decorator,
    light_maps: LightMaps,
}

impl ShipView {
    #[cfg(test)]
    pub fn is_connected(&self) -> bool {
        self.gpu.is_some()
    }

    /// Without one it can't show anything.
    pub fn connect(&mut self, gpu: Gpu) {
        self.canvas = None;
        self.gpu = Some(gpu);
    }

    /// Looks at the whole ship again.
    pub fn fit(&mut self) {
        self.eye = None;
    }

    /// How the roof is seen.
    pub fn lens(&mut self, ship: &Layout, rect: Rect) -> Lens {
        let eye = self.eye.get_or_insert_with(|| Eye::on(ship, rect.aspect_ratio()));
        let focus = eye.focus.extend(ABOVE_ROOF);
        let camera =
            Camera::new(focus, eye.half_height, eye.elevation, eye.yaw, rect.aspect_ratio());
        let frame = self
            .stage
            .as_ref()
            .map(|stage| stage.world.entities.frames[stage.ship].seen_from(&Frame::default()));
        Lens { camera, rect, frame: frame.unwrap_or_default() }
    }

    /// `deck` is the highest one that isn't hidden. While something is `held`, the mouse doesn't move the view.
    pub fn show(&mut self, ui: &Ui, response: &Response, ship: &Layout, deck: usize, held: bool) {
        let rect = response.rect;
        let mut known = self.stage.as_ref().map(|stage| {
            let layout = &stage.world.entities.structures[stage.ship].layout;
            layout == ship
        });
        if known == Some(false)
            && let Some(Stage { world, ship: on }) = &mut self.stage
        {
            // Quickly, for while someone pulls on it.
            let old = &world.entities.structures[*on];
            let new = old.with_roof(ship.roof.clone());
            if new.layout == *ship {
                world.entities.structures.insert(*on, new);
                known = Some(true);
            }
        }
        if known != Some(true) {
            let world = World::with_ship(1, ship.clone());
            self.stage = Some(Stage { ship: world.spawn.on, world });
        }
        let eye = self.eye.get_or_insert_with(|| Eye::on(ship, rect.aspect_ratio()));
        if !held {
            eye.control(ui, response);
        }

        let (scale, time, most) =
            ui.input(|i| (i.pixels_per_point, i.time, i.max_texture_side as f32));
        let size = [rect.width(), rect.height()].map(|side| (side * scale).clamp(1.0, most) as u32);
        let picture = self.picture(size, deck, time);
        let Some((picture, id)) = picture.zip(self.canvas(size)) else {
            let text = "This needs a graphics card that the editor can't reach";
            let font = eframe::egui::FontId::proportional(14.0);
            let center = eframe::egui::Align2::CENTER_CENTER;
            ui.painter().text(rect.center(), center, text, font, Color32::WHITE);
            return;
        };
        if let Some(canvas) = &mut self.canvas {
            let view = canvas.texture.create_view(&Default::default());
            canvas.renderer.render(&view, &picture);
        }
        let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter().image(id, rect, all, Color32::WHITE);
        // Lights flicker, and dust drifts.
        ui.ctx().request_repaint();
    }

    /// Makes the texture, or another one after the window has changed.
    fn canvas(&mut self, size: [u32; 2]) -> Option<TextureId> {
        let Gpu { device, queue, egui } = self.gpu.as_ref()?;
        let known = self.canvas.as_ref().map(|c| [c.texture.width(), c.texture.height()]);
        if known != Some(size) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("ship"),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            let (mut egui, filter) = (egui.write(), wgpu::FilterMode::Nearest);
            if let Some(canvas) = &mut self.canvas {
                egui.update_egui_texture_from_wgpu_texture(device, &view, filter, canvas.id);
                canvas.renderer.resize(size);
                canvas.texture = texture;
            } else {
                let id = egui.register_native_texture(device, &view, filter);
                let renderer = Renderer::new(device.clone(), queue.clone(), FORMAT, size);
                self.canvas = Some(Canvas { renderer, texture, id });
            }
        }
        self.canvas.as_ref().map(|canvas| canvas.id)
    }

    /// Like `Game::picture`, for someone who sees everything and isn't there.
    fn picture(&mut self, size: [u32; 2], deck: usize, time: f64) -> Option<Picture> {
        let (Stage { world, ship }, eye) = (self.stage.as_mut()?, self.eye.as_ref()?);
        let ticks = time * f64::from(TICK_RATE);
        world.tick = ticks as u64;
        let (world, ship) = (&*world, *ship);
        let structure = &world.entities.structures[ship];
        let layout = &structure.layout;
        let deck = if self.roof { 0 } else { deck.min(layout.decks.len().saturating_sub(1)) };
        let floor_z = Layout::deck_z(deck);
        let base = Frame::default();
        let place = world.entities.frames[ship].seen_from(&base);

        let up = if self.roof { ABOVE_ROOF } else { EYE_HEIGHT };
        let focus = eye.focus.extend(floor_z + up);
        let aspect = size[0] as f32 / size[1] as f32;
        let camera = Camera::new(focus, eye.half_height, eye.elevation, eye.yaw, aspect);
        let viewer = Viewer { deck, floor_z, eye: focus, camera: camera.eye, yaw: eye.yaw };

        let hull = self.roof.then_some(Layer::Outside);
        let mut scene = Scene::default();
        scene.within(1, |scene| match hull {
            Some(layer) => scene.add_hull(world, ship, layer),
            None => scene.add_ship(world, ship, viewer),
        });
        let shown = Shown { on: ship, frame: 1, viewer, structure, hull };
        scene.decorations = self.decorator.get(world, &[shown], Detail::default());
        scene.add_outside(world, &base, camera.eye);
        scene.pick_lamps(focus);
        let (lights, light_maps) = room_lights(
            world,
            &[(ship, place)],
            focus,
            &mut self.light_maps,
            &StreetSurfaces::default(),
        );
        scene.ceiling_lights = lights;
        Some(Picture {
            camera,
            // What is higher than that is left out where it would cover the ship, which must not be the roof.
            eye: if self.roof { focus.with_z(HIGHEST) } else { focus },
            facing: Vec2::Y,
            visibility: vec![1e4; RAYS],
            scene,
            light_maps,
            see_all: true,
            biome: world.biome,
            unseen: Unseen::default(),
            cos_half_view: Vision::AllAround.cos_half(0.0),
            look: Look::default().shown(),
            danger: 0.0,
            render_scale: 1.0,
            // Its lamps are all inside.
            background_light: if self.roof { 1.2 } else { 0.1 },
            full_bright: self.full_bright,
            base,
            frames: vec![Frame::default(), place],
            hull: layout.hull,
            hull_place: place,
            hull_top: structure.roof.as_ref().map_or(DECK_HEIGHT, RoofShape::average),
            time: clock(world.tick, ticks.fract() as f32),
        })
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::*;

    #[test]
    fn the_floor_follows_the_mouse() {
        let layout = Layout::demo();
        let mut eye = Eye::on(&layout, 1.5);
        let place = |eye: &Eye| {
            let focus = eye.focus.extend(0.0);
            let camera = Camera::new(focus, eye.half_height, eye.elevation, eye.yaw, 1.5);
            camera.view_proj.project_point3(Vec3::ZERO).truncate() * eye.half_height
        };
        for yaw in [CAMERA_YAW, 0.4, 3.0] {
            eye.yaw = yaw;
            let before = place(&eye);
            eye.pan(vec2(0.1, 0.05));
            let moved = place(&eye) - before;
            assert!((moved - vec2(0.1 / 1.5, -0.05)).length() < 0.01, "{moved}");
        }
    }

    #[test]
    fn it_shows_the_deck_that_is_open_or_the_roof() {
        let ship = sim::Floorplan::demo().build(1).unwrap();
        let world = World::with_ship(1, ship.clone());
        let stage = Some(Stage { ship: world.spawn.on, world });
        let eye = Some(Eye::on(&ship, 1.5));
        let mut view = ShipView { stage, eye, ..Default::default() };
        let mut heights = |deck: usize, roof: bool| {
            view.roof = roof;
            let picture = view.picture([300, 200], deck, 10.0).unwrap();
            assert!(!picture.scene.ceiling_lights.is_empty());
            let walls = picture.scene.walls.iter().chain(&picture.scene.material_walls);
            walls.filter(|wall| wall.opacity > 0.0).map(|wall| wall.pos[2]).fold(-1e9, f32::max)
        };
        let (upper, lower, closed) = (heights(0, false), heights(1, false), heights(1, true));
        assert!(lower < upper, "the deck above is hidden");
        assert!(closed > upper, "the roof is higher than walls usually look");
    }
}
