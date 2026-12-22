use super::*;
use batches::Row;

struct Geometry {
    vertices: w::Buffer,
    indices: w::Buffer,
    count: u32,
}

pub(super) struct Painter {
    uniform: w::Buffer,
    camera: w::BindGroup,
    srgb: bool,
    pub(super) detail: [f32; 2],
    geometry: HashMap<Mesh, Geometry>,
}

fn uniform_layout(device: &w::Device) -> w::BindGroupLayout {
    device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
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
    })
}

pub(in crate::gpu) const BUFFERS: [Option<w::VertexBufferLayout<'static>>; 2] = [
    Some(w::VertexBufferLayout {
        array_stride: 24,
        step_mode: w::VertexStepMode::Vertex,
        attributes: &w::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
    }),
    Some(w::VertexBufferLayout {
        array_stride: size_of::<Row>() as u64,
        step_mode: w::VertexStepMode::Instance,
        attributes: &w::vertex_attr_array![
            2 => Float32x4, 3 => Float32x4, 4 => Float32x4,
            5 => Float32x4, 6 => Float32x4, 7 => Float32x4,
            8 => Float32x4, 9 => Float32x4, 10 => Float32x4
        ],
    }),
];

pub(in crate::gpu) fn pipelines(
    device: &w::Device,
    format: w::TextureFormat,
    count: u32,
) -> [w::RenderPipeline; 2] {
    let group = uniform_layout(device);
    let shader = device.create_shader_module(w::ShaderModuleDescriptor {
        label: Some("equipment shading"),
        source: w::ShaderSource::Wgsl(
            concat!(
                include_str!("equipment.wgsl"),
                "\n",
                include_str!("../shadow.wgsl")
            )
            .into(),
        ),
    });
    let layout = device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
        bind_group_layouts: &[Some(&group), Some(&crate::gpu::shadow::layout(device))],
        ..Default::default()
    });
    let make = |solid: bool| {
        device.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some(if solid {
                "industrial equipment"
            } else {
                "placement preview"
            }),
            layout: Some(&layout),
            vertex: w::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &BUFFERS,
            },
            fragment: Some(w::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(w::ColorTargetState {
                    format,
                    blend: (!solid).then_some(w::BlendState::ALPHA_BLENDING),
                    write_mask: w::ColorWrites::ALL,
                })],
            }),
            primitive: w::PrimitiveState {
                cull_mode: Some(w::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(w::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(solid),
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

    [make(true), make(false)]
}

impl Painter {
    pub fn new(device: &w::Device, format: w::TextureFormat) -> Self {
        let group = uniform_layout(device);
        let uniform = device.create_buffer(&w::BufferDescriptor {
            label: Some("device camera"),
            size: size_of::<[f32; 36]>() as u64,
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
        Self {
            uniform,
            camera,
            srgb: format.has_srgb_suffix(),
            detail: [1.; 2],
            geometry: HashMap::new(),
        }
    }

    pub fn clear(&mut self) {
        self.geometry.clear();
    }

    pub fn upload(
        &mut self,
        device: &w::Device,
        queue: &w::Queue,
        faults: &Faults,
        lib: &Library,
        scene: &mut Scene,
        stats: &mut EquipmentUploads,
    ) -> Result<()> {
        self.geometry.retain(|key, _| {
            scene.solid.batches.contains_key(key) || scene.preview.batches.contains_key(key)
        });
        for layer in [&mut scene.solid, &mut scene.preview] {
            for (&key, batch) in &mut layer.batches {
                if batch.dirty.is_empty() {
                    continue;
                }
                faults.check()?;
                if let std::collections::hash_map::Entry::Vacant(entry) = self.geometry.entry(key) {
                    let (vertices, indices) = key.data(lib)?;
                    let data: Vec<_> = vertices.iter().map(|v| [v.position, v.normal]).collect();
                    let create = |usage, contents| {
                        device.create_buffer_init(&w::util::BufferInitDescriptor {
                            label: Some("shared industrial parts"),
                            contents,
                            usage,
                        })
                    };
                    entry.insert(Geometry {
                        vertices: create(B::VERTEX, bytemuck::cast_slice(&data)),
                        indices: create(B::INDEX, bytemuck::cast_slice(indices)),
                        count: indices.len().try_into()?,
                    });
                    stats.meshes += 1;
                    stats.mesh_bytes += data.len() * 24 + size_of_val(indices);
                }
                let stride = size_of::<Row>() as u64;
                let len = batch.rows.len();
                let grow = batch
                    .buffer
                    .as_ref()
                    .is_none_or(|b| b.size() < len as u64 * stride);
                if grow {
                    let size = len.next_power_of_two() as u64 * stride;
                    ensure!(
                        size <= device.limits().max_buffer_size,
                        "device instance batch too large"
                    );
                    batch.buffer = Some(device.create_buffer(&w::BufferDescriptor {
                        label: Some("industrial part instances"),
                        size,
                        usage: B::VERTEX | B::COPY_DST | B::COPY_SRC,
                        mapped_at_creation: false,
                    }));
                }
                let buffer = batch.buffer.as_ref().unwrap();
                let mut write = |start: usize, end: usize| -> Result<()> {
                    faults.check()?;
                    let bytes = bytemuck::cast_slice(&batch.rows[start..end]);
                    queue.write_buffer(buffer, start as u64 * stride, bytes);
                    stats.instance_bytes += bytes.len();
                    stats.writes += 1;
                    faults.check()
                };
                if grow {
                    write(0, len)?;
                    batch.dirty.clear();
                } else {
                    let mut dirty = std::mem::take(&mut batch.dirty).into_iter().peekable();
                    while let Some(start) = dirty.next() {
                        let mut end = start + 1;
                        while dirty.next_if_eq(&end).is_some() {
                            end += 1;
                        }
                        write(start, end)?;
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn layer(
        &self,
        pass: &mut w::RenderPass<'_>,
        layer: &Layer,
        pipeline: &w::RenderPipeline,
    ) -> (usize, usize) {
        if layer.batches.is_empty() {
            return (0, 0);
        }
        pass.set_pipeline(pipeline);
        let mut count = 0;
        for key in &layer.order {
            let batch = &layer.batches[key];
            let m = &self.geometry[key];
            pass.set_vertex_buffer(0, m.vertices.slice(..));
            pass.set_vertex_buffer(1, batch.buffer.as_ref().unwrap().slice(..));
            pass.set_index_buffer(m.indices.slice(..), w::IndexFormat::Uint32);
            pass.draw_indexed(0..m.count, 0, 0..batch.rows.len() as u32);
            count += batch.rows.len();
        }
        (layer.batches.len(), count)
    }

    pub fn draw(
        &self,
        pass: &mut w::RenderPass<'_>,
        queue: &w::Queue,
        p: &Projection,
        scene: &Scene,
        pipelines: &[w::RenderPipeline; 2],
        light: &[f32; 12],
    ) -> EquipmentDraws {
        let mut stats = EquipmentDraws::default();
        if scene.solid.batches.is_empty() && scene.preview.batches.is_empty() {
            return stats;
        }
        let mut camera = [0.; 36];
        camera[..16].copy_from_slice(&p.clip_from_relative.to_cols_array());
        camera[16..19].copy_from_slice(&p.eye.to_array());
        camera[19] = if self.srgb { 1. } else { 0. };
        camera[20..22].copy_from_slice(&self.detail);
        camera[24..].copy_from_slice(light);
        queue.write_buffer(&self.uniform, 0, bytemuck::cast_slice(&camera));
        pass.set_bind_group(0, &self.camera, &[]);
        let mut draw =
            |layer: &Layer, pipeline: &w::RenderPipeline| self.layer(pass, layer, pipeline);
        (stats.solid_calls, stats.solid_parts) = draw(&scene.solid, &pipelines[0]);
        (stats.preview_calls, stats.preview_parts) = draw(&scene.preview, &pipelines[1]);
        stats
    }
}
