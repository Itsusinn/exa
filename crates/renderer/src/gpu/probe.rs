//! Shared test-only, single-submission Vulkan readback for opaque and depth comparisons.
use super::{w, Faults, Renderer, B, DEPTH};
use anyhow::{ensure, Context, Result};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

pub(crate) const COLOR: w::TextureFormat = w::TextureFormat::Rgba8UnormSrgb;

pub(crate) fn open(key: &str, folder: &str) -> Result<(Renderer, PathBuf)> {
    open_with(key, folder, w::Features::empty())
}

pub(super) fn open_with(
    key: &str,
    folder: &str,
    required_features: w::Features,
) -> Result<(Renderer, PathBuf)> {
    open_adapter(key, folder, required_features, |info| {
        info.name == "AMD Radeon RX 7900 XTX" && info.device_type == w::DeviceType::DiscreteGpu
    })
}

// Functional image checks can run independently of the reference benchmark adapter.
pub(crate) fn open_images(key: &str, folder: &str) -> Result<(Renderer, PathBuf)> {
    open_adapter(key, folder, w::Features::empty(), |info| {
        matches!(
            info.device_type,
            w::DeviceType::DiscreteGpu | w::DeviceType::IntegratedGpu
        )
    })
}

fn open_adapter(
    key: &str,
    folder: &str,
    required_features: w::Features,
    accept: impl Fn(&w::AdapterInfo) -> bool,
) -> Result<(Renderer, PathBuf)> {
    let target = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .canonicalize()?;
    let root = PathBuf::from(env::var(key)?).canonicalize()?;
    ensure!(root.starts_with(&target) && root != target);
    let out = root.join(folder);
    fs::create_dir(&out)?;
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
            i.backend == w::Backend::Vulkan && i.name == name && accept(&i)
        })
        .context("requested Vulkan hardware unavailable")?;
    eprintln!("out={out:?} {:?}", adapter.get_info());
    fs::write(
        out.join("adapter.txt"),
        format!("{:#?}", adapter.get_info()),
    )?;
    if required_features.contains(w::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES) {
        ensure!(
            !super::msaa_features(adapter, COLOR).is_empty(),
            "Native two-sample MSAA unavailable"
        );
    }
    ensure!(
        adapter.features().contains(required_features),
        "Missing probe features: {required_features:?}"
    );
    let (device, queue) = pollster::block_on(adapter.request_device(&w::DeviceDescriptor {
        required_features,
        ..Default::default()
    }))?;
    let renderer = Renderer::new(&device, &queue, Faults::watch(&device), COLOR)?;

    Ok((renderer, out))
}

pub(crate) fn roaming(renderer: &mut Renderer, out: &Path) -> Result<super::Controller> {
    use super::Controller;
    use crate::materials::Maps;
    use exa_client_runtime::{
        input::Mode,
        settings::{self, Startup},
    };
    use std::time::Instant;

    let start = Startup::resolve(["--fov", "72"], out, Some(out), |k| {
        (k == "EXA_SAVE_PATH").then(|| out.join("world.bin").into_os_string())
    })?;
    let (mut game, _) = Controller::open(&start, Mode::Virtual)?;
    ensure!(game.set_identity_path(out.join("identity")));
    let _ = game.start(&start, settings::Mode::Demo)?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let _ = game.tick(1. / 60.);
        if renderer.update(&mut game)?.near_current() == 128 {
            break;
        }
        ensure!(Instant::now() < deadline, "Roaming terrain timeout");
        std::thread::sleep(Duration::from_millis(1));
    }
    let mut ground = crate::ground::Ground::default();
    ground.update(&game.frame().render());
    ensure!(renderer.update_items(&ground, 0.)?.drop_writes == 1);
    ensure!(renderer.install_materials(&Maps::load()?)?);
    Ok(game)
}

pub(crate) fn settle_light(r: &mut Renderer, camera: super::Camera) -> Result<()> {
    let volume = r.indirect.as_mut().context("missing probe volume")?;
    for _ in 0..40 {
        let mut encoder = r.device.create_command_encoder(&Default::default());
        volume.encode(&r.queue, &mut encoder, camera.eye.into(), &r.lighting.light);
        ensure!(r.queue.submit([encoder.finish()]).is_some());
    }
    let (stats, _) = r.diffuse(true);
    ensure!(stats.active && stats.blend == 1.);
    r.faults.check()
}

pub(super) fn settle(
    r: &mut Renderer,
    cam: super::Camera,
    mut log: impl std::io::Write,
) -> Result<()> {
    let start = std::time::Instant::now();
    let mut uploaded = 0;
    for index in 1..=513 {
        r.foliage
            .prepare(&r.queue, &r.terrain, cam.eye.into(), r.material.options);
        let stats = r.foliage.residency();
        ensure!(stats.uploads <= 6 && stats.batches <= 512 && stats.instances <= 16384);
        uploaded += stats.uploads;
        if stats.uploads > 0 {
            ensure!(r.queue.submit([]).is_some());
        }
        if stats.pending == 0 {
            writeln!(
                log,
                "settled frames={index} uploads={uploaded} time={:?} {stats:?}",
                start.elapsed()
            )?;
            return r.faults.check();
        }
        ensure!(stats.uploads > 0);
    }
    anyhow::bail!("Vegetation queue did not converge")
}

pub(crate) struct Reader {
    device: w::Device,
    queue: w::Queue,
    faults: Faults,
}

impl Reader {
    pub fn new(r: &Renderer) -> Self {
        Self {
            device: r.device.clone(),
            queue: r.queue.clone(),
            faults: r.faults.clone(),
        }
    }

    pub fn read(
        &self,
        bytes: u64,
        copy: impl FnOnce(&mut w::CommandEncoder, &w::Buffer) -> Result<()>,
    ) -> Result<Vec<u8>> {
        let r = self;
        r.faults.check()?;
        let buffer = r.device.create_buffer(&w::BufferDescriptor {
            label: Some("offscreen validation"),
            size: bytes,
            usage: B::COPY_DST | B::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = r.device.create_command_encoder(&Default::default());
        copy(&mut encoder, &buffer)?;
        let submission = r.queue.submit([encoder.finish()]);
        r.faults.check()?;
        ensure!(submission.is_some());
        let (tx, rx) = mpsc::channel();
        buffer.slice(..).map_async(w::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        let status = r.device.poll(w::PollType::Wait {
            submission_index: submission,
            timeout: Some(Duration::from_secs(30)),
        });
        r.faults.check()?;
        status?;
        rx.try_recv()??;
        let data = buffer.slice(..).get_mapped_range()?.to_vec();
        buffer.unmap();
        Ok(data)
    }

    pub fn capture(
        &self,
        out: &Path,
        name: &str,
        [width, height]: [u32; 2],
        encode: impl FnOnce(&mut w::CommandEncoder, &w::TextureView, &w::TextureView) -> Result<()>,
    ) -> Result<Vec<u8>> {
        ensure!(width.is_multiple_of(64) && width > 0 && height > 0);
        let plane = (width * height * 4) as usize;
        let size = w::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let target = |format| {
            self.device.create_texture(&w::TextureDescriptor {
                label: Some(name),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: w::TextureDimension::D2,
                format,
                usage: w::TextureUsages::RENDER_ATTACHMENT
                    | w::TextureUsages::COPY_SRC
                    | w::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let color = target(COLOR);
        let depth = target(DEPTH);
        let shot = self.read((plane * 2) as u64, |encoder, buffer| {
            let c = color.create_view(&Default::default());
            let d = depth.create_view(&Default::default());

            encode(encoder, &c, &d)?;
            for (texture, offset) in [(&color, 0), (&depth, plane as u64)] {
                encoder.copy_texture_to_buffer(
                    texture.as_image_copy(),
                    w::TexelCopyBufferInfo {
                        buffer,
                        layout: w::TexelCopyBufferLayout {
                            offset,
                            bytes_per_row: Some(width * 4),
                            rows_per_image: None,
                        },
                    },
                    size,
                );
            }
            Ok(())
        })?;
        let (pixels, z) = shot.split_at(plane);
        fs::write(out.join(format!("{name}.depth-f32le")), z)?;
        let file = fs::File::create_new(out.join(format!("{name}.png")))?;
        let mut png = png::Encoder::new(file, width, height);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        png.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        let mut writer = png.write_header()?;
        writer.write_image_data(pixels)?;
        writer.finish()?;

        Ok(shot)
    }
}
