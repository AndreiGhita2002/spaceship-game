//! Where floorplans are read from and written to. On computers that is a folder, and in browsers only what
//! someone picks or downloads. Nothing else in the editor knows which one it is.

use std::path::{Path, PathBuf};

use eframe::egui::{Context, DroppedFileHandle};
use sim::Floorplan;

use crate::document::Document;

/// What someone answered to the last question about files.
#[derive(Debug, PartialEq)]
pub enum Answer {
    /// The path, or in browsers only the name, and what is in the file.
    Open(PathBuf, String),
    SaveTo(PathBuf),
    Nothing,
}

/// The ships in `res/ships` when this was built.
mod built_in {
    include!(concat!(env!("OUT_DIR"), "/ships.rs"));
}

/// One of those in `res/ships`.
#[derive(Clone, Debug, PartialEq)]
pub struct Ship {
    pub name: String,
    pub from: ShipFrom,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ShipFrom {
    #[cfg_attr(target_arch = "wasm32", allow(dead_code, reason = "there are no folders"))]
    File(PathBuf),
    /// Saving it asks for a place.
    Program(&'static str),
}

/// Those that are in the program itself.
pub fn built_in_ships() -> Vec<Ship> {
    let ships = built_in::SHIPS.iter();
    ships.map(|(name, text)| Ship { name: (*name).into(), from: ShipFrom::Program(text) }).collect()
}

/// The answers to all questions come later, from `answer`.
pub trait Files {
    /// Asks which file to open.
    fn choose(&mut self, ctx: &Context, folder: Option<&Path>);

    fn choose_place(&mut self, ctx: &Context, suggested: &Path);

    fn read_dropped(&mut self, ctx: &Context, file: DroppedFileHandle);

    fn answer(&mut self) -> Option<Result<Answer, String>>;

    /// Nobody waits for the answer any more.
    fn forget(&mut self);

    /// The ships that come with the game.
    fn ships(&self) -> Vec<Ship> {
        built_in_ships()
    }

    /// What is in a file now, if there is one.
    fn read(&self, path: &Path) -> Result<Option<Vec<u8>>, String>;

    fn write(&mut self, path: &Path, text: &str) -> Result<(), String>;

    /// Does saving only put a new file into a folder for downloads?
    fn downloads(&self) -> bool {
        false
    }

    /// Is called whenever this changes, so that the window can ask before it closes.
    fn set_unsaved(&mut self, _unsaved: bool) {}

    /// Keeps a copy of unsaved work for the next time, or removes it. Only browsers need that, where
    /// pages disappear easily.
    fn keep(&mut self, _copy: Option<&Copy>) -> Result<(), String> {
        Ok(())
    }

    fn kept(&self) -> Result<Option<Copy>, String> {
        Ok(None)
    }
}

/// Of unsaved work.
#[derive(Clone, Debug, PartialEq)]
pub struct Copy {
    /// Of its file, if it has one.
    pub name: Option<String>,
    pub text: String,
}

/// Why something was not saved.
#[derive(Debug, PartialEq)]
pub enum SaveError {
    /// There is something else in the file, which would be lost.
    WouldReplace,
    Failed(String),
}

/// `replace` allows it to overwrite a file that has something else in it than what was read from or
/// written to it here.
pub fn save(
    files: &mut dyn Files,
    document: &mut Document,
    path: &Path,
    replace: bool,
) -> Result<(), SaveError> {
    document.settle();
    let failed = |e: String| SaveError::Failed(format!("Could not save {}: {e}", path.display()));
    if let Some(found) = files.read(path).map_err(failed)?
        && !replace
        && !document.is_from(path, &found)
    {
        return Err(SaveError::WouldReplace);
    }
    let text = document.plan.to_file();
    files.write(path, &text).map_err(failed)?;
    document.saved_to(path, text);
    Ok(())
}

/// A name for the file of a ship that has none yet.
pub fn name_for(plan: &Floorplan) -> String {
    let letters = plan.name.trim().chars();
    let name: String =
        letters.map(|c| if c.is_alphanumeric() { c } else { '-' }).collect::<String>();
    let name = name.trim_matches('-').to_lowercase();
    format!("{}.json", if name.is_empty() { "ship" } else { &name })
}

/// Takes the place of the real ones for a moment, and in tests.
pub struct NoFiles;

impl Files for NoFiles {
    fn choose(&mut self, _: &Context, _: Option<&Path>) {}

    fn choose_place(&mut self, _: &Context, _: &Path) {}

    fn read_dropped(&mut self, _: &Context, _: DroppedFileHandle) {}

    fn answer(&mut self) -> Option<Result<Answer, String>> {
        None
    }

    fn forget(&mut self) {}

    fn read(&self, _: &Path) -> Result<Option<Vec<u8>>, String> {
        Err("there are no files".into())
    }

    fn write(&mut self, _: &Path, _: &str) -> Result<(), String> {
        Err("there are no files".into())
    }
}
