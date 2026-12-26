//! Approximate granular_normal.tres with periodic value noise instead of FastNoiseLite and wrap gradient samples.
use super::mip;

const SIDE: usize = 512;
const SEED: u32 = 731;
const STRENGTH: f32 = 12.0;

pub(super) fn build() -> Vec<Vec<u8>> {
    let heights: Vec<_> = (0..SIDE * SIDE)
        .map(|i| height(i % SIDE, i / SIDE))
        .collect();
    let mut pixels = Vec::with_capacity(SIDE * SIDE * 4);
    for y in 0..SIDE {
        for x in 0..SIDE {
            pixels.extend_from_slice(&gradient(&heights, x, y));
        }
    }
    mip::chain(pixels, SIDE, mip::surface)
}

fn gradient(heights: &[f32], x: usize, y: usize) -> [u8; 4] {
    let at = |x: usize, y: usize| heights[(y % SIDE) * SIDE + x % SIDE];
    // Image rows increase downward and positive OpenGL normal green points up.
    let dx = at(x + 1, y) - at(x + SIDE - 1, y);
    let dy = at(x, y + 1) - at(x, y + SIDE - 1);
    mip::normal(-dx * STRENGTH * 0.5, dy * STRENGTH * 0.5, 1.0, 255)
}

fn height(x: usize, y: usize) -> f32 {
    // Round 0.08 times 512 to 41 cells and wrap each of the three layers independently.
    let x = (x % SIDE) as f32 / SIDE as f32;
    let y = (y % SIDE) as f32 / SIDE as f32;
    (noise(x, y, 41) + 0.5 * noise(x, y, 82) + 0.25 * noise(x, y, 164)) / 1.75
}

fn noise(x: f32, y: f32, period: u32) -> f32 {
    let axis = |coord: f32| {
        let p = coord * period as f32;
        let i = p as u32;
        let t = p - i as f32;
        (i, (i + 1) % period, t * t * (3.0 - 2.0 * t))
    };
    let (x0, x1, u) = axis(x);
    let (y0, y1, v) = axis(y);
    let sample = |x: u32, y: u32| {
        let mut h = SEED ^ (period << 16) ^ (y << 8) ^ x;
        h = (h ^ (h >> 16)).wrapping_mul(0x7feb_352d);
        h = (h ^ (h >> 15)).wrapping_mul(0x846c_a68b);
        (h ^ (h >> 16)) as f32 / u32::MAX as f32
    };
    let row = |y| sample(x0, y) * (1.0 - u) + sample(x1, y) * u;
    row(y0) * (1.0 - v) + row(y1) * v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn periodic_height_and_wrapped_opengl_gradient() {
        for i in 0..SIDE {
            assert_eq!(height(5, i), height(SIDE + 5, i));
            assert_eq!(height(i, 0), height(i, SIDE));
            for period in [41, 82, 164] {
                let t = i as f32 / SIDE as f32;
                let last = (SIDE - 1) as f32 / SIDE as f32;
                // The final pixel neighbours the first without duplicating a row. Smooth interpolation bounds the difference by 3t².
                let limit = 3.0 * (period as f32 / SIDE as f32).powi(2);
                assert!((noise(last, t, period) - noise(0.0, t, period)).abs() <= limit);
                assert!((noise(t, last, period) - noise(t, 0.0, period)).abs() <= limit);
            }
        }
        let mut heights = vec![0.0; SIDE * SIDE];
        heights[SIDE - 1] = 1.0;
        heights[(SIDE - 1) * SIDE] = 0.5;
        let n = gradient(&heights, 0, 0);
        assert!(n[0] > 128 && n[1] < 128 && n[2] > 128);
        assert_eq!(n, gradient(&heights, SIDE, SIDE));
    }
}
