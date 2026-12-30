//! Window, input and rendering for the game. All rules live in the `sim` crate.

mod app;
mod biomes;
mod bodies;
#[cfg(not(target_arch = "wasm32"))]
mod cli;
mod displays;
mod effects;
mod feeds;
mod game;
mod gpu;
mod heard;
mod held;
mod hud;
mod input;
mod look;
mod mesh;
mod noise;
mod passages;
mod renderer;
mod scene;
mod sounds;
mod vision;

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

/// Adding `?server=ws://127.0.0.1:7777` to the address of the page joins that server.
#[cfg(target_arch = "wasm32")]
fn server_in_url() -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    web_sys::UrlSearchParams::new_with_str(&search).ok()?.get("server")
}
