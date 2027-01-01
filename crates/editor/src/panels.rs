//! What is around the canvas: tools, properties and problems.

use eframe::egui::{Color32, ComboBox, DragValue, RichText, ScrollArea, Sense, Slider, Ui, vec2};
use glam::Vec2;
use sim::{
    Choice, DisplayKind, Finish, Fitting, FloorKind, LightKind, MachineKind, Material, OpeningKind,
    OuterKind, PropKind, RoomKind, StairsKind, StationKind, WallKind,
};

use crate::{
    app::Editor,
    canvas::{Tool, shared_corners, with_free_number},
    document::{self, CornerId, ObjectId, OutlineId, Selection},
    evaluation::State,
    geometry,
    view::material_color,
};

const MOUNTS: [MachineKind; 4] =
    [MachineKind::Engine, MachineKind::Thruster, MachineKind::Camera(0), MachineKind::Turret(0)];

fn mount_name(kind: MachineKind) -> &'static str {
    match kind {
        MachineKind::Engine => "Engine",
        MachineKind::Thruster => "Thruster",
        MachineKind::Camera(_) => "Camera",
        MachineKind::Turret(_) => "Turret",
        _ => "Not for the hull",
    }
}

pub fn opening_name(kind: OpeningKind) -> &'static str {
    match kind {
        OpeningKind::Door => "Door",
        OpeningKind::Window => "Window",
        OpeningKind::Hatch => "Hatch",
        OpeningKind::Screen { .. } => "Screen",
    }
}

pub fn fitting_name(fitting: &Fitting) -> &'static str {
    match fitting {
        Fitting::Station(station) => match station.kind {
            StationKind::Helm => "Helm",
            StationKind::Radar => "Radar",
            StationKind::Turret(_) => "Gun controls",
            StationKind::Healer => "Healing tube",
            StationKind::Printer => "Clone printer",
            StationKind::Locker => "Locker",
        },
        Fitting::Display(display) => match display.kind {
            DisplayKind::Telemetry => "Flight display",
            DisplayKind::EnvironmentMap => "Radar map",
            DisplayKind::ShipMap => "Ship map",
            DisplayKind::GunRadar(_) => "Gun display",
            DisplayKind::Air => "Air display",
        },
        Fitting::Machine(machine) => match machine.kind {
            MachineKind::Battery => "Battery",
            MachineKind::LifeSupport => "Life support",
            _ => "Not for rooms",
        },
    }
}

impl Editor {
    pub fn tools(&mut self, ui: &mut Ui) {
        ui.heading("Tools");
        if self.ship_view.roof {
            self.roof_tools(ui);
        } else {
            self.deck_tools(ui);
        }
        self.tools_below(ui);
    }

    fn deck_tools(&mut self, ui: &mut Ui) {
        let mut tool = |ui: &mut Ui, tool: Tool, name: &str, hint: &str| {
            if ui.selectable_label(self.tool == tool, name).on_hover_text(hint).clicked() {
                self.tool = tool;
                self.drawing.clear();
                self.turns = 0;
                // So that R turns what is placed next.
                if tool != Tool::Select {
                    self.selection = None;
                }
            }
        };
        let select = "Drag corners, the circles on edges to bend them, edges, objects, and rooms that are selected. Double-click an edge to add a corner. Delete removes, R turns, and the command key ignores the grid.";
        tool(ui, Tool::Select, "Select", select);
        let room = "Click its corners, then the first one again or Enter. Backspace takes the last one back.";
        tool(ui, Tool::Room, "New room", room);
        let cut = "Click two places on the walls of a room to cut it in two. Both halves stay what it was.";
        tool(ui, Tool::Cut, "Cut a room", cut);
        let paint = "Materials for walls and floors. Click or drag over them.";
        tool(ui, Tool::Paint, "Paint", paint);
        ui.horizontal_wrapped(|ui| {
            for kind in OpeningKind::ALL {
                let hint = match kind {
                    OpeningKind::Screen { .. } => {
                        "Shows a camera, on the side of the wall where you click"
                    }
                    _ => "Goes into the closest wall",
                };
                tool(ui, Tool::Opening(kind), opening_name(kind), hint);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Wall:");
            for kind in WallKind::ALL {
                let hint = "Makes one wall something else than the rooms next to it say";
                tool(ui, Tool::Wall(Some(kind)), wall_name(Some(kind)), hint);
            }
            let hint = "Separates two rooms without anything in between: people walk, see and shoot through";
            tool(ui, Tool::Wall(None), wall_name(None), hint);
        });
        ui.horizontal_wrapped(|ui| {
            for kind in MOUNTS {
                let hint = match kind {
                    MachineKind::Thruster => {
                        "Goes onto the hull, and pushes the ship the other way. Both sides need some, towards the bow and the stern. Ships without any get four by themselves."
                    }
                    _ => "Goes onto the hull",
                };
                tool(ui, Tool::Mount(kind), mount_name(kind), hint);
            }
        });
        ui.horizontal_wrapped(|ui| {
            for kind in PropKind::ALL {
                let hint = match kind {
                    PropKind::Locker => "People use it from the front. R turns it.",
                    _ => "Stands on the floor. R turns it.",
                };
                tool(ui, Tool::Prop(kind), &format!("{kind:?}"), hint);
            }
            for kind in StairsKind::ALL {
                let hint = "To the deck below. R turns it.";
                tool(ui, Tool::Stairs(kind), &format!("{kind:?}"), hint);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("All rooms:");
            for (handmade, name) in [(false, "Generated"), (true, "Handmade")] {
                let hint = "On all decks. Each room also has this in its properties.";
                let mut rooms = self.document.plan.decks.iter().flat_map(|deck| &deck.rooms);
                let on = rooms.clone().next().is_some() && rooms.all(|r| r.handmade == handmade);
                if ui.selectable_label(on, name).on_hover_text(hint).clicked() {
                    let rooms = self.document.plan.decks.iter_mut().flat_map(|d| &mut d.rooms);
                    rooms.for_each(|room| room.handmade = handmade);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Outside:");
            for kind in OuterKind::ALL {
                let hint = match kind {
                    OuterKind::Rungs => "On the hull, from this deck to the one above, or to the roof. Faster and safer to climb.",
                    OuterKind::Stairs => "Along the hull, from this deck up to the one above, or to the roof. R flips them. Ends connect to others close to them, and to the ramps of hatches.",
                };
                tool(ui, Tool::Outer(kind), &format!("{kind:?}"), hint);
            }
        });
    }

    fn tools_below(&mut self, ui: &mut Ui) {
        ui.separator();
        ui.heading("Decks");
        let roof = ui.selectable_label(self.ship_view.roof, "Roof");
        if roof.on_hover_text("What is on top of the ship").clicked() {
            self.show_roof_plan();
        }
        for deck in 0..self.document.plan.decks.len() {
            let name = match deck {
                0 => "Deck 0 (top)".into(),
                _ => format!("Deck {deck}"),
            };
            let on = self.deck == deck && !self.ship_view.roof;
            if ui.selectable_label(on, name).clicked() {
                self.show_deck(deck);
            }
        }
        ui.horizontal(|ui| {
            if ui.button("Add below").clicked() {
                document::add_deck(&mut self.document.plan, self.deck);
                self.show_deck((self.deck + 1).min(self.document.plan.decks.len() - 1));
            }
            let several = self.document.plan.decks.len() > 1;
            let remove = ui.add_enabled(several, eframe::egui::Button::new("Remove"));
            if remove.on_hover_text("With everything on it. It can be undone.").clicked() {
                document::remove_deck(&mut self.document.plan, self.deck);
                self.selection = None;
                self.drawing.clear();
            }
        });
        ui.checkbox(&mut self.options.show_above, "Show the deck above");
        ui.checkbox(&mut self.options.show_below, "Show the deck below");

        ui.separator();
        ui.heading("Editing");
        ui.checkbox(&mut self.options.snap_to_grid, "Snap to the grid");
        ComboBox::from_label("Grid").selected_text(format!("{} m", self.options.grid)).show_ui(
            ui,
            |ui| {
                for step in [0.1, 0.25, 0.5, 1.0] {
                    ui.selectable_value(&mut self.options.grid, step, format!("{step} m"));
                }
            },
        );
        ui.checkbox(&mut self.options.snap_to_walls, "Snap to walls and corners");
        ui.checkbox(&mut self.options.together, "Shared walls move together")
            .on_hover_text("Of the hull and all rooms that touch there. Switch it off to change only the selected one.");

        ui.checkbox(&mut self.options.automatic, "Evaluate automatically")
            .on_hover_text("Builds the ship after each change, to find problems and for the preview. Switch it off if that is too slow.");

        ui.separator();
        ui.heading("Ship");
        ui.text_edit_singleline(&mut self.document.plan.name);
        if ui.button("Select the hull").clicked() {
            self.select(Selection::Outline(OutlineId::Hull));
        }
        ui.label("Rooms it needs at least:");
        for kind in RoomKind::ALL {
            let count = self.document.plan.needs.iter().filter(|k| **k == kind).count();
            let mut new = count;
            ui.horizontal(|ui| {
                ui.add(DragValue::new(&mut new).range(0..=20).speed(0.05));
                ui.label(format!("{kind:?}"));
            });
            if new != count {
                document::set_need(&mut self.document.plan, kind, new);
            }
        }
    }

    /// What to paint with.
    fn materials(&mut self, ui: &mut Ui) {
        ui.heading("Paint");
        ui.label("Click or drag over sides of walls, or over floors.");
        ui.label("Shift: all walls of the room");
        ui.label("Alt: pick up what is there");
        ui.label("These are only looks. How strong walls are is their kind.");
        ui.separator();
        let all = Material::ALL.into_iter().map(Some);
        for material in std::iter::once(None).chain(all) {
            ui.horizontal(|ui| {
                let (rect, swatch) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
                let color = material.map_or(Color32::TRANSPARENT, material_color);
                ui.painter().rect_filled(rect, 2.0, color);
                let on = self.material == material;
                if ui.selectable_label(on, material_name(material)).clicked() || swatch.clicked() {
                    self.material = material;
                }
            });
        }
    }

    /// The room that is open: the selected one, or that of the selected thing that belongs into rooms.
    fn open_room(&self) -> Option<(usize, usize)> {
        let plan = &self.document.plan;
        let id = match self.selection? {
            Selection::Outline(id) => id,
            Selection::Object(id @ ObjectId::Fitting { deck, .. }) => {
                document::outline_at(plan, deck, document::object_place(plan, id)?)?
            }
            _ => return None,
        };
        match id {
            OutlineId::Room { deck, room } => Some((deck, room)),
            _ => None,
        }
    }

    /// What belongs into the room that is open, by everything that it can be.
    fn furniture(&mut self, ui: &mut Ui) {
        let Some((deck, room)) = self.open_room() else { return };
        let can_be = &self.document.plan.decks[deck].rooms[room].can_be;
        let all = Fitting::all().into_iter();
        let fitting: Vec<Fitting> =
            all.filter(|f| can_be.iter().any(|choice| choice.kind == f.room())).collect();
        if fitting.is_empty() {
            return;
        }
        ui.separator();
        ui.label("Place in this room:");
        ui.horizontal_wrapped(|ui| {
            for fitting in fitting {
                let hint = match fitting {
                    Fitting::Station(_) => {
                        "People stand here to use it. The room becomes handmade."
                    }
                    Fitting::Display(_) => {
                        "Lies on the floor. R turns it. The room becomes handmade."
                    }
                    Fitting::Machine(_) => "R turns it. The room becomes handmade.",
                };
                let tool = Tool::Fitting(fitting);
                let name = fitting_name(&fitting);
                if ui.selectable_label(self.tool == tool, name).on_hover_text(hint).clicked() {
                    // The room stays open, and R turns what is placed next.
                    self.select(Selection::Outline(OutlineId::Room { deck, room }));
                    self.tool = tool;
                    self.drawing.clear();
                    self.turns = 0;
                }
            }
        });
    }

    pub fn properties(&mut self, ui: &mut Ui) {
        if self.tool == Tool::Paint {
            return self.materials(ui);
        }
        match self.selection {
            None if self.ship_view.roof => self.roof_properties(ui),
            None => _ = ui.label("Nothing is selected"),
            Some(Selection::Outline(id)) => self.outline_properties(ui, id),
            Some(Selection::Corner(id)) => self.corner_properties(ui, id),
            Some(Selection::Edge(id)) => self.edge_properties(ui, id),
            Some(Selection::Object(ObjectId::RoofItem(item))) => self.item_properties(ui, item),
            Some(Selection::Object(id)) => self.object_properties(ui, id),
        }
        self.furniture(ui);
        let hull = matches!(
            self.selection,
            None | Some(Selection::Outline(OutlineId::Hull) | Selection::Edge(_))
        );
        if !hull {
            ui.separator();
            if ui.button("Delete").clicked() {
                self.delete_selected();
            }
        }
    }

    fn outline_properties(&mut self, ui: &mut Ui, id: OutlineId) {
        let area = document::outline(&self.document.plan, id)
            .map_or(0.0, |o| geometry::area(&geometry::polygon(o, 0.03)));
        match id {
            OutlineId::Hull => {
                ui.heading("Hull");
                ui.label("The same on all decks");
                one_of(ui, "Wall", &mut self.document.plan.hull, &WallKind::ALL);
                ui.separator();
                self.roof_properties(ui);
            }
            OutlineId::RoofPart(part) => self.part_properties(ui, part),
            OutlineId::Room { deck, room } => {
                ui.heading(format!("Room {room}"));
                let room = &mut self.document.plan.decks[deck].rooms[room];
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut room.handmade, false, "Generated")
                        .on_hover_text("Gets what belongs into it, around what you place");
                    ui.selectable_value(&mut room.handmade, true, "Handmade")
                        .on_hover_text("Only what you place is in it, and lights");
                });
                ui.separator();
                ui.label("The seed picks one of these:");
                choices(ui, &mut room.can_be);
                ui.label(if room.can_be.is_empty() {
                    "With none of them it is a corridor, and stays empty."
                } else {
                    "What the ship needs is more likely than this."
                });
                ui.separator();
                finish(ui, &mut room.finish, &room.can_be);
                ComboBox::from_label("Floor material")
                    .selected_text(material_name(room.floor))
                    .show_ui(ui, |ui| {
                        for option in std::iter::once(None).chain(Material::ALL.map(Some)) {
                            ui.selectable_value(&mut room.floor, option, material_name(option));
                        }
                    });
                ui.label("Walls are painted with the paint tool.");
                ui.separator();
                self.mirror(ui, id);
            }
        }
        ui.label(format!("{area:.1} square metres"));
    }

    fn mirror(&mut self, ui: &mut Ui, id: OutlineId) {
        let OutlineId::Room { deck, room } = id else { return };
        let can = document::can_mirror(&self.document.plan, deck, room);
        let button = eframe::egui::Button::new("Copy to the other side");
        let hint = "Mirrored, with everything in it and on its walls. Only for rooms that are all on one side of the middle.";
        let button = ui.add_enabled(can, button).on_hover_text(hint);
        if button.on_disabled_hover_text(hint).clicked()
            && let Some(room) = document::mirror_room(&mut self.document.plan, deck, room)
        {
            self.select(Selection::Outline(OutlineId::Room { deck, room }));
        }
    }

    fn corner_properties(&mut self, ui: &mut Ui, id: CornerId) {
        ui.heading("Corner");
        if let OutlineId::RoofPart(_) = id.outline {
            return self.part_corner_properties(ui, id);
        }
        let plan = &mut self.document.plan;
        let shared = document::shared_corners(plan, id);
        let Some(mut at) = document::corner(plan, id).map(|c| c.at) else { return };
        if place(ui, &mut at) {
            let corners = shared_corners(plan, id, self.options.together);
            self.move_corners(&[(corners, at)]);
        }
        shared_with(ui, id, shared.into_iter());
    }

    fn edge_properties(&mut self, ui: &mut Ui, id: CornerId) {
        ui.heading("Wall");
        if let OutlineId::RoofPart(_) = id.outline {
            return self.part_edge_properties(ui, id);
        }
        let together = self.options.together;
        let Some(edge) = document::edge(&self.document.plan, id) else { return };
        // Bending can cut the edge into pieces, so meanwhile this is not the bend of the first one.
        let mut degrees = self.bending.unwrap_or(edge.bend.to_degrees());
        ui.label("Turns left by");
        let slider = Slider::new(&mut degrees, -180.0..=180.0).suffix("°").max_decimals(1);
        let mut changed = ui.add(slider).changed();
        if ui.button("Straight").clicked() {
            degrees = 0.0;
            changed = true;
        }
        if changed {
            self.bending = Some(degrees);
            self.document.plan = self.document.settled().clone();
            document::bend_wall(&mut self.document.plan, id, degrees.to_radians(), together);
        }
        let shared = document::shared_edges(&self.document.plan, id);
        ui.label(format!("{:.2} m long", edge.length()));
        if !edge.is_straight() {
            ui.label(format!("Radius of {:.2} m", edge.radius().abs()));
        }
        shared_with(ui, id, shared.into_iter().map(|(id, _)| id));
        ui.separator();
        self.wall_kind(ui, &edge);
    }

    /// Of all pieces of a wall at once.
    fn wall_kind(&mut self, ui: &mut Ui, edge: &geometry::Edge) {
        let (plan, deck) = (&mut self.document.plan, self.deck);
        let name = |kind: Option<Option<WallKind>>| kind.map_or("As usual", wall_name);
        let kinds = document::wall_kinds(plan, deck, edge);
        let same = kinds.windows(2).all(|pair| pair[0] == pair[1]);
        let now = kinds.first().copied().filter(|_| same);
        // The hull has to be closed.
        let open = (!document::is_on_hull(plan, deck, edge)).then_some(Some(None));
        let options = [None].into_iter().chain(WallKind::ALL.map(|kind| Some(Some(kind))));
        let mut chosen = None;
        ComboBox::from_label("Kind").selected_text(now.map_or("Different", name)).show_ui(
            ui,
            |ui| {
                for option in options.chain(open) {
                    if ui.selectable_label(now == Some(option), name(option)).clicked() {
                        chosen = Some(option);
                    }
                }
            },
        );
        if let Some(kind) = chosen {
            document::set_wall_kind(plan, deck, edge, kind);
        }
        ui.label("For its whole length, on this deck. The tools on the left only change it up to the next wall.");
    }

    fn object_properties(&mut self, ui: &mut Ui, id: ObjectId) {
        let mut other = None;
        let settled = self.document.settled().clone();
        let plan = &mut self.document.plan;
        let Some(mut at) = document::object_place(plan, id) else { return };
        let decks = plan.decks.len();
        match id {
            ObjectId::Opening { deck, index } => {
                ui.heading("Opening");
                let opening = plan.decks[deck].openings[index];
                ui.horizontal_wrapped(|ui| {
                    for kind in OpeningKind::ALL {
                        let on = opening_name(kind) == opening_name(opening.kind);
                        if ui.selectable_label(on, opening_name(kind)).clicked() && !on {
                            plan.decks[deck].openings[index].kind = match kind {
                                OpeningKind::Screen { .. } => {
                                    let side = document::face(plan, deck, at, at);
                                    document::new_screen(plan, side)
                                }
                                other => other,
                            };
                        }
                    }
                });
                length(ui, "Width", &mut plan.decks[deck].openings[index].width);
                let opening = plan.decks[deck].openings[index];
                let width = document::opening_width(plan, deck, &opening);
                if width < opening.width - 0.01 {
                    ui.label(format!("Only {width:.2} m wide here, as its wall is that short."));
                }
                if let Some(number) = document::camera_of(plan, id) {
                    ui.separator();
                    let all: Vec<(ObjectId, u8)> = document::cameras(plan).collect();
                    let camera = all.iter().find(|(_, n)| *n == number).map(|(id, _)| *id);
                    let name = |number: u8, id| format!("Camera {number}{}", on_deck(id));
                    let missing = format!("Camera {number} (missing)");
                    let shown = camera.map_or(missing, |id| name(number, id));
                    let mut new = number;
                    ComboBox::from_label("Shows").selected_text(shown).show_ui(ui, |ui| {
                        for (id, number) in all {
                            ui.selectable_value(&mut new, number, name(number, id));
                        }
                    });
                    if new != number {
                        document::bind(plan, id, new);
                    }
                    let toggle = ui.toggle_value(&mut self.binding, "Click a camera");
                    if toggle.on_hover_text("On any deck, or on the hull for a new one").changed() {
                        self.tool = Tool::Select;
                    }
                    if let Some(camera) = camera
                        && ui.button("Go to the camera").clicked()
                    {
                        other = Some(camera);
                    }
                    if ui.button("Show it on the other side (R)").clicked() {
                        document::turn_object(plan, id);
                    }
                }
            }
            ObjectId::Wall { deck, index } => {
                ui.heading("Wall");
                ui.label("From where it meets another wall to the next. On curves, only one short piece.");
                let kind = &mut plan.decks[deck].walls[index].kind;
                ComboBox::from_label("Kind").selected_text(wall_name(*kind)).show_ui(ui, |ui| {
                    for option in WallKind::ALL.map(Some).into_iter().chain([None]) {
                        ui.selectable_value(kind, option, wall_name(option));
                    }
                });
            }
            ObjectId::Mount { deck, index } => {
                ui.heading("Mount");
                let old = plan.decks[deck].mounts[index].kind;
                let mut new = old;
                ui.horizontal_wrapped(|ui| {
                    for kind in MOUNTS {
                        let on = mount_name(kind) == mount_name(old);
                        if ui.selectable_label(on, mount_name(kind)).clicked() && !on {
                            new = with_free_number(plan, kind);
                        }
                    }
                });
                if new != old {
                    plan.decks[deck].mounts[index].kind = new;
                }
                if let MachineKind::Camera(number) | MachineKind::Turret(number) = &mut new {
                    let field = ui.horizontal(|ui| {
                        ui.label("Number");
                        ui.add(DragValue::new(number).speed(0.05))
                    });
                    let hint = "If another one has it, they swap. Screens stay with their camera.";
                    if field.inner.on_hover_text(hint).changed() {
                        // From how it was at the start, or it would swap with all in between.
                        *plan = settled;
                        document::renumber(plan, deck, index, new);
                    }
                }
                if let MachineKind::Camera(number) = plan.decks[deck].mounts[index].kind {
                    ui.separator();
                    let screens = document::screens_of(plan, number);
                    ui.label(if screens.is_empty() { "No screen shows it" } else { "Shown by:" });
                    for id in screens {
                        let at = document::object_place(plan, id).unwrap_or_default();
                        let name = format!("Screen at {:.1}, {:.1}{}", at.x, at.y, on_deck(id));
                        if ui.button(name).clicked() {
                            other = Some(id);
                        }
                    }
                }
            }
            ObjectId::Prop { deck, index } => {
                ui.heading("Prop");
                let prop = &mut plan.decks[deck].props[index];
                ui.horizontal_wrapped(|ui| {
                    for kind in PropKind::ALL {
                        ui.selectable_value(&mut prop.kind, kind, format!("{kind:?}"));
                    }
                });
                size(ui, &mut prop.shape.half, ["Length", "Width"]);
                turned(ui, &mut prop.shape.along);
            }
            ObjectId::Fitting { deck, index } => {
                let turrets: Vec<u8> = document::turrets(plan).collect();
                let fitting = &mut plan.decks[deck].fittings[index];
                ui.heading(fitting_name(fitting));
                if let Some(number) = fitting.turret() {
                    let missing = if turrets.contains(number) { "" } else { " (missing)" };
                    let shown = format!("Turret {number}{missing}");
                    ComboBox::from_label("For").selected_text(shown).show_ui(ui, |ui| {
                        for turret in turrets {
                            ui.selectable_value(number, turret, format!("Turret {turret}"));
                        }
                    });
                }
                match fitting {
                    Fitting::Station(_) => _ = ui.label("People stand here while they use it."),
                    Fitting::Display(display) => {
                        let (middle, mut half) = (display.rect.center(), display.rect.size() * 0.5);
                        if size(ui, &mut half, ["Along X", "Along Y"]) {
                            display.rect = sim::Rect::new(middle - half, middle + half);
                        }
                    }
                    Fitting::Machine(machine) => turned(ui, &mut machine.shape.along),
                }
            }
            ObjectId::Stairs(index) => {
                let stairs = &mut plan.stairs[index];
                ui.heading(format!("{:?}", stairs.kind));
                ui.horizontal(|ui| {
                    for kind in StairsKind::ALL {
                        let on = stairs.kind == kind;
                        if ui.selectable_label(on, format!("{kind:?}")).clicked() && !on {
                            *stairs = document::new_stairs(
                                kind,
                                stairs.upper_deck,
                                stairs.rect.center(),
                                stairs.down,
                            );
                        }
                    }
                });
                ui.label("The green arrow shows where people get on, from the deck that is open.");
                ui.horizontal(|ui| {
                    ui.label("Down from deck");
                    ui.add(
                        DragValue::new(&mut stairs.upper_deck)
                            .range(0..=decks.max(2) - 2)
                            .speed(0.05),
                    );
                });
                let (middle, mut half) = (stairs.rect.center(), stairs.rect.size() * 0.5);
                if size(ui, &mut half, ["Along X", "Along Y"]) {
                    stairs.rect = sim::Rect { min: middle - half, max: middle + half };
                }
            }
            ObjectId::Outer(index) => {
                let way = &mut plan.outer_ways[index];
                ui.heading("On the outside");
                ui.horizontal(|ui| {
                    for kind in OuterKind::ALL {
                        ui.selectable_value(&mut way.kind, kind, format!("{kind:?}"));
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Up from deck");
                    for below in 0..decks {
                        let above = below.checked_sub(1);
                        ui.selectable_value(&mut way.upper_deck, above, below.to_string());
                    }
                });
                ui.horizontal(|ui| {
                    let way = &mut plan.outer_ways[index];
                    if way.kind == OuterKind::Stairs && ui.button("Flip (R)").clicked() {
                        way.clockwise ^= true;
                    }
                    let hint = "Adds the same on the other side of the ship";
                    if ui.button("Mirror").on_hover_text(hint).clicked() {
                        other = Some(ObjectId::Outer(document::mirror_outer(plan, index)));
                    }
                });
            }
            ObjectId::Material { .. } | ObjectId::RoofItem(_) => {}
        }
        if let ObjectId::Material { deck, index } = id {
            ui.heading("Material");
            ui.label("There is no wall here that could have it. Move it to one, or delete it.");
            let material = &mut plan.decks[deck].materials[index].material;
            one_of(ui, "Material", material, &Material::ALL);
        }
        let turns = match id {
            ObjectId::Prop { .. } | ObjectId::Stairs(_) => true,
            ObjectId::Fitting { deck, index } => {
                !matches!(plan.decks[deck].fittings[index], Fitting::Station(_))
            }
            _ => false,
        };
        if turns && ui.button("Turn left (R)").clicked() {
            document::turn_object(plan, id);
        }
        if place(ui, &mut at) {
            document::move_object(plan, id, at);
        }
        if let Some(other) = other {
            self.select(Selection::Object(other));
        }
    }

    pub fn problem_list(&mut self, ui: &mut Ui) {
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
        let mut clicked = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let problems = self.problems();
            match self.evaluation.state(self.options.automatic) {
                State::Running => _ = ui.label("Evaluating the ship..."),
                State::Outdated => {
                    ui.label("The ship was not evaluated since the last change. That would find more problems.");
                }
                State::Current if problems.is_empty() => _ = ui.label("No problems"),
                State::Current => {}
            }
            for problem in problems {
                let text = RichText::new(&problem.text).color(Color32::from_rgb(255, 170, 110));
                if ui.selectable_label(false, text).clicked() {
                    clicked = problem.at;
                }
            }
        });
        if let Some(selection) = clicked {
            self.select(selection);
        }
    }
}

/// Like `WornMetal`, but as words.
pub fn material_name(material: Option<Material>) -> String {
    let Some(material) = material else { return "As usual".into() };
    let mut name = String::new();
    for letter in format!("{material:?}").chars() {
        if letter.is_uppercase() && !name.is_empty() {
            name.push(' ');
            name.extend(letter.to_lowercase());
        } else {
            name.push(letter);
        }
    }
    name
}

fn turned(ui: &mut Ui, along: &mut Vec2) {
    let mut degrees = along.to_angle().to_degrees();
    ui.horizontal(|ui| {
        ui.label("Turned");
        if ui.add(DragValue::new(&mut degrees).suffix("°")).changed() {
            *along = Vec2::from_angle(degrees.to_radians());
        }
    });
}

/// How likely each kind is, as a share of all of them.
fn choices(ui: &mut Ui, can_be: &mut Vec<Choice>) {
    let sum: f32 = can_be.iter().map(|c| c.weight).sum();
    for kind in RoomKind::ALL {
        let index = can_be.iter().position(|c| c.kind == kind);
        ui.horizontal(|ui| {
            let mut on = index.is_some();
            if ui.checkbox(&mut on, format!("{kind:?}")).changed() {
                match index {
                    Some(_) => can_be.retain(|c| c.kind != kind),
                    // As likely as the others are on average.
                    None if can_be.is_empty() => can_be.push(Choice { kind, weight: 10.0 }),
                    None => can_be.push(Choice { kind, weight: sum / can_be.len() as f32 }),
                }
            } else if let Some(choice) = index.map(|i| &mut can_be[i]) {
                let weight = DragValue::new(&mut choice.weight).range(0.1..=1000.0).speed(0.2);
                ui.add(weight).on_hover_text("Compared to the others");
                ui.label(format!("{:.0}%", choice.weight / sum * 100.0));
            }
        });
    }
}

fn finish(ui: &mut Ui, finish: &mut Option<Finish>, can_be: &[Choice]) {
    let mut usual = finish.is_none();
    let hint = "What the kind of room that it becomes is usually made of";
    if ui.checkbox(&mut usual, "The usual walls and floor").on_hover_text(hint).changed() {
        let first = can_be.first().map_or(RoomKind::Corridor, |c| c.kind).finish();
        *finish = (!usual).then_some(first);
    }
    if let Some(finish) = finish {
        one_of(ui, "Wall", &mut finish.wall, &WallKind::ALL);
        one_of(ui, "Floor", &mut finish.floor, &FloorKind::ALL);
        one_of(ui, "Light", &mut finish.light, &LightKind::ALL);
        ui.add(Slider::new(&mut finish.wear, 0.0..=1.0).text("Wear"));
    }
}

fn wall_name(kind: Option<WallKind>) -> &'static str {
    match kind {
        Some(WallKind::Partition) => "Partition",
        Some(WallKind::Standard) => "Standard",
        Some(WallKind::Reinforced) => "Reinforced",
        None => "No wall",
    }
}

pub fn one_of<T: Copy + PartialEq + std::fmt::Debug>(
    ui: &mut Ui,
    name: &str,
    value: &mut T,
    all: &[T],
) {
    ComboBox::from_label(name).selected_text(format!("{value:?}")).show_ui(ui, |ui| {
        for option in all {
            ui.selectable_value(value, *option, format!("{option:?}"));
        }
    });
}

fn on_deck(id: ObjectId) -> String {
    Selection::Object(id).deck().map_or(String::new(), |deck| format!(", deck {deck}"))
}

fn shared_with(ui: &mut Ui, this: CornerId, ids: impl Iterator<Item = CornerId>) {
    for other in ids.filter(|id| *id != this) {
        ui.label(match other.outline {
            OutlineId::Hull => "Shared with the hull".into(),
            OutlineId::RoofPart(part) => format!("Shared with raised part {part}"),
            OutlineId::Room { deck, room } => format!("Shared with room {room} on deck {deck}"),
        });
    }
}

pub fn place(ui: &mut Ui, at: &mut Vec2) -> bool {
    ui.horizontal(|ui| {
        let field = |ui: &mut Ui, name: &str, value: &mut f32| {
            ui.label(name);
            ui.add(DragValue::new(value).speed(0.05).suffix(" m")).changed()
        };
        let x = field(ui, "X", &mut at.x);
        field(ui, "Y", &mut at.y) || x
    })
    .inner
}

pub fn length(ui: &mut Ui, name: &str, value: &mut f32) -> bool {
    ui.horizontal(|ui| {
        ui.label(name);
        ui.add(DragValue::new(value).range(0.1..=30.0).speed(0.05).suffix(" m")).changed()
    })
    .inner
}

fn size(ui: &mut Ui, half: &mut Vec2, names: [&str; 2]) -> bool {
    let mut size = *half * 2.0;
    let x = length(ui, names[0], &mut size.x);
    let changed = length(ui, names[1], &mut size.y) || x;
    if changed {
        *half = size * 0.5;
    }
    changed
}
