//! What the mouse does to the floorplan.

use eframe::egui::{
    Color32, Context, Event, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, Response, Sense,
    Ui,
};
use glam::{Vec2, vec2};
use sim::{
    Fitting, Floorplan, MachineKind, Mount, Opening, OpeningKind, OuterKind, OuterShape, OuterWay,
    Prop, PropKind, RoofItemKind, Segment, Slat, Stairs, StairsKind, WALL_THICKNESS, WallChoice,
    WallKind,
};

use crate::{
    app::{Editor, Mode},
    document::{self, CornerId, ObjectId, OutlineId, Selection},
    evaluation::State,
    geometry::{self, Edge, same},
    materials::{self, Side},
    preview,
    roof::RoofDrag,
    roof_handles::RoofPull,
    view::{Brush, SELECTED, material_color},
};

/// How close to things the mouse has to be, in points on the screen.
pub const REACH: f32 = 9.0;
/// The same for things on the hull, but in metres, because they are drawn next to where they are.
const MOUNT_REACH: f32 = 0.9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    Select,
    Room,
    Opening(OpeningKind),
    /// Or no wall at all.
    Wall(Option<WallKind>),
    /// With the number 0, which is replaced by one that is free.
    Mount(MachineKind),
    Prop(PropKind),
    /// Of the usual size, anywhere.
    Fitting(Fitting),
    Stairs(StairsKind),
    /// On the hull, up from the deck that is open.
    Outer(OuterKind),
    /// Gives `Editor::material` to walls and floors.
    Paint,
    /// Cuts rooms in two, with two clicks.
    Cut,
    /// These are for the roof, see `roof.rs`.
    Raise,
    RaiseRoom,
    RoofItem(RoofItemKind),
}

impl Tool {
    /// What it places can be turned before that.
    fn turns(self) -> bool {
        matches!(self, Self::Prop(_) | Self::Fitting(_) | Self::Stairs(_) | Self::Outer(_))
    }
}

pub enum Drag {
    /// Groups of corners that are at the same place, and where that was. All move by the same.
    Corners {
        groups: Vec<(Vec<CornerId>, Vec2)>,
        start: Vec2,
    },
    Bend(CornerId),
    Object {
        id: ObjectId,
        from: Vec2,
        start: Vec2,
    },
    Room {
        deck: usize,
        room: usize,
        /// The corner that snaps to things.
        from: Vec2,
        start: Vec2,
    },
    /// Where it was in the last frame. Only walls or only floors, whichever it started on.
    Paint {
        floor: bool,
        last: Vec2,
    },
    Roof(RoofDrag),
    Pull(RoofPull),
    View,
}

/// What the cursor is on while painting.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Surface {
    Wall(Side),
    /// The number of the room.
    Floor(usize),
}

impl Editor {
    pub fn canvas_keys(&mut self, ctx: &Context) {
        let pressed = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        if pressed(Key::Escape) {
            if !std::mem::take(&mut self.binding) && self.drawing.is_empty() {
                self.tool = Tool::Select;
            }
            self.drawing.clear();
        }
        if self.mode != Mode::Plan && !(self.mode == Mode::Game && self.ship_view.roof) {
            return;
        }
        if pressed(Key::Enter) {
            if self.tool == Tool::Raise { self.finish_part() } else { self.finish_room() }
        }
        let delete = pressed(Key::Delete) || pressed(Key::Backspace);
        // While furniture is placed in a room, that room is only open.
        let open =
            matches!((self.tool, self.selection), (Tool::Fitting(_), Some(Selection::Outline(_))));
        if delete && self.drawing.pop().is_none() && !open {
            self.delete_selected();
        }
        let turn = pressed(Key::R);
        if turn && self.turn_preview(ctx) {
            return;
        }
        if let (true, Some(Selection::Object(id))) = (turn, self.selection) {
            if self.ship_view.roof {
                self.turn_on_roof();
            } else {
                document::turn_object(&mut self.document.plan, id);
            }
        }
    }

    /// Turns what would be placed next. False if what is selected should turn as well, or instead: right after
    /// placing something, it is still under the cursor.
    fn turn_preview(&mut self, ctx: &Context) -> bool {
        let (cursor, free) = ctx.input(|i| (i.pointer.hover_pos(), i.modifiers.command));
        let cursor = cursor.filter(|p| self.view.rect.contains(*p) && self.mode == Mode::Plan);
        let Some(cursor) = cursor.filter(|_| self.tool.turns()) else { return false };
        self.turns = (self.turns + 1) % 4;
        let at = self.target(self.view.to_plan(cursor), free);
        let selected = match self.selection {
            Some(Selection::Object(id)) => document::object_place(&self.document.plan, id),
            _ => None,
        };
        !selected.is_some_and(|place| place.distance(at) < 0.01)
    }

    pub fn delete_selected(&mut self) {
        if self.ship_view.roof {
            return self.delete_from_roof();
        }
        let plan = &mut self.document.plan;
        match self.selection {
            Some(Selection::Corner(id)) => {
                let corners = shared_corners(plan, id, self.options.together);
                document::remove_corners(plan, &corners);
                self.selection = Some(Selection::Outline(id.outline));
            }
            Some(Selection::Outline(OutlineId::Room { deck, room })) => {
                plan.decks[deck].rooms.remove(room);
                self.selection = None;
            }
            Some(Selection::Object(id)) => {
                document::remove_object(plan, id);
                self.selection = None;
            }
            Some(
                Selection::Outline(OutlineId::Hull | OutlineId::RoofPart(_)) | Selection::Edge(_),
            )
            | None => {}
        }
    }

    pub fn canvas(&mut self, ui: &mut Ui) {
        let response = ui.allocate_rect(self.view.rect, Sense::click_and_drag());
        if self.mode == Mode::Game {
            // Its roof is up to date, so it doesn't matter whether the rest is.
            if self.ship_view.roof && self.roof_in_game(ui, &response) {
                return;
            }
            if let Some(ship) = self.evaluation.ship() {
                self.ship_view.show(ui, &response, ship, self.deck, false);
            }
            let painter = ui.painter_at(self.view.rect);
            return self.show_state(&Brush { painter: &painter, view: &self.view });
        }
        self.move_view(ui, &response);
        let painter = ui.painter_at(self.view.rect);
        painter.rect_filled(self.view.rect, 0.0, Color32::from_gray(24));
        let view = self.view;
        let brush = Brush { painter: &painter, view: &view };
        brush.grid(self.options.grid);
        brush.ruler();

        if self.mode == Mode::Preview && self.ship_view.roof {
            self.show_roof(&brush);
            return self.show_state(&brush);
        }
        if self.mode == Mode::Preview {
            if let Some(ship) = self.evaluation.ship() {
                preview::draw(&brush, ship, self.deck);
            }
            return self.show_state(&brush);
        }
        if self.document.plan.decks.is_empty() {
            return;
        }

        if self.ship_view.roof {
            return self.roof_canvas(ui, &response, &brush);
        }
        let free = ui.input(|i| i.modifiers.command);
        match self.tool {
            Tool::Select if self.binding => self.pick_camera(&response, free),
            Tool::Select => self.select_and_drag(&response, free),
            Tool::Room => self.draw_room(&response, free),
            Tool::Cut => self.cut(&response, free),
            Tool::Paint => self.paint(&response),
            _ => self.place(&response, free),
        }

        let plan = &self.document.plan;
        if self.options.show_below && self.deck + 1 < plan.decks.len() {
            brush.faint(plan, self.deck + 1, Color32::from_rgb(120, 85, 50));
        }
        if self.options.show_above && self.deck > 0 {
            brush.faint(plan, self.deck - 1, Color32::from_rgb(60, 85, 130));
        }
        // While something is dragged, walls change all the time.
        let painting = self.tool == Tool::Paint;
        let still = painting || self.drag.is_none();
        let any = painting || !plan.decks[self.deck].materials.is_empty();
        let walls = if still && any { self.walls.of(plan).ok() } else { None };
        let segments = walls.map(|decks| &decks[self.deck][..]);
        brush.deck(plan, self.deck, self.selection, segments, painting);
        brush.bindings(plan, self.deck, self.selection, self.binding);
        if self.binding {
            let top =
                self.view.to_plan(self.view.rect.center_top() + eframe::egui::vec2(0.0, 18.0));
            let text = "Click a camera for this screen, or the hull for a new one. Escape cancels.";
            brush.text(top, text, 14.0, Color32::WHITE);
        }

        let hover = response.hover_pos().map(|p| self.view.to_plan(p));
        if painting {
            self.show_brush(&brush, hover, ui.input(|i| i.modifiers.shift));
        } else if let Some(cursor) = hover.filter(|_| self.tool != Tool::Select) {
            let at = self.target(cursor, free);
            // What a click would place, as it would be.
            let mut with = plan.clone();
            if let Some(id) = place(&mut with, self.deck, self.tool, at, cursor, self.turns) {
                let mut faint = painter.clone();
                faint.multiply_opacity(0.55);
                Brush { painter: &faint, view: &view }.object(&with, self.deck, id, false);
            } else {
                painter.circle_stroke(self.view.to_screen(at), 5.0, (1.5, Color32::WHITE));
            }
            let mut points = self.drawing.clone();
            points.push(at);
            for pair in points.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let bend = document::wall_bend(plan, self.deck, a, b);
                brush.edge(&Edge { a, b, bend }, (2.0, Color32::WHITE));
            }
            if let (Tool::Room | Tool::Cut, [.., a, b]) = (self.tool, &points[..]) {
                let bend = document::wall_bend(plan, self.deck, *a, *b);
                brush.length(&Edge { a: *a, b: *b, bend });
            }
        }
        for at in &self.drawing {
            painter.circle_filled(self.view.to_screen(*at), 4.0, Color32::WHITE);
        }
        if let Some(at) = hover {
            let corner = self.view.rect.right_bottom() - eframe::egui::vec2(10.0, 10.0);
            let text = format!("{:.2}, {:.2}", at.x, at.y);
            let font = eframe::egui::FontId::monospace(12.0);
            painter.text(corner, eframe::egui::Align2::RIGHT_BOTTOM, text, font, Color32::GRAY);
        }
    }

    /// Over the last ship that worked: what is wrong with it.
    fn show_state(&self, brush: &Brush) {
        let orange = Color32::from_rgb(255, 170, 110);
        let state = self.evaluation.state(self.options.automatic);
        let (text, color, old) = match (state, self.evaluation.problem()) {
            (State::Current, None) => return,
            (State::Current, Some(problem)) => {
                (format!("The game can't build it: {problem}"), orange, true)
            }
            (State::Outdated, _) => {
                ("Something changed since. Evaluate shows the new ship.".into(), orange, true)
            }
            (State::Running, _) => {
                ("Evaluating...".into(), Color32::WHITE, self.evaluation.is_slow())
            }
        };
        if old && self.evaluation.ship().is_some() {
            brush.painter.rect_filled(self.view.rect, 0.0, Color32::from_black_alpha(150));
        }
        let top = self.view.to_plan(self.view.rect.center_top() + eframe::egui::vec2(0.0, 24.0));
        brush.text(top, text, 14.0, color);
    }

    /// Two fingers move it and pinching zooms, or else the wheel zooms, and the right or middle
    /// button moves it.
    fn move_view(&mut self, ui: &Ui, response: &Response) {
        for button in [PointerButton::Secondary, PointerButton::Middle] {
            if response.dragged_by(button) {
                self.view.pan(response.drag_delta());
            }
        }
        let Some(cursor) = response.hover_pos() else { return };
        let (events, pinch) = ui.input(|i| (i.events.clone(), i.zoom_delta()));
        let mut wheel = false;
        for event in events {
            let Event::MouseWheel { unit, delta, modifiers, .. } = event else { continue };
            match unit {
                MouseWheelUnit::Point if !modifiers.command => self.view.pan(delta),
                MouseWheelUnit::Point => {}
                _ => {
                    self.view.zoom(1.15_f32.powf(delta.y), cursor);
                    wheel = true;
                }
            }
        }
        // With the command key, scrolling with two fingers is in here too.
        if !wheel && pinch != 1.0 {
            self.view.zoom(pinch, cursor);
        }
    }

    fn select_and_drag(&mut self, response: &Response, free: bool) {
        let left = PointerButton::Primary;
        // Drags are only noticed after some distance, but belong to where they started.
        let pressed = response.ctx.input(|i| i.pointer.press_origin()).unwrap_or(Pos2::ZERO);
        let pressed = self.view.to_plan(pressed);
        if response.drag_started_by(left) {
            let hit = self.hit(pressed);
            if hit != self.selection && !matches!(hit, Some(Selection::Outline(_)) | None) {
                self.selection = hit;
            }
            // Everything is worked out from how it was at the start.
            self.document.settle();
            self.drag = Some(self.start_drag(hit, pressed));
        }
        if response.clicked_by(left) || response.double_clicked_by(left) {
            let at = response.interact_pointer_pos().map_or(pressed, |p| self.view.to_plan(p));
            self.selection = self.hit(at);
            if response.double_clicked_by(left) {
                self.add_corner(at, free);
            }
        }

        let Some(drag) = self.drag.take() else { return };
        if let Some(cursor) = response.interact_pointer_pos().map(|p| self.view.to_plan(p)) {
            match &drag {
                Drag::Corners { groups, start } => {
                    self.document.plan = self.document.settled().clone();
                    let moving: Vec<CornerId> = groups.iter().flat_map(|g| g.0.clone()).collect();
                    let by = self.snap(groups[0].1 + cursor - start, free, &moving) - groups[0].1;
                    let moves = groups.iter().map(|(corners, from)| (corners.clone(), from + by));
                    self.move_corners(&moves.collect::<Vec<_>>());
                }
                Drag::Bend(id) => {
                    self.document.plan = self.document.settled().clone();
                    let edge = document::edge(&self.document.plan, *id);
                    let mut bend = edge.map_or(0.0, |e| e.bend_through(cursor));
                    if self.options.snap_to_grid && !free {
                        let step = 5_f32.to_radians();
                        bend = (bend / step).round() * step;
                    }
                    document::bend_wall(&mut self.document.plan, *id, bend, self.options.together);
                }
                Drag::Object { id, from, start } => {
                    let to = self.to_grid(from + cursor - start, free);
                    self.document.plan = self.document.settled().clone();
                    document::move_object(&mut self.document.plan, *id, to);
                }
                Drag::Room { deck, room, from, start } => {
                    self.document.plan = self.document.settled().clone();
                    let outline = OutlineId::Room { deck: *deck, room: *room };
                    let count = document::outline(&self.document.plan, outline).map_or(0, Vec::len);
                    let own: Vec<CornerId> =
                        (0..count).map(|index| CornerId { outline, index }).collect();
                    let by = self.snap(from + cursor - start, free, &own) - from;
                    document::move_room(&mut self.document.plan, *deck, *room, by);
                }
                Drag::View | Drag::Paint { .. } | Drag::Roof(_) | Drag::Pull(_) => {
                    self.view.pan(response.drag_delta())
                }
            }
        }
        if response.drag_stopped() {
            if matches!(drag, Drag::Corners { .. } | Drag::Room { .. }) {
                self.stitch();
            }
        } else {
            self.drag = Some(drag);
        }
    }

    /// For the selected screen. Those on other decks count too, as the hull is the same there.
    fn pick_camera(&mut self, response: &Response, free: bool) {
        if !response.clicked_by(PointerButton::Primary) {
            return;
        }
        let (Some(at), Some(Selection::Object(screen))) =
            (response.interact_pointer_pos(), self.selection)
        else {
            return;
        };
        let at = self.view.to_plan(at);
        let on_grid = self.to_grid(at, free);
        let reach = REACH / self.view.scale;
        let plan = &mut self.document.plan;
        let away = |id| document::object_place(plan, id).map_or(f32::MAX, |p| p.distance(at));
        let near = document::cameras(plan).map(|(id, number)| (away(id), number));
        let near = near.min_by(|a, b| a.0.total_cmp(&b.0));
        let near = near.filter(|(away, _)| *away < reach.max(MOUNT_REACH));
        if let Some((_, number)) = near {
            document::bind(plan, screen, number);
        } else if document::closest_wall(plan, self.deck, true, at).distance(at) < reach {
            let number = document::free_number(plan, MachineKind::Camera);
            let at = document::closest_wall(plan, self.deck, true, on_grid);
            let camera = Mount { kind: MachineKind::Camera(number), at };
            plan.decks[self.deck].mounts.push(camera);
            document::bind(plan, screen, number);
        } else {
            return;
        }
        self.binding = false;
    }

    fn start_drag(&self, hit: Option<Selection>, start: Vec2) -> Drag {
        let plan = &self.document.plan;
        let together = self.options.together;
        match hit {
            Some(Selection::Corner(id)) => {
                let at = document::corner(plan, id).map_or(start, |c| c.at);
                Drag::Corners { groups: vec![(shared_corners(plan, id, together), at)], start }
            }
            Some(Selection::Edge(id)) => {
                let Some(edge) = document::edge(plan, id) else { return Drag::View };
                if edge.point(0.5).distance(start) * self.view.scale < REACH {
                    return Drag::Bend(id);
                }
                let count = document::outline(plan, id.outline).map_or(1, Vec::len);
                let end = CornerId { index: (id.index + 1) % count, ..id };
                let group = |id, at| (shared_corners(plan, id, together), at);
                Drag::Corners { groups: vec![group(id, edge.a), group(end, edge.b)], start }
            }
            Some(Selection::Object(id)) => {
                let from = document::object_place(plan, id).unwrap_or(start);
                Drag::Object { id, from, start }
            }
            // Others are only selected with a click, so that dragging can also move the view.
            Some(Selection::Outline(outline @ OutlineId::Room { deck, room }))
                if self.selection.and_then(Selection::outline) == Some(outline) =>
            {
                let corners = document::outline(plan, outline).into_iter().flatten().map(|c| c.at);
                let near = corners
                    .min_by(|a, b| a.distance(start).total_cmp(&b.distance(start)))
                    .unwrap_or(start);
                Drag::Room { deck, room, from: near, start }
            }
            Some(Selection::Outline(_)) | None => Drag::View,
        }
    }

    pub fn move_corners(&mut self, moves: &[(Vec<CornerId>, Vec2)]) {
        let plan = &mut self.document.plan;
        if self.options.together {
            document::move_walls(plan, moves);
        } else {
            moves.iter().for_each(|(corners, to)| document::move_corners(plan, corners, *to));
        }
    }

    /// Makes outlines that touch share corners, and finds the selected one again after that.
    pub fn stitch(&mut self) {
        let plan = &mut self.document.plan;
        let at = match self.selection {
            Some(Selection::Corner(id) | Selection::Edge(id)) => document::corner(plan, id),
            _ => None,
        };
        document::stitch(plan, self.deck);
        let find = |id: CornerId| {
            let outline = document::outline(plan, id.outline)?;
            let index = outline.iter().position(|c| at.is_some_and(|at| same(c.at, at.at)))?;
            Some(CornerId { index, ..id })
        };
        self.selection = match self.selection {
            Some(Selection::Corner(id)) => find(id).map(Selection::Corner),
            Some(Selection::Edge(id)) => find(id).map(Selection::Edge),
            other => other,
        };
    }

    fn add_corner(&mut self, at: Vec2, free: bool) {
        let Some(Selection::Edge(id)) = self.selection else { return };
        let Some(edge) = document::edge(&self.document.plan, id) else { return };
        let spot = edge.closest(self.to_grid(at, free));
        if same(spot.at, edge.a) || same(spot.at, edge.b) {
            return;
        }
        let edges = document::shared_edges(&self.document.plan, id);
        let edges = if self.options.together { edges } else { vec![(id, false)] };
        document::split_edges(&mut self.document.plan, &edges, spot.along);
        self.selection = Some(Selection::Corner(CornerId { index: id.index + 1, ..id }));
    }

    /// What is under the cursor. What belongs to the selected outline comes first.
    fn hit(&self, at: Vec2) -> Option<Selection> {
        let plan = &self.document.plan;
        let reach = REACH / self.view.scale;
        let selected = self.selection.and_then(Selection::outline);
        // Rooms before the hull, as they lie on it.
        let mut edges: Vec<(CornerId, Edge)> = document::edges(plan, self.deck).collect();
        edges.sort_by_key(|(id, _)| (Some(id.outline) != selected, id.outline == OutlineId::Hull));
        let corner = |only: bool| {
            let near = edges.iter().filter(|(id, _)| !only || Some(id.outline) == selected);
            let near = near.filter(|(_, edge)| edge.a.distance(at) < reach);
            near.map(|(id, _)| Selection::Corner(*id)).next()
        };
        let bend = || {
            let own = edges.iter().filter(|(id, _)| Some(id.outline) == selected);
            own.filter(|(_, edge)| edge.point(0.5).distance(at) < reach)
                .map(|(id, _)| Selection::Edge(*id))
                .next()
        };
        let edge = || {
            // Anywhere on them, also when they are large on the screen.
            let reach = (reach * 0.7).max(WALL_THICKNESS * 0.5);
            let near = edges.iter().filter(|(_, edge)| edge.closest(at).distance < reach);
            near.map(|(id, _)| Selection::Edge(*id)).next()
        };
        let inside = || document::outline_at(plan, self.deck, at).map(Selection::Outline);
        corner(true)
            .or_else(|| self.object_at(at, reach).map(Selection::Object))
            .or_else(bend)
            .or_else(|| corner(false))
            .or_else(edge)
            .or_else(|| self.stairs_at(at).map(Selection::Object))
            .or_else(inside)
    }

    fn object_at(&self, at: Vec2, reach: f32) -> Option<ObjectId> {
        let (deck, floor) = (self.deck, self.document.plan.decks.get(self.deck)?);
        let prop = floor.props.iter().rposition(|p| geometry::contains(&p.shape.corners(), at));
        // People stand on displays, and things can too.
        let fitting = |is_display: bool| {
            let index = floor.fittings.iter().rposition(|f| {
                matches!(f, Fitting::Display(_)) == is_display
                    && geometry::contains(&f.shape().corners(), at)
            });
            index.map(|index| ObjectId::Fitting { deck, index })
        };
        let wall = floor.walls.iter().rposition(|w| w.at.distance(at) < reach);
        // They are drawn outside of the hull.
        let mount = floor.mounts.iter().rposition(|m| m.at.distance(at) < reach.max(MOUNT_REACH));
        // Those that start here come first.
        let shapes = self.document.plan.outer_shapes();
        let outer = |end: usize| {
            let here = |s: &OuterShape| s.decks[end] == deck && s.slat().distance(at) < reach;
            shapes.iter().rposition(here)
        };
        let outer = outer(0).or(outer(1));
        // Those on walls are painted instead.
        let stray = floor.materials.iter().rposition(|m| {
            let wall = document::closest_wall(&self.document.plan, deck, false, m.at);
            m.at.distance(at) < reach && m.at.distance(wall) > WALL_THICKNESS
        });
        let opening =
            floor.openings.iter().rposition(|o| o.at.distance(at) < reach.max(o.width * 0.3));
        fitting(false)
            .or(prop.map(|index| ObjectId::Prop { deck, index }))
            .or(opening.map(|index| ObjectId::Opening { deck, index }))
            .or(wall.map(|index| ObjectId::Wall { deck, index }))
            .or(mount.map(|index| ObjectId::Mount { deck, index }))
            .or(outer.map(ObjectId::Outer))
            .or(stray.map(|index| ObjectId::Material { deck, index }))
            .or_else(|| fitting(true))
    }

    fn stairs_at(&self, at: Vec2) -> Option<ObjectId> {
        let here = |s: &Stairs| s.upper_deck == self.deck || s.upper_deck + 1 == self.deck;
        let found = self.document.plan.stairs.iter().rposition(|s| here(s) && s.rect.contains(at));
        found.map(ObjectId::Stairs)
    }

    pub fn to_grid(&self, at: Vec2, free: bool) -> Vec2 {
        if self.options.snap_to_grid && !free {
            (at / self.options.grid).round() * self.options.grid
        } else {
            at
        }
    }

    /// To a corner, else to a wall, and else to the grid. Without those corners that are being moved.
    fn snap(&self, at: Vec2, free: bool, moving: &[CornerId]) -> Vec2 {
        let grid = self.to_grid(at, free);
        if free || !self.options.snap_to_walls {
            return grid;
        }
        let plan = &self.document.plan;
        let reach = REACH / self.view.scale;
        let still = |id: CornerId| {
            let count = document::outline(plan, id.outline).map_or(1, Vec::len);
            let next = CornerId { index: (id.index + 1) % count, ..id };
            (!moving.contains(&id), !moving.contains(&next))
        };
        let edges = || document::edges(plan, self.deck).map(|(id, edge)| (still(id), edge));
        let nearest = |a: &Vec2, b: &Vec2| a.distance(at).total_cmp(&b.distance(at));
        let corners = edges().filter(|((start, _), _)| *start).map(|(_, edge)| edge.a);
        if let Some(corner) = corners.min_by(nearest).filter(|c| c.distance(at) < reach) {
            return corner;
        }
        // Along the wall it still keeps to the grid.
        let walls = edges().filter(|((start, end), _)| *start && *end);
        let walls = walls.filter(|(_, edge)| edge.closest(at).distance < reach);
        walls.map(|(_, edge)| edge.closest(grid).at).min_by(nearest).unwrap_or(grid)
    }

    /// Where something goes with the current tool if the cursor is there.
    fn target(&self, at: Vec2, free: bool) -> Vec2 {
        let plan = &self.document.plan;
        let deck = self.deck;
        match self.tool {
            Tool::Room => {
                let first = self.drawing.first().filter(|_| self.drawing.len() > 2);
                let close = first.filter(|f| f.distance(at) * self.view.scale < REACH);
                close.copied().unwrap_or_else(|| self.snap(at, free, &[]))
            }
            Tool::Opening(kind) => document::closest_wall(
                plan,
                deck,
                kind == OpeningKind::Hatch,
                self.to_grid(at, free),
            ),
            Tool::Wall(_) => document::closest_wall(plan, deck, false, self.to_grid(at, free)),
            Tool::Mount(_) | Tool::Outer(_) => {
                document::closest_wall(plan, deck, true, self.to_grid(at, free))
            }
            Tool::Cut => document::closest_wall(plan, deck, false, self.snap(at, free, &[])),
            Tool::Prop(_) | Tool::Fitting(_) | Tool::Stairs(_) => self.to_grid(at, free),
            Tool::Select | Tool::Paint => self.to_grid(at, free),
            Tool::Raise | Tool::RaiseRoom | Tool::RoofItem(_) => self.to_grid(at, free),
        }
    }

    fn draw_room(&mut self, response: &Response, free: bool) {
        if !response.clicked_by(PointerButton::Primary) {
            return;
        }
        let Some(at) = response.interact_pointer_pos() else { return };
        let at = self.target(self.view.to_plan(at), free);
        let closes = self.drawing.first().is_some_and(|first| same(*first, at));
        let again = self.drawing.last().is_some_and(|last| same(*last, at));
        if (closes && self.drawing.len() > 2) || (again && response.double_clicked()) {
            self.finish_room();
        } else if !again {
            self.drawing.push(at);
        }
    }

    fn finish_room(&mut self) {
        if self.drawing.len() < 3 {
            return;
        }
        let points = std::mem::take(&mut self.drawing);
        if let Some(room) = document::add_room(&mut self.document.plan, self.deck, &points) {
            self.selection = Some(Selection::Outline(OutlineId::Room { deck: self.deck, room }));
        }
    }

    fn cut(&mut self, response: &Response, free: bool) {
        if !response.clicked_by(PointerButton::Primary) {
            return;
        }
        let Some(at) = response.interact_pointer_pos() else { return };
        let at = self.target(self.view.to_plan(at), free);
        let Some(from) = self.drawing.pop() else { return self.drawing.push(at) };
        self.message.clear();
        match document::cut_room(&mut self.document.plan, self.deck, from, at) {
            Ok(room) => {
                let deck = self.deck;
                self.selection = Some(Selection::Outline(OutlineId::Room { deck, room }));
            }
            Err(problem) => self.message = problem.into(),
        }
    }

    /// The walls of this deck, or why there are none.
    fn segments(&mut self) -> Result<Vec<Segment>, String> {
        let plan = &self.document.plan;
        match self.walls.of(plan) {
            Ok(decks) => Ok(decks[self.deck].clone()),
            // The reason is about a simpler ship, so rather say what is wrong with this one.
            Err(reason) => Err(plan.problem().unwrap_or(reason.into())),
        }
    }

    fn surface(&self, at: Vec2, segments: &[Segment]) -> Option<Surface> {
        let reach = (REACH / self.view.scale).max(WALL_THICKNESS);
        if let Some(side) = materials::side_at(segments, at, reach) {
            let wall = materials::has_material(&segments[side.segment]);
            return wall.then_some(Surface::Wall(side));
        }
        // In doorways, and where walls are not known, it is not the floor that was meant.
        if document::closest_wall(&self.document.plan, self.deck, false, at).distance(at) < reach {
            return None;
        }
        match document::outline_at(&self.document.plan, self.deck, at) {
            Some(OutlineId::Room { room, .. }) => Some(Surface::Floor(room)),
            _ => None,
        }
    }

    /// A click or a drag paints. With shift it is all walls of the room, and with alt the material
    /// under the cursor is picked up.
    fn paint(&mut self, response: &Response) {
        let (down, modifiers) = response.ctx.input(|i| (i.pointer.primary_down(), i.modifiers));
        let down = down && response.is_pointer_button_down_on();
        let before = self.drag.take();
        // Clicks can be so fast that the button is never seen down.
        let clicked = before.is_none() && response.clicked_by(PointerButton::Primary);
        if !down && !clicked && before.is_none() {
            return;
        }
        let Some(at) = response.interact_pointer_pos().or(response.hover_pos()) else { return };
        let at = self.view.to_plan(at);
        let segments = self.segments().unwrap_or_default();
        let deck = self.deck;
        let here = self.surface(at, &segments);
        if modifiers.alt {
            let floor = &self.document.plan.decks[deck];
            match here {
                Some(Surface::Wall(Side { segment, left })) => {
                    self.material = materials::looks(floor, &segments)[segment][usize::from(!left)];
                }
                Some(Surface::Floor(room)) => self.material = floor.rooms[room].floor,
                None => {}
            }
            return;
        }
        if modifiers.shift {
            let room = document::outline_at(&self.document.plan, deck, at);
            if let Some(OutlineId::Room { room, .. }) = room {
                self.paint_room(room);
            }
            return;
        }

        let floor = match before {
            Some(Drag::Paint { floor, .. }) => floor,
            _ => matches!(here, Some(Surface::Floor(_))),
        };
        let last = match before {
            Some(Drag::Paint { last, .. }) => last,
            _ => at,
        };
        // The mouse can move far in a frame.
        let steps = (last.distance(at) / 0.2).ceil().clamp(1.0, 500.0) as usize;
        for i in 1..=steps {
            let at = last.lerp(at, i as f32 / steps as f32);
            let surface = self.surface(at, &segments);
            let floors = &mut self.document.plan.decks[deck];
            match surface {
                Some(Surface::Floor(room)) if floor => floors.rooms[room].floor = self.material,
                Some(Surface::Wall(side)) if !floor => {
                    materials::paint(floors, &segments, &[side], self.material);
                }
                _ => {}
            }
        }
        self.drag = down.then_some(Drag::Paint { floor, last: at });
    }

    /// All of its walls, but not the floor.
    pub fn paint_room(&mut self, room: usize) {
        let Ok(segments) = self.segments() else { return };
        let sides = materials::sides_of_room(&self.document.plan, self.deck, room, &segments);
        let deck = &mut self.document.plan.decks[self.deck];
        materials::paint(deck, &segments, &sides, self.material);
    }

    /// Shows what a click would paint, or why it can't.
    fn show_brush(&mut self, brush: &Brush, hover: Option<Vec2>, whole_room: bool) {
        let segments = self.segments();
        if let Err(problem) = &segments {
            let top =
                self.view.to_plan(self.view.rect.center_top() + eframe::egui::vec2(0.0, 24.0));
            let text =
                format!("Only floors can be painted, because the walls don't work yet:\n{problem}");
            brush.text(top, text, 14.0, Color32::from_rgb(255, 170, 110));
        }
        let segments = segments.unwrap_or_default();
        let Some(at) = hover else { return };
        let plan = &self.document.plan;
        let room = match document::outline_at(plan, self.deck, at) {
            Some(OutlineId::Room { room, .. }) if whole_room => Some(room),
            _ => None,
        };
        let surface = self.surface(at, &segments);
        let sides = match (room, surface) {
            (Some(room), _) => materials::sides_of_room(plan, self.deck, room, &segments),
            (None, Some(Surface::Wall(side))) => vec![side],
            _ => Vec::new(),
        };
        for side in sides {
            let edge = materials::edge_of(&segments[side.segment]);
            brush.side(&edge, [0.0, 1.0], side.left, 4.0, SELECTED);
        }
        if let (None, Some(Surface::Floor(room))) = (room, surface) {
            for edge in geometry::edges(&plan.decks[self.deck].rooms[room].outline) {
                brush.edge(&edge, (2.0, SELECTED));
            }
        }
        let color = self.material.map_or(Color32::TRANSPARENT, material_color);
        let at = self.view.to_screen(at) + eframe::egui::vec2(14.0, 14.0);
        brush.painter.circle(at, 5.0, color, (1.5, Color32::WHITE));
    }

    fn place(&mut self, response: &Response, free: bool) {
        if !response.clicked_by(PointerButton::Primary) {
            return;
        }
        let Some(at) = response.interact_pointer_pos() else { return };
        let cursor = self.view.to_plan(at);
        let at = self.target(cursor, free);
        let placed = place(&mut self.document.plan, self.deck, self.tool, at, cursor, self.turns);
        self.selection = placed.map(Selection::Object);
    }
}

pub fn shared_corners(plan: &Floorplan, id: CornerId, together: bool) -> Vec<CornerId> {
    if together { document::shared_corners(plan, id) } else { vec![id] }
}

/// Adds something of the usual size, turned this often. Screens face the cursor.
fn place(
    plan: &mut Floorplan,
    deck: usize,
    tool: Tool,
    at: Vec2,
    cursor: Vec2,
    turns: u8,
) -> Option<ObjectId> {
    let id = match tool {
        Tool::Select | Tool::Room | Tool::Paint | Tool::Cut => return None,
        Tool::Raise | Tool::RaiseRoom | Tool::RoofItem(_) => return None,
        Tool::Opening(kind) => {
            let width = match kind {
                OpeningKind::Door => 1.8,
                OpeningKind::Window => 3.0,
                OpeningKind::Hatch => 2.6,
                OpeningKind::Screen { .. } => 3.0,
            };
            let kind = match kind {
                OpeningKind::Screen { .. } => {
                    document::new_screen(plan, document::face(plan, deck, at, cursor))
                }
                other => other,
            };
            let openings = &mut plan.decks[deck].openings;
            openings.push(Opening { kind, at, width });
            ObjectId::Opening { deck, index: openings.len() - 1 }
        }
        Tool::Wall(kind) => {
            let walls = &mut plan.decks[deck].walls;
            walls.push(WallChoice { at, kind });
            ObjectId::Wall { deck, index: walls.len() - 1 }
        }
        Tool::Mount(kind) => {
            let kind = with_free_number(plan, kind);
            let mounts = &mut plan.decks[deck].mounts;
            mounts.push(Mount { kind, at });
            ObjectId::Mount { deck, index: mounts.len() - 1 }
        }
        Tool::Prop(kind) => {
            let half = match kind {
                PropKind::Crate => vec2(0.6, 0.6),
                PropKind::Bunk => vec2(1.0, 0.45),
                PropKind::Locker => vec2(0.5, 0.3),
            };
            let props = &mut plan.decks[deck].props;
            props.push(Prop { kind, shape: Slat { middle: at, along: Vec2::X, half } });
            ObjectId::Prop { deck, index: props.len() - 1 }
        }
        Tool::Fitting(mut fitting) => {
            fitting.move_to(at);
            // Otherwise the generator would add the same things again.
            if let Some(OutlineId::Room { deck, room }) = document::outline_at(plan, deck, at) {
                plan.decks[deck].rooms[room].handmade = true;
            }
            ObjectId::Fitting { deck, index: document::add_fitting(plan, deck, fitting) }
        }
        Tool::Stairs(kind) => {
            // On the last deck, they are those from the one above.
            let upper_deck =
                if deck + 1 < plan.decks.len() { deck } else { deck.saturating_sub(1) };
            plan.stairs.push(document::new_stairs(kind, upper_deck, at, Vec2::NEG_Y));
            ObjectId::Stairs(plan.stairs.len() - 1)
        }
        Tool::Outer(kind) => {
            let upper_deck = deck.checked_sub(1);
            let at = document::tidy(at);
            plan.outer_ways.push(OuterWay { kind, upper_deck, at, clockwise: false });
            ObjectId::Outer(plan.outer_ways.len() - 1)
        }
    };
    if tool.turns() {
        (0..turns).for_each(|_| document::turn_object(plan, id));
    }
    Some(id)
}

pub fn with_free_number(plan: &Floorplan, kind: MachineKind) -> MachineKind {
    match kind {
        MachineKind::Camera(_) => {
            MachineKind::Camera(document::free_number(plan, MachineKind::Camera))
        }
        MachineKind::Turret(_) => {
            MachineKind::Turret(document::free_number(plan, MachineKind::Turret))
        }
        other => other,
    }
}
