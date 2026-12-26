//! Share device programs, keeping at most one set of multisampled attachments.
use super::{pipeline::Pipelines, Antialiasing, Renderer, DEPTH};
use anyhow::{ensure, Result};
use wgpu::{self as w, TextureUsages as Usage};

#[cfg(test)]
mod tests;

const EXTENDED: w::Features = w::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES;

/// Require support for all world attachments, with an sRGB display target.
pub fn msaa_features(adapter: &w::Adapter, format: w::TextureFormat) -> w::Features {
    if format.has_srgb_suffix()
        && adapter.features().contains(EXTENDED)
        && [super::tone::HDR, super::tone::DIFFUSE, DEPTH]
            .into_iter()
            .all(|f| {
                adapter
                    .get_texture_format_features(f)
                    .flags
                    .sample_count_supported(2)
            })
    {
        EXTENDED
    } else {
        w::Features::empty()
    }
}

pub(super) type Program = (std::sync::Arc<Pipelines>, w::RenderPipeline);

pub(super) struct Multisample {
    count: u32,
    size: [u32; 2],
    pub color: w::TextureView,
    pub diffuse: w::TextureView,
    pub depth: w::TextureView,
    pub scene: std::sync::Arc<Pipelines>,
    resolve: w::RenderPipeline,
    input: w::BindGroup,
}

fn resolver(device: &w::Device, count: u32) -> w::RenderPipeline {
    let shader = device.create_shader_module(w::include_wgsl!("msaa.wgsl"));
    device.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: Some("resolve nearest reverse depth"),
        layout: None,
        vertex: w::VertexState {
            module: &shader,
            entry_point: None,
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(w::FragmentState {
            module: &shader,
            entry_point: Some(if count == 2 { "nearest2" } else { "nearest4" }),
            compilation_options: Default::default(),
            targets: &[],
        }),
        primitive: Default::default(),
        depth_stencil: Some(w::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(w::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

impl Renderer {
    /// Build the supported programs before the first interactive frame. No color
    /// or depth surfaces are allocated until a multisampled world is drawn.
    pub fn prepare_msaa(&mut self) -> Result<()> {
        self.program(4)?;
        if self.device.features().contains(EXTENDED) {
            self.program(2)?;
        }
        Ok(())
    }

    fn program(&mut self, count: u32) -> Result<Program> {
        self.faults.check()?;
        let index = match count {
            4 => 0,
            2 if self.device.features().contains(EXTENDED) => 1,
            _ => anyhow::bail!("Unsupported MSAA count {count}"),
        };
        ensure!(
            matches!(
                self.format,
                w::TextureFormat::Rgba8UnormSrgb | w::TextureFormat::Bgra8UnormSrgb
            ),
            "MSAA requires an sRGB color target"
        );
        if let Some(program) = &self.programs[index] {
            return Ok(program.clone());
        }
        let scene = self.pipelines.multisampled(&self.device, count);
        self.faults.check()?;
        let resolve = resolver(&self.device, count);
        self.faults.check()?;
        let program = (std::sync::Arc::new(scene), resolve);
        self.programs[index] = Some(program.clone());
        Ok(program)
    }

    /// Call with 1, 2 or 4 before encoding a scene. For 2, request msaa_features at device creation.
    pub fn set_msaa(&mut self, count: u32, [width, height]: [u32; 2]) -> Result<()> {
        self.faults.check()?;
        if count == 1 {
            if matches!(self.aa, Antialiasing::Msaa(_)) {
                self.aa = Antialiasing::Off;
            }
            return Ok(());
        }
        if self
            .aa
            .msaa()
            .is_some_and(|m| m.count == count && m.size == [width, height])
        {
            return Ok(());
        }
        let limit = self.device.limits().max_texture_dimension_2d;
        ensure!(
            (1..=limit).contains(&width) && (1..=limit).contains(&height),
            "Invalid MSAA extent"
        );
        let (scene, resolve) = self.program(count)?;
        let device = &self.device;
        self.aa = Antialiasing::Off;
        let view = |format, usage| {
            device
                .create_texture(&w::TextureDescriptor {
                    label: Some("multisample scene"),
                    size: w::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: count,
                    dimension: w::TextureDimension::D2,
                    format,
                    usage: Usage::RENDER_ATTACHMENT | usage,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&Default::default())
        };
        let color = view(super::tone::HDR, Usage::empty());
        let diffuse = view(super::tone::DIFFUSE, Usage::empty());
        let depth = view(DEPTH, Usage::TEXTURE_BINDING);
        self.faults.check()?;
        let input = device.create_bind_group(&w::BindGroupDescriptor {
            label: Some("opaque multisample depth"),
            layout: &resolve.get_bind_group_layout(0),
            entries: &[w::BindGroupEntry {
                binding: 0,
                resource: w::BindingResource::TextureView(&depth),
            }],
        });
        self.faults.check()?;
        self.aa = Antialiasing::Msaa(Multisample {
            count,
            size: [width, height],
            color,
            diffuse,
            depth,
            scene,
            resolve,
            input,
        });
        Ok(())
    }
}

impl Multisample {
    pub fn validate(&self, color: &w::TextureView, depth: &w::TextureView) -> Result<()> {
        for view in [color, depth] {
            let texture = view.texture();
            ensure!(
                [texture.width(), texture.height()] == self.size && texture.sample_count() == 1,
                "MSAA resolve target mismatch"
            );
        }
        Ok(())
    }

    pub fn resolve_depth(&self, encoder: &mut w::CommandEncoder, output: &w::TextureView) {
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            label: Some("resolve reverse depth"),
            depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                view: output,
                depth_ops: Some(w::Operations {
                    load: w::LoadOp::Clear(0.),
                    store: w::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.resolve);
        pass.set_bind_group(0, &self.input, &[]);
        pass.draw(0..3, 0..1);
    }
}
