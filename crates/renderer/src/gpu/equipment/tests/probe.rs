use super::*;
use crate::gpu::DEPTH;
use std::{env, fs, path::PathBuf, sync::mpsc, time::Duration};

pub(super) const COLOR: w::TextureFormat = w::TextureFormat::Rgba8UnormSrgb;
const SIZE: [u32; 2] = [768, 512];
const PLANE: usize = SIZE[0] as usize * SIZE[1] as usize * 4;
const CENTER: usize = PLANE / 2 + SIZE[0] as usize * 2;

#[derive(PartialEq)]
pub(super) struct Shot(Vec<u8>);

impl Shot {
    pub fn color_changes(&self, other: &Self) -> usize {
        self.0[..PLANE]
            .as_chunks::<4>()
            .0
            .iter()
            .zip(other.0[..PLANE].as_chunks::<4>().0)
            .filter(|(a, b)| a != b)
            .count()
    }

    pub fn same_depth(&self, other: &Self) -> bool {
        self.0[PLANE..] == other.0[PLANE..]
    }

    pub fn depth(&self) -> f32 {
        f32::from_le_bytes(self.0[PLANE + CENTER..][..4].try_into().unwrap())
    }

    pub fn rgb(&self) -> [u8; 3] {
        self.0[CENTER..][..3].try_into().unwrap()
    }

    pub fn covered(&self) -> usize {
        self.0[PLANE..]
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|d| **d != [0; 4])
            .count()
    }
}

pub(super) struct Probe {
    pub renderer: Renderer,
    out: PathBuf,
}

impl Probe {
    pub fn new() -> Result<Self> {
        let target = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .canonicalize()?;
        let root = PathBuf::from(env::var("EXA_M8G5_DIR")?).canonicalize()?;
        ensure!(root.starts_with(&target) && root != target);
        let out = root.join("equipment");
        fs::create_dir(&out)?;
        let name = env::var("EXA_R10_ADAPTER")?;
        ensure!(name == "AMD Radeon RX 7900 XTX");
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
                    && i.device_type == w::DeviceType::DiscreteGpu
            })
            .context("requested Vulkan hardware unavailable")?;
        eprintln!("out={out:?} {:?}", adapter.get_info());
        fs::write(
            out.join("adapter.txt"),
            format!("{:#?}", adapter.get_info()),
        )?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
        let renderer = Renderer::new(&device, &queue, Faults::watch(&device), COLOR)?;
        Ok(Self { renderer, out })
    }

    fn read(
        &self,
        bytes: u64,
        copy: impl FnOnce(&mut w::CommandEncoder, &w::Buffer) -> Result<()>,
    ) -> Result<Vec<u8>> {
        let r = &self.renderer;
        r.faults.check()?;
        let buffer = r.device.create_buffer(&w::BufferDescriptor {
            label: Some("industrial instance validation"),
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

    pub fn capture(&self, name: &str, camera: Camera) -> Result<Shot> {
        let r = &self.renderer;
        let [width, height] = SIZE;
        let size = w::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let target = |format| {
            r.device.create_texture(&w::TextureDescriptor {
                label: Some(name),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: w::TextureDimension::D2,
                format,
                usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let color = target(COLOR);
        let depth = target(DEPTH);
        let shot = Shot(self.read((PLANE * 2) as u64, |encoder, buffer| {
            let c = color.create_view(&Default::default());
            let d = depth.create_view(&Default::default());
            let (_, _, draws) = r.encode_with_equipment(encoder, &c, &d, camera, SIZE, 0.)?;
            let scene = &r.equipment.as_ref().unwrap().scene;
            ensure!(draws.solid_calls == scene.solid.batches.len());
            ensure!(draws.preview_calls == scene.preview.batches.len());
            eprintln!("{name} {draws:?}");
            for (texture, offset) in [(&color, 0), (&depth, PLANE as u64)] {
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
        })?);
        let (pixels, z) = shot.0.split_at(PLANE);
        fs::write(self.out.join(format!("{name}.depth-f32le")), z)?;
        let file = fs::File::create_new(self.out.join(format!("{name}.png")))?;
        let mut png = png::Encoder::new(file, width, height);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        png.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        let mut writer = png.write_header()?;
        writer.write_image_data(pixels)?;
        writer.finish()?;
        eprintln!(
            "{name} rgb={:?} depth={} covered={}",
            shot.rgb(),
            shot.depth(),
            shot.covered()
        );
        Ok(shot)
    }

    pub fn audit(&self, name: &str) -> Result<()> {
        let scene = &self.renderer.equipment.as_ref().unwrap().scene;
        for (layer, group) in [("devices", &scene.solid), ("overlay", &scene.preview)] {
            for (i, (mesh, batch)) in group.batches.iter().enumerate() {
                let expected: &[u8] = bytemuck::cast_slice(&batch.rows);
                let bytes = expected.len() as u64;
                let raw = self.read(bytes, |encoder, dst| {
                    encoder.copy_buffer_to_buffer(batch.buffer.as_ref().unwrap(), 0, dst, 0, bytes);
                    Ok(())
                })?;
                fs::write(self.out.join(format!("{name}-{layer}-{i}.bin")), &raw)?;
                eprintln!("{name}-{layer}-{i} {mesh:?} rows={}", batch.rows.len());
                ensure!(raw == expected, "GPU instance mismatch {mesh:?}");
            }
        }
        Ok(())
    }
}
