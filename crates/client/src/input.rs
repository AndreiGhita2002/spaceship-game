use std::collections::HashSet;

use glam::{Vec2, vec2};
use sim::{INVENTORY_SLOTS, SlotChange};
use winit::keyboard::KeyCode;

/// Not in browsers: together with W that closes the tab.
pub const CTRL_CROUCHES: bool = !cfg!(target_arch = "wasm32");
const CROUCH: &[KeyCode] = if CTRL_CROUCHES {
    &[KeyCode::KeyC, KeyCode::ControlLeft, KeyCode::ControlRight]
} else {
    &[KeyCode::KeyC]
};

/// Raw input state. Presses are latched until a sim tick consumes them, so a quick tap between
/// two ticks is never lost and never counted twice.
#[derive(Default)]
pub struct Input {
    held: HashSet<KeyCode>,
    mouse_held: bool,
    mouse_pressed: bool,
    interact: bool,
    jump: bool,
    crouch: bool,
    slot: Option<SlotChange>,
    reload: bool,
    pub cursor: Vec2,
    /// Replaces the cursor when input is scripted. An angle relative to what the player
    /// stands on.
    pub aim: Option<f32>,
    /// Goes with `aim`: how steeply up.
    pub slope: f32,
    pub scroll: f32,
}

impl Input {
    /// Input without a mouse, looking in a fixed direction.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn scripted(aim: f32) -> Self {
        Self { aim: Some(aim), ..Default::default() }
    }

    pub fn key(&mut self, key: KeyCode, down: bool) {
        if !down {
            self.held.remove(&key);
            return;
        }
        self.held.insert(key);
        let digits: [KeyCode; INVENTORY_SLOTS] = [
            KeyCode::Digit1,
            KeyCode::Digit2,
            KeyCode::Digit3,
            KeyCode::Digit4,
            KeyCode::Digit5,
            KeyCode::Digit6,
            KeyCode::Digit7,
        ];
        match key {
            KeyCode::KeyE => self.interact = true,
            KeyCode::Space => self.jump = true,
            KeyCode::KeyR => self.reload = true,
            key if CROUCH.contains(&key) => self.crouch = true,
            KeyCode::Digit0 => self.slot = Some(SlotChange::Deselect),
            _ => {
                if let Some(slot) = digits.iter().position(|d| *d == key) {
                    self.slot = Some(SlotChange::Select(slot));
                }
            }
        }
    }

    pub fn mouse_left(&mut self, down: bool) {
        self.mouse_held = down;
        self.mouse_pressed |= down;
    }

    pub fn release_all(&mut self) {
        self.held.clear();
        self.mouse_held = false;
    }

    pub fn movement(&self) -> Vec2 {
        let axis = |negative: [KeyCode; 2], positive: [KeyCode; 2]| {
            let down = |keys: [KeyCode; 2]| keys.iter().any(|k| self.held.contains(k)) as i8;
            f32::from(down(positive) - down(negative))
        };
        vec2(
            axis([KeyCode::KeyA, KeyCode::ArrowLeft], [KeyCode::KeyD, KeyCode::ArrowRight]),
            axis([KeyCode::KeyS, KeyCode::ArrowDown], [KeyCode::KeyW, KeyCode::ArrowUp]),
        )
    }

    pub fn take_fire(&mut self) -> bool {
        std::mem::take(&mut self.mouse_pressed) || self.mouse_held
    }

    pub fn take_interact(&mut self) -> bool {
        std::mem::take(&mut self.interact)
    }

    pub fn take_jump(&mut self) -> bool {
        std::mem::take(&mut self.jump)
    }

    pub fn take_crouch(&mut self) -> bool {
        std::mem::take(&mut self.crouch) || CROUCH.iter().any(|key| self.held.contains(key))
    }

    pub fn take_slot(&mut self) -> Option<SlotChange> {
        self.slot.take()
    }

    pub fn take_reload(&mut self) -> bool {
        std::mem::take(&mut self.reload)
    }

    pub fn take_scroll(&mut self) -> f32 {
        std::mem::take(&mut self.scroll)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_taps_on_crouch_are_not_lost() {
        for key in [KeyCode::KeyC, KeyCode::ControlLeft] {
            let mut input = Input::default();
            input.key(key, true);
            input.key(key, false);
            assert!(input.take_crouch() && !input.take_crouch());
        }
    }
}
