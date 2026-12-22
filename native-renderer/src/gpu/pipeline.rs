use super::{Projection, DEPTH};
use crate::Packed;
use wgpu::{self as w, BufferUsages as B};

pub(super) struct Pipelines {
    pub camera: w::BindGroup,
    pub sky: w::RenderPipeline,
    pub actors: w::RenderPipeline,
    pub particles: w::RenderPipeline,
    pub solid: w::RenderPipeline,
    pub photo: w::RenderPipeline,
    pub water: w::RenderPipeline,
    uniform: w::Buffer,
    srgb: bool,
}

impl Pipelines {
    pub fn new(device: &w::Device, format: w::TextureFormat) -> Self {
        let shader = device.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("terrain and photo materials"),
            source: w::ShaderSource::Wgsl(
                concat!(
                    include_str!("terrain.wgsl"),
                    "\n",
                    include_str!("sky.wgsl"),
                    "\n",
                    include_str!("material/surface.wgsl"),
                    "\n",
                    include_str!("material/light.wgsl")
                )
                .into(),
            ),
        });
        let group = device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: None,
            entries: &[w::BindGroupLayoutEntry {
                binding: 0,
                visibility: w::ShaderStages::VERTEX_FRAGMENT,
                ty: w::BindingType::Buffer {
                    ty: w::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            bind_group_layouts: &[Some(&group)],
            ..Default::default()
        });
        let maps = super::material::layout(device);
        let photo_layout = device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            bind_group_layouts: &[Some(&group), Some(&maps)],
            ..Default::default()
        });
        let uniform = device.create_buffer(&w::BufferDescriptor {
            label: Some("terrain camera"),
            size: size_of::<[f32; 64]>() as u64,
            usage: B::UNIFORM | B::COPY_DST,
            mapped_at_creation: false,
        });
        let camera = device.create_bind_group(&w::BindGroupDescriptor {
            label: None,
            layout: &group,
            entries: &[w::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let buffers = [Some(w::VertexBufferLayout {
            array_stride: size_of::<Packed>() as u64,
            step_mode: w::VertexStepMode::Vertex,
            attributes: &w::vertex_attr_array![
                0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x2,
                4 => Float32, 5 => Uint32, 6 => Uint32
            ],
        })];
        let pipeline = |entry: &str| {
            let sky = entry == "sky";
            let water = entry == "water";
            device.create_render_pipeline(&w::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(if entry == "photo" {
                    &photo_layout
                } else {
                    &layout
                }),
                vertex: w::VertexState {
                    module: &shader,
                    entry_point: Some(if sky { "background" } else { "terrain" }),
                    compilation_options: Default::default(),
                    buffers: if sky { &[] } else { &buffers },
                },
                fragment: Some(w::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(w::ColorTargetState {
                        format,
                        blend: water.then_some(w::BlendState::ALPHA_BLENDING),
                        write_mask: w::ColorWrites::ALL,
                    })],
                }),
                primitive: w::PrimitiveState {
                    // Use shared Mesh winding 021 and 032 so cross products point outward.
                    front_face: w::FrontFace::Ccw,
                    cull_mode: (!sky && !water).then_some(w::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(w::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(!sky && !water),
                    depth_compare: Some(w::CompareFunction::GreaterEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            camera,
            sky: pipeline("sky"),
            actors: super::actors::pipeline(device, format, &layout, false),
            particles: super::actors::pipeline(device, format, &layout, true),
            solid: pipeline("solid"),
            photo: pipeline("photo"),
            water: pipeline("water"),
            uniform,
            srgb: format.has_srgb_suffix(),
        }
    }

    pub fn set_camera(
        &self,
        queue: &w::Queue,
        p: &Projection,
        material: u32,
        horizon: super::Horizon,
        lighting: &super::lighting::Lighting,
    ) {
        let mut data = [0.; 64];
        data[..16].copy_from_slice(&p.clip_from_relative.to_cols_array());
        data[16..32].copy_from_slice(&p.clip_from_relative.inverse().to_cols_array());
        data[32..35].copy_from_slice(&p.eye.to_array());
        data[35] = if self.srgb { 1. } else { 0. };
        data[36] = material as f32;
        data[37] = horizon as u8 as f32;
        data[40..52].copy_from_slice(&lighting.light);
        data[52..].copy_from_slice(&lighting.sky);
        queue.write_buffer(&self.uniform, 0, bytemuck::cast_slice(&data));
    }
}
