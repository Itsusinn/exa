//! Exercise the desktop scene-to-UI handoff without a surface or native input.
use anyhow::{ensure, Context as _, Result};
use exa_native_renderer::gpu::{Faults, Renderer, DEPTH};
use exa_native_ui::{egui, painter::Painter, theme};
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use wgpu::{self as w, TextureUsages as Usage};

mod menu;
mod station;
#[path = "readback/transfer.rs"]
mod transfer;

const SIZE: [u32; 2] = [1280, 800];
const FORMAT: w::TextureFormat = w::TextureFormat::Bgra8UnormSrgb;

struct Screen {
    device: w::Device,
    queue: w::Queue,
    faults: Faults,
    scene: w::Texture,
    color: w::Texture,
    depth: w::TextureView,
    ctx: egui::Context,
    painter: Painter,
    renderer: Renderer,
    out: PathBuf,
}

impl Screen {
    fn open(out: PathBuf) -> Result<Self> {
        let ctx = egui::Context::default();
        theme::fonts::install_windows(&ctx)?;
        let name = env::var("EXA_R10_ADAPTER")?;
        let instance = w::Instance::new(w::InstanceDescriptor {
            backends: w::Backends::VULKAN,
            ..w::InstanceDescriptor::new_without_display_handle()
        });
        let adapters = pollster::block_on(instance.enumerate_adapters(w::Backends::VULKAN));
        let adapter = adapters
            .iter()
            .find(|a| {
                let i = a.get_info();
                i.backend == w::Backend::Vulkan
                    && i.name == name
                    && matches!(
                        i.device_type,
                        w::DeviceType::IntegratedGpu | w::DeviceType::DiscreteGpu
                    )
            })
            .context("Requested Vulkan hardware unavailable")?;
        fs::write(
            out.join("adapter.txt"),
            format!("{:#?}", adapter.get_info()),
        )?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
        let faults = Faults::watch(&device);
        let target = |format, usage| {
            device.create_texture(&w::TextureDescriptor {
                label: Some("Desktop offscreen check"),
                size: w::Extent3d {
                    width: SIZE[0],
                    height: SIZE[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: w::TextureDimension::D2,
                format,
                usage: Usage::RENDER_ATTACHMENT | usage,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let scene = target(FORMAT, Usage::COPY_SRC);
        let color = target(FORMAT, Usage::COPY_SRC | Usage::COPY_DST);
        let depth = target(DEPTH, Usage::TEXTURE_BINDING).create_view(&Default::default());
        let renderer = Renderer::new(&device, &queue, faults.clone(), FORMAT)?;
        let painter = Painter::new(&device, &queue);
        faults.check()?;
        Ok(Self {
            device,
            queue,
            faults,
            scene,
            color,
            depth,
            ctx,
            painter,
            renderer,
            out,
        })
    }

    fn capture(
        &self,
        mut encoder: w::CommandEncoder,
        texture: &w::Texture,
        name: &str,
    ) -> Result<Vec<u8>> {
        self.faults.check()?;
        let copy = transfer::Readback::encode(&self.device, &mut encoder, texture)?;
        ensure!(copy.size() == SIZE);
        let submission = self
            .queue
            .submit([encoder.finish()])
            .context("Submission failed")?;
        let pixels = copy.pixels(
            &self.device,
            submission,
            Instant::now() + Duration::from_secs(10),
        )?;
        self.faults.check()?;
        let file = fs::File::create_new(self.out.join(format!("{name}.png")))?;
        let mut png = png::Encoder::new(file, SIZE[0], SIZE[1]);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        png.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        let mut writer = png.write_header()?;
        writer.write_image_data(&pixels)?;
        writer.finish()?;
        Ok(pixels)
    }
}

fn directory(key: &str, child: &str) -> Result<PathBuf> {
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .canonicalize()?;
    let root =
        PathBuf::from(env::var_os(key).context("Missing isolated output path")?).canonicalize()?;
    ensure!(root != target && root.starts_with(&target));
    let out = root.join(child);
    fs::create_dir(&out)?;
    Ok(out)
}
