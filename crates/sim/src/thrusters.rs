//! Steering. Engines only push ahead and astern. Small thrusters on the sides push ships sideways and
//! turn them, and which of them can do what depends on where they are. This is no exact physics: a
//! ship with uneven thrusters gets weaker, but never goes another way than its pilots want.

use engine::{Entity, Join};
use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::{Deck, MachineKind, MachineSpot, PlayerInput, Slat, WALL_THICKNESS, World};

/// Half of its size: along the hull and out of it.
const HALF: Vec2 = Vec2::new(0.35, 0.25);

/// What pilots want, relative to the ship. Each is in -1..=1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Steering {
    /// X is sideways, and Y is thrust, or changes the throttle in cruise mode.
    pub push: Vec2,
    /// Counter-clockwise.
    pub turn: f32,
}

impl Steering {
    /// With several helms, everyone steers.
    pub(crate) fn add(&mut self, input: &PlayerInput) {
        self.push = (self.push + input.movement).clamp(Vec2::NEG_ONE, Vec2::ONE);
        self.turn = (self.turn + input.turn).clamp(-1.0, 1.0);
    }
}

/// How well a ship does what its pilots want now, 0..1 each.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Power {
    pub engines: f32,
    pub sideways: f32,
    pub turning: f32,
}

/// What a thruster at some place does to its ship, each in -1..=1 like `Steering`.
#[derive(Clone, Copy, Debug)]
struct Effect {
    sideways: f32,
    turning: f32,
}

impl Effect {
    /// They push away from where they point, and turn the ship more the further they are towards its ends.
    fn of(shape: &Slat) -> Self {
        let push = -shape.along.perp();
        Self { sideways: push.x, turning: shape.middle.normalize_or_zero().perp_dot(push) }
    }
}

impl Steering {
    /// How hard a thruster at some place works for it, 0..1.
    pub fn fires(&self, shape: &Slat) -> f32 {
        let Effect { sideways, turning } = Effect::of(shape);
        (sideways * self.push.x + turning * self.turn).clamp(0.0, 1.0)
    }
}

impl World {
    /// Only what works and pushes the right way counts.
    pub(crate) fn power(&self, ship: Entity, steering: &Steering) -> Power {
        let machines = (&self.entities.machines, &self.entities.places).join();
        let thrusters: Vec<(Effect, f32)> = machines
            .filter(|(_, (m, place))| m.kind == MachineKind::Thruster && place.on == ship)
            .map(|(_, (machine, _))| (Effect::of(&machine.shape), machine.state()))
            .collect();
        let share = |helps: &dyn Fn(&Effect) -> f32| {
            let all = thrusters.iter().map(|(effect, state)| (helps(effect).max(0.0), state));
            let (works, whole) = all.fold((0.0, 0.0), |(works, whole), (helps, state)| {
                (works + helps * state, whole + helps)
            });
            // Without any it is as if they all work, like for `working`.
            let none = if thrusters.is_empty() { 1.0 } else { 0.0 };
            if whole > 0.0 { works / whole } else { none }
        };
        Power {
            engines: self.working(ship, MachineKind::Engine),
            sideways: share(&|effect| effect.sideways * steering.push.x),
            turning: share(&|effect| effect.turning * steering.turn),
        }
    }
}

impl Deck {
    /// On the outside of a wall, at a point in the middle of it.
    pub(crate) fn thruster(&mut self, at: Vec2, facing: Vec2) {
        let middle = at + facing * (WALL_THICKNESS * 0.5 + HALF.y);
        let shape = Slat { middle, along: -facing.perp(), half: HALF };
        self.machines.push(MachineSpot { kind: MachineKind::Thruster, shape });
    }
}
