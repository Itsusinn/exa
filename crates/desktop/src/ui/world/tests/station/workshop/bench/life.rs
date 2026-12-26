use super::*;

impl Bench<'_> {
    fn credentials(&self) -> (u32, u64, u32) {
        let f = self.r.c.game.frame();
        (
            f.world.player_id,
            f.generation,
            peer(&self.r.c.game).expect("No second player"),
        )
    }

    fn reconnect(&mut self, old: (u32, u64, u32)) -> Result<()> {
        let start = self.prepare(Task::Bar)?;
        self.begin(Task::Bar)?;
        let v = self.r.c.game.craft_state();
        let cancel = v.cancel.context("Missing cancellation ticket")?;
        let left = v.owner.unwrap().active.as_ref().unwrap().remaining_ticks;
        ensure!(left > 60, "Late disconnect");
        let now = jobs::second(&self.r.c.game)?;
        let r = &mut self.r;
        let f = r.c.game.frame();
        let source = f.frontier_source.context("Missing previous source")?;
        let e = r.c.game.disconnect();
        r.c.apply(e, &Forbidden);
        r.wait("Disconnect", |g| {
            let f = g.frame();
            f.flow == Flow::Home && !f.connected && !f.shutdown_pending
        })?;
        r.frame()?;
        ensure!(r.c.game.craft_state().owner.is_none() && r.c.ui.world.ui.panel == Panel::None);
        pair::barrier(self.user, self.other, "absent")?;
        let e = r.c.game.start(&r.start, Mode::Multiplayer)?;
        r.c.apply(e, &Forbidden);
        warehouse::ready(r)?;
        r.wait("Private state after disconnect", |g| {
            peer(g).is_some() && g.craft_state().owner.is_some()
        })?;
        ensure!(r
            .c
            .game
            .frame()
            .frontier_source
            .is_some_and(|s| s != source));
        let new = self.credentials();
        ensure!(new.0 != old.0 && new.1 > old.1 && new.2 == old.2);
        self.book.revision = 0;
        self.clean()?;
        self.open()?;
        for ticket in [start, cancel] {
            let g = &mut self.r.c.game;
            let scope = g.frame().scope;
            ensure!(
                matches!(
                    g.dispatch(scope, Command::Craft(ticket)).dispatch,
                    Some(Err(CommandError::Stale))
                ),
                "Old ticket survived reconnect"
            );
        }
        self.r.wait("Past the old deadline", |g| {
            jobs::second(g).is_ok_and(|s| s >= now + 7)
        })?;
        self.clean()?;
        eprintln!("Disconnected with {left} steps left, both tickets stale, no settlement");
        self.close()
    }

    pub(super) fn interrupt(&mut self) -> Result<()> {
        self.sync("joined")?;
        let old = self.credentials();
        if self.maker() {
            self.reconnect(old)?;
        } else {
            let before = self.r.c.game.craft_state().owner.unwrap().clone();
            self.r.wait("Absent maker", |g| peer(g).is_none())?;
            self.sync("absent")?;
            self.r
                .wait("Returning maker", |g| peer(g).is_some_and(|id| id != old.2))?;
            let new = self.credentials();
            ensure!(old.0 == new.0 && old.1 == new.1 && old.2 != new.2);
            ensure!(self.r.c.game.craft_state().owner == Some(&before));
        }
        self.sync("returned")?;
        self.book.check(self.r)
    }

    pub(super) fn succession(&mut self) -> Result<()> {
        self.r.allow_death = self.maker();
        let end = Instant::now() + Duration::from_secs(109);
        loop {
            self.r.frame()?;
            let w = self.r.c.game.frame().world;
            let s = w.survival.as_ref().context("No survival state")?;
            ensure!(Instant::now() < end, "No public drop");
            if s.remains.is_empty() {
                continue;
            }
            ensure!(
                s.remains.len() == 1
                    && s.remains[0].id == 1
                    && w.dead() == self.maker()
                    && s.death_cause.is_some() == self.maker()
            );
            if self.maker() {
                ensure!(
                    usize::from(s.remains[0].stacks) == self.book.slots.as_array().unwrap().len()
                );
                ensure!(
                    w.hp == 0 && w.inventory.is_empty() && self.r.c.game.capture() == Capture::Free
                );
                ensure!(
                    self.r.frame()?.has("第 1 代结束 · 脱水"),
                    "Missing private dehydration notice"
                );
            } else {
                self.book.check(self.r)?;
            }
            break;
        }
        self.sync("drop")?;
        if self.maker() {
            self.r.choose("创建下一代角色", None)?;
            self.r.wait("Successor", |g| {
                let w = g.frame().world;
                !w.dead()
                    && w.body.grounded
                    && w.survival
                        .as_ref()
                        .is_some_and(|s| s.life.generation == 2 && s.needs.near_spawn)
                    && g.craft_state()
                        .owner
                        .is_some_and(|o| o.progression.generation() == 2)
            })?;
            self.r.allow_death = false;
            self.book.inherit(self.r)?;
            self.clean()?;
            self.profession(1)?;
        }
        self.sync("successor")?;
        self.book.check(self.r)
    }

    pub(super) fn verify(&mut self, stage: &str) -> Result<()> {
        self.r.wait("Restored players and public drop", |g| {
            peer(g).is_some()
                && g.frame()
                    .world
                    .survival
                    .as_ref()
                    .is_some_and(|s| s.remains.len() == 1 && s.death_cause.is_none())
        })?;
        if !self.maker() {
            self.chest(true)?;
            aisle::close(self.r)?;
        }
        self.open()?;
        self.r.choose("职业与技能", None)?;
        let v = self.r.c.game.craft_state();
        ensure!(
            v.pending_id.is_none()
                && v.owner.unwrap().active.is_none()
                && v.skills.iter().all(|s| s.select.is_none())
        );
        let heading = format!("第 {} 代　·　{}", self.book.generation, self.book.job);
        ensure!(self.r.frame()?.has(&heading), "Missing final profession");
        self.record(stage)?;
        self.close()?;
        self.sync("verified")
    }
}
