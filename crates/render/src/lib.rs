//! Draws ships and what is around them. The game and the floorplan editor share it, so it knows nothing
//! about windows, input, sound or the HUD: whoever uses it fills a `Picture`.

pub mod biomes;
pub mod decor;
pub mod displays;
pub mod feeds;
pub mod look;
mod mesh;
mod msaa;
mod noise;
pub mod passages;
pub mod picture;
pub mod renderer;
mod roof;
pub mod scene;
mod street_decals;
mod street_decor;
mod street_floors;
mod street_furniture;
mod street_hanging;
pub mod street_lamps;
mod street_pipes;
mod street_props;
pub mod street_surfaces;
pub mod vision;
pub mod void_lights;
