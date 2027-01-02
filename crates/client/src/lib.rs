//! Window, input and rendering for the game. All rules live in the `sim` crate.

mod ambience;
mod app;
mod bodies;
#[cfg(not(target_arch = "wasm32"))]
mod cli;
mod effects;
mod game;
mod gpu;
mod heard;
mod held;
mod hud;
mod input;
mod keybinds;
mod open_editor;
mod orbit;
mod outside;
mod ropes;
mod ship_file;
mod sighting;
mod sounds;
mod zoom;

use render::{
    decor, displays, look, passages, picture, renderer, scene, street_lamps, street_surfaces,
    vision,
};

pub fn run() {
    #[cfg(target_arch = "wasm32")]
    {
        console_error_panic_hook::set_once();
        console_log::init_with_level(log::Level::Info).expect("logger set twice");
        let mut game = game::Game::new();
        if let Some(address) = server_in_url() {
            match engine::net::Socket::connect(&address) {
                Ok(socket) => game.join(engine::net::Client::new(socket)),
                Err(error) => log::error!("{error}"),
            }
        }
        app::run(game, hud::Settings::default());
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        env_logger::Builder::from_env(
            env_logger::Env::default().default_filter_or("client=info,wgpu=warn"),
        )
        .init();
        cli::run();
    }
}

/// A server refused us because it runs another version. The web page then looks for a newer build
/// (`index.html`).
fn other_version() {
    #[cfg(target_arch = "wasm32")]
    if let Err(error) = page::other_version() {
        log::warn!("could not look for a newer version: {error:?}");
    }
}

/// What the script in `index.html` provides.
#[cfg(target_arch = "wasm32")]
mod page {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_name = otherVersion, catch)]
        pub fn other_version() -> Result<(), JsValue>;
    }
}

/// Adding `?server=ws://127.0.0.1:7777` to the address of the page joins that server.
#[cfg(target_arch = "wasm32")]
fn server_in_url() -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    web_sys::UrlSearchParams::new_with_str(&search).ok()?.get("server")
}
