use std::collections::BTreeMap;

use engine::{Entity, Join, PlayerId, Simulation};
use glam::{Vec2, Vec3, vec2};
use serde::{Deserialize, Serialize};

use crate::{
    Anatomy, Block, BlockKind, Body, BodyPlan, Crew, DECK_HEIGHT, Door, DoorKind, Entities,
    EntitiesPatch, Feet, Frame, Gates, HANDS, Item, Layout, Locker, Machine, MachineKind, Mind,
    NavPoint, Npc, Parts, Place, Printer, Radar, SectorNode, Ship, Shooting, Slat, Station,
    StationKind, StreetDoor, Structure, TICK_RATE, Tunnels, Turret, Walls, creatures, debris,
    doors::IN_THE_WAY,
    input::{Event, PlayerInput},
    layout::raycast,
    maze::Maze,
    megastructure::Biome,
    surroundings::{Slab, Surroundings},
    systems,
};

/// How many colours there are for `Crew::suit`.
pub const SUITS: u32 = 6;

/// Guards walk at this part of their speed, and rest this many seconds at each end of their way.
const GUARD_PACE: f32 = 0.32;
const GUARD_REST: f32 = 3.0;
const INTERACT_RANGE: f32 = 1.6;
/// Floors closer in height than this are on the same level: people see and shoot across.
const SAME_LEVEL: f32 = 1.0;
/// One can step between frames when their floors are this close in height.
const STEP_HEIGHT: f32 = 0.3;
/// How thick surfaces are, in metres.
const SURFACE_DEPTH: f32 = 1.0;

/// The whole state of the game.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct World {
    pub tick: u64,
    pub seed: u64,
    pub biome: Biome,
    /// Where players start.
    pub spawn: Place,
    /// The kind of body that players start with.
    pub crew: Anatomy,
    pub players: BTreeMap<PlayerId, Entity>,
    pub entities: Entities,
}

/// Something in reach that can be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Usable {
    Station(StationKind),
    Door,
    /// A severed part to pick up.
    Piece,
}

impl World {
    pub fn demo(seed: u64) -> Self {
        let mut entities = Entities::default();
        let ship = spawn_ship(&mut entities, Layout::demo(), Frame::default());
        let mut world = Self {
            tick: 0,
            seed,
            biome: Biome::default(),
            spawn: Place { on: ship, deck: 0, pos: vec2(0.0, 6.5) },
            crew: Anatomy::new(creatures::human()),
            players: BTreeMap::new(),
            entities,
        };
        world.add_debris();
        world.add_scenery();
        world
    }

    /// A living body.
    pub fn add_body(&mut self, plan: impl Into<Anatomy>, place: Place, facing: f32) -> Entity {
        let plan = plan.into();
        let entity = self.entities.spawn();
        self.entities.insert(entity, place);
        self.entities.insert(entity, Parts::whole(&plan));
        self.entities.insert(entity, Feet(vec![None; plan.parts.len()]));
        self.entities.insert(entity, Body::facing(facing));
        self.entities.insert(entity, plan);
        entity
    }

    /// Someone who walks back and forth. `pace` is compared to how fast that body can go.
    pub fn add_npc(
        &mut self,
        plan: BodyPlan,
        on: Entity,
        patrol: [NavPoint; 2],
        pace: f32,
    ) -> Entity {
        let NavPoint { deck, pos } = patrol[0];
        let npc = self.add_body(plan, Place { on, deck, pos }, 0.0);
        let path = Vec::new();
        self.entities.insert(npc, Npc { patrol, target: 1, path, pace, rest: 0.0, rests_until: 0 });
        npc
    }

    /// A new body for a player, with everything they need. They leave the old one, if any.
    pub(crate) fn add_crew(&mut self, player: PlayerId, place: Place, suit: u8) {
        use Item::*;
        let person = self.add_body(self.crew.clone(), place, std::f32::consts::FRAC_PI_2);
        let inventory = [None, Some(Pistol), Some(Rifle), Some(Shotgun), Some(Wrench)];
        let shooting = Shooting::full(&inventory);
        let selected = HANDS;
        self.entities.insert(
            person,
            Crew { player: Some(player), suit, inventory, selected, carrying: None, shooting },
        );
        self.players.insert(player, person);
    }

    /// Someone who guards a place with a gun, and attacks players.
    pub fn add_guard(
        &mut self,
        plan: BodyPlan,
        on: Entity,
        patrol: [NavPoint; 2],
        gun: Item,
    ) -> Entity {
        let guard = self.add_npc(plan, on, patrol, GUARD_PACE);
        self.entities.npcs[guard].rest = GUARD_REST;
        let inventory = [None, Some(gun), None, None, None];
        let shooting = Shooting::full(&inventory);
        let crew = Crew { player: None, suit: 0, inventory, selected: 1, carrying: None, shooting };
        self.entities.insert(guard, crew);
        self.entities.insert(guard, Mind::default());
        guard
    }

    /// Gives a player a new body where they started. The old one disappears.
    pub fn respawn(&mut self, player: PlayerId) {
        self.leave(player);
        self.join(player);
    }

    /// Another ship, with nobody aboard.
    pub fn add_ship(&mut self, layout: Layout, frame: Frame) -> Entity {
        spawn_ship(&mut self.entities, layout, frame)
    }

    fn add_debris(&mut self) {
        for piece in debris::field(self.seed) {
            let entity = self.entities.spawn();
            self.entities.insert(entity, piece);
        }
    }

    /// The sector that everything around the ships belongs to.
    pub fn sector(&self) -> SectorNode {
        SectorNode { seed: self.seed, biome: self.biome, depth: 0 }
    }

    /// The obstacles and surfaces of the biome.
    fn add_scenery(&mut self) {
        for column in self.biome.columns() {
            let entity = self.entities.spawn();
            self.entities.insert(entity, column);
        }
        let plan = self.sector().plan();
        for obstacle in plan.obstacles {
            let entity = self.entities.spawn();
            self.entities.insert(entity, obstacle);
        }
        for (frame, layout) in self.sector().floors() {
            let floor = self.entities.spawn();
            self.entities.insert(floor, frame);
            self.entities.insert(floor, Walls::whole(&layout));
            for (gate, door) in layout.burrow.iter().flat_map(|b| &b.doors).enumerate() {
                let kind = DoorKind::Street(*door);
                let door = self.entities.spawn();
                self.entities.insert(door, Place { on: floor, deck: 0, pos: kind.shape().middle });
                self.entities.insert(door, Door::new(kind, gate as u16));
            }
            self.entities.insert(floor, Structure::new(layout));
        }
        let Some(frame) = self.biome.landing() else { return };
        let landing = self.entities.spawn();
        self.entities.insert(landing, frame);
        let mut maze = Maze::new(self.seed, Layout::MAZE, Layout::MAZE_WIDTH);
        let layout = Layout::landing(&maze);
        self.entities.insert(landing, Walls::whole(&layout));
        self.entities.insert(landing, Structure::new(layout));
        let guns = [Item::Pistol, Item::Rifle, Item::Shotgun];
        for (patrol, gun) in maze.patrols().into_iter().zip(guns.into_iter().cycle()) {
            let patrol = patrol.map(|pos| NavPoint { deck: 0, pos });
            self.add_guard(creatures::human(), landing, patrol, gun);
        }
    }

    /// Removes a surface or a ship. Players on it start again, and everything else there is gone.
    pub fn remove(&mut self, structure: Entity) {
        let Self { entities, spawn, .. } = self;
        entities.despawn(structure);
        let there = entities.places.iter().filter(|(_, place)| place.on == structure);
        for entity in there.map(|(entity, _)| entity).collect::<Vec<_>>() {
            match entities.crews.get(entity).is_some_and(|crew| crew.player.is_some()) {
                true => entities.places[entity] = *spawn,
                false => entities.despawn(entity),
            }
        }
    }

    /// Replaces the surroundings of the ships.
    pub fn change_biome(&mut self, biome: Biome) {
        let columns: Vec<Entity> =
            self.entities.columns.entities().chain(self.entities.obstacles.entities()).collect();
        let surfaces: Vec<Entity> = self.surfaces().collect();
        let had_debris = std::mem::replace(&mut self.biome, biome).rules().debris;
        self.add_scenery();
        if !biome.rules().debris {
            self.entities.debris = Default::default();
        } else if !had_debris {
            self.add_debris();
        }
        columns.into_iter().for_each(|column| self.entities.despawn(column));
        surfaces.into_iter().for_each(|surface| self.remove(surface));
        self.entities.radars.values_mut().for_each(Radar::forget_echoes);
    }

    /// Everything with a structure that isn't a ship.
    pub fn surfaces(&self) -> impl Iterator<Item = Entity> + '_ {
        self.entities.structures.entities().filter(|entity| !self.entities.ships.has(*entity))
    }

    pub fn player(&self, player: PlayerId) -> Option<Entity> {
        self.players.get(&player).copied()
    }

    /// Height of the floor someone stands on, in the world.
    pub fn floor_z(&self, place: Place) -> f32 {
        let height = self.entities.structures[place.on].nav.height(place.point());
        self.entities.frames[place.on].pos.z + height
    }

    /// Feet, in the world.
    pub fn position(&self, place: Place) -> Vec3 {
        let height = self.entities.structures[place.on].nav.height(place.point());
        self.entities.frames[place.on].to_world(place.pos.extend(height))
    }

    /// Height of a deck, in the world.
    fn level_z(&self, on: Entity, deck: usize) -> f32 {
        self.entities.frames[on].pos.z + Layout::deck_z(deck)
    }

    pub fn same_level(&self, a: Place, b: Place) -> bool {
        (self.level_z(a.on, a.deck) - self.level_z(b.on, b.deck)).abs() < SAME_LEVEL
    }

    /// The hatches and doors of a structure that can be walked through, and the walls that are gone.
    pub fn gates(&self, on: Entity) -> Gates {
        let mut gates = Gates::CLOSED;
        for (_, (door, place)) in (&self.entities.doors, &self.entities.places).join() {
            if place.on == on && door.lets_through() {
                gates.open(door.gate);
            }
        }
        if let Some(walls) = self.entities.walls.get(on) {
            for (number, _) in walls.0.iter().enumerate().filter(|(_, health)| **health == 0) {
                gates.open(number as u16);
            }
        }
        gates
    }

    /// Where someone gets to by walking. Where the floor ends, they step over to another one if
    /// there is one, for example from a ramp onto a surface. From then on they move with that one.
    pub fn walk(&self, from: Place, step: Vec2) -> Place {
        let structure = &self.entities.structures[from.on];
        let doors = (&self.entities.doors, &self.entities.places).join();
        let there = doors.filter(|(_, (_, place))| place.on == from.on);
        let leaves: Vec<Slat> = there.filter_map(|(_, (door, _))| door.leaf()).collect();
        let to =
            from.at(structure.nav.walk_around(from.point(), step, self.gates(from.on), &leaves));
        let goal = from.pos + step;
        if to.pos.distance(goal) < 1e-3 {
            return to;
        }
        let height = structure.nav.height(to.point());
        let goal = self.entities.frames[from.on].to_world(goal.extend(height));
        (&self.entities.frames, &self.entities.structures)
            .join()
            .filter(|(on, _)| *on != from.on)
            .find_map(|(on, (frame, structure))| {
                let point =
                    structure.nav.floor_at(frame.to_local(goal), STEP_HEIGHT, self.gates(on))?;
                Some(Place { on, deck: point.deck, pos: point.pos })
            })
            .unwrap_or(to)
    }

    /// The walls around a place that can stop sight or bullets, on everything at the same height.
    /// Positions are relative to `base`.
    pub fn level(&self, place: Place, base: &Frame) -> Level {
        self.level_between(self.level_z(place.on, place.deck), SAME_LEVEL, base)
    }

    /// Like `level`, for someone who is falling past decks, by the height of their feet in the world.
    pub fn level_at(&self, height: f32, base: &Frame) -> Level {
        self.level_between(height, DECK_HEIGHT * 0.5, base)
    }

    fn level_between(&self, height: f32, reach: f32, base: &Frame) -> Level {
        let mut pieces = Vec::new();
        for (on, (frame, structure)) in (&self.entities.frames, &self.entities.structures).join() {
            for index in 0..structure.layout.decks.len() {
                if (self.level_z(on, index) - height).abs() < reach {
                    pieces.push(self.level_piece(on, index, structure, frame.seen_from(base)));
                }
            }
        }
        Level { pieces }
    }

    /// Like `level`, but only the walls of one deck, in its own frame.
    pub fn deck_level(&self, on: Entity, deck: usize) -> Level {
        let structure = &self.entities.structures[on];
        Level { pieces: vec![self.level_piece(on, deck, structure, Frame::default())] }
    }

    fn level_piece(
        &self,
        on: Entity,
        deck: usize,
        structure: &Structure,
        frame: Frame,
    ) -> LevelPiece {
        let (mut blocks, mut doors) = (self.blocks(on, deck), Vec::new());
        let tunnels = structure.tunnels.is_some().then(|| structure.clone());
        if let Some(burrow) = structure.layout.burrow.as_ref().filter(|_| tunnels.is_some()) {
            // There can be hundreds, so they are looked up by where they are.
            doors.resize(burrow.doors.len(), [None; 2]);
            for (_, (door, place)) in (&self.entities.doors, &self.entities.places).join() {
                if place.on == on
                    && let Some(parts) = doors.get_mut(usize::from(door.gate))
                {
                    *parts = door.parts();
                }
            }
        } else {
            blocks.extend(self.closed_doors(on, deck));
        }
        LevelPiece { frame, floor: Layout::deck_z(deck), blocks, tunnels, doors }
    }

    /// Everything of hatches and doors that is in the way of sight and bullets now.
    pub fn closed_doors(&self, on: Entity, deck: usize) -> impl Iterator<Item = Block> + '_ {
        (&self.entities.doors, &self.entities.places)
            .join()
            .filter(move |(_, (_, place))| place.on == on && place.deck == deck)
            .flat_map(|(_, (door, _))| door.solid())
            .map(|shape| Block { shape, kind: BlockKind::Hatch })
    }

    /// Distance between two places on the same level, even if they are on different things.
    pub(crate) fn distance(&self, a: Place, b: Place) -> Option<f32> {
        let frames = &self.entities.frames;
        let at = |p: Place| frames[p.on].to_world(p.pos.extend(0.0)).truncate();
        self.same_level(a, b).then(|| at(a).distance(at(b)))
    }

    /// What this person would use if they interacted now.
    pub fn in_reach(&self, person: Entity) -> Option<(Entity, Usable)> {
        let here = *self.entities.places.get(person)?;
        let stations = (&self.entities.stations, &self.entities.places)
            .join()
            .map(|(e, (station, place))| (e, place, Usable::Station(station.kind), INTERACT_RANGE));
        let doors = (&self.entities.doors, &self.entities.places)
            .join()
            .filter(|(_, (door, place))| !self.is_behind_wall(here, door, **place))
            .map(|(e, (door, place))| (e, place, Usable::Door, door.kind.range()));
        let pieces = (&self.entities.pieces, &self.entities.places)
            .join()
            .map(|(e, (_, place))| (e, place, Usable::Piece, INTERACT_RANGE));
        stations
            .chain(doors)
            .chain(pieces)
            .filter_map(|(e, place, usable, range)| {
                let distance = self.distance(here, *place).filter(|d| *d <= range)?;
                Some((distance, e, usable))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, e, usable)| (e, usable))
    }

    /// Is there a wall between someone and a door in a street? Blocks can be thinner than people can reach.
    fn is_behind_wall(&self, from: Place, door: &Door, at: Place) -> bool {
        let DoorKind::Street(StreetDoor { shape, .. }) = door.kind else { return false };
        let close = from.on == at.on && from.pos.distance(at.pos) <= door.kind.range();
        let Some(tunnels) = self.entities.structures[at.on].tunnels.as_ref().filter(|_| close)
        else {
            return false;
        };
        // In front of it, as people also come from the side.
        let out = shape.along.perp() * 0.4;
        [at.pos, at.pos + out, at.pos - out].iter().all(|goal| {
            let (dir, far) = (goal - from.pos).normalize_and_length();
            tunnels.raycast(from.pos, dir, far) < far
        })
    }

    /// Who would get the part that this person is carrying: rather someone else than themselves.
    pub fn patient(&self, person: Entity) -> Option<Entity> {
        let piece = self.entities.crews.get(person)?.carrying?;
        let here = *self.entities.places.get(person)?;
        let others = (&self.entities.bodies, &self.entities.places).join();
        others
            .filter(|(other, _)| *other != person && self.fits(piece, *other).is_some())
            .filter_map(|(other, (_, place))| {
                Some((self.distance(here, *place).filter(|d| *d <= INTERACT_RANGE)?, other))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, other)| other)
            .or_else(|| self.fits(piece, person).map(|_| person))
    }

    /// The station this person is using, if any.
    pub fn station_used_by(&self, person: Entity) -> Option<(Entity, StationKind)> {
        let mut stations = self.entities.stations.iter();
        stations.find(|(_, s)| s.user == Some(person)).map(|(e, station)| (e, station.kind))
    }

    /// Is someone in the way of a hatch or door closing?
    pub fn is_blocked(&self, door: Entity) -> bool {
        let (Some(door), Some(at)) =
            (self.entities.doors.get(door), self.entities.places.get(door))
        else {
            return false;
        };
        let passage = door.passage();
        (&self.entities.bodies, &self.entities.places).join().any(|(_, (_, place))| {
            place.on == at.on && place.deck == at.deck && passage.contains(place.pos)
        })
    }

    /// Would a heavy door hit someone if it swung on a bit, to this far open? The dead don't stop it, as nobody
    /// could get past them.
    pub fn swings_into_someone(&self, door: Entity, open: f32) -> bool {
        let (Some(now), Some(at)) = (self.entities.doors.get(door), self.entities.places.get(door))
        else {
            return false;
        };
        let (Some(before), Some(after)) = (now.leaf(), Door { open, ..now.clone() }.leaf()) else {
            return false;
        };
        let mut people = (&self.entities.bodies, &self.entities.places).join();
        people.any(|(person, (_, place))| {
            let distance = after.distance(place.pos);
            (place.on, place.deck) == (at.on, at.deck)
                && distance < IN_THE_WAY
                && distance < before.distance(place.pos)
                && self.alive(person)
        })
    }

    pub(crate) fn surroundings(&self) -> Surroundings {
        let mut surroundings = Surroundings {
            columns: self.entities.columns.values().copied().collect(),
            wall: self.biome.wall(),
            ..Default::default()
        };
        surroundings.slabs.extend(self.entities.obstacles.values().map(|obstacle| Slab {
            frame: Frame::default(),
            shape: obstacle.shape,
            bottom: obstacle.bottom,
            top: obstacle.top,
        }));
        for on in self.surfaces() {
            let layout = &self.entities.structures[on].layout;
            let frame = self.entities.frames[on];
            let top = frame.pos.z;
            if let Some(burrow) = &layout.burrow {
                // The obstacles are what it is dug into.
                let bottom = top - SURFACE_DEPTH;
                let platforms = burrow.platforms.iter();
                let slabs = platforms.map(|shape| Slab { frame, shape: *shape, bottom, top });
                surroundings.slabs.extend(slabs);
                continue;
            }
            surroundings.slabs.push(Slab {
                frame,
                shape: layout.hull.into(),
                bottom: top - SURFACE_DEPTH,
                top,
            });
            for index in 0..layout.decks.len() {
                let bottom = top + Layout::deck_z(index);
                surroundings.details.extend(self.blocks(on, index).iter().map(|block| Slab {
                    frame,
                    shape: block.shape,
                    bottom,
                    top: bottom + block.kind.height(),
                }));
            }
        }
        surroundings
    }
}

fn spawn_ship(entities: &mut Entities, layout: Layout, frame: Frame) -> Entity {
    let ship = entities.spawn();
    // After those of the walls.
    let mut gates = layout.segments().count() as u16..;
    for (deck, floor) in layout.decks.iter().enumerate() {
        for spot in &floor.stations {
            let station = entities.spawn();
            entities.insert(station, Place { on: ship, deck, pos: spot.pos });
            entities.insert(station, Station { kind: spot.kind, user: None });
            match spot.kind {
                StationKind::Printer => entities.insert(station, Printer::default()),
                StationKind::Locker => entities.insert(station, Locker::default()),
                _ => {}
            }
        }
        for (hatch, gate) in floor.hatches.iter().zip(gates.by_ref()) {
            let door = entities.spawn();
            entities.insert(door, Place { on: ship, deck, pos: hatch.rect.center() });
            entities.insert(door, Door::new(DoorKind::Hatch(*hatch), gate));
        }
        for spot in &floor.machines {
            let machine = entities.spawn();
            let health = spot.kind.toughness().health;
            entities.insert(machine, Place { on: ship, deck, pos: spot.shape.middle });
            entities.insert(machine, Machine { kind: spot.kind, shape: spot.shape, health });
            if let MachineKind::Turret(_) = spot.kind {
                entities.insert(machine, Turret::default());
                entities.insert(machine, Radar::default());
            }
        }
    }
    entities.insert(ship, frame);
    entities.insert(ship, Walls::whole(&layout));
    entities.insert(ship, Structure::new(layout));
    entities.insert(ship, Ship::default());
    entities.insert(ship, Radar::default());
    ship
}

/// Walls at one height. See `World::level`.
pub struct Level {
    pieces: Vec<LevelPiece>,
}

struct LevelPiece {
    frame: Frame,
    /// Height of the floor in that frame.
    floor: f32,
    blocks: Vec<Block>,
    /// With more walls, if it has `Tunnels`.
    tunnels: Option<Structure>,
    /// And the parts of its doors, by their numbers.
    doors: Vec<[Option<Slat>; 2]>,
}

impl LevelPiece {
    fn tunnels(&self) -> Option<&Tunnels> {
        self.tunnels.as_ref()?.tunnels.as_ref()
    }

    /// Distance to a door, by its number.
    fn door(&self, number: usize, hit: impl Fn(&Slat) -> Option<f32>) -> Option<f32> {
        self.doors[number].iter().flatten().filter_map(hit).reduce(f32::min)
    }
}

impl Level {
    /// Distance to the first block matching `stops`, or `max`.
    pub fn raycast(
        &self,
        origin: Vec2,
        dir: Vec2,
        max: f32,
        stops: impl Fn(BlockKind) -> bool,
    ) -> f32 {
        self.pieces.iter().fold(max, |max, piece| {
            let LevelPiece { frame, blocks, .. } = piece;
            let origin = frame.to_local(origin.extend(0.0)).truncate();
            let dir = frame.turn_to_local(dir);
            let max = raycast(blocks, origin, dir, max, &stops);
            let Some(tunnels) = piece.tunnels() else { return max };
            let max = match stops(BlockKind::Wall) {
                true => tunnels.raycast(origin, dir, max),
                false => max,
            };
            let hit = |i| piece.door(i, |part| part.raycast(origin, dir));
            match stops(BlockKind::Hatch) {
                true => tunnels.raycast_doors(origin, dir, max, hit),
                false => max,
            }
        })
    }

    /// Distance to the first block along a line in any direction, or `max`. `height` says how high
    /// blocks are.
    pub fn raycast_solid(
        &self,
        origin: Vec3,
        dir: Vec3,
        max: f32,
        height: impl Fn(BlockKind) -> f32,
    ) -> f32 {
        self.pieces.iter().fold(max, |max, piece| {
            let LevelPiece { frame, floor, blocks, .. } = piece;
            let origin = frame.to_local(origin);
            let dir = frame.turn_to_local(dir.truncate()).extend(dir.z);
            let max = piece.tunnels().map_or(max, |tunnels| {
                let origin = origin - Vec3::Z * floor;
                let max = tunnels.raycast_box(origin, dir, max, height(BlockKind::Wall));
                let top = height(BlockKind::Hatch);
                let hit = |i| piece.door(i, |part| part.raycast_box(origin, dir, 0.0, top));
                tunnels.raycast_doors_box(origin, dir, max, hit)
            });
            blocks
                .iter()
                .filter_map(|block| {
                    let top = floor + height(block.kind);
                    block.shape.raycast_box(origin, dir, *floor, top)
                })
                .fold(max, f32::min)
        })
    }
}

/// How the world changed between two ticks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldPatch {
    tick: u64,
    biome: Biome,
    spawn: Place,
    players: BTreeMap<PlayerId, Entity>,
    entities: EntitiesPatch,
}

impl Simulation for World {
    type Input = PlayerInput;
    type Event = Event;
    type Patch = WorldPatch;

    const PROTOCOL: u32 = 9;
    const TICK_RATE: u32 = TICK_RATE;

    fn step(&mut self, inputs: &BTreeMap<PlayerId, PlayerInput>) -> Vec<Event> {
        systems::run(self, inputs)
    }

    fn join(&mut self, player: PlayerId) {
        // Beside each other, so that everyone can be seen.
        let side = [0.0, -1.0, 1.0, -2.0, 2.0][self.players.len() % 5];
        let mut place = self.spawn;
        place.pos.x += side;
        let place = place.at(self.entities.structures[place.on].nav.nearest(place.point()));
        self.add_crew(player, place, (player.0 % SUITS) as u8);
    }

    fn leave(&mut self, player: PlayerId) {
        let Some(person) = self.players.remove(&player) else { return };
        self.drop_carried(person);
        self.entities.despawn(person);
        for station in self.entities.stations.values_mut() {
            station.user.take_if(|user| *user == person);
        }
    }

    fn diff(&self, old: &Self) -> WorldPatch {
        WorldPatch {
            tick: self.tick,
            biome: self.biome,
            spawn: self.spawn,
            players: self.players.clone(),
            entities: self.entities.diff(&old.entities),
        }
    }

    fn apply(&mut self, patch: WorldPatch) {
        self.tick = patch.tick;
        self.biome = patch.biome;
        self.spawn = patch.spawn;
        self.players = patch.players;
        self.entities.apply(patch.entities);
    }

    fn caused_by(&self, event: &Event) -> Option<PlayerId> {
        match event {
            Event::Shot { shooter: person, .. }
            | Event::Hit { shooter: person, .. }
            | Event::Gun { person, .. }
            | Event::Landed { person }
            | Event::Repair { person, .. }
            | Event::Broke { by: Some(person), .. } => {
                self.entities.crews.get(*person).and_then(|crew| crew.player)
            }
            Event::Impact { .. } | Event::Broke { by: None, .. } => None,
        }
    }

    fn held(input: &PlayerInput) -> PlayerInput {
        PlayerInput {
            interact: false,
            jump: false,
            reload: false,
            respawn: false,
            slot: None,
            biome: None,
            toggle_part: None,
            knock: None,
            wreck: None,
            blind: None,
            ..*input
        }
    }

    fn merge(older: &PlayerInput, newer: &PlayerInput) -> PlayerInput {
        PlayerInput {
            fire: older.fire || newer.fire,
            // Pressing it twice cancels out.
            interact: older.interact != newer.interact,
            jump: older.jump || newer.jump,
            crouch: older.crouch || newer.crouch,
            reload: older.reload || newer.reload,
            respawn: older.respawn || newer.respawn,
            slot: newer.slot.or(older.slot),
            toggle_part: newer.toggle_part.or(older.toggle_part),
            knock: newer.knock.or(older.knock),
            wreck: newer.wreck.or(older.wreck),
            blind: newer.blind.or(older.blind),
            biome: newer.biome.or(older.biome),
            ..*newer
        }
    }

    fn restrict(input: &mut PlayerInput) {
        input.noclip = false;
        input.biome = None;
        input.toggle_part = None;
        input.knock = None;
        input.wreck = None;
        input.blind = None;
    }
}
