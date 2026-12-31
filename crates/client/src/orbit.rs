//! How far the camera is turned.

use std::f32::consts::{PI, TAU};

use crate::scene::CAMERA_YAW;

/// How quickly it turns back by itself.
const BACK: f32 = 7.0;

/// What the player did with the mouse to turn the camera, since the last frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Turning {
    /// In radians, clockwise.
    pub by: f32,
    /// Back to the usual angle.
    pub back: bool,
}

/// Players can turn the camera around themselves. It stays that way until they turn it back.
#[derive(Default)]
pub struct Orbit {
    /// How far it is turned away from the usual angle, and how far it should be, in radians.
    now: f32,
    goal: f32,
    /// How far it still has to turn after the player stepped onto something that faces elsewhere.
    stepped: f32,
}

fn wrap(angle: f32) -> f32 {
    (angle + PI).rem_euclid(TAU) - PI
}

impl Orbit {
    pub fn update(&mut self, turning: Turning, dt: f32) {
        self.stepped *= (-dt * 4.0).exp();
        self.goal = wrap(self.goal - turning.by);
        // It follows the mouse at once.
        self.now -= turning.by;
        if turning.back {
            self.goal = 0.0;
        }
        self.now += wrap(self.goal - self.now) * (1.0 - (-dt * BACK).exp());
        self.now = wrap(self.now);
    }

    /// Keeps looking the same way, although what the player stands on is turned by this now.
    pub fn step_over(&mut self, change: f32) {
        self.stepped = wrap(self.stepped + change);
    }

    /// As in `Camera::new`.
    pub fn yaw(&self) -> f32 {
        CAMERA_YAW + self.stepped + self.now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_stays_where_it_was_turned_until_it_is_turned_back() {
        let mut orbit = Orbit::default();
        for _ in 0..10 {
            orbit.update(Turning { by: 0.4, back: false }, 0.01);
        }
        for _ in 0..100 {
            orbit.update(Turning::default(), 0.1);
        }
        assert!((wrap(orbit.yaw() - CAMERA_YAW + 4.0)).abs() < 1e-3, "{}", orbit.yaw());
        let mut last = orbit.yaw();
        orbit.update(Turning { by: 0.0, back: true }, 0.01);
        for _ in 0..200 {
            assert!(wrap(orbit.yaw() - last).abs() < 0.3, "without jumps");
            last = orbit.yaw();
            orbit.update(Turning::default(), 0.01);
        }
        assert!((orbit.yaw() - CAMERA_YAW).abs() < 1e-3);
    }
}
