//! Sample opaque reverse depth while keeping it attached read-only for rejection.
use super::{pipeline::Pipelines, Renderer, DEPTH};
use anyhow::{ensure, Result};
use wgpu as w;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) enum Surface {
    // Keep support for callers that own a render-only depth attachment.
    #[default]
    Simple,
    Opaque,
    Optical(w::TextureView, w::BindGroup),
}

impl Surface {
    pub(super) fn binding(&self, depth: &w::TextureView) -> Result<Option<&w::BindGroup>> {
        if let Self::Optical(view, binding) = self {
            ensure!(
                view == depth,
                "Water depth attachment changed before encoding"
            );
            return Ok(Some(binding));
        }
        Ok(None)
    }
}

pub(super) fn layout(device: &w::Device) -> w::BindGroupLayout {
    device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
        label: Some("opaque water bed"),
        entries: &[w::BindGroupLayoutEntry {
            binding: 4,
            visibility: w::ShaderStages::FRAGMENT,
            ty: w::BindingType::Texture {
                sample_type: w::TextureSampleType::Depth,
                view_dimension: w::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }],
    })
}

impl Renderer {
    /// Configure after publishing weather and before encoding. None selects the opaque block fallback.
    pub fn set_water_surface(&mut self, view: Option<&w::TextureView>, seconds: f64) -> Result<()> {
        let Some(depth) = view else {
            self.water = Surface::Opaque;
            return Ok(());
        };
        ensure!(seconds.is_finite() && seconds >= 0., "Invalid wave time");
        self.lighting.water[0] = (seconds % 3600.) as f32;
        if matches!(&self.water, Surface::Optical(current, _) if current == depth) {
            return Ok(());
        }
        let texture = depth.texture();
        ensure!(
            texture.format() == DEPTH
                && texture.sample_count() == 1
                && texture.usage().contains(
                    w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::RENDER_ATTACHMENT
                ),
            "Water requires sampleable single-sample scene depth"
        );
        let binding = self.device.create_bind_group(&w::BindGroupDescriptor {
            label: Some("current scene depth"),
            layout: &self.pipelines.bed,
            entries: &[w::BindGroupEntry {
                binding: 4,
                resource: w::BindingResource::TextureView(depth),
            }],
        });
        self.faults.check()?;
        self.water = Surface::Optical(depth.clone(), binding);
        Ok(())
    }
}

pub(super) fn begin<'a>(
    encoder: &'a mut w::CommandEncoder,
    color: &w::TextureView,
    depth: &w::TextureView,
    resolve_target: Option<&w::TextureView>,
    pipes: &Pipelines,
    binding: &w::BindGroup,
) -> w::RenderPass<'a> {
    let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
        label: Some("optical water and precipitation"),
        color_attachments: &[Some(w::RenderPassColorAttachment {
            view: color,
            resolve_target,
            depth_slice: None,
            ops: w::Operations {
                load: w::LoadOp::Load,
                store: if resolve_target.is_some() {
                    w::StoreOp::Discard
                } else {
                    w::StoreOp::Store
                },
            },
        })],
        depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: None,
            stencil_ops: None,
        }),
        ..Default::default()
    });
    pass.set_pipeline(&pipes.optical);
    pass.set_bind_group(0, &pipes.camera, &[]);
    pass.set_bind_group(1, binding, &[]);
    pass
}
