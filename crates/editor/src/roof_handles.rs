//! Changing the roof in the picture of the game: arrows for heights and edges, and parts and items that can be
//! pushed around on it.

use eframe::egui::{Color32, PointerButton, Pos2, Rect, Response, Ui, pos2, vec2};
use glam::{Vec2, Vec3};
use render::scene::Camera;
use sim::{DECK_HEIGHT, Floorplan, Frame, Layout, Roof, RoofEdge, RoofShape};

use crate::{
    app::Editor,
    canvas::{Drag, REACH, Tool},
    document::{ObjectId, OutlineId, Selection, tidy},
    geometry,
    roof::set_edge,
    roof_plan as plan,
    view::SELECTED,
};

/// How the ship is seen, to go from the screen to places on the ship and back.
pub struct Lens {
    pub camera: Camera,
    pub rect: Rect,
    /// Of the ship.
    pub frame: Frame,
}

impl Lens {
    pub fn to_screen(&self, at: Vec3) -> Pos2 {
        let ndc = self.camera.view_proj.project_point3(self.frame.to_world(at));
        let size = self.rect.size() * 0.5;
        self.rect.center() + vec2(ndc.x * size.x, -ndc.y * size.y)
    }

    /// Where the camera is, and the direction from there to what is at a place on the screen.
    fn ray(&self, at: Pos2) -> (Vec3, Vec3) {
        let by = (at - self.rect.center()) / (self.rect.size() * 0.5);
        let eye = self.frame.to_local(self.camera.eye);
        let ahead = self.camera.eye + self.camera.ray(Vec2::new(by.x, -by.y));
        (eye, self.frame.to_local(ahead) - eye)
    }

    /// Where it meets a level plane.
    fn on_level(&self, at: Pos2, height: f32) -> Option<Vec2> {
        let (eye, ray) = self.ray(at);
        let far = (height - eye.z) / ray.z;
        (ray.z < -0.05).then(|| (eye + ray * far).truncate())
    }

    /// How far along a line from `from` the cursor is. None if one looks along that line.
    fn along(&self, at: Pos2, from: Vec3, dir: Vec3) -> Option<f32> {
        let (eye, ray) = self.ray(at);
        // Where the line and the ray are closest to each other.
        let (cos, to) = (dir.dot(ray), from - eye);
        let apart = 1.0 - cos * cos;
        (apart > 0.02).then(|| (cos * to.dot(ray) - to.dot(dir)) / apart)
    }

    /// The highest thing under the cursor: its part, if it isn't the roof itself, and where that is.
    fn touches(&self, shape: &RoofShape, at: Pos2) -> Option<(Option<usize>, Vec3)> {
        let (eye, ray) = self.ray(at);
        let hits = shape.faces().iter().filter_map(|face| {
            let toward = ray.dot(face.normal);
            if toward > -1e-4 {
                return None;
            }
            let far = (face.corners[0] - eye).dot(face.normal) / toward;
            let hit = eye + ray * far;
            let next = face.corners.iter().cycle().skip(1);
            let mut sides =
                face.corners.iter().zip(next).map(|(a, b)| (b - a).cross(hit - a).dot(face.normal));
            let first = sides.next()?;
            sides.all(|side| side * first >= -1e-4).then_some((far, face.part, hit))
        });
        hits.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, part, hit)| (part, hit))
    }
}

/// Something that the mouse can pull on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pull {
    /// Of a part.
    Height(usize),
    /// Of a part, or the whole roof.
    EdgeHeight(Option<usize>),
    EdgeWidth(Option<usize>),
    Part(usize),
    ItemHeight(usize),
    Item(usize),
}

#[derive(Clone, Copy, Debug)]
pub struct RoofPull {
    pub pull: Pull,
    /// Of the mouse.
    start: Pos2,
    /// Where it holds on, and which way that moves. Things that are pushed around have no direction.
    from: Vec3,
    dir: Vec3,
}

/// An arrow.
struct Handle {
    pull: Pull,
    at: Vec3,
    /// Making the value larger moves it this way.
    dir: Vec3,
}

/// The edge of an outline that faces the camera the most, and the one next to it: their middles and the
/// directions to the inside.
fn front(lens: &Lens, polygon: &[Vec2]) -> Option<[(Vec2, Vec2); 2]> {
    let to_camera = lens.frame.to_local(lens.camera.eye).truncate();
    let mut edges: Vec<(Vec2, Vec2)> = (0..polygon.len())
        .map(|i| (polygon[i], polygon[(i + 1) % polygon.len()]))
        // Those of curves are too short to pull on.
        .map(|(a, b)| (a.midpoint(b), (b - a).perp().normalize_or_zero()))
        .collect();
    let facing = |(middle, inside): &(Vec2, Vec2)| (to_camera - *middle).normalize().dot(*inside);
    edges.sort_by(|a, b| facing(a).total_cmp(&facing(b)));
    let first = *edges.first()?;
    // On another side if possible, so that the arrows don't cover each other.
    let other = edges.iter().find(|edge| edge.1.dot(first.1) < 0.8).copied();
    Some([first, other.unwrap_or(first)])
}

fn handles(
    lens: &Lens,
    plan: &Floorplan,
    shape: &RoofShape,
    selection: Option<Selection>,
) -> Vec<Handle> {
    let mut all = Vec::new();
    let mut add = |pull, at, dir| all.push(Handle { pull, at, dir });
    let part = match selection {
        Some(Selection::Object(ObjectId::RoofItem(index))) => {
            if let Some((foot, item)) = foot_of(plan, shape, index) {
                add(Pull::ItemHeight(index), foot + Vec3::Z * item.z, Vec3::Z);
            }
            return all;
        }
        Some(selection) => match selection.outline() {
            Some(OutlineId::RoofPart(part)) => Some(part),
            _ => return all,
        },
        None => None,
    };
    let (outline, edge, top) = match part {
        None => (&plan.outline, plan.roof.edge, DECK_HEIGHT + plan.roof.edge.size().x),
        Some(index) => {
            let Some(top) = top_of(shape, index) else { return all };
            let part = &plan.roof.parts[index];
            (&part.outline, part.edge, top)
        }
    };
    let polygon = geometry::polygon(outline, 0.1);
    if let Some(part) = part {
        let middle = polygon.iter().sum::<Vec2>() / polygon.len().max(1) as f32;
        add(Pull::Height(part), middle.extend(top), Vec3::Z);
    }
    let Some([(first, in_first), (second, in_second)]) = front(lens, &polygon) else { return all };
    if edge == RoofEdge::Flat {
        return all;
    }
    let size = edge.size();
    add(Pull::EdgeWidth(part), (first + in_first * size.y).extend(top), in_first.extend(0.0));
    // The rim of parts goes down, as their height stays the same. That of the hull can't.
    let (at, dir) = match part {
        Some(_) => (second.extend(top - size.x), Vec3::NEG_Z),
        None => ((second + in_second * size.y).extend(top), Vec3::Z),
    };
    add(Pull::EdgeHeight(part), at, dir);
    all
}

/// In the space of the ship.
fn top_of(shape: &RoofShape, part: usize) -> Option<f32> {
    let faces = shape.faces().iter().filter(|face| face.part == Some(part));
    faces.flat_map(|face| &face.corners).map(|at| at.z).reduce(f32::max)
}

/// Where an item stands, and its size.
fn foot_of(plan: &Floorplan, shape: &RoofShape, item: usize) -> Option<(Vec3, Vec3)> {
    let item = plan.roof.items.get(item)?;
    Some((item.at.extend(shape.at(item.at)?.0), item.size))
}

fn from_line(at: Pos2, [a, b]: [Pos2; 2]) -> f32 {
    let along = (b - a) * ((at - a).dot(b - a) / (b - a).length_sq().max(1e-3)).clamp(0.0, 1.0);
    at.distance(a + along)
}

/// The ship with the roof of the plan, which can have changed since it was built. None if that doesn't fit.
pub fn with_roof(ship: &Layout, plan: &Floorplan) -> Option<Layout> {
    plan.fits_roof(ship).then(|| Layout { roof: Some(plan.roof.clone()), ..ship.clone() })
}

impl Editor {
    /// Shows the closed ship. Returns whether that was possible.
    pub fn roof_in_game(&mut self, ui: &Ui, response: &Response) -> bool {
        let ship = self.evaluation.ship().and_then(|ship| with_roof(ship, &self.document.plan));
        let Some(ship) = ship else { return false };
        let lens = self.ship_view.lens(&ship, response.rect);
        let shape = self.document.plan.roof_shape();
        self.pull_roof(ui, response, &lens, &shape);
        let ship = with_roof(&ship, &self.document.plan).unwrap_or(ship);
        let held = matches!(self.drag, Some(Drag::Pull(_)));
        self.ship_view.show(ui, response, &ship, 0, held);

        // It may have moved.
        let lens = self.ship_view.lens(&ship, response.rect);
        if self.document.plan.roof_problems().is_empty() {
            let shape = self.document.plan.roof_shape();
            self.show_handles(ui, response, &lens, &shape);
        }
        true
    }

    /// The arrows that are there now, with their places and directions.
    #[cfg(test)]
    pub fn roof_handles(&mut self) -> Vec<(Pull, Vec3, Vec3)> {
        let ship = self.evaluation.ship().expect("a ship");
        let lens = self.ship_view.lens(ship, self.view.rect);
        let plan = &self.document.plan;
        let handles = handles(&lens, plan, &plan.roof_shape(), self.selection);
        handles.into_iter().map(|handle| (handle.pull, handle.at, handle.dir)).collect()
    }

    fn show_handles(&self, ui: &Ui, response: &Response, lens: &Lens, shape: &RoofShape) {
        let painter = ui.painter_at(response.rect);
        let plan = &self.document.plan;
        let selected = self.selection.and_then(Selection::outline);
        if let Some(OutlineId::RoofPart(part)) = selected {
            let faces = shape.faces().iter().filter(|face| face.part == Some(part) && !face.side);
            for face in faces {
                let corners = face.corners.iter().map(|at| lens.to_screen(*at)).collect();
                let faint = Color32::from_rgba_unmultiplied(255, 210, 70, 14);
                painter.add(eframe::egui::Shape::convex_polygon(corners, faint, (1.0, SELECTED)));
            }
        }
        let hover = response.hover_pos();
        let held = if let Some(Drag::Pull(pull)) = &self.drag { Some(pull.pull) } else { None };
        for handle in handles(lens, plan, shape, self.selection) {
            let near = |p: Pos2| p.distance(lens.to_screen(handle.at)) < REACH;
            let on = held == Some(handle.pull) || (held.is_none() && hover.is_some_and(near));
            let color = if on { Color32::WHITE } else { SELECTED };
            let ends = [-0.5, 0.5].map(|by| lens.to_screen(handle.at + handle.dir * by));
            let way = (ends[1] - ends[0]).normalized() * 22.0;
            let middle = lens.to_screen(handle.at);
            for way in [way, -way] {
                painter.arrow(middle, way, (2.5, color));
            }
            painter.circle(middle, 5.0, Color32::from_gray(30), (2.0, color));
            if on {
                let size = |part: Option<usize>| match part {
                    Some(part) => plan.roof.parts[part].edge.size(),
                    None => plan.roof.edge.size(),
                };
                let text = match handle.pull {
                    Pull::Height(part) => format!("Height {:.1} m", plan.roof.parts[part].height),
                    Pull::EdgeHeight(part) => format!("Edge height {:.1} m", size(part).x),
                    Pull::EdgeWidth(part) => format!("Edge width {:.1} m", size(part).y),
                    Pull::ItemHeight(item) => {
                        format!("Height {:.1} m", plan.roof.items[item].size.z)
                    }
                    Pull::Part(_) | Pull::Item(_) => continue,
                };
                let font = eframe::egui::FontId::proportional(14.0);
                let align = eframe::egui::Align2::LEFT_CENTER;
                let at = middle + vec2(14.0, -14.0);
                painter.text(at + vec2(1.0, 1.0), align, &text, font.clone(), Color32::BLACK);
                painter.text(at, align, &text, font, Color32::WHITE);
            }
        }
    }

    /// What is under the cursor, without the arrows.
    fn touched(&self, lens: &Lens, shape: &RoofShape, at: Pos2) -> Option<Selection> {
        let plan = &self.document.plan;
        let item = (0..plan.roof.items.len()).rev().find(|item| {
            let Some((foot, size)) = foot_of(plan, shape, *item) else { return false };
            let ends = [foot, foot + Vec3::Z * size.z].map(|at| lens.to_screen(at));
            // As thick as it looks.
            let metre = lens.to_screen(foot + Vec3::Z).distance(lens.to_screen(foot));
            from_line(at, ends) < REACH.max(size.x.min(size.y) * 0.5 * metre)
        });
        if let Some(item) = item {
            return Some(Selection::Object(ObjectId::RoofItem(item)));
        }
        let (part, _) = lens.touches(shape, at)?;
        part.map(|part| Selection::Outline(OutlineId::RoofPart(part)))
    }

    fn pull_roof(&mut self, ui: &Ui, response: &Response, lens: &Lens, shape: &RoofShape) {
        let left = PointerButton::Primary;
        let free = ui.input(|i| i.modifiers.command);
        let pressed = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos2(0.0, 0.0));
        if response.drag_started_by(left) {
            self.document.settle();
            self.drag = Some(self.start_pull(lens, shape, pressed).map_or(Drag::View, Drag::Pull));
        }
        if response.clicked_by(left) {
            let at = response.interact_pointer_pos().unwrap_or(pressed);
            if let Tool::RoofItem(kind) = self.tool {
                if let Some((_, at)) = lens.touches(shape, at) {
                    self.add_item(kind, self.to_grid(at.truncate(), free));
                }
            } else {
                self.selection = self.touched(lens, shape, at);
            }
        }
        if let (Some(Drag::Pull(pull)), Some(at)) = (&self.drag, response.interact_pointer_pos()) {
            let pull = *pull;
            self.pull(lens, &pull, at, free);
        }
        if response.drag_stopped() {
            self.drag = None;
        }
    }

    fn start_pull(&self, lens: &Lens, shape: &RoofShape, start: Pos2) -> Option<RoofPull> {
        let plan = &self.document.plan;
        let handles = handles(lens, plan, shape, self.selection);
        let away = |handle: &Handle| lens.to_screen(handle.at).distance(start);
        let nearest = handles.iter().min_by(|a, b| away(a).total_cmp(&away(b)));
        if let Some(handle) = nearest.filter(|handle| away(handle) < REACH * 1.5) {
            let Handle { pull, at, dir } = *handle;
            return Some(RoofPull { pull, start, from: at, dir });
        }
        // As from above, others are only selected with a click, and the view moves.
        let touched = self.touched(lens, shape, start)?;
        let mine = match (self.selection?, touched) {
            (Selection::Object(a), Selection::Object(b)) => a == b,
            (a, b) => a.outline() == b.outline(),
        };
        let pull = match touched {
            _ if !mine => return None,
            Selection::Object(ObjectId::RoofItem(item)) => Pull::Item(item),
            Selection::Outline(OutlineId::RoofPart(part)) => Pull::Part(part),
            _ => return None,
        };
        let from = match pull {
            Pull::Item(item) => foot_of(plan, shape, item)?.0,
            _ => lens.touches(shape, start)?.1,
        };
        Some(RoofPull { pull, start, from, dir: Vec3::ZERO })
    }

    /// Everything is worked out from how it was at the start.
    fn pull(&mut self, lens: &Lens, pull: &RoofPull, cursor: Pos2, free: bool) {
        let both = self.options.both_sides;
        self.document.plan = self.document.settled().clone();
        let RoofPull { pull, start, from, dir } = *pull;
        if let Pull::Part(_) | Pull::Item(_) = pull {
            let places = [start, cursor].map(|at| lens.on_level(at, from.z));
            let [Some(before), Some(now)] = places else { return };
            let by = now - before;
            match pull {
                Pull::Part(part) => {
                    let corner = self.document.plan.roof.parts[part].outline[0].at;
                    let by = self.to_grid(corner + by, free) - corner;
                    plan::move_part(&mut self.document.plan, part, by, both);
                }
                Pull::Item(item) => {
                    let to = tidy(self.to_grid(from.truncate() + by, free));
                    let plan = &mut self.document.plan;
                    plan::change_item(plan, item, both, |item| item.at = to);
                }
                _ => {}
            }
            return;
        }
        let along = |at| lens.along(at, from, dir);
        let Some(by) = along(cursor).zip(along(start)).map(|(now, before)| now - before) else {
            return;
        };
        let plan = &mut self.document.plan;
        let change = |value: f32, low: f32, high: f32| {
            let step = if free { 0.01 } else { 0.1 };
            // Divided, as 0.1 can't be written exactly.
            (((value + by) / step).round() / (1.0 / step).round()).clamp(low, high.max(low))
        };
        let change_edge = |edge: &mut RoofEdge, highest: f32| {
            let size = edge.size();
            match pull {
                Pull::EdgeHeight(_) => set_edge(edge, change(size.x, 0.0, highest), size.y),
                _ => set_edge(edge, size.x, change(size.y, 0.1, Roof::WIDEST * 0.5)),
            }
        };
        match pull {
            Pull::Height(part) => plan::change_part(plan, part, both, |part, _| {
                part.height = change(part.height, Roof::LOWEST_PART, Roof::HIGHEST);
                let size = part.edge.size();
                set_edge(&mut part.edge, size.x.min(part.height), size.y);
            }),
            Pull::EdgeHeight(Some(part)) | Pull::EdgeWidth(Some(part)) => {
                plan::change_part(plan, part, both, |part, _| {
                    change_edge(&mut part.edge, part.height);
                });
            }
            Pull::EdgeHeight(None) | Pull::EdgeWidth(None) => {
                change_edge(&mut plan.roof.edge, Roof::HIGHEST);
            }
            Pull::ItemHeight(item) => plan::change_item(plan, item, both, |item| {
                item.size.z = change(item.size.z, 0.1, Roof::HIGHEST_ITEM);
            }),
            Pull::Part(_) | Pull::Item(_) => {}
        }
        // The arrow stops there, instead of a roof that the game can't build.
        if !self.document.plan.roof_problems().is_empty()
            && self.document.settled().roof_problems().is_empty()
        {
            self.document.plan = self.document.settled().clone();
        }
    }
}
