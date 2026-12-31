use std::{collections::HashSet, f32::consts::PI};

use glam::{Vec2, vec2};
use sim::INVENTORY_SLOTS;
use winit::{event::MouseButton, keyboard::KeyCode};

use crate::orbit::Turning;

/// Not in browsers: together with W that closes the tab.
pub const CTRL_CROUCHES: bool = !cfg!(target_arch = "wasm32");
const CROUCH: &[KeyCode] = if CTRL_CROUCHES {
    &[KeyCode::KeyC, KeyCode::ControlLeft, KeyCode::ControlRight]
} else {
    &[KeyCode::KeyC]
};
/// Ties in with the safety gear. The next one after those of the items, as it will be one later.
pub const TIE_IN: KeyCode = KeyCode::Digit6;
/// How they are called in the HUD.
pub const TIE_IN_NAME: &str = "6";
pub const CROUCH_NAME: &str = "C";
pub const INTERACT_NAME: &str = "E";
pub const HANDS_NAME: &str = "1";
/// Dragging with it turns the camera, and a click without moving turns it back.
pub const TURN_CAMERA: MouseButton = MouseButton::Middle;
/// How far the camera turns when dragging across the height of the screen, in radians.
const TURN_SPEED: f32 = PI;
/// Clicks may move the mouse by this part of the height of the screen.
const STEADY: f32 = 0.006;

/// Raw input state. Presses are latched until a sim tick consumes them, so a quick tap between
/// two ticks is never lost and never counted twice.
#[derive(Default)]
pub struct Input {
    held: HashSet<KeyCode>,
    mouse_held: bool,
    mouse_pressed: bool,
    right_pressed: bool,
    /// While the camera is being turned: how far the mouse moved on the way, in pixels.
    turning: Option<f32>,
    /// The same once that ended.
    let_go: Option<f32>,
    /// How far to the right it moved since the last frame.
    turned: f32,
    interact: bool,
    jump: bool,
    crouch: bool,
    slot: Option<usize>,
    reload: bool,
    tie: bool,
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
        let digits: [KeyCode; INVENTORY_SLOTS] =
            [KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3, KeyCode::Digit4, KeyCode::Digit5];
        match key {
            KeyCode::KeyE => self.interact = true,
            KeyCode::Space => self.jump = true,
            KeyCode::KeyR => self.reload = true,
            TIE_IN => self.tie = true,
            key if CROUCH.contains(&key) => self.crouch = true,
            _ => {
                if let Some(slot) = digits.iter().position(|d| *d == key) {
                    self.slot = Some(slot);
                }
            }
        }
    }

    pub fn mouse_left(&mut self, down: bool) {
        self.mouse_held = down;
        self.mouse_pressed |= down;
    }

    pub fn mouse_right(&mut self) {
        self.right_pressed = true;
    }

    pub fn move_cursor(&mut self, to: Vec2) {
        if let Some(distance) = &mut self.turning {
            self.turned += to.x - self.cursor.x;
            *distance += to.distance(self.cursor);
        }
        self.cursor = to;
    }

    /// The button that turns the camera.
    pub fn mouse_turn(&mut self, down: bool) {
        match (down, self.turning.take()) {
            (true, _) => self.turning = Some(0.0),
            (false, moved) => self.let_go = moved,
        }
    }

    /// As if the mouse was dragged that far.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn turn(&mut self, by: f32, height: f32) {
        self.turned += by / TURN_SPEED * height;
    }

    /// `height` is that of the screen.
    pub fn take_turning(&mut self, height: f32) -> Turning {
        let clicked = self.let_go.take().is_some_and(|moved| moved < STEADY * height);
        Turning { by: std::mem::take(&mut self.turned) / height * TURN_SPEED, back: clicked }
    }

    pub fn release_all(&mut self) {
        self.held.clear();
        self.turning = None;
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

    pub fn take_right_click(&mut self) -> bool {
        std::mem::take(&mut self.right_pressed)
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

    pub fn take_slot(&mut self) -> Option<usize> {
        self.slot.take()
    }

    pub fn take_reload(&mut self) -> bool {
        std::mem::take(&mut self.reload)
    }

    pub fn take_tie(&mut self) -> bool {
        std::mem::take(&mut self.tie)
    }

    pub fn take_scroll(&mut self) -> f32 {
        std::mem::take(&mut self.scroll)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragging_turns_the_camera_and_clicking_turns_it_back() {
        let mut input = Input::default();
        input.move_cursor(vec2(100.0, 100.0));
        input.mouse_turn(true);
        input.move_cursor(vec2(300.0, 120.0));
        let turning = input.take_turning(800.0);
        assert!((turning.by - PI / 4.0).abs() < 1e-5 && !turning.back);
        input.mouse_turn(false);
        input.move_cursor(vec2(500.0, 120.0));
        assert_eq!(input.take_turning(800.0), Turning::default(), "it was let go");
        input.mouse_turn(true);
        input.move_cursor(vec2(501.0, 120.0));
        input.mouse_turn(false);
        assert!(input.take_turning(800.0).back && !input.take_turning(800.0).back);
    }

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
