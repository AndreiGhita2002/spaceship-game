//! How NPCs steer ships. They only hold the same controls as players, so damage to engines and thrusters, or nobody
//! at the helm, matters for them as well.

use std::f32::consts::FRAC_PI_2;

use engine::Entity;
use glam::{Vec2, vec2};
use serde::{Deserialize, Serialize};

use crate::{FlightMode, PlayerInput, Radar, World, surroundings::Surroundings};

/// How far ahead they look for obstacles, in metres, and how much room they want on each side of the ship.
const AHEAD: f32 = 120.0;
const MARGIN: f32 = 4.0;
/// How many other directions they try on each side, up to a right angle.
const DIRECTIONS: usize = 6;
/// They use cruise mode for ways longer than the first one, in metres, and stop that before the second one.
const CRUISE: [f32; 2] = [150.0, 55.0];
/// Only while they look ahead up to these angles: to start with it, and to go on.
const STRAIGHT: [f32; 2] = [0.15, 0.4];
/// In fine mode: how fast they get for each metre that is left, and at most, in metres per second.
const APPROACH: f32 = 0.4;
const FASTEST: f32 = 7.5;
/// This close they don't turn any more.
const CLOSE: f32 = 10.0;

/// Where to steer next, in the world. The ship stops when it is this close.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Course {
    pub to: Vec2,
    pub within: f32,
}

impl World {
    /// The way to somewhere, or around the first thing that is in the way.
    /// TODO: this gets stuck in dead ends. Ships need real routes in Maintenance Access, like `ways.rs` for people.
    /// It also doesn't avoid other ships, as they don't bump into each other yet.
    pub(crate) fn plot(
        &self,
        ship: Entity,
        to: Vec2,
        within: f32,
        surroundings: &Surroundings,
    ) -> Course {
        let (frame, hull) =
            (&self.entities.frames[ship], self.entities.structures[ship].layout.hull);
        let here = frame.pos.truncate();
        let Some(ahead) = (to - here).try_normalize() else { return Course { to, within } };
        let need = (to.distance(here) - within).clamp(0.0, AHEAD);
        let side = hull.size().x * 0.5 + MARGIN;
        // How far it is free, for the whole width of the ship.
        let room = |dir: Vec2| {
            let rays = [-1.0, 0.0, 1.0].map(|i| here + dir.perp() * side * i);
            let rays = rays.into_iter().flat_map(|from| {
                [Radar::HEIGHTS[0], Radar::HEIGHTS[2]].map(|height| (from, frame.pos.z + height))
            });
            rays.map(|(from, z)| surroundings.raycast(from, dir, z)).fold(f32::INFINITY, f32::min)
        };
        let half = hull.size().y * 0.5 + MARGIN;
        if room(ahead) >= need + half {
            return Course { to, within };
        }
        // Rather the way that the ship already goes, or it couldn't decide for one side.
        let now = frame.turn_to_world(Vec2::Y);
        let turns = (1..=DIRECTIONS).flat_map(|i| {
            let angle = i as f32 / DIRECTIONS as f32 * FRAC_PI_2;
            [angle, -angle].map(|angle| (Vec2::from_angle(angle).rotate(ahead), angle.abs()))
        });
        let best = turns
            .map(|(dir, angle)| {
                let free = (room(dir) - half).clamp(0.0, need);
                (dir, free, free / need.max(1.0) * 4.0 - angle + now.dot(dir) * 0.3)
            })
            .max_by(|a, b| a.2.total_cmp(&b.2));
        let (dir, free, _) = best.expect("there are some");
        Course { to: here + dir * free, within: 0.0 }
    }

    /// What someone at the helm does to follow a course.
    pub(crate) fn steer(&self, ship: Entity, course: Course) -> PlayerInput {
        let (frame, state) = (&self.entities.frames[ship], &self.entities.ships[ship]);
        let to = frame.to_local(course.to.extend(frame.pos.z)).truncate();
        let vel = frame.turn_to_local(frame.vel.truncate());
        let (dir, far) = to.normalize_and_length();
        // A bit closer than needed, or it would never quite get there.
        let left = (far - course.within * 0.7).max(0.0);
        let off = (-to.x).atan2(to.y);
        let cruises = state.mode == FlightMode::Cruise;
        let cruise =
            left > CRUISE[usize::from(cruises)] && off.abs() < STRAIGHT[usize::from(cruises)];

        let close = far < CLOSE.max(course.within);
        let turn = if close { 0.0 } else { off * 2.0 };
        // First turn, then fly.
        let aligned = if close { 1.0 } else { off.cos().max(0.0).powi(4) };
        let wanted = dir * (left * APPROACH).min(FASTEST) * aligned;
        let push = match cruise {
            true => vec2(-vel.x, 1.0),
            false => wanted * vec2(0.3, 0.13) + (wanted - vel) * 0.4,
        };
        PlayerInput {
            movement: push.clamp(Vec2::NEG_ONE, Vec2::ONE),
            turn: (turn - frame.turn_rate * 1.5).clamp(-1.0, 1.0),
            slot: Some(usize::from(cruise)),
            ..Default::default()
        }
    }
}
