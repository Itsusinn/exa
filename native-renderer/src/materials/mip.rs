//! Read only 2x2 blocks from the preceding level. All inputs are power-of-two squares.
type Block<'a> = [&'a [u8; 4]; 4];

pub(super) fn chain(
    base: Vec<u8>,
    mut side: usize,
    filter: impl Fn(Block<'_>) -> [u8; 4],
) -> Vec<Vec<u8>> {
    debug_assert!(side.is_power_of_two() && base.len() == side * side * 4);
    let mut levels = vec![base];
    while side > 1 {
        let mut next = Vec::with_capacity(side * side);
        let pixels = levels.last().unwrap().as_chunks::<4>().0;
        for pair in pixels.chunks_exact(2 * side) {
            let (top, bottom) = pair.split_at(side);
            let upper = top.as_chunks::<2>().0;
            let lower = bottom.as_chunks::<2>().0;
            for ([a, b], [c, d]) in upper.iter().zip(lower) {
                next.extend_from_slice(&filter([a, b, c, d]));
            }
        }
        levels.push(next);
        side /= 2;
    }
    levels
}

// Use 16-bit linear intermediates to reduce shadow quantization. Compute powers only during table creation.
pub(super) struct Srgb {
    linear: [u32; 256],
    encoded: Vec<u8>,
}

impl Srgb {
    pub(super) fn new() -> Self {
        let linear = std::array::from_fn(|i| {
            let c = i as f32 / 255.0;
            let l = if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            };
            (l * 65535.0).round() as u32
        });
        let encoded = (0..=65535)
            .map(|i| {
                let l = i as f32 / 65535.0;
                let c = if l <= 0.0031308 {
                    l * 12.92
                } else {
                    1.055 * l.powf(1.0 / 2.4) - 0.055
                };
                (c * 255.0).round() as u8
            })
            .collect();
        Self { linear, encoded }
    }

    pub(super) fn average(&self, [a, b, c, d]: Block<'_>) -> [u8; 4] {
        let channel = |i: usize| {
            let sum = self.linear[a[i] as usize]
                + self.linear[b[i] as usize]
                + self.linear[c[i] as usize]
                + self.linear[d[i] as usize];
            self.encoded[((sum + 2) / 4) as usize]
        };
        [channel(0), channel(1), channel(2), 255]
    }
}

pub(super) fn surface([a, b, c, d]: Block<'_>) -> [u8; 4] {
    let sum = |i: usize| a[i] as u16 + b[i] as u16 + c[i] as u16 + d[i] as u16;
    let axis = |i| sum(i) as f32 * 0.25 - 127.5;
    normal(axis(0), axis(1), axis(2), ((sum(3) + 2) / 4) as u8)
}

pub(super) fn normal(x: f32, y: f32, z: f32, alpha: u8) -> [u8; 4] {
    // Opposing normals leave at most half a code value of rounding error per axis.
    let squared = x * x + y * y + z * z;
    if squared <= 0.75 {
        return [128, 128, 255, alpha];
    }
    let scale = 127.5 / squared.sqrt();
    let encode = |v: f32| (v * scale + 128.0) as u8;
    [encode(x), encode(y), encode(z), alpha]
}
