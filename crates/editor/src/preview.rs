//! Shows the ship that the game would build from the floorplan with one seed.

use eframe::egui::Color32;
use sim::{BlockKind, Floorplan, Layout, WALL_THICKNESS};

use crate::{geometry::Edge, view::Brush};

#[derive(Default)]
pub struct Preview {
    pub seed: u64,
    /// The last one that was built, and what it was built from.
    built: Option<(Floorplan, u64, Result<Layout, String>)>,
}

/// This is where `Floorplan::build` belongs, as soon as it exists in the sim. The editor must not get
/// its own version of it.
fn build(_plan: &Floorplan, _seed: u64) -> Result<Layout, String> {
    Err("The game can't build ships from floorplans yet".into())
}

impl Preview {
    pub fn layout(&mut self, plan: &Floorplan) -> &Result<Layout, String> {
        let current = |(p, seed, _): &(Floorplan, u64, _)| p == plan && *seed == self.seed;
        if !self.built.as_ref().is_some_and(current) {
            self.built = Some((plan.clone(), self.seed, build(plan, self.seed)));
        }
        &self.built.as_ref().expect("it was just made").2
    }
}

pub fn draw(brush: &Brush, layout: &Layout, deck: usize) {
    let outline = layout.outline.iter().copied();
    brush.line(outline.chain(layout.outline.first().copied()), (1.0, Color32::from_gray(120)));
    let Some(floor) = layout.decks.get(deck) else { return };
    for display in &floor.displays {
        brush.shape(&display.rect.corners(), Color32::from_rgb(30, 60, 70), (1.0, Color32::LIGHT_BLUE));
    }
    for s in layout.stairs.iter().filter(|s| s.upper_deck == deck || s.upper_deck + 1 == deck) {
        brush.stairs(s, s.upper_deck == deck);
    }
    for segment in &floor.segments {
        let color = match segment.kind {
            BlockKind::Window => Color32::from_rgb(110, 200, 255),
            BlockKind::Screen => Color32::from_rgb(110, 230, 190),
            BlockKind::Cover => Color32::from_gray(110),
            _ => Color32::from_gray(200),
        };
        let [a, b] = segment.ends;
        brush.edge(&Edge { a, b, bend: segment.bend }, (WALL_THICKNESS * brush.view.scale, color));
    }
    for hatch in &floor.hatches {
        let orange = Color32::from_rgb(255, 150, 70);
        brush.shape(&hatch.rect.corners(), orange, (1.0, orange));
        brush.shape(&hatch.ramp().corners(), Color32::TRANSPARENT, (1.0, orange));
    }
    for furniture in &floor.furniture {
        brush.shape(&furniture.corners(), Color32::from_gray(80), (1.0, Color32::from_gray(200)));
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
}
