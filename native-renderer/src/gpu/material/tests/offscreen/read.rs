use super::*;
use crate::{gpu::DEPTH, Projection};
use std::sync::mpsc;

const SIZE: [u32; 2] = [1024, 512];
const PLANE: usize = (SIZE[0] * SIZE[1] * 4) as usize;

pub(super) struct Shot {
    pub color: Vec<u8>,
    pub depth: Vec<u8>,
}

impl Shot {
    pub fn compare(&self, other: &Self, name: &str, threshold: u8) -> usize {
        assert!(self.depth == other.depth, "{name} changed occlusion");
        let mut count = 0;
        let mut sum = 0usize;
        let pixels = self.color.as_chunks::<4>().0;
        for (a, b) in pixels.iter().zip(other.color.as_chunks::<4>().0) {
            let delta = (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap();
            count += usize::from(delta > threshold);
            sum += delta as usize;
        }
        eprintln!(
            "{name} depth_equal=true max_channel_gt_{threshold}={count} mean_max={:.4}",
            sum as f64 / (PLANE / 4) as f64
        );
        count
    }

    pub fn depth_at(&self, x: usize, y: usize) -> f32 {
        let offset = (y * SIZE[0] as usize + x) * 4;
        f32::from_le_bytes(self.depth[offset..][..4].try_into().unwrap())
    }

    pub fn rgb(&self, x: usize, y: usize) -> &[u8] {
        &self.color[(y * SIZE[0] as usize + x) * 4..][..3]
    }
}

pub(super) struct Gallery {
    pub buffer: w::Buffer,
    pub count: u32,
}

impl Gallery {
    // Replace only the ticket source. Use production camera, vertices, opaque pipeline and material bindings.
    pub(super) fn draw(
        &self,
        r: &Renderer,
        encoder: &mut w::CommandEncoder,
        p: &Projection,
        color: &w::TextureView,
        depth: &w::TextureView,
    ) -> Result<()> {
        let pipes = &r.pipelines;
        let scene = r.tone.target(&r.device, color)?;
        pipes.set_camera(
            &r.queue,
            p,
            r.material.options.bits(),
            r.active_horizon(),
            &r.lighting,
            &r.weather,
        );
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view: &scene.view,
                resolve_target: None,
                depth_slice: None,
                ops: w::Operations {
                    load: w::LoadOp::Clear(w::Color::BLACK),
                    store: w::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(w::Operations {
                    load: w::LoadOp::Clear(0.),
                    store: w::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, &pipes.camera, &[]);
        pass.set_bind_group(1, &r.shadows.group, &[]);
        pass.set_pipeline(&pipes.sky);
        pass.draw(0..3, 0..1);
        r.material.bind(&mut pass, pipes);
        pass.set_vertex_buffer(0, self.buffer.slice(..));
        pass.draw(0..self.count, 0..1);
        drop(pass);
        r.tone.resolve(encoder, &scene, color);
        Ok(())
    }
}

pub(super) fn capture(
    r: &Renderer,
    out: &Path,
    scene: Option<&Gallery>,
    camera: Camera,
    name: &str,
) -> Result<Shot> {
    r.faults.check()?;
    let size = w::Extent3d {
        width: SIZE[0],
        height: SIZE[1],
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
    let cv = color.create_view(&Default::default());
    let dv = depth.create_view(&Default::default());
    let mut encoder = r.device.create_command_encoder(&Default::default());
    if let Some(gallery) = scene {
        gallery.draw(r, &mut encoder, &Projection::new(camera, SIZE)?, &cv, &dv)?;
    } else {
        let (draws, items) = r.encode_with_items(&mut encoder, &cv, &dv, camera, SIZE, 0.)?;
        ensure!(draws.solid > 0 && items.drops == 1);
        let photo = r.materials_ready() && r.material.options.enabled;
        ensure!(draws.photo == if photo { draws.solid } else { 0 });
        eprintln!("{name} {draws:?} {items:?}");
    }
    let buffer = r.device.create_buffer(&w::BufferDescriptor {
        label: Some("offscreen surface validation"),
        size: (PLANE * 2) as u64,
        usage: w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    for (texture, offset) in [(&color, 0), (&depth, PLANE as u64)] {
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            w::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: w::TexelCopyBufferLayout {
                    offset,
                    bytes_per_row: Some(SIZE[0] * 4),
                    rows_per_image: None,
                },
            },
            size,
        );
    }
    r.faults.check()?;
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
    let bytes = buffer.slice(..).get_mapped_range()?;
    let shot = Shot {
        color: bytes[..PLANE].to_vec(),
        depth: bytes[PLANE..].to_vec(),
    };
    drop(bytes);
    buffer.unmap();
    fs::write(out.join(format!("{name}.depth-f32le")), &shot.depth)?;
    let file = fs::File::create_new(out.join(format!("{name}.png")))?;
    let mut png = png::Encoder::new(file, SIZE[0], SIZE[1]);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    let mut writer = png.write_header()?;
    writer.write_image_data(&shot.color)?;
    writer.finish()?;
    let depths = shot.depth.as_chunks::<4>().0;
    ensure!(depths
        .iter()
        .all(|&d| (0.0..=1.0).contains(&f32::from_le_bytes(d))));
    eprintln!("{name} camera={camera:?} center={:?}", shot.rgb(512, 256));
    Ok(shot)
}
