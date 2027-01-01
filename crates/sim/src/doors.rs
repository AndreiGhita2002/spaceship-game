//! Hatches and doors of ships, and doors in streets: how they open, and what is in the way meanwhile.

use std::f32::consts::FRAC_PI_2;

use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::{Hatch, Slat};

/// Of the posts beside doors: half of how far they reach along the street, and how far they stick out of the walls.
pub(crate) const POST: Vec2 = Vec2::new(0.2, 0.14);
/// Of light doors: half of how thick each panel is, and how far they are from the middle, to slide past each other.
const PANEL: f32 = 0.03;
const PANELS_APART: f32 = 0.035;
/// How thick heavy doors are, and how much of that is between the posts while they are shut. They move out a bit while they
/// open. Then `SUNK` sticks out further than the posts, and the rest is beside the wall.
const DISK: f32 = 0.22;
const SUNK_SHUT: f32 = 0.16;
const SUNK: f32 = 0.08;
/// How much wider heavy doors are than the gap between the posts.
const RIM: f32 = 0.04;
/// In front of doors, people closer than this are in the way. A bit less than how close they get.
pub(crate) const IN_THE_WAY: f32 = 0.24;

/// Automatic doors don't close on anything this close, in metres.
pub(crate) const AUTOMATIC_BLOCKED: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum DoorStyle {
    /// Two panels that slide to the same side, one behind the other, like those of elevators. Quick.
    Light,
    /// Two halves that slide into both walls, after their lock has turned.
    Split,
    /// A disk that turns to unlock, and then slowly swings open.
    Heavy,
}

impl DoorStyle {
    pub const ALL: [Self; 3] = [Self::Light, Self::Split, Self::Heavy];

    /// The part of the time that it takes to unlock, and when anything else starts to move.
    fn unlocking(self) -> [f32; 2] {
        match self {
            Self::Light => [0.0, 0.0],
            Self::Split => [0.3, 0.3],
            // It takes a moment until something so heavy moves.
            Self::Heavy => [0.275, 0.37],
        }
    }

    /// People fit through when it is this far open.
    fn wide_enough(self) -> f32 {
        match self {
            Self::Light | Self::Split => 0.75,
            Self::Heavy => 0.85,
        }
    }
}

/// A door across a street, between two posts.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StreetDoor {
    /// Where nobody gets through while it is shut. Its `along` goes from wall to wall: light doors slide that way, and
    /// heavy ones swing to the left of it, with their hinge at its start.
    pub shape: Slat,
    pub style: DoorStyle,
}

impl StreetDoor {
    /// On both sides, against the walls.
    pub fn posts(&self) -> [Slat; 2] {
        let shape = self.shape;
        [-1.0, 1.0].map(|side| Slat {
            middle: shape.middle + shape.along * (shape.half.x - POST.y * 0.5) * side,
            half: Vec2::new(POST.y * 0.5, POST.x),
            ..shape
        })
    }

    /// How wide a heavy one is.
    fn disk(&self) -> f32 {
        (self.shape.half.x - POST.y) * 2.0 + RIM
    }

    /// How far it swings out, from the end of its posts.
    pub(crate) fn swing(&self) -> f32 {
        if self.style == DoorStyle::Heavy { self.disk() } else { 0.0 }
    }

    /// All the places that any of it can be in while it opens.
    pub fn reach(&self) -> Slat {
        self.shape.grow(POST.x + DISK + self.swing())
    }

    /// How far it or its posts are in the way on each side while it is open, from the walls.
    pub(crate) fn beside(&self) -> f32 {
        if self.style == DoorStyle::Heavy { POST.y + SUNK } else { POST.y }
    }

    /// Its parts, when it is this far open.
    fn parts(&self, apart: f32) -> [Option<Slat>; 2] {
        let Self { shape, style } = *self;
        // From one place along it to another, both from -1 to 1.
        let part = |from: f32, to: f32, off: f32, thick: f32| {
            let middle = shape.middle
                + shape.along * shape.half.x * (from + to) * 0.5
                + shape.along.perp() * off;
            let half = Vec2::new(shape.half.x * (to - from) * 0.5, thick);
            (half.x > 1e-3).then_some(Slat { middle, half, ..shape })
        };
        match style {
            // The first one has twice as far to go. They overlap, so that nobody sees through between them. What is
            // inside the wall doesn't matter.
            DoorStyle::Light => [
                part(apart * 2.0 - 1.0, (apart * 2.0 + 0.1).min(1.0), PANELS_APART, PANEL),
                part(apart, 1.0, -PANELS_APART, PANEL),
            ],
            // Also a bit over each other.
            DoorStyle::Split => {
                [part(-1.0, 0.01 - apart, 0.0, shape.half.y), part(apart, 1.0, 0.0, shape.half.y)]
            }
            DoorStyle::Heavy => {
                let width = self.disk();
                let hinge = shape.middle - shape.along * width * 0.5 + shape.along.perp() * POST.x;
                let along = Vec2::from_angle(apart * FRAC_PI_2).rotate(shape.along);
                let sunk = SUNK_SHUT + (SUNK - SUNK_SHUT) * apart;
                let middle = hinge + along * width * 0.5 + along.perp() * (DISK * 0.5 - sunk);
                [Some(Slat { middle, along, half: Vec2::new(width, DISK) * 0.5 }), None]
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum DoorKind {
    /// Folds down to become a ramp.
    Hatch(Hatch),
    /// Inside of ships. Two panels slide into the walls for everyone who comes close. It is only in the way of sight,
    /// bullets and noises, never of walking, so that nobody gets stuck.
    Automatic(Slat),
    Street(StreetDoor),
}

impl DoorKind {
    /// The gap in the wall, or all of the door when it is shut.
    pub fn shape(&self) -> Slat {
        match self {
            Self::Hatch(hatch) => hatch.rect.into(),
            Self::Automatic(shape) => *shape,
            Self::Street(door) => door.shape,
        }
    }

    /// Seconds to open or close.
    pub fn time(&self) -> f32 {
        match self {
            Self::Hatch(_) => 1.2,
            // Even those who run must not get there before it is open.
            Self::Automatic(_) => 0.3,
            Self::Street(door) => match door.style {
                DoorStyle::Light => 0.6,
                DoorStyle::Split => 1.0,
                DoorStyle::Heavy => 4.0,
            },
        }
    }

    /// From how far away people can use it, or make it open if it does that by itself. Hatches can also be worked from the other side of a gap.
    pub fn range(&self) -> f32 {
        match self {
            Self::Hatch(_) => 2.6,
            Self::Automatic(_) => 1.5,
            Self::Street(_) => 1.6,
        }
    }
}

/// Everything that opens and closes: hatches, doors on ships, and doors in streets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Door {
    pub kind: DoorKind,
    /// Its number in the navmesh, or for automatic ones among those of all decks. See `gate`.
    pub number: u32,
    /// Is it opening or open, or closing or closed?
    pub opening: bool,
    /// 0 is closed, 1 is open.
    pub open: f32,
}

impl Door {
    pub fn new(kind: DoorKind, number: u32) -> Self {
        Self { kind, number, opening: false, open: 0.0 }
    }

    /// Its number in the navmesh, if people can't always walk through.
    pub fn gate(&self) -> Option<u32> {
        (!self.is_automatic()).then_some(self.number)
    }

    /// Nobody uses these, they open by themselves.
    pub fn is_automatic(&self) -> bool {
        matches!(self.kind, DoorKind::Automatic(_))
    }

    fn unlocking(&self) -> [f32; 2] {
        match self.kind {
            DoorKind::Hatch(_) | DoorKind::Automatic(_) => [0.0, 0.0],
            DoorKind::Street(door) => door.style.unlocking(),
        }
    }

    /// 0..1: how far its lock has turned.
    pub fn unlocked(&self) -> f32 {
        let [time, _] = self.unlocking();
        if time > 0.0 { (self.open / time).min(1.0) } else { f32::from(self.open > 0.0) }
    }

    /// 0..1: how far it has moved, after it is unlocked.
    pub fn apart(&self) -> f32 {
        let [_, start] = self.unlocking();
        let moved = ((self.open - start) / (1.0 - start)).clamp(0.0, 1.0);
        moved * moved * (3.0 - 2.0 * moved)
    }

    pub fn lets_through(&self) -> bool {
        match self.kind {
            DoorKind::Hatch(_) => self.open >= 1.0,
            DoorKind::Automatic(_) => true,
            DoorKind::Street(door) => self.apart() >= door.style.wide_enough(),
        }
    }

    /// What is in the way of sight and bullets now.
    pub fn solid(&self) -> impl Iterator<Item = Slat> + use<> {
        self.parts().into_iter().flatten()
    }

    pub(crate) fn parts(&self) -> [Option<Slat>; 2] {
        match self.kind {
            DoorKind::Hatch(hatch) => [(self.open < 0.35).then(|| hatch.rect.into()), None],
            DoorKind::Automatic(shape) => {
                let half = shape.half.x * 0.5 * (1.0 - self.open);
                [-1.0, 1.0].map(|side| {
                    let middle = shape.middle + shape.along * (shape.half.x - half) * side;
                    let half = Vec2::new(half, shape.half.y);
                    (half.x > 1e-3).then_some(Slat { middle, half, ..shape })
                })
            }
            DoorKind::Street(door) => door.parts(self.apart()),
        }
    }

    /// Of a heavy door: where it has swung to. People can't walk through it there either.
    pub fn leaf(&self) -> Option<Slat> {
        match self.kind {
            DoorKind::Street(StreetDoor { style: DoorStyle::Heavy, .. }) => self.solid().next(),
            _ => None,
        }
    }

    /// Where nobody may be while it closes.
    pub fn passage(&self) -> Slat {
        match self.kind {
            DoorKind::Hatch(hatch) => hatch.passage().into(),
            DoorKind::Automatic(shape) => shape.grow(AUTOMATIC_BLOCKED),
            DoorKind::Street(StreetDoor { shape, .. }) => {
                Slat { half: shape.half + Vec2::new(0.0, IN_THE_WAY), ..shape }
            }
        }
    }
}
