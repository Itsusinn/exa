use super::*;

impl Court<'_> {
    fn send(&mut self, line: &str) -> Result<()> {
        let r = &mut self.r;
        if r.c.game.capture() == Capture::Free {
            r.capture()?;
        }
        r.command_key(Key::Slash, Some("/"))?;
        r.frame()?;
        ensure!(r.c.ui.editing() && r.c.game.capture() == Capture::Free);
        let tail = if let Some(command) = line.strip_prefix('/') {
            command
        } else {
            r.command_key(Key::Other(8), None)?;
            r.frame()?;
            line
        };
        r.command_key(Key::Other(0), Some(tail))?;
        ensure!(r.frame()?.has(line), "Missing draft {line}");
        r.command_key(Key::Enter, None)?;
        r.frame()?;
        r.command_key(Key::Escape, None)?;
        r.frame()?;
        ensure!(!r.c.ui.editing());
        Ok(())
    }

    pub(super) fn arrive(&mut self, stage: &str) -> Result<()> {
        self.until("Sandbox connection", 35, |c| {
            let f = c.r.c.game.frame();
            f.flow == Flow::World
                && f.connected
                && !f.local_running
                && f.world.ready
                && f.world.terrain.blocks.len() == 392
                && f.world.survival.is_none()
                && f.world.online().is_some_and(|o| o.allows_input())
        })?;
        self.sync(&format!("{stage}-joined"))?;
        self.until("Other player", 8, |c| c.peer().is_some())?;
        let id = self.r.c.game.frame().world.player_id;
        let remote = self.peer().unwrap().id;
        let message = format!("court-{stage}-{}", self.index + 1);
        let expected = format!("Player {remote}: court-{stage}-{}", 2 - self.index);
        self.send(&message)?;
        self.until("Peer chat", 6, |c| {
            c.r.c
                .game
                .frame()
                .world
                .log
                .iter()
                .any(|l| l.text == expected)
        })?;
        eprintln!("{stage} player {id}, peer {remote}, chat received");
        self.sync(&format!("{stage}-chat"))
    }

    pub(super) fn travel(&mut self, p: Point) -> Result<()> {
        self.watch(650)?;
        let [x, y, z] = p;
        self.send(&format!("/tp {x} {y} {z}"))?;
        self.until("Teleport", 24, |c| distance(c.feet(), p) < 0.025)?;
        self.watch(750)?;
        self.until("Destination terrain", 25, |c| {
            let w = c.r.c.game.frame().world;
            distance(c.feet(), p) < 0.025 && w.terrain.blocks.len() == 392
        })
    }

    pub(super) fn boundary(&mut self) -> Result<()> {
        if self.hunter() {
            self.travel(START)?;
        } else {
            self.send("/fly on")?;
            self.until("Flight", 5, |c| c.r.c.game.frame().world.flying)?;
        }
        for dx in [48, 49] {
            let high = [WEST[0] + dx as f32, 90., WEST[2]];
            if !self.hunter() {
                self.travel(high)?;
            }
            self.sync(&format!("dx-{dx}"))?;
            let other = if self.hunter() { high } else { START };
            self.until("Peer at boundary", 8, |c| c.alongside(other))?;
            self.watch(400)?;
            let visible = self.hunter() || dx == 48;
            ensure!(
                self.guard().map(|a| a.hp) == visible.then_some(30),
                "Guard boundary at {dx}"
            );
            eprintln!("Guard at dx {dx}, visible {visible}");
            self.sync(&format!("seen-{dx}"))?;
        }
        if !self.hunter() {
            self.travel(WALL)?;
            self.send("/fly off")?;
            self.until("Grounded", 6, |c| {
                let w = c.r.c.game.frame().world;
                !w.flying && w.body.grounded
            })?;
        }
        self.sync("stationed")?;
        self.until("Both stationed", 6, |c| {
            c.alongside(if c.hunter() { WALL } else { START })
                && c.guard().is_some_and(|a| a.hp == 30)
        })
    }

    pub(super) fn reconnect(&mut self, turn: usize) -> Result<()> {
        let f = self.r.c.game.frame();
        let prev = (f.world.player_id, f.generation, f.frontier_source);
        let peer = self.peer().context("Missing peer before reconnect")?.id;
        let owner = turn == self.index;
        if owner {
            let r = &mut self.r;
            let e = r.c.game.disconnect();
            r.c.apply(e, &Forbidden);
            r.wait("Disconnect", |g| {
                let f = g.frame();
                f.flow == Flow::Home && !f.connected && !f.shutdown_pending
            })?;
            r.frame()?;
            ensure!(r.c.game.frame().world.actors.is_empty() && self.step().is_none());
        } else {
            self.until("Old peer removed", 10, |c| c.peer().is_none())?;
        }
        self.sync(&format!("offline-{turn}"))?;
        if owner {
            let e = self.r.c.game.start(&self.r.start, Mode::Multiplayer)?;
            self.r.c.apply(e, &Forbidden);
        }
        self.arrive(&format!("round-{turn}"))?;
        let f = self.r.c.game.frame();
        let current = (f.world.player_id, f.generation, f.frontier_source);
        if owner {
            ensure!(
                current.0 != prev.0
                    && current.1 > prev.1
                    && current.2 != prev.2
                    && self.peer().unwrap().id == peer
            );
        } else {
            ensure!(current == prev && self.peer().unwrap().id != peer);
        }
        self.sync(&format!("replaced-{turn}"))
    }
}
