use crate::{
    ground::GroundScene,
    readback::Readback,
    ui::{Overlay, Status},
};
use anyhow::{bail, ensure, Context, Result};
use exa_desktop::Scene;
use exa_native_client::{Controller, Flow};
use exa_native_renderer::gpu::{Faults, Horizon, Renderer, DEPTH};
use exa_native_renderer::landscape::Landscape;
use exa_native_ui::painter::Painter;
use std::{path::PathBuf, sync::Arc, time::Instant};
use wgpu::{self as w, CurrentSurfaceTexture as Current, TextureUsages as Usage};
use winit::window::Window;

pub struct Graphics {
    instance: w::Instance,
    adapter: w::Adapter,
    device: w::Device,
    queue: w::Queue,
    surface: w::Surface<'static>,
    config: w::SurfaceConfiguration,
    msaa2: bool,
    depth: Option<w::TextureView>,
    faults: Faults,
    renderer: Renderer,
    last_photo: Option<bool>,
    landscape: Option<(Landscape, Instant)>,
    painter: Painter,
    labels: exa_native_ui::world_text::Mesh,
    retries: u32,
    pub count: u64,
    #[cfg(feature = "mcp")]
    pub observation: Option<crate::mcp::Render>,
}

pub struct Shot {
    pub path: PathBuf,
    pub deadline: Instant,
}

#[derive(Debug)]
pub struct Presented {
    #[cfg(feature = "window-check")]
    pub landscape_seconds: Option<f32>,
    #[cfg(feature = "window-check")]
    pub rgba_sha256: Option<String>,
    pub flow: Flow,
    pub saved: bool,
    pub size: [u32; 2],
    pub scene: Scene,
    pub solid: usize,
}

impl Graphics {
    pub fn new(window: Arc<Window>, capture: bool) -> Result<Self> {
        let instance = w::Instance::new(w::InstanceDescriptor {
            backends: w::Backends::VULKAN,
            ..w::InstanceDescriptor::new_without_display_handle()
        });
        let surface = instance.create_surface(window)?;
        let adapter = pollster::block_on(instance.request_adapter(&w::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            power_preference: w::PowerPreference::HighPerformance,
            ..Default::default()
        }))?;
        let info = adapter.get_info();
        eprintln!("Graphics adapter {info:?}");
        ensure!(info.backend == w::Backend::Vulkan, "Vulkan required");
        if std::env::var_os("EXA_R10_DESKTOP").is_some() {
            let requested = std::env::var("EXA_R10_ADAPTER")?;
            ensure!(
                info.name == requested,
                "Unexpected isolated desktop adapter"
            );
        }
        let caps = surface.get_capabilities(&adapter);
        let mut config = surface
            .get_default_config(&adapter, 1, 1)
            .context("Window cannot present")?;
        config.format = caps
            .formats
            .into_iter()
            .find(|f| {
                matches!(
                    f,
                    w::TextureFormat::Bgra8UnormSrgb | w::TextureFormat::Rgba8UnormSrgb
                )
            })
            .context("Window does not support sRGB")?;
        config.present_mode = w::PresentMode::Fifo;
        if capture {
            config.usage |= Usage::COPY_SRC;
            ensure!(
                caps.usages.contains(config.usage),
                "Window does not support screenshot readback"
            );
        }
        let features = exa_native_renderer::gpu::msaa_features(&adapter, config.format);
        let msaa2 = !features.is_empty();
        if !msaa2 {
            eprintln!("Two-sample MSAA unavailable. Using four samples for both MSAA presets.");
        }
        let (device, queue) = pollster::block_on(adapter.request_device(&w::DeviceDescriptor {
            required_features: features,
            ..Default::default()
        }))?;
        let faults = Faults::watch(&device);
        let mut renderer = Renderer::new(&device, &queue, faults.clone(), config.format)?;
        let start = Instant::now();
        renderer.prepare_msaa()?;
        eprintln!("Prepared world MSAA pipelines in {:?}", start.elapsed());
        let painter = Painter::new(&device, &queue);
        faults.check()?;
        Ok(Self {
            painter,
            labels: Default::default(),
            instance,
            adapter,
            device,
            queue,
            surface,
            config,
            msaa2,
            depth: None,
            faults,
            renderer,
            last_photo: None,
            landscape: None,
            retries: 0,
            count: 0,
            #[cfg(feature = "mcp")]
            observation: None,
        })
    }

    #[cfg(feature = "window-check")]
    pub fn info(&self) -> w::AdapterInfo {
        self.adapter.get_info()
    }

    pub fn poll(&self) -> Result<()> {
        self.device.poll(w::PollType::Poll)?;
        self.faults.check()
    }

    pub fn prepare_materials(
        &mut self,
        materials: &mut crate::materials::Materials,
        flow: Flow,
        mode: exa_native_client::input::Mode,
    ) -> Result<()> {
        // Foliage switches apply during texture loading and in procedural fallback.
        self.renderer.set_material_options(materials.options());
        let ready = materials.prepare(flow, mode, |maps, _| {
            ensure!(
                self.renderer.install_materials(maps)?,
                "Photo surface installed twice"
            );
            Ok(())
        })?;
        ensure!(
            ready == self.materials_ready(),
            "Surface material does not match device"
        );
        Ok(())
    }

    pub fn materials_ready(&self) -> bool {
        self.renderer.materials_ready()
    }

    pub fn reset(&mut self, game: &mut Controller, ground: &mut GroundScene) {
        ground.invalidate();
        self.renderer.reset(game);
    }

    pub fn indirect_ready(&self, game: &Controller) -> bool {
        self.renderer.indirect_ready(game)
    }

    pub fn set_weather(&mut self, weather: Option<&exa_native_client::weather::Projection<'_>>) {
        self.renderer.set_weather(weather);
    }

    pub fn update_ground(&mut self, ground: &mut GroundScene, acquired: bool) -> Result<()> {
        if !ground.actors.published() {
            self.renderer.clear_actors();
        }
        ground.upload(acquired, |projection, seconds| {
            self.renderer.update_items(projection, seconds)
        })
    }

    fn configure(&mut self, [width, height]: [u32; 2]) -> Result<()> {
        let max = self.device.limits().max_texture_dimension_2d;
        ensure!(
            width <= max && height <= max,
            "Window exceeds device limit {max}"
        );
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.faults.check()?;
        let depth = self.device.create_texture(&w::TextureDescriptor {
            label: Some("Scene depth"),
            size: w::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: DEPTH,
            usage: Usage::RENDER_ATTACHMENT | Usage::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        self.depth = Some(depth.create_view(&Default::default()));
        self.faults.check()
    }

    pub fn draw(
        &mut self,
        window: &Arc<Window>,
        game: &mut Controller,
        overlay: &mut Status,
        (ground, equipment): (&mut GroundScene, &mut crate::equipment::Equipment),
        size: [u32; 2],
        shot: Option<Shot>,
    ) -> Result<Option<(Presented, Overlay)>> {
        if self.depth.is_none() || [self.config.width, self.config.height] != size {
            self.configure(size)?;
        }
        let acquired = self.surface.get_current_texture();
        let refresh = matches!(acquired, Current::Suboptimal(_));
        let surface = match acquired {
            Current::Timeout | Current::Occluded => return Ok(None),
            Current::Lost | Current::Outdated => {
                self.retries += 1;
                ensure!(self.retries <= 8, "Repeated surface recreation failed");
                if matches!(acquired, Current::Lost) {
                    self.surface = self.instance.create_surface(window.clone())?;
                    ensure!(
                        self.adapter.is_surface_supported(&self.surface),
                        "Device does not support new window"
                    );
                }
                self.depth = None;
                return Ok(None);
            }
            Current::Validation => bail!("Window texture acquisition failed validation"),
            Current::Success(t) | Current::Suboptimal(t) => t,
        };
        self.retries = 0;
        let [width, height] = size;
        ensure!(
            surface.texture.width() == width && surface.texture.height() == height,
            "Window and texture sizes differ"
        );
        let color = surface.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let camera = game.camera();
        let flow = game.frame().flow;
        #[cfg(feature = "mcp")]
        let generation = game.frame().generation;
        let demo = game.frame().demo;
        self.update_ground(ground, true)?;
        let uploads = equipment.upload(|library, facility| {
            if let Some(library) = library {
                self.renderer
                    .install_equipment(library)
                    .context("Industrial component installation failed")?;
            }
            self.renderer
                .update_equipment_at(facility, camera.map(|c| c.eye))
        })?;
        self.renderer.set_horizon(Horizon::Layered);
        #[cfg(feature = "window-check")]
        let measuring = std::env::var_os("EXA_R10_NATIVE_HORIZON").is_some();
        #[cfg(feature = "window-check")]
        let started = measuring.then(Instant::now);
        self.renderer
            .set_indirect(camera.is_some() && overlay.file.values.quality().gi)?;
        let terrain = self.renderer.update(game)?;
        #[cfg(feature = "window-check")]
        let elapsed = started.map(|t| t.elapsed());
        #[cfg(feature = "window-check")]
        if std::env::var_os("EXA_R10_NATIVE_DROPS").is_some() {
            ground.ring = crate::check::drops::ring::Ring::sample(&terrain)?;
        }
        if let Some(e) = terrain.near_error.or(terrain.far_error) {
            bail!("Terrain update failed: {e}");
        }
        let scene = Scene {
            columns: terrain.near_columns(),
            current: terrain.near_current(),
            pending: terrain.work.near_pending,
        };
        // Prefer the world camera during pause and settings. Release menu shadow, reflection and multisample attachments on entry.
        let mut industrial = None;
        use exa_native_client::settings::Antialiasing as Aa;
        let aa = if camera.is_some() {
            overlay.file.values.quality().antialiasing
        } else {
            Aa::Off
        };
        let samples = match aa {
            Aa::Msaa2 if self.msaa2 => 2,
            Aa::Msaa2 | Aa::Msaa4 => 4,
            _ => 1,
        };
        self.renderer
            .set_shadows(camera.map(|_| overlay.file.values.quality().shadow))?;
        self.renderer.set_msaa(samples, size)?;
        self.renderer.set_fxaa((aa == Aa::Fxaa).then_some(size))?;
        self.renderer
            .set_taa(self.depth.as_ref().filter(|_| aa == Aa::Taa))?;
        let (draws, _landscape_seconds) = if let Some(camera) = camera {
            self.landscape = None;
            let depth = self.depth.as_ref().context("Missing depth attachment")?;
            self.renderer.set_water_surface(depth, ground.seconds())?;
            let view = exa_native_renderer::gpu::WorldView {
                camera,
                size,
                seconds: ground.seconds(),
                equipment: uploads.is_some(),
                actors: &ground.actors,
            };
            let (draws, items, encoded) =
                self.renderer
                    .encode_world(&mut encoder, &color, depth, view)?;
            industrial = uploads.map(|work| (work, encoded));
            ground.record(items)?;
            (draws, None)
        } else {
            if self.landscape.is_none() {
                let scene = Landscape::new(&self.device, &self.queue, self.config.format)?;
                self.landscape = Some((scene, Instant::now()));
            }
            let (scene, start) = self
                .landscape
                .as_mut()
                .context("Missing valley resources")?;
            let motion = overlay.file.values.motion;
            let seconds = if motion {
                start.elapsed().as_secs_f32()
            } else {
                0.
            };
            scene.encode(&mut encoder, &color, size, seconds, motion)?;
            ground.record(Default::default())?;
            (Default::default(), Some(seconds))
        };
        #[cfg(feature = "window-check")]
        let horizon = elapsed
            .map(|time| crate::check::horizon::Sample::read(&terrain, &draws, time))
            .transpose()?;
        let solid = draws.solid;
        let surface_frame = crate::materials::SurfaceFrame::new(self.materials_ready(), &draws);
        let shot = match shot {
            Some(_) if !surface_frame.allow_shot(flow, demo)? => None,
            request => request,
        };
        #[cfg(feature = "mcp")]
        let observing = self.observation.is_some();
        #[cfg(not(feature = "mcp"))]
        let observing = false;
        let destination_ready =
            (shot.is_some() || observing) && flow == Flow::World && terrain.destination_ready();
        let shot = shot.filter(|_| flow == Flow::Home || destination_ready);
        let distant = (shot.is_some() || observing).then(|| terrain.capture_distant());
        if shot.is_some() {
            eprintln!(
                "Near terrain {scene:?} workload {:?} far terrain {:?}",
                terrain.work,
                terrain.coverage()
            );
        }
        let source = camera
            .filter(|_| industrial.is_some() || !ground.projection().remains().is_empty())
            .map(|camera| {
                use exa_native_ui::world_text::DepthSampling;
                let sampling = match samples {
                    2 => DepthSampling::Msaa2(size),
                    4 => DepthSampling::Msaa4(size),
                    _ if aa == Aa::Taa => DepthSampling::Temporal(size),
                    _ => DepthSampling::Center,
                };
                crate::labels::Source::new(
                    industrial.as_ref().map(|_| &self.renderer),
                    ground.projection(),
                    camera,
                    size,
                    sampling,
                )
            })
            .transpose()?;
        let ui = overlay.draw(
            game,
            &mut self.painter,
            &mut encoder,
            &color,
            (size, window.scale_factor()),
            crate::labels::Frame {
                depth: camera.and(self.depth.as_ref()),
                source,
                mesh: &mut self.labels,
            },
        )?;
        #[cfg(feature = "window-check")]
        let ui = {
            let mut ui = ui;
            if let Some(sample) = horizon {
                ui.surface_ready = self.materials_ready() && draws.photo > 0 && solid > 0;
                ui.horizon = sample;
            }
            if std::env::var_os("EXA_R10_NATIVE_INDUSTRY").is_some() {
                ui.surface_ready = self.materials_ready() && draws.photo > 0 && solid > 0;
                ui.drawing = crate::check::industry::Drawing::read(
                    &self.renderer,
                    industrial.as_ref(),
                    &self.labels,
                    ui.glyph_quads,
                )?;
            }
            ui
        };
        let copy = if let Some(shot) = shot {
            if camera.is_some() {
                eprintln!(
                    "World antialiasing {aa:?}, scene samples {}, temporal history {}, shadows {:?}",
                    draws.samples, draws.temporal_history,draws.shadows
                );
            }
            if let Some((work, encoded)) = industrial {
                let labels: usize = self
                    .renderer
                    .equipment_labels()
                    .map(|(_, _, text)| text.len())
                    .sum();
                eprintln!(
                    "Industrial handoff {work:?}, encoded {encoded:?}, instrument candidates {labels} rows, laid out {} rows, encoded {} glyph quads",
                    self.labels.labels(),
                    ui.glyph_quads
                );
            } else if camera.is_some() {
                eprintln!(
                    "Loading industrial components, skipped devices and previews for this frame"
                );
            }
            eprintln!(
                "Actor publication {:?}, visible {:?}, joint draw calls {}",
                ground.actors.counts(),
                draws.actors,
                draws.actor_calls
            );
            eprintln!(
                "First-person model {:?}, gesture {:?}, draw calls {}",
                ground.actors.held_item(),
                ground.actors.gesture(),
                draws.hand_calls
            );
            eprintln!(
                "Action particles {}, encoded {}",
                ground.actors.particle_count(),
                draws.particles
            );
            eprintln!(
                "Vehicle publication {}, encoded {:?}",
                ground.actors.vehicle_count(),
                draws.fleet
            );
            let (uploads, draws) = ground.stats().context("Missing ground item statistics")?;
            eprintln!(
                "Ground item records {}, handoff {uploads:?}, instance bytes {}, encoded {draws:?}",
                ground.projection().len(),
                uploads.instance_bytes()
            );
            Some((
                shot,
                Readback::encode(&self.device, &mut encoder, &surface.texture)?,
            ))
        } else {
            None
        };
        let submission = self.queue.submit([encoder.finish()]);
        self.faults.check()?;
        let submission = submission.context("Vulkan rejected this frame submission")?;
        window.pre_present_notify();
        self.queue.present(surface);
        self.faults.check()?;
        self.count += 1;
        if solid > 0
            && self.last_photo.replace(draws.photo > 0) != Some(draws.photo > 0)
            && copy.is_none()
        {
            surface_frame.log(self.count);
        }
        if refresh {
            self.depth = None;
        }
        let saved = copy.is_some();
        let projection = ground.projection();
        let ground_counts = ((saved || observing) && flow == Flow::World).then(|| {
            let mut batches = 0;
            let mut instances = 0;
            for batch in projection.batches() {
                batches += 1;
                instances += batch.instances.len();
            }
            (batches, instances)
        });
        #[cfg(feature = "window-check")]
        let mut rgba_sha256 = None;
        if let Some((shot, copy)) = copy {
            let _digest = copy.save(&self.device, submission, shot.deadline, &shot.path)?;
            #[cfg(feature = "window-check")]
            {
                rgba_sha256 = _digest;
            }
            self.faults.check()?;
            if flow == Flow::World {
                surface_frame.log(self.count);
                #[cfg(feature = "window-check")]
                surface_frame.readback(self.count, &shot.path)?;
            }
            if let Some((batches, instances)) = ground_counts {
                ensure!(
                    projection.singles().len() + instances == projection.len(),
                    "Incomplete ground projection"
                );
                if !observing {
                    println!(
                        "CAPTURE_GROUND={{\"published\":{},\"individual\":{},\"batches\":{},\"instances\":{}}}",
                        projection.len(), projection.singles().len(), batches, instances
                    );
                }
            }
            if !observing {
                println!(
                    "CAPTURE_DISTANT={}",
                    distant.as_ref().context("Missing terrain snapshot")?
                );
            }
            eprintln!("Read back frame {} to {:?}", self.count, shot.path);
        }
        #[cfg(feature = "mcp")]
        if let Some(observation) = &mut self.observation {
            *observation = crate::mcp::Render {
                number: self.count,
                generation,
                flow,
                destination_ready,
                stats: serde_json::json!({
                    "frame":self.count,"width":width,"height":height,"solid":solid,
                    "columns":scene.columns,"current":scene.current,"pending":scene.pending,
                    "destination_ready":destination_ready,"distant":distant,
                    "materials_ready": self.renderer.materials_ready(),
                    "ground_items":projection.len(),
                    "ground":ground_counts.map(|(batches, instances)| serde_json::json!({
                        "published":projection.len(),"individual":projection.singles().len(),
                        "batches":batches,"instances":instances
                    })),
                }),
            };
        }
        Ok(Some((
            Presented {
                #[cfg(feature = "window-check")]
                landscape_seconds: _landscape_seconds,
                #[cfg(feature = "window-check")]
                rgba_sha256,
                flow,
                saved,
                size,
                scene,
                solid,
            },
            ui,
        )))
    }
}
