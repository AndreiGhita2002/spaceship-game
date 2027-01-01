//! Uses the whole editor with a pretended mouse and keyboard.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    path::{Path, PathBuf},
    rc::Rc,
};

use eframe::egui::{
    Context, DroppedFileHandle, Event, Key, Modifiers, PointerButton, Pos2, Shape, ViewportCommand,
    ViewportId,
};
use glam::{Vec2, vec2};
use sim::{Fitting, Floorplan, MachineKind, Material, OpeningKind, RoomKind, StairsKind};

use crate::{
    app::{Editor, Mode},
    canvas::Tool,
    document::{self, Document, ObjectId, OutlineId, Selection, tests::small_ship},
    evaluation::State,
    files::{Answer, Copy, Files, NoFiles},
    geometry::same,
    headless::Stage,
};

fn editor(plan: Floorplan) -> Editor {
    Editor::new(Document::new(plan), Box::new(NoFiles))
}

impl Stage {
    fn small() -> Self {
        Self::new(editor(small_ship()), [1400, 900])
    }

    fn at(&self, p: Vec2) -> Pos2 {
        self.editor.view.to_screen(p)
    }

    fn button(&mut self, pos: Pos2, button: PointerButton, pressed: bool) {
        let modifiers = Modifiers::NONE;
        self.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton { pos, button, pressed, modifiers },
        ]);
    }

    fn click(&mut self, at: Vec2) {
        let pos = self.at(at);
        self.button(pos, PointerButton::Primary, true);
        self.button(pos, PointerButton::Primary, false);
        // Long enough for the next one not to be a double click.
        for _ in 0..12 {
            self.frame(Vec::new());
        }
    }

    fn drag(&mut self, from: Vec2, to: Vec2) {
        let (from, to) = (self.at(from), self.at(to));
        self.button(from, PointerButton::Primary, true);
        for i in 1..=5 {
            self.frame(vec![Event::PointerMoved(from.lerp(to, i as f32 / 5.0))]);
        }
        self.button(to, PointerButton::Primary, false);
        self.frame(Vec::new());
    }

    /// Clicks the button with this text, wherever it is. The one on top, if there are several.
    fn press(&mut self, text: &str) {
        let output = self.frame(Vec::new());
        let at = output.shapes.iter().rev().find_map(|clipped| match &clipped.shape {
            Shape::Text(shape) if shape.galley.text() == text => {
                Some(shape.visual_bounding_rect().center())
            }
            _ => None,
        });
        let at = at.unwrap_or_else(|| panic!("there is no {text}"));
        self.button(at, PointerButton::Primary, true);
        self.button(at, PointerButton::Primary, false);
        self.frame(Vec::new());
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            let physical_key = None;
            self.frame(vec![Event::Key { key, physical_key, pressed, repeat: false, modifiers }]);
        }
    }

    fn has_corner(&self, outline: OutlineId, at: Vec2) -> bool {
        let outline = crate::document::outline(&self.editor.document.plan, outline).unwrap();
        outline.iter().any(|c| same(c.at, at))
    }
}

const BRIDGE: OutlineId = OutlineId::Room { deck: 0, room: 0 };

#[test]
fn dragging_a_corner_is_one_step_to_undo() {
    let mut stage = Stage::small();
    stage.drag(vec2(7.0, 6.0), vec2(7.52, 7.03));
    let to = vec2(7.5, 7.0);
    assert!(stage.has_corner(OutlineId::Hull, to) && stage.has_corner(BRIDGE, to));
    assert!(stage.has_corner(OutlineId::Room { deck: 1, room: 0 }, to));
    assert!(!stage.editor.document.is_saved());
    stage.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(stage.editor.document.plan, small_ship());
    stage.key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(stage.has_corner(BRIDGE, to));
}

#[test]
fn a_single_outline_can_be_changed_alone() {
    let mut stage = Stage::small();
    stage.editor.options.together = false;
    stage.click(vec2(3.0, 8.0));
    assert_eq!(stage.editor.selection, Some(Selection::Outline(BRIDGE)));
    stage.drag(vec2(7.0, 6.0), vec2(6.0, 7.0));
    assert!(stage.has_corner(BRIDGE, vec2(6.0, 7.0)));
    assert!(stage.has_corner(OutlineId::Hull, vec2(7.0, 6.0)));
}

#[test]
fn passing_another_corner_does_not_take_it_along() {
    let mut stage = Stage::small();
    // From the wall between the rooms over the corner of the hull.
    stage.drag(vec2(1.0, 6.0), vec2(7.0, 6.0));
    stage.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(stage.editor.document.plan, small_ship());
}

#[test]
fn edges_bend_by_dragging_their_middle() {
    let mut stage = Stage::small();
    stage.editor.select(Selection::Outline(OutlineId::Hull));
    // The straight part of the bow.
    stage.drag(vec2(0.0, 12.0), vec2(0.0, 13.0));
    let plan = &stage.editor.document.plan;
    let bend = |outline: &[sim::Corner]| {
        outline.iter().find(|c| same(c.at, vec2(3.0, 12.0))).unwrap().bend
    };
    // The window is in the way of the handle, so that was moved instead, and stays on the wall.
    assert_eq!(bend(&plan.outline), 0.0);
    assert_eq!(plan.decks[0].openings[2].at, vec2(0.0, 12.0));

    stage.editor.document.plan.decks[0].openings.remove(2);
    stage.drag(vec2(0.0, 12.0), vec2(0.0, 13.0));
    let plan = &stage.editor.document.plan;
    assert!(bend(&plan.outline) > 1.0, "{}", bend(&plan.outline));
    assert_eq!(bend(&plan.outline), bend(&plan.decks[0].rooms[0].outline));
}

#[test]
fn rooms_are_drawn_by_clicking_their_corners() {
    let mut stage = Stage::new(editor(document::new_plan()), [1400, 900]);
    stage.editor.tool = Tool::Room;
    // Along the round part of the bow, in the wrong direction, and closed with a click on the start.
    for at in [(3.0, 12.0), (7.0, 6.0), (0.0, 6.0), (0.0, 9.0), (3.0, 12.0)] {
        stage.click(at.into());
    }
    let rooms = &stage.editor.document.plan.decks[0].rooms;
    assert_eq!(rooms.len(), 1);
    assert_eq!(rooms[0].outline.len(), 4);
    assert!(rooms[0].outline.iter().any(|c| (c.bend - 0.8).abs() < 1e-3));
    let problems = crate::problems::problems(&stage.editor.document.plan);
    assert_eq!(problems, [], "it is a corridor until something is chosen");
}

#[test]
fn outer_ways_snap_to_the_hull_and_can_be_flipped_and_mirrored() {
    let mut stage = Stage::small();
    stage.editor.show_deck(1);
    stage.editor.tool = Tool::Outer(sim::OuterKind::Stairs);
    stage.click(vec2(7.8, 1.0));
    let way = |stage: &Stage, index: usize| stage.editor.document.plan.outer_ways[index];
    let placed = way(&stage, 0);
    assert_eq!((placed.at, placed.upper_deck), (vec2(7.0, 1.0), Some(0)));
    assert_eq!(stage.editor.selection, Some(Selection::Object(ObjectId::Outer(0))));
    stage.key(Key::R, Modifiers::NONE);
    assert!(way(&stage, 0).clockwise && !placed.clockwise);
    let plan = &mut stage.editor.document.plan;
    assert_eq!(document::mirror_outer(plan, 0), 1);
    assert_eq!((plan.outer_ways[1].at, plan.outer_ways[1].clockwise), (vec2(-7.0, 1.0), false));
    // Dragged along the hull, in front of an engine.
    document::move_object(plan, ObjectId::Outer(1), vec2(-3.0, -14.0));
    assert_eq!(plan.outer_ways[1].at, vec2(-3.0, -12.0));
    plan.outer_ways[1].upper_deck = None;
    let problem = crate::problems::problems(plan)
        .into_iter()
        .find(|problem| problem.at == Some(Selection::Object(ObjectId::Outer(1))));
    assert!(problem.unwrap().text.contains("engine"));
    // From the top deck they go to the roof.
    stage.editor.select(Selection::Object(ObjectId::Outer(0)));
    assert_eq!(stage.editor.deck, 1);
    stage.editor.show_deck(0);
    stage.editor.tool = Tool::Outer(sim::OuterKind::Rungs);
    stage.click(vec2(7.8, 8.0));
    assert_eq!(way(&stage, 2).upper_deck, None);
    document::remove_deck(&mut stage.editor.document.plan, 1);
    assert_eq!(stage.editor.document.plan.outer_ways.len(), 2, "only those from and to it");
}

#[test]
fn objects_are_placed_turned_and_deleted() {
    let mut stage = Stage::small();
    stage.editor.tool = Tool::Mount(MachineKind::Turret(0));
    stage.click(vec2(7.8, 2.0));
    let mount = stage.editor.document.plan.decks[0].mounts[3];
    assert_eq!((mount.kind, mount.at), (MachineKind::Turret(1), vec2(7.0, 2.0)));
    stage.editor.tool = Tool::Opening(OpeningKind::Door);
    stage.click(vec2(1.2, -5.1));
    assert_eq!(stage.editor.document.plan.decks[0].openings[4].at, vec2(1.0, -5.0));
    stage.key(Key::Delete, Modifiers::NONE);
    assert_eq!(stage.editor.document.plan.decks[0].openings.len(), 4);
    stage.key(Key::Escape, Modifiers::NONE);

    // Not on its arrow, but anywhere on it.
    stage.click(vec2(-5.5, -8.0));
    assert_eq!(stage.editor.selection, Some(Selection::Object(ObjectId::Stairs(0))));
    stage.key(Key::R, Modifiers::NONE);
    let stairs = stage.editor.document.plan.stairs[0];
    assert!(stairs.rect.size().distance(vec2(5.0, 1.5)) < 1e-3);
    assert_eq!(stairs.down, Vec2::X);
    stage.drag(vec2(-5.5, -6.5), vec2(-3.5, -4.5));
    let middle = stage.editor.document.plan.stairs[0].rect.center();
    assert!(middle.distance(vec2(-4.0, -4.5)) < 1e-3, "{middle}");
}

#[test]
fn unsaved_changes_are_not_lost_without_asking() {
    let mut stage = Stage::small();
    stage.editor.document.plan.needs.push(RoomKind::Corridor);
    stage.frame(Vec::new());
    let changed = stage.editor.document.plan.clone();
    stage.key(Key::N, Modifiers::COMMAND);
    assert_eq!(stage.editor.document.plan, changed);
    // The question is in the way of everything else.
    stage.drag(vec2(7.0, 6.0), vec2(7.5, 7.0));
    stage.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(stage.editor.document.plan, changed);
    stage.key(Key::Escape, Modifiers::NONE);
    stage.key(Key::Z, Modifiers::COMMAND);
    assert!(stage.editor.document.is_saved());
    stage.key(Key::N, Modifiers::COMMAND);
    assert_eq!(stage.editor.document.plan, crate::document::new_plan());
}

#[test]
fn the_window_only_closes_when_nothing_gets_lost() {
    let commands = |stage: &mut Stage, closing: bool| {
        let output = stage.frame_with(Vec::new(), closing);
        output.viewport_output[&ViewportId::ROOT].commands.clone()
    };
    let mut stage = Stage::small();
    // It stops the first one, but then closes by itself.
    assert!(commands(&mut stage, true).contains(&ViewportCommand::Close));
    let mut stage = Stage::small();
    stage.editor.document.plan.name = "Changed".into();
    let found = commands(&mut stage, true);
    assert!(found.contains(&ViewportCommand::CancelClose), "{found:?}");
    assert!(!found.contains(&ViewportCommand::Close));
}

/// Files in memory, with someone who always answers the same.
#[derive(Clone, Default)]
struct Memory(Rc<RefCell<Contents>>);

#[derive(Default)]
struct Contents {
    files: BTreeMap<PathBuf, String>,
    answer: Option<PathBuf>,
    asked: Option<bool>,
    kept: Option<Copy>,
    full: bool,
}

impl Files for Memory {
    fn choose(&mut self, _: &Context, _: Option<&Path>) {
        self.0.borrow_mut().asked = Some(false);
    }

    fn choose_place(&mut self, _: &Context, suggested: &Path) {
        let mut contents = self.0.borrow_mut();
        contents.asked = Some(true);
        contents.answer.get_or_insert(suggested.into());
    }

    fn read_dropped(&mut self, _: &Context, file: DroppedFileHandle) {
        let mut contents = self.0.borrow_mut();
        contents.asked = Some(false);
        contents.answer = Some(file.path().into());
    }

    fn answer(&mut self) -> Option<Result<Answer, String>> {
        let mut contents = self.0.borrow_mut();
        let saving = contents.asked?;
        let path = contents.answer.take()?;
        contents.asked = None;
        if saving {
            return Some(Ok(Answer::SaveTo(path)));
        }
        let text = contents.files.get(&path).cloned().ok_or("it isn't there".into());
        Some(text.map(|text| Answer::Open(path, text)))
    }

    fn forget(&mut self) {}

    fn read(&self, path: &Path) -> Result<Option<Vec<u8>>, String> {
        Ok(self.0.borrow().files.get(path).map(|text| text.clone().into_bytes()))
    }

    fn write(&mut self, path: &Path, text: &str) -> Result<(), String> {
        self.0.borrow_mut().files.insert(path.into(), text.into());
        Ok(())
    }

    fn keep(&mut self, copy: Option<&Copy>) -> Result<(), String> {
        let mut contents = self.0.borrow_mut();
        if contents.full {
            return Err("it is full".into());
        }
        contents.kept = copy.cloned();
        Ok(())
    }

    fn kept(&self) -> Result<Option<Copy>, String> {
        Ok(self.0.borrow().kept.clone())
    }
}

impl Memory {
    fn stage(&self, plan: Floorplan) -> Stage {
        Stage::new(Editor::new(Document::new(plan), Box::new(self.clone())), [1400, 900])
    }

    fn answer(&self, path: &str) {
        self.0.borrow_mut().answer = Some(path.into());
    }

    fn plan(&self, path: &str) -> Floorplan {
        Floorplan::from_file(&self.0.borrow().files[Path::new(path)]).unwrap()
    }
}

#[test]
fn files_are_saved_and_opened() {
    let files = Memory::default();
    let mut stage = files.stage(small_ship());
    // Without the ending, which is added.
    files.answer("one");
    stage.key(Key::S, Modifiers::COMMAND);
    stage.frame(Vec::new());
    assert_eq!(files.plan("one.json"), small_ship());
    stage.editor.document.plan.name = "Changed".into();
    stage.key(Key::S, Modifiers::COMMAND);
    assert_eq!(files.plan("one.json").name, "Changed", "it doesn't ask again");
    assert!(stage.editor.document.is_saved());

    // Another ship doesn't replace it, because the dialog didn't ask about this name.
    let mut other = files.stage(Floorplan::demo());
    files.answer("one");
    other.key(Key::S, Modifiers::COMMAND);
    other.frame(Vec::new());
    assert!(other.editor.is_asking());
    assert_eq!(files.plan("one.json").name, "Changed");
    other.key(Key::Escape, Modifiers::NONE);
    assert!(!other.editor.is_asking());

    // Opening asks about unsaved changes first, and then goes on after saving them.
    other.editor.document.plan.name = "Mine".into();
    other.key(Key::O, Modifiers::COMMAND);
    other.frame(Vec::new());
    files.answer("mine.json");
    other.press("Save");
    assert_eq!(files.plan("mine.json").name, "Mine");
    // It asks for the next one now.
    files.answer("one.json");
    other.frame(Vec::new());
    assert_eq!(other.editor.document.plan.name, "Changed");
    // What can't be read changes nothing.
    files.answer("nothing.json");
    other.key(Key::O, Modifiers::COMMAND);
    other.frame(Vec::new());
    assert!(other.editor.message.contains("isn't there"));
    assert_eq!(other.editor.document.plan.name, "Changed");
}

#[test]
fn unsaved_work_is_offered_the_next_time() {
    let files = Memory::default();
    let mut stage = files.stage(small_ship());
    assert_eq!(files.0.borrow().kept, None);
    stage.editor.document.plan.name = "Not saved".into();
    stage.frame(Vec::new());
    drop(stage);

    let mut stage = files.stage(document::new_plan());
    // Neither waiting nor Escape lose it.
    stage.key(Key::Escape, Modifiers::NONE);
    assert!(stage.editor.is_asking() && files.0.borrow().kept.is_some());
    stage.press("Go on with it");
    assert_eq!(stage.editor.document.plan.name, "Not saved");
    assert!(!stage.editor.document.is_saved());
    assert!(files.0.borrow().kept.is_some(), "it still isn't saved");
    files.answer("ship.json");
    stage.key(Key::S, Modifiers::COMMAND);
    stage.frame(Vec::new());
    assert_eq!(files.0.borrow().kept, None);

    stage.editor.document.plan.name = "Again".into();
    stage.frame(Vec::new());
    let mut stage = files.stage(document::new_plan());
    stage.press("Throw it away");
    assert!(!stage.editor.is_asking());
    assert_eq!(files.0.borrow().kept, None);
    assert_eq!(stage.editor.document.plan, document::new_plan());

    files.0.borrow_mut().full = true;
    stage.editor.document.plan.name = "Too much".into();
    stage.frame(Vec::new());
    assert!(stage.editor.message.contains("it is full"));
}

#[test]
fn rooms_that_can_not_be_reached_are_a_problem() {
    // High enough for all tools, as they scroll otherwise.
    let mut stage = Stage::new(editor(small_ship()), [1400, 1200]);
    let wait = |stage: &mut Stage| (0..60).for_each(|_| _ = stage.frame(Vec::new()));
    wait(&mut stage);
    assert_eq!(stage.editor.problems(), []);
    stage.editor.document.plan.decks[0].openings.remove(1);
    wait(&mut stage);
    let problems = stage.editor.problems();
    assert!(problems[0].text.contains("can't be reached"), "{problems:?}");
    let Some(Selection::Outline(OutlineId::Room { deck: 0, .. })) = problems[0].at else {
        panic!("{problems:?}");
    };

    // Only when asked.
    stage.press("Evaluate automatically");
    stage.key(Key::Z, Modifiers::COMMAND);
    wait(&mut stage);
    assert_eq!(stage.editor.evaluation.state(false), State::Outdated);
    stage.press("Evaluate");
    wait(&mut stage);
    assert_eq!(stage.editor.evaluation.state(false), State::Current);
    assert_eq!(stage.editor.problems(), []);
}

/// Draws a small ship with nothing but the mouse, and only chooses what the rooms are without it.
#[test]
fn a_whole_ship_can_be_made_from_nothing() {
    let new = editor(document::new_plan());
    let mut stage = Stage::new(new, [1400, 900]);
    let rooms: [(&[(f32, f32)], RoomKind); 3] = [
        (&[(-7.0, 6.0), (7.0, 6.0), (3.0, 12.0), (-3.0, 12.0)], RoomKind::Bridge),
        (&[(-7.0, 6.0), (-7.0, -12.0), (0.0, -12.0), (0.0, 6.0)], RoomKind::Corridor),
        (&[(0.0, -12.0), (7.0, -12.0), (7.0, 6.0), (0.0, 6.0)], RoomKind::Engineering),
    ];
    for (outline, kind) in rooms {
        stage.editor.tool = Tool::Room;
        for at in outline.iter().chain(&outline[..1]) {
            stage.click((*at).into());
        }
        let Some(Selection::Outline(OutlineId::Room { room, .. })) = stage.editor.selection else {
            panic!("the new room is not selected");
        };
        let choice = sim::Choice { kind, weight: 10.0 };
        stage.editor.document.plan.decks[0].rooms[room].can_be.push(choice);
        stage.frame(Vec::new());
    }
    stage.editor.tool = Tool::Opening(OpeningKind::Door);
    stage.click(vec2(-2.0, 6.0));
    stage.click(vec2(0.0, -3.0));
    // The screen comes first, on the side of the bridge, and gets a new camera at the stern.
    stage.editor.tool = Tool::Opening(OpeningKind::ALL[3]);
    stage.click(vec2(3.5, 6.2));
    assert!(stage.editor.problems()[0].text.contains("isn't there"));
    stage.press("Click a camera");
    assert!(stage.editor.binding && stage.editor.tool == Tool::Select);
    stage.click(vec2(2.0, -12.0));
    assert!(!stage.editor.binding);
    assert_eq!(stage.editor.problems(), []);

    let plan = &stage.editor.document.plan;
    let ship = plan.build(1).unwrap();
    let screen = ship.decks[0].screens[0];
    let (_, camera) = ship.camera(screen.camera).unwrap();
    assert!(camera.middle.distance(vec2(2.0, -12.0)) < 1.0);
    let OpeningKind::Screen { facing, .. } = plan.decks[0].openings[2].kind else {
        panic!("not a screen");
    };
    assert_eq!(facing, Vec2::Y);
}

#[test]
fn screens_are_bound_by_clicking_cameras_of_any_deck() {
    let mut stage = Stage::new(editor(Floorplan::demo()), [1400, 900]);
    // One camera on each deck, and the screen between the bridge and the room behind it.
    stage.editor.show_deck(1);
    stage.editor.tool = Tool::Mount(MachineKind::Camera(0));
    stage.click(vec2(0.0, 12.0));
    assert_eq!(stage.editor.document.plan.decks[1].mounts[2].kind, MachineKind::Camera(1));
    let screen = ObjectId::Opening { deck: 0, index: 6 };
    let camera = |stage: &Stage| {
        crate::document::camera_of(&stage.editor.document.plan, screen).expect("a screen")
    };
    stage.editor.select(Selection::Object(screen));
    assert_eq!(camera(&stage), 0);
    stage.editor.binding = true;
    // Nothing is there, so it keeps waiting.
    stage.click(vec2(3.0, -3.0));
    assert!(stage.editor.binding);
    stage.click(vec2(0.0, 12.4));
    assert_eq!((camera(&stage), stage.editor.binding), (1, false));
    assert_eq!(stage.editor.selection, Some(Selection::Object(screen)));
    stage.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(camera(&stage), 0);
    // Escape stops it.
    stage.editor.binding = true;
    stage.key(Key::Escape, Modifiers::NONE);
    assert!(!stage.editor.binding);
}

impl Stage {
    fn materials(&self) -> &[sim::WallMaterial] {
        &self.editor.document.plan.decks[0].materials
    }

    /// Clicks while a key like shift is held.
    fn click_with(&mut self, at: Vec2, modifiers: Modifiers) {
        let pos = self.at(at);
        for pressed in [true, false] {
            let button = PointerButton::Primary;
            self.frame(vec![
                Event::ModifiersChanged(modifiers),
                Event::PointerMoved(pos),
                Event::PointerButton { pos, button, pressed, modifiers },
            ]);
        }
        self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    }
}

#[test]
fn walls_and_floors_are_painted() {
    let mut stage = Stage::small();
    stage.press("Paint");
    stage.press("Moss");
    assert_eq!((stage.editor.tool, stage.editor.material), (Tool::Paint, Some(Material::Moss)));
    stage.click(vec2(-5.0, 6.2));
    assert_eq!(stage.materials().len(), 1);
    assert_eq!((stage.materials()[0].at.y, stage.materials()[0].facing), (6.0, Vec2::Y));
    stage.click(vec2(-5.0, 6.2));
    assert_eq!(stage.materials().len(), 1);
    // Along the other side of the wall, over the door, in one step.
    stage.drag(vec2(-6.0, 5.8), vec2(0.5, 5.8));
    let below = stage.materials().iter().filter(|m| m.facing.distance(Vec2::NEG_Y) < 0.01);
    assert!(below.count() >= 3);
    stage.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(stage.materials().len(), 1);

    // The floor, and only that, although the drag goes over a wall.
    stage.drag(vec2(-5.0, 2.0), vec2(4.0, 2.0));
    let floors: Vec<_> =
        stage.editor.document.plan.decks[0].rooms.iter().map(|r| r.floor).collect();
    assert_eq!(floors, [None, Some(Material::Moss), Some(Material::Moss)]);
    assert_eq!(stage.materials().len(), 1);

    // Pick something else up, and use it for a whole room.
    stage.editor.document.plan.decks[0].rooms[2].floor = Some(Material::Bone);
    stage.click_with(vec2(4.0, 0.0), Modifiers::ALT);
    assert_eq!(stage.editor.material, Some(Material::Bone));
    stage.click_with(vec2(4.0, 0.0), Modifiers::SHIFT);
    let bones = stage.materials().iter().filter(|m| m.material == Material::Bone).count();
    assert!(bones > 20, "{bones}");
    stage.press("As usual");
    stage.click_with(vec2(4.0, 0.0), Modifiers::SHIFT);
    stage.click(vec2(-5.0, 6.2));
    assert_eq!(stage.materials(), []);
    assert_eq!(stage.editor.problems(), []);
}

#[test]
fn rooms_can_be_next_to_each_other_without_a_wall() {
    let mut stage = Stage::small();
    // Painted on both sides, and with a door, which doesn't matter any more.
    stage.editor.tool = Tool::Paint;
    stage.click_with(vec2(4.0, 0.0), Modifiers::SHIFT);
    let before = stage.editor.document.plan.clone();
    let rooms = before.decks[0].rooms.len();
    stage.editor.tool = Tool::Wall(None);
    stage.click(vec2(1.0, -5.0));
    assert_eq!(stage.editor.problems(), []);
    let plan = stage.editor.document.plan.clone();
    assert_eq!((plan.decks[0].walls.len(), plan.decks[0].walls[0].kind), (1, None));
    assert!(plan.decks[0].materials.len() < before.decks[0].materials.len());
    let ship = plan.build(1).unwrap();
    assert!(ship.decks[0].segments.iter().all(|s| (s.middle() - vec2(1.0, -5.0)).length() > 1.0));
    assert!(ship.decks[0].rooms.len() >= rooms);
    stage.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(stage.editor.document.plan, before);
    // Not in the hull.
    let wall = sim::WallChoice { at: vec2(7.0, -5.0), kind: None };
    stage.editor.document.plan.decks[0].walls.push(wall);
    stage.frame(Vec::new());
    let problems = stage.editor.problems();
    assert!(problems.iter().any(|p| p.text.contains("hull needs a wall")), "{problems:?}");
}

#[test]
fn walls_of_the_selected_room_are_selected_with_a_click() {
    for zoom in [1.0, 20.0] {
        let mut stage = Stage::small();
        // Both rooms have this wall, so it is the one of the room that was selected.
        for (room, inside) in [(1, vec2(0.0, -4.4)), (2, vec2(2.0, -4.4))] {
            stage.editor.view.center = vec2(1.0, -4.5);
            stage.editor.view.scale = 20.0 * zoom;
            stage.editor.selection = None;
            stage.click(inside);
            let outline = OutlineId::Room { deck: 0, room };
            assert_eq!(stage.editor.selection, Some(Selection::Outline(outline)));
            // Not only in the middle of it.
            for x in [0.94, 1.0, 1.06] {
                stage.click(vec2(x, -4.6));
                let Some(Selection::Edge(id)) = stage.editor.selection else {
                    panic!("{zoom} {room} {x}: {:?}", stage.editor.selection);
                };
                assert_eq!(id.outline, outline);
            }
        }
    }
}

#[test]
fn the_kind_of_a_selected_wall_is_in_the_panel() {
    use sim::WallKind::*;
    let mut stage = Stage::small();
    let chosen = |stage: &Stage| -> Vec<_> {
        stage.editor.document.plan.decks[0].walls.iter().map(|wall| wall.kind).collect()
    };
    // Behind the bridge, where the wall between the other two rooms meets it. One of them isn't at it.
    let other = sim::WallChoice { at: vec2(1.0, 5.0), kind: Some(Partition) };
    stage.editor.document.plan.decks[0].walls.push(other);
    stage.click(vec2(3.0, 8.0));
    stage.click(vec2(4.0, 6.0));
    let before = stage.editor.document.plan.clone();
    for (from, to, kind) in
        [("As usual", "Reinforced", Some(Reinforced)), ("Reinforced", "No wall", None)]
    {
        stage.press(from);
        stage.press(to);
        assert_eq!(chosen(&stage), [Some(Partition), kind, kind]);
        assert_eq!(stage.editor.problems(), []);
    }
    let ship = stage.editor.document.plan.build(1).unwrap();
    let there = |s: &&sim::Segment| s.ends.iter().all(|end| (end.y - 6.0).abs() < 0.01);
    assert_eq!(ship.decks[0].segments.iter().filter(there).count(), 0);
    // One step to undo for each.
    stage.key(Key::Z, Modifiers::COMMAND);
    stage.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(stage.editor.document.plan, before);
    // The marks don't hide the wall, and pieces can differ.
    stage.click(vec2(4.0, 6.0));
    stage.press("As usual");
    stage.press("Partition");
    stage.editor.document.plan.decks[0].walls[1].kind = Some(Standard);
    stage.press("Different");
    stage.press("As usual");
    assert_eq!(chosen(&stage), [Some(Partition)]);
    // The hull can't be left out.
    stage.click(vec2(3.0, -2.0));
    stage.click(vec2(7.0, 2.0));
    let Some(Selection::Edge(id)) = stage.editor.selection else { panic!() };
    let plan = &stage.editor.document.plan;
    let edge = crate::document::edge(plan, id).unwrap();
    assert!(crate::document::is_on_hull(plan, 0, &edge));
}

#[test]
fn paint_survives_walls_that_do_not_work_for_a_while() {
    let mut stage = Stage::small();
    stage.editor.tool = Tool::Paint;
    stage.click_with(vec2(4.0, 0.0), Modifiers::SHIFT);
    let painted = |stage: &Stage| {
        let plan = &stage.editor.document.plan;
        let segments = plan.walls().unwrap()[0].clone();
        let looks = crate::materials::looks(&plan.decks[0], &segments);
        let sides = crate::materials::sides_of_room(plan, 0, 2, &segments);
        sides.iter().all(|s| looks[s.segment][usize::from(!s.left)] == Some(Material::WornMetal))
    };
    assert!(painted(&stage));
    // The hull has a dent, so there are no walls.
    let whole = stage.editor.document.plan.clone();
    let dent = sim::Corner { at: vec2(-3.0, -11.0), bend: 0.0 };
    stage.editor.document.plan.outline.insert(1, dent);
    stage.frame(Vec::new());
    let dented = stage.editor.document.plan.clone();
    stage.click(vec2(1.2, -5.0));
    assert_eq!(stage.editor.document.plan, dented, "there is nothing to paint");
    // Meanwhile a door moves.
    stage.editor.document.plan.decks[0].openings[1].at.y = -6.0;
    stage.frame(Vec::new());
    stage.editor.document.plan.outline.remove(1);
    stage.frame(Vec::new());
    assert!(painted(&stage));
    // All of these are single steps.
    (0..3).for_each(|_| stage.key(Key::Z, Modifiers::COMMAND));
    assert_eq!(stage.editor.document.plan, whole);
}

#[test]
fn ladders_are_placed_with_a_click_and_turned() {
    let mut stage = Stage::small();
    stage.press("Ladder");
    stage.click(vec2(4.0, 2.0));
    let ladder = |stage: &Stage| stage.editor.document.plan.stairs[1];
    assert_eq!(ladder(&stage), sim::Stairs::ladder(0, vec2(4.0, 2.0), Vec2::NEG_Y));
    assert_eq!(stage.editor.problems(), []);
    stage.key(Key::R, Modifiers::NONE);
    assert_eq!(ladder(&stage).down, Vec2::X);
    assert!(ladder(&stage).rect.size().distance(vec2(0.6, 0.9)) < 1e-3);
    stage.editor.document.plan.build(1).unwrap();
    // The other kind has another size, but stays where it is.
    stage.key(Key::Escape, Modifiers::NONE);
    stage.editor.select(Selection::Object(ObjectId::Stairs(0)));
    let middle = stage.editor.document.plan.stairs[0].rect.center();
    let new = document::new_stairs(StairsKind::Ladder, 0, middle, Vec2::NEG_Y);
    assert!(new.rect.center().distance(middle) < 1e-3);
}

#[test]
fn rooms_are_moved_and_cut_with_the_mouse() {
    let mut stage = Stage::small();
    let before = stage.editor.document.plan.clone();
    // The first drag only moves the view.
    stage.drag(vec2(4.0, 0.0), vec2(4.5, 0.0));
    assert_eq!(stage.editor.document.plan, before);
    stage.click(vec2(4.0, 2.0));
    stage.drag(vec2(4.0, 2.0), vec2(3.0, 2.0));
    let room = OutlineId::Room { deck: 0, room: 2 };
    assert!(stage.has_corner(room, vec2(0.0, 6.0)) && stage.has_corner(room, vec2(6.0, -12.0)));
    assert!(stage.has_corner(OutlineId::Hull, vec2(7.0, -12.0)));
    stage.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(stage.editor.document.plan, before);

    stage.press("Cut a room");
    stage.click(vec2(1.1, -3.1));
    stage.click(vec2(7.1, -3.1));
    assert_eq!(stage.editor.document.plan.decks[0].rooms.len(), 4);
    assert!(stage.has_corner(room, vec2(7.0, -3.0)));
    // Not from one room into another.
    stage.click(vec2(-7.0, 0.0));
    stage.click(vec2(7.0, 0.0));
    assert_eq!(stage.editor.document.plan.decks[0].rooms.len(), 4);
    assert!(stage.editor.message.contains("can only be cut"));
}

/// Clicks, drags and presses keys everywhere, to see that nothing breaks.
#[test]
fn random_input_breaks_nothing() {
    const KEYS: [Key; 6] =
        [Key::Delete, Key::R, Key::Enter, Key::Escape, Key::Backspace, Key::Delete];
    for seed in 0..8 {
        let mut rng = sim::Rng::of(seed, 0);
        let mut stage = Stage::new(editor(Floorplan::demo()), [1400, 900]);
        // Building all of these ships would take minutes.
        stage.editor.options.automatic = false;
        for _ in 0..150 {
            // In the middle, where there are only the canvas and questions.
            let mut at = || vec2(rng.range(-8.0, 8.0), rng.range(-13.0, 13.0));
            let (from, to) = (at(), at());
            match rng.below(10) {
                0..=3 => stage.drag(from, to),
                4..=5 => stage.click(from),
                6 => stage.key(KEYS[rng.below(6) as usize], Modifiers::NONE),
                7 => stage.key(Key::Z, Modifiers::COMMAND),
                8 => stage.key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT),
                _ => {
                    let deck = rng.below(3) as usize;
                    if deck == 2 {
                        stage.editor.show_roof_plan();
                        stage.editor.tool = [
                            Tool::Select,
                            Tool::Select,
                            Tool::Raise,
                            Tool::RaiseRoom,
                            Tool::RoofItem(sim::RoofItemKind::Pipe),
                        ][rng.below(5) as usize];
                        continue;
                    }
                    stage.editor.show_deck(deck);
                    stage.editor.tool = [
                        Tool::Select,
                        Tool::Room,
                        Tool::Opening(OpeningKind::Hatch),
                        Tool::Opening(OpeningKind::ALL[3]),
                        Tool::Wall(Some(sim::WallKind::Partition)),
                        Tool::Wall(None),
                        Tool::Mount(MachineKind::Camera(0)),
                        Tool::Stairs(sim::StairsKind::Ladder),
                        Tool::Outer(sim::OuterKind::Stairs),
                        Tool::Paint,
                        Tool::Paint,
                        Tool::Cut,
                        Tool::Fitting(Fitting::all()[rng.below(12) as usize]),
                        Tool::Fitting(Fitting::all()[rng.below(12) as usize]),
                    ][rng.below(14) as usize];
                    stage.editor.binding = rng.below(3) == 0;
                }
            }
        }
        while stage.editor.document.can_undo() {
            stage.editor.document.undo();
        }
        assert_eq!(stage.editor.document.plan, Floorplan::demo());
    }
}

impl Stage {
    /// Is this text anywhere in the window?
    fn shows(&mut self, text: &str) -> bool {
        let output = self.frame(Vec::new());
        output.shapes.iter().any(|clipped| match &clipped.shape {
            Shape::Text(shape) => shape.galley.text() == text,
            _ => false,
        })
    }

    fn point_at(&mut self, at: Vec2) {
        let pos = self.at(at);
        self.frame(vec![Event::PointerMoved(pos)]);
    }
}

#[test]
fn walls_show_how_long_they_are_while_they_are_drawn() {
    let mut stage = Stage::new(editor(document::new_plan()), [1400, 900]);
    stage.editor.tool = Tool::Room;
    stage.point_at(vec2(-4.0, 2.0));
    assert!(!stage.shows("0.00 m"), "nothing has started yet");
    stage.click(vec2(-4.0, 2.0));
    stage.point_at(vec2(0.5, 2.0));
    assert!(stage.shows("4.50 m"));
    stage.click(vec2(0.5, 2.0));
    stage.point_at(vec2(0.5, 5.0));
    assert!(stage.shows("3.00 m") && !stage.shows("4.50 m"), "only the current one");
    // Along the curve of the hull, and not straight across it.
    stage.key(Key::Escape, Modifiers::NONE);
    stage.click(vec2(7.0, 6.0));
    stage.point_at(vec2(3.0, 12.0));
    assert!(stage.shows("7.41 m"));
    stage.key(Key::Escape, Modifiers::NONE);
    stage.editor.tool = Tool::Cut;
    stage.click(vec2(-7.0, 0.0));
    stage.point_at(vec2(7.0, 0.0));
    assert!(stage.shows("14.00 m"));
}

#[test]
fn what_is_left_between_rooms_is_a_corridor_in_the_game() {
    let mut stage = Stage::new(editor(document::new_plan()), [1400, 900]);
    let corridors = |stage: &mut Stage| {
        (0..60).for_each(|_| _ = stage.frame(Vec::new()));
        let ship = stage.editor.evaluation.ship().unwrap();
        ship.decks[0].rooms.iter().filter(|room| room.kind == RoomKind::Corridor).count()
    };
    assert_eq!(corridors(&mut stage), 1, "the whole ship");
    assert!(stage.shows("Corridor"));
    // All the way across, with a door to both sides.
    let corners = [(-7.0, -2.0), (7.0, -2.0), (7.0, 2.0), (-7.0, 2.0)].map(Vec2::from);
    let plan = &mut stage.editor.document.plan;
    let room = document::add_room(plan, 0, &corners).unwrap();
    plan.decks[0].rooms[room].can_be = vec![sim::Choice { kind: RoomKind::Cargo, weight: 1.0 }];
    for y in [-2.0, 2.0] {
        let door = sim::Opening { kind: OpeningKind::Door, at: vec2(0.0, y), width: 1.5 };
        plan.decks[0].openings.push(door);
    }
    assert_eq!(corridors(&mut stage), 2);
    assert_eq!(stage.editor.problems(), []);
    assert_eq!(stage.editor.document.plan.decks[0].rooms.len(), 1, "they are not in the file");
}

fn fitting(name: &str) -> Tool {
    let find = |f: &Fitting| crate::panels::fitting_name(f) == name;
    Tool::Fitting(Fitting::all().into_iter().find(find).unwrap())
}

#[test]
fn furniture_is_offered_for_the_room_that_is_open() {
    let mut stage = Stage::small();
    (0..3).for_each(|_| _ = stage.frame(Vec::new()));
    assert!(!stage.shows("Helm") && !stage.shows("Battery") && stage.shows("Crate"));
    stage.editor.select(Selection::Outline(BRIDGE));
    assert!(stage.shows("Helm") && stage.shows("Radar map") && !stage.shows("Battery"));
    stage.press("Helm");
    assert_eq!(stage.editor.tool, fitting("Helm"));
    stage.key(Key::Delete, Modifiers::NONE);
    assert_eq!(stage.editor.selection, Some(Selection::Outline(BRIDGE)), "it is still there");
    // And then the next one.
    stage.click(vec2(0.0, 9.0));
    stage.press("Flight display");
    stage.click(vec2(0.0, 7.0));
    assert_eq!(stage.editor.document.plan.decks[0].fittings.len(), 2);
    // Rooms that can be several things get everything for them.
    let choice = sim::Choice { kind: RoomKind::Engineering, weight: 1.0 };
    stage.editor.document.plan.decks[0].rooms[0].can_be.push(choice);
    assert!(stage.shows("Helm") && stage.shows("Battery") && !stage.shows("Gun controls"));
    stage.editor.select(Selection::Outline(OutlineId::Hull));
    assert!(!stage.shows("Place in this room:"));
}

#[test]
fn rooms_are_furnished_by_hand() {
    let mut stage = Stage::small();
    stage.editor.tool = fitting("Gun controls");
    stage.click(vec2(4.0, 2.0));
    stage.editor.tool = fitting("Gun display");
    stage.click(vec2(4.0, 4.0));
    stage.editor.tool = fitting("Battery");
    stage.point_at(vec2(4.0, -4.0));
    stage.key(Key::R, Modifiers::NONE);
    let fittings = |stage: &Stage| stage.editor.document.plan.decks[0].fittings.clone();
    assert_eq!(fittings(&stage).len(), 2, "turning the preview changes nothing");
    stage.click(vec2(4.0, -4.0));
    let all = fittings(&stage);
    assert_eq!(
        all.iter().map(|f| f.at()).collect::<Vec<_>>()[1..],
        [vec2(4.0, 4.0), vec2(4.0, -4.0)]
    );
    assert_eq!(all[0].clone().turret(), Some(&mut 0));
    assert_eq!(all[2].shape().along, Vec2::Y, "as the preview was");
    assert_eq!(stage.editor.problems(), []);

    // Selected, moved and deleted like everything else. What stands on a display comes first.
    stage.editor.tool = fitting("Helm");
    stage.click(vec2(4.0, 4.0));
    stage.key(Key::Escape, Modifiers::NONE);
    stage.editor.tool = Tool::Select;
    stage.click(vec2(4.0, 4.0));
    assert_eq!(
        stage.editor.selection,
        Some(Selection::Object(ObjectId::Fitting { deck: 0, index: 3 }))
    );
    stage.key(Key::Delete, Modifiers::NONE);
    stage.drag(vec2(4.5, 4.5), vec2(3.5, 4.5));
    assert!(fittings(&stage)[1].at().distance(vec2(3.0, 4.0)) < 1e-3);
    assert_eq!(fittings(&stage).len(), 3);

    // They go along with their room, and keep their turret when that gets another number.
    let plan = &mut stage.editor.document.plan;
    document::renumber(plan, 0, 1, MachineKind::Turret(5));
    assert!(plan.decks[0].fittings[..2].iter().all(|f| f.clone().turret() == Some(&mut 5)));
    document::move_room(plan, 0, 2, vec2(0.0, 1.0));
    assert!(plan.decks[0].fittings[0].at().distance(vec2(4.0, 3.0)) < 1e-3);
    assert!(Floorplan::from_file(&plan.to_file()).unwrap() == *plan);
    plan.decks[0].mounts.remove(1);
    assert!(crate::problems::problems(plan).iter().any(|p| p.text.contains("turret 5")));
}

#[test]
fn the_generator_can_be_switched_off() {
    let mut stage = Stage::small();
    let things = |stage: &mut Stage| {
        (0..60).for_each(|_| _ = stage.frame(Vec::new()));
        let ship = stage.editor.evaluation.ship().unwrap();
        let count = |d: &sim::Deck| d.stations.len() + d.displays.len() + d.panels.len();
        ship.decks.iter().map(count).sum::<usize>()
    };
    assert!(things(&mut stage) > 0);
    stage.press("Handmade");
    let rooms = |stage: &Stage| -> Vec<bool> {
        let decks = &stage.editor.document.plan.decks;
        decks.iter().flat_map(|deck| &deck.rooms).map(|room| room.handmade).collect()
    };
    assert_eq!(rooms(&stage), [true; 5]);
    assert_eq!(things(&mut stage), 0);
    stage.editor.tool = fitting("Helm");
    stage.click(vec2(0.0, 9.0));
    assert_eq!(things(&mut stage), 1);

    // Each room has its own switch, and becomes handmade when something is placed in it.
    stage.press("Generated");
    assert_eq!(rooms(&stage), [false; 5]);
    stage.click(vec2(0.0, 9.5));
    assert_eq!(rooms(&stage), [true, false, false, false, false]);
    assert!(stage.shows("Bridge\nhandmade"));
    stage.editor.tool = Tool::Select;
    stage.editor.select(Selection::Outline(BRIDGE));
    // The one in the properties is drawn last.
    stage.press("Generated");
    assert_eq!(rooms(&stage), [false; 5]);
}

#[test]
fn what_would_be_placed_is_shown_at_the_cursor() {
    let mut stage = Stage::small();
    for (tool, text) in [
        (fitting("Ship map"), "Ship map"),
        (fitting("Gun controls"), "Gun controls T0"),
        (Tool::Prop(sim::PropKind::Bunk), "B"),
    ] {
        let before = stage.editor.document.plan.clone();
        stage.editor.tool = Tool::Select;
        stage.point_at(vec2(-3.0, 0.0));
        let count = |stage: &mut Stage| {
            let shapes = stage.frame(Vec::new()).shapes;
            let same = |shape: &Shape| matches!(shape, Shape::Text(t) if t.galley.text() == text);
            shapes.iter().filter(|clipped| same(&clipped.shape)).count()
        };
        let without = count(&mut stage);
        stage.editor.tool = tool;
        assert_eq!(count(&mut stage), without + 1, "{text}");
        assert!(stage.editor.document.plan == before);
    }
}

#[test]
fn ships_of_any_size_fit_into_the_view() {
    let mut plan = document::new_plan();
    plan.outline.iter_mut().for_each(|corner| corner.at *= 100.0);
    let mut stage = Stage::new(editor(plan), [1400, 900]);
    stage.press("Fit");
    for corner in &stage.editor.document.plan.outline {
        assert!(stage.editor.view.rect.contains(stage.at(corner.at)), "{}", corner.at);
    }
}

/// Saves pictures to look at: `PICTURES=folder cargo test -p editor -- --ignored pictures`.
#[test]
#[ignore = "only makes pictures"]
fn pictures() {
    let folder = std::path::PathBuf::from(std::env::var("PICTURES").expect("a folder"));
    let mut stage = Stage::small();
    std::fs::write(folder.join("small.json"), stage.editor.document.plan.to_file()).unwrap();
    let take = |stage: &mut Stage, name: &str| {
        stage.frame(Vec::new());
        stage.picture(&folder.join(name)).unwrap();
    };
    stage.click(vec2(3.0, 8.0));
    take(&mut stage, "room.png");
    stage.click(vec2(3.0, 6.0));
    stage.press("As usual");
    take(&mut stage, "wall.png");
    stage.press("As usual");
    stage.editor.select(Selection::Object(ObjectId::Prop { deck: 0, index: 0 }));
    take(&mut stage, "prop.png");
    stage.editor.tool = Tool::Wall(None);
    stage.click(vec2(1.0, -5.0));
    take(&mut stage, "no-wall.png");
    std::fs::write(folder.join("no-wall.json"), stage.editor.document.plan.to_file()).unwrap();
    stage.key(Key::Z, Modifiers::COMMAND);
    for (name, x, y) in [
        ("Helm", 0.0, 7.2),
        ("Flight display", 0.0, 9.0),
        ("Radar", 3.5, 6.7),
        ("Ship map", -3.5, 8.0),
        ("Gun controls", -5.0, 0.0),
        ("Gun display", -5.0, 2.0),
        ("Battery", 4.0, -3.0),
    ] {
        stage.editor.tool = fitting(name);
        stage.click(vec2(x, y));
    }
    stage.editor.tool = fitting("Radar map");
    stage.point_at(vec2(4.0, 3.0));
    take(&mut stage, "preview-display.png");
    stage.editor.tool = Tool::Prop(sim::PropKind::Bunk);
    stage.key(Key::R, Modifiers::NONE);
    take(&mut stage, "preview-bunk.png");
    stage.editor.tool = Tool::Opening(OpeningKind::Window);
    stage.point_at(vec2(-6.0, -4.0));
    take(&mut stage, "preview-window.png");
    stage.editor.tool = Tool::Room;
    stage.click(vec2(-5.0, 2.0));
    stage.click(vec2(0.0, 2.0));
    stage.point_at(vec2(0.0, 5.0));
    take(&mut stage, "drawing.png");
    stage.key(Key::Escape, Modifiers::NONE);
    stage.editor.show_deck(1);
    stage.editor.options.show_above = true;
    stage.editor.select(Selection::Outline(OutlineId::Hull));
    stage.editor.document.plan.decks[1].rooms[0].can_be.clear();
    take(&mut stage, "below.png");
    stage.key(Key::N, Modifiers::COMMAND);
    take(&mut stage, "unsaved.png");
    stage.key(Key::Escape, Modifiers::NONE);
    let mut stage = Stage::new(editor(document::new_plan()), [1400, 900]);
    for (x, y) in [(-4.0, -6.0), (1.0, 0.0)] {
        let corners = [(x, y), (x + 3.0, y), (x + 3.0, y + 4.0), (x, y + 4.0)].map(Vec2::from);
        document::add_room(&mut stage.editor.document.plan, 0, &corners).unwrap();
    }
    let system = sim::Choice { kind: RoomKind::EmptySystem, weight: 1.0 };
    stage.editor.document.plan.decks[0].rooms[1].can_be.push(system);
    stage.editor.select(Selection::Outline(OutlineId::Room { deck: 0, room: 1 }));
    take(&mut stage, "corridors.png");
    let mut stage = Stage::new(editor(Floorplan::demo()), [1400, 900]);
    stage.editor.select(Selection::Object(ObjectId::Opening { deck: 0, index: 6 }));
    take(&mut stage, "screen.png");
    stage.editor.show_deck(1);
    stage.editor.tool = Tool::Mount(MachineKind::Camera(0));
    stage.click(vec2(0.0, 12.0));
    stage.editor.select(Selection::Object(ObjectId::Opening { deck: 0, index: 6 }));
    stage.editor.binding = true;
    take(&mut stage, "binding.png");
    stage.editor.select(Selection::Object(ObjectId::Mount { deck: 0, index: 2 }));
    take(&mut stage, "camera.png");
    stage.editor.mode = Mode::Preview;
    (0..40).for_each(|_| _ = stage.frame(Vec::new()));
    take(&mut stage, "preview.png");
    stage.editor.show_deck(1);
    take(&mut stage, "preview-below.png");
    stage.editor.mode = Mode::Plan;
    stage.editor.show_deck(0);
    stage.editor.tool = Tool::Paint;
    stage.editor.material = Some(Material::Moss);
    stage.click_with(vec2(0.0, 8.0), Modifiers::SHIFT);
    stage.frame(vec![Event::PointerMoved(stage.at(vec2(3.0, 0.3)))]);
    take(&mut stage, "paint.png");
    let openings = std::mem::take(&mut stage.editor.document.plan.decks[0].openings);
    take(&mut stage, "paint-broken.png");
    stage.editor.document.plan.decks[0].openings = openings;
    stage.frame(vec![Event::PointerMoved(stage.at(vec2(-1.0, -6.0)))]);
    take(&mut stage, "paint-wall.png");
    stage.key(Key::Escape, Modifiers::NONE);
    stage.editor.select(Selection::Object(ObjectId::Stairs(1)));
    stage.editor.view.zoom(3.0, stage.at(vec2(-5.0, 5.0)));
    take(&mut stage, "ladder.png");
    stage.editor.show_deck(1);
    take(&mut stage, "ladder-below.png");
    stage.editor.mode = Mode::Preview;
    stage.editor.show_deck(0);
    stage.editor.fit();
    stage.frame(Vec::new());
    (0..40).for_each(|_| _ = stage.frame(Vec::new()));
    take(&mut stage, "preview-paint.png");
    stage.editor.document.plan.decks[0].openings.clear();
    (0..80).for_each(|_| _ = stage.frame(Vec::new()));
    take(&mut stage, "preview-broken.png");
    stage.editor.options.automatic = false;
    stage.key(Key::Z, Modifiers::COMMAND);
    take(&mut stage, "preview-outdated.png");
}

/// Like `pictures`: `PICTURES=folder cargo test -p editor -- --ignored in_game`.
#[test]
#[ignore = "only makes pictures"]
fn in_game_pictures() {
    let folder = std::path::PathBuf::from(std::env::var("PICTURES").expect("a folder"));
    let mut stage = Stage::new(editor(Floorplan::demo()), [1400, 900]);
    stage.connect().unwrap();
    stage.editor.mode = Mode::Game;
    (0..40).for_each(|_| _ = stage.frame(Vec::new()));
    stage.picture(&folder.join("game.png")).unwrap();
    stage.press("Full brightness");
    stage.picture(&folder.join("game-bright.png")).unwrap();
    stage.editor.ship_view.roof = true;
    stage.picture(&folder.join("game-bright-roof.png")).unwrap();
    stage.editor.ship_view.roof = false;
    stage.press("Full brightness");
    assert!(!stage.editor.ship_view.full_bright);
    stage.editor.show_deck(1);
    stage.picture(&folder.join("game-below.png")).unwrap();
    stage.editor.ship_view.roof = true;
    stage.picture(&folder.join("game-roof.png")).unwrap();
    stage.editor.ship_view.roof = false;
    stage.editor.show_deck(0);
    // From above, with something on it.
    stage.editor.show_roof_plan();
    let plan = &mut stage.editor.document.plan;
    let side = [vec2(-5.0, -8.0), vec2(-1.5, -8.0), vec2(-1.5, 3.0), vec2(-4.0, 3.0)];
    let part = crate::roof_plan::raise(plan, &side, true).unwrap();
    crate::roof_plan::raise(plan, &side.map(|at| at * 0.5 + vec2(-1.5, -1.0)), true).unwrap();
    let middle = [vec2(-1.0, 4.0), vec2(1.0, 4.0), vec2(0.6, 8.0), vec2(-0.6, 8.0)];
    crate::roof_plan::raise(plan, &middle, true).unwrap();
    use sim::RoofItemKind::*;
    let places = [(Antenna, -0.5, 6.0), (Vent, 4.0, -9.0), (Spire, 2.7, -5.0)];
    for (kind, x, y) in places.into_iter().chain([(Dome, 0.0, -8.0), (Pipe, 4.5, 6.0)]) {
        stage.editor.add_item(kind, vec2(x, y));
    }
    let plan = &mut stage.editor.document.plan;
    assert_eq!(plan.roof_problems(), []);
    stage.editor.select(Selection::Outline(OutlineId::RoofPart(part)));
    (0..40).for_each(|_| _ = stage.frame(Vec::new()));
    stage.picture(&folder.join("game-parts.png")).unwrap();
    let started = std::time::Instant::now();
    for i in 0..20 {
        let part = &mut stage.editor.document.plan.roof.parts[part];
        part.height = 0.8 + i as f32 * 0.05;
        stage.frame(Vec::new());
    }
    println!("{:?} for each frame in which the roof changes", started.elapsed() / 20);
    stage.editor.mode = Mode::Plan;
    stage.picture(&folder.join("roof-plan.png")).unwrap();
    stage.editor.mode = Mode::Game;
    stage.editor.selection = None;
    for seed in 1..=6 {
        stage.editor.document.plan.suggest_roof(seed);
        (0..3).for_each(|_| _ = stage.frame(Vec::new()));
        stage.picture(&folder.join(format!("idea-{seed}.png"))).unwrap();
    }
    stage.editor.mode = Mode::Plan;
    while stage.editor.document.can_undo() {
        stage.editor.document.undo();
    }
    stage.editor.ship_view.roof = false;
    // Another document must not lose the GPU.
    stage.press("Ships");
    stage.press("freighter");
    assert!(stage.editor.ship_view.is_connected());
    stage.editor.mode = Mode::Game;
    (0..40).for_each(|_| _ = stage.frame(Vec::new()));
    // Turned, moved and closer.
    let middle = stage.editor.view.rect.center();
    stage.button(middle, PointerButton::Secondary, true);
    stage.button(middle + eframe::egui::vec2(200.0, -60.0), PointerButton::Secondary, false);
    let unit = eframe::egui::MouseWheelUnit::Line;
    let delta = eframe::egui::vec2(0.0, 6.0);
    let source = eframe::egui::MouseWheelSource::Wheel;
    let (modifiers, phase) = (Modifiers::NONE, eframe::egui::TouchPhase::Move);
    stage.frame(vec![Event::MouseWheel { unit, delta, modifiers, phase, source }]);
    stage.picture(&folder.join("game-turned.png")).unwrap();
}

#[test]
fn another_document_keeps_the_settings_of_the_view() {
    let mut stage = Stage::small();
    stage.editor.ship_view.roof = true;
    stage.press("Ships");
    stage.press("freighter");
    assert_eq!(stage.editor.document.plan, Floorplan::demo());
    assert!(stage.editor.ship_view.roof);
}

#[test]
fn the_menu_bar_works_like_the_keys() {
    use crate::app::Command;
    let mut stage = Stage::small();
    let start = stage.editor.document.plan.clone();
    stage.editor.has_menu_bar = true;
    assert!(!stage.shows("Undo") && !stage.shows("Ships") && stage.shows("In game"));
    stage.editor.document.plan.needs.push(RoomKind::Corridor);
    stage.frame(Vec::new());
    let changed = stage.editor.document.plan.clone();
    for (command, expected) in [(Command::Undo, &start), (Command::Redo, &changed)] {
        stage.command(command);
        assert_eq!(stage.editor.document.plan, *expected);
    }
    // Nothing gets lost without asking.
    let ship = stage.editor.ships().into_iter().find(|ship| ship.name == "freighter").unwrap();
    stage.command(Command::Ship(ship.clone()));
    assert!(stage.editor.is_asking());
    stage.command(Command::Undo);
    assert_eq!(stage.editor.document.plan, changed);
    stage.press("Throw them away");
    assert_eq!(stage.editor.document.plan, Floorplan::demo());
    assert!(stage.editor.has_menu_bar);
    stage.command(Command::Show(Mode::Preview));
    assert_eq!(stage.editor.mode, Mode::Preview);
    stage.command(Command::New);
    assert_eq!(stage.editor.document.plan, crate::document::new_plan());
}

#[test]
fn the_preview_shows_what_the_game_builds() {
    let mut stage = Stage::new(editor(Floorplan::demo()), [1400, 900]);
    let wait = |stage: &mut Stage| (0..60).for_each(|_| _ = stage.frame(Vec::new()));
    stage.editor.mode = Mode::Preview;
    wait(&mut stage);
    assert_eq!(stage.editor.problems(), []);
    let plan = stage.editor.document.plan.clone();
    assert_eq!(stage.editor.evaluation.ship(), plan.build(1).ok().as_ref());
    stage.editor.evaluation.seed = 5;
    wait(&mut stage);
    assert_eq!(stage.editor.evaluation.ship(), plan.build(5).ok().as_ref());
    // Clicks don't change anything there.
    stage.drag(vec2(7.0, 4.0), vec2(8.0, 4.0));
    assert_eq!(stage.editor.document.plan, plan);
}

const PART: OutlineId = OutlineId::RoofPart(1);

#[test]
fn raised_parts_are_drawn_on_both_sides() {
    let mut stage = Stage::small();
    stage.press("Roof");
    stage.press("Raise a part");
    let corners = [vec2(-5.0, 0.0), vec2(-2.0, 0.0), vec2(-2.0, 3.0), vec2(-5.0, 3.0)];
    corners.iter().for_each(|at| stage.click(*at));
    stage.click(corners[0]);
    assert_eq!(stage.editor.selection, Some(Selection::Outline(PART)));
    assert!(stage.has_corner(PART, corners[3]));
    assert!(stage.has_corner(OutlineId::RoofPart(0), vec2(5.0, 3.0)));
    // All of it is one step.
    let drawn = stage.editor.document.plan.clone();
    stage.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(stage.editor.document.plan, small_ship());
    stage.key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    assert_eq!(stage.editor.document.plan, drawn);

    stage.press("Select");
    stage.click(vec2(-3.0, 1.0));
    assert_eq!(stage.editor.selection, Some(Selection::Outline(PART)));
    stage.drag(corners[3], vec2(-5.6, 3.9));
    assert!(stage.has_corner(PART, vec2(-5.5, 4.0)));
    assert!(stage.has_corner(OutlineId::RoofPart(0), vec2(5.5, 4.0)));
    // Everything that is selected moves from its inside.
    stage.click(vec2(-3.0, 1.0));
    stage.drag(vec2(-3.0, 1.0), vec2(-3.0, 0.0));
    assert!(stage.has_corner(PART, vec2(-2.0, -1.0)));
    assert!(stage.has_corner(OutlineId::RoofPart(0), vec2(2.0, -1.0)));
    assert_eq!(stage.editor.document.plan.roof_problems(), []);
    assert_eq!(stage.editor.document.plan.decks, small_ship().decks);
    stage.key(Key::Delete, Modifiers::NONE);
    assert!(stage.editor.document.plan.roof.parts.is_empty());
}

#[test]
fn problems_of_the_roof_show_what_is_wrong() {
    let mut stage = Stage::small();
    let middle = [vec2(-1.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 2.0), vec2(-1.0, 2.0)];
    let plan = &mut stage.editor.document.plan;
    crate::roof_plan::raise(plan, &middle, false).unwrap();
    plan.roof.parts[0].height = 9.0;
    stage.editor.show_deck(1);
    stage.frame(Vec::new());
    let problems = stage.editor.problems();
    let of_roof = Some(Selection::Outline(OutlineId::RoofPart(0)));
    let problem = problems.iter().find(|problem| problem.at == of_roof).expect("it is too high");
    stage.editor.select(problem.at.unwrap());
    assert!(stage.editor.ship_view.roof);
    assert_eq!(stage.editor.selection, of_roof);
    stage.editor.show_deck(1);
    assert_eq!(stage.editor.selection, None);
}

#[test]
fn items_stand_on_both_sides_of_the_roof() {
    let mut stage = Stage::small();
    stage.press("Roof");
    stage.press("Antenna");
    stage.click(vec2(-3.0, 2.0));
    stage.press("Select");
    stage.drag(vec2(-3.0, 2.0), vec2(-4.0, 1.0));
    stage.key(Key::R, Modifiers::NONE);
    let items = &stage.editor.document.plan.roof.items;
    assert_eq!([items[0].at, items[1].at], [vec2(4.0, 1.0), vec2(-4.0, 1.0)]);
    assert!(items[1].turn > 1.5);
    stage.press("Both sides");
    stage.key(Key::Delete, Modifiers::NONE);
    assert_eq!(stage.editor.document.plan.roof.items.len(), 1);
}

/// Drags something in the picture of the game, from a place on the ship to another one.
fn drag_on_ship(stage: &mut Stage, from: glam::Vec3, to: glam::Vec3) {
    let rect = stage.editor.view.rect;
    let ship = stage.editor.evaluation.ship().unwrap().clone();
    let lens = stage.editor.ship_view.lens(&ship, rect);
    let (from, to) = (lens.to_screen(from), lens.to_screen(to));
    stage.button(from, PointerButton::Primary, true);
    (1..=5).for_each(|i| {
        stage.frame(vec![Event::PointerMoved(from.lerp(to, i as f32 / 5.0))]);
    });
    stage.button(to, PointerButton::Primary, false);
    stage.frame(Vec::new());
}

#[test]
fn the_roof_can_be_pulled_in_the_picture_of_the_game() {
    use glam::Vec3;
    let mut stage = Stage::small();
    let side = [vec2(-5.0, -2.0), vec2(-2.0, -2.0), vec2(-2.0, 2.0), vec2(-5.0, 2.0)];
    crate::roof_plan::raise(&mut stage.editor.document.plan, &side, true).unwrap();
    stage.editor.show_roof_plan();
    stage.editor.mode = Mode::Game;
    (0..60).for_each(|_| _ = stage.frame(Vec::new()));
    let top = |stage: &Stage| {
        let shape = stage.editor.document.plan.roof_shape();
        let middle = vec2(-3.5, 0.0);
        middle.extend(shape.at(middle).unwrap().0)
    };
    // Dragging what isn't selected moves the view instead.
    let before = stage.editor.document.plan.clone();
    let at = top(&stage);
    drag_on_ship(&mut stage, at, at + Vec3::X);
    assert_eq!(stage.editor.document.plan, before);

    let ship = stage.editor.evaluation.ship().unwrap().clone();
    let lens = stage.editor.ship_view.lens(&ship, stage.editor.view.rect);
    let pos = lens.to_screen(at + Vec3::Y);
    stage.button(pos, PointerButton::Primary, true);
    stage.button(pos, PointerButton::Primary, false);
    assert_eq!(stage.editor.selection, Some(Selection::Outline(PART)));
    drag_on_ship(&mut stage, at, at + Vec3::Z * 0.52);
    let heights = |stage: &Stage| {
        let parts = &stage.editor.document.plan.roof.parts;
        [0, 1].map(|part| (parts[part].height * 10.0).round() / 10.0)
    };
    assert_eq!(heights(&stage), [1.3, 1.3]);
    // Not next to the arrow.
    let at = top(&stage) + Vec3::Y;
    drag_on_ship(&mut stage, at, at + Vec3::Y * 1.4);
    assert!(stage.has_corner(PART, vec2(-5.0, -0.5)), "{:?}", stage.editor.document.plan.roof);
    assert!(stage.has_corner(OutlineId::RoofPart(0), vec2(5.0, -0.5)));
    // Each was one step.
    stage.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(heights(&stage), [1.3, 1.3]);
    stage.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(stage.editor.document.plan, before);

    // The roof itself, by the arrow for the height at the stern.
    stage.key(Key::Escape, Modifiers::NONE);
    stage.editor.selection = None;
    stage.frame(Vec::new());
    let handles = stage.editor.roof_handles();
    let of = |pull| handles.iter().find(|(kind, ..)| *kind == pull).copied().unwrap();
    let (_, at, dir) = of(crate::roof_handles::Pull::EdgeHeight(None));
    drag_on_ship(&mut stage, at, at + dir * 0.7);
    assert_eq!(stage.editor.document.plan.roof.edge.size(), vec2(1.5, 1.8));
    let handles = stage.editor.roof_handles();
    let of = |pull| handles.iter().find(|(kind, ..)| *kind == pull).copied().unwrap();
    let (_, at, dir) = of(crate::roof_handles::Pull::EdgeWidth(None));
    drag_on_ship(&mut stage, at, at - dir * 0.8);
    assert_eq!(stage.editor.document.plan.roof.edge.size(), vec2(1.5, 1.0));
}

#[test]
fn suggested_roofs_are_one_step_to_undo() {
    let mut stage = Stage::small();
    stage.press("Roof");
    stage.press("Suggest a roof");
    let first = stage.editor.document.plan.clone();
    assert_ne!(first, small_ship());
    assert_eq!(first.roof_problems(), []);
    stage.press("Next");
    assert_ne!(stage.editor.document.plan, first);
    // Everything keeps its mirror image when it is changed.
    for (i, item) in stage.editor.document.plan.roof.items.clone().into_iter().enumerate() {
        let mut plan = stage.editor.document.plan.clone();
        crate::roof_plan::remove_item(&mut plan, i, true);
        let gone = stage.editor.document.plan.roof.items.len() - plan.roof.items.len();
        assert_eq!(gone, if item.at.x == 0.0 { 1 } else { 2 });
    }
    stage.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(stage.editor.document.plan, first);
    stage.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(stage.editor.document.plan, small_ship());
}

#[test]
fn random_input_on_the_roof_in_the_game_breaks_nothing() {
    for seed in 0..6 {
        let mut rng = sim::Rng::of(seed, 0);
        let mut stage = Stage::small();
        (0..60).for_each(|_| _ = stage.frame(Vec::new()));
        // Only the roof changes, which needs no building.
        stage.editor.options.automatic = false;
        stage.press("Roof");
        stage.press("Suggest a roof");
        stage.editor.mode = Mode::Game;
        stage.frame(Vec::new());
        for _ in 0..150 {
            let rect = stage.editor.view.rect;
            let handles = stage.editor.roof_handles();
            let ship = stage.editor.evaluation.ship().unwrap().clone();
            let lens = stage.editor.ship_view.lens(&ship, rect);
            let shape = stage.editor.document.plan.roof_shape();
            let mut at = || {
                let on_ship = vec2(rng.range(-7.0, 7.0), rng.range(-9.0, 9.0));
                let height = shape.at(on_ship).map_or(2.5, |(height, _)| height);
                let at = match handles.get(rng.below(6) as usize) {
                    Some((_, at, _)) => lens.to_screen(*at),
                    None => lens.to_screen(on_ship.extend(height)),
                };
                // Not on the buttons above, which open other ships.
                rect.shrink(1.0).clamp(at)
            };
            let (from, to) = (at(), at());
            stage.button(from, PointerButton::Primary, true);
            if rng.below(3) > 0 {
                let on_the_way = from.lerp(to, rng.unit());
                stage.frame(vec![Event::PointerMoved(on_the_way)]);
                match rng.below(8) {
                    0 | 1 => stage.key(Key::Z, Modifiers::COMMAND),
                    2 => stage.key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT),
                    3 => stage.key(Key::Delete, Modifiers::NONE),
                    _ => {}
                }
                stage.frame(vec![Event::PointerMoved(to)]);
                stage.button(to, PointerButton::Primary, false);
            } else {
                stage.button(from, PointerButton::Primary, false);
            }
            if rng.below(10) == 0 {
                stage.editor.document.plan.suggest_roof(rng.bits());
            }
            stage.frame(Vec::new());
        }
        while stage.editor.document.can_undo() {
            stage.editor.document.undo();
        }
        assert_eq!(stage.editor.document.plan, small_ship());
    }
}
