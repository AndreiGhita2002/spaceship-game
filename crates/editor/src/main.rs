//! Edits the floorplans of ships: see `sim::Floorplan`.

mod app;
mod canvas;
mod document;
mod geometry;
mod headless;
mod materials;
mod panels;
mod preview;
mod problems;
mod view;

use std::{path::PathBuf, process::ExitCode};

use app::Editor;
use document::Document;

const HELP: &str = "Edits the floorplans of ships.

editor [FILE]                     opens a floorplan, or starts a new one
editor [FILE] --screenshot PNG    saves a picture of the editor, without a window

FILE can also be `freighter`, which is the example from the game.";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut file: Option<PathBuf> = None;
    let mut screenshot: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(());
            }
            "--screenshot" => {
                screenshot = Some(args.next().ok_or("--screenshot needs a file")?.into());
            }
            _ if arg.starts_with('-') => return Err(format!("Unknown option {arg}\n\n{HELP}")),
            _ if file.is_some() => return Err("Only one floorplan can be open".into()),
            _ => file = Some(arg.into()),
        }
    }
    let document = match &file {
        Some(path) if path.as_os_str() == "freighter" => Document::new(sim::Floorplan::demo()),
        Some(path) => Document::open(path)?,
        None => Document::new(document::new_plan()),
    };
    let editor = Editor::new(document);
    if let Some(path) = screenshot {
        return headless::Stage::new(editor, [1400, 900]).picture(&path);
    }

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default().with_inner_size([1400.0, 900.0]),
        event_loop_builder: Some(Box::new(|_builder| {
            // Its "Quit" would close the program without asking about unsaved changes.
            #[cfg(target_os = "macos")]
            winit::platform::macos::EventLoopBuilderExtMacOS::with_default_menu(_builder, false);
        })),
        ..Default::default()
    };
    eframe::run_native("Floorplan editor", options, Box::new(|_| Ok(Box::new(editor))))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests;
