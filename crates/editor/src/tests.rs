//! Uses the whole editor with a pretended mouse and keyboard.

use eframe::egui::{
    Event, Key, Modifiers, PointerButton, Pos2, Shape, ViewportCommand, ViewportId,
};
use glam::{Vec2, vec2};
use sim::{MachineKind, OpeningKind, RoomKind};

use crate::{
    app::Editor,
    canvas::Tool,
    document::{Document, ObjectId, OutlineId, Selection, tests::small_ship},
    geometry::same,
    headless::Stage,
};

impl Stage {
    fn small() -> Self {
        Self::new(Editor::new(Document::new(small_ship())), [1400, 900])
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

    /// Clicks the button with this text, wherever it is.
    fn press(&mut self, text: &str) {
        let output = self.frame(Vec::new());
        let at = output.shapes.iter().find_map(|clipped| match &clipped.shape {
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
    let mut stage =
        Stage::new(Editor::new(Document::new(crate::document::new_plan())), [1400, 900]);
    stage.editor.tool = Tool::Room;
    // Along the round part of the bow, in the wrong direction, and closed with a click on the start.
    for at in [(3.0, 12.0), (7.0, 6.0), (0.0, 6.0), (0.0, 9.0), (3.0, 12.0)] {
        stage.click(at.into());
    }
    let rooms = &stage.editor.document.plan.decks[0].rooms;
    assert_eq!(rooms.len(), 1);
    assert_eq!(rooms[0].outline.len(), 4);
    assert!(rooms[0].outline.iter().any(|c| (c.bend - 0.8).abs() < 1e-3));
    let problems = stage.editor.problems();
    assert!(problems[0].text.contains("can't be anything"));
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

#[test]
fn files_are_saved_by_typing_where() {
    let folder = std::env::temp_dir().join(format!("editor-saving-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("ship.json");
    let save_as = |stage: &mut Stage| {
        stage.key(Key::S, Modifiers::COMMAND | Modifiers::SHIFT);
        stage.key(Key::A, Modifiers::COMMAND);
        // The ending is added.
        stage.frame(vec![Event::Text(folder.join("ship").display().to_string())]);
        stage.key(Key::Enter, Modifiers::NONE);
    };
    let mut stage = Stage::small();
    save_as(&mut stage);
    assert_eq!(stage.editor.document.path.as_ref(), Some(&path));
    assert_eq!(Document::open(&path).unwrap().plan, small_ship());

    // Another ship doesn't replace it without a question.
    let mut other = Stage::new(Editor::new(Document::new(sim::Floorplan::demo())), [1400, 900]);
    save_as(&mut other);
    assert_eq!(Document::open(&path).unwrap().plan, small_ship());
    assert!(other.editor.is_asking());
    other.key(Key::Escape, Modifiers::NONE);
    assert!(!other.editor.is_asking());
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Draws a small ship with nothing but the mouse, and only chooses what the rooms are without it.
#[test]
fn a_whole_ship_can_be_made_from_nothing() {
    let new = Editor::new(Document::new(crate::document::new_plan()));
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
    let mut stage = Stage::new(Editor::new(Document::new(sim::Floorplan::demo())), [1400, 900]);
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

/// Clicks, drags and presses keys everywhere, to see that nothing breaks.
#[test]
fn random_input_breaks_nothing() {
    const KEYS: [Key; 6] =
        [Key::Delete, Key::R, Key::Enter, Key::Escape, Key::Backspace, Key::Delete];
    for seed in 0..8 {
        let mut rng = sim::Rng::of(seed, 0);
        let mut stage = Stage::new(Editor::new(Document::new(sim::Floorplan::demo())), [1400, 900]);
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
                    let deck = rng.below(2) as usize;
                    stage.editor.show_deck(deck);
                    stage.editor.tool = [
                        Tool::Select,
                        Tool::Room,
                        Tool::Opening(OpeningKind::Hatch),
                        Tool::Opening(OpeningKind::ALL[3]),
                        Tool::Wall(sim::WallKind::Partition),
                        Tool::Mount(MachineKind::Camera(0)),
                        Tool::Stairs,
                    ][rng.below(7) as usize];
                    stage.editor.binding = rng.below(3) == 0;
                }
            }
        }
        while stage.editor.document.can_undo() {
            stage.editor.document.undo();
        }
        assert_eq!(stage.editor.document.plan, sim::Floorplan::demo());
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
    stage.editor.select(Selection::Object(ObjectId::Prop { deck: 0, index: 0 }));
    take(&mut stage, "prop.png");
    stage.editor.tool = Tool::Room;
    stage.click(vec2(-5.0, 2.0));
    stage.click(vec2(0.0, 2.0));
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
    stage.key(Key::S, Modifiers::COMMAND);
    take(&mut stage, "save.png");
    stage.key(Key::Escape, Modifiers::NONE);
    let mut stage = Stage::new(Editor::new(Document::new(sim::Floorplan::demo())), [1400, 900]);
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
    stage.editor.preview = Some(Default::default());
    take(&mut stage, "preview.png");
    stage.editor.show_deck(1);
    take(&mut stage, "preview-below.png");
}

#[test]
fn the_preview_shows_what_the_game_builds() {
    let mut stage = Stage::new(Editor::new(Document::new(sim::Floorplan::demo())), [1400, 900]);
    assert_eq!(stage.editor.problems(), []);
    stage.editor.preview = Some(Default::default());
    stage.frame(Vec::new());
    let plan = stage.editor.document.plan.clone();
    let preview = stage.editor.preview.as_mut().unwrap();
    assert_eq!(*preview.layout(&plan), plan.build(1));
    preview.seed = 5;
    assert_eq!(*preview.layout(&plan), plan.build(5));
    // Clicks don't change anything there.
    stage.drag(vec2(7.0, 4.0), vec2(8.0, 4.0));
    assert_eq!(stage.editor.document.plan, plan);
}
