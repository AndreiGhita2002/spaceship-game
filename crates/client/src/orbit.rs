//! How far the camera is turned.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use crate::scene::CAMERA_YAW;

/// How quickly it turns back by itself.
const BACK: f32 = 7.0;
/// How quickly it turns towards a wall, and follows it around corners.
const TO_WALL: f32 = 4.0;
/// How fast keys turn it, in radians per second, and how quickly it gets that fast.
const KEYS: f32 = 2.2;
const KEYS_EASE: f32 = 14.0;
/// Seconds until it looks at the wall from the angle that is meant for climbing, or as usual again.
const LOWER_TIME: f32 = 0.9;
/// Above the horizon while climbing, in degrees. Low enough to see far up and down the wall. At 15, half of
/// the picture is the dark sky behind the ship, and less of what is below.
pub const CLIMB_ANGLE: f32 = 30.0;

/// What the player did to turn the camera, since the last frame.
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
    /// While climbing: the angle that faces the wall, and how far the player turned it away from that.
    wall: Option<f32>,
    aside: f32,
    /// How far it went over to the angle for climbing, 0..1.
    low: f32,
    /// How far it still has to turn after the player stepped onto something that faces elsewhere.
    stepped: f32,
    /// How fast keys turn it now, in radians per second.
    spin: f32,
}

fn wrap(angle: f32) -> f32 {
    (angle + PI).rem_euclid(TAU) - PI
}

impl Orbit {
    /// `wall` is the way to the wall that the player holds on to, as an angle, and `climbing` is whether they still
    /// need to see it from low down.
    pub fn update(&mut self, turning: Turning, wall: Option<f32>, climbing: bool, dt: f32) {
        self.stepped *= (-dt * 4.0).exp();
        if wall.is_none() || self.wall.is_none() {
            self.aside = 0.0;
        }
        // Up on the screen is towards the wall.
        self.wall = wall.map(|wall| wall - FRAC_PI_2 - CAMERA_YAW);
        let turned = if wall.is_some() { &mut self.aside } else { &mut self.goal };
        *turned = if turning.back { 0.0 } else { wrap(*turned - turning.by) };
        // It follows the mouse at once.
        self.now -= turning.by;
        let goal = self.wall.map_or(self.goal, |wall| wall + self.aside);
        let speed = if self.low > 0.0 && !turning.back { TO_WALL } else { BACK };
        self.now += wrap(goal - self.now) * (1.0 - (-dt * speed).exp());
        self.now = wrap(self.now);
        let low = if wall.is_some() && climbing { 1.0 } else { 0.0 };
        self.low += (low - self.low).clamp(-dt / LOWER_TIME, dt / LOWER_TIME);
    }

    /// How far keys turn it in this frame. `way` is -1, 0 or 1, clockwise.
    pub fn spin(&mut self, way: f32, dt: f32) -> f32 {
        self.spin += (way * KEYS - self.spin) * (1.0 - (-dt * KEYS_EASE).exp());
        self.spin * dt
    }

    /// How much the view is the one for climbing, 0..1.
    pub fn climbing(&self) -> f32 {
        self.low * self.low * (3.0 - 2.0 * self.low)
    }

    /// The angle above the horizon, in radians, between the `usual` one and the one for climbing.
    pub fn elevation(&self, usual: f32, low: f32) -> f32 {
        usual + (low - usual) * self.climbing()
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
            orbit.update(Turning { by: 0.4, back: false }, None, false, 0.01);
        }
        for _ in 0..100 {
            orbit.update(Turning::default(), None, false, 0.1);
        }
        assert!((wrap(orbit.yaw() - CAMERA_YAW + 4.0)).abs() < 1e-3, "{}", orbit.yaw());
        let mut last = orbit.yaw();
        orbit.update(Turning { by: 0.0, back: true }, None, false, 0.01);
        for _ in 0..200 {
            assert!(wrap(orbit.yaw() - last).abs() < 0.3, "without jumps");
            last = orbit.yaw();
            orbit.update(Turning::default(), None, false, 0.01);
        }
        assert!((orbit.yaw() - CAMERA_YAW).abs() < 1e-3);
    }

    #[test]
    fn it_faces_the_wall_while_climbing_and_then_goes_back() {
        let mut orbit = Orbit::default();
        orbit.update(Turning { by: 0.3, back: false }, None, false, 0.01);
        let (before, usual) = (orbit.yaw(), 0.9);
        let mut last = (before, usual);
        let mut run = |orbit: &mut Orbit, turning: Turning, wall: Option<f32>| {
            orbit.update(turning, wall, true, 0.01);
            for _ in 0..400 {
                orbit.update(Turning::default(), wall, true, 0.01);
                let now = (orbit.yaw(), orbit.elevation(usual, 0.5));
                assert!(wrap(now.0 - last.0).abs() < 0.3 && (now.1 - last.1).abs() < 0.03);
                last = now;
            }
        };
        // Up on the screen.
        let up = |orbit: &Orbit| orbit.yaw() + FRAC_PI_2;
        run(&mut orbit, Turning::default(), Some(PI));
        assert!(wrap(up(&orbit) - PI).abs() < 1e-3);
        assert!((orbit.elevation(usual, 0.5) - 0.5).abs() < 1e-4);
        // Players can still look around, also when they go around a corner.
        run(&mut orbit, Turning { by: 0.2, back: false }, Some(PI));
        run(&mut orbit, Turning::default(), Some(PI + 1.0));
        assert!(wrap(up(&orbit) - PI - 0.8).abs() < 1e-3);
        run(&mut orbit, Turning { by: 0.0, back: true }, Some(PI + 1.0));
        assert!(wrap(up(&orbit) - PI - 1.0).abs() < 1e-3);
        run(&mut orbit, Turning::default(), None);
        assert!(wrap(orbit.yaw() - before).abs() < 1e-3 && orbit.elevation(usual, 0.5) == usual);
    }
}
