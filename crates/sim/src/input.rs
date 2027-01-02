//! What goes into a tick, and what comes out besides the new state.

use engine::Entity;
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::{Biome, Item, Layout, Sight};

/// Everything a player can ask for in one tick. This is what clients send. Directions are relative
/// to the frame the player is on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlayerInput {
    /// Walking direction. While piloting, X strafes to starboard and Y is thrust, relative to the ship.
    pub movement: Vec2,
    /// The same while holding on to a hull: to the right for someone who faces the wall, and up.
    pub climb: Vec2,
    /// Turns the ship while piloting, counter-clockwise, in -1..=1.
    pub turn: f32,
    pub aim: f32,
    /// How steeply up that is: metres up for each metre across. Only for shooting without `sight`.
    pub slope: f32,
    /// What the cursor points at, for shooting there.
    pub sight: Option<Sight>,
    pub fire: bool,
    /// True only on the tick the key was pressed.
    pub interact: bool,
    /// Also true only on the tick the key was pressed.
    pub jump: bool,
    pub crouch: bool,
    /// Puts on safety gear, or takes it off. Only when pressed too.
    pub tie: bool,
    /// Also only when pressed.
    pub reload: bool,
    /// Picks an item, or the mode of the station being used.
    pub slot: Option<usize>,
    /// Start again with a new body.
    pub respawn: bool,
    /// Walk through walls. For debugging: servers ignore this from others.
    pub noclip: bool,
    /// No enemy sees or hears them. For debugging, like `noclip`.
    pub unnoticed: bool,
    /// Go to another biome. For debugging, like `noclip`.
    pub biome: Option<Biome>,
    /// Takes this part off the player, or puts it back. For debugging, like `noclip`.
    pub toggle_part: Option<u8>,
    /// Hits the wall or machine closest to the player this hard. For debugging, like `noclip`.
    pub wreck: Option<f32>,
    /// Hits the camera with this number, of the ship that the player is on. For debugging, like `noclip`.
    pub blind: Option<u8>,
    /// Throws the player this way, as an angle from where they look. For debugging.
    pub knock: Option<f32>,
    /// Puts another ship close to the player, see `World::place_for`. For debugging, like `noclip`.
    pub new_ship: Option<Box<Layout>>,
}

impl PlayerInput {
    /// Inputs come from other machines, so don't trust their ranges.
    pub(crate) fn sanitised(mut self) -> Self {
        if !self.movement.is_finite() {
            self.movement = Vec2::ZERO;
        }
        if !self.climb.is_finite() {
            self.climb = Vec2::ZERO;
        }
        self.turn = if self.turn.is_finite() { self.turn.clamp(-1.0, 1.0) } else { 0.0 };
        if !self.aim.is_finite() {
            self.aim = 0.0;
        }
        self.slope = if self.slope.is_finite() { self.slope.clamp(-5.0, 5.0) } else { 0.0 };
        self.sight = self.sight.and_then(Sight::sanitised);
        self
    }
}

/// Things that guns do besides shooting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GunNoise {
    /// Nothing left to shoot.
    Empty,
    /// Reloading begins.
    Reload,
    /// One of several shells went in.
    Shell,
    /// Ready again.
    Loaded,
}

/// Things that happened during a step, for the client to show.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Event {
    /// Positions are relative to what the shooter was standing on. Several bullets may leave at once.
    Shot {
        shooter: Entity,
        gun: Item,
        on: Entity,
        deck: usize,
        from: Vec3,
        dir: Vec3,
    },
    /// A bullet that was shot at `from` ended at `to`: in a part of someone, or in something solid.
    Hit {
        shooter: Entity,
        gun: Item,
        on: Entity,
        deck: usize,
        from: Vec3,
        to: Vec3,
        hit: Option<(Entity, usize)>,
    },
    Gun {
        person: Entity,
        noise: GunNoise,
    },
    /// Someone came down from a jump or a fall.
    Landed {
        person: Entity,
    },
    /// Someone hit something with a wrench. `done` means that it is as good as new.
    Repair {
        person: Entity,
        on: Entity,
        deck: usize,
        at: Vec3,
        done: bool,
    },
    /// A piece of wall or a machine was destroyed, maybe by someone.
    Broke {
        on: Entity,
        deck: usize,
        at: Vec3,
        by: Option<Entity>,
    },
    /// An automatic door started to open or to close. Someone made it open.
    Door {
        on: Entity,
        deck: usize,
        at: Vec3,
        opens: bool,
        by: Option<Entity>,
    },
    /// A ship hit something. `pos` is on its hull, in its frame, and `severity` is 0..1.
    Impact {
        ship: Entity,
        pos: Vec2,
        severity: f32,
    },
}
