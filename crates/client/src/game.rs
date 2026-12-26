//! Plays the game through a server, which may be in this program, and prepares each picture of it.

use std::{collections::BTreeMap, f32::consts::PI, f32::consts::TAU, sync::Arc};

use engine::net::{Client, Server, Status, memory_pair};
use glam::{Vec2, Vec3, vec2};
use sim::{
    Biome, DT, Entity, Event, Frame, Join, Layout, NavPoint, Place, PlayerInput, Rect, StationKind,
    World,
};

use crate::{
    hud::{Settings, Unseen},
    input::Input,
    scene::{
        CAMERA_YAW, CEILING_LIGHT_HEIGHT, Camera, EYE_HEIGHT, LAMP_COLOR, Light, MAX_FRAMES,
        MAX_LIGHTS, PersonLook, Scene, Viewer,
    },
    vision::{self, DeckLight, LightMaps},
};

pub const SEED: u64 = 2002;
/// Longest stretch of time simulated in one frame, so a stall can't snowball.
const MAX_CATCH_UP: f32 = 0.25;
const TRACER_TIME: f32 = 0.12;
const HURT_TIME: f32 = 0.15;
/// Corrections from the server that are bigger than this are not smoothed out, in metres.
const MAX_CORRECTION: f32 = 3.0;

/// Everything the renderer needs for one frame.
pub struct Picture {
    pub camera: Camera,
    pub eye: Vec3,
    pub facing: Vec2,
    pub visibility: Vec<f32>,
    pub scene: Scene,
    /// See `vision::LightMaps`.
    pub light_maps: Arc<[f32]>,
    pub see_all: bool,
    pub biome: Biome,
    pub unseen: Unseen,
    pub all_around: bool,
    /// 0..1
    pub background_light: f32,
    /// What the player stands on, but at height 0. Everything is drawn relative to it.
    pub base: Frame,
    /// Relative to `base`. The first one is `base` itself. See `Scene::within`.
    pub frames: Vec<Frame>,
    /// Outline of the closest ship, and where it is relative to `base`.
    pub hull: Rect,
    pub hull_place: Frame,
    /// Seconds since the world began.
    pub time: f32,
}

struct Tracer {
    on: Entity,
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

/// When the server says that things are elsewhere than predicted, they slide there instead of
/// jumping. These are the distances left to go.
#[derive(Default)]
struct Corrections {
    places: BTreeMap<Entity, Vec2>,
    frames: BTreeMap<Entity, (Vec3, f32)>,
}

impl Corrections {
    /// `before` and `after` are the same moment, as predicted without and with news.
    fn add(&mut self, before: &World, after: &World) {
        for (entity, (old, new)) in (&before.entities.places, &after.entities.places).join() {
            let error = old.pos - new.pos;
            if (old.on, old.deck) == (new.on, new.deck) && error != Vec2::ZERO {
                *self.places.entry(entity).or_default() += error;
            }
        }
        for (entity, (old, new)) in (&before.entities.frames, &after.entities.frames).join() {
            if old != new {
                let (pos, heading) = self.frames.entry(entity).or_default();
                *pos += old.pos - new.pos;
                *heading += old.heading - new.heading;
            }
        }
    }

    fn fade(&mut self, dt: f32) {
        let left = (-dt * 10.0).exp();
        self.places.retain(|_, error| {
            *error *= left;
            (0.001..MAX_CORRECTION).contains(&error.length())
        });
        self.frames.retain(|_, (pos, heading)| {
            *pos *= left;
            *heading *= left;
            pos.length() < MAX_CORRECTION && (pos.length() > 0.001 || heading.abs() > 1e-4)
        });
    }

    fn apply(&self, world: &mut World) {
        for (entity, error) in &self.places {
            if let Some(place) = world.entities.places.get_mut(*entity) {
                place.pos += *error;
            }
        }
        for (entity, (pos, heading)) in &self.frames {
            if let Some(frame) = world.entities.frames.get_mut(*entity) {
                frame.pos += *pos;
                frame.heading += *heading;
            }
        }
    }
}

pub struct Game {
    client: Client<World>,
    /// When playing alone. It only runs along with the client. Also what to restart with.
    alone: Option<(Server<World>, World)>,
    /// Another server that hasn't let us in yet.
    joining: Option<Client<World>>,
    unsimulated: f32,
    elevation: f32,
    /// What the player stood on last time, and how it was turned.
    stood_on: Option<(Entity, f32)>,
    /// How far the camera still has to turn after stepping onto something that faces elsewhere.
    turning: f32,
    /// Look here instead of at the player. Only for testing.
    pub focus: Option<Vec2>,
    zoom: Zoom,
    shake: f32,
    light_maps: LightMaps,
    tracers: Vec<Tracer>,
    hurt: BTreeMap<Entity, f32>,
    corrections: Corrections,
}

impl Game {
    pub fn new() -> Self {
        Self::alone(World::demo(SEED))
    }

    /// Without other players.
    pub fn alone(world: World) -> Self {
        let mut server = Server::new(world.clone());
        let (ours, theirs) = memory_pair();
        server.add_local(theirs);
        let mut client = Client::new(ours);
        server.tick();
        client.receive();
        let mut game = Self::with(client).expect("our own server lets us in");
        game.alone = Some((server, world));
        game
    }

    /// The client must have been let in.
    fn with(client: Client<World>) -> Option<Self> {
        client.now()?.player(client.me()?)?;
        Some(Self {
            client,
            alone: None,
            joining: None,
            unsimulated: 0.0,
            elevation: 0.0, // set every frame
            stood_on: None,
            turning: 0.0,
            focus: None,
            zoom: Zoom { target: 7.5, current: 7.5 },
            shake: 0.0,
            light_maps: LightMaps::default(),
            tracers: Vec::new(),
            hurt: BTreeMap::new(),
            corrections: Corrections::default(),
        })
    }

    /// Moves to another server as soon as it lets us in.
    pub fn join(&mut self, client: Client<World>) {
        self.joining = Some(client);
    }

    fn try_joining(&mut self) {
        let Some(mut client) = self.joining.take() else { return };
        client.receive();
        if *client.status() != Status::Playing {
            self.joining = Some(client);
        } else if let Some(game) = Self::with(client) {
            let focus = self.focus;
            *self = Self { focus, ..game };
        }
    }

    /// Waits for the server. Only for the command line.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn wait_until_joined(&mut self) -> Result<(), String> {
        for _ in 0..500 {
            self.try_joining();
            match self.joining.as_ref().map(Client::status) {
                None => return Ok(()),
                Some(Status::Lost(reason)) => return Err(reason.clone()),
                Some(_) => std::thread::sleep(std::time::Duration::from_millis(10)),
            }
        }
        Err("the server did not answer".into())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn is_alone(&self) -> bool {
        self.alone.is_some()
    }

    /// May the player cheat?
    pub fn is_trusted(&self) -> bool {
        self.client.is_trusted()
    }

    /// Something the player should know about the connection.
    pub fn message(&self) -> Option<String> {
        match self.joining.as_ref().unwrap_or(&self.client).status() {
            Status::Joining => Some("Joining the server...".into()),
            Status::Lost(reason) => Some(reason.clone()),
            Status::Playing => None,
        }
    }

    pub fn world(&self) -> &World {
        self.client.now().expect("the client was let in")
    }

    pub fn me(&self) -> Entity {
        let player = self.client.me().expect("the client was let in");
        self.world().player(player).expect("local player exists")
    }

    pub fn frame(
        &mut self,
        input: &mut Input,
        screen: Vec2,
        settings: &mut Settings,
        dt: f32,
    ) -> Picture {
        self.try_joining();
        if input.take_reset()
            && let Some((_, start)) = &self.alone
        {
            *self = Self { joining: self.joining.take(), ..Self::alone(start.clone()) };
        }
        if !self.is_trusted() {
            settings.debug = false;
            settings.biome = self.world().biome;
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
        self.turning *= (-dt * 4.0).exp();
        self.corrections.fade(dt);
        self.zoom.update(input.take_scroll(), if settings.debug { 120.0 } else { 19.0 }, dt);

        self.receive();
        let aim = input.aim.unwrap_or_else(|| {
            let view = self.interpolated();
            let eye = self.eye(&view, &self.base(&view));
            self.aim(eye, input.cursor, screen)
        });
        self.unsimulated += dt;
        while self.unsimulated >= DT {
            self.unsimulated -= DT;
            self.tick(input, settings, aim);
        }

        self.follow_turn();
        let mut view = self.interpolated();
        let me = self.me();
        view.entities.bodies[me].facing = aim; // don't make the mouse wait for a tick
        self.picture(&view, screen, settings, aim)
    }

    /// Runs one tick.
    fn tick(&mut self, input: &mut Input, settings: &Settings, aim: f32) {
        // Walking follows the screen; at the helm the keys are thrust and turn.
        let using = self.world().station_used_by(self.me());
        let movement = match using {
            Some((_, StationKind::Helm)) => input.movement(),
            _ => Vec2::from_angle(CAMERA_YAW + self.turning).rotate(input.movement()),
        };
        let biome = self.world().biome;
        let events = self.client.send(PlayerInput {
            movement,
            aim,
            fire: input.take_fire(),
            interact: input.take_interact(),
            slot: input.take_slot(),
            noclip: settings.debug,
            biome: (settings.biome != biome).then_some(settings.biome),
        });
        self.show(events);
        if let Some((server, _)) = &mut self.alone {
            server.tick();
        }
    }

    fn receive(&mut self) {
        // Alone, everything was predicted perfectly.
        let before = self.alone.is_none().then(|| self.world().clone());
        let events = self.client.receive();
        if let Some(before) = before {
            let after = self.client.now().expect("the client was let in");
            self.corrections.add(&before, after);
        }
        self.show(events);
    }

    fn show(&mut self, events: Vec<Event>) {
        let here = self.my_place().on;
        for event in events {
            match event {
                // Only felt by those standing on that ship.
                Event::Impact { ship, severity, .. } if ship == here => {
                    self.shake = self.shake.max(0.1 + 0.5 * severity);
                }
                Event::Impact { .. } => {}
                Event::Shot { on, deck, from, to, hit, .. } => {
                    let Some(structure) = self.world().entities.structures.get(on) else {
                        continue;
                    };
                    let z = structure.nav.height(NavPoint { deck, pos: from }) + EYE_HEIGHT;
                    // Start the visible streak at the barrel rather than inside the shooter.
                    let from = from + (to - from).clamp_length_max(0.9);
                    self.tracers.push(Tracer { on, deck, from, to, z, time_left: TRACER_TIME });
                    if let Some(target) = hit {
                        self.hurt.insert(target, HURT_TIME);
                    }
                }
            }
        }
    }

    fn my_place(&self) -> Place {
        self.world().entities.places[self.me()]
    }

    /// Keeps the view steady when stepping onto something that faces another way, and then turns
    /// it slowly.
    fn follow_turn(&mut self) {
        let on = self.my_place().on;
        let heading = self.world().entities.frames[on].heading;
        if let Some((before, old_heading)) = self.stood_on
            && before != on
        {
            let change = self.turning + old_heading - heading;
            self.turning = (change + PI).rem_euclid(TAU) - PI;
        }
        self.stood_on = Some((on, heading));
    }

    fn picture(&mut self, view: &World, screen: Vec2, settings: &Settings, aim: f32) -> Picture {
        let me = self.me();
        let entities = &view.entities;
        let place = entities.places[me];
        let base = self.base(view);
        let eye = self.eye(view, &base);
        let floor_z = eye.z - EYE_HEIGHT;

        // The closest things to stand on. Others are not drawn.
        let mut structures: Vec<(Entity, Frame)> = (&entities.frames, &entities.structures)
            .join()
            .map(|(on, (frame, _))| (on, frame.seen_from(&base)))
            .collect();
        structures.sort_by(|a, b| {
            let distance = |(on, frame): &(Entity, Frame)| {
                if *on == place.on { -1.0 } else { frame.pos.distance(eye) }
            };
            distance(a).total_cmp(&distance(b))
        });
        structures.truncate(MAX_FRAMES - 1);
        let frames = [Frame::default()].into_iter().chain(structures.iter().map(|(_, f)| *f));
        let frames: Vec<Frame> = frames.collect();
        let number = |on: Entity| structures.iter().position(|(e, _)| *e == on).map(|i| i + 1);

        let mut scene = Scene::default();
        for (i, (on, frame)) in structures.iter().enumerate() {
            let layout = &entities.structures[*on].layout;
            let viewer = viewer(layout, *on, frame, place, floor_z);
            scene.within(i + 1, |scene| match entities.ships.has(*on) {
                true => scene.add_ship(view, *on, viewer),
                false => scene.add_platform(layout),
            });
        }
        scene.add_outside(view, &base, self.camera(eye, screen).eye);
        scene.add_columns(view, &base);
        scene.pick_lamps(eye);
        scene.add_debris(view, &base);

        for (person, (_, there)) in (&entities.bodies, &entities.places).join() {
            let Some(frame) = number(there.on) else { continue };
            // Other decks are out of sight, but the stairs between are not. Neither is what is
            // going on below, outside.
            let stairs = entities.structures[there.on].layout.stairs_at(there.deck, there.pos);
            let on_shared_stairs = there.on == place.on
                && stairs.is_some_and(|s| (s.upper_deck..=s.upper_deck + 1).contains(&place.deck));
            let below = view.floor_z(*there) < floor_z;
            let visible = below && (settings.debug || !entities.ships.has(there.on));
            if !view.same_level(place, *there) && !on_shared_stairs && !visible {
                continue;
            }
            let look = PersonLook {
                floor_z: entities.structures[there.on].nav.height(there.point()),
                is_local: person == me,
                hurt: self.hurt.get(&person).map_or(0.0, |t| t / HURT_TIME),
                camera_yaw: CAMERA_YAW + self.turning - frames[frame].heading,
            };
            scene.within(frame, |scene| scene.add_person(view, person, look));
        }
        let time = (view.tick as f32 - 1.0) * DT + self.unsimulated;
        if settings.debug && entities.ships.has(place.on) {
            scene.add_material_samples(time);
        }
        if settings.show_nav {
            let nav = &entities.structures[place.on].nav;
            scene.within(1, |scene| scene.add_nav(nav, place.deck));
        }
        for t in &self.tracers {
            if let Some(frame) = number(t.on)
                && view.same_level(place, Place { on: t.on, deck: t.deck, pos: t.from })
            {
                scene.within(frame, |scene| {
                    scene.add_tracer(t.from, t.to, t.z, t.time_left / TRACER_TIME);
                });
            }
        }

        let mut lights = Vec::new();
        for (on, frame) in &structures {
            for (deck, floor) in entities.structures[*on].layout.decks.iter().enumerate() {
                for (index, light) in floor.lights.iter().enumerate() {
                    let height = Layout::deck_z(deck) + CEILING_LIGHT_HEIGHT;
                    let pos = frame.to_world(light.extend(height));
                    let light = Light { pos, range: 8.5, color: LAMP_COLOR, turn: frame.heading };
                    lights.push((DeckLight { on: *on, deck, index }, light));
                }
            }
        }
        if lights.len() > MAX_LIGHTS {
            lights.sort_by(|(_, a), (_, b)| a.pos.distance(eye).total_cmp(&b.pos.distance(eye)));
            lights.truncate(MAX_LIGHTS);
        }
        let (names, lights): (Vec<_>, Vec<_>) = lights.into_iter().unzip();
        scene.ceiling_lights = lights;

        let ship = structures.iter().find(|(on, _)| entities.ships.has(*on));
        // Nowhere, without a ship.
        let nothing = (Rect::new(Vec2::ZERO, Vec2::ZERO), Frame::at(Vec3::splat(1e5)));
        let (hull, hull_place) =
            ship.map_or(nothing, |(on, frame)| (entities.structures[*on].layout.hull, *frame));

        Picture {
            camera: self.camera(eye + self.shake_offset(), screen),
            base,
            frames,
            hull,
            hull_place,
            time,
            eye,
            facing: Vec2::from_angle(aim),
            visibility: vision::visibility_map(&view.level(place, &base), eye.truncate()),
            light_maps: self.light_maps.get(view, names),
            see_all: settings.debug,
            biome: view.biome,
            unseen: settings.unseen,
            all_around: settings.all_around,
            background_light: settings.background_light / 100.0,
            scene,
        }
    }

    /// The world between the last two ticks, so motion is smooth at any frame rate.
    fn interpolated(&self) -> World {
        let alpha = self.unsimulated / DT;
        let mut view = self.world().clone();
        let previous = self.client.before().expect("the client was let in");
        let (old, new) = (&previous.entities, &mut view.entities);
        for (_, (place, before)) in (&mut new.places, &old.places).join() {
            if place.on == before.on {
                place.pos = before.pos.lerp(place.pos, alpha);
            } else if let (Some(from), Some(to)) =
                (old.frames.get(before.on), old.frames.get(place.on))
            {
                // They stepped over: where were they, seen from what they are on now?
                let start = to.to_local(from.to_world(before.pos.extend(0.0))).truncate();
                place.pos = start.lerp(place.pos, alpha);
            }
        }
        for (_, (body, before)) in (&mut new.bodies, &old.bodies).join() {
            let turn = (body.facing - before.facing + PI).rem_euclid(TAU) - PI;
            body.facing = before.facing + turn * alpha;
        }
        for (_, (debris, before)) in (&mut new.debris, &old.debris).join() {
            // A big jump is it being moved to the other side of the field.
            if before.pos.distance(debris.pos) < 10.0 {
                debris.pos = before.pos.lerp(debris.pos, alpha);
                debris.rotation = before.rotation.slerp(debris.rotation, alpha);
            }
        }
        for (_, (frame, before)) in (&mut new.frames, &old.frames).join() {
            frame.pos = before.pos.lerp(frame.pos, alpha);
            frame.heading = before.heading + (frame.heading - before.heading) * alpha;
        }
        for (_, (door, before)) in (&mut new.doors, &old.doors).join() {
            door.open = before.open + (door.open - before.open) * alpha;
        }
        self.corrections.apply(&mut view);
        view
    }

    fn shake_offset(&self) -> Vec3 {
        let time = self.world().tick as f32;
        Vec3::new((time * 1.9).sin(), (time * 2.3).cos(), 0.0) * self.shake
    }

    /// See `Picture::base`.
    fn base(&self, world: &World) -> Frame {
        let frame = world.entities.frames[world.entities.places[self.me()].on];
        Frame { pos: frame.pos.with_z(0.0), ..frame }
    }

    /// The local player's eyes, relative to `base`.
    fn eye(&self, world: &World, base: &Frame) -> Vec3 {
        let feet = world.position(world.entities.places[self.me()]);
        base.to_local(feet) + Vec3::Z * EYE_HEIGHT
    }

    fn camera(&self, focus: Vec3, screen: Vec2) -> Camera {
        let focus = self.focus.map_or(focus, |at| at.extend(focus.z));
        let yaw = CAMERA_YAW + self.turning;
        Camera::new(focus, self.zoom.current, self.elevation, yaw, screen.x / screen.y)
    }

    fn aim(&self, eye: Vec3, cursor: Vec2, screen: Vec2) -> f32 {
        let ndc = (cursor / screen * 2.0 - 1.0) * vec2(1.0, -1.0);
        let offset = self.camera(eye, screen).pick(ndc, eye.z) - eye.truncate();
        if offset.length() < 0.05 {
            return self.world().entities.bodies[self.me()].facing;
        }
        offset.to_angle()
    }
}

/// How the player at `place` looks at something with decks. `floor_z` is the height of their floor
/// in the world.
fn viewer(layout: &Layout, on: Entity, frame: &Frame, place: Place, floor_z: f32) -> Viewer {
    let floor_z = floor_z - frame.pos.z;
    let off = |deck: &usize| (Layout::deck_z(*deck) - floor_z).abs();
    let closest = (0..layout.decks.len()).min_by(|a, b| off(a).total_cmp(&off(b)));
    let deck = if on == place.on { place.deck } else { closest.unwrap_or(0) };
    Viewer { deck, floor_z }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn impact(ship: Entity) -> Vec<Event> {
        vec![Event::Impact { ship, pos: Vec2::ZERO, severity: 1.0 }]
    }

    #[test]
    fn only_people_aboard_feel_the_ship_shake() {
        let mut world = World::demo(1);
        let ship = world.spawn.on;
        let other = world.add_ship(Layout::demo(), Frame::at(Vec3::X * -60.0));
        let platform = world.surfaces().next().unwrap();
        let mut aboard = Game::alone(world.clone());
        aboard.show(impact(other));
        assert_eq!(aboard.shake, 0.0, "another ship was hit");
        aboard.show(impact(ship));
        assert!(aboard.shake > 0.0);

        world.spawn = Place { on: platform, deck: 0, pos: Vec2::ZERO };
        let mut outside = Game::alone(world);
        outside.show(impact(ship));
        assert_eq!(outside.shake, 0.0);
    }

    #[test]
    fn the_view_stays_steady_when_stepping_onto_something_turned() {
        let mut game = Game::new();
        let on = game.my_place().on;
        game.stood_on = Some((Entity(9999), 1.0));
        let heading = game.world().entities.frames[on].heading;
        game.follow_turn();
        assert!((heading + game.turning - 1.0).abs() < 1e-5);
    }
}
