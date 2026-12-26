use super::{Mesh, Probe, DEPTH, HEIGHT, WIDTH};
use anyhow::{ensure, Result};
use egui::{Context, FullOutput};
use std::fs;
use wgpu as w;

impl Probe {
    pub(super) fn capture_world(
        &mut self,
        ctx: &Context,
        frame: &mut FullOutput,
        mesh: &Mesh,
        name: &str,
        format: w::TextureFormat,
        wall: f32,
    ) -> Result<Vec<u8>> {
        self.check()?;
        let device = self.painter.device.clone();
        let size = w::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        };
        let texture = |format| {
            device.create_texture(&w::TextureDescriptor {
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
        let color = texture(format);
        let depth = texture(DEPTH);
        let view = color.create_view(&Default::default());
        let z = depth.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        drop(encoder.begin_render_pass(&w::RenderPassDescriptor {
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: w::Operations {
                    load: w::LoadOp::Clear(w::Color::BLUE),
                    store: w::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                view: &z,
                depth_ops: Some(w::Operations {
                    load: w::LoadOp::Clear(wall),
                    store: w::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        }));
        let glyphs = self
            .painter
            .paint_with_world(ctx, frame, &mut encoder, &view, &z, mesh)?;
        self.check()?;
        ensure!(glyphs * 6 == mesh.indices().len());
        ensure!(frame.shapes.is_empty() && frame.textures_delta.is_empty());
        let rgba = self.readback(encoder, name, &color, Some((&depth, wall)))?;
        let changed = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| **p != [0, 0, 255, 255])
            .count();
        let scale = frame.pixels_per_point;
        let report = format!("{format:?} {WIDTH}×{HEIGHT} scale={scale} glyphs={glyphs} pixels={changed} depth={wall}");
        fs::write(self.out.join(format!("{name}.txt")), report)?;
        self.check()?;
        Ok(rgba)
    }
}
