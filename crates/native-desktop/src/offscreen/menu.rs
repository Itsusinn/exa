//! A real home page, form, scene and certificate retry sequence on the same controller.
use super::*;
use egui::{Event, PointerButton, Pos2, Rect};
use exa_native_client::{
    input::{Mode, Panel},
    settings::{self, Startup},
    Command, CommandError, Controller, Flow,
};
use exa_native_renderer::landscape::Landscape;
use exa_native_ui::{Action, Menu};
use std::{net::SocketAddrV4, thread};

struct Driver {
    screen: Screen,
    valley: Landscape,
    game: Controller,
    menu: Menu,
    time: f64,
    text: Vec<(String, Rect, Rect)>,
    pixels: Vec<u8>,
}

impl Driver {
    fn open(out: PathBuf, address: &str, path: &Path) -> Result<Self> {
        let startup = Startup::resolve(
            [
                "--server",
                address,
                "--cert",
                path.to_str().context("Invalid path")?,
            ],
            &out,
            Some(&out),
            |key| (key == "EXA_SAVE_PATH").then(|| out.join("unused.bin").into_os_string()),
        )?;
        let (mut game, settings) = Controller::open(&startup, Mode::Virtual)?;
        ensure!(game.set_identity_path(out.join("client.uuid")));
        let _ = game.focus(true);
        let menu = Menu::new(&startup, &settings.values);
        let screen = Screen::open(out)?;
        let valley = Landscape::new(&screen.device, &screen.queue, FORMAT)?;
        Ok(Self {
            game,
            menu,
            screen,
            valley,
            time: 0.,
            text: vec![],
            pixels: vec![],
        })
    }

    fn draw(&mut self, events: Vec<Event>, capture: Option<&str>) -> Result<Option<Action>> {
        self.time += 0.2;
        let s = &mut self.screen;
        let mut input = egui::RawInput {
            time: Some(self.time),
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024., 640.))),
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&input.viewport_id)
            .unwrap()
            .native_pixels_per_point = Some(1.25);
        let mut out = self.menu.run(&s.ctx, input, &self.game.frame());
        ensure!(out.consumed && out.full.pixels_per_point == 1.25);
        self.text.clear();
        for shape in &out.full.shapes {
            if let egui::Shape::Text(t) = &shape.shape {
                self.text.push((
                    t.galley.text().to_owned(),
                    t.galley.rect.translate(t.pos.to_vec2()),
                    shape.clip_rect,
                ));
            }
        }
        let mut encoder = s.device.create_command_encoder(&Default::default());
        let color = s.color.create_view(&Default::default());
        self.valley
            .encode(&mut encoder, &color, SIZE, self.time as f32, true)?;
        s.painter
            .paint(&s.ctx, &mut out.full, &mut encoder, &color)?;
        if let Some(name) = capture {
            let pixels = s.capture(encoder, &s.color, name)?;
            ensure!(pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
            self.pixels = pixels;
        } else {
            ensure!(s.queue.submit([encoder.finish()]).is_some());
            s.faults.check()?;
        }
        let _ = self.game.set_ui(out.ui.context("Missing menu state")?);
        let _ = self.game.menu_presented();
        Ok(out.action)
    }

    fn bounds(&self, label: &str) -> Result<Rect> {
        let (_, rect, clip) = self
            .text
            .iter()
            .find(|(t, _, _)| t == label)
            .context("Missing control text")?;
        ensure!(
            clip.contains_rect(*rect),
            "Clipped label {rect:?} in {clip:?}"
        );
        Ok(*rect)
    }

    fn warning(&self, expected: &str) -> Result<()> {
        let rect = self.bounds(expected)?;
        ensure!(rect.bottom() <= self.bounds("单人游戏")?.top());
        for button in ["多人游戏", "设置", "退出游戏"] {
            self.bounds(button)?;
        }
        let x = (rect.left() * 1.25).floor() as usize..(rect.right() * 1.25).ceil() as usize;
        let y = (rect.top() * 1.25).floor() as usize..(rect.bottom() * 1.25).ceil() as usize;
        let rows = self.pixels.as_chunks::<4>().0.as_chunks::<1280>().0;
        let ink = rows[y]
            .iter()
            .flat_map(|row| &row[x.clone()])
            .filter(|&&[r, g, b, _]| r > 170 && r > g.saturating_add(48) && g > b)
            .count();
        eprintln!("Warning bounds={rect:?} ink={ink}");
        ensure!(ink > 100);
        Ok(())
    }

    fn click(&mut self, label: &str) -> Result<Option<Action>> {
        let pos = self.bounds(label)?.center();
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        ensure!(self
            .draw(vec![Event::PointerMoved(pos), button(true)], None)?
            .is_none());
        self.draw(vec![button(false)], None)
    }

    fn settle(&mut self, name: &str) -> Result<()> {
        ensure!(self.draw(vec![Event::PointerGone], None)?.is_none());
        ensure!(self.draw(vec![], Some(name))?.is_none());
        Ok(())
    }

    fn connect(&mut self, name: &str, address: &str, path: &Path) -> Result<()> {
        ensure!(self.menu.panel() == Panel::Home);
        ensure!(self.click("多人游戏")?.is_none());
        self.settle(&format!("form-{name}"))?;
        ensure!(self.menu.panel() == Panel::Multiplayer);
        self.bounds("多人游戏")?;
        let Some(Action::Start(start)) = self.click("连接服务器")? else {
            anyhow::bail!("Missing connection request")
        };
        ensure!(
            start.launch.mode == settings::Mode::Multiplayer
                && start.launch.server == address
                && start.launch.certificate == path
        );
        let _ = self.game.start(&start, start.launch.mode)?;
        self.menu.sync(&self.game.frame());
        ensure!(self.game.frame().flow == Flow::Entering && self.menu.panel() == Panel::Busy);
        Ok(())
    }

    fn wait(&mut self, goal: Flow) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let _ = self.game.tick(1. / 60.);
            let frame = self.game.frame();
            self.menu.sync(&frame);
            ensure!(!frame.local_running && !frame.local_error);
            if goal == Flow::Home {
                ensure!(
                    !frame.world.ready
                        && frame.frontier_source.is_none()
                        && frame.world.pending.is_empty()
                );
            }
            if frame.flow == goal && !frame.shutdown_pending {
                ensure!(frame.connected == (goal == Flow::World));
                return Ok(());
            }
            ensure!(Instant::now() < deadline, "Timed out waiting for {goal:?}");
            thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
#[ignore = "Requires two isolated dedicated server certificates and hardware Vulkan"]
fn certificate_retry() -> Result<()> {
    let out = directory("EXA_MENU_GPU_DIR", "menu")?;
    let root = out.parent().unwrap();
    let address = env::var("EXA_MENU_ADDRESS")?;
    let socket = address.parse::<SocketAddrV4>()?;
    ensure!(socket.ip().is_loopback() && socket.port() != 0);
    let correct = fs::read(root.join("current.der"))?;
    let other = fs::read(root.join("other.der"))?;
    ensure!(!other.is_empty() && !correct.is_empty() && other != correct);
    let path = out.join("trusted.der");
    let key = out.join("client.uuid");
    let mut d = Driver::open(out.clone(), &address, &path)?;
    d.settle("home")?;
    let mut scopes = vec![];
    let mut identity = None;
    for (label, bytes, expected, warning) in [
        (
            "missing",
            None,
            "read server certificate",
            "证书读取失败，请检查路径。",
        ),
        (
            "invalid",
            Some(&b"invalid DER"[..]),
            "load server certificate",
            "请选择有效的 DER 证书。",
        ),
        (
            "wrong",
            Some(other.as_slice()),
            "invalid peer certificate",
            "请核对服务器证书后重试。",
        ),
    ] {
        if let Some(data) = bytes {
            fs::write(&path, data)?;
        }
        d.connect(label, &address, &path)?;
        scopes.push(d.game.frame().scope);
        d.wait(Flow::Home)?;
        let status = d.game.frame().status.to_owned();
        eprintln!("case={label} status={status}");
        ensure!(status.to_lowercase().contains(expected));
        ensure!(fs::read(&path).ok().as_deref() == bytes);
        let id = fs::read(&key)?;
        ensure!(!id.is_empty() && *identity.get_or_insert_with(|| id.clone()) == id);
        d.settle(label)?;
        d.warning(warning)?;
        ensure!(exa_native_ui::menu::connection_feedback(&status) == warning);
        ensure!(!d
            .text
            .iter()
            .any(|(t, _, _)| t.contains("trusted.der") || t.contains("certificate")));
    }
    fs::write(&path, &correct)?;
    d.connect("correct", &address, &path)?;
    d.wait(Flow::World)?;
    ensure!(d.game.frame().world.ready && d.menu.panel() == Panel::None);
    for scope in scopes {
        ensure!(
            d.game.dispatch(scope, Command::NewCharacter).dispatch
                == Some(Err(CommandError::Stale))
        );
    }
    ensure!(fs::read(&key)? == identity.unwrap() && fs::read(&path)? == correct);
    let _ = d.game.disconnect();
    d.wait(Flow::Home)?;
    d.settle("returned")?;
    ensure!(!d.text.iter().any(|(t, _, _)| t.contains("证书")));
    ensure!(d.click("退出游戏")? == Some(Action::RequestExit));
    let _ = d.game.request_exit();
    d.wait(Flow::Exited)?;
    ensure!(!out.join("unused.bin").try_exists()?);
    fs::File::options()
        .write(true)
        .open(key.with_extension("uuid.lock"))?
        .try_lock()?;
    d.screen.faults.check()
}
