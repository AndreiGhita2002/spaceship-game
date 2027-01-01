//! The roof from above: its tools, what the mouse does to it, and its properties. The changes themselves are in
//! `roof_plan.rs`. It is what is open when `ShipView::roof` is set, in every mode.

use std::ops::RangeInclusive;

use eframe::egui::{Color32, ComboBox, PointerButton, Pos2, Response, Slider, SliderClamping, Ui};
use glam::{Vec2, Vec3, vec3};
use sim::{
    Floorplan, Material, Roof, RoofEdge, RoofItem, RoofItemKind, RoofPlace, RoofShape, Slat,
};

use crate::{
    app::Editor,
    canvas::{Drag, REACH, Tool},
    document::{self, CornerId, ObjectId, OutlineId, Selection},
    geometry::{self, Edge, same},
    panels::{self, material_name},
    roof_plan::{self as plan},
    view::{Brush, SELECTED, material_color},
};

const ITEMS: [RoofItemKind; 5] = [
    RoofItemKind::Antenna,
    RoofItemKind::Vent,
    RoofItemKind::Spire,
    RoofItemKind::Dome,
    RoofItemKind::Pipe,
];

/// What the mouse is moving, and where that and the mouse were at first.
#[derive(Clone, Debug)]
pub enum RoofDrag {
    Corners { part: usize, corners: Vec<usize>, from: Vec2, start: Vec2 },
    Bend(CornerId),
    Part { part: usize, from: Vec2, start: Vec2 },
    Item { item: usize, from: Vec2, start: Vec2 },
}

/// What to show for a problem.
pub fn selection(place: RoofPlace) -> Option<Selection> {
    Some(match place {
        RoofPlace::Hull => Selection::Outline(OutlineId::Hull),
        RoofPlace::Part(part) => Selection::Outline(OutlineId::RoofPart(part)),
        RoofPlace::Item(item) => Selection::Object(ObjectId::RoofItem(item)),
    })
}

/// Placeholders.
fn usual_size(kind: RoofItemKind) -> Vec3 {
    match kind {
        RoofItemKind::Antenna => vec3(0.3, 0.3, 3.0),
        RoofItemKind::Vent => vec3(1.2, 0.8, 0.5),
        RoofItemKind::Spire => vec3(0.9, 0.9, 3.5),
        RoofItemKind::Dome => vec3(1.8, 1.8, 0.9),
        RoofItemKind::Pipe => vec3(4.0, 0.3, 0.3),
    }
}

fn from_above(item: &RoofItem) -> Slat {
    Slat { middle: item.at, along: Vec2::from_angle(item.turn), half: item.size.truncate() * 0.5 }
}

/// The parts, with the number of each.
fn outlines(plan: &Floorplan) -> impl Iterator<Item = (OutlineId, &[sim::Corner])> {
    let parts = plan.roof.parts.iter().enumerate();
    parts.map(|(i, part)| (OutlineId::RoofPart(i), &part.outline[..]))
}

fn edges(plan: &Floorplan) -> impl Iterator<Item = (CornerId, Edge)> {
    outlines(plan).flat_map(|(outline, corners)| {
        let edges = geometry::edges(corners).enumerate();
        edges.map(move |(index, edge)| (CornerId { outline, index }, edge))
    })
}

fn part_of(id: OutlineId) -> Option<usize> {
    if let OutlineId::RoofPart(part) = id { Some(part) } else { None }
}

impl Tool {
    pub fn is_for_roof(self) -> bool {
        matches!(self, Self::Raise | Self::RaiseRoom | Self::RoofItem(_))
    }
}

impl Editor {
    pub fn roof_tools(&mut self, ui: &mut Ui) {
        let mut tool = |ui: &mut Ui, tool: Tool, name: &str, hint: &str| {
            if ui.selectable_label(self.tool == tool, name).on_hover_text(hint).clicked() {
                self.tool = tool;
                self.drawing.clear();
            }
        };
        let select = "Drag corners, the circles on edges to bend them, edges, items, and parts that are selected. Double-click an edge to add a corner. Delete removes, R turns items, and the command key ignores the grid.";
        tool(ui, Tool::Select, "Select", select);
        let raise = "Click the corners of something raised, then the first one again or Enter. It becomes convex. Backspace takes the last corner back.";
        tool(ui, Tool::Raise, "Raise a part", raise);
        let room = "Click a room of the deck below to raise its shape. The roof doesn't change with the seed.";
        tool(ui, Tool::RaiseRoom, "Raise a room", room);
        ui.horizontal_wrapped(|ui| {
            for kind in ITEMS {
                tool(ui, Tool::RoofItem(kind), &format!("{kind:?}"), "Stands on the roof");
            }
        });
        ui.horizontal(|ui| {
            let hint = "Replaces all of the roof. The same number makes the same one again.";
            let hull = self.document.plan.outline.len() > 2;
            let button = eframe::egui::Button::new("Suggest a roof");
            let suggest = ui.add_enabled(hull, button).on_hover_text(hint).clicked();
            ui.add(eframe::egui::DragValue::new(&mut self.roof_seed).speed(0.1));
            let next = eframe::egui::Button::new("Next");
            let next = ui.add_enabled(hull, next).on_hover_text(hint).clicked();
            if next {
                self.roof_seed = self.roof_seed.wrapping_add(1);
            }
            if suggest || next {
                self.document.plan.suggest_roof(self.roof_seed);
                self.selection = None;
            }
        });
        let hint =
            "What is on one side is on the other too, and parts in the middle stay symmetrical";
        ui.checkbox(&mut self.options.both_sides, "Both sides").on_hover_text(hint);
    }

    /// Of all of it, without what is on it.
    pub fn roof_properties(&mut self, ui: &mut Ui) {
        ui.heading("Roof");
        let roof = &mut self.document.plan.roof;
        edge_fields(ui, &mut roof.edge, Roof::HIGHEST);
        material_field(ui, &mut roof.material);
    }

    pub fn part_properties(&mut self, ui: &mut Ui, index: usize) {
        ui.heading(format!("Raised part {index}"));
        let Some(old) = self.document.plan.roof.parts.get(index) else { return };
        let mut new = old.clone();
        let range = Roof::LOWEST_PART..=Roof::HIGHEST;
        metres(ui, &mut new.height, range, "Height")
            .on_hover_text("Above the highest place that it stands on, with its edge");
        edge_fields(ui, &mut new.edge, new.height);
        // Lower ones can't keep higher edges.
        let size = new.edge.size();
        set_edge(&mut new.edge, size.x.min(new.height), size.y);
        material_field(ui, &mut new.material);
        if new != *old {
            let both = self.options.both_sides;
            plan::change_part(&mut self.document.plan, index, both, |part, _| *part = new);
        }
    }

    /// The numbers of the selected corner.
    pub fn part_corner_properties(&mut self, ui: &mut Ui, id: CornerId) {
        let Some(old) = document::corner(&self.document.plan, id).map(|corner| corner.at) else {
            return;
        };
        let mut at = old;
        if let (true, Some(part)) = (panels::place(ui, &mut at), part_of(id.outline)) {
            let both = self.options.both_sides;
            plan::move_corners(&mut self.document.plan, part, &[id.index], at - old, both);
        }
    }

    pub fn part_edge_properties(&mut self, ui: &mut Ui, id: CornerId) {
        let Some(edge) = document::edge(&self.document.plan, id) else { return };
        let mut degrees = edge.bend.to_degrees();
        ui.label("Turns left by");
        let slider = Slider::new(&mut degrees, 0.0..=180.0).suffix("°").max_decimals(1);
        if let (true, Some(part)) = (ui.add(slider).changed(), part_of(id.outline)) {
            let both = self.options.both_sides;
            plan::bend(&mut self.document.plan, part, id.index, degrees.to_radians(), both);
        }
        ui.label(format!("{:.2} m long", edge.length()));
    }

    pub fn item_properties(&mut self, ui: &mut Ui, index: usize) {
        ui.heading("Item on the roof");
        let Some(old) = self.document.plan.roof.items.get(index).copied() else { return };
        let mut new = old;
        ui.horizontal_wrapped(|ui| {
            for kind in ITEMS {
                if ui.selectable_label(new.kind == kind, format!("{kind:?}")).clicked()
                    && kind != old.kind
                {
                    (new.kind, new.size) = (kind, usual_size(kind));
                }
            }
        });
        panels::length(ui, "Length", &mut new.size.x);
        panels::length(ui, "Width", &mut new.size.y);
        panels::length(ui, "Height", &mut new.size.z);
        let mut degrees = new.turn.to_degrees();
        ui.horizontal(|ui| {
            ui.label("Turned");
            let field = eframe::egui::DragValue::new(&mut degrees).suffix("°");
            if ui.add(field).changed() {
                new.turn = degrees.to_radians();
            }
        });
        panels::place(ui, &mut new.at);
        if new != old {
            let both = self.options.both_sides;
            plan::change_item(&mut self.document.plan, index, both, |item| *item = new);
        }
    }

    pub fn delete_from_roof(&mut self) {
        let (plan, both) = (&mut self.document.plan, self.options.both_sides);
        self.selection = match self.selection {
            Some(Selection::Outline(OutlineId::RoofPart(part))) => {
                plan::remove_part(plan, part, both);
                None
            }
            Some(Selection::Object(ObjectId::RoofItem(item))) => {
                plan::remove_item(plan, item, both);
                None
            }
            Some(Selection::Corner(CornerId { outline: OutlineId::RoofPart(part), index })) => {
                plan::remove_corner_of(plan, part, index, both);
                Some(Selection::Outline(OutlineId::RoofPart(part)))
            }
            other => other,
        };
    }

    pub fn turn_on_roof(&mut self) {
        if let Some(Selection::Object(ObjectId::RoofItem(item))) = self.selection {
            let both = self.options.both_sides;
            plan::change_item(&mut self.document.plan, item, both, |item| {
                item.turn += std::f32::consts::FRAC_PI_2;
            });
        }
    }

    pub fn roof_canvas(&mut self, ui: &mut Ui, response: &Response, brush: &Brush) {
        let free = ui.input(|i| i.modifiers.command);
        match self.tool {
            Tool::Raise => self.draw_part(response, free),
            Tool::RaiseRoom => self.raise_room(response),
            Tool::RoofItem(kind) => self.place_item(response, kind, free),
            _ => self.select_and_drag_roof(response, free),
        }
        self.show_roof(brush);
        let hover = response.hover_pos().map(|p| self.view.to_plan(p));
        let Some(at) = hover.filter(|_| self.tool.is_for_roof()) else { return };
        if self.tool == Tool::RaiseRoom {
            let room = document::outline_at(&self.document.plan, 0, at);
            if let Some(OutlineId::Room { room, .. }) = room {
                let outline = &self.document.plan.decks[0].rooms[room].outline;
                geometry::edges(outline).for_each(|edge| brush.edge(&edge, (3.0, SELECTED)));
            }
            return;
        }
        let at = self.roof_target(at, free);
        let mut points = self.drawing.clone();
        points.push(at);
        for pair in points.windows(2) {
            let bend = document::wall_bend(&self.document.plan, 0, pair[0], pair[1]);
            brush.edge(&Edge { a: pair[0], b: pair[1], bend }, (2.0, Color32::WHITE));
        }
        for at in &points {
            brush.painter.circle_stroke(self.view.to_screen(*at), 4.0, (1.5, Color32::WHITE));
        }
    }

    /// Also without being able to change it.
    pub fn show_roof(&self, brush: &Brush) {
        let plan = &self.document.plan;
        for edge in geometry::edges(&plan.outline) {
            brush.edge(&edge, (3.0, Color32::from_rgb(205, 210, 220)));
        }
        if plan.roof_problems().is_empty() {
            faces(brush, &plan.roof, &plan.roof_shape());
        }
        brush.faint(plan, 0, Color32::from_rgb(120, 85, 50));
        for (index, item) in plan.roof.items.iter().enumerate() {
            let on = self.selection == Some(Selection::Object(ObjectId::RoofItem(index)));
            let color = if on { SELECTED } else { Color32::from_gray(210) };
            brush.shape(&from_above(item).corners(), Color32::from_black_alpha(140), (1.5, color));
            brush.text(item.at, format!("{:?}", item.kind), 11.0, color);
        }
        for (_, edge) in edges(plan) {
            brush.edge(&edge, (2.0, Color32::from_rgb(170, 200, 240)));
        }
        let Some(selection) = self.selection else { return };
        let Some(id @ OutlineId::RoofPart(_)) = selection.outline() else { return };
        let outline = document::outline(plan, id).into_iter().flatten().copied();
        let outline: Vec<sim::Corner> = outline.collect();
        geometry::edges(&outline).for_each(|edge| brush.edge(&edge, (2.0, SELECTED)));
        if let Selection::Edge(id) = selection
            && let Some(edge) = document::edge(plan, id)
        {
            brush.edge(&edge, (4.0, SELECTED));
        }
        brush.handles(plan, id, selection);
    }

    /// To corners of the hull, rooms and other parts, else to their walls, and else to the grid.
    fn roof_snap(&self, at: Vec2, free: bool, moving: Option<usize>) -> Vec2 {
        let grid = self.to_grid(at, free);
        if free || !self.options.snap_to_walls {
            return grid;
        }
        let plan = &self.document.plan;
        let reach = REACH / self.view.scale;
        // While something moves, its mirror image does too.
        let twin = moving.filter(|_| self.options.both_sides);
        let twin = twin.and_then(|part| plan::other_side(plan, part));
        let still = |(id, _): &(CornerId, Edge)| {
            let part = part_of(id.outline);
            part != moving && (twin.is_none() || part != twin)
        };
        let edges = || {
            let parts = edges(plan).filter(still);
            document::edges(plan, 0).chain(parts).map(|(_, edge)| edge)
        };
        let nearest = |a: &Vec2, b: &Vec2| a.distance(at).total_cmp(&b.distance(at));
        let corner = edges().map(|edge| edge.a).min_by(nearest);
        if let Some(corner) = corner.filter(|corner| corner.distance(at) < reach) {
            return corner;
        }
        let walls = edges().filter(|edge| edge.closest(at).distance < reach);
        walls.map(|edge| edge.closest(grid).at).min_by(nearest).unwrap_or(grid)
    }

    /// Where something goes with the current tool.
    fn roof_target(&self, at: Vec2, free: bool) -> Vec2 {
        if self.tool != Tool::Raise {
            return self.to_grid(at, free);
        }
        let first = self.drawing.first().filter(|_| self.drawing.len() > 2);
        let close = first.filter(|first| first.distance(at) * self.view.scale < REACH);
        close.copied().unwrap_or_else(|| self.roof_snap(at, free, None))
    }

    fn clicked_at(&self, response: &Response) -> Option<Vec2> {
        let clicked = response.clicked_by(PointerButton::Primary);
        let at = response.interact_pointer_pos().filter(|_| clicked);
        at.map(|at| self.view.to_plan(at))
    }

    fn draw_part(&mut self, response: &Response, free: bool) {
        let Some(at) = self.clicked_at(response) else { return };
        let at = self.roof_target(at, free);
        let closes = self.drawing.first().is_some_and(|first| same(*first, at));
        let again = self.drawing.last().is_some_and(|last| same(*last, at));
        if (closes && self.drawing.len() > 2) || (again && response.double_clicked()) {
            self.finish_part();
        } else if !again {
            self.drawing.push(at);
        }
    }

    pub fn finish_part(&mut self) {
        if self.drawing.len() < 3 {
            return;
        }
        let points = std::mem::take(&mut self.drawing);
        let both = self.options.both_sides;
        let part = plan::raise(&mut self.document.plan, &points, both);
        self.select_part(part);
    }

    fn select_part(&mut self, part: Option<usize>) {
        self.selection = part.map(|part| Selection::Outline(OutlineId::RoofPart(part)));
    }

    fn raise_room(&mut self, response: &Response) {
        let Some(at) = self.clicked_at(response) else { return };
        let room = document::outline_at(&self.document.plan, 0, at);
        if let Some(OutlineId::Room { deck, room }) = room {
            let both = self.options.both_sides;
            let part = plan::raise_room(&mut self.document.plan, deck, room, both);
            self.select_part(part);
        }
    }

    fn place_item(&mut self, response: &Response, kind: RoofItemKind, free: bool) {
        let Some(at) = self.clicked_at(response) else { return };
        self.add_item(kind, self.roof_target(at, free));
    }

    pub fn add_item(&mut self, kind: RoofItemKind, at: Vec2) {
        let item = RoofItem { kind, at, turn: 0.0, size: usual_size(kind) };
        let item = plan::add_item(&mut self.document.plan, item, self.options.both_sides);
        self.selection = Some(Selection::Object(ObjectId::RoofItem(item)));
    }

    /// What is under the cursor. What belongs to the selected part comes first.
    fn hit_on_roof(&self, at: Vec2) -> Option<Selection> {
        let plan = &self.document.plan;
        let reach = REACH / self.view.scale;
        let selected = self.selection.and_then(Selection::outline);
        let mut edges: Vec<(CornerId, Edge)> = edges(plan).collect();
        edges.sort_by_key(|(id, _)| Some(id.outline) != selected);
        let own = || edges.iter().filter(|(id, _)| Some(id.outline) == selected);
        let corner = |(_, edge): &&(CornerId, Edge)| edge.a.distance(at) < reach;
        let bend = |(_, edge): &&(CornerId, Edge)| edge.point(0.5).distance(at) < reach;
        let near = |(_, edge): &&(CornerId, Edge)| edge.closest(at).distance < reach * 0.7;
        let item =
            plan.roof.items.iter().rposition(|item| from_above(item).distance(at) < reach * 0.7);
        // The smallest is on top.
        let parts = outlines(plan).map(|(id, outline)| (id, geometry::polygon(outline, 0.1)));
        let inside = parts.filter(|(_, polygon)| geometry::contains(polygon, at));
        let part = inside
            .min_by(|(_, a), (_, b)| geometry::area(a).total_cmp(&geometry::area(b)))
            .map(|(id, _)| Selection::Outline(id));
        own()
            .find(corner)
            .map(|(id, _)| Selection::Corner(*id))
            .or(item.map(|item| Selection::Object(ObjectId::RoofItem(item))))
            .or_else(|| own().find(bend).map(|(id, _)| Selection::Edge(*id)))
            .or_else(|| edges.iter().find(corner).map(|(id, _)| Selection::Corner(*id)))
            .or_else(|| edges.iter().find(near).map(|(id, _)| Selection::Edge(*id)))
            .or(part)
    }

    fn select_and_drag_roof(&mut self, response: &Response, free: bool) {
        let left = PointerButton::Primary;
        // Drags are only noticed after some distance, but belong to where they started.
        let pressed = response.ctx.input(|i| i.pointer.press_origin()).unwrap_or(Pos2::ZERO);
        let pressed = self.view.to_plan(pressed);
        if response.drag_started_by(left) {
            let hit = self.hit_on_roof(pressed);
            if hit != self.selection && !matches!(hit, Some(Selection::Outline(_)) | None) {
                self.selection = hit;
            }
            self.document.settle();
            self.drag = Some(self.start_roof_drag(hit, pressed));
        }
        if response.clicked_by(left) || response.double_clicked_by(left) {
            let at = response.interact_pointer_pos().map_or(pressed, |p| self.view.to_plan(p));
            self.selection = self.hit_on_roof(at);
            if response.double_clicked_by(left) {
                self.add_part_corner(at, free);
            }
        }
        let Some(drag) = self.drag.take() else { return };
        if let Some(cursor) = response.interact_pointer_pos().map(|p| self.view.to_plan(p)) {
            match &drag {
                Drag::Roof(drag) => self.drag_roof(drag, cursor, free),
                _ => self.view.pan(response.drag_delta()),
            }
        }
        if !response.drag_stopped() {
            self.drag = Some(drag);
        }
    }

    fn start_roof_drag(&self, hit: Option<Selection>, start: Vec2) -> Drag {
        let plan = &self.document.plan;
        let drag = match hit {
            Some(Selection::Corner(id)) => part_of(id.outline).map(|part| {
                let from = document::corner(plan, id).map_or(start, |corner| corner.at);
                RoofDrag::Corners { part, corners: vec![id.index], from, start }
            }),
            Some(Selection::Edge(id)) => document::edge(plan, id).and_then(|edge| {
                if edge.point(0.5).distance(start) * self.view.scale < REACH {
                    return Some(RoofDrag::Bend(id));
                }
                let part = part_of(id.outline)?;
                let count = plan.roof.parts[part].outline.len();
                let corners = vec![id.index, (id.index + 1) % count];
                Some(RoofDrag::Corners { part, corners, from: edge.a, start })
            }),
            Some(Selection::Object(ObjectId::RoofItem(item))) => {
                Some(RoofDrag::Item { item, from: plan.roof.items[item].at, start })
            }
            // Others are only selected with a click, so that dragging can also move the view.
            Some(Selection::Outline(id))
                if self.selection.and_then(Selection::outline)
                    == hit.and_then(Selection::outline) =>
            {
                part_of(id).map(|part| {
                    let corners = plan.roof.parts[part].outline.iter().map(|corner| corner.at);
                    let near = |a: &Vec2, b: &Vec2| a.distance(start).total_cmp(&b.distance(start));
                    RoofDrag::Part { part, from: corners.min_by(near).unwrap_or(start), start }
                })
            }
            _ => None,
        };
        drag.map_or(Drag::View, Drag::Roof)
    }

    /// Everything is worked out from how it was at the start.
    pub fn drag_roof(&mut self, drag: &RoofDrag, cursor: Vec2, free: bool) {
        let both = self.options.both_sides;
        self.document.plan = self.document.settled().clone();
        match drag {
            RoofDrag::Corners { part, corners, from, start } => {
                let by = self.roof_snap(from + cursor - start, free, Some(*part)) - from;
                plan::move_corners(&mut self.document.plan, *part, corners, by, both);
            }
            RoofDrag::Part { part, from, start } => {
                let by = self.roof_snap(from + cursor - start, free, Some(*part)) - from;
                plan::move_part(&mut self.document.plan, *part, by, both);
            }
            RoofDrag::Bend(id) => {
                let edge = document::edge(&self.document.plan, *id);
                let mut bend = edge.map_or(0.0, |edge| edge.bend_through(cursor));
                if self.options.snap_to_grid && !free {
                    let step = 5_f32.to_radians();
                    bend = (bend / step).round() * step;
                }
                if let Some(part) = part_of(id.outline) {
                    plan::bend(&mut self.document.plan, part, id.index, bend, both);
                }
            }
            RoofDrag::Item { item, from, start } => {
                let to = self.to_grid(from + cursor - start, free);
                plan::change_item(&mut self.document.plan, *item, both, |item| {
                    item.at = document::tidy(to);
                });
            }
        }
    }

    fn add_part_corner(&mut self, at: Vec2, free: bool) {
        let Some(Selection::Edge(id)) = self.selection else { return };
        let Some(edge) = document::edge(&self.document.plan, id) else { return };
        let spot = edge.closest(self.to_grid(at, free));
        let Some(part) = part_of(id.outline) else { return };
        if same(spot.at, edge.a) || same(spot.at, edge.b) {
            return;
        }
        let both = self.options.both_sides;
        let index = plan::split(&mut self.document.plan, part, id.index, spot.along, both);
        self.selection = Some(Selection::Corner(CornerId { index, ..id }));
    }
}

/// Steep faces are darker, and higher ones brighter.
fn faces(brush: &Brush, roof: &Roof, shape: &RoofShape) {
    for face in shape.faces().iter().filter(|face| !face.side) {
        let part = face.part.map(|part| &roof.parts[part]);
        let material = part.map_or(roof.material, |part| part.material);
        let color = material.map_or(Color32::from_rgb(105, 115, 130), material_color);
        let height = face.corners[0].z - sim::DECK_HEIGHT;
        // Lit from the upper left.
        let light = face.normal.dot(vec3(-0.4, 0.4, 0.82));
        let bright = (0.25 + 0.4 * light + 0.05 * height).clamp(0.1, 1.0);
        let corners: Vec<Vec2> = face.corners.iter().map(|corner| corner.truncate()).collect();
        let edge = Color32::from_black_alpha(60);
        let [r, g, b, _] = color.to_array().map(|part| (f32::from(part) * bright) as u8);
        brush.shape(&corners, Color32::from_rgb(r, g, b), (1.0, edge));
    }
}

fn edge_fields(ui: &mut Ui, edge: &mut RoofEdge, highest: f32) {
    let size = edge.size();
    // Those that were flat get the size that ships usually have.
    let [mut height, mut width] = if size.y > 0.0 { size.to_array() } else { [0.8, 1.8] };
    height = height.min(highest);
    let round = matches!(edge, RoofEdge::Round { .. });
    let slope = matches!(edge, RoofEdge::Slope { .. });
    let mut changed = false;
    ui.horizontal(|ui| {
        if ui.selectable_label(!round && !slope, "Flat").clicked() {
            *edge = RoofEdge::Flat;
        }
        if ui.selectable_label(slope, "Slope").clicked() {
            *edge = RoofEdge::Slope { height, width };
        }
        if ui.selectable_label(round, "Round").clicked() {
            *edge = RoofEdge::Round { height, width };
        }
    });
    if *edge == RoofEdge::Flat {
        return;
    }
    let mut slider = |value: &mut f32, range, name| {
        changed |= metres(ui, value, range, name).changed();
    };
    slider(&mut height, 0.0..=highest, "Edge height");
    slider(&mut width, 0.1..=Roof::WIDEST * 0.5, "Edge width");
    if changed {
        set_edge(edge, height, width);
    }
}

fn metres(ui: &mut Ui, value: &mut f32, range: RangeInclusive<f32>, name: &str) -> Response {
    // The names have to fit next to them.
    ui.spacing_mut().slider_width = 60.0;
    let slider = Slider::new(value, range).text(name).suffix(" m").step_by(0.1).max_decimals(2);
    // Only looking at something must not change it.
    ui.add(slider.clamping(SliderClamping::Edits))
}

/// Flat ones stay flat.
pub fn set_edge(edge: &mut RoofEdge, to_height: f32, to_width: f32) {
    if let RoofEdge::Slope { height, width } | RoofEdge::Round { height, width } = edge {
        (*height, *width) = (to_height, to_width);
    }
}

fn material_field(ui: &mut Ui, material: &mut Option<Material>) {
    ComboBox::from_label("Material").selected_text(material_name(*material)).show_ui(ui, |ui| {
        for option in std::iter::once(None).chain(Material::ALL.map(Some)) {
            ui.selectable_value(material, option, material_name(option));
        }
    });
    if material.is_some() {
        ui.label("Roofs fill the screen, and in Chrome anything but the usual worn metal is slow to draw.");
    }
}
