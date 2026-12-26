use super::*;

#[derive(Default)]
struct Audio {
    heavy: f32,
    scuff: f32,
    previous: Option<u64>,
    repeated: u32,
    single: u32,
    bundled: u32,
}
impl Audio {
    fn sample(&mut self, c: &Court<'_>) -> Result<()> {
        let tick =
            c.r.c
                .game
                .frame()
                .world
                .online()
                .and_then(|o| o.tick())
                .context("Missing tick")?;
        if let Some(last) = self.previous.replace(tick) {
            match tick.checked_sub(last).context("Time went backwards")? {
                0 => self.repeated += 1,
                1 => self.single += 1,
                _ => self.bundled += 1,
            }
        }
        match c.step() {
            Some(Footstep::Heavy(v)) => self.heavy = self.heavy.max(v),
            Some(Footstep::Scuff(v)) => self.scuff = self.scuff.max(v),
            _ => {}
        }
        Ok(())
    }
    fn check(self) -> Result<()> {
        eprintln!(
            "Guard PCM peak: heavy {}, scuff {}, repeated {}, single {}, bundled {}",
            self.heavy, self.scuff, self.repeated, self.single, self.bundled
        );
        ensure!(
            self.heavy > 0.000032 && self.scuff > 0.000032 && self.single > 0 && self.repeated > 0,
            "Missing audible spatial steps or live ticks"
        );
        Ok(())
    }
}

impl Court<'_> {
    fn aim(&mut self) -> Result<()> {
        if self.r.c.game.capture() == Capture::Free {
            self.r.capture()?;
        }
        let [x, y, z] = self.guard().context("Missing guard to aim at")?.position;
        self.r.aim_at([x, y + 1., z])
    }
    fn swing(&mut self) -> Result<()> {
        if self.hunter() {
            self.aim()?;
            self.r.tap(Key::F)?;
        }
        Ok(())
    }
    pub(super) fn fight(&mut self) -> Result<()> {
        self.aim()?;
        self.watch(1000)?;
        let g = self.guard().context("Missing guard")?;
        let home = if self.hunter() { START } else { WALL };
        ensure!(
            g.hp == 30 && distance(g.position, WEST) < 0.01 && distance(self.feet(), home) < 0.01
        );
        ensure!(
            self.step() == Some(Footstep::Quiet),
            "Guard should be silent at rest"
        );
        self.sync("still")?;
        self.swing()?;
        self.until("Guard crossed column", 5, |c| {
            c.guard()
                .is_some_and(|a| a.hp == 30 && a.position[0] > -384.)
        })?;
        let first = self.guard().unwrap().position;
        ensure!(distance(first, START) > 13., "Late crossing at {first:?}");
        eprintln!("Crossed from column -25 into -24 at {first:?}");
        let mut audio = Audio::default();
        let until = Instant::now() + Duration::from_secs(12);
        loop {
            self.r.frame()?;
            let g = self.guard().context("Lost pursuing guard")?;
            ensure!(
                g.hp == 30 && Instant::now() < until,
                "Pursuit stalled at {:?}",
                g.position
            );
            audio.sample(self)?;
            if distance(g.position, START) < 2.35 {
                break;
            }
        }
        audio.check()?;
        for hp in [20, 10, 0] {
            self.sync(&format!("before-{hp}"))?;
            self.swing()?;
            self.until("Shared melee hit", 5, |c| {
                c.guard().map_or(0, |g| g.hp) == hp
            })?;
            ensure!(self.alongside(if self.hunter() { WALL } else { START }));
            if hp != 0 {
                self.watch(520)?;
            }
        }
        let own = self.r.c.game.frame().world.hp;
        let peer = self.peer().unwrap().hp;
        let (fighter, observer) = if self.hunter() {
            (own, peer)
        } else {
            (peer, own)
        };
        ensure!(
            (1..100).contains(&fighter) && observer == 100,
            "Unexpected encounter HP {fighter}/{observer}"
        );
        ensure!(
            self.guard().is_none() && self.step().is_none(),
            "Dead guard retained"
        );
        eprintln!("Guard HP 30 -> 20 -> 10 -> absent, fighter {fighter}, observer {observer}, no remaining footsteps");
        self.sync("killed")
    }
}

#[test]
fn both_kinds_of_spatial_sample_and_live_progress_are_required() {
    let sample = || Audio {
        heavy: 0.1,
        scuff: 0.01,
        single: 10,
        repeated: 15,
        ..Default::default()
    };
    assert!(sample().check().is_ok());
    for bad in [
        Audio {
            heavy: 0.,
            ..sample()
        },
        Audio {
            scuff: 0.,
            ..sample()
        },
        Audio {
            single: 0,
            ..sample()
        },
        Audio {
            repeated: 0,
            ..sample()
        },
    ] {
        assert!(bad.check().is_err());
    }
}
