//! Window, input and rendering for the game. All rules live in the `sim` crate.

mod app;
mod game;
mod gpu;
mod hud;
mod input;
mod mesh;
mod scene;
mod vision;

pub fn run() {
    #[cfg(target_arch = "wasm32")]
    {
        console_error_panic_hook::set_once();
        console_log::init_with_level(log::Level::Info).expect("logger set twice");
    }
    #[cfg(not(target_arch = "wasm32"))]
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("client=info,wgpu=warn"),
    )
    .init();

    app::run();
}
