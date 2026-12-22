//! Keep world lighting linear through transparency and multisample resolve.
//! The post-processing and UI passes consume the resulting display-referred color.
use super::w;
use anyhow::{ensure, Result};
use std::sync::Mutex;

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) use tests::reference;

pub(super) const HDR: w::TextureFormat = w::TextureFormat::Rgba16Float;

pub(super) const DIFFUSE: w::TextureFormat = w::TextureFormat::Rgba8Unorm;

pub(super) fn attachments(
    format: w::TextureFormat,
    blend: bool,
) -> [Option<w::ColorTargetState>; 2] {
    [format, DIFFUSE].map(|format| {
        Some(w::ColorTargetState {
            format,
            blend: blend.then_some(w::BlendState::ALPHA_BLENDING),
            write_mask: w::ColorWrites::ALL,
        })
    })
}

pub(super) struct Tone {
    trace: w::RenderPipeline,
    glossy: w::RenderPipeline,
    contacts: w::RenderPipeline,
    pipeline: w::RenderPipeline,
    cached: Mutex<Option<Target>>,
}

#[derive(Clone)]
pub(super) struct Target {
    pub view: w::TextureView,
    diffuse: w::TextureView,
    inputs: Option<(w::TextureView, w::Buffer)>,
    trace: Option<(w::TextureView, w::BindGroup)>,
    group: w::BindGroup,
    size: [u32; 2],
}

impl Target {
    pub fn colors<'a>(
        &'a self,
        ms: Option<&'a super::msaa::Multisample>,
        resume: bool,
        finish: bool,
    ) -> [Option<w::RenderPassColorAttachment<'a>>; 2] {
        let views = [&self.view, &self.diffuse];
        let draw = ms.map_or(views, |m| [&m.color, &m.diffuse]);
        std::array::from_fn(|i| {
            let resolve = ms.is_some() && (finish || self.trace.is_some());
            Some(w::RenderPassColorAttachment {
                view: draw[i],
                resolve_target: resolve.then_some(views[i]),
                depth_slice: None,
                ops: w::Operations {
                    load: if resume {
                        w::LoadOp::Load
                    } else {
                        w::LoadOp::Clear(w::Color::BLACK)
                    },
                    store: if resolve && finish {
                        w::StoreOp::Discard
                    } else {
                        w::StoreOp::Store
                    },
                },
            })
        })
    }
}

impl Tone {
    pub fn new(device: &w::Device, format: w::TextureFormat) -> Self {
        let shader = device.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("world color mapping"),
            source: w::ShaderSource::Wgsl(
                concat!(
                    include_str!("tone.wgsl"),
                    "\n",
                    include_str!("camera.wgsl"),
                    "\n",
                    include_str!("sky.wgsl"),
                    "\n",
                    include_str!("tone/contact.wgsl"),
                    "\n",
                    include_str!("tone/reflection.wgsl")
                )
                .into(),
            ),
        });
        let make = |entry, format: w::TextureFormat| {
            device.create_render_pipeline(&w::RenderPipelineDescriptor {
                label: Some("fixed exposure"),
                layout: None,
                vertex: w::VertexState {
                    module: &shader,
                    entry_point: Some("triangle"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(w::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let hardware = format.has_srgb_suffix();
        Self {
            trace: make("reflection", HDR),
            glossy: make(
                if hardware {
                    "hardware_glossy"
                } else {
                    "manual_glossy"
                },
                format,
            ),
            pipeline: make(
                if hardware {
                    "hardware_srgb"
                } else {
                    "manual_srgb"
                },
                format,
            ),
            contacts: make(
                if hardware {
                    "hardware_contacts"
                } else {
                    "manual_contacts"
                },
                format,
            ),
            cached: Mutex::default(),
        }
    }

    pub fn clear(&mut self) {
        self.cached = Mutex::default();
    }

    // Only allocation and handle cloning use the lock. Encoding never holds it.
    pub fn target(
        &self,
        device: &w::Device,
        output: &w::TextureView,
        inputs: Option<(&w::TextureView, &w::Buffer, bool)>,
    ) -> Result<Target> {
        let t = output.texture();
        let size = [t.width(), t.height()];
        ensure!(
            t.sample_count() == 1,
            "Expected single-sample display target"
        );
        let mut slot = self
            .cached
            .lock()
            .map_err(|_| anyhow::anyhow!("Scene target lock poisoned"))?;
        let current = slot.as_ref().filter(|v| v.size == size);
        if let Some(target) =
            current.filter(|v| v.inputs.as_ref().map(|(a, b)| (a, b, v.trace.is_some())) == inputs)
        {
            return Ok(target.clone());
        }
        let usage = w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING;
        #[cfg(test)]
        let usage = usage | w::TextureUsages::COPY_SRC;
        let texture = |format, label, size: [u32; 2]| {
            device
                .create_texture(&w::TextureDescriptor {
                    label: Some(label),
                    size: w::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: w::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&Default::default())
        };
        let (view, diffuse) = current.map_or_else(
            || {
                (
                    texture(HDR, "world radiance", size),
                    texture(DIFFUSE, "ambient diffuse", size),
                )
            },
            |v| (v.view.clone(), v.diffuse.clone()),
        );
        let mut entries = vec![w::BindGroupEntry {
            binding: 0,
            resource: w::BindingResource::TextureView(&view),
        }];
        let mut trace = None;
        let pipeline = if let Some((depth, camera, reflect)) = inputs {
            entries.extend([
                w::BindGroupEntry {
                    binding: 1,
                    resource: w::BindingResource::TextureView(&diffuse),
                },
                w::BindGroupEntry {
                    binding: 2,
                    resource: w::BindingResource::TextureView(depth),
                },
                w::BindGroupEntry {
                    binding: 3,
                    resource: camera.as_entire_binding(),
                },
            ]);
            if reflect {
                let group = device.create_bind_group(&w::BindGroupDescriptor {
                    label: Some("opaque radiance and depth"),
                    layout: &self.trace.get_bind_group_layout(0),
                    entries: &entries,
                });
                let half = current.and_then(|v| v.trace.as_ref()).map_or_else(
                    || texture(HDR, "screen reflections", size.map(|s| s.div_ceil(2))),
                    |(view, _)| view.clone(),
                );
                let (view, _) = trace.insert((half, group));
                entries.push(w::BindGroupEntry {
                    binding: 4,
                    resource: w::BindingResource::TextureView(view),
                });
                &self.glossy
            } else {
                &self.contacts
            }
        } else {
            &self.pipeline
        };
        let group = device.create_bind_group(&w::BindGroupDescriptor {
            label: Some("radiance input"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let target = Target {
            view,
            diffuse,
            inputs: inputs.map(|(d, c, _)| (d.clone(), c.clone())),
            trace,
            group,
            size,
        };
        *slot = Some(target.clone());
        Ok(target)
    }

    pub fn trace(&self, encoder: &mut w::CommandEncoder, target: &Target) {
        let Some((view, group)) = &target.trace else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            label: Some("trace opaque reflections"),
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: w::Operations {
                    load: w::LoadOp::Clear(w::Color::TRANSPARENT),
                    store: w::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.trace);
        pass.set_bind_group(0, group, &[]);
        pass.draw(0..3, 0..1);
    }

    pub fn resolve(
        &self,
        encoder: &mut w::CommandEncoder,
        source: &Target,
        output: &w::TextureView,
    ) {
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            label: Some("world color mapping"),
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view: output,
                resolve_target: None,
                depth_slice: None,
                ops: w::Operations {
                    load: w::LoadOp::Clear(w::Color::BLACK),
                    store: w::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(if source.trace.is_some() {
            &self.glossy
        } else if source.inputs.is_some() {
            &self.contacts
        } else {
            &self.pipeline
        });
        pass.set_bind_group(0, &source.group, &[]);
        pass.draw(0..3, 0..1);
    }
}
