//! The roof: what can be changed about it.

use eframe::egui::{ComboBox, Slider, Ui};
use sim::{Material, Roof, RoofEdge, RoofPlace};

use crate::{
    app::Editor,
    document::{OutlineId, Selection},
    panels::material_name,
};

/// What to show for a problem.
pub fn selection(place: RoofPlace) -> Option<Selection> {
    match place {
        RoofPlace::Hull => Some(Selection::Outline(OutlineId::Hull)),
        RoofPlace::Part(_) | RoofPlace::Item(_) => None,
    }
}

impl Editor {
    /// Of all of it, without what is on it.
    pub fn roof_properties(&mut self, ui: &mut Ui) {
        ui.heading("Roof");
        let roof = &mut self.document.plan.roof;
        edge_fields(ui, &mut roof.edge, Roof::HIGHEST);
        material_field(ui, &mut roof.material);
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
        let slider = Slider::new(value, range).text(name).suffix(" m").step_by(0.1);
        changed |= ui.add(slider).changed();
    };
    slider(&mut height, 0.0..=highest, "Edge height");
    slider(&mut width, 0.1..=Roof::WIDEST * 0.5, "Edge width");
    if changed {
        set_edge(edge, height, width);
    }
}

/// Flat ones stay flat.
fn set_edge(edge: &mut RoofEdge, to_height: f32, to_width: f32) {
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
