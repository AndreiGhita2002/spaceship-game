//! What bodies are made of. Nothing here or in the systems knows about any particular creature:
//! those are only data, in `creatures.rs`.

use std::{ops::Deref, sync::Arc};

use engine::PlayerId;
use glam::{Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::{Climb, Senses};

/// Describes a kind of body. Positions are of the body at rest: x is forward, y is to its left, and
/// z is up from the floor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BodyPlan {
    pub name: String,
    /// The first one is the root, which everything else hangs on. Parents come before what is
    /// attached to them.
    pub parts: Vec<PartPlan>,
    /// Ways to move, from needing the most legs to needing none.
    pub stances: Vec<Stance>,
    pub crouch: Crouch,
    /// How the dead lie.
    pub dead: Posture,
    /// Metres per second.
    pub speed: f32,
    /// How quickly it reaches that speed, and stops, in metres per second squared.
    pub accel: f32,
    /// How far the legs can turn away from where it faces, in radians.
    pub twist: f32,
    /// How it lies when knocked down, face down. Seconds to get up from there.
    pub prone: Posture,
    pub rise_time: f32,
    /// How fast it throws itself forward out of a jump, in metres per second.
    pub lunge: f32,
    /// How fast it leaves the floor when it jumps.
    pub jump: f32,
    pub climbing: Climbing,
    pub senses: Senses,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PartPlan {
    pub name: String,
    /// Severed parts fit wherever a part of the same kind is missing.
    pub kind: String,
    pub parent: Option<usize>,
    pub role: Role,
    /// Where it is attached.
    pub joint: Vec3,
    /// Its other end.
    pub tip: Vec3,
    /// From the joint to the tip. If there is more than one, they bend.
    pub bones: Vec<Bone>,
    /// Which way the middle of the bones sticks out when they bend.
    pub bend: Vec3,
    /// Size of what is at the tip, like a foot. May be zero.
    pub end: Vec3,
    /// Only limbs of the same group are in the air at the same time while walking.
    pub group: u8,
    pub health: f32,
    /// What every hit loses, see `after_armour`.
    pub armour: f32,
    /// Is losing it fatal?
    pub vital: bool,
}

impl PartPlan {
    /// When stretched.
    pub fn length(&self) -> f32 {
        self.bones.iter().map(|bone| bone.length).sum()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    /// Moves with what it is attached to.
    Rigid,
    Leg,
    /// Holds things, and can crawl.
    Arm,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bone {
    pub length: f32,
    /// Forward and sideways, when it points up.
    pub width: Vec2,
}

/// How the root is held.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Posture {
    /// Of the joint of the root, above the floor.
    pub height: f32,
    /// Leaning forward, in radians.
    pub pitch: f32,
}

/// A way to move. Limbs stay where they are on the floor, and step when they are too far from where
/// they belong.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stance {
    /// Takes at least this many.
    pub legs: usize,
    /// What it steps with.
    pub limbs: Role,
    pub posture: Posture,
    /// Compared to `BodyPlan::speed`.
    pub speed: f32,
    /// Compared to `BodyPlan::jump`.
    pub jump: f32,
    /// Seconds that a limb is in the air.
    pub step_time: f32,
    /// How far the body moves while a limb stands, in metres. Half of it is how far limbs reach ahead
    /// and behind. If that takes less time than a step, all limbs are in the air for a moment: running.
    pub stride: f32,
    /// How high the limb is lifted, and how much the body goes up with it.
    pub lift: f32,
    pub hop: f32,
    /// Leaning towards where it goes, in radians for each metre per second.
    pub lean: f32,
    /// How much steps push the body, 0..1: it goes faster right after pushing off, and can't change its
    /// speed as well while no limb is on the floor.
    pub push: f32,
    /// How far limbs may be from where they belong when standing still.
    pub slack: f32,
}

/// How a body holds on to walls.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Climbing {
    /// With all limbs, in metres per second.
    pub speed: f32,
    /// Facing the wall. The height is above where the lowest limbs hold on.
    pub posture: Posture,
}

/// Changes to any stance.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Crouch {
    /// Compared to standing.
    pub height: f32,
    pub speed: f32,
    /// Added.
    pub pitch: f32,
}

impl BodyPlan {
    pub fn root(&self) -> &PartPlan {
        &self.parts[0]
    }

    /// The part and everything attached to it, in order.
    pub fn branch(&self, part: usize) -> Vec<usize> {
        let mut branch = vec![part];
        for (i, plan) in self.parts.iter().enumerate().skip(part + 1) {
            if plan.parent.is_some_and(|parent| branch.contains(&parent)) {
                branch.push(i);
            }
        }
        branch
    }

    /// Nothing of it is further away than this from its middle, however it lies or stands, in metres.
    pub(crate) fn reach(&self) -> f32 {
        let far = |part: &PartPlan| {
            let bones: f32 =
                part.bones.iter().map(|bone| bone.length + bone.width.max_element()).sum();
            part.joint.truncate().length() + bones.max(part.joint.distance(part.tip))
        };
        self.parts.iter().map(far).fold(0.0, f32::max) + 0.8
    }

    pub fn part(&self, name: &str) -> Option<usize> {
        self.parts.iter().position(|part| part.name == name)
    }

    /// How it moves with the limbs that are left.
    pub fn stance(&self, parts: &Parts) -> &Stance {
        let legs = parts.count(self, Role::Leg);
        let last = self.stances.last().expect("every body can move somehow");
        self.stances.iter().find(|stance| legs >= stance.legs).unwrap_or(last)
    }

    /// Mistakes in the description, if any.
    pub fn problem(&self) -> Option<String> {
        if self.parts.first().is_none_or(|root| root.parent.is_some() || !root.vital) {
            return Some("the first part must be the root, and vital".into());
        }
        if self.stances.last().is_none_or(|stance| stance.legs > 0) {
            return Some("there is no way to move without legs".into());
        }
        if !self.stances.is_sorted_by(|a, b| a.legs > b.legs) {
            return Some("stances must go from many legs to few".into());
        }
        self.parts.iter().enumerate().find_map(|(i, part)| {
            let length: f32 = part.bones.iter().map(|bone| bone.length).sum();
            let distance = part.joint.distance(part.tip);
            let wrong = if i > 0 && part.parent.is_none_or(|parent| parent >= i) {
                "must come after its parent"
            } else if part.bones.is_empty() || part.health <= 0.0 {
                "needs bones and health"
            } else if part.role == Role::Rigid && (length - distance).abs() > 0.01 {
                "can't bend, so its bones must reach exactly from the joint to the tip"
            } else if length < distance {
                "has bones that are too short"
            } else {
                return None;
            };
            Some(format!("{} {wrong}", part.name))
        })
    }
}

/// Which kind of body it is. Never changes, so all copies of the world share it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Anatomy(Arc<BodyPlan>);

impl Anatomy {
    pub fn new(plan: BodyPlan) -> Self {
        debug_assert_eq!(plan.problem(), None);
        Self(Arc::new(plan))
    }
}

impl From<BodyPlan> for Anatomy {
    fn from(plan: BodyPlan) -> Self {
        Self::new(plan)
    }
}

impl Deref for Anatomy {
    type Target = BodyPlan;

    fn deref(&self) -> &BodyPlan {
        &self.0
    }
}

impl PartialEq for Anatomy {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

/// The health of each part in the plan, or `None` if it isn't there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Parts(pub Vec<Option<f32>>);

impl Parts {
    pub fn whole(plan: &BodyPlan) -> Self {
        Self(plan.parts.iter().map(|part| Some(part.health)).collect())
    }

    pub fn has(&self, part: usize) -> bool {
        self.0.get(part).is_some_and(Option::is_some)
    }

    pub fn count(&self, plan: &BodyPlan, role: Role) -> usize {
        plan.parts.iter().zip(&self.0).filter(|(p, now)| p.role == role && now.is_some()).count()
    }

    /// The dead stay in the world as corpses.
    pub fn alive(&self, plan: &BodyPlan) -> bool {
        self.life(plan) > 0.0
    }

    /// 0..1, how healthy the worst vital part is.
    pub fn life(&self, plan: &BodyPlan) -> f32 {
        let vital = plan.parts.iter().zip(&self.0).filter(|(part, _)| part.vital);
        vital.map(|(part, now)| now.unwrap_or(0.0) / part.health).fold(1.0, f32::min)
    }
}

/// How a body moves.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Body {
    /// Angle from +X, relative to the frame it is on.
    pub facing: f32,
    /// Along the floor, relative to the frame.
    pub vel: Vec2,
    /// Which way the legs point, like `facing`. They turn towards where it walks.
    pub hips: f32,
    /// 0..1, how far it is in the cycle of all its steps. Only while moving.
    pub cycle: Option<f32>,
    /// Above the floor, while jumping.
    pub height: f32,
    pub rise: f32,
    pub crouching: bool,
    /// While this lasts, they have no control.
    pub tumble: Option<Tumble>,
    /// Holding on to a hull, outside.
    pub climb: Option<Climb>,
}

/// Being knocked down, from flying through the air until standing again.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tumble {
    pub phase: Phase,
    /// The tick at which the phase started.
    pub since: u64,
    /// On the back instead of face down.
    pub back: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Falling,
    /// Also sliding over the floor.
    Lying,
    Rising,
    /// Falling outside. Onto another floor if there is one, or else into the abyss, and nobody comes
    /// back from there.
    Lost,
}

impl Body {
    pub fn facing(facing: f32) -> Self {
        Self { facing, hips: facing, ..Default::default() }
    }

    pub fn in_air(&self) -> bool {
        self.climb.is_none() && (self.height > 0.0 || self.rise > 0.0 || self.is_lost())
    }

    /// Not on any floor, and nothing that is let go here stays.
    pub fn is_overboard(&self) -> bool {
        self.climb.is_some_and(|climb| !climb.inside) || self.is_lost()
    }

    /// Falling where there is no floor. The height then goes below 0.
    pub fn is_lost(&self) -> bool {
        self.tumble.is_some_and(|tumble| tumble.phase == Phase::Lost)
    }
}

/// Where a limb stands. While it steps, it moves from one place to the other.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Foot {
    pub from: Vec2,
    pub to: Vec2,
    /// The tick at which it started to move.
    pub since: u64,
    /// How many ticks the step takes.
    pub ticks: u8,
}

/// For each part, if it is on the floor. Positions are relative to the frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Feet(pub Vec<Option<Foot>>);

/// Limbs only change when they start a step, so sending those that did takes very little.
impl engine::Component for Feet {
    type Patch = Vec<(u8, Option<Foot>)>;

    fn diff(&self, old: &Self) -> Option<Self::Patch> {
        let both = self.0.iter().zip(&old.0).enumerate();
        let patch: Vec<_> = both
            .filter(|(_, (new, old))| new != old)
            .map(|(i, (new, _))| (i as u8, *new))
            .collect();
        (!patch.is_empty()).then_some(patch)
    }

    fn apply(&mut self, patch: Self::Patch) {
        for (part, foot) in patch {
            if let Some(old) = self.0.get_mut(usize::from(part)) {
                *old = foot;
            }
        }
    }
}

/// Something that came off a body. Its `Parts` are the ones that came off.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    /// The part that everything else here is attached to.
    pub root: usize,
    /// Which way it lies once it landed.
    pub facing: f32,
    /// How it was turned when it came off, as in `Piece::limbs`.
    pub turn: Quat,
    /// Slides until it lies still.
    pub vel: Vec2,
    /// The tick at which it was dropped, and from how high.
    pub since: u64,
    pub drop: f32,
    /// Whose it was.
    pub player: Option<PlayerId>,
    /// See `Crew::suit`.
    pub suit: Option<u8>,
}
