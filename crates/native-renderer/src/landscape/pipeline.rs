use super::{mesh::Vertex, DEPTH};
use wgpu as w;

pub(super) fn attachment(
    device: &w::Device,
    [width, height]: [u32; 2],
    format: w::TextureFormat,
    sample_count: u32,
    sampled: bool,
) -> w::TextureView {
    let mut usage = w::TextureUsages::RENDER_ATTACHMENT;
    if sampled {
        usage |= w::TextureUsages::TEXTURE_BINDING;
    }
    device
        .create_texture(&w::TextureDescriptor {
            label: Some("valley attachments"),
            size: w::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count,
            dimension: w::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
        .create_view(&Default::default())
}

pub(super) struct Pass {
    pub pipeline: w::RenderPipeline,
    pub bindings: w::BindGroup,
}

impl Pass {
    pub fn new(
        device: &w::Device,
        shader: &w::ShaderModule,
        uniform: &w::Buffer,
        format: w::TextureFormat,
        shadow: Option<&w::TextureView>,
    ) -> Self {
        let (vertex, fragment) = if shadow.is_some() {
            ("mirrored", Some("reflection"))
        } else {
            ("sunlight", None)
        };
        let pipeline = build(device, shader, format, vertex, fragment, 1);
        let bindings = bindings(device, &pipeline, uniform, shadow, None);
        Self { pipeline, bindings }
    }
}

pub(super) fn build(
    device: &w::Device,
    shader: &w::ShaderModule,
    format: w::TextureFormat,
    vertex: &str,
    fragment: Option<&str>,
    count: u32,
) -> w::RenderPipeline {
    let targets = [Some(w::ColorTargetState {
        format,
        blend: None,
        write_mask: w::ColorWrites::ALL,
    })];
    device.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: Some(vertex),
        layout: None,
        vertex: w::VertexState {
            module: shader,
            entry_point: Some(vertex),
            compilation_options: Default::default(),
            buffers: &[Some(w::VertexBufferLayout {
                array_stride: size_of::<Vertex>() as u64,
                step_mode: w::VertexStepMode::Vertex,
                attributes: &w::vertex_attr_array![
                    0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x2
                ],
            })],
        },
        fragment: fragment.map(|entry| w::FragmentState {
            module: shader,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        primitive: Default::default(),
        depth_stencil: Some(w::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(w::CompareFunction::Less),
            stencil: Default::default(),
            bias: if fragment.is_none() {
                w::DepthBiasState {
                    constant: 2,
                    slope_scale: 1.6,
                    clamp: 0.,
                }
            } else {
                Default::default()
            },
        }),
        multisample: w::MultisampleState {
            count,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

pub(super) fn bindings(
    device: &w::Device,
    pipeline: &w::RenderPipeline,
    uniform: &w::Buffer,
    shadow: Option<&w::TextureView>,
    mirror: Option<&w::TextureView>,
) -> w::BindGroup {
    let mut entries = vec![w::BindGroupEntry {
        binding: 0,
        resource: uniform.as_entire_binding(),
    }];
    let sampler = |compare| {
        device.create_sampler(&w::SamplerDescriptor {
            mag_filter: w::FilterMode::Linear,
            min_filter: w::FilterMode::Linear,
            compare,
            ..Default::default()
        })
    };
    let depth;
    let color;
    if let Some(view) = shadow {
        depth = sampler(Some(w::CompareFunction::LessEqual));
        entries.push(w::BindGroupEntry {
            binding: 1,
            resource: w::BindingResource::TextureView(view),
        });
        entries.push(w::BindGroupEntry {
            binding: 2,
            resource: w::BindingResource::Sampler(&depth),
        });
    }
    if let Some(view) = mirror {
        color = sampler(None);
        entries.push(w::BindGroupEntry {
            binding: 3,
            resource: w::BindingResource::TextureView(view),
        });
        entries.push(w::BindGroupEntry {
            binding: 4,
            resource: w::BindingResource::Sampler(&color),
        });
    }
    device.create_bind_group(&w::BindGroupDescriptor {
        label: Some("valley lighting"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    })
}
