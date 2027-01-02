//! Game state and rules. No rendering, IO or clocks: see AGENTS.md for why.

mod autopilot;
mod biomes;
mod body;
mod burrow;
mod captains;
mod cells;
mod climb;
mod corridors;
pub mod creatures;
mod damage;
mod debris;
mod doors;
mod duties;
mod entities;
mod factions;
mod floorplan;
#[cfg(feature = "files")]
mod floorplan_file;
mod frame;
mod furnish;
mod geom;
mod grid;
mod guns;
mod hanging;
mod input;
mod layout;
mod limbs;
mod maze;
pub mod megastructure;
mod minds;
mod nav;
mod noises;
mod outer;
mod pose;
mod radar;
mod rng;
mod roof;
mod roof_ideas;
mod roof_walk;
mod rope;
mod sector;
mod sector_plan;
mod shapes;
mod ship;
mod shipwright;
mod space;
mod stations;
mod surroundings;
mod systems;
mod thrusters;
mod ways;
mod world;

pub use autopilot::Course;
pub use biomes::{
    BiomeRules, District, Dock, Edge, Furniture, FurnitureKind, Hollow, Lead, Link, Network,
    Passages, Room as StreetRoom, SOLID_TOP, Street, Streets,
};
pub use body::{
    Anatomy, Body, BodyPlan, Bone, Climbing, Crouch, Feet, Foot, PartPlan, Parts, Phase, Piece,
    Posture, Role, Stance, Tumble,
};
pub use burrow::{Burrow, Tunnels, around};
pub use captains::{Alarm, Captain, Goal, Job};
pub use cells::{CELL, Cell, Cells};
pub use climb::{Climb, HANGING};
pub use damage::{Condition, Machine, Target, Toughness, Walls, after_armour};
pub use debris::{Debris, DebrisPart};
pub use doors::{Door, DoorKind, DoorStyle, StreetDoor};
pub use duties::Duty;
pub use engine::{Entity, Join, PlayerId, Simulation, Store};
pub use entities::*;
pub use factions::Faction;
pub use floorplan::{
    Choice, Corner, DeckPlan, Finish, Fitting, FloorKind, Floorplan, LightKind, Material, Mount,
    Opening, OpeningKind, Prop, PropKind, RoomKind, RoomPlan, WallChoice, WallKind, WallMaterial,
};
pub use frame::Frame;
pub use geom::{Rect, Slat};
pub use grid::Grid;
pub use guns::{Aim, Bullet, Gun, Shooting, Sight};
pub use input::{Event, GunNoise, PlayerInput};
pub use layout::{
    Block, BlockKind, COVER_HEIGHT, DECK_HEIGHT, Deck, Display, DisplayKind, Hatch, Hole, Layout,
    MachineKind, MachineSpot, Panel, Room, Screen, Segment, Stairs, StairsKind, StationKind,
    StationSpot, WALL_THICKNESS,
};
pub use megastructure::{Biome, Column, Obstacle};
pub use minds::{Mind, Mood, Senses};
pub use nav::{AGENT_RADIUS, Gates, Ledge, NavLink, NavMesh, NavPoint, NavPolygon};
pub use noises::{Noise, NoiseKind};
pub use outer::{OUTER_RUN, OUTER_WIDTH, OuterKind, OuterShape, OuterWay, RUNG_WIDTH};
pub use pose::{Limb, Pose};
pub use radar::{Blip, Radar, RadarMode};
pub use rng::Rng;
pub use roof::{
    Roof, RoofEdge, RoofFace, RoofItem, RoofItemKind, RoofPart, RoofPlace, RoofShape, Standing,
};
pub use rope::{Caught, Hook, Rope};
pub use sector::SectorNode;
pub use sector_plan::{Exit, SectorPlan};
pub use shapes::overlap;
pub use ship::{FlightMode, Ship};
pub use shipwright::Building;
pub use space::{Cover, Line, Met, Space, Thing};
pub use stations::{Locker, Printed, Printer, TURRET_BARREL, TURRET_HEIGHT, Turret};
pub use thrusters::Steering;
pub use ways::Route;
pub use world::*;

/// Simulation steps per second.
pub const TICK_RATE: u32 = 60;
/// Seconds per simulation step.
pub const DT: f32 = 1.0 / TICK_RATE as f32;
/// In metres per second squared.
pub const GRAVITY: f32 = 9.8;
