//! Desktop entry point. Controller owns sessions and fixed-step scheduling.
#[cfg(feature = "window-check")]
mod check;
mod controls;
mod equipment;
mod gpu;
mod ground;
mod isolation;
mod keys;
mod labels;
mod materials;
#[cfg(feature = "mcp")]
mod mcp;
mod readback;
mod sound;
mod ui;

use anyhow::{anyhow, ensure, Context, Result};
use controls::{Controls, SystemPointer};
use exa_desktop::{shutdown, Clock, Shutdown};
use exa_native_client::{
    input::{Event, Mode},
    settings::Capture,
    Controller, Flow,
};
use gpu::{Graphics, Presented, Shot};
use std::{env, sync::Arc, time::Instant};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{DeviceEvent, DeviceId, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, DeviceEvents, EventLoop},
    window::{Fullscreen, Window, WindowId},
};

fn main() -> Result<()> {
    #[cfg(not(feature = "window-check"))]
    if env::args_os()
        .skip(1)
        .eq([std::ffi::OsStr::new("--version")])
    {
        println!("exa {} (wgpu)", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    #[cfg(feature = "mcp")]
    let mcp = mcp::Bridge::from_process()?;
    let start = Instant::now();
    #[cfg(feature = "window-check")]
    let check = check::Check::open(start)?;
    #[cfg(feature = "window-check")]
    let launch = check.startup()?;
    #[cfg(not(feature = "window-check"))]
    let launch = exa_native_client::settings::Startup::from_process()?;
    let capture = launch.launch.capture.clone();
    #[cfg(feature = "mcp")]
    let virtual_input = cfg!(feature = "window-check") || capture.is_some() || mcp.is_some();
    #[cfg(not(feature = "mcp"))]
    let virtual_input = cfg!(feature = "window-check") || capture.is_some();
    let isolated = env::var_os("EXA_R10_DESKTOP").is_some();
    if isolated {
        ensure!(virtual_input, "Isolated desktop accepts only virtual input");
        isolation::verify()?;
    }
    let mode = if virtual_input {
        Mode::Virtual
    } else {
        Mode::Native
    };
    let materials = materials::Materials::new();
    let (game, settings) = Controller::open_with_launcher(&launch, mode, exa_local_server::start)?;
    #[cfg(feature = "mcp")]
    let mut game = game;
    #[cfg(feature = "mcp")]
    if let Some(bridge) = &mcp {
        ensure!(
            game.set_identity_path(bridge.root().join("client.uuid")),
            "MCP identity path must be set before entering a world"
        );
    }
    #[cfg(feature = "window-check")]
    let game = {
        let mut game = game;
        check.configure(&mut game)?;
        game
    };
    let mut ui = ui::Status::new(&launch, settings, mode);
    ui.install()?;
    let events = EventLoop::new()?;
    if virtual_input {
        events.listen_device_events(DeviceEvents::Never);
    }
    let mut app = App {
        clock: Clock::new(start),
        ground: ground::GroundScene::new(start),
        equipment: equipment::Equipment::new()?,
        materials,
        #[cfg(feature = "window-check")]
        first_world: Default::default(),
        controls: Controls::new(game, mode, ui),
        keys: keys::Keys::default(),
        deadline: start + Capture::TIMEOUT,
        capture,
        #[cfg(feature = "mcp")]
        mcp,
        #[cfg(feature = "mcp")]
        mcp_shot: None,
        ready_frames: 0,
        isolated,
        closing: false,
        suspended: false,
        gpu: None,
        window: None,
        error: None,
        #[cfg(feature = "window-check")]
        check: Some(check),
    };
    events.run_app(&mut app)?;
    if let Some(error) = app.error {
        #[cfg(feature = "window-check")]
        if let Some(check) = &mut app.check {
            check.world_failed(&app.controls, app.gpu.as_ref().map_or(0, |g| g.count));
        }
        return Err(error);
    }
    ensure!(
        app.controls.game.frame().flow == Flow::Exited,
        "Event loop exited early"
    );
    ensure!(app.capture.is_none(), "Screenshot incomplete");
    #[cfg(feature = "window-check")]
    if let Some(check) = &mut app.check {
        let gpu = app.gpu.as_ref().context("Missing graphics device")?;
        if let Err(error) = gpu
            .poll()
            .and_then(|_| check.finish(&app.controls, gpu.count))
        {
            check.world_failed(&app.controls, gpu.count);
            return Err(error);
        }
    }
    Ok(())
}

struct App {
    clock: Clock,
    ground: ground::GroundScene,
    equipment: equipment::Equipment,
    materials: materials::Materials,
    #[cfg(feature = "window-check")]
    first_world: materials::FirstWorld,
    controls: Controls,
    keys: keys::Keys,
    deadline: Instant,
    capture: Option<Capture>,
    #[cfg(feature = "mcp")]
    mcp: Option<mcp::Bridge>,
    #[cfg(feature = "mcp")]
    mcp_shot: Option<mcp::PendingScreenshot>,
    ready_frames: u32,
    isolated: bool,
    closing: bool,
    suspended: bool,
    gpu: Option<Graphics>,
    window: Option<Arc<Window>>,
    error: Option<anyhow::Error>,
    #[cfg(feature = "window-check")]
    check: Option<check::Check>,
}

impl App {
    fn create(&mut self, events: &ActiveEventLoop) -> Result<()> {
        if self.isolated {
            isolation::verify()?;
        }
        let native = self.controls.mode == Mode::Native;
        let attrs = Window::default_attributes()
            .with_title("exa")
            .with_active(native)
            .with_inner_size(PhysicalSize::new(1280, 800));
        let window = Arc::new(events.create_window(attrs)?);
        self.window = Some(window.clone());
        let gpu = Graphics::new(window.clone(), !native)?;
        self.equipment.new_device();
        self.materials.new_device();
        #[cfg(feature = "window-check")]
        if let Some(check) = &mut self.check {
            check.adapter(gpu.info())?;
        }
        self.gpu = Some(gpu);
        if native {
            self.controls
                .focus(window.has_focus(), &SystemPointer(&window));
        } else {
            #[cfg(feature = "mcp")]
            let mcp_active = self.mcp.is_some();
            #[cfg(not(feature = "mcp"))]
            let mcp_active = false;
            if self.capture.is_some() || mcp_active {
                // Automatic screenshots set only virtual focus to include the world HUD.
                self.controls.focus(true, &SystemPointer(&window));
            }
        }
        Ok(())
    }

    fn close(&mut self) {
        if self.closing {
            return;
        }
        self.closing = true;
        self.controls.ui.sound.silence();
        let effects = self.controls.game.request_exit();
        if let Some(window) = &self.window {
            let pointer = SystemPointer(window);
            self.controls.apply(effects, &pointer);
            self.controls.restore(&pointer);
        }
    }

    fn fail(&mut self, error: anyhow::Error) {
        eprintln!("exa failed: {error:#}");
        if let Some(gpu) = &mut self.gpu {
            gpu.reset(&mut self.controls.game, &mut self.ground);
        }
        self.error.get_or_insert(error);
        self.close();
    }

    fn shot(&self, _size: [u32; 2]) -> Option<Shot> {
        #[cfg(feature = "mcp")]
        if let Some(shot) = &self.mcp_shot {
            return Some(Shot {
                path: shot.path.clone(),
                deadline: shot.deadline,
            });
        }
        #[cfg(feature = "window-check")]
        if let Some(check) = &self.check {
            return check.shot(_size);
        }
        let capture = self.capture.as_ref()?;
        let flow = self.controls.game.frame().flow;
        let expected = if capture.wait_for_world {
            Flow::World
        } else {
            Flow::Home
        };
        (flow == expected && self.ready_frames + 1 >= u32::from(capture.frames)).then(|| Shot {
            path: capture.path.clone(),
            deadline: self.deadline,
        })
    }

    fn presented(&mut self, window: &Window, frame: Presented, ui: ui::Overlay) -> Result<()> {
        #[cfg(feature = "mcp")]
        if frame.saved {
            if let Some(shot) = self.mcp_shot.take() {
                eprintln!("MCP screenshot saved to {:?}", shot.path);
            }
        }
        #[cfg(feature = "window-check")]
        if let Some(check) = self.check.as_mut().filter(|check| check.is_quality()) {
            let count = self.gpu.as_ref().context("Missing graphics device")?.count;
            if check.quality_presented(window, &mut self.controls, &frame, ui, count)? {
                self.close();
            }
            return Ok(());
        }
        #[cfg(feature = "window-check")]
        if let Some(check) = self.check.as_mut().filter(|check| check.is_world()) {
            self.first_world.presented(frame.flow);
            let count = self.gpu.as_ref().context("Missing graphics device")?.count;
            self.closing |= check.world_presented(window, &mut self.controls, &frame, ui, count)?;
            return Ok(());
        }
        #[cfg(feature = "window-check")]
        if let Some(check) = self.check.as_mut().filter(|check| check.is_menu()) {
            let count = self.gpu.as_ref().context("Missing graphics device")?.count;
            self.closing |= check.menu_presented(window, &mut self.controls, &frame, ui, count)?;
            return Ok(());
        }
        if let Some(request) = ui.request {
            self.controls
                .dispatch_world(request, &SystemPointer(window));
        }
        self.closing |= self.controls.finish_ui(
            ui.output,
            ui.menu_drawn,
            Some(window),
            &SystemPointer(window),
        );
        #[cfg(feature = "window-check")]
        if let Some(check) = &mut self.check {
            let count = self.gpu.as_ref().context("Missing graphics device")?.count;
            let done = if check.is_drops() {
                let materials = self
                    .gpu
                    .as_ref()
                    .context("Missing graphics device")?
                    .materials_ready();
                check.drops_presented(
                    window,
                    &mut self.controls,
                    &frame,
                    count,
                    &self.ground,
                    materials,
                )?
            } else {
                check.presented(window, &mut self.controls, &frame, count)?
            };
            if done {
                self.close();
            }
            return Ok(());
        }
        if let Some(capture) = &self.capture {
            if frame.saved {
                eprintln!(
                    "Screenshot {:?}, solid terrain draws {}, near terrain {:?}",
                    frame.size, frame.solid, frame.scene
                );
                self.capture = None;
                self.close();
            } else if matches!(
                (frame.flow, capture.wait_for_world),
                (Flow::World, true) | (Flow::Home, false)
            ) {
                self.ready_frames += 1;
            }
        }
        Ok(())
    }

    fn pump(&mut self, events: &ActiveEventLoop) -> Result<()> {
        let now = Instant::now();
        if now < self.clock.next {
            return Ok(());
        }
        let Some(window) = self.window.clone() else {
            events.exit();
            return Ok(());
        };
        #[cfg(feature = "mcp")]
        self.service_mcp(&window);
        let pointer = SystemPointer(&window);
        let size = window.inner_size();
        let drawable = !self.suspended
            && size.width > 0
            && size.height > 0
            && !window.is_minimized().unwrap_or(false)
            && self.error.is_none();
        let Some(elapsed) = self.clock.advance(now, drawable) else {
            return Ok(());
        };
        self.controls.tick_world(elapsed, &pointer);
        self.equipment.tick(&self.controls.game)?;
        // Atmosphere and water use the last uploaded destination until the new cut is ready.
        let gi_ready = self
            .gpu
            .as_ref()
            .is_some_and(|gpu| gpu.indirect_ready(&self.controls.game));
        let weather = self
            .controls
            .ui
            .environment(&self.controls.game, elapsed, gi_ready);
        if let Some(gpu) = &mut self.gpu {
            gpu.set_weather(weather.as_ref());
        }
        self.ground.sample(&mut self.controls.game, now, elapsed);
        let f = self.controls.game.frame();
        if self.error.is_none() {
            let gpu = self.gpu.as_mut().context("Missing graphics device")?;
            gpu.update_ground(&mut self.ground, false)?;
        }
        let world = shutdown(f.flow, self.closing, f.local_error);
        let Some(decision) = self.controls.ui.design_shutdown(world) else {
            return Ok(());
        };
        match decision {
            Shutdown::Exit => {
                if let Some(gpu) = &mut self.gpu {
                    gpu.reset(&mut self.controls.game, &mut self.ground);
                }
                events.exit();
                return Ok(());
            }
            Shutdown::SaveFailed => {
                self.closing = false;
                if self.controls.mode == Mode::Virtual || self.error.is_some() {
                    return Err(anyhow!("local save failed during shutdown"));
                }
                let error = format!("保存失败，关闭窗口可再次退出。{}", f.status);
                self.controls.ui.menu.error(error.clone());
                self.controls.ui.warn("Save failed during shutdown", error);
            }
            Shutdown::Continue => {}
        }
        self.controls
            .ui
            .title(&window, &f, self.controls.game.capture());
        if self.error.is_some() {
            return Ok(());
        }
        if self.controls.mode == Mode::Native && drawable {
            let fullscreen = self.controls.ui.file.values.fullscreen;
            if fullscreen != window.fullscreen().is_some() {
                window.set_fullscreen(fullscreen.then_some(Fullscreen::Borderless(None)));
                return Ok(());
            }
        }
        if self.isolated {
            isolation::verify()?;
        }
        if self.capture.is_some() {
            ensure!(now < self.deadline, "Screenshot wait exceeded 120 seconds");
            if f.flow == Flow::Home && self.capture.as_ref().is_some_and(|c| c.wait_for_world) {
                anyhow::bail!("World not ready: {f:?}");
            }
        }
        #[cfg(feature = "window-check")]
        if let Some(check) = &self.check {
            ensure!(now < check.deadline, "Window check timed out");
        }
        let size = [size.width, size.height];
        let shot = self.shot(size);
        let gpu = self.gpu.as_mut().context("Missing graphics device")?;
        gpu.poll()?;
        if drawable {
            if !self.closing {
                gpu.prepare_materials(&mut self.materials, f.flow, self.controls.mode)?;
                #[cfg(feature = "window-check")]
                if self.first_world.skip(
                    self.check.as_ref().is_some_and(check::Check::is_world),
                    f.flow,
                    gpu.materials_ready(),
                    shot.is_some(),
                )? {
                    return Ok(());
                }
            }
            if let Some((frame, ui)) = gpu.draw(
                &window,
                &mut self.controls.game,
                &mut self.controls.ui,
                (&mut self.ground, &mut self.equipment),
                size,
                shot,
            )? {
                self.presented(&window, frame, ui)?;
            }
        }
        Ok(())
    }

    #[cfg(feature = "mcp")]
    fn service_mcp(&mut self, window: &Window) {
        let Some(bridge) = &self.mcp else { return };
        if self
            .mcp_shot
            .as_ref()
            .is_some_and(|shot| Instant::now() >= shot.deadline)
        {
            self.mcp_shot = None;
        }
        let pointer = SystemPointer(window);
        for _ in 0..32 {
            let Some(call) = bridge.next() else { break };
            let response = bridge.handle(&call, &mut self.controls, &pointer, &mut self.mcp_shot);
            if let Some(response) = response {
                mcp::Bridge::reply(call, response);
            }
        }
    }

    fn dispatch(&mut self, window: &Window, event: WindowEvent) -> Result<()> {
        #[cfg(feature = "window-check")]
        if let Some(check) = &mut self.check {
            use serde_json::json;
            match &event {
                WindowEvent::Focused(focus) => check.log(json!({"os_focus":focus}))?,
                WindowEvent::Resized(size) => {
                    check.log(json!({"os_size":[size.width,size.height]}))?
                }
                WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                    check.log(json!({"os_dpi":scale_factor}))?
                }
                _ => {}
            }
        }
        let pointer = SystemPointer(window);
        match event {
            WindowEvent::CloseRequested => self.close(),
            WindowEvent::Destroyed => {
                if self.controls.game.frame().flow != Flow::Exited {
                    anyhow::bail!("Window destroyed unexpectedly");
                }
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                window.request_redraw();
            }
            _ if self.controls.mode == Mode::Virtual || self.closing => {}
            WindowEvent::Focused(focused) => {
                self.keys = keys::Keys::default();
                self.controls.focus(focused, &pointer);
                if !focused {
                    self.controls.ui.platform.blur(window);
                }
            }
            _ if self.controls.focused => {
                self.controls
                    .route(&event, &mut self.keys, window.scale_factor(), &pointer);
            }
            _ => {}
        }
        Ok(())
    }

    fn drive(&mut self, events: &ActiveEventLoop) {
        if let Err(error) = self.pump(events) {
            self.fail(error);
        }
        events.set_control_flow(ControlFlow::WaitUntil(self.clock.next));
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        self.suspended = false;
        if self.window.is_none() {
            if let Err(error) = self.create(events) {
                self.fail(error);
            }
        } else if let Some(window) = &self.window {
            if self.controls.mode == Mode::Native {
                self.controls
                    .focus(window.has_focus(), &SystemPointer(window));
            }
        }
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.suspended = true;
        self.keys = keys::Keys::default();
        if let Some(window) = &self.window {
            self.controls.focus(false, &SystemPointer(window));
            self.controls.ui.platform.blur(window);
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(window) = self.window.clone().filter(|w| w.id() == id) else {
            return;
        };
        if matches!(event, WindowEvent::RedrawRequested) {
            self.drive(events);
        } else if let Err(error) = self.dispatch(&window, event) {
            self.fail(error);
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if self.controls.mode == Mode::Native && !self.controls.ui.consumes() && !self.closing {
            if let (Some(window), DeviceEvent::MouseMotion { delta: (dx, dy) }) =
                (&self.window, event)
            {
                self.controls
                    .send(Event::Motion { dx, dy }, false, &SystemPointer(window));
            }
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        self.drive(events);
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(window) = &self.window {
            self.controls.restore(&SystemPointer(window));
        }
    }
}
