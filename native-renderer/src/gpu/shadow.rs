//! One shared reversed-depth array for all world pipelines, independent of MSAA.
use super::{equipment, pipeline::TERRAIN, Renderer, DEPTH};
use anyhow::{ensure, Result};
use exa_native_client::settings::Shadow;
use glam::Vec3;
use projection::splits;
pub(super) use projection::Cascade;
use wgpu::{self as w, BufferUsages as B};

mod projection;
#[cfg(test)]
mod tests;

#[derive(Default, Debug)]
pub struct ShadowDraws {
    pub layers: u32,
    pub resolution: u32,
    pub terrain: [usize; 4],
    pub machines: [usize; 4],
    pub figures: [usize; 4],
    pub items: [usize; 4],
    pub foliage: [usize; 4],
}

pub(super) struct Map {
    level: Option<Shadow>,
    resolution: u32,
    pub group: w::BindGroup,
    uniform: w::Buffer,
    layers: Vec<Layer>,
    array: w::TextureView,
    sampler: w::Sampler,
    linear: w::Sampler,
}

struct Layer {
    depth: w::TextureView,
    uniform: w::Buffer,
    group: w::BindGroup,
}

pub(super) struct Caster {
    layout: w::BindGroupLayout,
    terrain: w::RenderPipeline,
    machine: w::RenderPipeline,
    actor: w::RenderPipeline,
    item: w::RenderPipeline,
    leaves: w::RenderPipeline,
}

fn uniform(device: &w::Device, count: u64) -> w::Buffer {
    device.create_buffer(&w::BufferDescriptor {
        label: Some("shadow projection"),
        size: count * 4,
        usage: B::UNIFORM | B::COPY_DST,
        mapped_at_creation: false,
    })
}

fn entry(binding: u32, ty: w::BindingType) -> w::BindGroupLayoutEntry {
    w::BindGroupLayoutEntry {
        binding,
        visibility: w::ShaderStages::FRAGMENT,
        ty,
        count: None,
    }
}

const UNIFORM: w::BindingType = w::BindingType::Buffer {
    ty: w::BufferBindingType::Uniform,
    has_dynamic_offset: false,
    min_binding_size: None,
};

pub(super) fn layout(device: &w::Device) -> w::BindGroupLayout {
    device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
        label: Some("world lighting"),
        entries: &[
            entry(0, UNIFORM),
            entry(
                1,
                w::BindingType::Texture {
                    sample_type: w::TextureSampleType::Depth,
                    view_dimension: w::TextureViewDimension::D2Array,
                    multisampled: false,
                },
            ),
            entry(
                2,
                w::BindingType::Sampler(w::SamplerBindingType::Comparison),
            ),
            entry(
                3,
                w::BindingType::Texture {
                    sample_type: w::TextureSampleType::Float { filterable: true },
                    view_dimension: w::TextureViewDimension::D3,
                    multisampled: false,
                },
            ),
            entry(4, w::BindingType::Sampler(w::SamplerBindingType::Filtering)),
        ],
    })
}

impl Caster {
    pub fn new(device: &w::Device, items: &w::BindGroupLayout) -> Self {
        let group = device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("light camera"),
            entries: &[w::BindGroupLayoutEntry {
                visibility: w::ShaderStages::VERTEX,
                ..entry(0, UNIFORM)
            }],
        });
        let layout = device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            bind_group_layouts: &[Some(&group)],
            ..Default::default()
        });
        let item_layout = device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            bind_group_layouts: &[Some(&group), Some(items)],
            ..Default::default()
        });
        let shader = device.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("shadow casters"),
            source: w::ShaderSource::Wgsl(
                concat!(
                    include_str!("items/placement.wgsl"),
                    "\n",
                    include_str!("foliage/wind.wgsl"),
                    "\n",
                    include_str!("shadow/cast.wgsl")
                )
                .into(),
            ),
        });
        let make = |layout: &w::PipelineLayout,
                    name: &str,
                    buffers: &[Option<w::VertexBufferLayout<'_>>]| {
            device.create_render_pipeline(&w::RenderPipelineDescriptor {
                label: Some(name),
                layout: Some(layout),
                vertex: w::VertexState {
                    module: &shader,
                    entry_point: Some(name),
                    compilation_options: Default::default(),
                    buffers,
                },
                fragment: None,
                primitive: w::PrimitiveState {
                    cull_mode: (name != "leaves").then_some(w::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(w::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(w::CompareFunction::Greater),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            layout: group,
            terrain: make(&layout, "terrain", &TERRAIN),
            machine: make(&layout, "machine", &equipment::BUFFERS),
            actor: make(&layout, "actor", &super::actors::buffers(false)),
            item: make(&item_layout, "item", &super::items::BUFFERS),
            leaves: make(&layout, "leaves", &super::foliage::BUFFERS),
        }
    }
}

fn dimension(level: Option<Shadow>) -> u32 {
    match level {
        None => 1,
        Some(Shadow::Low | Shadow::Medium) => 1024,
        Some(Shadow::High) => 1536,
        Some(Shadow::Ultra) => 2048,
    }
}

impl Map {
    pub fn new(device: &w::Device, caster: &Caster, level: Option<Shadow>) -> Self {
        let resolution = dimension(level);
        let count = level.map_or(0, |s| u32::from(s.cascades().0));
        // A zeroed uniform and a single dummy texel keep the same bind group layout when disabled.
        let texture = device.create_texture(&w::TextureDescriptor {
            label: Some("directional shadows"),
            size: w::Extent3d {
                width: resolution,
                height: resolution,
                depth_or_array_layers: count.max(1),
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: DEPTH,
            usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let array = texture.create_view(&w::TextureViewDescriptor {
            dimension: Some(w::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let sampler = device.create_sampler(&w::SamplerDescriptor {
            mag_filter: w::FilterMode::Linear,
            min_filter: w::FilterMode::Linear,
            compare: Some(w::CompareFunction::GreaterEqual),
            ..Default::default()
        });
        let layers = (0..count)
            .map(|i| {
                let depth = texture.create_view(&w::TextureViewDescriptor {
                    dimension: Some(w::TextureViewDimension::D2),
                    base_array_layer: i,
                    array_layer_count: Some(1),
                    ..Default::default()
                });
                let uniform = uniform(device, 24);
                let group = device.create_bind_group(&w::BindGroupDescriptor {
                    label: Some("cascade view"),
                    layout: &caster.layout,
                    entries: &[w::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    }],
                });
                Layer {
                    depth,
                    uniform,
                    group,
                }
            })
            .collect();
        let uniform = uniform(device, 76);
        let linear = device.create_sampler(&w::SamplerDescriptor {
            mag_filter: w::FilterMode::Linear,
            min_filter: w::FilterMode::Linear,
            ..Default::default()
        });
        let group = receiver(
            device,
            &uniform,
            &array,
            &sampler,
            &linear,
            &super::indirect::texture(device, 1),
        );
        Self {
            level,
            resolution,
            uniform,
            group,
            layers,
            array,
            sampler,
            linear,
        }
    }

    pub fn enabled(&self) -> bool {
        self.level.is_some()
    }

    pub fn receiver(&self, device: &w::Device, map: &w::TextureView) -> w::BindGroup {
        receiver(
            device,
            &self.uniform,
            &self.array,
            &self.sampler,
            &self.linear,
            map,
        )
    }
}

fn receiver(
    device: &w::Device,
    uniform: &w::Buffer,
    array: &w::TextureView,
    sampler: &w::Sampler,
    linear: &w::Sampler,
    probes: &w::TextureView,
) -> w::BindGroup {
    device.create_bind_group(&w::BindGroupDescriptor {
        label: Some("shadow receivers"),
        layout: &layout(device),
        entries: &[
            w::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            },
            w::BindGroupEntry {
                binding: 1,
                resource: w::BindingResource::TextureView(array),
            },
            w::BindGroupEntry {
                binding: 2,
                resource: w::BindingResource::Sampler(sampler),
            },
            w::BindGroupEntry {
                binding: 3,
                resource: w::BindingResource::TextureView(probes),
            },
            w::BindGroupEntry {
                binding: 4,
                resource: w::BindingResource::Sampler(linear),
            },
        ],
    })
}

impl Renderer {
    /// Choose a world shadow range. Release the array when returning to the main menu.
    pub fn set_shadows(&mut self, level: Option<Shadow>) -> Result<()> {
        self.faults.check()?;
        if self.shadows.level != level {
            ensure!(
                dimension(level) <= self.device.limits().max_texture_dimension_2d,
                "Shadow map exceeds the device texture limit"
            );
            self.shadows = Map::new(&self.device, &self.caster, level);
            if let Some(v) = &mut self.indirect {
                v.rebind(&self.device, &self.shadows);
            }
            self.faults.check()?;
        }
        Ok(())
    }

    pub(super) fn outer_cascade(&self, eye: Vec3) -> Option<Cascade> {
        let level = self.shadows.level?;
        Some(Cascade::new(
            eye,
            Vec3::from_slice(&self.lighting.light),
            f32::from(level.distance()),
            self.shadows.resolution,
        ))
    }

    pub(super) fn cast_shadows(
        &self,
        enc: &mut w::CommandEncoder,
        eye: Vec3,
        objects: Option<&super::Objects>,
    ) -> ShadowDraws {
        let map = &self.shadows;
        let Some(level) = map.level else {
            return ShadowDraws::default();
        };
        let mut stats = ShadowDraws {
            layers: map.layers.len() as u32,
            resolution: map.resolution,
            ..Default::default()
        };
        let radii = splits(level);
        let sun = Vec3::from_slice(&self.lighting.light);
        let mut data = [0.; 76];
        data[75] = self.diffuse(objects.is_some_and(|o| o.actors)).0.blend;
        data[64..68].copy_from_slice(&radii);
        data[72..75].copy_from_slice(&[
            f32::from(level.distance()),
            stats.layers as f32,
            1. / map.resolution as f32,
        ]);
        for (i, layer) in map.layers.iter().enumerate() {
            let c = Cascade::new(eye, sun, radii[i], map.resolution);
            let mut camera = [0.; 24];
            camera[..16].copy_from_slice(&c.clip.to_cols_array());
            camera[16..19].copy_from_slice(&eye.to_array());
            camera[20] = self.lighting.wind_seconds;
            camera[21] = f32::from(self.material.options.v4);
            data[16 * i..16 * (i + 1)].copy_from_slice(&camera[..16]);
            data[68 + i] = c.pitch;
            self.queue
                .write_buffer(&layer.uniform, 0, bytemuck::cast_slice(&camera));
            let mut pass = enc.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("directional shadow cascade"),
                depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                    view: &layer.depth,
                    depth_ops: Some(w::Operations {
                        load: w::LoadOp::Clear(0.),
                        store: w::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&self.caster.terrain);
            pass.set_bind_group(0, &layer.group, &[]);
            for s in self.terrain.surfaces() {
                if let exa_native_client::terrain::Ticket::Far { tile, .. } = s.ticket {
                    #[cfg(test)]
                    if self.near_only {
                        continue;
                    }
                    if tile.stride != 1 {
                        continue;
                    }
                }
                if !s.solid.is_empty() && c.overlaps(eye, s.bounds) {
                    pass.set_vertex_buffer(0, s.buffer.slice(..));
                    pass.draw(s.solid, 0..1);
                    stats.terrain[i] += 1;
                }
            }
            if let Some(o) = objects {
                if let Some(state) = self.equipment.as_ref().filter(|_| o.industrial) {
                    stats.machines[i] = state.cast(&mut pass, &self.caster.machine);
                }
                if o.actors {
                    stats.foliage[i] = self
                        .foliage
                        .draw(&mut pass, &self.caster.leaves, |b| c.overlaps(eye, b))
                        .calls;
                    stats.figures[i] = self.figures.cast(&mut pass, &self.caster.actor);
                }
                #[cfg(test)]
                if self.omit_item_shadows {
                    continue;
                }
                stats.items[i] = self.items.draw(&mut pass, &self.caster.item, 1).calls;
            }
        }
        self.queue
            .write_buffer(&map.uniform, 0, bytemuck::cast_slice(&data));
        stats
    }
}
