//! Exercise actual layouts and controller dispatch. Simulate only GPU readiness and readback.
use super::*;
use crate::{
    check::menu,
    ui::{Overlay, Status as Ui},
};
use exa_native_renderer::facility::Facility;
use std::{
    path::Path,
    time::{Duration, Instant},
};

pub(crate) fn exercise(
    root: &Path,
    save: &Path,
    book: Book,
    mut stopped: impl FnMut() -> Result<()>,
) -> Result<()> {
    let mut start = menu::startup(root)?;
    start.paths.save_override = Some(save.join("world3d.bin"));
    let (mut game, file) =
        Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start)?;
    ensure!(game.set_identity_path(save.join("1.uuid")));
    let mut ui = Ui::new(&start, file, Mode::Virtual);
    ui.install_for_layout_test();
    let mut c = Controls::new(game, Mode::Virtual, ui);
    let mut route = Route::new(book);
    let result = run(&mut c, &start, &mut route, &mut stopped)
        .with_context(|| format!("Operation step {}", route.index));
    if c.game.frame().flow != Flow::Exited {
        let effects = c.game.request_exit();
        c.apply(effects, &NoPointer);
    }
    let end = Instant::now() + Duration::from_secs(45);
    while c.game.frame().flow != Flow::Exited {
        ensure!(Instant::now() < end, "Exit timeout");
        c.tick_world(0., &NoPointer);
        std::thread::sleep(Duration::from_millis(10));
    }
    let f = c.game.frame();
    ensure!(!f.connected && !f.local_running && !f.shutdown_pending && !f.local_error);
    result
}

fn run(
    c: &mut Controls,
    start: &Startup,
    r: &mut Route,
    stopped: &mut impl FnMut() -> Result<()>,
) -> Result<()> {
    let mut scene = Facility::default();
    let began = Instant::now();
    let mut keys = Keys::default();
    let mut last = began;
    let mut batches = 0;
    loop {
        let now = Instant::now();
        ensure!(now.duration_since(began) < Duration::from_secs(210));
        c.tick_world(now.duration_since(last).as_secs_f32(), &NoPointer);
        last = now;
        let panel = c.ui.check_panel();
        let consumes = c.ui.consumes();
        let editing = c.ui.editing();
        let (mut output, request) = c.ui.layout(&mut c.game, [1280, 800], 1.25);
        output.full.textures_delta.clear();
        ensure!(output.full.pixels_per_point == 1.25);
        let f = c.game.frame();
        let flow = f.flow;
        let mut station = Layout::inspect(&output, panel, consumes);
        scene.update(&c.game)?;
        station.upload = super::super::Upload::read(&scene);
        let ready = flow == Flow::World
            && f.world.ready
            && f.world.last_ack() > 0
            && station.upload.faces.len() == f.world.terrain.equipment.len();
        let ui = Overlay {
            horizon: Default::default(),
            draws: None,
            bags: 0,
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
            station,
            hud_request: false,
            utility: Default::default(),
            drawing: Default::default(),
            surface_ready: ready,
            output,
            request,
        };
        let action = r.action(start, &ui, panel)?;
        if let Some(request) = ui.request {
            c.dispatch_world(request, &NoPointer);
        }
        let closing = c.finish_ui(ui.output, ui.menu_drawn, None, &NoPointer);
        if closing {
            ensure!(action == "RequestExit" && r.step()? == Exit && r.stops == 2);
            break;
        }
        if r.step()? == Stop && flow == Flow::Home {
            stopped()?;
        }
        let index = r.index;
        let saved = r.scheduled.is_some();
        let next = r.advance(Page {
            us: began.elapsed().as_micros(),
            c,
            layout: &ui.station,
            ready,
            saved,
        })?;
        if index != r.index {
            eprintln!(
                "Step {index} complete at {} ms, batches {batches}, simulated readbacks {}",
                began.elapsed().as_millis(),
                r.captures
            );
        }
        if let Some(batch) = next {
            batches += 1;
            ensure!(batches <= 2048);
            batch.send(c, &mut keys, 1.25)?;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    ensure!(r.scheduled.is_none() && r.captures == SHOTS.len() && r.requests == 9 && r.needs == 3);
    Ok(())
}
