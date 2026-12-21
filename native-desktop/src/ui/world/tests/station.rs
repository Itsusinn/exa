//! M8j1 单人生存建站。仅 CPU 虚拟键鼠、生产布局及本机权威回环。
#![cfg(feature = "window-check")]

mod archive;
mod build;
mod craft;
mod driver;
mod fixture;
mod operation;

use crate::check::station::plan;
use crate::ui::tests::Forbidden;
use anyhow::{ensure, Context, Result};
use craft::Ledger;
use driver::Run;
use exa_native_client::{settings::Mode, Flow};
use fixture::Fixture;
use std::time::{Duration, Instant};

impl Run {
    fn enter(&mut self, count: usize) -> Result<()> {
        self.wait_station(count)?;
        build::devices(&self.c.game, count)
    }

    fn wait_station(&mut self, count: usize) -> Result<()> {
        self.wait("单人生存登录", |g| {
            let f = g.frame();
            f.flow == Flow::World
                && f.connected
                && f.local_running
                && f.frontier_source.is_some()
                && f.world.ready
                && f.world.body.grounded
                && f.world.terrain.equipment.len() == count
                && g.craft_state().owner.is_some()
                && f.world
                    .online()
                    .is_some_and(|o| o.allows_input() && o.tick().is_some())
        })?;
        let f = self.c.game.frame();
        let online = f.world.online().context("缺在线状态")?;
        ensure!(Some(online.source().connection) == f.frontier_source);
        ensure!(online
            .private()
            .is_some_and(|p| p.generation == 1 && p.player_id == f.world.player_id));
        Ok(())
    }

    fn exercise(&mut self, fixture: &mut Fixture) -> Result<()> {
        self.enter(0)?;
        let start = self.c.game.frame().world.body.position;
        ensure!(start[0] == 30.5 && start[2] == 43.5 && (start[1] - 48.).abs() < 0.01);
        let mut book = Ledger::new();
        self.craft(&mut book)?;
        self.construct(&mut book)?;

        let f = self.c.game.frame();
        let (generation, source) = (f.generation, f.frontier_source);
        let w = f.world;
        let position = w.authoritative_body().position;
        let tick = w.online().and_then(|o| o.tick()).context("缺停服前时刻")?;
        let mut inventory = w.inventory.clone();
        inventory.revision = 0;
        let facts: Vec<_> = w
            .terrain
            .equipment
            .values()
            .map(|d| {
                let mut saved = d.clone();
                saved.reading = None;
                saved
            })
            .collect();
        let effects = self.c.game.disconnect();
        self.c.apply(effects, &Forbidden);
        self.wait("首次停服", |g| {
            let f = g.frame();
            f.flow == Flow::Home && !f.connected && !f.local_running && !f.shutdown_pending
        })?;
        fixture.stopped()?;

        let effects = self.c.game.start(&self.start, Mode::Survival)?;
        self.c.apply(effects, &Forbidden);
        self.enter(15)?;
        let reopened = self.c.game.frame();
        ensure!(reopened.generation > generation && reopened.frontier_source != source);
        let w = reopened.world;
        ensure!(w.inventory == inventory);
        ensure!(w.online().and_then(|o| o.tick()).is_some_and(|t| t >= tick));
        ensure!(w
            .body
            .position
            .into_iter()
            .zip(position)
            .all(|(a, b)| (a - b).abs() < 0.01));
        for expected in facts {
            let mut actual = w
                .terrain
                .equipment
                .get(&expected.id)
                .context("重开后缺设备")?
                .clone();
            actual.reading = None;
            ensure!(actual == expected, "重开设备事实变化 #{}", expected.id);
        }
        book.audit(&self.c.game, 0, 15)?;
        book.final_stock(&self.c.game)?;
        self.capture()
    }

    fn quit(&mut self) -> Result<()> {
        let effects = self.c.game.request_exit();
        self.c.apply(effects, &Forbidden);
        let end = Instant::now() + Duration::from_secs(45);
        while self.c.game.frame().flow != Flow::Exited {
            ensure!(Instant::now() < end, "退出超时");
            std::thread::sleep(Duration::from_millis(10));
            let now = Instant::now();
            self.c
                .tick_world((now - self.last).as_secs_f32(), &Forbidden);
            self.last = now;
        }
        let f = self.c.game.frame();
        ensure!(!f.connected && !f.local_running && !f.shutdown_pending && !f.local_error);
        Ok(())
    }
}

#[test]
#[ignore = "须独占本机 TLS QUIC，使用全新 EXA_UTILITY_RUN 与 EXA_STATION_RUN"]
fn survival_station_construction() -> Result<()> {
    let mut fixture = Fixture::claim()?;
    let mut run = match Run::open(&fixture) {
        Ok(run) => run,
        Err(first) => {
            if fixture.unchanged().is_err() {
                eprintln!("初始化失败后源档复核失败");
            }
            return Err(first);
        }
    };
    let result = run.exercise(&mut fixture);
    // 即使路线已失败，也逐项收尾。保留首个错误和所有后续检查的结果。
    let mut first = result.err();
    for (stage, check) in [
        ("退出", run.quit()),
        ("源档复核", fixture.unchanged()),
        ("双锁和停服档", fixture.stopped()),
    ] {
        if let Err(error) = check {
            eprintln!("{stage}失败");
            first.get_or_insert(error);
        }
    }
    if let Some(error) = first {
        return Err(error);
    }
    eprintln!("单人生存建站完成，制作与建造各 15 笔，同身份重开后已停服并释放双锁");
    Ok(())
}
