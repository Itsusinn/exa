use super::*;

const SECOND: [f32; 3] = [-200.5, 110., 300.5];
const RIVER: [f32; 3] = [-63.5, 29., 151.5];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Route {
    Stream,
    Smoke,
    Long,
}

impl Route {
    pub(super) fn hz(self) -> u32 {
        match self {
            Self::Stream => 120,
            _ => 60,
        }
    }

    fn legs(self) -> (usize, u64) {
        match self {
            Self::Stream => (1, 7),
            Self::Smoke => (2, 5),
            Self::Long => (10, 30),
        }
    }
}

fn published(same_column: bool, old: u64, current: u64, uploaded: bool) -> bool {
    if same_column {
        current == old
    } else {
        current > old && uploaded
    }
}

#[test]
fn same_column_teleport_reuses_the_stream() {
    assert!(published(true, 10, 10, false));
    assert!(published(true, 10, 10, true));
    assert!(!published(true, 10, 11, true));
    assert!(!published(false, 10, 10, true));
    assert!(!published(false, 10, 11, false));
    assert!(published(false, 10, 11, true));
}

impl Flight<'_> {
    fn frames(&mut self, label: &str, count: usize) -> Result<()> {
        for _ in 0..count {
            self.frame(label)?;
        }
        self.mark(label)
    }

    fn settle(&mut self, label: &str, target: [f32; 3], wait_for_guard: bool) -> Result<()> {
        let w = self.t.game.frame().world;
        let old = w.distant.epoch;
        let tick = w
            .online()
            .and_then(|s| s.tick())
            .context("Missing initial tick")?;
        let center = exa_protocol::column_at(target);
        let same_column = w.distant.center == center;
        let installed = self.t.installed[0];
        let [x, y, z] = target;
        self.t.command(&format!("/tp {x} {y} {z}"))?;
        let since = Instant::now();
        loop {
            let r = self.frame(label)?;
            let world = self.t.game.frame().world;
            if at(world.body.position, target)
                && at(world.authoritative_body().position, target)
                && world
                    .online()
                    .and_then(|s| s.tick())
                    .is_some_and(|n| n > tick)
                && world.distant.center == center
                && published(
                    same_column,
                    old,
                    world.distant.epoch,
                    self.t.installed[0] > installed,
                )
                && if wait_for_guard {
                    self.recovered(&r)
                } else {
                    r.level.is_some() && since.elapsed() >= Duration::from_millis(2500)
                }
            {
                return self.mark(label);
            }
            ensure!(
                since.elapsed() < Duration::from_secs(if wait_for_guard { 90 } else { 30 }),
                "Destination did not settle at {label}"
            );
        }
    }

    fn turn(&mut self, site: [f32; 3]) -> Result<()> {
        let old = self.t.game.frame().world.distant.epoch;
        self.frames("before_river", 38)?;
        self.t.command("/tp -63.5 29 151.5")?;
        let since = Instant::now();
        loop {
            self.frame("river")?;
            let w = self.t.game.frame().world;
            if at(w.body.position, RIVER) && at(w.authoritative_body().position, RIVER) {
                break;
            }
            ensure!(
                since.elapsed() < Duration::from_secs(15),
                "Missing river acknowledgement"
            );
        }
        self.mark("river")?;
        self.frames("turn", 38)?;
        self.settle("return", site, true)?;
        ensure!(self.t.game.frame().world.distant.epoch > old);
        Ok(())
    }

    fn leg(&mut self, label: &str, right: bool, duration: u64, min_distance: f32) -> Result<()> {
        let x = self.t.game.frame().world.body.position[0];
        let before = self.t.installed[0];
        self.move_keys(right, Edge::Press)?;
        let since = Instant::now();
        while since.elapsed() < Duration::from_secs(duration) {
            self.frame(label)?;
        }
        self.move_keys(right, Edge::Release)?;
        let end = self.t.game.frame().world.body.position[0];
        let distance = if right { end - x } else { x - end };
        let crossings = ((end / 16.).floor() - (x / 16.).floor()).abs();
        self.mark(label)?;
        ensure!(
            distance >= min_distance && crossings >= 2. && self.t.installed[0] > before,
            "No streaming or insufficient flight at {label}: {distance} m, {crossings} boundaries"
        );
        Ok(())
    }

    fn drain(&mut self, brake: usize) -> Result<()> {
        self.frames("brake", brake)?;
        let since = Instant::now();
        loop {
            let r = self.frame("drain")?;
            if self.recovered(&r) {
                break;
            }
            ensure!(
                since.elapsed() < Duration::from_secs(90),
                "Missing guard after braking"
            );
        }
        self.mark("drain")
    }

    fn stream(&mut self) -> Result<()> {
        self.frames("warmup", 150)?;
        for (i, target) in [scene::VISTA, [80.5, 110., 32.5], [96.5, 110., 32.5], SECOND]
            .into_iter()
            .enumerate()
        {
            self.settle(&format!("tp{}", i + 1), target, false)?;
        }
        self.leg("flight", true, 7, 60.)?;
        self.drain(150)?;
        let camera = self.t.game.camera().context("Missing recovery camera")?;
        let seconds = self.t.start.elapsed().as_secs_f64();
        self.t
            .reader
            .capture(&self.t.out, "recovery", SIZE, |enc, c, d| {
                let r = &mut self.t.renderer;
                r.set_water_surface(Some(d), seconds)?;
                r.encode_world(
                    enc,
                    c,
                    d,
                    WorldView {
                        camera,
                        seconds,
                        size: SIZE,
                        equipment: false,
                        actors: &self.meter.actors,
                    },
                )?;
                Ok(())
            })?;
        Ok(())
    }

    fn explore(&mut self, kind: Route, site: [f32; 3]) -> Result<()> {
        self.frames("before_arrival", 38)?;
        self.settle("arrival", site, true)?;
        self.turn(site)?;
        let (legs, duration) = kind.legs();
        for i in 0..legs {
            self.leg(
                &format!("leg_{i:02}"),
                i % 3 != 1,
                duration,
                duration as f32 * 6.,
            )?;
        }
        self.drain(60)?;
        self.settle("observe_site", site, true)?;
        let duration = Duration::from_secs(if kind == Route::Long { 30 } else { 3 });
        let since = Instant::now();
        loop {
            let report = self.frame("observe")?;
            ensure!(
                at(self.t.game.frame().world.body.position, site) && report.near_current == 392
            );
            if since.elapsed() >= duration {
                ensure!(self.recovered(&report));
                break;
            }
        }
        self.mark("observe")
    }

    pub(super) fn play(&mut self, kind: Route, second: bool) -> Result<()> {
        self.mark("startup")?;
        if kind != Route::Stream || !second {
            self.t.command("/fly on")?;
            self.t
                .wait("flight_enable", 10, |g, _| g.frame().world.flying)?;
            self.capture()?;
            self.last = Instant::now();
            if kind == Route::Stream {
                self.stream()?;
            } else {
                self.explore(kind, if second { SECOND } else { scene::VISTA })?;
            }
        }
        ensure!(self.t.renderer.terrain().residents() > 0);
        self.mark("leave")?;
        self.t.stop(false)?;
        let r = &self.t.renderer;
        let plants = r.foliage.residency();
        ensure!(plants.batches == 0 && plants.pending == 0 && plants.instances == 0);
        ensure!(!r.indirect_ready(&self.t.game));
        self.meter.driver = Driver::default();
        self.mark("stopped")
    }
}

#[test]
fn both_sessions_match_reference_intervals() {
    for (kind, total) in [(Route::Smoke, 20), (Route::Long, 600)] {
        let (legs, seconds) = kind.legs();
        assert_eq!(2 * legs as u64 * seconds, total);
        assert_eq!(kind.hz(), 60);
    }
    assert_eq!(Route::Stream.hz(), 120);
}
