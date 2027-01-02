//! How far the camera is away, and how wide it sees.

use crate::scene::CAMERA_FOV;

/// Metres from the centre to the top of the screen, at the start and at most.
const USUAL: f32 = 7.5;
const FURTHEST: f32 = 19.0;
const FURTHEST_IN_DEBUG: f32 = 120.0;
const CLOSEST: f32 = 3.0;
/// How much further ahead the wider view may show than the usual one, as it shows less of what is behind.
const ALLOWANCE: f32 = 1.1;
/// The top of the picture stays at least this far below the horizon when the view gets wider, in radians.
const BELOW_HORIZON: f32 = 0.17;

/// Smoothed zoom.
pub struct Zoom {
    target: f32,
    /// Metres from the centre to the top of the screen.
    pub half_height: f32,
    /// How much of the wider view is used, 0..1.
    wide: f32,
    /// From the bottom to the top of the picture, in radians.
    pub fov: f32,
}

impl Default for Zoom {
    fn default() -> Self {
        Self { target: USUAL, half_height: USUAL, wide: 0.0, fov: CAMERA_FOV }
    }
}

impl Zoom {
    /// `widest` is the angle that it sees when zoomed out, if it gets wider at all, and `elevation` is how
    /// far above the horizon the camera is, both in radians. `climbing` is from `Orbit::climbing`.
    pub fn update(
        &mut self,
        scroll: f32,
        widest: Option<f32>,
        elevation: f32,
        climbing: f32,
        debug: bool,
        dt: f32,
    ) {
        let ease = 1.0 - (-dt * 9.0).exp();
        self.wide += (if widest.is_some() { 1.0 } else { 0.0 } - self.wide) * ease;
        let widest = widest.unwrap_or(self.fov).min(2.0 * (elevation - BELOW_HORIZON));
        // Climbers look from low down, where it would show the sky.
        let part = self.wide * (1.0 - climbing);
        let widest = CAMERA_FOV + (widest - CAMERA_FOV).max(0.0) * part;

        let furthest = furthest(widest, elevation);
        let max = if debug { FURTHEST_IN_DEBUG } else { furthest };
        if scroll != 0.0 {
            self.target = (self.target.min(max) * (-scroll * 0.12).exp()).clamp(CLOSEST, max);
        }
        // Not forgotten, for when it may be further away again.
        self.half_height += (self.target.min(max) - self.half_height) * ease;
        let out = ((self.half_height - USUAL) / (furthest - USUAL)).clamp(0.0, 1.0);
        self.fov = CAMERA_FOV + (widest - CAMERA_FOV) * out;
    }
}

/// How far ahead of the middle the top of the picture is on the floor, for each metre of `half_height`.
/// The far corners are as much further away.
fn ahead(fov: f32, elevation: f32) -> f32 {
    (fov * 0.5).cos() / (elevation - fov * 0.5).sin().max(0.02)
}

/// The largest `half_height` for such a wide view.
fn furthest(fov: f32, elevation: f32) -> f32 {
    let same = FURTHEST * ahead(CAMERA_FOV, elevation) / ahead(fov, elevation);
    (same * ALLOWANCE).min(FURTHEST)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{CAMERA_YAW, Camera};
    use glam::{Vec2, Vec3, vec2};

    fn run(zoom: &mut Zoom, scroll: f32, widest: Option<f32>, elevation: f32, climbing: f32) {
        zoom.update(scroll, widest, elevation, climbing, false, 0.01);
        for _ in 0..300 {
            zoom.update(0.0, widest, elevation, climbing, false, 0.01);
        }
    }

    fn on_floor(camera: &Camera, ndc: Vec2) -> Vec3 {
        let ray = camera.ray(ndc);
        assert!(ray.z < 0.0, "it sees the sky");
        camera.eye - ray * (camera.eye.z / ray.z)
    }

    #[test]
    fn a_wider_view_shows_hardly_more() {
        for elevation in [30.0_f32, 35.0, 50.0, 70.0, 90.0].map(f32::to_radians) {
            for aspect in [0.5, 1.6, 2.4] {
                let usual =
                    Camera::new(Vec3::ZERO, FURTHEST * ALLOWANCE, elevation, CAMERA_YAW, aspect);
                for widest in [20.0_f32, 30.0, 40.0, 55.0, 70.0].map(f32::to_radians) {
                    let mut zoom = Zoom::default();
                    for _ in 0..12 {
                        run(&mut zoom, -1.0, Some(widest), elevation, 0.0);
                        let (size, fov) = (zoom.half_height, zoom.fov);
                        let camera =
                            Camera::wide(Vec3::ZERO, size, elevation, CAMERA_YAW, aspect, fov);
                        for corner in [(-1.0, 1.0), (1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)] {
                            let at = on_floor(&camera, vec2(corner.0, corner.1));
                            let ndc = usual.view_proj.project_point3(at);
                            let out = ndc.x.abs().max(ndc.y.abs());
                            assert!(out < 1.002, "{elevation} {aspect} {widest} {size}: {ndc}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn it_gets_wider_only_when_zoomed_out() {
        let (elevation, widest) = (50.0_f32.to_radians(), 40.0_f32.to_radians());
        let mut zoom = Zoom::default();
        run(&mut zoom, 0.0, Some(widest), elevation, 0.0);
        assert_eq!((zoom.half_height, zoom.fov), (USUAL, CAMERA_FOV));
        run(&mut zoom, -50.0, Some(widest), elevation, 0.0);
        assert!((zoom.fov - widest).abs() < 1e-3);
        assert!((zoom.half_height - 17.05).abs() < 0.1, "{}", zoom.half_height);
        run(&mut zoom, 0.0, Some(widest), elevation, 1.0);
        assert!((zoom.fov - CAMERA_FOV).abs() < 1e-3, "as usual while climbing");
        run(&mut zoom, -50.0, None, elevation, 0.0);
        assert!((zoom.fov - CAMERA_FOV).abs() < 1e-3);
        assert!((zoom.half_height - FURTHEST).abs() < 1e-2);
    }
}
