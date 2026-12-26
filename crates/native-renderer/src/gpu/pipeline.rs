use super::{Projection, DEPTH};
use crate::Packed;
use wgpu::{self as w, BufferUsages as B};

pub(super) const TERRAIN: [Option<w::VertexBufferLayout<'static>>; 1] =
    [Some(w::VertexBufferLayout {
        array_stride: size_of::<Packed>() as u64,
        step_mode: w::VertexStepMode::Vertex,
        attributes: &w::vertex_attr_array![
            0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x2,
            4 => Float32, 5 => Uint32, 6 => Uint32
        ],
    })];

pub(super) struct Pipelines {
    pub items: super::items::Pipeline,
    pub equipment: [w::RenderPipeline; 2],
    pub camera: w::BindGroup,
    pub sky: w::RenderPipeline,
    pub foliage: w::RenderPipeline,
    pub precipitation: w::RenderPipeline,
    roofs: w::Buffer,
    pub actors: w::RenderPipeline,
    pub particles: w::RenderPipeline,
    pub guides: w::RenderPipeline,
    pub solid: w::RenderPipeline,
    pub photo: w::RenderPipeline,
    pub optical: w::RenderPipeline,
    pub bed: w::BindGroupLayout,
    pub uniform: w::Buffer,
}

impl Pipelines {
    pub fn new(device: &w::Device, format: w::TextureFormat) -> Self {
        let roofs = device.create_buffer(&w::BufferDescriptor {
            label: Some("weather surface"),
            size: super::weather::BYTES,
            usage: B::STORAGE | B::COPY_DST,
            mapped_at_creation: false,
        });
        Self::build(device, format, 1, roofs)
    }

    // A renderer owns one roof grid revision, independent of the sample count.
    pub fn multisampled(&self, device: &w::Device, count: u32) -> Self {
        Self::build(device, super::tone::HDR, count, self.roofs.clone())
    }

    fn build(device: &w::Device, format: w::TextureFormat, count: u32, roofs: w::Buffer) -> Self {
        let shader = device.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("terrain and photo materials"),
            source: w::ShaderSource::Wgsl(
                concat!(
                    include_str!("camera.wgsl"),
                    "\n",
                    include_str!("terrain.wgsl"),
                    "\n",
                    include_str!("guides.wgsl"),
                    "\n",
                    include_str!("sky.wgsl"),
                    "\n",
                    include_str!("weather.wgsl"),
                    "\n",
                    include_str!("water.wgsl"),
                    "\n",
                    include_str!("material/surface.wgsl"),
                    "\n",
                    include_str!("material/light.wgsl"),
                    "\n",
                    include_str!("foliage/wind.wgsl"),
                    "\n",
                    include_str!("foliage.wgsl"),
                    "\n",
                    include_str!("shadow.wgsl")
                )
                .into(),
            ),
        });
        let group = device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                w::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: w::ShaderStages::VERTEX_FRAGMENT,
                    ty: w::BindingType::Buffer {
                        ty: w::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                w::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: w::ShaderStages::VERTEX_FRAGMENT,
                    ty: w::BindingType::Buffer {
                        ty: w::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let shadow = super::shadow::layout(device);
        let layout = device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            bind_group_layouts: &[Some(&group), Some(&shadow)],
            ..Default::default()
        });
        let bed = super::water::layout(device);
        let water_layout = device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            bind_group_layouts: &[Some(&group), Some(&shadow), Some(&bed)],
            ..Default::default()
        });
        let maps = super::material::layout(device);
        let photo_layout = device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            bind_group_layouts: &[Some(&group), Some(&shadow), Some(&maps)],
            ..Default::default()
        });
        let uniform = device.create_buffer(&w::BufferDescriptor {
            label: Some("terrain camera"),
            size: size_of::<[f32; 76]>() as u64,
            usage: B::UNIFORM | B::COPY_DST,
            mapped_at_creation: false,
        });
        let camera = device.create_bind_group(&w::BindGroupDescriptor {
            label: None,
            layout: &group,
            entries: &[
                w::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                w::BindGroupEntry {
                    binding: 1,
                    resource: roofs.as_entire_binding(),
                },
            ],
        });

        let pipeline = |entry: &str| {
            let sky = entry == "sky";
            let precipitation = entry == "precipitation";
            let guide = entry == "guide";
            let transparent = entry == "optical" || precipitation || guide;
            let foliage = entry == "foliage";
            let terrain = !sky && !precipitation && !foliage && !guide;
            let boxes = super::actors::buffers(true);
            device.create_render_pipeline(&w::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(if entry == "photo" {
                    &photo_layout
                } else if entry == "optical" {
                    &water_layout
                } else {
                    &layout
                }),
                vertex: w::VertexState {
                    module: &shader,
                    entry_point: Some(if sky {
                        "background"
                    } else if guide {
                        "guide_vertex"
                    } else if precipitation {
                        "drop_vertex"
                    } else if foliage {
                        "sprout"
                    } else {
                        "terrain"
                    }),
                    compilation_options: Default::default(),
                    buffers: if terrain {
                        &TERRAIN
                    } else if guide {
                        &boxes
                    } else if foliage {
                        &super::foliage::BUFFERS
                    } else {
                        &[]
                    },
                },
                fragment: Some(w::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &crate::gpu::tone::attachments(format, transparent),
                }),
                primitive: w::PrimitiveState {
                    // Use shared Mesh winding 021 and 032 so cross products point outward.
                    front_face: w::FrontFace::Ccw,
                    cull_mode: (terrain && !transparent).then_some(w::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(w::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(!sky && !transparent),
                    depth_compare: Some(w::CompareFunction::GreaterEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: w::MultisampleState {
                    count,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            camera,
            items: super::items::Pipeline::new(device, format, count),
            equipment: super::equipment::pipelines(device, format, count),
            sky: pipeline("sky"),
            foliage: pipeline("foliage"),
            precipitation: pipeline("precipitation"),
            roofs,
            actors: super::actors::pipeline(device, format, &layout, false, count),
            particles: super::actors::pipeline(device, format, &layout, true, count),
            guides: pipeline("guide"),
            solid: pipeline("solid"),
            photo: pipeline("photo"),
            optical: pipeline("optical"),
            bed,
            uniform,
        }
    }

    pub fn set_camera(
        &self,
        queue: &w::Queue,
        p: &Projection,
        material: u32,
        horizon: super::Horizon,
        lighting: &super::lighting::Lighting,
        weather: &super::weather::Weather,
    ) -> [u32; 3] {
        let mut data = [0.; 76];
        data[..16].copy_from_slice(&p.clip_from_relative.to_cols_array());
        data[16..32].copy_from_slice(&p.clip_from_relative.inverse().to_cols_array());
        data[32..35].copy_from_slice(&p.eye.to_array());
        data[36] = material as f32;
        data[37] = horizon as u8 as f32;
        data[38] = lighting.wind_seconds;
        data[40..52].copy_from_slice(&lighting.light);
        data[52..64].copy_from_slice(&lighting.sky);
        let counts = weather.prepare(queue, &self.roofs, p, &mut data[64..72]);
        data[72..].copy_from_slice(&lighting.water);
        queue.write_buffer(&self.uniform, 0, bytemuck::cast_slice(&data));
        counts
    }
}
