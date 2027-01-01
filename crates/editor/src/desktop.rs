//! The program for computers: its arguments, its window, and files in folders.

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    sync::mpsc::{Receiver, Sender, TryRecvError, channel},
};

use eframe::egui::{Context, DroppedFileHandle};

use crate::{
    app::Editor,
    document::{self, Document},
    files::{Answer, Files},
    headless,
    ship_view::Gpu,
};

const HELP: &str = "Edits the floorplans of ships.

editor [FILE]                     opens a floorplan, or starts a new one
editor [FILE] --screenshot PNG    saves a picture of the editor, without a window

FILE can also be `freighter`, which is the example from the game.";

pub fn main() -> ExitCode {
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
        Some(path) => open(path)?,
        None => Document::new(document::new_plan()),
    };
    let mut editor = Editor::new(document, Box::new(Folders::default()));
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
    let app: eframe::AppCreator = Box::new(|window| {
        if let Some(state) = &window.wgpu_render_state {
            editor.ship_view.connect(Gpu::of(state));
        }
        Ok(Box::new(editor))
    });
    eframe::run_native("Floorplan editor", options, app).map_err(|e| e.to_string())
}

pub fn open(path: &Path) -> Result<Document, String> {
    let text = std::fs::read(path)
        .map_err(|e| e.to_string())
        .and_then(|bytes| String::from_utf8(bytes).map_err(|_| "it isn't a text file".into()));
    let text = text.map_err(|e| format!("Could not open {}: {e}", path.display()))?;
    Document::opened(path, text)
}

#[derive(Default)]
pub struct Folders {
    waiting: Option<Receiver<Result<Answer, String>>>,
}

impl Folders {
    /// Waits somewhere else, so that the window stays alive.
    fn wait_for(
        &mut self,
        ctx: &Context,
        dialog: impl Future<Output = Option<rfd::FileHandle>> + Send + 'static,
        answer: fn(PathBuf) -> Result<Answer, String>,
    ) {
        let ctx = ctx.clone();
        let sender = self.expect();
        std::thread::spawn(move || {
            let chosen = pollster::block_on(dialog);
            let answer = chosen.map_or(Ok(Answer::Nothing), |file| answer(file.path().into()));
            // Maybe nobody waits any more.
            _ = sender.send(answer);
            ctx.request_repaint();
        });
    }

    fn expect(&mut self) -> Sender<Result<Answer, String>> {
        let (sender, receiver) = channel();
        self.waiting = Some(receiver);
        sender
    }
}

fn dialog() -> rfd::AsyncFileDialog {
    rfd::AsyncFileDialog::new().add_filter("Floorplan", &["json"])
}

fn read(path: PathBuf) -> Result<Answer, String> {
    let text = std::fs::read_to_string(&path);
    let text = text.map_err(|e| format!("Could not open {}: {e}", path.display()))?;
    Ok(Answer::Open(path, text))
}

impl Files for Folders {
    fn choose(&mut self, ctx: &Context, folder: Option<&Path>) {
        let mut dialog = dialog();
        if let Some(folder) = folder {
            dialog = dialog.set_directory(folder);
        }
        // Some systems only show them from the main thread, which is this one.
        self.wait_for(ctx, dialog.pick_file(), read);
    }

    fn choose_place(&mut self, ctx: &Context, suggested: &Path) {
        let mut dialog = dialog();
        if let Some(folder) = suggested.parent().filter(|f| !f.as_os_str().is_empty()) {
            dialog = dialog.set_directory(folder);
        }
        let name = suggested.file_name().unwrap_or_default().to_string_lossy();
        self.wait_for(ctx, dialog.set_file_name(name).save_file(), |path| Ok(Answer::SaveTo(path)));
    }

    fn read_dropped(&mut self, ctx: &Context, file: DroppedFileHandle) {
        ctx.request_repaint();
        _ = self.expect().send(read(file.path().into()));
    }

    fn answer(&mut self) -> Option<Result<Answer, String>> {
        let answer = match self.waiting.as_ref()?.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("The dialog for files is broken".into()),
        };
        self.waiting = None;
        Some(answer)
    }

    fn forget(&mut self) {
        self.waiting = None;
    }

    fn read(&self, path: &Path) -> Result<Option<Vec<u8>>, String> {
        match std::fs::read(path) {
            Ok(found) => Ok(Some(found)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn write(&mut self, path: &Path, text: &str) -> Result<(), String> {
        std::fs::write(path, text).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        document::tests::small_ship,
        files::{SaveError, save},
    };

    #[test]
    fn files_stay_the_same_and_are_not_replaced_silently() {
        let folder = std::env::temp_dir().join(format!("editor-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (path, other) = (folder.join("ship.json"), folder.join("other.json"));
        let mut files = Folders::default();
        let mut document = Document::new(small_ship());
        save(&mut files, &mut document, &path, false).unwrap();
        assert_eq!(open(&path).unwrap().plan, small_ship());

        document.plan.name = "Changed".into();
        assert!(!document.is_saved());
        save(&mut files, &mut document, &path, false).unwrap();
        assert!(document.is_saved());

        // Someone else wrote to it, or it is another file.
        std::fs::write(&path, "theirs").unwrap();
        std::fs::write(&other, "theirs").unwrap();
        assert_eq!(save(&mut files, &mut document, &path, false), Err(SaveError::WouldReplace));
        assert_eq!(save(&mut files, &mut document, &other, false), Err(SaveError::WouldReplace));
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "theirs");
        assert!(open(&path).is_err());
        save(&mut files, &mut document, &other, true).unwrap();
        assert_eq!(document.path.as_deref(), Some(&*other));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
