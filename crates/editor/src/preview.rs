//! Shows the ship that the game would build from the floorplan with one seed.

use eframe::egui::Color32;
use sim::{BlockKind, Floorplan, Layout, LightKind, WALL_THICKNESS};

use crate::{
    geometry,
    materials::edge_of,
    view::{Brush, material_color, room_color, wall_color},
};

pub struct Preview {
    pub seed: u64,
    /// The last one that was built, and what it was built from.
    built: Option<(Floorplan, u64, Result<Layout, String>)>,
}

impl Default for Preview {
    fn default() -> Self {
        // Like the game without `--ship-seed`.
        Self { seed: 1, built: None }
    }
}

impl Preview {
    /// Only builds again after something changed, because that takes a moment.
    pub fn layout(&mut self, plan: &Floorplan) -> &Result<Layout, String> {
        let current = |(p, seed, _): &(Floorplan, u64, _)| p == plan && *seed == self.seed;
        if !self.built.as_ref().is_some_and(current) {
            self.built = Some((plan.clone(), self.seed, plan.build(self.seed)));
        }
        &self.built.as_ref().expect("it was just made").2
    }
}

pub fn draw(brush: &Brush, layout: &Layout, deck: usize) {
    let outline = layout.outline.iter().copied();
    brush.line(outline.chain(layout.outline.first().copied()), (1.0, Color32::from_gray(120)));
    let Some(floor) = layout.decks.get(deck) else { return };
    for room in &floor.rooms {
        let color = room.floor.map_or(room_color(Some(room.kind)), material_color);
        brush.fill(&room.outline, color.gamma_multiply(0.45));
    }
    for display in &floor.displays {
        brush.shape(
            &display.rect.corners(),
            Color32::from_rgb(30, 60, 70),
            (1.0, Color32::LIGHT_BLUE),
        );
    }
    for s in layout.stairs.iter().filter(|s| s.upper_deck == deck || s.upper_deck + 1 == deck) {
        brush.stairs(s, s.upper_deck == deck);
    }
    for segment in &floor.segments {
        let color = match segment.kind {
            BlockKind::Window => Color32::from_rgb(110, 200, 255),
            BlockKind::Screen => Color32::from_rgb(110, 230, 190),
            BlockKind::Cover => Color32::from_gray(110),
            _ => wall_color(segment.wall),
        };
        let edge = edge_of(segment);
        brush.edge(&edge, (WALL_THICKNESS * brush.view.scale, color));
        for (material, left) in segment.materials.into_iter().zip([true, false]) {
            let material = material.filter(|_| segment.kind == BlockKind::Wall);
            if let Some(material) = material {
                brush.side(&edge, [0.0, 1.0], left, 3.0, material_color(material));
            }
        }
    }
    for screen in &floor.screens {
        let segments = &floor.segments[screen.segments()];
        for segment in segments {
            let edge = edge_of(segment);
            let left = edge.direction(0.5).perp();
            let facing = if screen.left { left } else { -left };
            brush.screen(&edge, [0.0, 1.0], edge.point(0.5), facing);
        }
        if let [first, ..] = segments {
            let text = format!("C{}", screen.camera);
            brush.text(first.middle(), text, 11.0, Color32::BLACK);
        }
    }
    for hatch in &floor.hatches {
        let orange = Color32::from_rgb(255, 150, 70);
        brush.shape(&hatch.rect.corners(), orange, (1.0, orange));
        brush.shape(&hatch.ramp().corners(), Color32::TRANSPARENT, (1.0, orange));
    }
    for prop in &floor.props {
        brush.shape(&prop.shape.corners(), Color32::from_gray(80), (1.0, Color32::from_gray(200)));
    }
    for machine in &floor.machines {
        let pink = Color32::from_rgb(230, 120, 200);
        brush.shape(&machine.shape.corners(), pink.gamma_multiply(0.4), (1.0, pink));
        brush.text(machine.shape.middle, format!("{:?}", machine.kind), 11.0, Color32::WHITE);
    }
    for station in &floor.stations {
        let at = brush.view.to_screen(station.pos);
        brush.painter.circle_stroke(at, 0.4 * brush.view.scale, (1.5, Color32::YELLOW));
        brush.text(station.pos, format!("{:?}", station.kind), 11.0, Color32::YELLOW);
    }
    for at in &floor.lights {
        let color = match floor.room_at(*at).map(|room| room.finish.light) {
            Some(LightKind::Warm) => Color32::from_rgb(255, 200, 120),
            Some(LightKind::Red) => Color32::from_rgb(255, 90, 80),
            Some(LightKind::Dim) => Color32::from_gray(130),
            _ => Color32::WHITE,
        };
        brush.painter.circle_filled(brush.view.to_screen(*at), 3.5, color);
    }
    for room in &floor.rooms {
        let at = geometry::label_spot(&room.outline);
        let look = match room.floor {
            Some(material) => format!("{material:?}"),
            None => format!("{:?}", room.finish.floor),
        };
        let text = format!("{:?}\n{look}, {:?}", room.kind, room.finish.light);
        brush.text(at, text, 12.0, Color32::from_gray(230));
    }
}
