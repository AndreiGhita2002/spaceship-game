//! What the HUD says to those on the outside of ships, or about to get there.

use egui::{Align2, Color32, FontId, Sense, StrokeKind, Ui, vec2};
use sim::{Entity, World};

use crate::input::{CROUCH_NAME, HANDS_NAME, INTERACT_NAME, TIE_IN_NAME};

/// Safety gear, like an item. `left` is how many metres of rope there are, for those who are tied in.
pub fn gear(ui: &mut Ui, left: Option<f32>) {
    let rope = Color32::from_rgb(240, 150, 60);
    let color = if left.is_some() { rope } else { Color32::DARK_GRAY };
    let (rect, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 4.0, Color32::from_black_alpha(200));
    painter.rect_stroke(rect, 4.0, (2.0, color), StrokeKind::Inside);
    // A coil.
    for radius in [6.0, 9.0, 12.0] {
        painter.circle_stroke(rect.center(), radius, (1.5, color));
    }
    let small = FontId::proportional(13.0);
    let at = rect.min + vec2(6.0, 4.0);
    painter.text(at, Align2::LEFT_TOP, TIE_IN_NAME, small.clone(), color);
    if let Some(left) = left {
        let color = if left < 3.0 { Color32::LIGHT_RED } else { Color32::LIGHT_GRAY };
        let at = rect.max - vec2(6.0, 3.0);
        painter.text(at, Align2::RIGHT_BOTTOM, format!("{left:.0} m"), small, color);
    }
}

/// What the keys do on the hull, or on a rope beside it.
pub fn help(keybinds: &Keybinds, dangling: bool) -> String {
    let key = |action| keybinds.name(action);
    let keys = |actions: &[Action]| keybinds.names(actions);
    let mut lines = if dangling {
        vec![
            format!("{}: up and down the rope", keys(&[Action::WalkUp, Action::WalkDown])),
            format!("{}: swing", keys(&[Action::WalkLeft, Action::WalkRight])),
        ]
    } else {
        vec![
            format!("{}: climb", keys(&Action::WALK)),
            format!("{}: hold on tight, but slower", keybinds.all_names(Action::Crouch)),
            format!("{}: let go", key(Action::Jump)),
            format!("{}: climb in", key(Action::Interact)),
            format!("{}: tie in, or untie", key(Action::TieIn)),
        ]
    };
    lines.push(camera_help(keybinds));
    lines.join("\n")
}

pub fn camera_help(keybinds: &Keybinds) -> String {
    let button = keybinds.name(Action::TurnCamera);
    let keys = keybinds.names(&[Action::CameraLeft, Action::CameraRight]);
    format!(
        "{keys}, or {} and drag: turn the camera\n{button}: turn it back",
        button.to_lowercase()
    )
}

/// What to do now.
pub fn prompt(world: &World, me: Entity) -> Option<String> {
    let body = &world.entities.bodies[me];
    if !world.alive(me) {
        return None;
    }
    if body.climb.is_some_and(|climb| !climb.inside) && !world.is_on_roof(me) {
        if world.way_in(me).is_some() {
            return Some(format!("[{INTERACT_NAME}] Climb in"));
        }
        if world.climbing_speed(me) == 0.0 {
            return Some(format!("Hands full: [{HANDS_NAME}] to put it away and climb"));
        }
        return match world.rope_left(me) {
            None => Some(format!("[{TIE_IN_NAME}] Tie in")),
            Some(left) if left < 0.3 => {
                Some(format!("End of the rope: [{TIE_IN_NAME}] twice to tie in again here"))
            }
            Some(_) => None,
        };
    }
    if world.is_dangling(me) {
        return Some("[W] Climb up the rope".into());
    }
    if body.is_lost() {
        return world.can_grab(me).then(|| format!("[{CROUCH_NAME}] Grab the hull!"));
    }
    if world.can_climb_up(me) {
        return Some(keybinds.prompt(Action::Jump, "Climb over"));
    }
    let crouch = keybinds.name(Action::Crouch);
    world.can_climb_out(me).then(|| format!("Hold [{crouch}] to climb out over the edge"))
}
