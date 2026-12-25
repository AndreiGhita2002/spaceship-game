//! Runs the simulation at a fixed rate and prepares each frame to be drawn.

use std::collections::BTreeMap;

use glam::{Vec2, vec2};
use sim::{DT, EntityId, Event, PlayerId, PlayerInput, World};

use crate::{
    input::Input,
    scene::{CAMERA_YAW, Camera, EYE_HEIGHT, Scene},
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
    pub eye: Vec2,
    pub facing: Vec2,
    /// 0..1, how much of the outside shows regardless of sight.
    pub reveal: f32,
    pub visibility: Vec<f32>,
    pub scene: Scene,
}

struct Tracer {
    from: Vec2,
    to: Vec2,
    time_left: f32,
}

/// Smoothed zoom (in metres from centre to screen edge), with separate zoom levels for walking and piloting.
struct Zoom {
    walking: f32,
    piloting: f32,
    current: f32,
}

impl Zoom {
    fn update(&mut self, scroll: f32, piloting: bool, dt: f32) {
        let (target, min, max) = match piloting {
            true => (&mut self.piloting, 16.0, 95.0),
            false => (&mut self.walking, 3.0, 19.0),
        };
        *target = (*target * (-scroll * 0.12).exp()).clamp(min, max);
        self.current += (*target - self.current) * (1.0 - (-dt * 9.0).exp());
    }
}

pub struct Game {
    previous: World,
    world: World,
    me: EntityId,
    unsimulated: f32,
    elevation: f32,
    zoom: Zoom,
    reveal: f32,
    tracers: Vec<Tracer>,
    hurt: BTreeMap<EntityId, f32>,
}

impl Game {
    pub fn new() -> Self {
        let mut world = World::demo(SEED);
        let me = world.add_player(ME);
        Self {
            previous: world.clone(),
            world,
            me,
            unsimulated: 0.0,
            elevation: 0.0, // set every frame
            zoom: Zoom { walking: 7.5, piloting: 45.0, current: 7.5 },
            reveal: 0.0,
            tracers: Vec::new(),
            hurt: BTreeMap::new(),
        }
    }

    pub fn frame(&mut self, input: &mut Input, screen: Vec2, elevation: f32, dt: f32) -> Frame {
        if input.take_reset() {
            *self = Self::new();
        }
        self.elevation = elevation;
        let dt = dt.min(MAX_CATCH_UP);
        self.tracers.retain_mut(|t| {
            t.time_left -= dt;
            t.time_left > 0.0
        });
        self.hurt.retain(|_, time_left| {
            *time_left -= dt;
            *time_left > 0.0
        });

        let piloting = self.world.pilot == Some(self.me);
        self.zoom.update(input.take_scroll(), piloting, dt);
        self.reveal += (f32::from(u8::from(piloting)) - self.reveal) * (1.0 - (-dt * 6.0).exp());

        let my_pos = self.interpolated().entities[&self.me].pos;
        let aim = self.aim(my_pos, input.cursor, screen);

        self.unsimulated += dt;
        while self.unsimulated >= DT {
            self.unsimulated -= DT;
            // Walking follows the screen; at the helm the keys are thrust and turn.
            let movement = match self.world.pilot == Some(self.me) {
                true => input.movement(),
                false => Vec2::from_angle(CAMERA_YAW).rotate(input.movement()),
            };
            self.tick(PlayerInput {
                movement,
                aim,
                fire: input.take_fire(),
                interact: input.take_interact(),
                slot: input.take_slot(),
            });
        }

        let mut view = self.interpolated();
        let me = view.entities.get_mut(&self.me).expect("local player exists");
        me.facing = aim; // don't make the mouse wait for a tick
        let eye = me.pos;

        let mut scene = Scene::default();
        scene.add_ship(&view);
        scene.add_outside(&view);
        for (id, entity) in &view.entities {
            let hurt = self.hurt.get(id).map_or(0.0, |t| t / HURT_TIME);
            scene.add_entity(entity, *id == self.me, hurt);
        }
        for t in &self.tracers {
            scene.add_tracer(t.from, t.to, t.time_left / TRACER_TIME);
        }

        Frame {
            camera: self.camera(eye, screen),
            eye,
            facing: Vec2::from_angle(aim),
            reveal: self.reveal,
            visibility: vision::visibility_map(&view.layout, eye),
            scene,
        }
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
                Event::Shot { from, to, hit } => {
                    // Start the visible streak at the barrel rather than inside the shooter.
                    let from = from + (to - from).clamp_length_max(0.9);
                    self.tracers.push(Tracer { from, to, time_left: TRACER_TIME });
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
        let before = &self.previous.ship;
        view.ship.pos = before.pos.lerp(view.ship.pos, alpha);
        view.ship.heading = before.heading + (view.ship.heading - before.heading) * alpha;
        view
    }

    fn camera(&self, focus: Vec2, screen: Vec2) -> Camera {
        Camera::new(focus, self.zoom.current, self.elevation, screen.x / screen.y)
    }

    fn aim(&self, from: Vec2, cursor: Vec2, screen: Vec2) -> f32 {
        let ndc = (cursor / screen * 2.0 - 1.0) * vec2(1.0, -1.0);
        let offset = self.camera(from, screen).pick(ndc, EYE_HEIGHT) - from;
        if offset.length() < 0.05 {
            return self.world.entities[&self.me].facing;
        }
        offset.to_angle()
    }
}
