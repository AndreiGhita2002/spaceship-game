use std::{
    collections::{BTreeMap, BTreeSet},
    f32::consts::PI,
};

use glam::{Vec2, vec2};

use crate::{
    keybinds::{Action, Keybinds, Trigger},
    orbit::Turning,
};

/// How far the camera turns when dragging across the height of the screen, in radians.
const TURN_SPEED: f32 = PI;
/// Clicks may move the mouse by this part of the height of the screen.
const STEADY: f32 = 0.006;

/// Raw input state. Presses are latched until a sim tick consumes them, so a quick tap between
/// two ticks is never lost and never counted twice.
#[derive(Default)]
pub struct Input {
    /// What is held down, and what that did when it was pressed.
    held: BTreeMap<Trigger, Vec<Action>>,
    pressed: BTreeSet<Action>,
    /// While the camera is being turned: how far the mouse moved on the way, in pixels.
    dragged: Option<f32>,
    /// The same once that ended.
    let_go: Option<f32>,
    /// How far to the right it moved since the last frame.
    turned: f32,
    pub cursor: Vec2,
    /// Replaces the cursor when input is scripted. An angle relative to what the player
    /// stands on.
    pub aim: Option<f32>,
    /// Goes with `aim`: how steeply up.
    pub slope: f32,
    scroll: f32,
    /// How far the wheel turned since it last counted as a press.
    wheel: f32,
}

impl Input {
    /// Input without a mouse, looking in a fixed direction.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn scripted(aim: f32) -> Self {
        Self { aim: Some(aim), ..Default::default() }
    }

    pub fn press(&mut self, trigger: Trigger, keybinds: &Keybinds) {
        let actions: Vec<Action> = keybinds.actions(trigger).collect();
        for action in &actions {
            match action {
                Action::ZoomIn => self.scroll += 1.0,
                Action::ZoomOut => self.scroll -= 1.0,
                // Keys that are held down repeat.
                Action::TurnCamera => _ = self.dragged.get_or_insert(0.0),
                _ => _ = self.pressed.insert(*action),
            }
        }
        self.held.insert(trigger, actions);
    }

    pub fn release(&mut self, trigger: Trigger) {
        let actions = self.held.remove(&trigger).unwrap_or_default();
        if actions.contains(&Action::TurnCamera) {
            self.let_go = self.dragged.take();
        }
    }

    /// Up is positive. Touchpads turn it by small parts of a notch, which only zooming can use.
    pub fn turn_wheel(&mut self, amount: f32, keybinds: &Keybinds) {
        let trigger = if amount > 0.0 { Trigger::WheelUp } else { Trigger::WheelDown };
        let zooms = [(Action::ZoomIn, 1.0), (Action::ZoomOut, -1.0)];
        for (_, way) in zooms.iter().filter(|(a, _)| keybinds.triggers(*a).contains(&trigger)) {
            self.scroll += way * amount.abs();
        }
        self.wheel = if self.wheel * amount < 0.0 { amount } else { self.wheel + amount };
        if self.wheel.abs() >= 1.0 {
            self.wheel %= 1.0;
            let others = keybinds.actions(trigger);
            self.pressed.extend(others.filter(|a| zooms.iter().all(|(zoom, _)| zoom != a)));
        }
    }

    pub fn move_cursor(&mut self, to: Vec2) {
        if let Some(distance) = &mut self.dragged {
            self.turned += to.x - self.cursor.x;
            *distance += to.distance(self.cursor);
        }
        self.cursor = to;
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
        self.dragged = None;
    }

    /// Is it held down?
    pub fn holds(&self, action: Action) -> bool {
        self.held.values().flatten().any(|held| *held == action)
    }

    /// Was it pressed? Only true once for each time.
    pub fn take(&mut self, action: Action) -> bool {
        self.pressed.remove(&action)
    }

    /// Is it held down, or was it for a moment?
    pub fn take_held(&mut self, action: Action) -> bool {
        self.take(action) || self.holds(action)
    }

    /// After a tick, for presses that did nothing in it.
    pub fn forget_presses(&mut self) {
        self.pressed.clear();
    }

    /// -1, 0 or 1
    fn axis(&self, negative: Action, positive: Action) -> f32 {
        f32::from(self.holds(positive) as i8 - self.holds(negative) as i8)
    }

    /// As seen on the screen.
    pub fn walking(&self) -> Vec2 {
        vec2(
            self.axis(Action::WalkLeft, Action::WalkRight),
            self.axis(Action::WalkDown, Action::WalkUp),
        )
    }

    /// Sideways and ahead, relative to the ship.
    pub fn piloting(&self) -> Vec2 {
        vec2(
            self.axis(Action::StrafeLeft, Action::StrafeRight),
            self.axis(Action::Astern, Action::Ahead),
        )
    }

    /// Which way the keys turn the camera. Clockwise, like `Turning`.
    pub fn camera(&self) -> f32 {
        self.axis(Action::CameraLeft, Action::CameraRight)
    }

    /// Counter-clockwise, like all angles.
    pub fn turning(&self) -> f32 {
        self.axis(Action::TurnRight, Action::TurnLeft)
    }

    pub fn take_slot(&mut self) -> Option<usize> {
        Action::SLOTS.iter().position(|slot| self.take(*slot))
    }

    pub fn take_scroll(&mut self) -> f32 {
        std::mem::take(&mut self.scroll)
    }
}

#[cfg(test)]
mod tests {
    use winit::keyboard::KeyCode;

    use super::*;

    #[test]
    fn dragging_turns_the_camera_and_clicking_turns_it_back() {
        let mut input = Input::default();
        input.move_cursor(vec2(100.0, 100.0));
        input.press(Trigger::MiddleClick, &Keybinds::default());
        input.move_cursor(vec2(300.0, 120.0));
        let turning = input.take_turning(800.0);
        assert!((turning.by - PI / 4.0).abs() < 1e-5 && !turning.back);
        input.release(Trigger::MiddleClick);
        input.move_cursor(vec2(500.0, 120.0));
        assert_eq!(input.take_turning(800.0), Turning::default(), "it was let go");
        input.press(Trigger::MiddleClick, &Keybinds::default());
        input.move_cursor(vec2(501.0, 120.0));
        input.release(Trigger::MiddleClick);
        assert!(input.take_turning(800.0).back && !input.take_turning(800.0).back);
    }

    #[test]
    fn short_taps_on_crouch_are_not_lost() {
        for key in [KeyCode::KeyC, KeyCode::ControlLeft] {
            let mut input = Input::default();
            input.press(Trigger::Key(key), &Keybinds::default());
            input.release(Trigger::Key(key));
            assert!(input.take_held(Action::Crouch) && !input.take_held(Action::Crouch));
        }
    }

    #[test]
    fn other_keys_work_after_changing_them() {
        let mut keybinds = Keybinds::default();
        keybinds.set(Action::Interact, vec![Trigger::WheelUp]);
        keybinds.set(Action::ZoomIn, vec![Trigger::Key(KeyCode::KeyZ)]);
        let mut input = Input::default();
        input.press(Trigger::Key(KeyCode::KeyF), &keybinds);
        assert!(!input.take(Action::Interact));
        input.turn_wheel(0.6, &keybinds);
        assert!(!input.take(Action::Interact), "not a whole notch yet");
        input.turn_wheel(0.6, &keybinds);
        assert!(input.take(Action::Interact) && !input.take(Action::Interact));
        assert_eq!(input.take_scroll(), 0.0);
        input.press(Trigger::Key(KeyCode::KeyZ), &keybinds);
        assert_eq!(input.take_scroll(), 1.0);
    }

    #[test]
    fn keys_do_different_things_when_piloting() {
        let mut input = Input::default();
        for key in [KeyCode::KeyD, KeyCode::KeyE] {
            input.press(Trigger::Key(key), &Keybinds::default());
        }
        assert_eq!((input.walking(), input.piloting()), (Vec2::X, Vec2::X));
        assert_eq!(input.turning(), -1.0);
        assert!(!input.take(Action::Interact));
    }
}
