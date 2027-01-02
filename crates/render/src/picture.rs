//! What the renderer draws in one frame.

use std::sync::Arc;

use glam::{Vec2, Vec3};
use sim::{Biome, DT, Entity, Frame, Layout, Rect, World};

use crate::{
    look::Look,
    scene::{CEILING_LIGHT_HEIGHT, Camera, Light, MAX_LIGHTS, Scene, light_color, room_light},
    street_surfaces::StreetSurfaces,
    vision::{DeckLight, LIGHT_RANGE, LightMaps},
};

/// How to draw the parts of the outside that the player can't see. The colours depend on the biome.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Unseen {
    /// One colour, close to the average of the biome.
    Flat,
    /// Dim and nearly grey, like the parts of the ship out of sight. Moving things are hidden.
    #[default]
    Dimmed,
}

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
    /// Cosine of half of what the player sees. See `Vision::cos_half`.
    pub cos_half_view: f32,
    pub look: Look,
    /// 0 where it is safe, 1 where it is not.
    pub danger: f32,
    /// 0..1, see `Look::grid`.
    pub render_scale: f32,
    pub background_light: f32,
    /// Lights everything in the same way, without shadows, to see ships better while making them.
    pub full_bright: bool,
    /// What the player stands on, but at height 0. Everything is drawn relative to it.
    pub base: Frame,
    /// Relative to `base`. The first one is `base` itself. See `Scene::within`.
    pub frames: Vec<Frame>,
    /// Outline of the closest ship, and where it is relative to `base`.
    pub hull: Rect,
    pub hull_place: Frame,
    /// The height of its roof, for its shadow. See `RoofShape::average`.
    pub hull_top: f32,
    /// Seconds since the world began.
    pub time: f32,
}

/// Seconds for decoration, `now` ticks after a tick. It starts again every four hours, as `f32` is
/// not precise enough to count for as long as a server can run.
pub fn clock(tick: u64, now: f32) -> f32 {
    const PERIOD: u64 = 4 * 3600 * sim::TICK_RATE as u64;
    ((tick % PERIOD) as f32 + now) * DT
}

/// The closest ceiling lights, with a light map for each. `structures` are what they can be in, and where
/// that is, as `eye` is, relative to `Picture::base`. `streets` knows the lamps of those that are streets.
pub fn room_lights(
    world: &World,
    structures: &[(Entity, Frame)],
    eye: Vec3,
    maps: &mut LightMaps,
    streets: &StreetSurfaces,
) -> (Vec<Light>, Arc<[f32]>) {
    let entities = &world.entities;
    let mut lights = Vec::new();
    for (on, frame) in structures {
        let power = if entities.ships.has(*on) { room_light(world, *on) } else { 1.0 };
        let in_streets = streets.lights(&entities.structures[*on]);
        for (deck, floor) in entities.structures[*on].layout.decks.iter().enumerate() {
            for (index, light) in floor.lights.iter().enumerate() {
                let height = Layout::deck_z(deck) + CEILING_LIGHT_HEIGHT;
                let pos = frame.to_world(light.extend(height));
                let kind = floor.room_at(*light).map(|room| room.finish.light);
                let color = match in_streets.get(index) {
                    Some(lamp) => lamp.tint * lamp.power(clock(world.tick, 0.0)),
                    None => light_color(kind.unwrap_or_default()) * power,
                };
                let light = Light { pos, range: LIGHT_RANGE, color, turn: frame.heading };
                lights.push((DeckLight { on: *on, deck, index }, light));
            }
        }
    }
    if lights.len() > MAX_LIGHTS {
        lights.sort_by(|(_, a), (_, b)| a.pos.distance(eye).total_cmp(&b.pos.distance(eye)));
        lights.truncate(MAX_LIGHTS);
    }
    let (names, lights): (Vec<_>, Vec<_>) = lights.into_iter().unzip();
    let maps = maps.get(world, names);
    (lights, maps)
}
