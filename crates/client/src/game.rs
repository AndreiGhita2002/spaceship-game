//! Plays the game through a server, which may be in this program, and prepares each picture of it.

use std::{
    collections::BTreeMap,
    f32::consts::{FRAC_PI_2, PI, TAU},
    sync::Arc,
};

use engine::net::{Client, OTHER_VERSION, Server, Status, memory_pair};
use glam::{Vec2, Vec3, vec2};
use sim::{
    Cover, DECK_HEIGHT, DT, Entity, Event, Frame, Item, Join, Layout, Line, Noise, NoiseKind,
    Place, PlayerInput, Rect, Rng, RoofShape, Sight, StationKind, Target, World,
};

use crate::{
    ambience::{self, Ambient},
    bodies::{self, Look, Motions},
    decor::{Decorator, Shown},
    displays::{Hanging, PanelId},
    effects::{self, Effects},
    heard::{Heard, Voice},
    held::Held,
    hud::Settings,
    input::Input,
    keybinds::Action,
    orbit::Orbit,
    passages::{self, DoorsInSight, PassageLook, Uncovered},
    picture::{Picture, clock, room_lights},
    ropes,
    scene::{Camera, EYE_HEIGHT, Instance, Layer, Light, MAX_FRAMES, MAX_LIGHTS, Scene, Viewer},
    sighting::{Sighting, Watcher},
    sounds::{Playing, Sound},
    street_surfaces::StreetSurfaces,
    vision::{self, LIGHT_HEIGHT, LightMaps},
};

pub const SEED: u64 = 2002;
/// Longest stretch of time simulated in one frame, so a stall can't snowball.
const MAX_CATCH_UP: f32 = 0.25;
/// How loud the player's own steps are, compared to those of others.
const OWN_STEPS: f32 = 0.1;
const HURT_TIME: f32 = 0.15;
/// Corrections from the server that are bigger than this are not smoothed out, in metres.
const MAX_CORRECTION: f32 = 3.0;

/// Those who fall into the abyss can't be seen anymore this far down, in metres.
const DARK: f32 = 25.0;
/// Seconds until the picture has changed after going somewhere dangerous, or back.
const DANGER_TIME: f32 = 1.5;
/// Where the lamps of climbers are: away from the hull, and above their feet, in metres.
const LAMP: Vec2 = vec2(0.9, 1.9);
/// The range and power of those on roofs, where there is more to light up.
const ROOF_LAMP: (f32, f32) = (-15.0, 1.3);
/// Seconds for the roof of a ship to appear after leaving it, or to disappear.
const ROOF_TIME: f32 = 0.35;

/// Seconds for people on other floors to appear or disappear.
const APPEAR_TIME: f32 = 0.15;

/// Seconds until the tall walls of the void are there, or gone.
const WALLS_TIME: f32 = 0.8;

/// 1 for everyone who isn't in a street. Docks are in the void.
fn void_walls(world: &World, who: Entity) -> f32 {
    let Some(place) = world.entities.places.get(who) else { return 1.0 };
    let burrow = world.entities.structures[place.on].layout.burrow.as_ref();
    let in_street = burrow.is_some_and(|burrow| {
        !burrow.platforms.iter().any(|dock| dock.contains(place.pos))
            && burrow.floors.iter().any(|floor| floor.contains(place.pos))
    });
    f32::from(!in_street)
}

/// How dangerous it is where someone is, 0 or 1. For now only ships are safe.
fn danger(world: &World, who: Entity) -> f32 {
    let on = world.entities.places[who].on;
    let aboard = world.entities.ships.has(on) && world.open_deck(who).is_some();
    if aboard { 0.0 } else { 1.0 }
}

/// The circle that shots go to, in pixels on the screen.
#[derive(Clone, Copy, Debug)]
pub struct Crosshair {
    pub at: Vec2,
    pub radius: f32,
    /// Where the player points. The circle is around it, unless the gun wobbles.
    pub cursor: Vec2,
    /// There is someone in the middle of it.
    pub on_target: bool,
    /// How far reloading is, 0..1.
    pub reloading: Option<f32>,
    pub empty: bool,
}

/// Where the player aims.
struct Aiming {
    facing: f32,
    slope: f32,
    /// Only with a mouse.
    sight: Option<Sight>,
    crosshair: Option<Crosshair>,
    /// With a wrench in hand.
    repairing: Option<Target>,
    /// The display that the mouse points at.
    panel: Option<PanelId>,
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
    /// They were on the roof, and got onto the wall with keys that still mean walking. Those do nothing until they are let go.
    off_roof: (bool, bool),
    orbit: Orbit,
    /// The way to the hull that the camera faces, for those who climb or fell off, as an angle.
    wall: Option<f32>,
    /// 0 where the player is safe, 1 elsewhere, and in between for a moment after a change.
    danger: f32,
    /// 0..1, how much of the tall walls of the void is there: none for those in streets, as they would be all around.
    void_walls: f32,
    /// Look here instead of at the player. Only for testing.
    pub focus: Option<Vec2>,
    /// How far the camera is above the floor after falling, and which floor that was: what it
    /// belongs to, and its height in the world.
    fallen: (f32, Option<(Entity, f32)>),
    zoom: Zoom,
    shake: f32,
    light_maps: LightMaps,
    /// How much of those on other floors is shown, 0..1.
    appeared: BTreeMap<Entity, f32>,
    decorator: Decorator,
    /// How much of the roof of each ship is there, 0..1.
    roofs: BTreeMap<Entity, f32>,
    doors_in_sight: DoorsInSight,
    street_surfaces: StreetSurfaces,
    effects: Effects,
    heard: Heard,
    held: Held,
    noises: Vec<Playing>,
    /// Shots push the view back a bit.
    recoil: Vec2,
    crosshair: Option<Crosshair>,
    repairing: Option<Target>,
    /// The display on a wall that the mouse points at.
    pointed: Option<PanelId>,
    /// All that the player sees, and where on the screen the middle of their upper edge is.
    panels: Vec<(PanelId, Vec2)>,
    rng: Rng,
    hurt: BTreeMap<Entity, f32>,
    motions: Motions,
    corrections: Corrections,
    /// Only in Maintenance Access.
    passages: Option<PassageLook>,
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
        let world = client.now()?;
        let danger = danger(world, world.player(client.me()?)?);
        let void_walls = void_walls(world, world.player(client.me()?)?);
        Some(Self {
            client,
            alone: None,
            joining: None,
            unsimulated: 0.0,
            elevation: 0.0, // set every frame
            stood_on: None,
            off_roof: (false, false),
            orbit: Orbit::default(),
            wall: None,
            danger,
            void_walls,
            focus: None,
            fallen: (0.0, None),
            zoom: Zoom { target: 7.5, current: 7.5 },
            shake: 0.0,
            light_maps: LightMaps::default(),
            appeared: BTreeMap::new(),
            decorator: Decorator::default(),
            roofs: BTreeMap::new(),
            doors_in_sight: DoorsInSight::default(),
            street_surfaces: StreetSurfaces::default(),
            effects: Effects::default(),
            heard: Heard::default(),
            held: Held::default(),
            noises: Vec::new(),
            recoil: Vec2::ZERO,
            crosshair: None,
            repairing: None,
            pointed: None,
            panels: Vec::new(),
            rng: Rng(3),
            hurt: BTreeMap::new(),
            motions: Motions::default(),
            corrections: Corrections::default(),
            passages: None,
        })
    }

    /// Moves to another server as soon as it lets us in.
    pub fn join(&mut self, client: Client<World>) {
        self.joining = Some(client);
    }

    fn try_joining(&mut self) {
        let Some(mut client) = self.joining.take() else { return };
        let waiting = *client.status() == Status::Joining;
        client.receive();
        if waiting && *client.status() == Status::Lost(OTHER_VERSION.into()) {
            crate::other_version();
        }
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
        if std::mem::take(&mut settings.restart)
            && let Some((_, start)) = &self.alone
        {
            *self = Self { joining: self.joining.take(), ..Self::alone(start.clone()) };
        }
        if !self.is_trusted() {
            settings.debug = false;
            settings.show_senses = false;
            settings.biome = self.world().biome;
        }
        let dt = dt.min(MAX_CATCH_UP);
        self.effects.update(dt);
        self.heard.update(dt);
        self.held.update(dt);
        self.recoil *= (-dt * 14.0).exp();
        self.hurt.retain(|_, time_left| {
            *time_left -= dt;
            *time_left > 0.0
        });
        self.shake *= (-dt * 6.0).exp();
        // Whoever falls off still sees the wall, to get hold of it again. And on the roof and outer stairs, the view doesn't
        // turn, so that the same key leads further away from the rim.
        let falling = self.world().entities.bodies[self.me()].is_lost();
        let on_roof = self.world().is_outside_ship(self.me());
        self.wall = self.wall_ahead().or(self.wall.filter(|_| falling || on_roof));
        let mut turning = input.take_turning(screen.y);
        // At the helm the same keys turn the ship.
        let steers =
            matches!(self.world().station_used_by(self.me()), Some((_, StationKind::Helm)));
        turning.by += self.orbit.spin(if steers { 0.0 } else { input.camera() }, dt);
        self.orbit.update(turning, self.wall, !on_roof || falling, dt);
        self.elevation = {
            let [usual, low] = [settings.camera_angle, settings.climb_angle].map(f32::to_radians);
            self.orbit.elevation(usual, low)
        };
        self.corrections.fade(dt);
        self.zoom.update(input.take_scroll(), if settings.debug { 120.0 } else { 19.0 }, dt);

        self.receive();
        let aiming = self.aim(self.interpolated(), input, screen);
        self.crosshair = aiming.crosshair;
        self.repairing = aiming.repairing;
        self.pointed = aiming.panel;
        if input.take(Action::Look)
            && let Some(panel) = aiming.panel
        {
            // The same again closes it.
            settings.panel = (settings.panel != Some(panel)).then_some(panel);
        }
        // It is only a closer look, so it needs to be in sight.
        settings.panel = settings.panel.filter(|panel| self.sees(self.world(), *panel));
        self.unsimulated += dt;
        while self.unsimulated >= DT {
            self.unsimulated -= DT;
            self.tick(input, settings, &aiming);
        }

        self.follow_turn();
        self.follow_fall();
        let change = void_walls(self.world(), self.me()) - self.void_walls;
        self.void_walls += change.clamp(-dt / WALLS_TIME, dt / WALLS_TIME);
        let change = danger(self.world(), self.me()) - self.danger;
        self.danger += change.clamp(-dt / DANGER_TIME, dt / DANGER_TIME);
        let mut view = self.interpolated();
        let me = self.me();
        if view.in_control(me) && !view.is_climbing(me) {
            view.entities.bodies[me].facing = aiming.facing; // don't make the mouse wait for a tick
        }
        self.panels = self.panels_in_sight(&view, screen);
        self.picture(&view, screen, settings, aiming.facing, dt)
    }

    /// Runs one tick.
    fn tick(&mut self, input: &mut Input, settings: &mut Settings, aiming: &Aiming) {
        // Walking follows the screen, and piloting the ship.
        let using = self.world().station_used_by(self.me());
        let movement = match using {
            Some((_, StationKind::Helm)) => input.piloting(),
            _ => Vec2::from_angle(self.orbit.yaw()).rotate(input.walking()),
        };
        let biome = self.world().biome;
        let climb = self.along_wall(input.walking());
        let events = self.client.send(PlayerInput {
            movement,
            turn: input.turning(),
            climb,
            aim: aiming.facing,
            slope: aiming.slope,
            sight: aiming.sight,
            fire: input.take_held(Action::Shoot),
            interact: input.take(Action::Interact),
            jump: input.take(Action::Jump),
            crouch: input.take_held(Action::Crouch),
            reload: input.take(Action::Reload),
            tie: input.take(Action::TieIn),
            slot: input.take_slot(),
            noclip: settings.debug,
            biome: (settings.biome != biome).then_some(settings.biome),
            knock: settings.knock.take(),
            wreck: settings.wreck.take(),
            blind: settings.blind.take(),
            new_ship: settings.new_ship.take(),
            respawn: std::mem::take(&mut settings.respawn),
            toggle_part: settings.toggle_part.take().and_then(|part| part.try_into().ok()),
        });
        input.forget_presses();
        self.show(events);
        self.notice_steps();
        self.notice_streets();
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
            if let Some(noise) = self.world().noise_of(&event) {
                self.notice(noise);
            }
            match event {
                // Only felt by those standing on that ship.
                Event::Impact { ship, severity, .. } if ship == here => {
                    self.shake = self.shake.max(0.1 + 0.5 * severity);
                }
                Event::Impact { .. } => {}
                Event::Shot { shooter, gun, on, deck, from, dir } => {
                    let push = gun.gun().map_or(0.0, |gun| gun.kick);
                    let hand = holder(shooter, gun);
                    if hand.is_some() && self.world().entities.bodies.has(shooter) {
                        let pose = self.world().pose(shooter, 0.0);
                        self.held.shoot(shooter, pose.hold, from, dir, pose.floor, push);
                    }
                    self.effects.shot(hand, (on, deck), from, dir, gun);
                    if shooter == self.me() {
                        self.recoil -= dir.truncate() * (0.05 + push * 0.4);
                        self.shake = self.shake.max(push * 0.12);
                    }
                }
                Event::Hit { shooter, gun, on, deck, from, to, hit } => {
                    let Some(structure) = self.world().entities.structures.get(on) else {
                        continue;
                    };
                    let place = Place { on, deck, pos: to.truncate() };
                    let floor = structure.nav.height(place.point());
                    self.effects.hit(holder(shooter, gun), place, from, to, hit.is_some(), floor);
                    if let Some((target, _)) = hit {
                        self.hurt.insert(target, HURT_TIME);
                    }
                    let me = self.me();
                    if hit.is_some_and(|(target, _)| target == me) {
                        self.shake = self.shake.max(0.25);
                    } else if shooter != me {
                        self.hear_passing(on, from, to);
                    }
                }
                Event::Repair { person, on, deck, at, done } => {
                    self.held.swing(person);
                    let floor = at.z - 0.7;
                    self.effects.debris((on, deck), at, 0.0, floor);
                    if done {
                        self.hear(Sound::Loaded, 0.8, 1.0, on, at);
                    }
                }
                Event::Broke { on, deck, at, .. } => {
                    self.effects.debris((on, deck), at, 1.0, Layout::deck_z(deck));
                    let away = (self.world().entities.frames.get(on)).map(|frame| {
                        frame.to_world(at).distance(self.world().position(self.my_place()))
                    });
                    let shake = 0.25 / (1.0 + away.unwrap_or(f32::MAX) / 5.0);
                    self.shake = self.shake.max(shake);
                }
                Event::Gun { .. } | Event::Landed { .. } | Event::Door { .. } => {}
            }
        }
    }

    /// `at` is relative to the frame of `on`.
    fn hear(&mut self, sound: Sound, volume: f32, speed: f32, on: Entity, at: Vec3) {
        let speed = speed * self.rng.range(0.94, 1.06);
        self.hear_exactly(sound, volume, speed, on, at);
    }

    fn hear_exactly(&mut self, sound: Sound, volume: f32, speed: f32, on: Entity, at: Vec3) {
        let frames = &self.world().entities.frames;
        let Some(frame) = frames.get(on) else { return };
        let me = self.my_place();
        let away = frames[me.on].to_local(frame.to_world(at)) - me.pos.extend(at.z);
        let height = frame.to_world(at).z - self.world().floor_z(me);
        // Floors are thick.
        let muffled = if (-0.5..2.4).contains(&height) { 1.0 } else { 0.35 };
        let volume = volume * muffled / (1.0 + (away.length() / 7.0).powi(2));
        let right = Vec2::from_angle(self.orbit.yaw());
        let pan = (away.truncate().dot(right) / 9.0).clamp(-0.8, 0.8);
        if volume > 0.002 {
            self.noises.push(Playing { sound, volume, pan, speed });
        }
    }

    /// Plays a noise, and shows it if the player hears it by the same rules as enemies do. It is only drawn
    /// where they can't see.
    fn notice(&mut self, noise: Noise) {
        let (world, me) = (self.world(), self.me());
        let left = world.hears(me, noise.at, noise.height, noise.reach, &mut None);
        let mine = noise.by == Some(me);
        let mut voice = Voice::of(noise.kind);
        let step = matches!(noise.kind, NoiseKind::Step | NoiseKind::Landing);
        if step {
            // Slower ones are quieter, and those too far away would only be confusing.
            voice.volume *= if left.is_some() { noise.reach / world.running_noise() } else { 0.0 };
            voice.volume *= if mine { OWN_STEPS } else { 1.0 };
        }
        let at = noise.at.pos.extend(noise.height);
        // Players know what they do themselves, but not where their bullets hit.
        let far = matches!(noise.kind, NoiseKind::Impact { .. } | NoiseKind::Breaking);
        if let Some(left) = left.filter(|_| !mine || far) {
            let place = self.my_place();
            let sighting = Watcher::new(world, me).point(noise.at.on, at);
            let up = match sighting.is_seen() {
                true => 0.0,
                false => world.floor_z(place) - world.floor_z(noise.at),
            };
            let height = noise.height + up + 0.05;
            self.heard.add(noise, (left / noise.reach).min(1.0), sighting, height);
        }
        self.hear(voice.sound, voice.volume, voice.speed, noise.at.on, at);
    }

    fn notice_steps(&mut self) {
        let world = self.world();
        let steps: Vec<Noise> = world.steps(world.tick.saturating_sub(1)).collect();
        steps.into_iter().for_each(|noise| self.notice(noise));
    }

    fn notice_streets(&mut self) {
        let (world, place) = (self.world(), self.my_place());
        let Some(structure) = world.entities.structures.get(place.on) else { return };
        let lights = self.street_surfaces.lights(structure);
        if lights.is_empty() {
            return;
        }
        let found = ambience::starting(world, self.me(), lights, &self.decorator.shown());
        for Ambient { sound, volume, at } in found {
            // The next hum has to fit to the last one.
            let varies = if sound == Sound::Hum { 0.0 } else { 0.12 };
            let speed = 1.0 + self.rng.range(-varies, varies);
            self.hear_exactly(sound, volume, speed, place.on, at);
        }
    }

    /// Bullets of others that nearly hit the player.
    fn hear_passing(&mut self, on: Entity, from: Vec3, to: Vec3) {
        let world = self.world();
        let place = self.my_place();
        let frames = &world.entities.frames;
        let ear = world.position(place) + Vec3::Z * 1.5;
        let Some(ear) = frames.get(on).map(|frame| frame.to_local(ear)) else { return };
        let (dir, length) = (to - from).normalize_and_length();
        let along = (ear - from).dot(dir);
        let closest = from + dir * along.clamp(0.0, length);
        // Not what starts beside them.
        if along > 1.5 && closest.distance(ear) < 1.8 {
            self.hear(Sound::Whip, 0.8, 1.0, on, closest);
        }
    }

    /// What started to sound since the last time.
    pub fn take_noises(&mut self) -> Vec<Playing> {
        std::mem::take(&mut self.noises)
    }

    /// For the HUD.
    pub fn crosshair(&self) -> Option<Crosshair> {
        self.crosshair
    }

    /// What the player could repair now.
    pub fn repairing(&self) -> Option<Target> {
        self.repairing
    }

    fn my_place(&self) -> Place {
        self.world().entities.places[self.me()]
    }

    /// The way to the hull that the player holds on to or hangs beside, as an angle.
    fn wall_ahead(&self) -> Option<f32> {
        Some((-self.world().wall_beside(self.me())?).to_angle())
    }

    /// Climbing for what the player presses. As the screen shows it, also when they look at the wall from behind.
    fn along_wall(&mut self, keys: Vec2) -> Vec2 {
        let (me, (was_on_roof, held)) = (self.me(), self.off_roof);
        let climbs = self.world().is_climbing(me) && !self.world().is_on_roof(me);
        let held = climbs && keys != Vec2::ZERO && (was_on_roof || held);
        self.off_roof = (self.world().is_on_roof(me), held);
        if held {
            return Vec2::ZERO;
        }
        let behind = self.wall_ahead().is_some_and(|wall| {
            Vec2::from_angle(self.orbit.yaw() + FRAC_PI_2).dot(Vec2::from_angle(wall)) < -0.1
        });
        if behind { keys * vec2(-1.0, 1.0) } else { keys }
    }

    /// Keeps the view steady when stepping onto something that faces another way, and then turns
    /// it slowly.
    fn follow_turn(&mut self) {
        let on = self.my_place().on;
        let heading = self.world().entities.frames[on].heading;
        if let Some((before, old_heading)) = self.stood_on
            && before != on
        {
            self.orbit.step_over(old_heading - heading);
        }
        self.stood_on = Some((on, heading));
    }

    /// Keeps the camera from jumping to another floor before the player lands there.
    fn follow_fall(&mut self) {
        let me = self.me();
        let floor = self.world().floor_z(self.my_place());
        let (mut above, before) = self.fallen;
        if let Some((who, old)) = before
            && who == me
            && old - floor > 0.3
        {
            above += old - floor;
        }
        // The last moment before landing is still to be drawn.
        let in_air = |world: &World| world.entities.bodies.get(me).is_some_and(|b| b.in_air());
        if !in_air(self.world()) && !self.client.before().is_some_and(in_air) {
            above = 0.0;
        }
        // Those who let go of a wall fall from where they were.
        let body = &self.world().entities.bodies[me];
        if self.world().wall_beside(me).is_some() {
            above = body.height.max(0.0);
        }
        self.fallen = (above, Some((me, floor)));
    }

    /// How far the camera is above the floor that the player belongs to, or below it, if they fell off.
    fn lift(&self, view: &World) -> f32 {
        // Jumping doesn't move it. And at some point there is nothing more to see.
        let body = &view.entities.bodies[self.me()];
        let beside = view.wall_beside(self.me()).is_some();
        let highest = if beside { f32::MAX } else { self.fallen.0 };
        body.height.min(highest).max(-DARK * 1.2)
    }

    fn picture(
        &mut self,
        view: &World,
        screen: Vec2,
        settings: &Settings,
        aim: f32,
        dt: f32,
    ) -> Picture {
        let me = self.me();
        let entities = &view.entities;
        let place = entities.places[me];
        let base = self.base(view);
        let eye = self.eye(view, &base);
        let floor_z = eye.z - EYE_HEIGHT;

        // The closest things to stand on. Others are not drawn.
        let all = (&entities.frames, &entities.structures).join();
        let mut structures: Vec<(f32, (Entity, Frame))> = all
            .filter_map(|(on, (frame, structure))| {
                let frame = frame.seen_from(&base);
                let distance = structure.distance(frame.to_local(eye).truncate());
                // Nothing is drawn of streets that are far away.
                let near = structure.tunnels.is_none() || distance < passages::NEAR;
                match on == place.on {
                    true => Some((-1.0, (on, frame))),
                    false => near.then_some((distance, (on, frame))),
                }
            })
            .collect();
        structures.sort_by(|(a, _), (b, _)| a.total_cmp(b));
        structures.truncate(MAX_FRAMES - 1);
        let structures: Vec<(Entity, Frame)> = structures.into_iter().map(|(_, it)| it).collect();
        let frames = [Frame::default()].into_iter().chain(structures.iter().map(|(_, f)| *f));
        let frames: Vec<Frame> = frames.collect();

        let mut scene = Scene::default();
        let mut shown = Vec::new();
        for (i, (on, frame)) in structures.iter().enumerate() {
            let layout = &entities.structures[*on].layout;
            // Those who climb outside, stand on the roof or fell off aren't really on a deck.
            let on_deck = *on == place.on && view.open_deck(me).is_some();
            let looks = [eye, self.camera(eye, screen).eye];
            let viewer = viewer(
                layout,
                on_deck.then_some(place.deck),
                frame,
                floor_z,
                looks,
                self.orbit.yaw(),
            );
            let is_ship = entities.ships.has(*on);
            // Debug mode sees everything.
            let closed = is_ship && !on_deck && !settings.debug;
            let goal = f32::from(u8::from(closed));
            // Those that weren't there before are as they should be.
            let roof = self.roofs.entry(*on).or_insert(goal);
            *roof += (goal - *roof).clamp(-dt / ROOF_TIME, dt / ROOF_TIME);
            let roof = *roof;
            let aboard = entities.ships.has(place.on) && view.open_deck(me).is_some();
            let hull = if aboard { Layer::Outside } else { Layer::Hull };
            shown.push(Shown {
                on: *on,
                frame: i + 1,
                viewer,
                structure: &entities.structures[*on],
                hull: (roof == 1.0).then_some(hull),
            });
            if entities.structures[*on].tunnels.is_some() {
                self.street_surfaces.update(&entities.structures[*on]);
                self.doors_in_sight.update(view, *on, viewer, dt);
                scene.uncovered.extend(self.doors_in_sight.uncovered(view, *on, viewer, frame));
            }
            scene.within(i + 1, |scene| {
                if !is_ship {
                    return scene.add_platform(
                        view,
                        *on,
                        viewer,
                        &self.doors_in_sight,
                        &self.street_surfaces,
                    );
                }
                if roof < 1.0 {
                    scene.add_ship(view, *on, viewer);
                }
                if roof > 0.0 {
                    scene.fading(roof, |scene| scene.add_hull(view, *on, hull));
                }
            });
        }
        self.roofs.retain(|on, _| structures.iter().any(|(other, _)| other == on));
        let distance = |door: &Uncovered| door.shape.distance(eye.truncate());
        scene.uncovered.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
        scene.decorations = self.decorator.get(view, &shown, settings.detail);
        scene.add_outside(view, &base, self.camera(eye, screen).eye);
        scene.add_columns(view, &base);
        scene.add_obstacles(view, &base);
        PassageLook::update(&mut self.passages, view);
        if let Some(look) = &self.passages {
            scene.add_void_edges(look, &base, eye, self.void_walls);
            if settings.debug {
                let on_foot = entities.structures[place.on].tunnels.is_some();
                scene.add_passage_plan(look, &base, eye, on_foot);
            }
        }
        scene.pick_lamps(eye);
        scene.add_debris(view, &base);

        let watcher = Watcher::new(view, me);
        let stage = Stage { view, settings, eye, floor_z, structures: &structures, watcher };
        self.add_bodies(&stage, &frames, &mut scene, dt);
        let time = clock(view.tick, self.now());
        if settings.debug && entities.ships.has(place.on) {
            scene.add_material_samples(time, self.orbit.yaw());
        }
        if settings.show_nav {
            let nav = &entities.structures[place.on].nav;
            scene.within(1, |scene| scene.add_nav(nav, place.deck));
        }
        if settings.show_senses {
            let (low, noise) = (view.is_low(me), view.walking_noise(me));
            for (enemy, _, there) in view.enemies() {
                let Some(frame) = stage.number(there.on) else { continue };
                scene.within(frame, |scene| scene.add_senses(view, enemy, low, noise));
            }
            // From where the player hears someone run.
            let white = Vec3::splat(0.8);
            scene.within(1, |scene| scene.add_hearing(view, me, view.running_noise(), white));
        }
        self.add_shots(&stage, &mut scene);
        self.add_repair(&stage, &frames, &mut scene);
        let (lights, light_maps) = self.room_lights(&stage);
        scene.ceiling_lights = lights;

        let ship = structures.iter().find(|(on, _)| entities.ships.has(*on));
        // Nowhere, without a ship.
        let nothing = (Rect::new(Vec2::ZERO, Vec2::ZERO), Frame::at(Vec3::splat(1e5)));
        let (hull, hull_place) =
            ship.map_or(nothing, |(on, frame)| (entities.structures[*on].layout.hull, *frame));
        let roof = ship.and_then(|(on, _)| entities.structures[*on].roof.as_ref());

        let looks_from = base.to_local(entities.frames[place.on].to_world(view.eyes(me)));
        let mut visibility = vision::visibility_map(&view.space(&base), looks_from);
        if let Some(look) = &self.passages {
            look.end_sight(&mut visibility, looks_from, &base);
        }
        // It should ease in and out as slowly as it moves.
        let danger = self.danger * self.danger * (3.0 - 2.0 * self.danger);
        Picture {
            camera: self.camera(eye + self.shake_offset() + self.recoil.extend(0.0), screen),
            base,
            frames,
            hull,
            hull_place,
            hull_top: roof.map_or(DECK_HEIGHT, RoofShape::average),
            time,
            eye,
            facing: Vec2::from_angle(aim),
            visibility,
            light_maps,
            see_all: settings.debug,
            biome: view.biome,
            unseen: settings.unseen,
            // Climbers look at the wall, and still notice what is around them.
            cos_half_view: settings.vision.cos_half(danger * (1.0 - self.orbit.climbing())),
            look: settings.look.shown(),
            danger,
            render_scale: settings.render_scale / 100.0,
            background_light: settings.background_light / 100.0,
            full_bright: false,
            scene,
        }
    }

    /// Bodies, and what came off them.
    fn add_bodies(&mut self, stage: &Stage, frames: &[Frame], scene: &mut Scene, dt: f32) {
        let Stage { view, settings, floor_z, .. } = *stage;
        let (me, entities) = (self.me(), &view.entities);
        self.motions.tidy(view);
        self.appeared.retain(|who, _| entities.anatomies.has(*who));
        let now = self.now();
        for (entity, (plan, there)) in (&entities.anatomies, &entities.places).join() {
            let Some(frame) = stage.number(there.on) else { continue };
            let mut sighting = match entities.bodies.has(entity) {
                true => stage.watcher.body(entity),
                false => {
                    let floor = entities.structures[there.on].nav.height(there.point());
                    stage.watcher.point(there.on, there.pos.extend(floor + 0.15))
                }
            };
            if settings.debug && view.floor_z(*there) < floor_z {
                sighting = Sighting::Level;
            }
            // Those that weren't there before are as they should be.
            let goal = if sighting.is_seen() { 1.0 } else { 0.0 };
            let shown = self.appeared.entry(entity).or_insert(goal);
            *shown += (goal - *shown).clamp(-dt / APPEAR_TIME, dt / APPEAR_TIME);
            let mut shown = *shown;
            match sighting {
                Sighting::Level => shown = 1.0,
                Sighting::Hidden | Sighting::Screens if shown > 0.0 => sighting = Sighting::Clear,
                Sighting::Hidden => continue,
                Sighting::Screens => shown = 1.0,
                Sighting::Clear => {}
            }
            let fade = |instances: &mut [Instance]| {
                instances.iter_mut().for_each(|instance| instance.opacity *= shown);
                sighting.mark(instances);
            };
            let layer = if entity == me { Layer::Always } else { Layer::Creature };
            if !entities.bodies.has(entity) {
                let mut boxes = bodies::piece(view, entity, now, layer);
                fade(&mut boxes);
                scene.within(frame, |scene| scene.add_boxes(boxes));
                continue;
            }
            let hurt = self.hurt.get(&entity).map_or(0.0, |t| t / HURT_TIME);
            let pose = self.motions.pose(view, entity, now, hurt, dt);
            // Only players choose a colour.
            let crew = entities.crews.get(entity).filter(|crew| crew.player.is_some());
            let look = Look::new(crew.map(|crew| crew.suit), layer, view.alive(entity), hurt);
            let life = entities.parts[entity].life(plan);
            let above = pose.at(plan, plan.root().tip).z.max(pose.pivot.z) + 0.5;
            let yaw = self.orbit.yaw() - frames[frame].heading;
            let mut boxes = bodies::person(view, entity, &pose, look, &mut self.held);
            boxes.extend(ropes::boxes(view, entity, view.harness(entity), layer));
            // The abyss is dark.
            let depth = -entities.bodies[entity].height / DARK;
            if depth >= 1.0 {
                continue;
            }
            boxes.iter_mut().for_each(|part| part.opacity *= 1.0 - depth.max(0.0));
            scene.within(frame, |scene| {
                let first = scene.cubes.len();
                scene.add_boxes(boxes);
                if life > 0.0 && life < 1.0 {
                    scene.add_health_bar(there.pos.extend(above), life, yaw, layer);
                }
                if let Some((sure, fighting)) = view.alarm(entity).filter(|_| !settings.hidden) {
                    let at = there.pos.extend(above + 0.15);
                    scene.add_alarm(at, sure, fighting, yaw, layer);
                }
                fade(&mut scene.cubes[first..]);
            });
        }
    }

    /// How healthy what the player could repair is.
    fn add_repair(&self, stage: &Stage, frames: &[Frame], scene: &mut Scene) {
        let Some(target) = self.repairing.filter(|_| !stage.settings.hidden) else { return };
        let (on, _, at) = stage.view.whereabouts(target);
        let Some(frame) = stage.number(on) else { return };
        let yaw = self.orbit.yaw() - frames[frame].heading;
        let state = stage.view.state(target);
        scene.within(frame, |scene| {
            scene.add_health_bar(at + Vec3::Z * 1.1, state, yaw, Layer::Always);
        });
    }

    /// Bullets, and what they leave behind.
    fn add_shots(&mut self, stage: &Stage, scene: &mut Scene) {
        let Stage { view, structures, ref watcher, .. } = *stage;
        let now = self.now();
        self.effects.follow(&self.held);
        for (i, (on, _)) in structures.iter().enumerate() {
            let mut boxes = self.effects.draw(*on, |at| watcher.point(*on, at));
            let bullets = view.entities.bullets.values().filter(|bullet| bullet.on == *on);
            boxes.extend(bullets.filter_map(|bullet| {
                let sighting = watcher.point(*on, bullet.at(view.tick, now));
                let hand = holder(bullet.shooter, bullet.gun);
                let muzzle = hand.and_then(|who| self.held.shot_from(who));
                let mut streak = effects::bullet(bullet, muzzle, view.tick, now)?;
                sighting.mark(std::slice::from_mut(&mut streak));
                (sighting != Sighting::Hidden).then_some(streak)
            }));
            boxes.extend(self.heard.draw(*on));
            scene.within(i + 1, |scene| scene.add_boxes(boxes));
        }
    }

    /// The closest ceiling lights and flashes, with a light map for each.
    fn room_lights(&mut self, stage: &Stage) -> (Vec<Light>, Arc<[f32]>) {
        let Stage { view, eye, structures, ref watcher, .. } = *stage;
        let entities = &view.entities;
        let (mut lights, light_maps) =
            room_lights(view, structures, eye, &mut self.light_maps, &self.street_surfaces);
        let mut maps = light_maps[..lights.len() * vision::RAYS].to_vec();
        let mut extra = 0;
        // Shots light up the room, and throw shadows.
        let flashes = self.effects.flashes().filter_map(|(on, deck, at, strength)| {
            let there = Place { on, deck, pos: at.truncate() };
            let color = Vec3::new(2.6, 1.7, 0.85) * strength.min(1.0);
            let seen = watcher.point(on, at).is_seen();
            seen.then_some((there, at + Vec3::Z * 0.7, 11.0, color))
        });
        // It is dark outside, so climbers have lamps. There is only light for some of them, but always for the player.
        let me = self.me();
        let others = entities.bodies.entities().filter(|who| *who != me);
        let lamps = std::iter::once(me).chain(others).filter_map(|who| {
            let there = entities.places.get(who)?;
            let out = view.wall_beside(who).or(view.is_outside_ship(who).then_some(Vec2::ZERO))?;
            let there = Place { pos: there.pos + out * LAMP.x, ..*there };
            let at = there.pos.extend(view.feet_z(who) + LAMP.y);
            let (range, power) = if view.is_outside_ship(who) { ROOF_LAMP } else { (-8.0, 0.8) };
            let color = Vec3::new(1.0, 0.88, 0.65) * power;
            watcher.point(there.on, at).is_seen().then_some((there, at, range, color))
        });
        for (there, at, range, color) in flashes.take(1).chain(lamps.take(2)) {
            let Some((_, frame)) = structures.iter().find(|(other, _)| *other == there.on) else {
                continue;
            };
            // The furthest one has to make space.
            if lights.len() >= MAX_LIGHTS {
                lights.remove(MAX_LIGHTS - 1 - extra);
                let gone = (MAX_LIGHTS - 1 - extra) * vision::RAYS;
                maps.drain(gone..gone + vision::RAYS);
            }
            let around = view.space(&entities.frames[there.on]);
            maps.extend(vision::visibility_map(&around, at));
            lights.push(Light { pos: frame.to_world(at), range, color, turn: frame.heading });
            extra += 1;
        }
        let light_maps = if extra > 0 { maps.into() } else { light_maps };
        (lights, light_maps)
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
        // How high everyone was in the world, no matter which floor that was compared to.
        let feet = |world: &World, id: Entity| {
            let place = world.entities.places.get(id)?;
            Some(world.floor_z(*place) + world.entities.bodies.get(id)?.height)
        };
        let falling = |world: &World, id| {
            let body = world.entities.bodies.get(id);
            body.is_some_and(|body| body.in_air() || body.climb.is_some())
        };
        let heights: Vec<(Entity, f32)> = (self.world().entities.bodies.entities())
            .filter(|id| falling(self.world(), *id) || falling(previous, *id))
            .filter_map(|id| {
                let (from, to) = (feet(previous, id)?, feet(self.world(), id)?);
                Some((id, from + (to - from) * alpha))
            })
            .collect();
        for (_, (body, before)) in (&mut new.bodies, &old.bodies).join() {
            for (now, before) in [(&mut body.facing, before.facing), (&mut body.hips, before.hips)]
            {
                let turn = (*now - before + PI).rem_euclid(TAU) - PI;
                *now = before + turn * alpha;
            }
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
        for (id, height) in heights {
            let floor = view.floor_z(view.entities.places[id]);
            view.entities.bodies[id].height = height - floor;
        }
        self.corrections.apply(&mut view);
        view
    }

    fn shake_offset(&self) -> Vec3 {
        // Small enough to be precise.
        let time = (self.world().tick % 1000) as f32;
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
        base.to_local(feet) + Vec3::Z * (EYE_HEIGHT + self.lift(world))
    }

    fn camera(&self, focus: Vec3, screen: Vec2) -> Camera {
        let focus = self.focus.map_or(focus, |at| at.extend(focus.z));
        let yaw = self.orbit.yaw();
        Camera::new(focus, self.zoom.current, self.elevation, yaw, screen.x / screen.y)
    }

    /// The moment that `interpolated` shows, in ticks after the last one.
    fn now(&self) -> f32 {
        self.unsimulated / DT - 1.0
    }

    /// Where the cursor points, or without a mouse, where the script says.
    fn aim(&self, mut view: World, input: &Input, screen: Vec2) -> Aiming {
        let (me, base) = (self.me(), self.base(&view));
        let place = view.entities.places[me];
        let camera = self.camera(self.eye(&view, &base), screen);
        // Relative to the frame itself instead of `base`, which is at height 0.
        let lift = Vec3::Z * view.entities.frames[place.on].pos.z;
        let sight = if let Some(aim) = input.aim {
            view.entities.bodies[me].facing = aim;
            None
        } else {
            let ndc = (input.cursor / screen * 2.0 - 1.0) * vec2(1.0, -1.0);
            Some(Sight { from: camera.eye - lift, dir: camera.ray(ndc) })
        };
        let aim = view.aim(me, sight, input.slope, self.now());
        let across = aim.center.truncate() - place.pos;
        let facing = match input.aim {
            Some(facing) => facing,
            None if across.length() < 0.05 => self.world().entities.bodies[me].facing,
            None => across.to_angle(),
        };

        let crosshair = view.held_gun(me).map(|(_, slot)| {
            let pixels = |at: Vec3| {
                let ndc = camera.view_proj.project_point3(at + lift).truncate();
                (ndc * vec2(1.0, -1.0) + 1.0) * 0.5 * screen
            };
            let right = Vec2::from_angle(self.orbit.yaw()).extend(0.0) * aim.radius;
            let shooting = &view.entities.crews[me].shooting;
            let steady = view.wobble(me) == Vec2::ZERO;
            let center = pixels(aim.center);
            Crosshair {
                at: if sight.is_some() && steady { input.cursor } else { center },
                cursor: if sight.is_some() { input.cursor } else { center },
                radius: pixels(aim.center).distance(pixels(aim.center + right)),
                on_target: aim.target.is_some(),
                reloading: shooting.reloading.map(|(start, end)| {
                    let since = view.tick.saturating_sub(start) as f32 + self.now();
                    (since / (end - start).max(1) as f32).clamp(0.0, 1.0)
                }),
                empty: shooting.loaded[slot] == 0,
            }
        });
        let wrench = view.entities.crews[me].held() == Some(Item::Wrench);
        let repairing = wrench.then(|| view.repairable(me, aim.center.truncate())).flatten();
        let panel = sight.and_then(|sight| self.panel_along(&view, sight));
        Aiming { facing, slope: input.slope, sight, crosshair, repairing, panel }
    }

    /// The display on a wall that a line from the camera hits, if the player sees it.
    fn panel_along(&self, view: &World, sight: Sight) -> Option<PanelId> {
        let place = view.entities.places[self.me()];
        let space = view.space(&view.entities.frames[place.on]).only(place.on);
        let line = Line::Point { open: Some((place.on, place.deck)) };
        let solid = space.cast(sight.from, sight.dir, f32::MAX, line);
        let solid = solid.map_or(f32::MAX, |met| met.distance);
        let hits = self.panels_nearby(view).filter_map(|id| {
            let distance = Hanging::new(view, id)?.raycast(sight.from, sight.dir)?;
            // The wall is right behind it.
            (distance < solid + 0.01 && self.sees(view, id)).then_some((distance, id))
        });
        hits.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, id)| id)
    }

    /// Can the player see the front of a display on a wall?
    fn sees(&self, view: &World, id: PanelId) -> bool {
        let me = self.me();
        let place = view.entities.places[me];
        if (place.on, place.deck) != (id.on, id.deck) || !view.alive(me) {
            return false;
        }
        let Some(hanging) = Hanging::new(view, id) else { return false };
        let (way, distance) = (hanging.front() - place.pos).normalize_and_length();
        let space = view.space(&view.entities.frames[place.on]).only(place.on);
        let height = Layout::deck_z(place.deck) + LIGHT_HEIGHT;
        way.dot(hanging.facing) < 0.0
            && space.level(place.pos.extend(height), way, distance, Cover::Low) >= distance
    }

    fn panels_in_sight(&self, view: &World, screen: Vec2) -> Vec<(PanelId, Vec2)> {
        let ids = self.panels_nearby(view).filter(|id| self.sees(view, *id));
        let at = |id| Some((id, self.on_screen(view, Hanging::new(view, id)?.top(), screen)));
        ids.filter_map(at).collect()
    }

    /// Those on the deck of the player.
    fn panels_nearby(&self, view: &World) -> impl Iterator<Item = PanelId> + use<> {
        let place = view.entities.places[self.me()];
        let deck = view.entities.structures[place.on].layout.decks.get(place.deck);
        let count = deck.map_or(0, |deck| deck.panels.len());
        (0..count).map(move |index| PanelId { on: place.on, deck: place.deck, index })
    }

    /// Where on the screen something is that belongs to what the player stands on.
    fn on_screen(&self, view: &World, at: Vec3, screen: Vec2) -> Vec2 {
        let base = self.base(view);
        let on = view.entities.places[self.me()].on;
        let at = at + Vec3::Z * view.entities.frames[on].pos.z;
        let camera = self.camera(self.eye(view, &base), screen);
        let ndc = camera.view_proj.project_point3(at).truncate();
        (ndc * vec2(1.0, -1.0) + 1.0) * 0.5 * screen
    }

    /// For the HUD: the displays on walls that the player sees, and where on the screen the middle of
    /// their upper edge is.
    pub fn panels(&self) -> &[(PanelId, Vec2)] {
        &self.panels
    }

    pub fn pointed(&self) -> Option<PanelId> {
        self.pointed
    }

    /// Where on the screen this part of the closest other body is. Only for testing.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn find(&self, part: &str, screen: Vec2) -> Option<Vec2> {
        let view = self.interpolated();
        let me = self.me();
        let (entities, place) = (&view.entities, self.my_place());
        if part == "display" {
            let all = self.panels_nearby(&view).filter_map(|id| Hanging::new(&view, id));
            let all = all.map(|hanging| hanging.middle());
            let away = |at: &Vec3| at.truncate().distance(place.pos);
            let closest = all.min_by(|a, b| away(a).total_cmp(&away(b)));
            return closest.map(|at| self.on_screen(&view, at, screen));
        }
        let watcher = Watcher::new(&view, me);
        let bodies = (&entities.anatomies, &entities.parts, &entities.places).join();
        let found = bodies.filter_map(|(who, (plan, parts, there))| {
            let part = plan.part(part)?;
            // Severed limbs have parts too, but no pose.
            if who == me || !view.alive(who) || !watcher.body(who).is_seen() {
                return None;
            }
            let limbs = view.pose(who, self.now()).limbs(plan, parts);
            let limb = limbs.into_iter().find(|limb| limb.part == part)?;
            let middle = limb.points[0].midpoint(*limb.points.last()?);
            let at = entities.frames[there.on].to_world(middle);
            let at = entities.frames[place.on].to_local(at);
            Some((at.truncate().distance(place.pos), at))
        });
        let (_, at) = found.min_by(|a, b| a.0.total_cmp(&b.0))?;
        Some(self.on_screen(&view, at, screen))
    }
}

/// What the parts of a picture have in common.
struct Stage<'a> {
    view: &'a World,
    settings: &'a Settings,
    eye: Vec3,
    floor_z: f32,
    /// What there is to stand on, closest first, as seen from `Picture::base`.
    structures: &'a [(Entity, Frame)],
    /// What the player sees of all that moves.
    watcher: Watcher<'a>,
}

impl Stage<'_> {
    /// Its place in `Picture::frames`, if it is drawn.
    fn number(&self, on: Entity) -> Option<usize> {
        self.structures.iter().position(|(other, _)| *other == on).map(|i| i + 1)
    }
}

/// Whose hands a gun is in. Turrets are in nobody's.
fn holder(shooter: Entity, gun: Item) -> Option<Entity> {
    (gun != Item::Turret).then_some(shooter)
}

/// How the player looks at something with decks. `on_deck` is where they are, if they are on it. `floor_z` is the height of their floor
/// in the world.
/// `looks` are the eye and the camera, which is turned by `yaw`.
fn viewer(
    layout: &Layout,
    on_deck: Option<usize>,
    frame: &Frame,
    floor_z: f32,
    looks: [Vec3; 2],
    yaw: f32,
) -> Viewer {
    let floor_z = floor_z - frame.pos.z;
    let off = |deck: &usize| (Layout::deck_z(*deck) - floor_z).abs();
    let closest = (0..layout.decks.len()).min_by(|a, b| off(a).total_cmp(&off(b)));
    let deck = on_deck.or(closest).unwrap_or(0);
    let [eye, camera] = looks.map(|at| frame.to_local(at));
    Viewer { deck, floor_z, eye, camera, yaw: yaw - frame.heading }
}

#[cfg(test)]
mod tests {
    use winit::keyboard::KeyCode;

    use super::*;
    use crate::{
        keybinds::{Keybinds, Trigger},
        orbit::Turning,
        scene::CAMERA_YAW,
    };

    fn impact(ship: Entity) -> Vec<Event> {
        vec![Event::Impact { ship, pos: Vec2::ZERO, severity: 1.0 }]
    }

    #[test]
    fn movement_is_smooth_on_a_server_that_has_run_for_months() {
        let mut world = World::demo(SEED);
        world.tick = 90 * 24 * 3600 * u64::from(sim::TICK_RATE);
        let mut game = Game::alone(world);
        let (mut input, mut settings) = (Input::scripted(0.0), Settings::default());
        let mut last = game.frame(&mut input, Vec2::splat(100.0), &mut settings, DT).time;
        for _ in 0..20 {
            let now = game.frame(&mut input, Vec2::splat(100.0), &mut settings, DT).time;
            assert!((now - last - DT).abs() < DT * 0.1, "from {last} to {now}");
            last = now;
        }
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
        assert!((heading + game.orbit.yaw() - CAMERA_YAW - 1.0).abs() < 1e-5);
    }

    #[test]
    fn keys_turn_the_camera_but_only_the_ship_at_the_helm() {
        let mut game = Game::new();
        let (mut input, mut settings) = (Input::default(), Settings::default());
        let mut frames = |game: &mut Game, input: &mut Input, count| {
            (0..count).for_each(|_| _ = game.frame(input, vec2(1280.0, 800.0), &mut settings, DT));
        };
        let keybinds = Keybinds::default();
        let e = Trigger::Key(KeyCode::KeyE);
        input.press(e, &keybinds);
        frames(&mut game, &mut input, 30);
        input.release(e);
        let turned = game.orbit.yaw() - CAMERA_YAW;
        assert!((-1.2..-0.7).contains(&turned), "clockwise: {turned}");
        frames(&mut game, &mut input, 60);
        let before = game.orbit.yaw();
        frames(&mut game, &mut input, 60);
        assert!((game.orbit.yaw() - before).abs() < 1e-3, "it stays there");

        input.press(Trigger::Key(KeyCode::KeyF), &keybinds);
        input.release(Trigger::Key(KeyCode::KeyF));
        frames(&mut game, &mut input, 20);
        assert!(matches!(game.world().station_used_by(game.me()), Some((_, StationKind::Helm))));
        let ship = game.my_place().on;
        let heading = |game: &Game| game.world().entities.frames[ship].heading;
        let (view, ship_before) = (game.orbit.yaw(), heading(&game));
        input.press(e, &keybinds);
        frames(&mut game, &mut input, 60);
        assert!((game.orbit.yaw() - view).abs() < 1e-3);
        assert!(heading(&game) < ship_before - 0.05, "the ship turns instead");
    }

    #[test]
    fn walking_and_the_cursor_follow_the_screen_however_it_is_turned() {
        let screen = vec2(1280.0, 800.0);
        for turn in [0.0, 1.0, 2.5, -2.0] {
            let mut world = World::demo(1);
            let platform = world.surfaces().next().unwrap();
            world.spawn = Place { on: platform, deck: 0, pos: vec2(-2.0, 0.0) };
            let mut game = Game::alone(world);
            game.orbit.update(Turning { by: turn, back: false }, None, false, 0.0);
            let (mut input, mut settings) = (Input::default(), Settings::default());
            input.cursor = screen * vec2(0.5, 0.2);
            input.press(Trigger::Key(KeyCode::KeyW), &Keybinds::default());
            let from = game.my_place().pos;
            for _ in 0..20 {
                game.frame(&mut input, screen, &mut settings, DT);
            }
            let walked = game.my_place().pos - from;
            let (view, base) = (game.interpolated(), game.base(game.world()));
            let camera = game.camera(game.eye(&view, &base), screen);
            let on_screen = |at: Vec2| camera.view_proj.project_point3(at.extend(0.0)).truncate();
            let moved = on_screen(from + walked) - on_screen(from);
            assert!(moved.y > 0.05 && moved.x.abs() < 0.01, "turned {turn}: {moved}");
            // The cursor is straight above, so they look where they walk.
            let facing = Vec2::from_angle(game.world().entities.bodies[game.me()].facing);
            assert!(facing.dot(walked.normalize()) > 0.99, "turned {turn}: {facing}, {walked}");
        }
    }

    #[test]
    fn climbing_follows_the_screen_and_the_camera_without_jumps() {
        let mut world = World::demo(SEED);
        world.spawn = Place { pos: vec2(5.4, -5.1), ..world.spawn };
        world.entities.debris = Default::default();
        // Or they shoot whoever climbs there.
        world.entities.minds = Default::default();
        let mut game = Game::alone(world);
        let mut settings = Settings { wreck: Some(1000.0), ..Default::default() };
        let mut input = Input::scripted(0.0);
        let mut last = None;
        let mut run = |game: &mut Game, input: &mut Input, seconds: f32| {
            for _ in 0..(seconds * 100.0) as u32 {
                let picture = game.frame(input, vec2(1280.0, 800.0), &mut settings, 0.01);
                let now = picture.base.to_world(picture.eye);
                let step = now - last.replace(now).unwrap_or(now);
                assert!(step.length() < 0.12, "{step}");
            }
        };
        for (keys, seconds) in
            [(vec![KeyCode::KeyW, KeyCode::KeyD, KeyCode::KeyC], 1.5), (vec![], 2.0)]
        {
            keys.iter().for_each(|key| input.press(Trigger::Key(*key), &Keybinds::default()));
            run(&mut game, &mut input, seconds);
            keys.iter().for_each(|key| input.release(Trigger::Key(*key)));
        }
        assert!(game.world().is_climbing(game.me()));
        for behind in [false, true] {
            if behind {
                game.orbit.update(Turning { by: PI, back: false }, game.wall_ahead(), true, 0.0);
            }
            let screen = Vec2::from_angle(game.orbit.yaw());
            let before = game.my_place().pos;
            input.press(Trigger::Key(KeyCode::KeyD), &Keybinds::default());
            run(&mut game, &mut input, 0.7);
            input.release(Trigger::Key(KeyCode::KeyD));
            let moved = game.my_place().pos - before;
            assert!(moved.dot(screen) > 0.3, "to the right on the screen: {moved}");
        }
        // Down past the edge of a deck, and letting go.
        for (key, seconds) in [(KeyCode::KeyS, 2.5), (KeyCode::Space, 1.0)] {
            input.press(Trigger::Key(key), &Keybinds::default());
            run(&mut game, &mut input, seconds);
            input.release(Trigger::Key(key));
        }
        assert!(!game.world().is_climbing(game.me()));
    }

    #[test]
    fn the_cursor_aims_at_the_part_under_it() {
        let mut world = World::demo(1);
        let ship = world.spawn.on;
        let spot = Place { on: ship, deck: 0, pos: vec2(1.0, 8.0) };
        let other = world.add_body(sim::creatures::human(), spot, 0.0);
        // Not at height 0, to be sure that it is taken into account.
        world.entities.frames[ship] = Frame { heading: 0.6, ..Frame::at(Vec3::new(5.0, 1.0, 3.0)) };
        let mut game = Game::alone(world);
        game.elevation = 50_f32.to_radians();
        let (view, me, screen) = (game.world(), game.me(), vec2(1280.0, 800.0));
        let camera = game.camera(game.eye(view, &game.base(view)), screen);
        let entities = &view.entities;
        let limbs = view.pose(other, 0.0).limbs(&entities.anatomies[other], &entities.parts[other]);
        for name in ["head", "left leg"] {
            let part = entities.anatomies[other].part(name).unwrap();
            let limb = limbs.iter().find(|limb| limb.part == part).unwrap();
            // Of the shin, as the torso hides the rest of the leg from the camera.
            let [.., above, tip] = limb.points[..] else { panic!() };
            let middle = above.midpoint(tip);
            let ndc = camera.view_proj.project_point3(middle + Vec3::Z * 3.0).truncate();
            let cursor = (ndc * vec2(1.0, -1.0) + 1.0) * 0.5 * screen;
            let mut input = Input::default();
            input.cursor = cursor;
            let aiming = game.aim(view.clone(), &input, screen);
            let aim = view.aim(me, aiming.sight, 0.0, 0.0);
            assert_eq!(aim.target, Some((other, part)), "{name} {aim:?} at {middle}");
            // From where the gun is, too.
            let dir = (aim.center - aim.from).normalize();
            let hit = view.raycast_bodies(ship, aim.from, dir, 50.0, 0.0, |person| person == other);
            assert_eq!(hit.map(|(_, _, part)| part), Some(part), "{name}");
        }
    }

    /// Where the camera looks while someone walks to starboard out of a hole in the hull, at a
    /// frame rate that doesn't fit the ticks.
    fn fall_out(platform: bool, seconds: f32) -> (Game, Vec<Vec3>) {
        let mut world = World::demo(SEED);
        world.spawn = Place { pos: vec2(5.4, -5.1), ..world.spawn };
        world.entities.debris = Default::default();
        if !platform {
            let outside: Vec<Entity> = world.surfaces().collect();
            outside.into_iter().for_each(|on| world.entities.frames[on].pos.x += 100.0);
        }
        let mut game = Game::alone(world);
        let mut settings = Settings { wreck: Some(1000.0), ..Default::default() };
        let mut input = Input::scripted(0.0);
        for key in [KeyCode::KeyW, KeyCode::KeyD] {
            input.press(Trigger::Key(key), &settings.keybinds);
        }
        let fps = 100.0;
        let eyes = (0..(seconds * fps) as u32).map(|_| {
            let picture = game.frame(&mut input, vec2(1280.0, 800.0), &mut settings, 1.0 / fps);
            picture.base.to_world(picture.eye)
        });
        let eyes = eyes.collect();
        (game, eyes)
    }

    #[test]
    fn the_camera_falls_with_the_player_without_jumps() {
        let (game, eyes) = fall_out(true, 3.0);
        assert!(!game.world().entities.ships.has(game.my_place().on), "landed outside");
        for pair in eyes.windows(2) {
            let step = pair[1] - pair[0];
            assert!(step.length() < 0.12 && step.z < 0.02, "{} to {}", pair[0], pair[1]);
        }
        let (first, last) = (eyes[0].z, eyes[eyes.len() - 1].z);
        assert!((first - last - 2.6).abs() < 0.05, "{first} to {last}");

        let (_, eyes) = fall_out(false, 3.0);
        assert!(eyes[eyes.len() - 1].z < -20.0, "it follows into the abyss");
    }

    #[test]
    fn players_see_the_noises_they_hear_but_not_their_own_steps() {
        let mut world = World::demo(1);
        let platform = world.surfaces().next().unwrap();
        let enemies: Vec<Entity> = world.enemies().map(|(who, ..)| who).collect();
        world.spawn = Place { on: platform, deck: 0, pos: vec2(0.0, 5.0) };
        for enemy in enemies {
            world.entities.despawn(enemy);
        }
        let mut game = Game::alone(world);
        let break_at = |y: f32| {
            let at = Vec3::new(0.0, y, 1.0);
            vec![Event::Broke { on: platform, deck: 0, at, by: None }]
        };
        game.show(break_at(-30.0));
        assert_eq!(game.heard.kinds(), [], "too far away");
        game.show(break_at(-2.0));
        assert_eq!(game.heard.kinds(), [NoiseKind::Breaking]);
        // Walking is quiet, and only heard.
        let (screen, mut settings) = (vec2(1280.0, 800.0), Settings::default());
        let mut input = Input::scripted(0.0);
        input.press(Trigger::Key(KeyCode::KeyW), &settings.keybinds);
        let mut steps = Vec::new();
        for _ in 0..90 {
            game.frame(&mut input, screen, &mut settings, DT);
            steps.extend(game.take_noises());
        }
        steps.retain(|playing| playing.sound == Sound::Step);
        assert!(steps.len() > 2 && steps.iter().all(|step| step.volume < 0.04), "{steps:?}");
        assert_eq!(game.heard.kinds(), []);
    }

    #[test]
    fn noises_below_deck_are_drawn_on_the_floor_of_the_player() {
        let mut game = Game::new();
        let me = game.my_place();
        assert_eq!(me.deck, 0);
        let at = me.pos.extend(Layout::deck_z(1) + 1.0);
        game.show(vec![Event::Broke { on: me.on, deck: 1, at, by: None }]);
        let heights = game.heard.heights();
        assert!(heights.len() == 1 && heights[0].1, "{heights:?}");
        assert!((0.9..1.2).contains(&heights[0].0), "{heights:?}");
    }

    #[test]
    fn shooting_is_seen_and_heard_once() {
        let mut game = Game::new();
        let (screen, mut settings) = (vec2(1280.0, 800.0), Settings::default());
        let mut input = Input::scripted(PI / 2.0);
        input.press(Trigger::Key(KeyCode::Digit2), &settings.keybinds);
        assert!(game.crosshair().is_none());
        game.frame(&mut input, screen, &mut settings, DT);
        input.press(Trigger::LeftClick, &settings.keybinds);
        input.release(Trigger::LeftClick);
        let mut heard = Vec::new();
        for _ in 0..60 {
            game.frame(&mut input, screen, &mut settings, DT);
            heard.extend(game.take_noises());
        }
        let heard: Vec<Sound> = heard.iter().map(|noise| noise.sound).collect();
        assert_eq!(heard, [Sound::Pistol, Sound::Metal]);
        assert!(game.crosshair().unwrap().radius > 1.0);
    }

    #[test]
    fn the_helm_is_used_with_f_and_e_only_turns() {
        let mut world = World::demo(1);
        world.spawn.pos = vec2(-0.75, -1.6);
        world.entities.debris = Default::default();
        let outside: Vec<Entity> = world.surfaces().collect();
        outside.into_iter().for_each(|on| world.remove(on));
        let mut game = Game::alone(world);
        let mut input = Input::scripted(PI / 2.0);
        let mut press = |game: &mut Game, key: KeyCode, frames: u32| {
            let mut settings = Settings::default();
            input.press(Trigger::Key(key), &settings.keybinds);
            for _ in 0..frames {
                game.frame(&mut input, vec2(1280.0, 800.0), &mut settings, DT);
            }
            input.release(Trigger::Key(key));
        };
        let pilots = |game: &Game| game.world().station_used_by(game.me()).is_some();
        let frame = |game: &Game| game.world().entities.frames[game.my_place().on];
        press(&mut game, KeyCode::KeyE, 5);
        assert!(!pilots(&game));
        press(&mut game, KeyCode::KeyF, 5);
        assert!(pilots(&game));
        press(&mut game, KeyCode::KeyD, 30);
        assert!(frame(&game).vel.x > 0.5 && frame(&game).heading == 0.0);
        press(&mut game, KeyCode::KeyE, 30);
        assert!(pilots(&game) && frame(&game).heading < -0.01);
        press(&mut game, KeyCode::KeyF, 5);
        assert!(!pilots(&game));
    }

    /// How far the limbs of that kind are from their joints, in the direction of walking, over a
    /// while.
    fn strides(fps: f32, debug: bool, lost: &[&str], kind: &str, aim: f32) -> Vec<Vec<f32>> {
        let mut world = World::demo(1);
        world.spawn.pos = vec2(-3.0, 6.0);
        let mut game = Game::alone(world);
        let screen = vec2(1280.0, 800.0);
        let mut settings = Settings::default();
        let mut input = Input::scripted(aim);
        let plan = game.world().entities.anatomies[game.me()].clone();
        for name in lost {
            settings.debug = true;
            settings.toggle_part = plan.part(name);
            game.frame(&mut input, screen, &mut settings, DT);
        }
        settings.debug = debug;
        // Towards starboard.
        for key in [KeyCode::KeyW, KeyCode::KeyD] {
            input.press(Trigger::Key(key), &settings.keybinds);
        }
        let mut strides = Vec::new();
        // Crawling is slower, so that takes longer.
        let (start, end) = if kind == "arm" { (0.6, 1.7) } else { (0.35, 0.85) };
        for frame in 0..(end * fps) as u32 {
            game.frame(&mut input, screen, &mut settings, 1.0 / fps);
            if frame as f32 > start * fps {
                let pose = game.interpolated().pose(game.me(), game.now());
                let limbs = plan.parts.iter().zip(&pose.ends).filter(|(part, _)| part.kind == kind);
                strides.push(limbs.map(|(p, end)| end.x - pose.at(&plan, p.joint).x).collect());
            }
        }
        strides
    }

    #[test]
    fn limbs_take_turns_at_any_speed_and_frame_rate() {
        for (lost, kind) in [(&[][..], "leg"), (&["left leg", "right leg"], "arm")] {
            for (debug, aim) in [(false, 0.0), (false, PI), (true, 0.0)] {
                for fps in [37.0, 60.0, 144.0] {
                    let strides = strides(fps, debug, lost, kind, aim);
                    let what =
                        format!("{kind}, {fps} fps, debug {debug}, aim {aim}: {strides:.2?}");
                    let one_side = |side: f32| {
                        let all = strides.iter().filter(|s| s.iter().all(|x| x * side > 0.05));
                        all.count() as f32 / strides.len() as f32
                    };
                    assert!(one_side(1.0) < 0.25 && one_side(-1.0) < 0.25, "{what}");
                    let all = || strides.iter().flatten().copied();
                    assert!(all().any(|x| x > 0.15) && all().any(|x| x < -0.15), "{what}");
                    assert!(all().all(|x| x.abs() < 0.65), "{what}");
                }
            }
        }
    }
}
