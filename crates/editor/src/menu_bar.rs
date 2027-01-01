//! The menu bar at the top of the screen on a Mac. Everything in it is a `Command`, and those with a shortcut
//! work like that key.

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        mpsc::{Receiver, channel},
    },
};

use eframe::egui::{Context, Ui};
use muda::{
    CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
    accelerator::Accelerator,
};

use crate::{
    app::{Command, Editor, Mode},
    files::Ship,
};

/// Seconds between looking if there are other ships in the folder.
const LOOK: f64 = 2.0;

pub struct MenuBar {
    chosen: Receiver<MenuEvent>,
    commands: BTreeMap<String, Command>,
    undo: MenuItem,
    redo: MenuItem,
    ships: Submenu,
    listed: Vec<Ship>,
    looked: f64,
    preview: CheckMenuItem,
    game: CheckMenuItem,
    /// As long as this exists, it is shown.
    _menu: Menu,
}

impl MenuBar {
    /// Only from the main thread, and after the program has started.
    pub fn new(ctx: &Context) -> Result<Self, String> {
        let (sender, chosen) = channel();
        let ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event| {
            _ = sender.send(event);
            ctx.request_repaint();
        })));
        Self::build(chosen).map_err(|e| format!("There is no menu bar: {e}"))
    }

    fn build(chosen: Receiver<MenuEvent>) -> Result<Self, Box<dyn std::error::Error>> {
        let mut commands = BTreeMap::new();
        let mut item = |text: &str, keys: &str, command: Command| {
            let keys: Option<Accelerator> = (!keys.is_empty()).then(|| keys.parse()).transpose()?;
            commands.insert(text.to_string(), command);
            Ok::<_, Box<dyn std::error::Error>>(MenuItem::with_id(text, text, true, keys))
        };
        let quit = item("Quit Floorplan editor", "Cmd+Q", Command::Close)?;
        let new = item("New", "Cmd+N", Command::New)?;
        let open = item("Open…", "Cmd+O", Command::Open)?;
        let save = item("Save", "Cmd+S", Command::Save)?;
        let save_as = item("Save as…", "Cmd+Shift+S", Command::SaveAs)?;
        let close = item("Close", "Cmd+W", Command::Close)?;
        let undo = item("Undo", "Cmd+Z", Command::Undo)?;
        let redo = item("Redo", "Cmd+Shift+Z", Command::Redo)?;
        let fit = item("Fit", "", Command::Fit)?;
        let mut check = |text: &str, mode| {
            commands.insert(text.into(), Command::Show(mode));
            CheckMenuItem::with_id(text, text, true, false, None)
        };
        let (preview, game) = (check("Preview", Mode::Preview), check("In game", Mode::Game));

        let ships = Submenu::new("Ships", true);
        let line = PredefinedMenuItem::separator;
        let (hide, others) = (
            PredefinedMenuItem::hide(Some("Hide Floorplan editor")),
            PredefinedMenuItem::hide_others(None),
        );
        let all = PredefinedMenuItem::show_all(None);
        let minimize = PredefinedMenuItem::minimize(None);
        let full = PredefinedMenuItem::fullscreen(None);
        // The first one is always called like the program.
        let menus: [(&str, &[&dyn IsMenuItem]); 5] = [
            ("Floorplan editor", &[&hide, &others, &all, &line(), &quit]),
            ("File", &[&new, &open, &ships, &line(), &save, &save_as, &line(), &close]),
            ("Edit", &[&undo, &redo]),
            ("View", &[&fit, &line(), &preview, &game]),
            ("Window", &[&minimize, &full]),
        ];
        let menu = Menu::new();
        for (name, items) in menus {
            menu.append(&Submenu::with_items(name, true, items)?)?;
        }
        menu.init_for_nsapp();
        Ok(Self {
            chosen,
            commands,
            undo,
            redo,
            ships,
            listed: Vec::new(),
            looked: f64::MIN,
            preview,
            game,
            _menu: menu,
        })
    }

    fn update(&mut self, ctx: &Context, editor: &Editor) {
        // Fields for text have their own steps.
        let typing = ctx.egui_wants_keyboard_input();
        for (item, enabled) in [
            (&self.undo, editor.document.can_undo() || typing),
            (&self.redo, editor.document.can_redo() || typing),
        ] {
            if item.is_enabled() != enabled {
                item.set_enabled(enabled);
            }
        }
        for (item, mode) in [(&self.preview, Mode::Preview), (&self.game, Mode::Game)] {
            if item.is_checked() != (editor.mode == mode) {
                item.set_checked(editor.mode == mode);
            }
        }
        let now = ctx.input(|i| i.time);
        if now - self.looked < LOOK {
            return;
        }
        self.looked = now;
        let ships = editor.ships();
        if ships == self.listed {
            return;
        }
        while self.ships.remove_at(0).is_some() {}
        for (i, ship) in ships.iter().enumerate() {
            let id = format!("ship {i}");
            _ = self.ships.append(&MenuItem::with_id(id.clone(), &ship.name, true, None));
            self.commands.insert(id, Command::Ship(ship.clone()));
        }
        self.listed = ships;
    }
}

/// The editor with its menus outside of the window.
pub struct WithMenuBar {
    pub editor: Editor,
    pub bar: MenuBar,
}

impl eframe::App for WithMenuBar {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        for event in self.bar.chosen.try_iter() {
            if let Some(command) = self.bar.commands.get(&event.id().0) {
                self.editor.command(&ctx, command.clone());
            }
        }
        self.editor.ui(ui);
        self.bar.update(&ctx, &self.editor);
    }
}
