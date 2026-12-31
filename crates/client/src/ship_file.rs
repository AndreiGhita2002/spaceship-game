//! Loads ships from the files of the floorplan editor, for debugging.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use sim::{Entity, Floorplan, Layout, World};

/// The name of the ship and the ship, nothing if nobody chose a file, or what went wrong.
type Loaded = Result<Option<(String, Box<Layout>)>, String>;

/// Asks for a file, without stopping the game meanwhile.
#[derive(Default)]
pub struct ShipLoader {
    waiting: Option<Receiver<Loaded>>,
    /// What happened to the last one.
    pub message: String,
}

impl ShipLoader {
    pub fn is_busy(&self) -> bool {
        self.waiting.is_some()
    }

    /// `seed` decides what is in the rooms.
    pub fn choose(&mut self, seed: u64) {
        let (sender, receiver) = channel();
        self.waiting = Some(receiver);
        self.message.clear();
        // Some systems only show dialogs from the main thread, but waiting can happen anywhere.
        let dialog = rfd::AsyncFileDialog::new().add_filter("Floorplan", &["json"]).pick_file();
        let load = async move {
            let loaded = match dialog.await {
                Some(file) => load(&file.read().await, seed)
                    .map(Some)
                    .map_err(|e| format!("{}: {e}", file.file_name())),
                None => Ok(None),
            };
            // If nobody waits for it any more, that is fine.
            let _ = sender.send(loaded);
        };
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(|| pollster::block_on(load));
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(load);
    }

    /// Returns a ship once, when it is ready and has a place close to `near`.
    pub fn take(&mut self, world: &World, near: Entity) -> Option<Box<Layout>> {
        let loaded = match self.waiting.as_ref()?.try_recv() {
            Ok(loaded) => loaded,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("could not load it".into()),
        };
        self.waiting = None;
        let (name, layout) = match loaded {
            Ok(loaded) => loaded?,
            Err(error) => {
                self.message = error;
                return None;
            }
        };
        let Some(frame) = world.place_for(&layout, near) else {
            self.message = format!("There is no space for \"{name}\" around here");
            return None;
        };
        let away = world.entities.frames[near].to_local(frame.pos).truncate();
        let side = match (away.x.abs() > away.y.abs(), away.x > 0.0, away.y > 0.0) {
            (true, true, _) => "to starboard",
            (true, false, _) => "to port",
            (false, _, true) => "ahead",
            (false, _, false) => "astern",
        };
        self.message = format!("\"{name}\" is {:.0} m {side}", away.length());
        Some(layout)
    }
}

pub fn load(file: &[u8], seed: u64) -> Result<(String, Box<Layout>), String> {
    let text = std::str::from_utf8(file).map_err(|_| "this isn't a text file")?;
    let plan = Floorplan::from_file(text)?;
    Ok((plan.name.clone(), Box::new(plan.build(seed)?)))
}
