//! Walls and machines getting damaged and repaired. How bodies get hurt is in `limbs.rs`, but armour
//! works the same for everything.

use engine::{Entity, Join};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::{
    Block, DECK_HEIGHT, Frame, Layout, MachineKind, Place, Slat, Thing, World, climb::deck_at,
    input::Event,
};

/// What a crash as bad as possible does to what is right there, before armour.
const CRASH: f32 = 320.0;
/// How far crashes reach, in metres: at least, and how much more the worst ones do.
const CRASH_REACH: [f32; 2] = [1.2, 3.0];
/// How far wrenches reach from the middle of a body, in metres.
const WRENCH_RANGE: f32 = 1.7;
/// Of standing people, in metres.
const SHOULDERS: f32 = 1.4;
const CHEST: f32 = 1.0;

/// How much something takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Toughness {
    pub health: f32,
    pub armour: f32,
}

/// Every hit loses this much to armour. Weak ones do nothing at all.
pub fn after_armour(damage: f32, armour: f32) -> f32 {
    (damage - armour).max(0.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    /// Or only scratched.
    Whole,
    /// Walls have holes, and machines don't work well.
    Damaged,
    /// Walls are gone, and machines don't work.
    Destroyed,
}

impl Condition {
    /// `health` is 0..1.
    pub fn of(health: f32) -> Self {
        match health {
            ..=0.0 => Self::Destroyed,
            ..=0.5 => Self::Damaged,
            _ => Self::Whole,
        }
    }
}

/// How healthy the walls of a structure are, in the order of `Layout::segments`. Whole numbers in
/// bytes, as all of them are sent whenever one changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Walls(pub Vec<u8>);

impl Walls {
    pub fn whole(layout: &Layout) -> Self {
        Self(layout.segments().map(|(_, segment)| segment.toughness().health as u8).collect())
    }

    pub fn condition(&self, layout: &Layout, number: usize) -> Condition {
        let segment = layout.segments().nth(number);
        segment.map_or(Condition::Whole, |(_, segment)| self.of(number, segment.toughness()))
    }

    pub(crate) fn of(&self, number: usize, toughness: Toughness) -> Condition {
        let health = self.0.get(number).map_or(toughness.health, |health| f32::from(*health));
        Condition::of(health / toughness.health)
    }

    /// Of every segment, in order.
    pub fn conditions<'a>(&'a self, layout: &'a Layout) -> impl Iterator<Item = Condition> + 'a {
        layout.segments().enumerate().map(|(i, (_, segment))| self.of(i, segment.toughness()))
    }
}

/// An engine, a battery and so on.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Machine {
    pub kind: MachineKind,
    /// Relative to what it is on.
    pub shape: Slat,
    pub health: f32,
}

impl Machine {
    /// 0..1
    pub fn state(&self) -> f32 {
        self.health / self.kind.toughness().health
    }
}

/// Something that can be damaged and repaired.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Target {
    /// Which structure, and the number of the segment.
    Segment(Entity, usize),
    Machine(Entity),
}

impl World {
    /// Everything solid on a deck right now, except for hatches.
    pub fn blocks(&self, on: Entity, deck: usize) -> Vec<Block> {
        let layout = &self.entities.structures[on].layout;
        // There are none on roofs.
        let Some(floor) = layout.decks.get(deck) else { return Vec::new() };
        let first = layout.first_segment(deck);
        let walls = self.entities.walls.get(on);
        let segments = floor.segments.iter().enumerate().flat_map(|(i, segment)| {
            let condition = |walls: &Walls| walls.of(first + i, segment.toughness());
            segment.blocks(walls.map_or(Condition::Whole, condition))
        });
        segments.chain(floor.fixed()).collect()
    }

    pub fn toughness(&self, target: Target) -> Toughness {
        match target {
            Target::Segment(on, number) => {
                let mut segments = self.entities.structures[on].layout.segments();
                segments.nth(number).expect("there is one").1.toughness()
            }
            Target::Machine(machine) => self.entities.machines[machine].kind.toughness(),
        }
    }

    /// 0..1
    pub fn state(&self, target: Target) -> f32 {
        let health = match target {
            Target::Segment(on, number) => f32::from(self.entities.walls[on].0[number]),
            Target::Machine(machine) => self.entities.machines[machine].health,
        };
        health / self.toughness(target).health
    }

    /// 0..1, of all machines of a kind on a ship together. Without any it is as if they all work.
    pub fn working(&self, ship: Entity, kind: MachineKind) -> f32 {
        let machines = (&self.entities.machines, &self.entities.places).join();
        let states = machines
            .filter(|(_, (machine, place))| machine.kind == kind && place.on == ship)
            .map(|(_, (machine, _))| machine.state());
        let (sum, count) =
            states.fold((0.0, 0.0), |(sum, count), state| (sum + state, count + 1.0));
        if count > 0.0 { sum / count } else { 1.0 }
    }

    /// Everything that can be damaged: which deck of what it is on, and its shape there.
    fn targets(&self) -> impl Iterator<Item = (Target, Entity, usize, Slat)> + '_ {
        let structures = self.entities.structures.iter();
        let walls = structures.filter(|(on, _)| self.entities.walls.has(*on));
        let segments = walls.flat_map(|(on, structure)| {
            let segments = structure.layout.segments().enumerate();
            segments.map(move |(i, (deck, segment))| {
                (Target::Segment(on, i), on, deck, segment.shape())
            })
        });
        let machines = (&self.entities.machines, &self.entities.places).join();
        segments.chain(machines.map(|(entity, (machine, place))| {
            (Target::Machine(entity), place.on, place.deck, machine.shape)
        }))
    }

    /// What a bullet hit, if it can be damaged.
    pub(crate) fn struck(&self, on: Entity, deck: usize, what: Option<Thing>) -> Option<Target> {
        let target = match what? {
            Thing::Segment(number) => {
                self.entities.walls.has(on).then_some(Target::Segment(on, number))
            }
            Thing::Block(shape) => {
                let mut machines = (&self.entities.machines, &self.entities.places).join();
                let is_it = |(machine, place): (&Machine, &Place)| {
                    (place.on, place.deck, machine.shape) == (on, deck, shape)
                };
                machines.find(|(_, it)| is_it(*it)).map(|(entity, _)| Target::Machine(entity))
            }
            _ => None,
        };
        target.filter(|target| self.state(*target) > 0.0)
    }

    /// Damages something, and says so if that destroys it.
    pub fn damage(&mut self, target: Target, damage: f32, by: Option<Entity>) -> Option<Event> {
        let Toughness { armour, .. } = self.toughness(target);
        let damage = after_armour(damage, armour).round();
        let before = self.state(target);
        if damage <= 0.0 || before <= 0.0 {
            return None;
        }
        match target {
            Target::Segment(on, number) => {
                let health = &mut self.entities.walls[on].0[number];
                *health = (f32::from(*health) - damage).max(0.0) as u8;
            }
            Target::Machine(machine) => {
                let health = &mut self.entities.machines[machine].health;
                *health = (*health - damage).max(0.0);
            }
        }
        if self.state(target) > 0.0 {
            return None;
        }
        let (on, deck, middle) = self.whereabouts(target);
        Some(Event::Broke { on, deck, at: middle, by })
    }

    /// Relative to what it is on.
    pub fn shape(&self, target: Target) -> Slat {
        match target {
            Target::Segment(on, number) => {
                let mut segments = self.entities.structures[on].layout.segments();
                segments.nth(number).expect("there is one").1.shape()
            }
            Target::Machine(machine) => self.entities.machines[machine].shape,
        }
    }

    /// What it is on, which deck, and its middle.
    pub fn whereabouts(&self, target: Target) -> (Entity, usize, Vec3) {
        let (on, deck) = match target {
            Target::Segment(on, number) => {
                let mut segments = self.entities.structures[on].layout.segments();
                (on, segments.nth(number).expect("there is one").0)
            }
            Target::Machine(machine) => {
                let place = self.entities.places[machine];
                (place.on, place.deck)
            }
        };
        (on, deck, self.shape(target).middle.extend(Layout::deck_z(deck) + 0.7))
    }

    /// Something hit the hull of a ship, on all decks. `pos` is relative to it.
    pub(crate) fn crash(&mut self, ship: Entity, pos: Vec2, severity: f32) -> Vec<Event> {
        let reach = CRASH_REACH[0] + CRASH_REACH[1] * severity;
        let mut hit = Vec::new();
        let layout = &self.entities.structures[ship].layout;
        for (number, (_, segment)) in layout.segments().enumerate() {
            hit.push((Target::Segment(ship, number), segment.shape().distance(pos)));
        }
        let machines = (&self.entities.machines, &self.entities.places).join();
        for (entity, (machine, place)) in machines {
            if place.on == ship {
                hit.push((Target::Machine(entity), machine.shape.distance(pos)));
            }
        }
        let close = hit.into_iter().filter(|(_, distance)| *distance < reach);
        let close = close.map(|(target, distance)| (target, 1.0 - distance / reach));
        let close: Vec<_> = close.collect();
        close
            .into_iter()
            .filter_map(|(target, part)| self.damage(target, CRASH * severity * part, None))
            .collect()
    }

    /// What someone would repair now: something damaged in reach, the closest to where they point.
    /// `at` is relative to what they are on.
    pub fn repairable(&self, person: Entity, at: Vec2) -> Option<Target> {
        self.entities.places.get(person)?;
        if self.is_on_roof(person) || self.is_climbing(person) || self.is_dangling(person) {
            return self.repairable_outside(person, at);
        }
        self.within_reach(person, at, WRENCH_RANGE, |target| self.state(target) < 1.0)
    }

    /// The target closest to `at` of those up to `range` metres from someone, through walls but not through floors.
    /// `at` is relative to what they are on.
    fn within_reach(
        &self,
        person: Entity,
        at: Vec2,
        range: f32,
        wanted: impl Fn(Target) -> bool,
    ) -> Option<Target> {
        let place = self.entities.places[person];
        let frames = &self.entities.frames;
        let [body, at] = [place.pos.extend(self.feet_z(person) + CHEST), at.extend(0.0)]
            .map(|at| frames[place.on].to_world(at));
        let mut space = None;
        let reached = self.targets().filter(|(target, on, deck, shape)| {
            let body = frames[*on].to_local(body);
            let floor = Layout::deck_z(*deck) + 0.05;
            let height = body.z.clamp(floor, floor + DECK_HEIGHT - 0.1);
            let near = shape.closest(body.truncate()).extend(height);
            near.distance(body) <= range && wanted(*target) && {
                let space = space.get_or_insert_with(|| self.space(&Frame::default()));
                space.floors(frames[*on].to_world(body), frames[*on].to_world(near)) == 0
            }
        });
        let away = |(_, on, _, shape): &(Target, Entity, usize, Slat)| {
            shape.distance(frames[*on].to_local(at).truncate())
        };
        reached.min_by(|a, b| away(a).total_cmp(&away(b))).map(|(target, ..)| target)
    }

    /// The same for those on the outside of a ship, who aren't really on a deck: whatever is close in any
    /// direction. Through the roof, they only reach the hull and what is on it.
    fn repairable_outside(&self, person: Entity, at: Vec2) -> Option<Target> {
        let place = self.entities.places[person];
        let feet = self.feet_z(person);
        let layout = &self.entities.structures[place.on].layout;
        let on_roof = self.is_on_roof(person);
        let segments = layout.segments().enumerate();
        let segments = segments.filter(|(_, (_, segment))| segment.hull || !on_roof);
        let segments = segments
            .map(|(i, (deck, segment))| (Target::Segment(place.on, i), deck, segment.shape()));
        let machines = (&self.entities.machines, &self.entities.places).join();
        let machines = machines
            .filter(|(_, (_, there))| there.on == place.on)
            .filter(|(_, (machine, _))| !on_roof || !layout.covers(machine.shape.middle))
            .map(|(entity, (machine, there))| (Target::Machine(entity), there.deck, machine.shape));
        let reached = segments.chain(machines).filter(|(target, deck, shape)| {
            let floor = Layout::deck_z(*deck);
            // From the feet to the shoulders.
            let gap = (floor - (feet + SHOULDERS)).max(feet - (floor + DECK_HEIGHT)).max(0.0);
            Vec2::new(shape.distance(place.pos), gap).length() <= WRENCH_RANGE
                && self.state(*target) < 1.0
        });
        // Those further up or down are only for when there is nothing else.
        let beside = deck_at(layout, feet);
        let effort = |(_, deck, shape): &(Target, usize, Slat)| {
            shape.distance(at) + if *deck == beside { 0.0 } else { 0.5 }
        };
        reached.min_by(|a, b| effort(a).total_cmp(&effort(b))).map(|(target, ..)| target)
    }

    /// Returns whether it is as good as new.
    pub(crate) fn repair(&mut self, target: Target, amount: f32) -> bool {
        let most = self.toughness(target).health;
        match target {
            Target::Segment(on, number) => {
                let health = &mut self.entities.walls[on].0[number];
                *health = (f32::from(*health) + amount).min(most) as u8;
            }
            Target::Machine(machine) => {
                let health = &mut self.entities.machines[machine].health;
                *health = (*health + amount).min(most);
            }
        }
        self.state(target) >= 1.0
    }

    /// Damages a camera of the ship that someone is on. For debugging. The third time destroys it.
    pub(crate) fn blind(&mut self, person: Entity, number: u8) -> Option<Event> {
        let on = self.entities.places[person].on;
        let kind = MachineKind::Camera(number);
        let (camera, _) = (&self.entities.machines, &self.entities.places)
            .join()
            .find(|(_, (machine, place))| machine.kind == kind && place.on == on)?;
        let Toughness { health, armour } = kind.toughness();
        self.damage(Target::Machine(camera), armour + (health / 3.0).ceil(), Some(person))
    }

    /// Damages what is closest to someone. For debugging.
    pub(crate) fn wreck(&mut self, person: Entity, damage: f32) -> Option<Event> {
        let at = self.entities.places[person].pos;
        let target = self.within_reach(person, at, 3.0, |target| self.state(target) > 0.0)?;
        self.damage(target, damage, Some(person))
    }
}
