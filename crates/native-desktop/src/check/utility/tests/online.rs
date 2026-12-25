//! Exclusive loopback with the single-use M8i2 fixture, real menus and E page. Simulate only GPU readiness and captures.
use super::*;
use std::time::{Duration, Instant};

fn plain(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(!meta.is_symlink());
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(meta.file_attributes() & 0x400 == 0);
    }
    Ok(())
}

fn claim() -> Result<(Startup, PathBuf)> {
    let id = std::env::var("EXA_UTILITY_FIXTURE")?;
    ensure!(
        id.len() == 36
            && id.bytes().enumerate().all(|(i, b)| match i {
                8 | 13 | 18 | 23 => b == b'-',
                14 => b == b'4',
                19 => matches!(b, b'8' | b'9' | b'a' | b'b'),
                _ => b.is_ascii_digit() || matches!(b, b'a'..=b'f'),
            })
    );
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    plain(&target)?;
    let host = target.join(format!("m8i3a4-host-{id}"));
    ensure!(
        PathBuf::from(
            std::env::var_os("EXA_HOST_TEST_DIR").context("Missing isolation directory")?
        ) == host
    );
    let mut root = target;
    for name in ["r6-d2-validation", "quic", &id] {
        root.push(name);
        plain(&root)?;
    }
    for entry in fs::read_dir(&root)? {
        let path = entry?.path();
        plain(&path)?;
        if path.is_dir() {
            for item in fs::read_dir(path)? {
                let file = item?.path();
                plain(&file)?;
                ensure!(file.is_file());
            }
        }
    }
    ensure!(fs::read(root.join("utility-bridge.txt"))? == id.as_bytes());
    for name in ["started", "world.bin.lock", "alice.uuid.lock"] {
        ensure!(!root.join(name).try_exists()?);
    }
    ensure!(
        root.join("world.bin").metadata()?.len() > 0
            && root.join("alice.uuid").metadata()?.len() == 36
    );
    fs::create_dir(&host)?;
    File::create_new(root.join("started"))?;
    let mut start = menu::startup(&host)?;
    start.paths.save_override = Some(root.join("world.bin"));
    Ok((start, root))
}

fn exercise(c: &mut Controls, start: &Startup) -> Result<()> {
    let mut r = Route::default();
    let mut keys = Keys::default();
    let began = Instant::now();
    let mut last = began;
    let mut batches = 0;
    let mut pages = vec![];
    loop {
        let now = Instant::now();
        ensure!(now.duration_since(began) < Duration::from_secs(210));
        c.tick_world(now.duration_since(last).as_secs_f32(), &NoPointer);
        last = now;
        let panel = c.ui.check_panel();
        let editing = c.ui.editing();
        let consumes = c.ui.consumes();
        let (mut output, request) = c.ui.layout(&mut c.game, [1280, 800], 1.25);
        output.full.textures_delta.clear();
        ensure!(output.full.pixels_per_point == 1.25);
        let f = c.game.frame();
        ensure!(!f.local_error && !f.demo && (c.focused || r.stage == Stage::Focus));
        let flow = f.flow;
        let ui = Overlay {
            glyph_quads: 0,
            menu_drawn: matches!(flow, Flow::Home | Flow::Entering)
                && output.consumed
                && !output.full.shapes.is_empty(),
            page: c.ui.menu.panel(),
            focus: c.ui.menu.focused_label(),
            scale: c.ui.file.values.scale,
            layout: menu::Layout::inspect(&output),
            world: crate::check::world::Layout::inspect(
                &output,
                panel,
                editing,
                consumes,
                f.world.player_id,
            ),
            industry: Default::default(),
            station: Default::default(),
            horizon: Default::default(),
            draws: None,
            bags: 0,
            hud_request: false,
            utility: Layout::inspect(&output, panel, editing, consumes),
            drawing: Drawing {
                devices: f.world.terrain.equipment.len(),
                ..Default::default()
            },
            surface_ready: flow == Flow::World,
            output,
            request,
        };
        let action = r.action(start, ui.output.action.as_ref(), ui.check_request(), panel)?;
        if matches!(r.stage, Stage::Two | Stage::Three) {
            eprintln!(
                "{:?} amount {:?} action {action} request {}",
                r.stage,
                ui.utility.amount,
                r.request()
            );
        }
        let sample = (flow == Flow::World)
            .then(|| Sample::read(&c.game))
            .transpose()?;
        let ticket = c
            .game
            .utility_panel()
            .and_then(|p| p.confirmation.map(|v| v.confirm));
        let frame = Presented {
            size: [1280, 800],
            flow,
            saved: r.shot.is_some(),
            solid: 1,
            scene: Scene {
                columns: 49,
                current: 392,
                pending: 0,
            },
            landscape_seconds: None,
            rgba_sha256: None,
        };
        if let Some(request) = ui.request {
            c.dispatch_world(request, &NoPointer);
        }
        let closing = c.finish_ui(ui.output, ui.menu_drawn, None, &NoPointer);
        let stage = r.stage;
        let next = r
            .advance(Page {
                us: began.elapsed().as_micros(),
                frame: &frame,
                layout: &ui.utility,
                drawing: &ui.drawing,
                surface_ready: ui.surface_ready,
                after: c.ui.check_panel(),
                after_consumes: c.ui.consumes(),
                capture: c.game.capture(),
                sample,
                ticket,
                after_status: Status::read(&c.game)?,
            })
            .with_context(|| format!("Utility stage {stage:?}, panel {panel:?}"))?;
        if stage == Stage::MaxPage {
            eprintln!(
                "MaxPage complete bounds center {:?}, visible claim amount {:?}, input scheduled {}",
                ui.utility.pixel("64 份")?,
                ui.utility.amount, next.is_some()
            );
        }
        if let Some(batch) = next {
            batches += 1;
            ensure!(batches <= 256);
            if matches!(r.stage, Stage::MaxPage | Stage::MaxTop) {
                pages.push(r.stage);
            }
            eprintln!("Input batch {batches}: {stage:?} -> {:?}", r.stage);
            r.send(batch, c, &mut keys, 1.25)?;
        }
        if closing {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    ensure!(pages == [Stage::MaxPage, Stage::MaxTop]);
    ensure!(r.stage == Stage::Done && r.stops == 2 && r.saved == SHOTS.len() && r.shot.is_none());
    ensure!(r.book.requests == 8 && r.book.receipts == 8);
    Ok(())
}

#[test]
#[ignore = "Requires a fresh utility_bridge_fixture and exclusive local TLS QUIC"]
fn survival_utility_route() -> Result<()> {
    let (start, root) = claim()?;
    let identity = root.join("alice.uuid");
    let original = fs::read(&identity)?;
    let (mut game, file) =
        Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start)?;
    ensure!(game.set_identity_path(identity.clone()));
    let mut ui = Ui::new(&start, file, Mode::Virtual);
    ui.install_for_layout_test();
    let mut c = Controls::new(game, Mode::Virtual, ui);
    let result = exercise(&mut c, &start);
    if c.game.frame().flow != Flow::Exited {
        let effects = c.game.request_exit();
        c.apply(effects, &NoPointer);
    }
    let end = Instant::now() + Duration::from_secs(45);
    while c.game.frame().flow != Flow::Exited {
        ensure!(Instant::now() < end);
        c.tick_world(0., &NoPointer);
        std::thread::sleep(Duration::from_millis(10));
    }
    let f = c.game.frame();
    ensure!(!f.connected && !f.local_running && !f.shutdown_pending && !f.local_error);
    for name in ["world.bin.lock", "alice.uuid.lock"] {
        fs::OpenOptions::new()
            .write(true)
            .open(root.join(name))?
            .try_lock()?;
    }
    ensure!(fs::read(identity)? == original);
    result
}
