//! M8j2 生存站运行。仅通过虚拟输入操作，停服后另行调用原 F1c 审计。
use super::{Flow, Forbidden, Mode, Run};
use anyhow::{ensure, Context, Result};
use copy::Copy as StationCopy;
use exa_native_client::{input::Key, inventory::Gather, utility::UtilityStatus, Controller};
use record::{Balance, Book};
use std::time::{Duration, Instant};

// 只排除派生仪表。保留所有设备字段，避免只比较显示时取整后的升数。
macro_rules! facts {
    ($g:expr) => {{
        let mut devices = $g
            .frame()
            .world
            .terrain
            .equipment
            .values()
            .cloned()
            .collect::<Vec<_>>();
        for d in &mut devices {
            d.reading = None;
        }
        devices.sort_by_key(|d| d.id);
        devices
    }};
}

mod copy;
mod input;
mod record;
mod water;

const NORTH: (f32, f32) = (30.5, 34.5);
const NEEDS: [&str; 3] = [
    "已使用 饮用水",
    "已从水面饮水",
    "已领取口粮和饮用水各一份、绷带两件",
];

fn seconds(g: &Controller) -> Result<u64> {
    Ok(g.frame()
        .world
        .calendar
        .context("缺世界时钟")?
        .1
        .elapsed_seconds())
}

impl Run {
    fn stable(&mut self, book: &mut Book, label: &str) -> Result<()> {
        let before = facts!(&self.c.game);
        let until = seconds(&self.c.game)? + 2;
        let end = Instant::now() + Duration::from_secs(12);
        loop {
            self.frame()?;
            ensure!(
                self.c.game.frame().connected
                    && Instant::now() < end
                    && facts!(&self.c.game) == before,
                "{label} 期间设备变化或超时"
            );
            if seconds(&self.c.game)? >= until {
                return book.mark(&self.c.game, label);
            }
        }
    }

    fn need(&mut self, key: Key, id: u64, rev: u64) -> Result<()> {
        let before = self.c.game.frame();
        let owner = (
            before.generation,
            before.frontier_source,
            before.world.player_id,
        );
        let old = &before.world.survival.as_ref().context("缺生存状态")?.needs;
        ensure!(old.request_id + 1 == id && old.claim_in == 0);
        let water = old.water;
        self.tap(key)?;
        self.wait("本人生存回执", |g| {
            g.frame()
                .world
                .survival
                .as_ref()
                .is_some_and(|s| s.needs.request_id >= id)
        })?;
        let f = self.c.game.frame();
        let n = &f.world.survival.as_ref().context("缺生存回执")?.needs;
        ensure!(
            owner == (f.generation, f.frontier_source, f.world.player_id)
                && n.request_id == id
                && n.feedback.starts_with(NEEDS[id as usize - 1])
        );
        ensure!(f.world.inventory.revision == rev && (n.water > water) == (id < 3));
        ensure!(id != 2 || n.near_spawn);
        eprintln!("本人生存请求 #{id} {key:?} 已完成");
        Ok(())
    }

    fn drink(&mut self, book: &mut Book) -> Result<()> {
        let before = Balance::read(&self.c.game)?;
        self.travel(&[(32.5, 34.5), (32.5, 36.5)])?;
        self.inspect_device(8)?;
        // 默认一份时「单份」不可点击。先调至十一，再验证重置和加十。
        for label in ["+10", "单份", "+10"] {
            self.click_device(8, label)?;
        }
        ensure!(Balance::read(&self.c.game)? == before);
        self.submit(8, "整批领取 11 份", 9)?;
        let after = Balance {
            stock: before.stock - 11,
            ..before
        };
        ensure!(Balance::read(&self.c.game)? == after);
        book.mark(&self.c.game, "collected")?;
        self.travel(&[])?;
        self.select_bar(0)?;
        self.wait("自然口渴", |g| {
            g.frame()
                .world
                .survival
                .as_ref()
                .is_some_and(|s| s.needs.water < 9990)
        })?;
        self.need(Key::U, 1, 6)?;
        book.mark(&self.c.game, "U")?;
        self.travel(&[(32.5, 34.5), (25.5, 34.5), (25.5, 37.5)])?;
        self.aim_at([25.5, 48., 39.5])?;
        self.wait("瞄准水面并再次口渴", |g| {
            g.inventory().and_then(|v| v.gather_hint()) == Some(Gather::Drink)
                && g.frame()
                    .world
                    .survival
                    .as_ref()
                    .is_some_and(|s| s.needs.water < 9995)
        })?;
        book.mark(&self.c.game, "pond")?;
        let bag = self.c.game.frame().world.inventory.clone();
        self.need(Key::H, 2, 6)?;
        ensure!(self.c.game.frame().world.inventory == bag);
        book.mark(&self.c.game, "H")?;
        self.need(Key::K, 3, 7)?;
        ensure!(Balance::read(&self.c.game)? == after);
        book.mark(&self.c.game, "K")
    }

    fn reopen_station(&mut self, book: &mut Book, copy: &mut StationCopy) -> Result<()> {
        self.travel(&[(25.5, 34.5), (26., 35.)])?;
        self.select_bar(1)?;
        self.travel(&[(34.5, 35.), NORTH])?;
        book.mark(&self.c.game, "before-restart")?;
        let before = facts!(&self.c.game);
        let w = self.c.game.frame().world;
        let pos = w.authoritative_body().position;
        let mut bag = w.inventory.clone();
        bag.revision = 0;
        let effects = self.c.game.disconnect();
        self.c.apply(effects, &Forbidden);
        self.wait("首次停服", |g| {
            let f = g.frame();
            f.flow == Flow::Home && !f.local_running && !f.connected && !f.shutdown_pending
        })?;
        copy.stopped()?;
        let effects = self.c.game.start(&self.start, Mode::Survival)?;
        self.c.apply(effects, &Forbidden);
        self.wait_station(15)?;
        self.wait("重开仍断电", water::stopped)?;
        let w = self.c.game.frame().world;
        ensure!(
            w.inventory == bag
                && facts!(&self.c.game) == before
                && self.c.game.utility_status() == &UtilityStatus::Idle
        );
        ensure!(pos
            .into_iter()
            .zip(w.authoritative_body().position)
            .all(|(a, b)| (a - b).abs() < 0.01));
        self.stable(book, "reopened")?;
        self.inspect_device(15)?;
        ensure!(facts!(&self.c.game) == before && water::stopped(&self.c.game));
        book.mark(&self.c.game, "final")
    }

    fn operate(&mut self, book: &mut Book, copy: &mut StationCopy) -> Result<()> {
        self.enter(15)?;
        let [x, y, z] = self.c.game.frame().world.authoritative_body().position;
        ensure!((x - NORTH.0).hypot(z - NORTH.1) < 0.1 && (y - 48.).abs() < 0.01);
        ensure!(self.c.game.utility_status() == &UtilityStatus::Idle);
        book.mark(&self.c.game, "initial")?;
        self.supply(book)?;
        self.transfer(book)?;
        self.disconnect_wire(book)?;
        self.protect(book)?;
        self.drink(book)?;
        self.reopen_station(book, copy)
    }
}

#[test]
#[ignore = "独占单人 TLS 回环，仅从已停服的 EXA_STATION_RUN 复制到全新 EXA_UTILITY_RUN"]
fn survival_station_operation() -> Result<()> {
    let mut copy = StationCopy::claim()?;
    let mut book = Book::new(&copy)?;
    let mut run = match Run::open_paths(&copy.root, &copy.save) {
        Ok(r) => r,
        Err(first) => {
            if copy.unchanged().is_err() {
                eprintln!("初始化失败后源档检查失败");
            }
            return Err(first);
        }
    };
    let mut first = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run.operate(&mut book, &mut copy)
    }))
    .unwrap_or_else(|_| Err(anyhow::anyhow!("运行路线异常中止")))
    .err();
    drop(book);
    for (stage, result) in [
        ("退出", run.quit()),
        ("源档复核", copy.unchanged()),
        ("停服与双锁", copy.stopped()),
    ] {
        if let Err(error) = result {
            eprintln!("{stage}失败");
            first.get_or_insert(error);
        }
    }
    if let Some(error) = first {
        return Err(error);
    }
    eprintln!("生存站运行完成，25 个阶段、9 条设备回执、3 条生存回执，重开后停服并释放双锁");
    Ok(())
}
