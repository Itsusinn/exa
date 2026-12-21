//! Reuse window inputs and site selection in the default sandbox. Verify CPU projection only, excluding pixels, depth and menu occlusion.
use super::super::input::Batch;
use super::*;
use exa_native_renderer::{
    components::Library, facility::Facility, fittings, machinery, Projection,
};
use exa_native_ui::world_text::{Label, Mesh};
use std::time::{Duration, Instant};

struct Sandbox(Controls, Keys);
impl Sandbox {
    fn layout(&mut self) -> Layout {
        let c = &mut self.0;
        let panel = c.ui.check_panel();
        let (mut out, request) = c.ui.layout(&mut c.game, [1280, 800], 1.);
        out.full.textures_delta.clear();
        let l = Layout::inspect(&out, panel, c.ui.editing(), c.ui.consumes());
        if let Some(r) = request {
            c.dispatch_world(r, &NoPointer);
        }
        c.finish_ui(out, true, None, &NoPointer);
        l
    }

    fn send(&mut self, b: Batch) -> Result<()> {
        let event = b.send(&mut self.0, &mut self.1, 1.)?;
        if matches!(b, Batch::Aim(_)) {
            eprintln!("{event}");
        }
        self.layout();
        Ok(())
    }

    fn click(&mut self, label: &'static str) -> Result<()> {
        self.layout();
        let p = self
            .layout()
            .pixel(label)
            .with_context(|| format!("Could not find {label}"))?;
        self.send(Batch::Hover(label, p))?;
        self.send(Batch::Down(label, p))?;
        self.send(Batch::Up(label))
    }

    fn wait(&mut self, ready: impl Fn(&Controller) -> bool) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(45);
        loop {
            self.0.tick_world(0., &NoPointer);
            let f = self.0.game.frame();
            ensure!(
                !f.local_error && Instant::now() < end,
                "{:?} {}",
                f.flow,
                f.status
            );
            if ready(&self.0.game) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn select(&mut self, i: usize) -> Result<()> {
        self.click("视角")?;
        let slot = Sample::read(&self.0.game)?.slots[i].context("Missing device")?;
        self.send(Batch::Key(Key::Digit(slot + 1)))?;
        self.wait(|g| g.industry().is_some_and(|b| b.slot() == slot))
    }

    fn exercise(&mut self) -> Result<()> {
        self.layout();
        self.layout();
        self.wait(|g| {
            let f = g.frame();
            f.flow == Flow::World && f.connected && f.world.body.grounded
        })?;
        self.click("视角")?;
        self.send(Batch::Key(Key::Slash))?;
        self.send(Batch::Kit)?;
        self.send(Batch::Key(Key::Enter))?;
        self.wait(|g| g.industry().is_some_and(|b| b.route.held == 16))?;
        self.send(Batch::Key(Key::Escape))?;
        self.select(0)?;
        self.send(Batch::Key(Key::B))?;
        for label in ["直径+", "高度+", "应用并预览", "视角"] {
            self.click(label)?;
        }
        let s = Sample::read(&self.0.game)?;
        ensure!(s.size == Some([3, 4]));
        let [x, y, z] = s.position.map(f32::floor);
        eprintln!(
            "player {:?} eye {:?}",
            s.position,
            self.0.game.camera().unwrap().eye
        );
        self.old_rays([x, y, z])?;
        self.build()
    }

    fn old_rays(&mut self, [x, y, z]: [f32; 3]) -> Result<()> {
        let mut rejected = 0;
        for [a, b] in [
            [0, 0],
            [-2, 1],
            [-2, 2],
            [-3, 2],
            [-3, 1],
            [-2, 3],
            [-3, 3],
            [-1, 2],
            [-1, 3],
        ] {
            self.send(Batch::Aim([x + a as f32 + 0.5, y, z + b as f32 + 0.5]))?;
            let p = self.0.game.industry().unwrap().preview;
            if let Some(v) = &p {
                ensure!(v.blocked.is_some());
                rejected += 1;
            }
            eprintln!(
                "old {a} {b} {:?}",
                p.as_ref().map(|v| (v.device.origin, v.blocked))
            );
        }
        ensure!(rejected == 3);
        for [dx, dz] in [[0, 0], [1, 2], [1, 3], [3, 0]] {
            let h = (-4..=4)
                .rev()
                .find(|k| {
                    self.0.game.frame().world.terrain.get([
                        x as i32 + dx,
                        y as i32 + k,
                        z as i32 + dz,
                    ]) != 0
                })
                .context("No surface found")?
                + 1;
            eprintln!("Top of nearby non-air cell dx={dx} dz={dz} dy={h}");
        }
        Ok(())
    }

    fn build(&mut self) -> Result<()> {
        self.find(0, true)?;
        let tank = self.place(0)?;
        let before = Sample::read(&self.0.game)?;
        let slot = before.slots[2].context("Missing column")?;
        self.send(Batch::Key(Key::Digit(slot + 1)))?;
        self.wait(|g| {
            Sample::read(g).is_ok_and(|s| {
                s.tick > before.tick
                    && Some(s.slot) == s.slots[2]
                    && s.selected == Some(authority::ITEMS[2])
            })
        })?;
        self.meter(tank, true)?;
        let s = Sample::read(&self.0.game)?;
        ensure!(
            s.slot == slot
                && s.slots == before.slots
                && s.tank == Some(tank)
                && s.inventory == before.inventory
                && s.counts == [1, 2, 1]
        );
        ensure!(
            s.preview.is_none() && s.column.is_null() && s.selected == Some(authority::ITEMS[2])
        );
        let mut scene = Facility::default();
        scene.update(&self.0.game)?;
        ensure!(scene.overlay().placement.is_none());
        let l = self.layout();
        eprintln!("slot {slot} preview {:?} {}", s.preview, l.record());
        ensure!(l.meter_hint(tank.id));
        self.inspect(tank)?;
        self.send(Batch::Key(Key::Escape))?;
        self.select(1)?;
        let pump = self.place(1)?;
        self.send(Batch::Aim(route::pump_aim(pump.origin)))?;
        self.inspect(pump)?;
        self.click("启动泵")?;
        self.wait(|g| {
            Sample::read(g).is_ok_and(|s| s.confirmed && s.pump.is_some_and(|p| p.started(pump)))
        })?;
        let s = Sample::read(&self.0.game)?;
        eprintln!("Pump receipt {:?} confirmed {}", s.pump, s.confirmed);
        ensure!(s.tank == Some(tank));
        self.send(Batch::Key(Key::Escape))?;
        self.click("视角")?;
        self.meter(tank, false)?;
        self.send(Batch::Key(Key::Escape))?;
        ensure!(self.layout().panel == Panel::Pause);
        self.project(tank, false)?;
        self.click("设置")?;
        ensure!(self.layout().panel == Panel::Settings);
        self.project(tank, false)?;
        Ok(())
    }

    fn inspect(&mut self, d: Device) -> Result<()> {
        let s = Sample::read(&self.0.game)?;
        eprintln!("E {:?} target {:?}", d, s.target);
        ensure!(s.target == Some(d.id) && self.layout().has("inspect"));
        self.send(Batch::Key(Key::E))?;
        ensure!(Sample::read(&self.0.game)?.inspecting == Some(d.id));
        Ok(())
    }

    fn find(&mut self, i: usize, blocked: bool) -> Result<[i32; 3]> {
        for index in 0.. {
            let s = Sample::read(&self.0.game)?;
            if let Some(origin) = route::accepted(&s, i, blocked) {
                eprintln!("preview {i} {blocked} {origin:?}");
                return Ok(origin);
            }
            let point =
                route::candidate(i, blocked, s.position, index).context("No candidates left")?;
            eprintln!("ray {point:?}");
            self.send(Batch::Aim(point))?;
        }
        unreachable!()
    }

    fn place(&mut self, i: usize) -> Result<Device> {
        let origin = self.find(i, false)?;
        let before = Sample::read(&self.0.game)?;
        self.send(Batch::Place)?;
        self.wait(|g| {
            Sample::read(g).is_ok_and(|s| {
                s.counts[i] == 1 && s.tick >= before.tick + 7 && [s.tank, s.pump][i].is_some()
            })
        })?;
        let s = Sample::read(&self.0.game)?;
        let d = [s.tank, s.pump][i].unwrap();
        ensure!(d.origin == origin && s.inventory == before.inventory + 1);
        eprintln!("placed {d:?}");
        Ok(d)
    }

    fn meter(&mut self, d: Device, first: bool) -> Result<()> {
        let at = self
            .rows(d)?
            .into_iter()
            .find(|r| r.role == fittings::Role::Quantity)
            .context("Missing quantity row")?
            .offset;
        let at = std::array::from_fn(|i| d.origin[i] as f32 + at[i]);
        let eye = Sample::read(&self.0.game)?.eye;
        let point = if first {
            route::meter_aim(at, eye)
        } else {
            route::aim_beside(at, eye)
        };
        eprintln!("meter {at:?} aim {point:?}");
        self.send(Batch::Aim(point))?;
        self.wait(|g| {
            Sample::read(g).is_ok_and(|s| {
                !s.readings["pressure_pa"].is_null() && !s.readings["liquid_m3"].is_null()
            })
        })?;
        self.project(d, first)
    }

    fn rows(&self, d: Device) -> Result<Vec<fittings::Label>> {
        let mut scene = Facility::default();
        scene.update(&self.0.game)?;
        let instance = &scene.devices()[&d.id];
        let model = machinery::build(&Library::load()?, &instance.shape)?;
        Ok(fittings::device(&model, instance, true)?.labels)
    }

    fn project(&self, d: Device, first: bool) -> Result<()> {
        let rows = self.rows(d)?;
        eprintln!(
            "rows {:?}",
            rows.iter().map(|r| &r.text).collect::<Vec<_>>()
        );
        let projection = Projection::new(self.0.game.camera().unwrap(), [1280, 800])?;
        let mut mesh = Mesh::default();
        // Use a separate font context so extra layout cannot advance the menu input clock.
        let ctx = exa_native_ui::egui::Context::default();
        exa_native_ui::theme::fonts::install_windows(&ctx)?;
        let out = ctx.run_ui(Default::default(), |ui| {
            let labels = rows.iter().map(|row| Label {
                center: std::array::from_fn(|i| {
                    d.origin[i] as f32 - projection.eye[i] + row.offset[i]
                }),
                basis: row.basis.to_cols_array_2d(),
                height: row.height,
                max_width: row.max_width,
                color: row.color,
                text: &row.text,
            });
            mesh.rebuild(
                ui.ctx(),
                projection.clip_from_relative.to_cols_array_2d(),
                labels,
            );
        });
        out.drop_without_applying_deltas();
        let bounds = Drawing::projected(&mesh)?;
        eprintln!(
            "Projection {:?} row {} bounds {bounds:?}",
            self.0.ui.check_panel(),
            mesh.labels()
        );
        ensure!(
            mesh.labels() == 5
                && rows.len() == 5
                && (!first || bounds.is_some_and(route::meter_bounds))
                && bounds.is_some_and(|[x, y, u, v]| x > 660.
                    && y >= 0.
                    && u <= 1280.
                    && v <= 800.
                    && u - x >= 60.
                    && v - y >= 24.)
        );
        Ok(())
    }
}

#[test]
#[ignore = "Requires exclusive local IPv4 TLS QUIC and a fresh EXA_HOST_TEST_DIR"]
fn sandbox_sites() -> Result<()> {
    let root = PathBuf::from(
        std::env::var_os("EXA_HOST_TEST_DIR").context("Missing isolation directory")?,
    );
    ensure!(
        root.is_absolute()
            && root.parent().unwrap().canonicalize()?.starts_with(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../target")
                    .canonicalize()?
            )
    );
    fs::create_dir(&root)?;
    let mut start = menu::startup(&root)?;
    start.launch.mode = Launch::Sandbox;
    let (mut game, file) = Controller::open(&start, Mode::Virtual)?;
    ensure!(game.set_identity_path(root.join("client.uuid")));
    let mut ui = Status::new(&start, file, Mode::Virtual);
    ui.install_for_layout_test();
    let mut d = Sandbox(Controls::new(game, Mode::Virtual, ui), Keys::default());
    d.send(Batch::Focus)?;
    let result = d.exercise();
    let effects = d.0.game.request_exit();
    d.0.apply(effects, &NoPointer);
    d.wait(|g| {
        let f = g.frame();
        f.flow == Flow::Exited && !f.connected && !f.local_running && !f.shutdown_pending
    })?;
    ensure!(start.paths.world(false).metadata()?.len() > 0);
    eprintln!("Saved and stopped server");
    result
}
