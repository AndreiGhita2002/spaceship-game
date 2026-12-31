//! What the HUD says to those on the outside of ships, or about to get there.

use sim::{Entity, World};

use crate::input::{CROUCH_NAME, HANDS_NAME, INTERACT_NAME};

/// What the keys do while climbing.
pub fn help() -> String {
    format!(
        "WASD: climb\n{CROUCH_NAME}: hold on tight, but slower\nSpace: let go\n{INTERACT_NAME}: climb in\nDrag with the \
         middle button: turn the camera\nMiddle click: turn it back"
    )
}

/// What to do now.
pub fn prompt(world: &World, me: Entity) -> Option<String> {
    let body = &world.entities.bodies[me];
    if !world.alive(me) {
        return None;
    }
    if body.climb.is_some() {
        if world.way_in(me).is_some() {
            return Some(format!("[{INTERACT_NAME}] Climb in"));
        }
        let stuck = world.climbing_speed(me) == 0.0;
        return stuck.then(|| format!("Hands full: [{HANDS_NAME}] to put it away and climb"));
    }
    if body.is_lost() {
        return world.can_grab(me).then(|| format!("[{CROUCH_NAME}] Grab the hull!"));
    }
    world.can_climb_out(me).then(|| format!("Hold [{CROUCH_NAME}] to climb out over the edge"))
}
