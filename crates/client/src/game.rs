//! Runs the simulation at a fixed rate and prepares each frame to be drawn.

use std::{collections::BTreeMap, sync::Arc};

use glam::{Vec2, Vec3, vec2};
use sim::{Biome, DT, EntityId, Event, NavPoint, PlayerId, PlayerInput, Rect, StationKind, World};

use crate::{
    hud::{Settings, Unseen},
    input::Input,
    scene::{CAMERA_YAW, Camera, EYE_HEIGHT, Scene, Viewer},
    vision,
};

/// This client's player. A server would hand this out.
const ME: PlayerId = PlayerId(0);
const SEED: u64 = 2002;
/// Longest stretch of time simulated in one frame, so a stall can't snowball.
const MAX_CATCH_UP: f32 = 0.25;
const TRACER_TIME: f32 = 0.12;
const HURT_TIME: f32 = 0.15;

/// Everything the renderer needs for one frame.
pub struct Frame {
    pub camera: Camera,
    pub eye: Vec3,
    pub facing: Vec2,
    pub visibility: Vec<f32>,
    pub scene: Scene,
    /// See `vision::light_maps`.
    pub light_maps: Arc<[f32]>,
    pub see_all: bool,
    pub biome: Biome,
    pub unseen: Unseen,
    pub all_around: bool,
    /// 0..1
    pub background_light: f32,
    pub hull: Rect,
    /// Where the ship is in the megastructure.
    pub ship_pos: Vec2,
    pub heading: f32,
    /// Seconds since the world began.
    pub time: f32,
}

struct Tracer {
    deck: usize,
    from: Vec2,
    to: Vec2,
    z: f32,
    time_left: f32,
}

/// Smoothed zoom, in metres from the centre to the top of the screen.
struct Zoom {
    target: f32,
    current: f32,
}

impl Zoom {
    fn update(&mut self, scroll: f32, max: f32, dt: f32) {
        self.target = (self.target * (-scroll * 0.12).exp()).clamp(3.0, max);
        self.current += (self.target - self.current) * (1.0 - (-dt * 9.0).exp());
    }
}

pub struct Game {
    previous: World,
    world: World,
    me: EntityId,
    unsimulated: f32,
    elevation: f32,
    /// Look here instead of at the player. Only for testing.
    pub focus: Option<Vec2>,
    zoom: Zoom,
    shake: f32,
    /// Made once, as walls can't change yet.
    light_maps: Arc<[f32]>,
    tracers: Vec<Tracer>,
    hurt: BTreeMap<EntityId, f32>,
}

impl Game {
    pub fn new() -> Self {
        let mut world = World::demo(SEED);
        let me = world.add_player(ME);
        let light_maps = vision::light_maps(&world.layout).into();
        Self {
            previous: world.clone(),
            world,
            me,
            unsimulated: 0.0,
            elevation: 0.0, // set every frame
            focus: None,
            zoom: Zoom { target: 7.5, current: 7.5 },
            shake: 0.0,
            light_maps,
            tracers: Vec::new(),
            hurt: BTreeMap::new(),
        }
    }

    pub fn frame(
        &mut self,
        input: &mut Input,
        screen: Vec2,
        settings: &Settings,
        dt: f32,
    ) -> Frame {
        if input.take_reset() {
            *self = Self::new();
        }
        self.elevation = settings.camera_angle.to_radians();
        let dt = dt.min(MAX_CATCH_UP);
        self.tracers.retain_mut(|t| {
            t.time_left -= dt;
            t.time_left > 0.0
        });
        self.hurt.retain(|_, time_left| {
            *time_left -= dt;
            *time_left > 0.0
        });

        self.shake *= (-dt * 6.0).exp();
        self.zoom.update(input.take_scroll(), if settings.debug { 120.0 } else { 19.0 }, dt);

        let aim = input
            .aim
            .unwrap_or_else(|| self.aim(self.eye(&self.interpolated()), input.cursor, screen));

        self.unsimulated += dt;
        while self.unsimulated >= DT {
            self.unsimulated -= DT;
            // Walking follows the screen; at the helm the keys are thrust and turn.
            let movement = match self.world.station_used_by(self.me) == Some(StationKind::Helm) {
                true => input.movement(),
                false => Vec2::from_angle(CAMERA_YAW).rotate(input.movement()),
            };
            self.tick(PlayerInput {
                movement,
                aim,
                fire: input.take_fire(),
                interact: input.take_interact(),
                slot: input.take_slot(),
                noclip: settings.debug,
                biome: (settings.biome != self.world.biome).then_some(settings.biome),
            });
        }

        let mut view = self.interpolated();
        let me = view.entities.get_mut(&self.me).expect("local player exists");
        me.facing = aim; // don't make the mouse wait for a tick
        let eye = self.eye(&view);
        let deck = view.entities[&self.me].deck;
        let viewer = Viewer { deck, floor_z: eye.z - EYE_HEIGHT };

        let mut scene = Scene::default();
        scene.add_ship(&view, viewer);
        scene.add_outside(&view, self.camera(eye, screen).eye);
        scene.add_columns(&view);
        scene.pick_lamps(eye);
        scene.add_debris(&view);
        for (id, entity) in &view.entities {
            // Other decks are out of sight, but the stairs between are not.
            let on_shared_stairs = view
                .layout
                .stairs_at(entity.deck, entity.pos)
                .is_some_and(|s| deck == s.upper_deck || deck == s.upper_deck + 1);
            let inspected = settings.debug && entity.deck > deck;
            if entity.deck != deck && !on_shared_stairs && !inspected {
                continue;
            }
            let floor_z = view.nav.height(entity.place());
            let hurt = self.hurt.get(id).map_or(0.0, |t| t / HURT_TIME);
            scene.add_entity(entity, floor_z, *id == self.me, hurt);
        }
        let time = self.previous.tick as f32 * DT + self.unsimulated;
        if settings.debug {
            scene.add_material_samples(time);
        }
        if settings.show_nav {
            scene.add_nav(&view.nav, deck);
        }
        for t in self.tracers.iter().filter(|t| t.deck == deck) {
            scene.add_tracer(t.from, t.to, t.z, t.time_left / TRACER_TIME);
        }

        Frame {
            camera: self.camera(eye + self.shake_offset(), screen),
            hull: view.layout.hull,
            ship_pos: view.ship.pos.truncate(),
            heading: view.ship.heading,
            time,
            eye,
            facing: Vec2::from_angle(aim),
            visibility: vision::visibility_map(&view.layout.decks[deck], eye.truncate()),
            light_maps: self.light_maps.clone(),
            see_all: settings.debug,
            biome: view.biome,
            unseen: settings.unseen,
            all_around: settings.all_around,
            background_light: settings.background_light / 100.0,
            scene,
        }
    }

    /// Moves the local player without walking there. Only for testing.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn place_player(&mut self, deck: usize, pos: Option<Vec2>) -> Result<(), String> {
        let layout = &self.world.layout;
        let me = self.world.entities.get_mut(&self.me).expect("local player exists");
        let pos = pos.unwrap_or(me.pos);
        if deck >= layout.decks.len() {
            return Err(format!("there are only {} decks, counted from 0", layout.decks.len()));
        }
        if !layout.hull.contains(pos) {
            return Err(format!("{pos} is outside the hull"));
        }
        me.deck = deck;
        me.pos = self.world.nav.nearest(NavPoint { deck, pos }).pos;
        self.previous = self.world.clone();
        Ok(())
    }

    /// Moves the ship without flying there. Only for testing.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn place_ship(&mut self, pos: Vec2) {
        self.world.ship.pos = pos.extend(0.0);
        self.previous = self.world.clone();
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn me(&self) -> EntityId {
        self.me
    }

    fn tick(&mut self, input: PlayerInput) {
        self.previous = self.world.clone();
        for event in self.world.step(&BTreeMap::from([(ME, input)])) {
            match event {
                Event::Impact { severity, .. } => {
                    self.shake = self.shake.max(0.1 + 0.5 * severity);
                }
                Event::Shot { deck, from, to, hit } => {
                    let z = self.world.nav.height(NavPoint { deck, pos: from }) + EYE_HEIGHT;
                    // Start the visible streak at the barrel rather than inside the shooter.
                    let from = from + (to - from).clamp_length_max(0.9);
                    self.tracers.push(Tracer { deck, from, to, z, time_left: TRACER_TIME });
                    if let Some(id) = hit {
                        self.hurt.insert(id, HURT_TIME);
                    }
                }
            }
        }
    }

    /// The world between the last two ticks, so motion is smooth at any frame rate.
    fn interpolated(&self) -> World {
        let alpha = self.unsimulated / DT;
        let mut view = self.world.clone();
        for (id, entity) in &mut view.entities {
            if let Some(before) = self.previous.entities.get(id) {
                entity.pos = before.pos.lerp(entity.pos, alpha);
            }
        }
        for (debris, before) in view.debris.iter_mut().zip(&self.previous.debris) {
            // A big jump is it being moved to the other side of the field.
            if before.pos.distance(debris.pos) < 10.0 {
                debris.pos = before.pos.lerp(debris.pos, alpha);
                debris.rotation = before.rotation.slerp(debris.rotation, alpha);
            }
        }
        let before = &self.previous.ship;
        view.ship.pos = before.pos.lerp(view.ship.pos, alpha);
        view.ship.heading = before.heading + (view.ship.heading - before.heading) * alpha;
        view
    }

    fn shake_offset(&self) -> Vec3 {
        let time = self.world.tick as f32;
        Vec3::new((time * 1.9).sin(), (time * 2.3).cos(), 0.0) * self.shake
    }

    /// The local player's eyes, in ship-local space.
    fn eye(&self, world: &World) -> Vec3 {
        let me = &world.entities[&self.me];
        me.pos.extend(world.nav.height(me.place()) + EYE_HEIGHT)
    }

    fn camera(&self, focus: Vec3, screen: Vec2) -> Camera {
        let focus = self.focus.map_or(focus, |at| at.extend(focus.z));
        Camera::new(focus, self.zoom.current, self.elevation, screen.x / screen.y)
    }

    fn aim(&self, eye: Vec3, cursor: Vec2, screen: Vec2) -> f32 {
        let ndc = (cursor / screen * 2.0 - 1.0) * vec2(1.0, -1.0);
        let offset = self.camera(eye, screen).pick(ndc, eye.z) - eye.truncate();
        if offset.length() < 0.05 {
            return self.world.entities[&self.me].facing;
        }
        offset.to_angle()
    }
}
