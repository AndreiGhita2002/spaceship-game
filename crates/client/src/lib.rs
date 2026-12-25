//! Window, input and rendering for the game. All rules live in the `sim` crate.

mod app;
#[cfg(not(target_arch = "wasm32"))]
mod cli;
mod displays;
mod game;
mod gpu;
mod hud;
mod input;
mod mesh;
mod noise;
mod renderer;
mod scene;
mod vision;

pub fn run() {
    #[cfg(target_arch = "wasm32")]
    {
        console_error_panic_hook::set_once();
        console_log::init_with_level(log::Level::Info).expect("logger set twice");
        app::run(game::Game::new(), hud::Settings::default());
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
