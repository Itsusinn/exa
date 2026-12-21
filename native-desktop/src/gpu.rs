use crate::{
    ground::GroundScene,
    readback::Readback,
    ui::{Overlay, Status},
};
use anyhow::{bail, ensure, Context, Result};
use exa_desktop::Scene;
use exa_native_client::{Controller, Flow};
use exa_native_renderer::gpu::{Faults, Renderer, DEPTH};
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
    depth: Option<w::TextureView>,
    faults: Faults,
    renderer: Renderer,
    #[cfg(windows)]
    last_photo: Option<bool>,
    landscape: Option<(Landscape, Instant)>,
    painter: Painter,
    labels: exa_native_ui::world_text::Mesh,
    retries: u32,
    pub count: u64,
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
        eprintln!("图形设备 {info:?}");
        ensure!(info.backend == w::Backend::Vulkan, "需要 Vulkan");
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
        let faults = Faults::watch(&device);
        let caps = surface.get_capabilities(&adapter);
        let mut config = surface
            .get_default_config(&adapter, 1, 1)
            .context("窗口不支持呈现")?;
        config.format = caps
            .formats
            .into_iter()
            .find(|f| {
                matches!(
                    f,
                    w::TextureFormat::Bgra8UnormSrgb | w::TextureFormat::Rgba8UnormSrgb
                )
            })
            .context("窗口不支持 sRGB")?;
        config.present_mode = w::PresentMode::Fifo;
        if capture {
            config.usage |= Usage::COPY_SRC;
            ensure!(caps.usages.contains(config.usage), "窗口不支持截图回读");
        }
        let renderer = Renderer::new(&device, &queue, faults.clone(), config.format)?;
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
            depth: None,
            faults,
            renderer,
            #[cfg(windows)]
            last_photo: None,
            landscape: None,
            retries: 0,
            count: 0,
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

    #[cfg(windows)]
    pub fn prepare_materials(
        &mut self,
        materials: &mut crate::materials::Materials,
        flow: Flow,
        mode: exa_native_client::input::Mode,
    ) -> Result<()> {
        let ready = materials.prepare(flow, mode, |maps, options| {
            self.renderer.set_material_options(options);
            ensure!(self.renderer.install_materials(maps)?, "重复安装照片地表");
            Ok(())
        })?;
        ensure!(ready == self.materials_ready(), "地表材质与当前设备不符");
        Ok(())
    }

    #[cfg(windows)]
    pub fn materials_ready(&self) -> bool {
        self.renderer.materials_ready()
    }

    pub fn reset(&mut self, game: &mut Controller, ground: &mut GroundScene) {
        ground.invalidate();
        self.renderer.reset(game);
    }

    pub fn update_ground(&mut self, ground: &mut GroundScene, acquired: bool) -> Result<()> {
        ground.upload(acquired, |projection, v6, seconds| {
            self.renderer.update_items(projection, v6, seconds)
        })
    }

    fn configure(&mut self, [width, height]: [u32; 2]) -> Result<()> {
        let max = self.device.limits().max_texture_dimension_2d;
        ensure!(width <= max && height <= max, "窗口尺寸超过设备上限 {max}");
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.faults.check()?;
        let depth = self.device.create_texture(&w::TextureDescriptor {
            label: Some("场景深度"),
            size: w::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: DEPTH,
            usage: Usage::RENDER_ATTACHMENT,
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
                ensure!(self.retries <= 8, "多次重建呈现表面失败");
                if matches!(acquired, Current::Lost) {
                    self.surface = self.instance.create_surface(window.clone())?;
                    ensure!(
                        self.adapter.is_surface_supported(&self.surface),
                        "设备不支持新窗口"
                    );
                }
                self.depth = None;
                return Ok(None);
            }
            Current::Validation => bail!("获取窗口纹理时校验失败"),
            Current::Success(t) | Current::Suboptimal(t) => t,
        };
        self.retries = 0;
        let [width, height] = size;
        ensure!(
            surface.texture.width() == width && surface.texture.height() == height,
            "窗口和纹理尺寸不一致"
        );
        let color = surface.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let camera = game.camera();
        let flow = game.frame().flow;
        let demo = game.frame().demo;
        self.update_ground(ground, true)?;
        #[cfg(feature = "window-check")]
        let station = std::env::var_os("EXA_R10_NATIVE_STATION").is_some();
        #[cfg(feature = "window-check")]
        let mut station_upload = crate::check::station::Upload::default();
        let uploads = equipment.upload(|library, facility, v5| {
            if let Some(library) = library {
                self.renderer
                    .install_equipment(library)
                    .context("安装工业部件失败")?;
            }
            #[cfg(feature = "window-check")]
            if station {
                station_upload = crate::check::station::Upload::read(facility);
            }
            self.renderer.update_equipment(facility, v5)
        })?;
        let terrain = self.renderer.update(game)?;
        if let Some(e) = terrain.near_error.or(terrain.far_error) {
            bail!("地形更新失败 {e}");
        }
        let scene = Scene {
            columns: terrain.near_columns(),
            current: terrain.near_current(),
            pending: terrain.work.near_pending,
        };
        // 世界相机优先，包括暂停和游戏内设置。进场即释放菜单的阴影、反射和多采样附件。
        let mut industrial = None;
        let (draws, _landscape_seconds) = if let Some(camera) = camera {
            self.landscape = None;
            let depth = self.depth.as_ref().context("缺少深度附件")?;
            let (draws, items) = if let Some(work) = uploads {
                let (draws, items, encoded) = self.renderer.encode_with_equipment(
                    &mut encoder,
                    &color,
                    depth,
                    camera,
                    size,
                    ground.seconds(),
                )?;
                industrial = Some((work, encoded));
                (draws, items)
            } else {
                self.renderer.encode_with_items(
                    &mut encoder,
                    &color,
                    depth,
                    camera,
                    size,
                    ground.seconds(),
                )?
            };
            ground.record(items)?;
            (draws, None)
        } else {
            if self.landscape.is_none() {
                let scene = Landscape::new(&self.device, &self.queue, self.config.format)?;
                self.landscape = Some((scene, Instant::now()));
            }
            let (scene, start) = self.landscape.as_mut().context("缺少河谷资源")?;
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
        let solid = draws.solid;
        #[cfg(windows)]
        let surface_frame = crate::materials::SurfaceFrame::new(self.materials_ready(), &draws);
        #[cfg(windows)]
        let shot = match shot {
            Some(_) if !surface_frame.allow_shot(flow, demo)? => None,
            request => request,
        };
        let shot = shot.filter(|_| match flow {
            Flow::World => scene.ready(demo),
            Flow::Home => true,
            _ => false,
        });
        if shot.is_some() {
            eprintln!(
                "近区 {scene:?} 工作量 {:?} 远景 {:?}",
                terrain.work,
                terrain.coverage()
            );
        }
        let source = camera
            .filter(|_| industrial.is_some())
            .map(|camera| crate::labels::Source::new(&self.renderer, camera, size))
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
            let utility = std::env::var_os("EXA_R10_NATIVE_UTILITY").is_some();
            if station || utility || std::env::var_os("EXA_R10_NATIVE_INDUSTRY").is_some() {
                ui.surface_ready = self.materials_ready() && draws.photo > 0 && solid > 0;
                let read = if station {
                    ui.station.upload = station_upload;
                    crate::check::station::drawing
                } else if utility {
                    crate::check::industry::Drawing::read_utility
                } else {
                    crate::check::industry::Drawing::read
                };
                ui.drawing = read(
                    &self.renderer,
                    industrial.as_ref(),
                    &self.labels,
                    ui.glyph_quads,
                )?;
            }
            ui
        };
        let copy = if let Some(shot) = shot {
            if let Some((work, encoded)) = industrial {
                let labels: usize = self
                    .renderer
                    .equipment_labels()
                    .map(|(_, _, text)| text.len())
                    .sum();
                eprintln!(
                    "工业交接 {work:?}，已编码 {encoded:?}，仪表候选 {labels} 行，排版 {} 行，已编码 {} 个字形四边形",
                    self.labels.labels(),
                    ui.glyph_quads
                );
            } else if camera.is_some() {
                eprintln!("工业部件加载中，本帧未编码设备与预览");
            }
            let (uploads, draws) = ground.stats().context("缺少地面物件统计")?;
            eprintln!(
                "地面物品记录 {}，交接 {uploads:?}，实例写入 {} 字节，已编码 {draws:?}",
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
        let submission = submission.context("Vulkan 未接收本帧提交")?;
        window.pre_present_notify();
        self.queue.present(surface);
        self.faults.check()?;
        self.count += 1;
        #[cfg(windows)]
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
        #[cfg(feature = "window-check")]
        let mut rgba_sha256 = None;
        if let Some((shot, copy)) = copy {
            let _digest = copy.save(&self.device, submission, shot.deadline, &shot.path)?;
            #[cfg(feature = "window-check")]
            {
                rgba_sha256 = _digest;
            }
            self.faults.check()?;
            #[cfg(windows)]
            if flow == Flow::World {
                surface_frame.log(self.count);
                #[cfg(feature = "window-check")]
                surface_frame.readback(self.count, &shot.path)?;
            }
            eprintln!("已回读第 {} 帧至 {:?}", self.count, shot.path);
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
