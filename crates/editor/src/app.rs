//! The whole window: what is open, the shortcuts, and the questions about files. The canvas and the
//! panels are in their own files.

use std::path::{Path, PathBuf};

use eframe::egui::{
    Align2, CentralPanel, Color32, Context, DroppedFileHandle, Event, FontId, Id, Key,
    KeyboardShortcut, LayerId, Modal, Modifiers, Order, Panel, ScrollArea, Ui, ViewportCommand,
};
use sim::{Floorplan, Material};

use crate::{
    canvas::{Drag, Tool},
    document::{self, Document, ObjectId, OutlineId, Selection},
    evaluation::{Evaluation, State},
    files::{self, Answer, Copy, Files, NoFiles, SaveError, Ship, ShipFrom},
    materials::{self, Walls},
    problems::{Problem, problems},
    ship_view::ShipView,
    view::View,
};

pub struct Editor {
    pub document: Document,
    files: Box<dyn Files>,
    /// What there is a copy of, for the next time.
    kept: Option<Floorplan>,
    pub deck: usize,
    pub selection: Option<Selection>,
    pub tool: Tool,
    /// How often things are turned by 90 degrees before they are placed.
    pub turns: u8,
    pub drag: Option<Drag>,
    /// The next click on a camera is for the selected screen.
    pub binding: bool,
    /// While the bend of an edge is being changed in the properties, in degrees.
    pub bending: Option<f32>,
    /// The corners of a room that is being drawn.
    pub drawing: Vec<glam::Vec2>,
    pub view: View,
    pub options: Options,
    pub mode: Mode,
    pub ship_view: ShipView,
    pub evaluation: Evaluation,
    /// Of the roof that is suggested next.
    pub roof_seed: u64,
    /// What the paint tool paints with. `None` takes the paint away.
    pub material: Option<Material>,
    pub walls: Walls,
    /// The last floorplan with walls that could be built, while those of the current one can't.
    last_whole: Option<Floorplan>,
    /// Of the floorplan next to them.
    problems: (Floorplan, Vec<Problem>),
    question: Option<Question>,
    /// The buttons for files and the like are outside of the window.
    pub has_menu_bar: bool,
    /// What happened last, at the bottom of the window.
    pub message: String,
    fitted: bool,
    /// The user has decided to close the window.
    closing: bool,
    title: String,
}

/// What the canvas shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// The floorplan, which can be edited.
    Plan,
    /// What the game would build from it.
    Preview,
    /// The same, as it looks in the game.
    Game,
}

pub struct Options {
    pub grid: f32,
    pub snap_to_grid: bool,
    /// And to corners.
    pub snap_to_walls: bool,
    /// Corners and walls that are at the same place move together.
    pub together: bool,
    pub show_above: bool,
    pub show_below: bool,
    /// Changes to the roof are made on both sides of the ship.
    pub both_sides: bool,
    /// Builds the ship after every change, and not only when asked.
    pub automatic: bool,
}

/// What to do once nothing unsaved gets lost by it.
#[derive(Clone, Debug)]
enum Next {
    New,
    Ship(Ship),
    Open,
    Dropped(DroppedFileHandle),
    Close,
}

/// What the buttons at the top do, or the menu bar.
#[derive(Clone, Debug)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "there is no menu bar"))]
pub enum Command {
    New,
    Ship(Ship),
    Open,
    Save,
    SaveAs,
    Undo,
    Redo,
    Fit,
    /// Or the floorplan, if it is shown already.
    Show(Mode),
    /// Only the menu bar has it.
    Close,
}

enum Question {
    Unsaved(Next),
    /// While there is another window, that asks which file. After saving there may be more to do.
    Dialog(Option<Next>),
    /// Unsaved work from the last time.
    Restore(Copy),
    Replace {
        path: PathBuf,
        next: Option<Next>,
    },
}

const fn command(key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::COMMAND, key)
}

const SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);
const NEW: KeyboardShortcut = command(Key::N);
const OPEN: KeyboardShortcut = command(Key::O);
const SAVE: KeyboardShortcut = command(Key::S);
const SAVE_AS: KeyboardShortcut = KeyboardShortcut::new(SHIFT, Key::S);
const UNDO: KeyboardShortcut = command(Key::Z);
const REDO: KeyboardShortcut = KeyboardShortcut::new(SHIFT, Key::Z);
const QUIT: KeyboardShortcut = command(Key::Q);
const WINDOW: KeyboardShortcut = command(Key::W);

impl Editor {
    pub fn new(document: Document, files: Box<dyn Files>) -> Self {
        let mut editor = Self::empty(document, files);
        match editor.files.kept() {
            Ok(copy) => editor.question = copy.map(Question::Restore),
            Err(e) => {
                editor.message =
                    format!("The browser can't keep a copy of unsaved work, so save often: {e}")
            }
        }
        editor
    }

    fn empty(document: Document, files: Box<dyn Files>) -> Self {
        let mut editor = Self {
            problems: (Floorplan::default(), Vec::new()),
            document,
            files,
            kept: None,
            deck: 0,
            selection: None,
            tool: Tool::Select,
            turns: 0,
            drag: None,
            binding: false,
            bending: None,
            drawing: Vec::new(),
            view: View::default(),
            options: Options {
                grid: 0.5,
                snap_to_grid: true,
                snap_to_walls: true,
                together: true,
                show_above: false,
                show_below: true,
                both_sides: true,
                automatic: true,
            },
            mode: Mode::Plan,
            ship_view: ShipView::default(),
            evaluation: Evaluation::default(),
            roof_seed: 1,
            material: Some(Material::WornMetal),
            walls: Walls::default(),
            last_whole: None,
            question: None,
            has_menu_bar: false,
            message: String::new(),
            fitted: false,
            closing: false,
            title: String::new(),
        };
        editor.check();
        editor
    }

    /// With those that were only found by building the ship.
    pub fn problems(&self) -> Vec<Problem> {
        let mut all = self.problems.1.clone();
        // Otherwise it has the same reason.
        if let (true, Some(problem)) = (all.is_empty(), self.evaluation.problem()) {
            let seed = self.evaluation.seed;
            all.push(Problem {
                text: format!("The game can't build it with seed {seed}: {problem}"),
                at: room_in(problem).filter(|room| room.exists(self.document.settled())),
            });
        }
        all
    }

    #[cfg(test)]
    pub fn is_asking(&self) -> bool {
        self.question.is_some()
    }

    fn check(&mut self) {
        if self.problems.0 != self.document.plan {
            self.problems = (self.document.plan.clone(), problems(&self.document.plan));
        }
    }

    /// Everything that happens in a frame.
    pub fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) && !self.closing {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.start(&ctx, Next::Close);
        }
        self.shortcuts(&ctx);
        self.keep_valid();

        Panel::top("menu").show(ui, |ui| self.menu(ui));
        Panel::bottom("problems").resizable(true).default_size(110.0).show(ui, |ui| {
            self.problem_list(ui);
        });
        Panel::left("tools").exact_size(210.0).show(ui, |ui| {
            ScrollArea::vertical().show(ui, |ui| self.tools(ui));
        });
        Panel::right("properties").exact_size(250.0).show(ui, |ui| {
            ScrollArea::vertical().show(ui, |ui| self.properties(ui));
        });
        CentralPanel::no_frame().show(ui, |ui| {
            self.view.resize(ui.max_rect());
            if !std::mem::replace(&mut self.fitted, true) {
                self.view.fit(&self.document.plan);
            }
            self.canvas(ui);
        });
        self.drop_files(&ctx);
        self.ask(&ctx);

        // Dragging or typing something is a single step to undo.
        if self.drag.is_none()
            && !ctx.input(|i| i.pointer.any_down())
            && !ctx.egui_wants_keyboard_input()
        {
            self.fit_materials();
            self.document.settle();
            self.bending = None;
        }
        self.keep_valid();
        self.check();
        self.keep_copy(false);
        self.evaluate(&ctx);
        let star = if self.document.is_saved() { "" } else { " *" };
        let title = format!("{}{star} - Floorplan editor", self.file_name());
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    fn evaluate(&mut self, ctx: &Context) {
        let (now, busy) = ctx.input(|i| (i.time, i.pointer.any_down()));
        let automatic = self.options.automatic;
        self.evaluation.update(self.document.settled(), automatic, busy, now);
        if self.evaluation.state(automatic) == State::Running {
            ctx.request_repaint();
        }
    }

    fn drop_files(&mut self, ctx: &Context) {
        let (hovered, file) =
            ctx.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.last().cloned()));
        if hovered {
            let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("drop")));
            painter.rect_filled(ctx.content_rect(), 0.0, Color32::from_black_alpha(180));
            let (at, font) = (ctx.content_rect().center(), FontId::proportional(24.0));
            painter.text(at, Align2::CENTER_CENTER, "Opens this file", font, Color32::WHITE);
        }
        match file {
            Some(file) if self.question.is_none() => self.start(ctx, Next::Dropped(file)),
            _ => {}
        }
    }

    /// Shows the whole ship from the next frame on.
    pub fn fit(&mut self) {
        self.fitted = false;
        self.ship_view.fit();
    }

    /// Walls that changed are cut into other segments, and these get what was there before. This is a
    /// part of the same step to undo.
    fn fit_materials(&mut self) {
        let (settled, plan) = (self.document.settled().clone(), &mut self.document.plan);
        if settled == *plan {
            return;
        }
        materials::drop_loose(&settled, plan);
        let from = self.last_whole.take().unwrap_or(settled);
        if from.decks.iter().all(|deck| deck.materials.is_empty()) {
            return;
        }
        let Ok(old) = self.walls.of(&from).cloned() else { return };
        match self.walls.of(plan).cloned() {
            Ok(new) => materials::refit(&from, &old, plan, &new),
            Err(_) => self.last_whole = Some(from),
        }
    }

    fn file_name(&self) -> String {
        let name = self.document.path.as_ref().and_then(|p| p.file_name());
        name.map_or("Not saved yet".into(), |n| n.to_string_lossy().into_owned())
    }

    /// What is selected may be gone after undoing something, and decks too.
    fn keep_valid(&mut self) {
        let plan = &self.document.plan;
        self.deck = self.deck.min(plan.decks.len().saturating_sub(1));
        self.selection =
            self.selection.filter(|s| s.exists(plan) && s.deck().is_none_or(|d| d == self.deck));
        let roof = self.ship_view.roof;
        self.selection = self.selection.filter(|s| s.is_on_roof() == roof);
        if self.tool.is_for_roof() != roof && self.tool != Tool::Select {
            self.tool = Tool::Select;
            self.drawing.clear();
        }
        let screen = match self.selection {
            Some(Selection::Object(id)) => document::camera_of(plan, id).is_some(),
            _ => false,
        };
        self.binding &= screen && self.tool == Tool::Select && self.mode == Mode::Plan;
    }

    pub fn show_deck(&mut self, deck: usize) {
        if deck != self.deck {
            self.deck = deck;
            self.drawing.clear();
        }
        self.ship_view.roof = false;
        self.keep_valid();
    }

    pub fn show_roof_plan(&mut self) {
        self.show_deck(0);
        self.drawing.clear();
        self.ship_view.roof = true;
        self.keep_valid();
    }

    pub fn select(&mut self, selection: Selection) {
        let plan = &self.document.plan;
        let ways = match selection {
            Selection::Object(ObjectId::Stairs(i)) => plan.stairs.get(i).map(|s| s.upper_deck),
            Selection::Object(ObjectId::Outer(i)) => plan.outer_ways.get(i).map(|w| w.decks()[0]),
            _ => None,
        };
        let deck = selection.deck().or(ways);
        self.show_deck(deck.unwrap_or(self.deck));
        if selection.is_on_roof() {
            self.show_roof_plan();
        }
        self.selection = Some(selection);
        self.tool = Tool::Select;
        self.binding = false;
    }

    fn undo(&mut self) {
        self.drawing.clear();
        self.last_whole = None;
        // What was held may not be there any more.
        self.drag = None;
        self.document.undo();
    }

    fn redo(&mut self) {
        self.drawing.clear();
        self.last_whole = None;
        // What was held may not be there any more.
        self.drag = None;
        self.document.redo();
    }

    fn shortcuts(&mut self, ctx: &Context) {
        // While something is being dragged, its number must not change.
        if self.question.is_some() || self.drag.is_some() {
            return;
        }
        let pressed = |shortcut| ctx.input_mut(|i| i.consume_shortcut(&shortcut));
        // Those with shift first, because those without don't mind it.
        if pressed(SAVE_AS) {
            self.save_as(ctx, None);
        } else if pressed(SAVE) {
            self.save(ctx, None);
        } else if pressed(NEW) {
            self.start(ctx, Next::New);
        } else if pressed(OPEN) {
            self.start(ctx, Next::Open);
        } else if !self.files.downloads() && (pressed(QUIT) || pressed(WINDOW)) {
            self.start(ctx, Next::Close);
        }
        if ctx.egui_wants_keyboard_input() {
            return; // fields have their own
        }
        if pressed(REDO) || pressed(command(Key::Y)) {
            self.redo();
        } else if pressed(UNDO) {
            self.undo();
        }
        self.canvas_keys(ctx);
    }

    /// Those with a shortcut work like the keys, which fields for text want first.
    pub fn command(&mut self, ctx: &Context, command: Command) {
        let shortcut = match command {
            Command::New => NEW,
            Command::Open => OPEN,
            Command::Save => SAVE,
            Command::SaveAs => SAVE_AS,
            Command::Undo => UNDO,
            Command::Redo => REDO,
            Command::Close => QUIT,
            // While there is a question, only its answers count.
            _ if self.question.is_some() || self.drag.is_some() => return,
            Command::Ship(ship) => return self.start(ctx, Next::Ship(ship)),
            Command::Fit => return self.fit(),
            Command::Show(mode) => {
                self.drawing.clear();
                self.mode = if self.mode == mode { Mode::Plan } else { mode };
                return;
            }
        };
        let KeyboardShortcut { logical_key: key, modifiers } = shortcut;
        let press = Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        ctx.input_mut(|i| i.events.push(press));
        ctx.request_repaint();
    }

    #[cfg(any(test, target_os = "macos"))]
    pub fn ships(&self) -> Vec<Ship> {
        self.files.ships()
    }

    fn file_buttons(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let button = |ui: &mut Ui, text: &str, shortcut: KeyboardShortcut| {
            ui.button(text).on_hover_text(ui.ctx().format_shortcut(&shortcut)).clicked()
        };
        if button(ui, "New", NEW) {
            self.start(&ctx, Next::New);
        }
        let ships = ui.menu_button("Ships", |ui| {
            for ship in self.files.ships() {
                if ui.button(&ship.name).clicked() {
                    self.start(&ctx, Next::Ship(ship));
                }
            }
        });
        ships.response.on_hover_text("Those in res/ships");
        if button(ui, "Open", OPEN) {
            self.start(&ctx, Next::Open);
        }
        let downloads = self.files.downloads();
        if button(ui, if downloads { "Download" } else { "Save" }, SAVE) {
            self.save(&ctx, None);
        }
        if !downloads && button(ui, "Save as", SAVE_AS) {
            self.save_as(&ctx, None);
        }
        ui.separator();
        if ui.add_enabled_ui(self.document.can_undo(), |ui| button(ui, "Undo", UNDO)).inner {
            self.undo();
        }
        if ui.add_enabled_ui(self.document.can_redo(), |ui| button(ui, "Redo", REDO)).inner {
            self.redo();
        }
        ui.separator();
        if ui.button("Fit").on_hover_text("Shows the whole ship").clicked() {
            self.fit();
        }
    }

    fn menu(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            if !self.has_menu_bar {
                self.file_buttons(ui);
            }
            for (mode, name, hint) in [
                (Mode::Preview, "Preview", "What the game makes of it"),
                (Mode::Game, "In game", "What it looks like. The right mouse button turns it."),
            ] {
                let on = self.mode == mode;
                if ui.selectable_label(on, name).on_hover_text(hint).clicked() {
                    self.command(&ctx, Command::Show(mode));
                }
            }
            if self.mode == Mode::Game {
                ui.checkbox(&mut self.ship_view.roof, "Roof");
                ui.checkbox(&mut self.ship_view.full_bright, "Full brightness")
                    .on_hover_text("Lights everything the same, unlike in the game");
            }
            if self.mode != Mode::Plan {
                let seed = &mut self.evaluation.seed;
                ui.label("Seed");
                ui.add(eframe::egui::DragValue::new(seed).speed(0.1));
                if ui.button("Another").clicked() {
                    *seed = seed.wrapping_add(1);
                }
            }
            if !self.options.automatic {
                let outdated = self.evaluation.state(false) == State::Outdated;
                let button = ui.add_enabled(outdated, eframe::egui::Button::new("Evaluate"));
                let hint = "Builds the ship, to see whether that works. The preview shows it.";
                if button.on_hover_text(hint).clicked() {
                    self.evaluation.start();
                }
            }
            ui.separator();
            let star = if self.document.is_saved() { "" } else { " (unsaved changes)" };
            ui.label(format!("{}{star}", self.file_name()));
        });
    }

    fn start(&mut self, ctx: &Context, next: Next) {
        if self.document.is_saved() {
            self.go_on(ctx, next);
        } else {
            self.question = Some(Question::Unsaved(next));
        }
    }

    /// Only after making sure that nothing gets lost.
    fn go_on(&mut self, ctx: &Context, next: Next) {
        match next {
            Next::New => self.replace_document(Document::new(document::new_plan())),
            Next::Ship(Ship { name, from }) => {
                let document = match from {
                    ShipFrom::File(path) => match self.files.read(&path) {
                        Ok(Some(bytes)) => {
                            Document::opened(&path, String::from_utf8_lossy(&bytes).into_owned())
                        }
                        Ok(None) => Err(format!("{} isn't there any more", path.display())),
                        Err(e) => Err(format!("Could not open {}: {e}", path.display())),
                    },
                    ShipFrom::Program(text) => Floorplan::from_file(text)
                        .map(Document::new)
                        .map_err(|e| format!("Could not open {name}: {e}")),
                };
                match document {
                    Ok(document) => self.replace_document(document),
                    Err(message) => self.message = message,
                }
            }
            Next::Open => {
                let folder = self.document.path.as_ref().and_then(|path| path.parent());
                self.files.choose(ctx, folder.filter(|folder| !folder.as_os_str().is_empty()));
                self.question = Some(Question::Dialog(None));
            }
            Next::Dropped(file) => {
                self.files.read_dropped(ctx, file);
                self.question = Some(Question::Dialog(None));
            }
            Next::Close => {
                self.closing = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    fn replace_document(&mut self, document: Document) {
        let mut new = Self::empty(document, std::mem::replace(&mut self.files, Box::new(NoFiles)));
        std::mem::swap(&mut new.options, &mut self.options);
        // It is connected to the GPU.
        std::mem::swap(&mut new.ship_view, &mut self.ship_view);
        new.ship_view.fit();
        new.has_menu_bar = self.has_menu_bar;
        new.kept = self.kept.take();
        *self = new;
    }

    fn save(&mut self, ctx: &Context, next: Option<Next>) {
        match self.document.path.clone() {
            Some(path) => self.save_to(ctx, &path, false, next),
            None => self.save_as(ctx, next),
        }
    }

    fn save_as(&mut self, ctx: &Context, next: Option<Next>) {
        let name = files::name_for(&self.document.plan);
        let suggested = self.document.path.clone().unwrap_or(name.into());
        self.files.choose_place(ctx, &suggested);
        self.question = Some(Question::Dialog(next));
    }

    /// And then goes on, if it worked.
    fn save_to(&mut self, ctx: &Context, path: &Path, replace: bool, next: Option<Next>) {
        match files::save(&mut *self.files, &mut self.document, path, replace) {
            Ok(()) => {
                let done = if self.files.downloads() { "Downloaded" } else { "Saved" };
                self.message = format!("{done} {}", path.display());
                if let Some(next) = next {
                    self.go_on(ctx, next);
                }
            }
            Err(SaveError::WouldReplace) => {
                self.question = Some(Question::Replace { path: path.into(), next });
            }
            Err(SaveError::Failed(message)) => self.message = message,
        }
    }

    /// What was chosen in a dialog, or read from a file.
    fn take_answer(&mut self, ctx: &Context) {
        if !matches!(self.question, Some(Question::Dialog(_))) {
            return;
        }
        let Some(answer) = self.files.answer() else { return };
        let Some(Question::Dialog(next)) = self.question.take() else { return };
        self.message.clear();
        match answer {
            Ok(Answer::Open(path, text)) => match Document::opened(&path, text) {
                Ok(document) => self.replace_document(document),
                Err(message) => self.message = message,
            },
            Ok(Answer::SaveTo(chosen)) => {
                let mut path = chosen.clone();
                if path.extension().is_none() {
                    path.set_extension("json");
                }
                // The dialog has asked about replacing it, but not if it has another name now.
                self.save_to(ctx, &path, path == chosen, next);
            }
            Ok(Answer::Nothing) => {}
            Err(message) => self.message = message,
        }
    }

    /// For the next time, as long as it isn't saved.
    fn keep_copy(&mut self, throw_away: bool) {
        let unsaved = !self.document.is_saved() && !throw_away;
        self.files.set_unsaved(unsaved);
        // Until someone decided about the copy that is there, it stays.
        if matches!(self.question, Some(Question::Restore(_))) && !throw_away {
            return;
        }
        let current = unsaved.then(|| self.document.settled());
        if current == self.kept.as_ref() && !throw_away {
            return;
        }
        let copy = current.map(|plan| Copy {
            name: self.document.path.as_ref().map(|path| path.to_string_lossy().into_owned()),
            text: plan.to_file(),
        });
        self.kept = current.cloned();
        if let Err(e) = self.files.keep(copy.as_ref())
            && copy.is_some()
        {
            self.message =
                format!("The browser can't keep a copy of unsaved work, so save often: {e}");
        }
    }

    fn ask(&mut self, ctx: &Context) {
        self.take_answer(ctx);
        let Some(mut question) = self.question.take() else { return };
        let mut next = None;
        let mut keep = true;
        let response = Modal::new(Id::unique("question")).show(ctx, |ui| match &mut question {
            Question::Unsaved(then) => {
                ui.label("There are changes that are not saved.");
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        keep = false;
                        self.save(ctx, Some(then.clone()));
                    }
                    if ui.button("Throw them away").clicked() {
                        keep = false;
                        next = Some(then.clone());
                    }
                    keep &= !ui.button("Cancel").clicked();
                });
            }
            Question::Dialog(_) => {
                ui.label("Waiting for a file.");
                keep &= !ui.button("Cancel").clicked();
                if !keep {
                    self.files.forget();
                }
            }
            Question::Restore(copy) => {
                ui.label("There is work from last time that was not saved.");
                ui.horizontal(|ui| {
                    if ui.button("Go on with it").clicked() {
                        keep = false;
                        match Document::restored(copy) {
                            Ok(document) => self.replace_document(document),
                            Err(e) => self.message = format!("Could not open the old work: {e}"),
                        }
                    }
                    // For example because this is an old page, which doesn't know its format.
                    if ui.button("Save it to a file").clicked() {
                        let name = copy.name.clone().unwrap_or("unsaved.json".into());
                        if let Err(e) = self.files.write(Path::new(&name), &copy.text) {
                            self.message = format!("Could not save {name}: {e}");
                        }
                    }
                    if ui.button("Throw it away").clicked() {
                        keep = false;
                        // Until the first change there is nothing else to keep.
                        self.keep_copy(true);
                    }
                });
            }
            Question::Replace { path, next: then } => {
                ui.label(format!("{} already has something else in it.", path.display()));
                ui.horizontal(|ui| {
                    if ui.button("Replace it").clicked() {
                        keep = false;
                        self.save_to(ctx, path, true, then.take());
                    }
                    keep &= !ui.button("Cancel").clicked();
                });
            }
        });
        // Dialogs are closed with their own buttons, and old work must not get lost by accident.
        let stays = matches!(question, Question::Restore(_) | Question::Dialog(_));
        keep &= stays || !response.should_close();
        // Answers can lead to another question.
        if keep && self.question.is_none() {
            self.question = Some(question);
        }
        if let Some(next) = next {
            self.go_on(ctx, next);
        }
    }
}

/// The game mentions rooms as "room 1 on deck 0".
fn room_in(problem: &str) -> Option<Selection> {
    let mut words = problem.split_once("room ")?.1.split_whitespace();
    let room = words.next()?.parse().ok()?;
    let deck = words.nth(2)?.parse().ok()?;
    Some(Selection::Outline(OutlineId::Room { deck, room }))
}

impl eframe::App for Editor {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        Editor::ui(self, ui);
    }
}
