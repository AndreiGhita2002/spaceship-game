//! Draws floorplans from above, with the bow at the top.

use eframe::egui::{
    Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2,
};
use glam::Vec2;
use sim::{
    Choice, Fitting, Floorplan, MachineKind, Material, Opening, OpeningKind, OuterKind, OuterShape,
    PropKind, RoomKind, Segment, Stairs, StairsKind, WALL_THICKNESS, WallKind,
};

use crate::{
    document::{
        CornerId, ObjectId, OutlineId, Selection, Span, camera_of, cameras, edge, edges,
        object_place, opening_width, outline, outlines, screens_of, span_at,
    },
    geometry::{self, Edge},
    materials::{edge_of, looks},
    panels::fitting_name,
};

/// How finely arcs are drawn, in radians.
const STEP: f32 = 0.05;
/// Pixels for each metre, zoomed out as far as possible: enough for ships that are kilometres long.
const SMALLEST: f32 = 0.1;
pub const SELECTED: Color32 = Color32::from_rgb(255, 210, 60);
const HULL: Color32 = Color32::from_rgb(205, 210, 220);
const SCREEN: Color32 = Color32::from_rgb(90, 240, 200);
const MOUNT: Color32 = Color32::from_rgb(230, 120, 200);
const OUTER: Color32 = Color32::from_rgb(230, 190, 110);
/// Where people get onto stairs and ladders.
const WAY: Color32 = Color32::from_rgb(190, 255, 120);
const WALL: Color32 = Color32::from_rgb(150, 155, 165);

/// Which part of the floorplan is on the screen.
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// Of the canvas, on the screen.
    pub rect: Rect,
    /// What is in the middle of it, in metres.
    pub center: Vec2,
    /// Points on the screen for a metre.
    pub scale: f32,
}

impl Default for View {
    fn default() -> Self {
        Self { rect: Rect::ZERO, center: Vec2::ZERO, scale: 25.0 }
    }
}

impl View {
    pub fn to_screen(self, p: Vec2) -> Pos2 {
        let from = (p - self.center) * self.scale;
        self.rect.center() + vec2(from.x, -from.y)
    }

    pub fn to_plan(self, p: Pos2) -> Vec2 {
        let from = p - self.rect.center();
        self.center + Vec2::new(from.x, -from.y) / self.scale
    }

    /// Everything stays where it is on the screen.
    pub fn resize(&mut self, rect: Rect) {
        self.center = self.to_plan(rect.center());
        self.rect = rect;
    }

    pub fn pan(&mut self, by: eframe::egui::Vec2) {
        self.center -= Vec2::new(by.x, -by.y) / self.scale;
    }

    /// Keeps the place under the cursor where it is.
    pub fn zoom(&mut self, by: f32, around: Pos2) {
        let before = self.to_plan(around);
        self.scale = (self.scale * by).clamp(SMALLEST, 400.0);
        self.center += before - self.to_plan(around);
    }

    pub fn fit(&mut self, plan: &Floorplan) {
        let hull = geometry::polygon(&plan.outline, STEP);
        let Some(bounds) = geometry::bounds(hull) else { return };
        let size = bounds.size().max(Vec2::ONE);
        self.center = bounds.center();
        let scale = (self.rect.width() / size.x).min(self.rect.height() / size.y) * 0.85;
        self.scale = scale.clamp(SMALLEST, 400.0);
    }
}

pub fn room_color(kind: RoomKind) -> Color32 {
    let [r, g, b] = match kind {
        RoomKind::Corridor => [80, 84, 92],
        RoomKind::Bridge => [60, 100, 160],
        RoomKind::Engineering => [160, 100, 45],
        RoomKind::LifeSupport => [60, 135, 125],
        RoomKind::Gunnery => [150, 60, 60],
        RoomKind::Medbay => [70, 140, 80],
        RoomKind::Quarters => [120, 85, 145],
        RoomKind::Cargo => [125, 115, 70],
        RoomKind::EmptySystem => [165, 95, 130],
    };
    Color32::from_rgb(r, g, b)
}

fn opening_color(kind: OpeningKind) -> Color32 {
    match kind {
        OpeningKind::Door => Color32::from_rgb(120, 220, 120),
        OpeningKind::Window => Color32::from_rgb(110, 200, 255),
        OpeningKind::Hatch => Color32::from_rgb(255, 150, 70),
        OpeningKind::Screen { .. } => SCREEN,
    }
}

/// Behind the dashes where there is no wall.
const NO_WALL: Color32 = Color32::from_gray(40);

pub fn wall_color(kind: WallKind) -> Color32 {
    match kind {
        WallKind::Partition => Color32::from_rgb(190, 170, 130),
        WallKind::Standard => WALL,
        WallKind::Reinforced => Color32::from_rgb(120, 140, 200),
    }
}

/// Only to tell them apart, roughly in the colours that they have in the game.
pub fn material_color(material: Material) -> Color32 {
    let [r, g, b] = match material {
        Material::Plain => [225, 225, 225],
        Material::WornMetal => [120, 130, 145],
        Material::Rust => [165, 80, 40],
        Material::Steel => [170, 185, 200],
        Material::Verdigris => [80, 170, 145],
        Material::Brass => [205, 165, 70],
        Material::Bone => [225, 215, 185],
        Material::Flesh => [205, 95, 95],
        Material::Chitin => [70, 50, 80],
        Material::StainedGlass => [150, 70, 210],
        Material::Wax => [240, 220, 130],
        Material::Ember => [255, 110, 30],
        Material::Concrete => [140, 140, 135],
        Material::GlassBlocks => [150, 220, 225],
        Material::Planks => [140, 100, 60],
        Material::Graffiti => [240, 70, 180],
        Material::Moss => [90, 140, 50],
        Material::Rug => [150, 30, 50],
        Material::Mosaic => [50, 110, 200],
        Material::TreadPlate => [90, 95, 105],
        Material::ScrapedPaint => [190, 200, 80],
        Material::PeelingPlaster => [200, 180, 160],
        Material::Mould => [70, 90, 60],
        Material::CrackedPaint => [100, 150, 180],
        Material::StationTiles => [235, 240, 210],
        Material::RustSheet => [120, 55, 35],
        Material::MetalStrips => [145, 150, 160],
        Material::PinkPlaster => [240, 160, 175],
    };
    Color32::from_rgb(r, g, b)
}

/// Draws on the canvas in metres.
pub struct Brush<'a> {
    pub painter: &'a Painter,
    pub view: &'a View,
}

impl Brush<'_> {
    pub fn grid(&self, step: f32) {
        let (low, high) = (
            self.view.to_plan(self.view.rect.left_bottom()),
            self.view.to_plan(self.view.rect.right_top()),
        );
        let step = [step, 1.0, 5.0, 10.0, 50.0, 100.0];
        let step = step.into_iter().find(|s| s * self.view.scale > 7.0).unwrap_or(500.0);
        let color = |at: f32| match at {
            _ if at.abs() < 1e-3 => Color32::from_gray(75),
            _ if (at / 5.0 - (at / 5.0).round()).abs() < 1e-3 => Color32::from_gray(55),
            _ => Color32::from_gray(38),
        };
        let lines = |low: f32, high: f32| {
            ((low / step).ceil() as i32..=(high / step).floor() as i32)
                .map(move |i| i as f32 * step)
        };
        for x in lines(low.x, high.x) {
            self.painter.vline(
                self.view.to_screen(Vec2::new(x, 0.0)).x,
                self.view.rect.y_range(),
                (1.0, color(x)),
            );
        }
        for y in lines(low.y, high.y) {
            self.painter.hline(
                self.view.rect.x_range(),
                self.view.to_screen(Vec2::new(0.0, y)).y,
                (1.0, color(y)),
            );
        }
    }

    pub fn line(&self, points: impl IntoIterator<Item = Vec2>, stroke: impl Into<Stroke>) {
        let points = points.into_iter().map(|p| self.view.to_screen(p)).collect();
        self.painter.add(Shape::line(points, stroke.into()));
    }

    pub fn edge(&self, edge: &Edge, stroke: impl Into<Stroke>) {
        self.part(edge, [0.0, 1.0], stroke);
    }

    fn part(&self, edge: &Edge, [from, to]: [f32; 2], stroke: impl Into<Stroke>) {
        let count = ((edge.bend.abs() * (to - from) / STEP).ceil() as usize).max(1);
        let along = |i: usize| from + (to - from) * i as f32 / count as f32;
        self.line((0..=count).map(|i| edge.point(along(i))), stroke);
    }

    /// A line along one side of a wall.
    pub fn side(&self, edge: &Edge, part: [f32; 2], left: bool, width: f32, color: Color32) {
        let width = width.max(0.12 * self.view.scale);
        let out = (WALL_THICKNESS * 0.5) + width * 0.5 / self.view.scale;
        let out = if left { out } else { -out };
        let points = (0..=8).map(|i| part[0] + (part[1] - part[0]) * i as f32 / 8.0);
        let points = points.map(|along| edge.point(along) + edge.direction(along).perp() * out);
        self.line(points, (width, color));
    }

    /// On each segment, or if they are not known, about where they are.
    fn materials(&self, plan: &Floorplan, deck: usize, segments: Option<&[Segment]>) {
        let floor = &plan.decks[deck];
        if let Some(segments) = segments {
            for (segment, looks) in segments.iter().zip(looks(floor, segments)) {
                for (look, left) in looks.into_iter().zip([true, false]) {
                    if let Some(material) = look {
                        let color = material_color(material);
                        self.side(&edge_of(segment), [0.0, 1.0], left, 3.0, color);
                    }
                }
            }
        }
        for material in &floor.materials {
            let span = span_at(plan, deck, material.at);
            let color = material_color(material.material);
            let Some(span) = span.filter(|s| s.spot.distance < WALL_THICKNESS) else {
                let at = self.view.to_screen(material.at);
                self.painter.circle(at, 5.0, color, (2.0, Color32::from_rgb(255, 120, 90)));
                continue;
            };
            if segments.is_none() {
                let along = span.spot.along;
                let half = 0.75 / span.edge.length().max(geometry::SAME);
                let part = [(along - half).max(span.ends[0]), (along + half).min(span.ends[1])];
                let left = span.edge.direction(along).perp().dot(material.facing) > 0.0;
                self.side(&span.edge, part, left, 3.0, color);
            }
        }
    }

    pub fn fill(&self, polygon: &[Vec2], color: Color32) {
        let mut mesh = Mesh::default();
        for triangle in geometry::triangles(polygon) {
            let first = mesh.vertices.len() as u32;
            triangle.iter().for_each(|p| mesh.colored_vertex(self.view.to_screen(*p), color));
            mesh.add_triangle(first, first + 1, first + 2);
        }
        self.painter.add(mesh);
    }

    pub fn text(&self, at: Vec2, text: impl ToString, size: f32, color: Color32) {
        let at = self.view.to_screen(at);
        self.painter.text(at, Align2::CENTER_CENTER, text, FontId::proportional(size), color);
    }

    /// How long a wall is, next to its middle.
    pub fn length(&self, edge: &Edge) {
        if edge.chord() < geometry::SAME {
            return;
        }
        // Always above it, or to the left of those that go straight up.
        let out = edge.direction(0.5).perp();
        let out = if out.y > 1e-3 || (out.y > -1e-3 && out.x < 0.0) { out } else { -out };
        let at = self.view.to_screen(edge.point(0.5)) + vec2(out.x * 32.0, -out.y * 16.0);
        let (text, font) = (format!("{:.2} m", edge.length()), FontId::proportional(14.0));
        let galley = self.painter.layout_no_wrap(text, font, Color32::WHITE);
        let rect = Align2::CENTER_CENTER.anchor_size(at, galley.size());
        self.painter.rect_filled(rect.expand(3.0), 3.0, Color32::from_black_alpha(190));
        self.painter.galley(rect.min, galley, Color32::WHITE);
    }

    pub fn shape(&self, corners: &[Vec2], fill: Color32, stroke: impl Into<Stroke>) {
        let points = corners.iter().map(|p| self.view.to_screen(*p)).collect();
        self.painter.add(Shape::convex_polygon(points, fill, stroke.into()));
    }

    /// The corners of an outline as squares, and handles to bend its edges as circles.
    pub fn handles(&self, plan: &Floorplan, id: OutlineId, selection: Selection) {
        let Some(outline) = outline(plan, id) else { return };
        for (index, corner) in outline.iter().enumerate() {
            let id = CornerId { outline: id, index };
            let color = |is: Selection| if is == selection { SELECTED } else { Color32::WHITE };
            let middle = self.view.to_screen(geometry::edge(outline, index).point(0.5));
            let stroke = (1.5, color(Selection::Edge(id)));
            self.painter.circle(middle, 4.0, Color32::from_gray(30), stroke);
            let square = Rect::from_center_size(self.view.to_screen(corner.at), vec2(9.0, 9.0));
            self.painter.rect(
                square,
                0.0,
                color(Selection::Corner(id)),
                (1.0, Color32::BLACK),
                StrokeKind::Outside,
            );
        }
    }

    /// Only the walls of another deck, to line things up with.
    pub fn faint(&self, plan: &Floorplan, deck: usize, color: Color32) {
        for (_, edge) in edges(plan, deck).filter(|(id, _)| id.outline != OutlineId::Hull) {
            self.edge(&edge, (1.5, color));
        }
    }

    /// While `painting`, floors have the colours of their materials instead of those of the rooms.
    pub fn deck(
        &self,
        plan: &Floorplan,
        deck: usize,
        selection: Option<Selection>,
        segments: Option<&[Segment]>,
        painting: bool,
    ) {
        let Some(floor) = plan.decks.get(deck) else { return };
        let is = |selected: Selection| selection == Some(selected);
        let chosen = |selected, color| if is(selected) { SELECTED } else { color };
        for (room, r) in floor.rooms.iter().enumerate() {
            let polygon = geometry::polygon(&r.outline, STEP);
            let on = selection.and_then(Selection::outline) == Some(OutlineId::Room { deck, room });
            let likely = r.can_be.iter().max_by(|a, b| a.weight.total_cmp(&b.weight));
            let color = match r.floor.filter(|_| painting) {
                Some(material) => material_color(material),
                None if painting => Color32::from_gray(60),
                None => room_color(likely.map_or(RoomKind::Corridor, |c| c.kind)),
            };
            self.fill(&polygon, color.gamma_multiply(if on { 0.75 } else { 0.45 }));
        }
        // Nobody drew those, so they are fainter.
        let corridors = plan.corridors(deck);
        for outline in &corridors {
            let corridor = room_color(RoomKind::Corridor);
            let color = if painting { Color32::from_gray(60) } else { corridor };
            self.fill(outline, color.gamma_multiply(0.3));
        }
        for s in plan.stairs.iter().filter(|s| s.upper_deck == deck || s.upper_deck + 1 == deck) {
            self.stairs(s, s.upper_deck == deck);
        }
        for (index, shape) in plan.outer_shapes().iter().enumerate() {
            if shape.decks.contains(&deck) {
                let color = chosen(Selection::Object(ObjectId::Outer(index)), OUTER);
                self.outer_way(shape, deck, color);
            }
        }
        // Walls are as thick as in the game.
        let thick = |least: f32| (WALL_THICKNESS * self.view.scale).max(least);
        for (id, edge) in edges(plan, deck).collect::<Vec<_>>().into_iter().rev() {
            let hull = id.outline == OutlineId::Hull;
            self.edge(&edge, (thick(2.0), if hull { HULL } else { WALL }));
        }
        self.materials(plan, deck, segments);
        // Displays are on the floor, below everything else.
        let fittings = |is_display: bool| {
            let all = floor.fittings.iter().enumerate();
            let some = all.filter(move |(_, f)| matches!(f, Fitting::Display(_)) == is_display);
            some.map(move |(index, _)| ObjectId::Fitting { deck, index })
        };
        let objects = fittings(true)
            .chain((0..floor.walls.len()).map(|index| ObjectId::Wall { deck, index }))
            .chain((0..floor.openings.len()).map(|index| ObjectId::Opening { deck, index }))
            .chain((0..floor.props.len()).map(|index| ObjectId::Prop { deck, index }))
            .chain((0..floor.mounts.len()).map(|index| ObjectId::Mount { deck, index }))
            .chain(fittings(false));
        for id in objects {
            self.object(plan, deck, id, is(Selection::Object(id)));
        }
        // With space for the names below stations.
        let furniture = floor.props.iter().map(|prop| (prop.shape, 0.0));
        let fittings = floor.fittings.iter().map(|fitting| {
            (fitting.shape(), if matches!(fitting, Fitting::Station(_)) { 0.5 } else { 0.0 })
        });
        let taken: Vec<sim::Rect> = furniture
            .chain(fittings)
            .filter_map(|(shape, below)| {
                let sim::Rect { min, max } = geometry::bounds(shape.corners())?;
                Some(sim::Rect { min: min - Vec2::Y * below, max })
            })
            .collect();
        for room in &floor.rooms {
            let sum: f32 = room.can_be.iter().map(|c| c.weight).sum();
            let name = |c: &Choice| format!("{:?} {:.0}%", c.kind, c.weight / sum * 100.0);
            let text = match &room.can_be[..] {
                [] => "Corridor".into(),
                [only] => format!("{:?}", only.kind),
                several => several.iter().map(name).collect::<Vec<_>>().join("\n"),
            };
            let text = if room.handmade { format!("{text}\nhandmade") } else { text };
            let text = match room.floor.filter(|_| painting) {
                Some(material) => format!("{text}\n{material:?}"),
                None => text,
            };
            let lines = text.lines().count() as f32;
            let half = glam::vec2(35.0, 8.0 * lines) / self.view.scale;
            let at = geometry::free_spot(&geometry::polygon(&room.outline, STEP), &taken, half);
            self.text(at, text, 12.0, Color32::from_gray(230));
        }
        for outline in &corridors {
            let at = geometry::label_spot(outline);
            self.text(at, "Corridor", 12.0, Color32::from_gray(150));
        }
        if let Some(Selection::Object(ObjectId::Stairs(index))) = selection
            && let Some(s) = plan.stairs.get(index)
        {
            self.shape(&s.rect.corners(), Color32::TRANSPARENT, (2.0, SELECTED));
        }
        if let Some((id, selection)) = selection.and_then(|s| Some((s.outline()?, s))) {
            let outline = outlines(plan, deck).find(|(other, _)| *other == id);
            // With a single wall selected, the others only show which room it belongs to.
            let wall = match selection {
                Selection::Edge(id) => edge(plan, id),
                _ => None,
            };
            let color = if wall.is_some() { Color32::from_gray(90) } else { SELECTED };
            for edge in outline.iter().flat_map(|(_, o)| geometry::edges(o)) {
                self.edge(&edge, (1.5, color));
            }
            if let Some(wall) = wall {
                // What is in it has to stay visible.
                self.edge(&wall, (thick(6.0) * 0.5, SELECTED));
            }
            self.handles(plan, id, selection);
        }
    }

    /// A single thing that stands or hangs somewhere, as it looks from this deck.
    pub fn object(&self, plan: &Floorplan, deck: usize, id: ObjectId, selected: bool) {
        let chosen = |color| if selected { SELECTED } else { color };
        let thick = |least: f32| (WALL_THICKNESS * self.view.scale).max(least);
        match id {
            ObjectId::Wall { deck, index } => {
                let wall = plan.decks[deck].walls[index];
                let color = wall.kind.map_or(NO_WALL, wall_color);
                let span = span_at(plan, deck, wall.at);
                if let Some(span) = span.filter(|s| s.spot.distance < WALL_THICKNESS) {
                    self.part(&span.edge, span.ends, (thick(3.0), color));
                    if wall.kind.is_none() {
                        let length = span.edge.length() * (span.ends[1] - span.ends[0]);
                        let dashes = (length / 0.5).ceil().max(1.0);
                        for dash in 0..dashes as u32 {
                            let at = |part: f32| {
                                let along = (dash as f32 + part) / dashes;
                                span.ends[0] + (span.ends[1] - span.ends[0]) * along
                            };
                            self.part(&span.edge, [at(0.2), at(0.8)], (1.5, WALL));
                        }
                    }
                }
                let at = self.view.to_screen(wall.at);
                self.painter.circle(at, 5.0, color, (2.0, chosen(Color32::BLACK)));
            }
            ObjectId::Opening { deck, index } => {
                self.opening(plan, deck, &plan.decks[deck].openings[index], selected);
            }
            ObjectId::Prop { deck, index } => {
                let prop = &plan.decks[deck].props[index];
                let color = chosen(Color32::from_gray(210));
                let letter = match prop.kind {
                    PropKind::Crate => "C",
                    PropKind::Bunk => "B",
                    PropKind::Locker => "L",
                };
                self.shape(&prop.shape.corners(), Color32::from_gray(80), (1.5, color));
                self.text(prop.shape.middle, letter, 12.0, color);
            }
            ObjectId::Fitting { deck, index } => {
                self.fitting(&plan.decks[deck].fittings[index], selected);
            }
            ObjectId::Mount { deck, index } => {
                let mount = plan.decks[deck].mounts[index];
                self.mount(plan, mount.kind, mount.at, chosen(MOUNT));
            }
            ObjectId::Stairs(index) => {
                let stairs = &plan.stairs[index];
                self.stairs(stairs, stairs.upper_deck == deck);
            }
            ObjectId::Outer(index) => {
                if let Some(shape) = plan.outer_shapes().get(index) {
                    self.outer_way(shape, deck, chosen(OUTER));
                }
            }
            ObjectId::RoofItem(_) | ObjectId::Material { .. } => {}
        }
    }

    fn opening(&self, plan: &Floorplan, deck: usize, opening: &Opening, selected: bool) {
        let thick = (WALL_THICKNESS * self.view.scale).max(3.0);
        let span = span_at(plan, deck, opening.at);
        let Some(Span { edge, ends, spot }) = span.filter(|s| s.spot.distance < WALL_THICKNESS)
        else {
            let at = self.view.to_screen(opening.at);
            self.painter.circle_filled(at, 6.0, opening_color(opening.kind));
            return;
        };
        let width = opening_width(plan, deck, opening);
        let half = width * 0.5 / edge.length().max(geometry::SAME);
        let mut part = [(spot.along - half).max(0.0), (spot.along + half).min(1.0)];
        if edge.is_straight() && half * 2.0 < ends[1] - ends[0] + 1e-3 {
            // The game moves them away from the ends of their wall.
            let room = (ends[1] - ends[0]) * 0.5;
            let half = half.min(room);
            let middle = spot.along.clamp(ends[0] + half, (ends[1] - half).max(ends[0] + half));
            part = [middle - half, middle + half];
        }
        if selected {
            self.part(&edge, part, (thick + 6.0, SELECTED));
        }
        self.part(&edge, part, (thick, opening_color(opening.kind)));
        if let OpeningKind::Screen { camera, facing } = opening.kind {
            self.screen(&edge, part, spot.at, facing);
            self.text(spot.at + facing * 0.9, format!("C{camera}"), 11.0, SCREEN);
        }
    }

    fn fitting(&self, fitting: &Fitting, selected: bool) {
        let chosen = |color| if selected { SELECTED } else { color };
        let (shape, mut name) = (fitting.shape(), fitting_name(fitting).to_string());
        if let Some(number) = fitting.clone().turret() {
            name = format!("{name} T{number}");
        }
        let (fill, line) = match fitting {
            Fitting::Station(_) => {
                let at = self.view.to_screen(shape.middle);
                let radius = shape.half.x * self.view.scale;
                let yellow = Color32::from_rgb(255, 225, 90);
                self.painter.circle(at, radius, yellow.gamma_multiply(0.35), (2.0, chosen(yellow)));
                return self.text(shape.middle - Vec2::Y * 0.65, name, 11.0, chosen(yellow));
            }
            Fitting::Display(_) => (Color32::from_rgb(20, 55, 45), Color32::from_rgb(90, 220, 130)),
            Fitting::Machine(_) => (MOUNT.gamma_multiply(0.4), MOUNT),
        };
        self.shape(&shape.corners(), fill, (1.5, chosen(line)));
        self.text(shape.middle, name, 11.0, chosen(Color32::WHITE));
    }

    /// Outside of the hull, facing away from it.
    fn mount(&self, plan: &Floorplan, kind: MachineKind, at: Vec2, color: Color32) {
        let on = geometry::edges(&plan.outline).map(|edge| (edge, edge.closest(at)));
        let on = on.min_by(|(_, a), (_, b)| a.distance.total_cmp(&b.distance));
        let out = on.map_or(Vec2::Y, |(edge, spot)| -edge.direction(spot.along).perp());
        let at = on.map_or(at, |(_, spot)| spot.at);
        let (side, tip) = (out.perp() * 0.5, at + out * 1.2);
        let fill = color.gamma_multiply(0.4);
        let label = match kind {
            MachineKind::Engine => {
                // Wider at the end, like a nozzle.
                self.shape(
                    &[at - side, tip - side * 1.6, tip + side * 1.6, at + side],
                    fill,
                    (1.5, color),
                );
                "E".into()
            }
            MachineKind::Thruster => {
                let (side, tip) = (side * 0.7, at + out * 0.6);
                self.shape(
                    &[at - side, tip - side * 1.4, tip + side * 1.4, at + side],
                    fill,
                    (1.5, color),
                );
                "H".into()
            }
            MachineKind::Camera(number) => {
                self.shape(&[at - side, tip, at + side], fill, (1.5, color));
                format!("C{number}")
            }
            MachineKind::Turret(number) => {
                self.shape(&[at - side, tip - side, tip + side, at + side], fill, (1.5, color));
                self.line([tip, tip + out * 0.8], (3.0, color));
                format!("T{number}")
            }
            other => format!("{other:?}"),
        };
        self.text(at + out * 0.6, label, 12.0, Color32::WHITE);
    }

    /// The side that the picture of a screen is on: a line in front of the wall, and an arrow.
    pub fn screen(&self, edge: &Edge, part: [f32; 2], at: Vec2, facing: Vec2) {
        let left = edge.direction(0.5).perp().dot(facing) > 0.0;
        let side = |along: f32| edge.direction(along).perp() * if left { 0.25 } else { -0.25 };
        let points = (0..=8).map(|i| part[0] + (part[1] - part[0]) * i as f32 / 8.0);
        self.line(points.map(|along| edge.point(along) + side(along)), (2.0, SCREEN));
        let (tip, across) = (at + facing * 0.6, facing.perp() * 0.2);
        self.shape(
            &[at + facing * 0.25 - across, tip, at + facing * 0.25 + across],
            SCREEN,
            Stroke::NONE,
        );
    }

    /// Lines from the selected screen to its camera, or from the selected camera to its screens. They
    /// can be on other decks. While choosing one, all cameras are there.
    pub fn bindings(
        &self,
        plan: &Floorplan,
        deck: usize,
        selection: Option<Selection>,
        choosing: bool,
    ) {
        let Some(Selection::Object(id)) = selection else { return };
        let elsewhere = |id| Selection::Object(id).deck().filter(|d| *d != deck);
        let ghost = |id: ObjectId, number: u8| {
            let Some(at) = object_place(plan, id) else { return };
            if let Some(other) = elsewhere(id) {
                let color = MOUNT.gamma_multiply(0.6);
                self.mount(plan, MachineKind::Camera(number), at, color);
                let text = format!("C{number} on deck {other}");
                self.text(at + Vec2::new(0.0, -0.5), text, 11.0, Color32::WHITE);
            }
        };
        if choosing {
            for (camera, number) in cameras(plan) {
                ghost(camera, number);
                if let Some(at) = object_place(plan, camera) {
                    let radius = 0.9 * self.view.scale;
                    self.painter.circle_stroke(self.view.to_screen(at), radius, (2.0, SELECTED));
                }
            }
        }
        let line = |a: ObjectId, b: ObjectId| {
            if let (Some(a), Some(b)) = (object_place(plan, a), object_place(plan, b)) {
                self.line([a, b], (2.0, SELECTED));
            }
        };
        if let Some(number) = camera_of(plan, id) {
            for (camera, _) in cameras(plan).filter(|(_, n)| *n == number) {
                line(id, camera);
                ghost(camera, number);
            }
        } else if let Some((_, number)) = cameras(plan).find(|(camera, _)| *camera == id) {
            for screen in screens_of(plan, number) {
                line(screen, id);
                if let (Some(other), Some(at)) = (elsewhere(screen), object_place(plan, screen)) {
                    self.painter.circle_filled(self.view.to_screen(at), 5.0, SCREEN);
                    let text = format!("Screen on deck {other}");
                    self.text(at + Vec2::new(0.0, -0.5), text, 11.0, SCREEN);
                }
            }
        }
    }

    /// The arrow in it points down. The other one is where people get on from this deck.
    /// Rungs or stairs on the hull. The arrow points up.
    pub fn outer_way(&self, shape: &OuterShape, deck: usize, color: Color32) {
        // Those from the deck below only arrive here.
        let color = if shape.decks[0] == deck { color } else { color.gamma_multiply(0.5) };
        let slat = shape.slat();
        self.shape(&slat.corners(), Color32::from_black_alpha(90), (1.5, color));
        let to = if shape.decks[0] == 0 { "roof".into() } else { format!("{}", shape.decks[1]) };
        let middle = slat.middle;
        if shape.kind == OuterKind::Stairs {
            let end = middle + shape.up * slat.half.x * 0.85;
            self.line([middle - shape.up * slat.half.x * 0.85, end], (2.0, color));
            let barb = |side: f32| end - shape.up * 0.35 + shape.out * side;
            self.line([barb(0.3), end, barb(-0.3)], (2.0, color));
        } else {
            for along in [-0.6, 0.0, 0.6] {
                let at = middle + shape.up * slat.half.x * along;
                self.line([at - shape.out * 0.15, at + shape.out * 0.15], (2.0, color));
            }
        }
        if shape.decks[0] == deck {
            let at = middle + shape.out * (slat.half.y + 0.6);
            self.text(at, format!("to {to}"), 11.0, color);
        }
    }

    pub fn stairs(&self, stairs: &Stairs, down_from_here: bool) {
        let color = Color32::from_gray(if down_from_here { 235 } else { 150 });
        self.shape(&stairs.rect.corners(), Color32::from_black_alpha(90), (1.5, color));
        let (middle, down) = (stairs.rect.center(), stairs.down);
        let half = (stairs.rect.size() * 0.5).dot(down.abs());
        let side = down.perp() * (stairs.rect.size() * 0.5).dot(down.perp().abs());
        match stairs.kind {
            StairsKind::Stairs => {
                for i in 1..8 {
                    let at = middle + down * half * (i as f32 / 4.0 - 1.0);
                    self.line([at - side, at + side], (1.0, color.gamma_multiply(0.5)));
                }
                let (start, end) = (middle - down * half * 0.7, middle + down * half * 0.7);
                self.line([start, end], (2.0, color));
                let barb = |to: f32| end - down * 0.4 + down.perp() * to;
                self.line([barb(0.3), end, barb(-0.3)], (2.0, color));
            }
            StairsKind::Ladder => {
                for to in [-0.6, 0.6] {
                    let rail = middle + side * to;
                    self.line([rail - down * half, rail + down * half], (2.5, color));
                }
                for i in [-0.6, 0.0, 0.6] {
                    let rung = middle + down * half * i;
                    self.line([rung - side * 0.6, rung + side * 0.6], (2.0, color));
                }
            }
        }
        // Above at the end away from `down`, and below at the other.
        let (into, text) = if down_from_here { (down, "down") } else { (-down, "up") };
        let edge = middle - into * half;
        let (tip, across) = (edge - into * 0.05, into.perp() * 0.25);
        self.shape(&[tip - into * 0.4 - across, tip, tip - into * 0.4 + across], WAY, Stroke::NONE);
        self.text(edge - into * 0.75, text, 11.0, WAY);
    }

    /// How long something is, in a corner of the canvas.
    pub fn ruler(&self) {
        let metres = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0]
            .into_iter()
            .find(|m| m * self.view.scale > 50.0);
        let metres = metres.unwrap_or(20.0);
        let start = self.view.rect.left_bottom() + vec2(12.0, -12.0);
        let end = pos2(start.x + metres * self.view.scale, start.y);
        self.painter.line_segment([start, end], (2.0, Color32::WHITE));
        let font = FontId::proportional(12.0);
        self.painter.text(
            start - vec2(0.0, 4.0),
            Align2::LEFT_BOTTOM,
            format!("{metres} m"),
            font,
            Color32::WHITE,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bow_is_up_and_zooming_stays_in_place() {
        let mut view = View {
            rect: Rect::from_min_size(pos2(100.0, 50.0), vec2(800.0, 600.0)),
            ..Default::default()
        };
        view.fit(&crate::document::new_plan());
        let bow = view.to_screen(Vec2::new(0.0, 12.0));
        assert!(bow.y < view.to_screen(Vec2::ZERO).y && view.rect.contains(bow));
        let cursor = pos2(300.0, 200.0);
        let before = view.to_plan(cursor);
        view.zoom(1.7, cursor);
        assert!(view.to_plan(cursor).distance(before) < 1e-3);
        assert!(view.to_screen(before).distance(cursor) < 0.01);
    }
}
