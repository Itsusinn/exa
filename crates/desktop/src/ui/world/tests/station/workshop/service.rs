use super::{
    super::drive::{bag, change},
    Channel, Key, Run,
};
use anyhow::{ensure, Context, Result};
use exa_client_runtime::frontier::Selection;

const FRAME: &str = "exa:vehicle/frame";
const BOX: &str = "exa:vehicle/cargo_box";
const ENGINE: &str = "exa:vehicle/engine";
const AXLE: &str = "exa:vehicle/axle";
const SEAT: &str = "exa:vehicle/seat";
const SCRAP: &str = "exa:craft/scrap";
const PLANK: &str = "exa:plank";

// Net personal bag changes, independent of the server inventory code.
const JOBS: [(&str, Option<(&str, i32)>); 19] = [
    ("放置车架 · 背包 10", Some((FRAME, -1))),
    ("安装前轴 · 背包 11 轮轴", Some((AXLE, -1))),
    ("安装后轴 · 背包 12 轮轴", Some((AXLE, -1))),
    ("安装车座 · 背包 13 驾驶座", Some((SEAT, -1))),
    ("安装动力机 · 背包 14 动力机", Some((ENGINE, -1))),
    ("安装货箱 · 背包 15 货箱", Some((BOX, -1))),
    ("加燃料 · 背包 16 木板", Some((PLANK, -1))),
    ("拆除动力机", None),
    ("存入 · 背包 16 木板 × 2", Some((PLANK, -2))),
    ("取出 × 1", Some((PLANK, 1))),
    ("取出 × 1", Some((PLANK, 1))),
    ("拆除货箱", Some((BOX, 1))),
    ("确认丢弃", None),
    ("拆除动力机", Some((ENGINE, 1))),
    ("结束检查", None),
    ("检查车辆", None),
    ("维修后轴 · 背包 17 废金属", Some((SCRAP, -1))),
    ("拆除后轴", Some((AXLE, 1))),
    ("收回车架", Some((FRAME, 1))),
];

fn assembled(n: usize) -> [Option<u8>; 5] {
    let mut parts = [None; 5];
    for (i, p) in parts.iter_mut().enumerate() {
        if n >= i + 2 && !(i == 4 && n >= 12 || i == 3 && n >= 14) {
            *p = Some(100);
        }
    }
    parts
}

fn revision(n: usize) -> u64 {
    match n {
        1..=7 => n as u64,
        8..=14 => n as u64 - 1,
        _ => 13,
    }
}

impl Run {
    fn fleet(&self, n: usize, owner: bool) -> Result<()> {
        let w = self.c.game.frame().world;
        let o = w.online().context("Lost connection")?;
        let rows = o.scene().context("Missing public scene")?.rows();
        let v = rows.vehicle(2).context("New frame missing")?;
        let fuel = if (7..=12).contains(&n) { 60_000_000 } else { 0 };
        ensure!(
            v.target.revision == revision(n)
                && v.durability == assembled(n)
                && v.fuel_millijoules == fuel,
            "Unexpected frame state at request {n}, revision {}, fuel {}, parts {:?}",
            v.target.revision,
            v.fuel_millijoules,
            v.durability
        );
        if n == 19 {
            ensure!(rows.vehicle(1).is_none(), "Retired frame still visible");
        } else {
            let old = rows.vehicle(1).context("Damaged vehicle missing")?;
            let rear = match n {
                17 => Some(100),
                18 => None,
                _ => Some(85),
            };
            ensure!(
                old.durability == [None, rear, None, None, None]
                    && old.target.revision == 2 + n.saturating_sub(16) as u64
            );
        }
        if !owner {
            return Ok(());
        }
        let p = o.private().context("Missing private view")?;
        ensure!(p
            .vehicle_result
            .as_ref()
            .is_some_and(|r| r.request_id == n as u64 && r.success == (n != 8)));
        if matches!(n, 15 | 19) {
            ensure!(p.selection.is_none());
            return Ok(());
        }
        let Some(Selection::Vehicle(cargo)) = &p.selection else {
            anyhow::bail!("Vehicle inspection missing at request {n}")
        };
        let id = if n >= 16 { 1 } else { 2 };
        ensure!(rows.vehicle(id).is_some_and(|v| v.target == cargo.target));
        if (6..=11).contains(&n) {
            let slots = cargo.slots.as_ref().context("Missing cargo box")?;
            ensure!(slots.len() == 9 && slots[..8].iter().all(Option::is_none));
            let amount = match n {
                9 => Some(2),
                10 => Some(1),
                _ => None,
            };
            ensure!(
                slots[8].as_ref().map(|e| (e.item_id.as_str(), e.quantity))
                    == amount.map(|q| (PLANK, q))
            );
        } else {
            ensure!(cargo.slots.is_none());
        }
        Ok(())
    }

    fn navigate_service(&mut self, n: usize) -> Result<()> {
        match n {
            2 | 17 => self.choose("装配与维护", None)?,
            9 => {
                self.choose("返回车辆", None)?;
                self.choose("货箱 0/9", None)?;
                self.choose("货箱 9 · 空", Some(1020.))?;
            }
            12 => {
                self.choose("返回货箱", None)?;
                self.choose("返回车辆", None)?;
                self.choose("装配与维护", None)?;
            }
            13 => {
                self.choose("丢弃燃料…", Some(1020.))?;
                // Enter must activate the safe default, even after pointer navigation.
                let prompt = self.frame()?;
                ensure!(
                    prompt.has("将永久丢弃全部 60000000 mJ")
                        && prompt.hit("取消").is_some()
                        && prompt.hit("确认丢弃").is_some(),
                    "Incomplete discard prompt"
                );
                let before = self.c.game.frame().world.inventory.clone();
                self.tap(Key::Enter)?;
                let cancelled = self.frame()?;
                self.fleet(12, true)?;
                ensure!(
                    before == self.c.game.frame().world.inventory
                        && matches!(
                            self.receipt(Channel::Vehicle),
                            super::Status::Completed(12, _)
                        )
                );
                ensure!(
                    cancelled.has("60000000 /")
                        && cancelled.hit("返回车辆").is_some()
                        && !cancelled.has("确认丢弃"),
                    "Fuel changed or confirmation remained open on cancel"
                );
                self.choose("丢弃燃料…", Some(1020.))?;
            }
            15 => self.choose("返回车辆", None)?,
            16 => {
                self.tap(Key::Escape)?;
                self.open_at(std::f32::consts::PI, -0.4)?;
            }
            _ => (),
        }
        Ok(())
    }

    pub(super) fn service(&mut self, observer: &mut Run) -> Result<()> {
        for (i, (label, delta)) in JOBS.into_iter().enumerate() {
            let n = i + 1;
            self.navigate_service(n)
                .with_context(|| format!("Navigation before request {n}"))?;
            let mut expected = bag(&self.c.game);
            let before = self.c.game.frame().world.inventory.clone();
            if let Some((item, k)) = delta {
                change(&mut expected, item, k)?;
            }
            self.click_request(Channel::Vehicle, n as u64, label, n != 8)?;
            let inv = &self.c.game.frame().world.inventory;
            ensure!(
                bag(&self.c.game) == expected
                    && inv.revision == before.revision + u64::from(delta.is_some()),
                "Bag mismatch at request {n}"
            );
            if delta.is_none() {
                ensure!(inv == &before);
            }
            if n <= 6 {
                ensure!(inv.slots[n + 8].is_none());
            }
            if n == 7 {
                ensure!(inv.slots[15].as_ref().is_some_and(|s| s.quantity == 2));
            }
            if n == 9 {
                ensure!(inv.slots[15].is_none());
            }
            if n == 17 {
                ensure!(inv.slots[16].is_none());
            }
            self.fleet(n, true)
                .with_context(|| format!("Owner after request {n}"))?;
            let end = super::Instant::now() + super::Duration::from_secs(2);
            loop {
                observer.frame()?;
                let result = observer.fleet(n, false);
                if result.is_ok() || super::Instant::now() >= end {
                    result?;
                    break;
                }
            }
            observer.verify_trade()?;
            eprintln!(
                "Workshop request #{n}, success {}, inventory {}, new frame v{}",
                n != 8,
                inv.revision,
                revision(n)
            );
        }
        Ok(())
    }
}

#[test]
fn rejection_and_nonmutating_requests_do_not_consume_materials() {
    let free: Vec<_> = JOBS
        .iter()
        .enumerate()
        .filter_map(|(i, j)| j.1.is_none().then_some(i + 1))
        .collect();
    assert_eq!(free, [8, 13, 15, 16]);
    assert_eq!(revision(7), revision(8));
    assert_eq!(assembled(7), assembled(8));
    assert_eq!(assembled(14), [Some(100), Some(100), Some(100), None, None]);
}
