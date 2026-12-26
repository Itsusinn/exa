//! The host owns the device, queue and target views. Upload and encode without waiting or presenting.
use crate::{Packed, Projection, Terrain};
use anyhow::{ensure, Result};
use exa_client_runtime::{controller::Camera, terrain::Frame, Controller};
use std::sync::{Arc, OnceLock};
use wgpu::{self as w, BufferUsages as B};

mod actors;
mod equipment;
mod foliage;
mod fxaa;
#[cfg(test)]
mod horizon;
mod indirect;
mod items;
mod lighting;
mod material;
mod msaa;
mod pipeline;
#[cfg(test)]
pub(crate) mod probe;
mod shadow;
mod taa;
mod tone;
mod water;
mod weather;
pub use actors::WorldView;
pub use equipment::{EquipmentDraws, EquipmentUploads};
pub use foliage::Vegetation;
pub use indirect::IndirectDraws;
pub use items::{ItemDraws, ItemUploads};
pub use material::MaterialOptions;
pub use msaa::msaa_features;
pub use shadow::ShadowDraws;

pub const DEPTH: w::TextureFormat = w::TextureFormat::Depth32Float;

/// Radial distance fog for streamed terrain. Offline views and empty scenes remain clear.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Horizon {
    Clear = 0,
    #[default]
    Layered = 2,
}

/// Install once per device for shared use. Retain the first error until device recreation.
#[derive(Clone)]
pub struct Faults(Arc<OnceLock<String>>);

impl Faults {
    pub fn watch(device: &w::Device) -> Self {
        let first = Arc::new(OnceLock::new());
        let lost = first.clone();
        device.set_device_lost_callback(move |reason, message| {
            let _ = lost.set(format!("device lost: {reason:?} {message}"));
        });
        let errors = first.clone();
        device.on_uncaptured_error(Arc::new(move |e: w::Error| {
            let _ = errors.set(format!("wgpu error: {e}"));
        }));
        Self(first)
    }

    pub fn check(&self) -> Result<()> {
        if let Some(msg) = self.0.get() {
            anyhow::bail!("{msg}");
        }
        Ok(())
    }
}

struct Objects {
    seconds: f64,
    industrial: bool,
    actors: bool,
}

// The desktop configures all three filters each frame. Disabling an
// inactive filter must leave the active one and its attachments intact.
#[derive(Default)]
enum Antialiasing {
    #[default]
    Off,
    Fxaa(fxaa::Fxaa),
    Msaa(msaa::Multisample),
    Taa(Box<taa::Temporal>),
}

impl Antialiasing {
    fn fxaa(&self) -> Option<&fxaa::Fxaa> {
        match self {
            Self::Fxaa(aa) => Some(aa),
            _ => None,
        }
    }

    fn msaa(&self) -> Option<&msaa::Multisample> {
        match self {
            Self::Msaa(aa) => Some(aa),
            _ => None,
        }
    }

    fn taa_mut(&mut self) -> Option<&mut taa::Temporal> {
        match self {
            Self::Taa(aa) => Some(aa),
            _ => None,
        }
    }
}

pub struct Renderer {
    tone: tone::Tone,
    figures: actors::Figures,
    foliage: foliage::Foliage,
    aa: Antialiasing,
    programs: [Option<msaa::Program>; 2],
    publication: taa::Publication,
    caster: shadow::Caster,
    shadows: shadow::Map,
    indirect: Option<indirect::Volume>,
    device: w::Device,
    queue: w::Queue,
    faults: Faults,
    terrain: Terrain<w::Buffer>,
    horizon: Horizon,
    lighting: lighting::Lighting,
    weather: weather::Weather,
    water: water::Surface,
    streamed: bool,
    #[cfg(test)]
    near_only: bool,
    #[cfg(test)]
    omit_item_shadows: bool,
    #[cfg(test)]
    omit_contacts: bool,
    #[cfg(test)]
    omit_reflections: bool,
    pipelines: pipeline::Pipelines,
    material: material::State,
    items: items::Items,
    format: w::TextureFormat,
    equipment: Option<equipment::Equipment>,
}

#[derive(Debug, Default)]
pub struct Draws {
    /// Samples per scene pixel. A frame with no world pass reports zero.
    pub samples: u32,
    /// The full world pass used sampleable opaque depth for screen-space contacts.
    pub screen_contacts: bool,
    /// Traced reflections from opaque color and depth before transparency.
    pub screen_reflections: bool,
    /// A previous frame was available for temporal reprojection before per-pixel rejection.
    pub temporal_history: bool,
    pub fxaa_resolved: bool,
    pub taa_resolved: bool,
    pub shadows: ShadowDraws,
    pub indirect: IndirectDraws,
    pub solid: usize,
    /// Nonempty, frustum-visible distant terrain draws in the opaque pass.
    pub distant: usize,
    /// Count actual terrain draws encoded with photo materials. Zero when culled, uninstalled or disabled.
    pub photo: usize,
    pub water: usize,
    pub culled: usize,
    pub actors: crate::actors::Counts,
    pub actor_calls: usize,
    pub hand_calls: usize,
    pub particles: usize,
    pub vegetation: Vegetation,
    /// Submitted rain, snow and splash instances before clipping.
    pub precipitation: [u32; 3],
    pub fleet: crate::actors::FleetDraws,
}

impl Renderer {
    pub fn new(
        device: &w::Device,
        queue: &w::Queue,
        faults: Faults,
        format: w::TextureFormat,
    ) -> Result<Self> {
        faults.check()?;
        let pipelines = pipeline::Pipelines::new(device, tone::HDR);
        let tone = tone::Tone::new(device, format);
        let items = items::Items::default();
        let figures = actors::Figures::new(device);
        let caster = shadow::Caster::new(device, &pipelines.items.render.get_bind_group_layout(0));
        let shadows = shadow::Map::new(device, &caster, None);
        faults.check()?;
        Ok(Self {
            device: device.clone(),
            queue: queue.clone(),
            faults,
            tone,
            terrain: Terrain::default(),
            horizon: Horizon::default(),
            lighting: lighting::Lighting::default(),
            weather: weather::Weather::default(),
            water: water::Surface::default(),
            streamed: false,
            #[cfg(test)]
            near_only: false,
            #[cfg(test)]
            omit_item_shadows: false,
            #[cfg(test)]
            omit_contacts: false,
            #[cfg(test)]
            omit_reflections: false,
            pipelines,
            figures,
            foliage: foliage::Foliage::new(device),
            aa: Antialiasing::Off,
            programs: Default::default(),
            publication: None,
            caster,
            shadows,
            indirect: None,
            material: material::State::default(),
            items,
            format,
            equipment: None,
        })
    }

    pub fn set_horizon(&mut self, horizon: Horizon) {
        self.horizon = horizon;
    }

    /// Use the same weather sample as the mixer.
    pub fn set_sky(&mut self, sky: exa_client_runtime::weather::Sky) {
        self.lighting = sky.into();
        self.weather.clear();
    }

    fn active_horizon(&self) -> Horizon {
        if self.streamed {
            self.horizon
        } else {
            Horizon::Clear
        }
    }

    pub fn terrain(&self) -> &Terrain<w::Buffer> {
        &self.terrain
    }

    /// Call before device disposal, controller changes or resource rebuilds. Disconnect uses normal update.
    pub fn reset(&mut self, game: &mut Controller) {
        self.clear_actors();
        self.tone.clear();
        self.aa = Antialiasing::Off;
        self.publication = None;
        self.indirect = None;
        self.foliage.clear();
        self.items.clear();
        if let Some(state) = &mut self.equipment {
            state.clear();
        }
        self.streamed = false;
        self.lighting = lighting::Lighting::default();
        self.weather.clear();
        self.water = water::Surface::default();
        self.terrain.reset(game);
    }

    pub fn update<'a>(&mut self, game: &'a mut Controller) -> Result<Frame<'a>> {
        self.device.poll(w::PollType::Poll)?;
        self.faults.check()?;
        let limit = self.device.limits().max_buffer_size;
        let current = game.render();
        let scope = current.scope;
        // The menu does not draw a water pass. Drop the old depth view even if it resizes there.
        if !current.in_world && matches!(self.water, water::Surface::Optical(..)) {
            self.water = water::Surface::default();
        }
        let destination = indirect::Destination::read(&current);
        let frame = self.terrain.update(game, |vertices: &[Packed]| {
            self.faults.check()?;
            let bytes = bytemuck::cast_slice(vertices);
            let size = bytes.len() as u64;
            ensure!(size <= limit, "ticket exceeds device buffer limit");
            let buffer = self.device.create_buffer(&w::BufferDescriptor {
                label: Some("terrain payload"),
                size,
                usage: B::VERTEX | B::COPY_DST,
                mapped_at_creation: false,
            });
            self.faults.check()?;
            self.queue.write_buffer(&buffer, 0, bytes);
            self.faults.check()?;
            Ok(buffer)
        })?;
        self.faults.check()?;
        if let Some(v) = &mut self.indirect {
            v.update(&self.queue, destination, &frame);
        }
        self.publication = Some((scope, frame.network));
        self.streamed = frame.network.is_some();
        if self.terrain.residents() == 0 {
            self.tone.clear();
            self.foliage.clear();
        }
        Ok(frame)
    }

    /// Encode one view per submission. Clear and store both single-sample attachments for subsequent draws.
    pub fn encode(
        &self,
        encoder: &mut w::CommandEncoder,
        color: &w::TextureView,
        depth: &w::TextureView,
        camera: Camera,
        size: [u32; 2],
    ) -> Result<Draws> {
        Ok(self
            .encode_scene(encoder, color, depth, Projection::new(camera, size)?, None)?
            .0)
    }

    /// Use the same monotonic seconds as update_items. Draw items against terrain depth before transparent water.
    pub fn encode_with_items(
        &self,
        encoder: &mut w::CommandEncoder,
        color: &w::TextureView,
        depth: &w::TextureView,
        camera: Camera,
        size: [u32; 2],
        seconds: f64,
    ) -> Result<(Draws, ItemDraws)> {
        ensure!(seconds.is_finite() && seconds >= 0., "invalid item time");
        let (terrain, items, _) = self.encode_scene(
            encoder,
            color,
            depth,
            Projection::new(camera, size)?,
            Some(Objects {
                seconds,
                industrial: false,
                actors: false,
            }),
        )?;
        Ok((terrain, items))
    }

    /// Share ground item camera and depth. Draw devices, placement previews and transparent water in order.
    pub fn encode_with_equipment(
        &self,
        encoder: &mut w::CommandEncoder,
        color: &w::TextureView,
        depth: &w::TextureView,
        camera: Camera,
        size: [u32; 2],
        seconds: f64,
    ) -> Result<(Draws, ItemDraws, EquipmentDraws)> {
        ensure!(seconds.is_finite() && seconds >= 0., "invalid item time");
        ensure!(self.equipment.is_some(), "industrial parts not installed");
        self.encode_scene(
            encoder,
            color,
            depth,
            Projection::new(camera, size)?,
            Some(Objects {
                seconds,
                industrial: true,
                actors: false,
            }),
        )
    }

    fn encode_scene(
        &self,
        encoder: &mut w::CommandEncoder,
        color: &w::TextureView,
        depth: &w::TextureView,
        p: Projection,
        objects: Option<Objects>,
    ) -> Result<(Draws, ItemDraws, EquipmentDraws)> {
        self.faults.check()?;
        let output = color;
        let refraction = self.water.binding(depth)?;
        let ms = self.aa.msaa();
        let resolved_depth = depth;
        let (pipes, depth) = if let Some(m) = ms {
            m.validate(color, depth)?;
            (m.scene.as_ref(), &m.depth)
        } else {
            (&self.pipelines, depth)
        };
        let contacts = objects.as_ref().is_some_and(|o| o.actors)
            && resolved_depth
                .texture()
                .usage()
                .contains(w::TextureUsages::TEXTURE_BINDING);
        #[cfg(test)]
        let contacts = contacts && !self.omit_contacts;
        let reflections = contacts
            && (self.material.options.enabled && self.materials_ready()
                || objects.as_ref().is_some_and(|o| o.industrial));
        #[cfg(test)]
        let reflections = reflections && !self.omit_reflections;
        let hdr = self.tone.target(
            &self.device,
            output,
            contacts.then_some((resolved_depth, &pipes.uniform, reflections)),
        )?;
        // Optical water tests multisample depth but samples its single-sample resolve.
        let split = reflections || ms.is_some() && refraction.is_some();
        if let Some(o) = &objects {
            self.items
                .prepare(&self.queue, &p, o.seconds, &self.lighting.light);
        }
        let shadows = self.cast_shadows(encoder, p.eye, objects.as_ref());
        let (indirect, lighting) = self.diffuse(objects.as_ref().is_some_and(|o| o.actors));
        let precipitation = pipes.set_camera(
            &self.queue,
            &p,
            self.material.options.bits(),
            self.active_horizon(),
            &self.lighting,
            &self.weather,
        );
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            color_attachments: &hdr.colors(ms, false, !split),
            depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(w::Operations {
                    load: w::LoadOp::Clear(0.),
                    store: w::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, &pipes.camera, &[]);
        pass.set_bind_group(1, lighting, &[]);
        pass.set_pipeline(&pipes.sky);
        pass.draw(0..3, 0..1);
        let photo = self.material.bind(&mut pass, pipes);
        let mut draws = Draws {
            samples: depth.texture().sample_count(),
            screen_contacts: contacts,
            screen_reflections: reflections,
            precipitation,
            shadows,
            indirect,
            ..Default::default()
        };
        let mut water = Vec::new();
        for s in self.terrain.surfaces() {
            #[cfg(test)]
            if self.near_only && matches!(s.ticket, exa_client_runtime::terrain::Ticket::Far { .. })
            {
                continue;
            }
            if !p.intersects(s.bounds) {
                draws.culled += 1;
                continue;
            }
            if !s.solid.is_empty() {
                pass.set_vertex_buffer(0, s.buffer.slice(..));
                pass.draw(s.solid, 0..1);
                draws.solid += 1;
                draws.distant += usize::from(matches!(
                    s.ticket,
                    exa_client_runtime::terrain::Ticket::Far { .. }
                ));
                draws.photo += usize::from(photo);
            }
            if !s.water.is_empty() {
                let center = (s.bounds.min + s.bounds.max) * 0.5;
                water.push((center.distance_squared(p.eye), s.buffer, s.water));
            }
        }
        let mut items = ItemDraws::default();
        let mut equipment = EquipmentDraws::default();
        let devices = self
            .equipment
            .as_ref()
            .filter(|_| objects.as_ref().is_some_and(|o| o.industrial));
        if let Some(o) = &objects {
            if o.actors {
                draws.vegetation = self
                    .foliage
                    .draw(&mut pass, &pipes.foliage, |b| p.intersects(b));
                self.figures.draw(&mut pass, &pipes.actors, &mut draws);
            }
            items = self.items.draw(&mut pass, &pipes.items.render, 0);
            if let Some(state) = devices {
                equipment = state.draw(
                    &mut pass,
                    &self.queue,
                    &pipes.equipment,
                    &p,
                    &self.lighting.light,
                );
            }
        }
        water.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        if split || !water.is_empty() {
            drop(pass);
            if let Some(m) = ms {
                m.resolve_depth(encoder, resolved_depth);
            }
            self.tone.trace(encoder, &hdr);
            pass = water::begin(encoder, &hdr, depth, ms, pipes);
            pass.set_bind_group(1, lighting, &[]);
        }
        if let Some(state) = devices {
            state.preview(&mut pass, &pipes.equipment[1], &mut equipment);
        }
        pass.set_bind_group(0, &pipes.camera, &[]);
        if objects.is_some_and(|o| o.actors) {
            self.figures
                .draw_particles(&mut pass, &pipes.particles, &pipes.guides, &mut draws);
        }
        if !water.is_empty() {
            let uncached;
            let binding = if let Some(binding) = refraction {
                binding
            } else {
                uncached = self.water_binding(resolved_depth)?;
                &uncached
            };
            pass.set_pipeline(&pipes.optical);
            pass.set_bind_group(2, binding, &[]);
        }
        for (_, buffer, range) in water {
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(range, 0..1);
            draws.water += 1;
        }
        weather::draw(&mut pass, &pipes.precipitation, precipitation);
        drop(pass);
        if let Some(m) = ms.filter(|_| !split) {
            m.resolve_depth(encoder, resolved_depth);
        }
        self.tone.resolve(encoder, &hdr, output);
        self.faults.check()?;
        Ok((draws, items, equipment))
    }
}
