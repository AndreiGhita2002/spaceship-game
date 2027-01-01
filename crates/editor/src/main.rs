//! Edits the floorplans of ships: see `sim::Floorplan`.

mod app;
#[cfg(target_arch = "wasm32")]
mod browser;
mod canvas;
#[cfg(not(target_arch = "wasm32"))]
mod desktop;
mod document;
mod evaluation;
mod files;
mod geometry;
#[cfg(not(target_arch = "wasm32"))]
mod headless;
mod materials;
#[cfg(target_os = "macos")]
mod menu_bar;
mod panels;
mod preview;
mod problems;
mod roof;
mod roof_handles;
mod roof_plan;
mod ship_view;
mod view;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    desktop::main()
}

#[cfg(target_arch = "wasm32")]
fn main() {
    browser::start();
}

#[cfg(test)]
mod tests;
