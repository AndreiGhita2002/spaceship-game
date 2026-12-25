//! Cloudy 3D noise for the dust, made at startup so there is nothing to download.

use sim::Rng;

/// Points along each side.
pub const SIZE: usize = 64;

/// `SIZE` cubed values that tile in every direction and use the whole 0..=255 range.
pub fn cloud_noise() -> Vec<u8> {
    let mut rng = Rng(1);
    let mut sum = vec![0.0_f32; SIZE.pow(3)];
    for (cells, strength) in [(4, 1.0), (8, 0.5), (16, 0.25), (32, 0.125)] {
        add_octave(&mut sum, &mut rng, cells, strength);
    }
    let min = sum.iter().copied().fold(f32::MAX, f32::min);
    let max = sum.iter().copied().fold(f32::MIN, f32::max);
    sum.iter().map(|v| ((v - min) / (max - min) * 255.0).round() as u8).collect()
}

/// Adds random values on a grid of `cells` cubed, smoothly blended in between.
fn add_octave(sum: &mut [f32], rng: &mut Rng, cells: usize, strength: f32) {
    let grid: Vec<f32> = (0..cells.pow(3)).map(|_| rng.unit()).collect();
    // For each point along an axis: the grid lines on both sides, and how far between them it is.
    let axis: Vec<(usize, usize, f32)> = (0..SIZE)
        .map(|i| {
            let position = i as f32 * cells as f32 / SIZE as f32;
            let t = position.fract();
            let cell = position as usize;
            (cell, (cell + 1) % cells, t * t * (3.0 - 2.0 * t))
        })
        .collect();
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    for (i, value) in sum.iter_mut().enumerate() {
        let (x0, x1, tx) = axis[i % SIZE];
        let (y0, y1, ty) = axis[i / SIZE % SIZE];
        let (z0, z1, tz) = axis[i / SIZE / SIZE];
        let row = |y: usize, z: usize| {
            let start = (z * cells + y) * cells;
            mix(grid[start + x0], grid[start + x1], tx)
        };
        *value += strength
            * mix(mix(row(y0, z0), row(y1, z0), ty), mix(row(y0, z1), row(y1, z1), ty), tz);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_tiles_without_seams() {
        let noise = cloud_noise();
        let at = |x: usize, y: usize, z: usize| i32::from(noise[(z * SIZE + y) * SIZE + x]);
        // Steps across the edge should be no bigger than steps anywhere else.
        let biggest_step = |x0: usize, x1: usize| {
            (0..SIZE * SIZE)
                .map(|i| (i % SIZE, i / SIZE))
                .flat_map(|(a, b)| {
                    [
                        at(x0, a, b) - at(x1, a, b),
                        at(a, x0, b) - at(a, x1, b),
                        at(a, b, x0) - at(a, b, x1),
                    ]
                })
                .map(i32::abs)
                .max()
                .unwrap()
        };
        let inside = (1..SIZE).map(|x| biggest_step(x - 1, x)).max().unwrap();
        assert!(biggest_step(SIZE - 1, 0) <= inside);
    }
}
