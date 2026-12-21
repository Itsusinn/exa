//! 离线准备地形材质。只读仓库内嵌的原件，按 JPEG 从上到下的行序交接。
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

/// 木板、石砖、草地、树皮。每层从 1024² 到 1²，行间没有填充。
pub struct Maps {
    /// RGBA8 sRGB 漫反射，始终不透明。
    pub color: [Vec<Vec<u8>>; 4],
    /// RGBA8 线性 UNORM，RGB 是 OpenGL 切线法线，A 是粗糙度。
    pub surface: [Vec<Vec<u8>>; 4],
    /// 512² 到 1²，线性 RGBA8 可平铺颗粒法线，A 恒为 255。
    pub granular: Vec<Vec<u8>>,
}

impl Maps {
    /// 由宿主在后台调用一次，上传后即可释放。不要在绘制循环中解码。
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
        decode(self.bytes, roughness).with_context(|| format!("材质解码失败 {}", self.name))
    }
}

fn decode(bytes: &[u8], roughness: bool) -> Result<Vec<u8>> {
    ensure!(bytes.len() <= 2 * 1024 * 1024, "JPEG 文件超过 2 MiB");
    ensure!(bytes.ends_with(&[0xff, 0xd9]), "JPEG 缺少结束标记");
    let mut decoder = Decoder::new(bytes);
    decoder.set_max_decoding_buffer_size(SIDE * SIDE * 3);
    decoder.read_info()?;
    let info = decoder.info().context("JPEG 缺少图像信息")?;
    ensure!(
        (info.width as usize, info.height as usize) == (SIDE, SIDE),
        "需要 {SIDE}×{SIDE}，实际 {}×{}",
        info.width,
        info.height
    );
    let channels = match info.pixel_format {
        PixelFormat::RGB24 => 3,
        PixelFormat::L8 if roughness => 1,
        other => anyhow::bail!("不支持的像素格式 {other:?}"),
    };
    let pixels = decoder.decode()?;
    ensure!(pixels.len() == SIDE * SIDE * channels, "JPEG 解码长度异常");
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
    // 树皮是灰度图。其余粗糙度图沿用 voxel.gdshader 的红通道。
    let stride = roughness.len() / (normals.len() / 3);
    let mut rgba = Vec::with_capacity(normals.len() / 3 * 4);
    let rough = roughness.iter().step_by(stride);
    for (n, &r) in normals.as_chunks::<3>().0.iter().zip(rough) {
        let [x, y, z] = n.map(|c| c as f32 - 127.5);
        rgba.extend_from_slice(&mip::normal(x, y, z, r));
    }
    rgba
}
