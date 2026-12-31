//! The whole window: what is open, the shortcuts, and the questions about files. The canvas and the
//! panels are in their own files.

use std::path::{Path, PathBuf};

use eframe::egui::{
    CentralPanel, Context, Id, Key, KeyboardShortcut, Modal, Modifiers, Panel, ScrollArea, Ui,
    ViewportCommand,
};
use sim::{Floorplan, Material};

use crate::{
    canvas::{Drag, Tool},
    document::{self, Document, ObjectId, SaveError, Selection},
    materials::{self, Walls},
    preview::Preview,
    problems::{Problem, problems},
    view::View,
};

pub struct Editor {
    pub document: Document,
    pub deck: usize,
    pub selection: Option<Selection>,
    pub tool: Tool,
    pub drag: Option<Drag>,
    /// The next click on a camera is for the selected screen.
    pub binding: bool,
    /// While the bend of an edge is being changed in the properties, in degrees.
    pub bending: Option<f32>,
    /// The corners of a room that is being drawn.
    pub drawing: Vec<glam::Vec2>,
    pub view: View,
    pub options: Options,
    /// The canvas shows what the game would build, and not the floorplan.
    pub preview: Option<Preview>,
    /// What the paint tool paints with. `None` takes the paint away.
    pub material: Option<Material>,
    pub walls: Walls,
    /// The last floorplan with walls that could be built, while those of the current one can't.
    last_whole: Option<Floorplan>,
    /// Of the floorplan next to them.
    problems: (Floorplan, Vec<Problem>),
    question: Option<Question>,
    /// What happened last, at the bottom of the window.
    pub message: String,
    fitted: bool,
    /// The user has decided to close the window.
    closing: bool,
    title: String,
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
}

/// What to do once nothing unsaved gets lost by it.
#[derive(Clone, Debug, PartialEq)]
enum Next {
    New,
    /// The ship that comes with the game.
    Example,
    Open,
    Close,
}

enum Question {
    Unsaved(Next),
    /// Which file to open, or to save to. Then there may be something to do after that.
    File {
        save: bool,
        path: String,
        next: Option<Next>,
    },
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
    pub fn new(document: Document) -> Self {
        let mut editor = Self {
            problems: (Floorplan::default(), Vec::new()),
            document,
            deck: 0,
            selection: None,
            tool: Tool::Select,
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
            },
            preview: None,
            material: Some(Material::WornMetal),
            walls: Walls::default(),
            last_whole: None,
            question: None,
            message: String::new(),
            fitted: false,
            closing: false,
            title: String::new(),
        };
        editor.check();
        editor
    }

    pub fn problems(&self) -> &[Problem] {
        &self.problems.1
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
        let star = if self.document.is_saved() { "" } else { " *" };
        let title = format!("{}{star} - Floorplan editor", self.file_name());
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    /// Shows the whole ship from the next frame on.
    pub fn fit(&mut self) {
        self.fitted = false;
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
        let screen = match self.selection {
            Some(Selection::Object(id)) => document::camera_of(plan, id).is_some(),
            _ => false,
        };
        self.binding &= screen && self.tool == Tool::Select && self.preview.is_none();
    }

    pub fn show_deck(&mut self, deck: usize) {
        if deck != self.deck {
            self.deck = deck;
            self.drawing.clear();
        }
        self.keep_valid();
    }

    pub fn select(&mut self, selection: Selection) {
        let stairs = match selection {
            Selection::Object(ObjectId::Stairs(i)) => self.document.plan.stairs.get(i),
            _ => None,
        };
        let deck = selection.deck().or(stairs.map(|s| s.upper_deck));
        self.show_deck(deck.unwrap_or(self.deck));
        self.selection = Some(selection);
        self.tool = Tool::Select;
        self.binding = false;
    }

    fn undo(&mut self) {
        self.drawing.clear();
        self.last_whole = None;
        self.document.undo();
    }

    fn redo(&mut self) {
        self.drawing.clear();
        self.last_whole = None;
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
            self.save_as(None);
        } else if pressed(SAVE) {
            self.save(None);
        } else if pressed(NEW) {
            self.start(ctx, Next::New);
        } else if pressed(OPEN) {
            self.start(ctx, Next::Open);
        } else if pressed(QUIT) || pressed(WINDOW) {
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

    fn menu(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            let button = |ui: &mut Ui, text: &str, shortcut: KeyboardShortcut| {
                ui.button(text).on_hover_text(ui.ctx().format_shortcut(&shortcut)).clicked()
            };
            if button(ui, "New", NEW) {
                self.start(&ctx, Next::New);
            }
            if ui.button("Example").on_hover_text("The freighter from the game").clicked() {
                self.start(&ctx, Next::Example);
            }
            if button(ui, "Open", OPEN) {
                self.start(&ctx, Next::Open);
            }
            if button(ui, "Save", SAVE) {
                self.save(None);
            }
            if button(ui, "Save as", SAVE_AS) {
                self.save_as(None);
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
            let mut on = self.preview.is_some();
            if ui
                .toggle_value(&mut on, "Preview")
                .on_hover_text("What the game makes of it")
                .changed()
            {
                self.drawing.clear();
                self.preview = on.then(Preview::default);
            }
            if let Some(preview) = &mut self.preview {
                ui.label("Seed");
                ui.add(eframe::egui::DragValue::new(&mut preview.seed).speed(0.1));
                if ui.button("Another").clicked() {
                    preview.seed = preview.seed.wrapping_add(1);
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
            Next::Example => self.replace_document(Document::new(Floorplan::demo())),
            Next::Open => {
                let path = self.suggested_path();
                self.question = Some(Question::File { save: false, path, next: None });
            }
            Next::Close => {
                self.closing = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    fn replace_document(&mut self, document: Document) {
        let options = std::mem::replace(self, Self::new(document)).options;
        self.options = options;
    }

    fn suggested_path(&self) -> String {
        let path = self
            .document
            .path
            .clone()
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default().join("ship.json"));
        path.display().to_string()
    }

    fn save(&mut self, next: Option<Next>) -> Option<Next> {
        match self.document.path.clone() {
            Some(path) => self.save_to(&path, false, next),
            None => {
                self.save_as(next);
                None
            }
        }
    }

    fn save_as(&mut self, next: Option<Next>) {
        self.question = Some(Question::File { save: true, path: self.suggested_path(), next });
    }

    /// Returns what to do next if it worked.
    fn save_to(&mut self, path: &Path, replace: bool, next: Option<Next>) -> Option<Next> {
        match self.document.save(path, replace) {
            Ok(()) => {
                self.message = format!("Saved {}", path.display());
                return next;
            }
            Err(SaveError::WouldReplace) => {
                self.question = Some(Question::Replace { path: path.into(), next });
            }
            Err(SaveError::Failed(message)) => self.message = message,
        }
        None
    }

    fn ask(&mut self, ctx: &Context) {
        let Some(mut question) = self.question.take() else { return };
        let mut next = None;
        let mut keep = true;
        let response = Modal::new(Id::unique("question")).show(ctx, |ui| match &mut question {
            Question::Unsaved(then) => {
                ui.label("There are changes that are not saved.");
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        keep = false;
                        next = self.save(Some(then.clone()));
                    }
                    if ui.button("Throw them away").clicked() {
                        keep = false;
                        next = Some(then.clone());
                    }
                    keep &= !ui.button("Cancel").clicked();
                });
            }
            Question::File { save, path, next: then } => {
                ui.set_width(480.0);
                let name = if *save { "Save" } else { "Open" };
                ui.heading(name);
                let field = eframe::egui::TextEdit::singleline(path).desired_width(f32::INFINITY);
                let field = ui.add(field);
                let mut done = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if !field.has_focus() && !done && ui.memory(|m| m.focused().is_none()) {
                    field.request_focus();
                }
                done |= files(ui, path, !*save);
                ui.horizontal(|ui| {
                    done |= ui.button(name).clicked();
                    keep &= !ui.button("Cancel").clicked();
                });
                ui.label(&self.message);
                if !done {
                    return;
                }
                let mut path = PathBuf::from(path.trim());
                if *save {
                    if path.extension().is_none() {
                        path.set_extension("json");
                    }
                    self.message.clear();
                    next = self.save_to(&path, false, then.take());
                    // Otherwise it stays, to try another path.
                    keep = !self.document.is_saved() && self.question.is_none();
                } else {
                    match Document::open(&path) {
                        Ok(document) => {
                            self.replace_document(document);
                            keep = false;
                        }
                        Err(message) => self.message = message,
                    }
                }
            }
            Question::Replace { path, next: then } => {
                ui.label(format!("{} already has something else in it.", path.display()));
                ui.horizontal(|ui| {
                    if ui.button("Replace it").clicked() {
                        keep = false;
                        next = self.save_to(path, true, then.take());
                    }
                    keep &= !ui.button("Cancel").clicked();
                });
            }
        });
        keep &= !response.should_close();
        // Answers can lead to another question.
        if keep && self.question.is_none() {
            self.question = Some(question);
        }
        if let Some(next) = next {
            self.go_on(ctx, next);
        }
    }
}

/// Lists the folder that a path is in. Clicking changes the path, and a double click also decides.
fn files(ui: &mut Ui, path: &mut String, decide: bool) -> bool {
    let typed = PathBuf::from(&*path);
    let folder = if typed.is_dir() { typed } else { typed.parent().unwrap_or(&typed).into() };
    let mut entries: Vec<PathBuf> = std::fs::read_dir(&folder)
        .map(|entries| entries.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    let hidden = |p: &PathBuf| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
    entries.retain(|p| !hidden(p) && (p.is_dir() || p.extension().is_some_and(|e| e == "json")));
    entries.sort_by_key(|p| (!p.is_dir(), p.clone()));
    let mut decided = false;
    ScrollArea::vertical().max_height(220.0).auto_shrink([false, true]).show(ui, |ui| {
        if let Some(above) = folder.parent()
            && ui.selectable_label(false, "..").clicked()
        {
            *path = format!("{}{}", above.display(), std::path::MAIN_SEPARATOR);
        }
        for entry in entries {
            let name = entry.file_name().unwrap_or_default().to_string_lossy();
            let end = if entry.is_dir() { "/" } else { "" };
            let shown = entry.display().to_string();
            let response = ui.selectable_label(*path == shown, format!("{name}{end}"));
            if response.clicked() {
                *path = shown + end;
            }
            decided |= decide && end.is_empty() && response.double_clicked();
        }
    });
    decided
}

impl eframe::App for Editor {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        Editor::ui(self, ui);
    }
}
