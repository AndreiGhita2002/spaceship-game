use std::collections::BTreeMap;

use glam::{Vec2, vec2};
use serde::{Deserialize, Serialize};

use crate::{DT, Ship, ShipLayout, StationKind, geom::ray_circle};

const WALK_SPEED: f32 = 4.0;
const NPC_SPEED: f32 = 1.5;
const INTERACT_RANGE: f32 = 1.6;
const GUN_DAMAGE: f32 = 20.0;
const GUN_RANGE: f32 = 60.0;
const GUN_COOLDOWN_TICKS: u64 = 12;

pub const INVENTORY_SLOTS: usize = 5;

/// A connected person. Stable across deaths, unlike their entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PlayerId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EntityId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Item {
    Wrench,
    Gun,
    Scanner,
    Medkit,
    Flare,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Crew {
    pub inventory: [Option<Item>; INVENTORY_SLOTS],
    pub selected: Option<usize>,
    /// First tick at which the gun can fire again.
    pub gun_ready_at: u64,
}

impl Crew {
    pub fn held(&self) -> Option<Item> {
        self.selected.and_then(|slot| self.inventory[slot])
    }
}

/// Walks back and forth between two points.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Npc {
    pub patrol: [Vec2; 2],
    pub target: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum EntityKind {
    Crew(Crew),
    Npc(Npc),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entity {
    pub pos: Vec2,
    /// Index into `ShipLayout::decks`.
    pub deck: usize,
    /// Angle from +X.
    pub facing: f32,
    pub radius: f32,
    pub health: f32,
    pub max_health: f32,
    pub kind: EntityKind,
}

impl Entity {
    /// The dead stay in the world as corpses.
    pub fn alive(&self) -> bool {
        self.health > 0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SlotChange {
    Select(usize),
    Deselect,
}

/// Everything a player can ask for in one tick. This is what clients will send.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlayerInput {
    /// Walking direction, or ship controls while piloting.
    pub movement: Vec2,
    pub aim: f32,
    pub fire: bool,
    /// True only on the tick the key was pressed.
    pub interact: bool,
    pub slot: Option<SlotChange>,
}

/// Things that happened during a step, for the client to show.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Event {
    Shot { deck: usize, from: Vec2, to: Vec2, hit: Option<EntityId> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct World {
    pub tick: u64,
    pub seed: u64,
    pub ship: Ship,
    pub layout: ShipLayout,
    pub entities: BTreeMap<EntityId, Entity>,
    pub players: BTreeMap<PlayerId, EntityId>,
    /// Whoever is at the helm.
    pub pilot: Option<EntityId>,
    next_entity: u32,
}

impl World {
    pub fn demo(seed: u64) -> Self {
        let mut world = Self {
            tick: 0,
            seed,
            ship: Ship::default(),
            layout: ShipLayout::demo(),
            entities: BTreeMap::new(),
            players: BTreeMap::new(),
            pilot: None,
            next_entity: 0,
        };
        let patrol = [vec2(2.6, -3.0), vec2(2.6, 3.6)];
        world.spawn(Entity {
            pos: patrol[0],
            deck: 0,
            facing: 0.0,
            radius: 0.4,
            health: 100.0,
            max_health: 100.0,
            kind: EntityKind::Npc(Npc { patrol, target: 1 }),
        });
        world
    }

    fn spawn(&mut self, entity: Entity) -> EntityId {
        let id = EntityId(self.next_entity);
        self.next_entity += 1;
        self.entities.insert(id, entity);
        id
    }

    pub fn add_player(&mut self, player: PlayerId) -> EntityId {
        use Item::*;
        let id = self.spawn(Entity {
            pos: vec2(0.0, 6.5),
            deck: 0,
            facing: std::f32::consts::FRAC_PI_2,
            radius: 0.35,
            health: 100.0,
            max_health: 100.0,
            kind: EntityKind::Crew(Crew {
                inventory: [Wrench, Gun, Scanner, Medkit, Flare].map(Some),
                selected: None,
                gun_ready_at: 0,
            }),
        });
        self.players.insert(player, id);
        id
    }

    /// The station this entity would use if it interacted now.
    pub fn station_in_reach(&self, id: EntityId) -> Option<StationKind> {
        let Entity { pos, deck, .. } = *self.entities.get(&id)?;
        self.layout.decks[deck]
            .stations
            .iter()
            .filter(|s| s.pos.distance(pos) <= INTERACT_RANGE)
            .min_by(|a, b| a.pos.distance(pos).total_cmp(&b.pos.distance(pos)))
            .map(|s| s.kind)
    }

    /// Advances the world by one tick. Players without an input stand still.
    pub fn step(&mut self, inputs: &BTreeMap<PlayerId, PlayerInput>) -> Vec<Event> {
        let mut events = Vec::new();
        let mut helm = Vec2::ZERO;

        for (player, id) in self.players.clone() {
            if let Some(input) = inputs.get(&player)
                && self.entities[&id].alive()
            {
                self.step_player(id, &sanitise(*input), &mut helm, &mut events);
            }
        }
        for entity in self.entities.values_mut().filter(|e| e.alive()) {
            step_npc(entity);
        }
        self.ship.step(helm);
        self.tick += 1;
        events
    }

    fn step_player(
        &mut self,
        id: EntityId,
        input: &PlayerInput,
        helm: &mut Vec2,
        events: &mut Vec<Event>,
    ) {
        if input.interact {
            if self.pilot == Some(id) {
                self.pilot = None;
            } else if self.pilot.is_none() && self.station_in_reach(id) == Some(StationKind::Helm) {
                self.pilot = Some(id);
            }
        }
        let piloting = self.pilot == Some(id);

        let entity = self.entities.get_mut(&id).expect("player has an entity");
        entity.facing = input.aim;
        if piloting {
            *helm = input.movement.clamp(Vec2::NEG_ONE, Vec2::ONE);
        } else {
            let walk = input.movement.clamp_length_max(1.0) * WALK_SPEED * DT;
            let deck = &self.layout.decks[entity.deck];
            entity.pos = deck.collide(entity.pos + walk, entity.radius);
            entity.deck = self.layout.deck_after_move(entity.deck, entity.pos);
        }

        let (deck, origin) = (entity.deck, entity.pos);
        let EntityKind::Crew(crew) = &mut entity.kind else { return };
        match input.slot {
            Some(SlotChange::Select(slot)) if slot < INVENTORY_SLOTS => crew.selected = Some(slot),
            Some(SlotChange::Deselect) => crew.selected = None,
            _ => {}
        }
        let can_fire = crew.held() == Some(Item::Gun) && self.tick >= crew.gun_ready_at;
        if input.fire && can_fire && !piloting {
            crew.gun_ready_at = self.tick + GUN_COOLDOWN_TICKS;
            events.push(self.shoot(id, deck, origin, Vec2::from_angle(input.aim)));
        }
    }

    fn shoot(&mut self, shooter: EntityId, deck: usize, from: Vec2, dir: Vec2) -> Event {
        let wall =
            self.layout.decks[deck].raycast(from, dir, GUN_RANGE, |kind| kind.blocks_shots());
        let target = self
            .entities
            .iter_mut()
            .filter(|(id, e)| **id != shooter && e.deck == deck && e.alive())
            .filter_map(|(id, e)| Some((ray_circle(from, dir, e.pos, e.radius)?, *id, e)))
            .filter(|(dist, ..)| *dist < wall)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let (dist, hit) = match target {
            Some((dist, id, entity)) => {
                entity.health = (entity.health - GUN_DAMAGE).max(0.0);
                (dist, Some(id))
            }
            None => (wall, None),
        };
        Event::Shot { deck, from, to: from + dir * dist, hit }
    }
}

/// Inputs will come from other machines, so don't trust their ranges.
fn sanitise(mut input: PlayerInput) -> PlayerInput {
    if !input.movement.is_finite() {
        input.movement = Vec2::ZERO;
    }
    if !input.aim.is_finite() {
        input.aim = 0.0;
    }
    input
}

fn step_npc(entity: &mut Entity) {
    let EntityKind::Npc(npc) = &mut entity.kind else { return };
    let to_target = npc.patrol[npc.target] - entity.pos;
    let stride = NPC_SPEED * DT;
    if to_target.length() <= stride {
        entity.pos = npc.patrol[npc.target];
        npc.target = 1 - npc.target;
    } else {
        entity.pos += to_target.normalize() * stride;
        entity.facing = to_target.to_angle();
    }
}
