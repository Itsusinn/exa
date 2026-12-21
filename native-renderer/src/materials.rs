//! Prepare terrain materials offline from embedded assets. Preserve top-down JPEG row order.
use anyhow::{ensure, Context, Result};
use jpeg_decoder::{Decoder, PixelFormat};

mod granular;
mod mip;
#[cfg(test)]
mod tests;

const SIDE: usize = 1024;

struct Source {
    name: &'static str,
    bytes: &'static [u8],
}

macro_rules! source {
    ($file:expr) => {
        Source {
            name: $file,
            bytes: include_bytes!(concat!("../../godot/materials/textures/", $file)),
        }
    };
}

macro_rules! layer {
    ($asset:literal) => {
        [
            source!(concat!($asset, "_diff_1k.jpg")),
            source!(concat!($asset, "_nor_gl_1k.jpg")),
            source!(concat!($asset, "_rough_1k.jpg")),
        ]
    };
}

static LAYERS: [[Source; 3]; 4] = [
    layer!("weathered_brown_planks"),
    layer!("stone_brick_wall_001"),
    layer!("leafy_grass"),
    layer!("bark_brown_02"),
];

/// Plank, stone brick, grass and bark. Tightly packed rows from 1024 squared to one texel.
pub struct Maps {
    /// Opaque RGBA8 sRGB diffuse colour.
    pub color: [Vec<Vec<u8>>; 4],
    /// Linear RGBA8 UNORM with OpenGL tangent normals in RGB and roughness in alpha.
    pub surface: [Vec<Vec<u8>>; 4],
    /// Tileable linear RGBA8 grain normals from 512 squared to one texel with alpha 255.
    pub granular: Vec<Vec<u8>>,
}

impl Maps {
    /// Decode once in the background outside the draw loop. Release after upload.
    pub fn load() -> Result<Self> {
        let mut color: [_; 4] = Default::default();
        let mut surface: [_; 4] = Default::default();
        let srgb = mip::Srgb::new();
        for (i, [diffuse, normal, rough]) in LAYERS.iter().enumerate() {
            let rgba = opaque(&diffuse.decode(false)?);
            color[i] = mip::chain(rgba, SIDE, |block| srgb.average(block));
            let rgba = pack(&normal.decode(false)?, &rough.decode(true)?);
            surface[i] = mip::chain(rgba, SIDE, mip::surface);
        }
        Ok(Self {
            color,
            surface,
            granular: granular::build(),
        })
    }
}

impl Source {
    fn decode(&self, roughness: bool) -> Result<Vec<u8>> {
        decode(self.bytes, roughness)
            .with_context(|| format!("material decoding failed for {}", self.name))
    }
}

fn decode(bytes: &[u8], roughness: bool) -> Result<Vec<u8>> {
    ensure!(bytes.len() <= 2 * 1024 * 1024, "JPEG exceeds 2 MiB");
    ensure!(bytes.ends_with(&[0xff, 0xd9]), "missing JPEG end marker");
    let mut decoder = Decoder::new(bytes);
    decoder.set_max_decoding_buffer_size(SIDE * SIDE * 3);
    decoder.read_info()?;
    let info = decoder.info().context("missing JPEG image information")?;
    ensure!(
        (info.width as usize, info.height as usize) == (SIDE, SIDE),
        "expected {SIDE}x{SIDE}, got {}x{}",
        info.width,
        info.height
    );
    let channels = match info.pixel_format {
        PixelFormat::RGB24 => 3,
        PixelFormat::L8 if roughness => 1,
        other => anyhow::bail!("unsupported pixel format {other:?}"),
    };
    let pixels = decoder.decode()?;
    ensure!(
        pixels.len() == SIDE * SIDE * channels,
        "unexpected decoded JPEG length"
    );
    Ok(pixels)
}

fn opaque(rgb: &[u8]) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(rgb.len() / 3 * 4);
    for p in rgb.as_chunks::<3>().0 {
        rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
    }
    rgba
}

fn pack(normals: &[u8], roughness: &[u8]) -> Vec<u8> {
    // Bark is greyscale. Other roughness maps use the red channel as in voxel.gdshader.
    let stride = roughness.len() / (normals.len() / 3);
    let mut rgba = Vec::with_capacity(normals.len() / 3 * 4);
    let rough = roughness.iter().step_by(stride);
    for (n, &r) in normals.as_chunks::<3>().0.iter().zip(rough) {
        let [x, y, z] = n.map(|c| c as f32 - 127.5);
        rgba.extend_from_slice(&mip::normal(x, y, z, r));
    }
    rgba
}
