//! Run survival utilities in isolation with a fresh D2 initial save each time.
use super::*;
use exa_native_client::{utility::UtilityStatus, Flow};
use fixture::Fixture;
use screen::Screen;

mod fixture;
mod screen;

fn tick(g: &Controller) -> u64 {
    g.frame().world.online().unwrap().tick().unwrap()
}

fn drinks(g: &Controller) -> u32 {
    g.frame()
        .world
        .inventory
        .slots
        .iter()
        .flatten()
        .filter(|item| item.item_id == "exa:drinking_water")
        .map(|item| item.quantity)
        .sum()
}

fn water(g: &Controller, liters: f64) {
    let tank = &g.frame().world.terrain.equipment[&4];
    assert_eq!(tank.contents.len(), 1);
    assert_eq!(tank.contents[0].material, "icheme:water");
    assert!((tank.contents[0].moles * 0.01801528 - liters).abs() < 1e-10);
    assert!((tank.internal_energy_j - liters * 83600.).abs() < 1e-6);
    eprintln!(
        "Atmospheric tank raw water {liters} L, internal energy {} J",
        tank.internal_energy_j
    );
}

fn bag(g: &Controller, coal: u32, water: u32) {
    let inventory = &g.frame().world.inventory;
    for (i, name, n) in [(0, "exa:wood", 2), (11, "exa:coal_ore", coal)] {
        let item = inventory.slots[i].as_ref().unwrap();
        assert_eq!((item.item_id.as_str(), item.quantity), (name, n));
    }
    assert_eq!(inventory.selected, 8);
    assert_eq!(drinks(g), water);
}

impl Screen {
    fn receipt(&self) -> (u64, u64) {
        match self.c.game.utility_status() {
            UtilityStatus::Finished(r) if r.success => (r.id, r.request_id),
            status => panic!("Expected retained successful local receipt, got {status:?}"),
        }
    }

    fn submit(&mut self, name: &str, id: u64, n: u64) {
        assert_eq!(self.c.game.inspection_target().unwrap().id, id);
        self.click(name);
        assert_eq!(
            self.c.game.utility_status(),
            &UtilityStatus::Pending { request_id: n, id }
        );
        self.find(&format!("Local request #{n} queued"));
        self.wait(|g| !matches!(g.utility_status(), UtilityStatus::Pending { .. }));
        let UtilityStatus::Finished(r) = self.c.game.utility_status() else {
            panic!("Missing receipt for local request #{n}");
        };
        assert_eq!((r.request_id, r.id, r.success), (n, id, true), "{r:?}");
        assert!(!r.message.is_empty());
        eprintln!(
            "Local request #{n} for device #{id} {name} complete, {}",
            r.message
        );
        self.find(&format!("上次本人请求 #{n} 已完成"));
        // Use authoritative snapshots to pass the device edit interval without resending.
        let after = tick(&self.c.game) + 7;
        self.wait(|g| tick(g) >= after);
    }

    fn review(&mut self, button: &str, detail: &str, cancel: bool) {
        let previous = self.receipt();
        let before = self.c.game.inspection().unwrap().device.clone();
        self.click(button);
        let panel = self.c.game.utility_panel().unwrap();
        let summary = panel.confirmation.unwrap().summary.to_owned();
        eprintln!("Loss confirmation (cancel={cancel}) {summary}");
        assert!(summary.contains(detail), "{summary}");
        self.find(&summary);
        if before.id == 4 {
            let moles = before.contents[0].moles;
            let energy = before.internal_energy_j;
            assert!(moles > 0. && energy > 0.);
            self.find(&format!("精确损耗　{moles} mol 原水，内能 {energy} J。"));
        }
        if cancel {
            self.click("取消");
            assert!(self.c.game.utility_panel().unwrap().confirmation.is_none());
        }
        assert_eq!(self.receipt(), previous);
        assert_eq!(self.c.game.inspection().unwrap().device, &before);
    }

    fn fuel(&mut self) {
        bag(&self.c.game, 2, 0);
        water(&self.c.game, 3.25);
        self.inspect(1);
        self.find("燃料余量　0 J");
        self.click("第 1 格 ·");
        self.find("装入第 1 格");
        self.click("第 12 格 ·");
        self.find("已选　第 12 格");
        self.drop_load();
        bag(&self.c.game, 2, 0);
        self.submit("装入第 12 格", 1, 1);
        self.find("燃料余量　960 kJ");
        bag(&self.c.game, 1, 0);
        self.review("弃置燃料…", "全部 960000000 mJ 燃料？不返还物品", true);
    }

    fn purify(&mut self) {
        self.inspect(3);
        self.submit("启动", 3, 2);
        self.wait(|g| {
            let d = &g.frame().world.terrain.equipment[&3];
            d.enabled
                && d.reading
                    .as_ref()
                    .is_some_and(|r| r.status.contains("供电不足"))
        });
        self.find("供电不足");
        let before = self.receipt();
        self.click("64 份");
        self.click("整批领取 64 份");
        self.find("饮用水不足");
        assert_eq!(self.receipt(), before);
        self.find("饮用水　可取 0 份");
        bag(&self.c.game, 1, 0);

        self.inspect(1);
        self.submit("启动", 1, 3);
        assert!(self.c.game.inspection().unwrap().device.enabled);
        self.inspect(3);
        self.wait_label("饮用水　可取 6 份");
        water(&self.c.game, 0.25);
        self.click("+1");
        self.click("+1");
        self.submit("整批领取 3 份", 3, 4);
        self.find("饮用水　可取 3 份");
        bag(&self.c.game, 1, 3);
        self.submit("停机", 3, 5);
        assert!(!self.c.game.inspection().unwrap().device.enabled);
        self.inspect(1);
        self.submit("停机", 1, 6);
        assert!(!self.c.game.inspection().unwrap().device.enabled);
        self.review("弃置燃料…", "全部 958200000 mJ 燃料？不返还物品", false);
        self.submit("确认弃置", 1, 7);
        self.find("燃料余量　0 J");
    }

    fn drain(&mut self) {
        self.size = [480, 320];
        self.inspect(4);
        for cancel in [true, false] {
            self.review("排空原水…", "不会获得饮用水", cancel);
        }
        self.find("确认排空");
        let panel = self.c.game.utility_panel().unwrap();
        let confirm = panel.confirmation.unwrap().confirm;
        self.expand_details();
        self.find("收起详情");
        self.find("水　13.877 mol");
        self.find("内能　20900.000 J");
        let panel = self.c.game.utility_panel().unwrap();
        assert_eq!(panel.confirmation.unwrap().confirm, confirm);
        self.submit("确认排空", 4, 8);
        self.size = [1280, 800];
    }

    fn verify(&mut self) {
        bag(&self.c.game, 1, 3);
        let devices = &self.c.game.frame().world.terrain.equipment;
        assert!(!devices[&1].enabled && !devices[&3].enabled);
        assert!(devices[&4].contents.is_empty());
        assert_eq!(devices[&4].internal_energy_j, 0.);
        self.inspect(1);
        self.find("燃料余量　0 J");
        self.inspect(3);
        self.find("饮用水　可取 3 份");
    }
}

#[test]
#[ignore = "Requires exclusive local TLS QUIC, fresh survival utility fixture and isolated user directory"]
fn survival_utility_ui() {
    let fixture = Fixture::claim();
    let mut d = fixture.login();
    d.fuel();
    d.purify();
    d.drain();
    d.verify();
    let slots = d.c.game.frame().world.inventory.slots.clone();
    let mut devices = d.c.game.frame().world.terrain.equipment.clone();
    // Rebuild instrument readings from the running circuit and preserve each device fact.
    for device in devices.values_mut() {
        device.reading = None;
    }
    fixture.save(d);
    let mut reopened = fixture.login();
    reopened.verify();
    let world = reopened.c.game.frame().world;
    assert_eq!(world.inventory.slots, slots);
    for device in world.terrain.equipment.values() {
        let mut actual = device.clone();
        actual.reading = None;
        assert_eq!(actual, devices[&device.id]);
    }
    fixture.save(reopened);
}
