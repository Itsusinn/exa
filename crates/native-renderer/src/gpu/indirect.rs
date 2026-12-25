//! Camera-local diffuse irradiance. Reproject in integer cells, never in screen space.
use super::{shadow, Frame, Renderer};
use anyhow::Result;
use exa_native_client::{Controller, Flow};
use glam::{IVec3, Vec3};
use wgpu::{self as w, BufferUsages as B, TextureUsages as T};
mod cache;
#[cfg(test)]
mod tests;

const EDGE: u32 = 48;
const TRANSITION: u32 = 36;

#[derive(Debug, Default, Clone, Copy)]
pub struct IndirectDraws {
    pub active: bool,
    pub frame: u32,
    pub uploads: usize,
    pub blend: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Destination {
    // Input scope also changes on blur and panel switches within the same world.
    key: (u32, u64, Option<u64>),
    feet: Vec3,
}

impl Destination {
    pub fn read(game: &Controller) -> Option<Self> {
        let f = game.frame();
        (f.flow == Flow::World && f.world.ready && (f.demo || f.connected)).then(|| Self {
            key: (f.world.player_id, f.generation, f.frontier_source),
            feet: f.world.body.position.into(),
        })
    }
    fn follows(self, last: Self) -> bool {
        self.key == last.key && self.feet.distance_squared(last.feet) < 256.
    }
}

pub(super) struct Volume {
    pipeline: w::ComputePipeline,
    params: w::Buffer,
    blocks: w::Buffer,
    maps: [w::TextureView; 2],
    integrate: [w::BindGroup; 2],
    receivers: [w::BindGroup; 2],
    cache: cache::Cache,
    destination: Option<Destination>,
    ready: bool,
    center: Option<IVec3>,
    read: usize,
    stats: IndirectDraws,
}

pub(super) fn texture(device: &w::Device, edge: u32) -> w::TextureView {
    device
        .create_texture(&w::TextureDescriptor {
            label: Some("diffuse probe volume"),
            size: w::Extent3d {
                width: edge,
                height: edge,
                depth_or_array_layers: edge,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D3,
            format: w::TextureFormat::Rgba16Float,
            usage: T::STORAGE_BINDING
                | T::TEXTURE_BINDING
                | if cfg!(test) { T::COPY_SRC } else { T::empty() },
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
        .create_view(&Default::default())
}

impl Volume {
    fn new(device: &w::Device, shadows: &shadow::Map, faults: &super::Faults) -> Result<Self> {
        let module = device.create_shader_module(w::include_wgsl!("indirect/integrate.wgsl"));
        let pipeline = device.create_compute_pipeline(&w::ComputePipelineDescriptor {
            label: Some("probe integration"),
            layout: None,
            module: &module,
            entry_point: None,
            compilation_options: Default::default(),
            cache: None,
        });
        faults.check()?;
        let buffer = |label, size, usage| {
            device.create_buffer(&w::BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | B::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let params = buffer("probe coordinates and light", 80, B::UNIFORM);
        let blocks = buffer("near voxel pages", cache::SIZE, B::STORAGE);
        let maps = std::array::from_fn(|_| texture(device, EDGE));
        let receivers = maps.each_ref().map(|map| shadows.receiver(device, map));
        let integrate = std::array::from_fn(|i| {
            device.create_bind_group(&w::BindGroupDescriptor {
                label: Some("probe history"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    w::BindGroupEntry {
                        binding: 0,
                        resource: params.as_entire_binding(),
                    },
                    w::BindGroupEntry {
                        binding: 1,
                        resource: blocks.as_entire_binding(),
                    },
                    w::BindGroupEntry {
                        binding: 2,
                        resource: w::BindingResource::TextureView(&maps[1 - i]),
                    },
                    w::BindGroupEntry {
                        binding: 3,
                        resource: w::BindingResource::TextureView(&maps[i]),
                    },
                ],
            })
        });
        Ok(Self {
            pipeline,
            blocks,
            params,
            maps,
            integrate,
            receivers,
            cache: cache::Cache::new(),
            destination: None,
            ready: false,
            center: None,
            read: 0,
            stats: Default::default(),
        })
    }

    pub fn rebind(&mut self, device: &w::Device, shadows: &shadow::Map) {
        self.receivers = self
            .maps
            .each_ref()
            .map(|map| shadows.receiver(device, map));
    }

    pub fn update(&mut self, queue: &w::Queue, next: Option<Destination>, frame: &Frame) {
        let reset = self
            .destination
            .zip(next)
            .is_none_or(|(a, b)| !b.follows(a));
        self.destination = next;
        if reset {
            self.ready = false;
            self.center = None;
            self.stats = IndirectDraws::default();
        }
        if next.is_none() {
            return;
        }
        let cold = !self.ready;
        if cold {
            if !frame.destination_ready() {
                return;
            }
            self.ready = true;
        }
        self.stats.uploads = self.cache.sync(frame, cold, |offset, bytes| {
            queue.write_buffer(&self.blocks, offset, bytes)
        });
    }

    pub fn encode(
        &mut self,
        queue: &w::Queue,
        encoder: &mut w::CommandEncoder,
        eye: Vec3,
        light: &[f32; 12],
    ) {
        if !self.ready {
            return;
        }
        let center = eye.floor().as_ivec3();
        let shift = center - self.center.unwrap_or(center);
        let frame = self.stats.frame;
        let mut params = [0.; 20];
        params[..3].copy_from_slice(&center.as_vec3().to_array());
        params[3] = (frame % 16) as f32;
        params[4..7].copy_from_slice(&shift.as_vec3().to_array());
        params[7] = frame.min(15) as f32;
        params[8..].copy_from_slice(light);
        queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&params));
        let output = 1 - self.read;
        let mut pass = encoder.begin_compute_pass(&w::ComputePassDescriptor {
            label: Some("diffuse transport"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.integrate[output], &[]);
        pass.dispatch_workgroups(EDGE / 4, EDGE / 4, EDGE / 4);
        self.center = Some(center);
        self.read = output;
        self.stats.active = true;
        self.stats.blend = 1. - (1. - frame.min(TRANSITION) as f32 / TRANSITION as f32).powi(2);
        self.stats.frame = frame.saturating_add(1);
    }
}

impl Renderer {
    /// Apply before updating terrain. Release voxel pages and both histories on disable.
    pub fn set_indirect(&mut self, enable: bool) -> Result<()> {
        self.faults.check()?;
        if enable && self.indirect.is_none() {
            self.indirect = Some(Volume::new(&self.device, &self.shadows, &self.faults)?);
        } else if !enable {
            self.indirect = None;
        }
        self.faults.check()
    }

    pub fn indirect_ready(&self, game: &Controller) -> bool {
        self.indirect.as_ref().is_some_and(|v| {
            v.ready
                && v.destination
                    .zip(Destination::read(game))
                    .is_some_and(|(last, next)| next.follows(last))
        })
    }

    pub(super) fn diffuse(&self, world: bool) -> (IndirectDraws, &w::BindGroup) {
        match self
            .indirect
            .as_ref()
            .filter(|v| world && v.stats.active && self.shadows.enabled())
        {
            Some(v) => (v.stats, &v.receivers[v.read]),
            None => (IndirectDraws::default(), &self.shadows.group),
        }
    }
}
