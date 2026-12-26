use super::*;
use crate::vitals;
use exa_protocol::{BodyPart, DressingView, BANDAGE, DRINK};

impl Driver {
    pub(super) fn alerts(&mut self) -> Vec<String> {
        let frame = frame(&self.game, &self.world, self.demo, self.generation);
        let view = View::new(&self.game, self.panel, &self.settings);
        let mut pass = self
            .hud
            .begin(&self.ctx, &frame, &mut RawInput::default(), view);
        pass.now = self.time;
        pass.alerts().into_iter().map(|row| row.text).collect()
    }

    fn needs(&mut self) -> &mut NeedsView {
        &mut self.world.survival.as_mut().unwrap().needs
    }
}

#[test]
fn fatigue_warns_before_each_melee_penalty_and_stays_quiet_while_resting() {
    let mut d = Driver::new();
    for (value, state) in [
        (5499, ""),
        (5500, "近战将变慢"),
        (5999, "近战将变慢"),
        (6000, "近战变慢"),
        (8499, "近战变慢"),
        (8500, "近战将更慢"),
        (8999, "近战将更慢"),
        (9000, "极度疲劳"),
        (10000, "极度疲劳"),
    ] {
        d.needs().fatigue = value;
        let warnings = d.alerts();
        if state.is_empty() {
            assert!(warnings.is_empty());
        } else {
            assert_eq!(warnings, [format!("{state} · 身体页短休")]);
        }
    }
    d.needs().rest = Some(RestView {
        action_id: 8,
        remaining_seconds: 100,
        healing_blocked: false,
        heal_in: 5,
    });
    assert!(d.alerts().is_empty());
    d.idle();
    assert!(d.labels.contains("短休 100 秒") && !d.labels.contains("秒后回血"));
    d.world.hp = 95;
    d.idle();
    assert!(d.labels.contains("5 秒后回血"));
    d.needs().rest.as_mut().unwrap().remaining_seconds = 4;
    d.idle();
    assert!(!d.labels.contains("秒后回血"));
}

#[test]
fn low_supplies_use_actual_slot_and_controls_without_guessing_a_deadline() {
    let mut d = Driver::new();
    for edge in [Edge::Press, Edge::Release] {
        let _ = d
            .game
            .event(input::Event::Button(Button::Left, edge), false);
    }
    d.needs().water = 6001;
    assert!(d.alerts().is_empty());
    d.world.hp = 95;
    d.needs().water = 6501;
    assert!(d.alerts().is_empty());
    d.needs().water = 6500;
    assert_eq!(d.alerts(), ["水分偏低 · 瞄准水面按 H"]);
    d.needs().water = 6001;
    assert_eq!(d.alerts(), ["水分偏低 · 瞄准水面按 H"]);
    d.needs().water = 6000;
    assert_eq!(d.alerts(), ["水分不足 · 瞄准水面按 H"]);
    d.world.inventory.slots[0] = Some(InventoryEntry {
        item_id: DRINK.into(),
        instance: None,
        quantity: 1,
    });
    for (value, stage) in [(2001, "不足"), (2000, "告急"), (1, "告急")] {
        d.needs().water = value;
        assert_eq!(d.alerts(), [format!("水分{stage} · U 饮水")]);
    }
    d.needs().food = 6001;
    d.idle();
    assert!(d.labels.contains("饱食 60.01%") && d.labels.contains("水分 0.01%"));
    d.time += 2.;
    d.panel = Panel::Craft;
    assert_eq!(d.alerts(), ["水分告急 · 背包饮水"]);
    d.panel = Panel::None;
    d.needs().water = 9800;
    d.needs().food = 2000;
    d.needs().forage_in = 20;
    assert_eq!(d.alerts(), ["饱食告急 · 寻找食物"]);
    d.needs().forage_in = 0;
    assert_eq!(d.alerts(), ["饱食告急 · 对草地按 H 采果"]);
    d.needs().near_spawn = true;
    assert_eq!(d.alerts(), ["饱食告急 · K 领补给"]);
    d.needs().claim_in = 20;
    d.world.inventory.slots[0].as_mut().unwrap().item_id = RATION.into();
    assert_eq!(d.alerts(), ["饱食告急 · U 进食"]);
    d.needs().water = 0;
    d.needs().food = 0;
    d.needs().damage_in = 37;
    assert_eq!(d.alerts(), ["脱水且饥饿 · 37 秒后扣血 · 补水并进食"]);
    d.world.calendar.as_mut().unwrap().0 = GameMode::Sandbox;
    assert!(d.alerts().is_empty());
    d.idle();
    assert!(!d.labels.contains("饱食") && !d.labels.contains("疲劳"));
    d.demo = true;
    assert!(d.alerts().is_empty());
}

#[test]
fn thermal_and_injury_advice_respects_every_recovery_gate() {
    let mut d = Driver::new();
    let n = d.needs();
    n.thermal.temperature = 3600;
    n.thermal.change = -1;
    assert_eq!(d.alerts(), ["体温下降 · 找屋顶和三面墙"]);
    let n = d.needs();
    n.thermal.temperature = 3500;
    n.thermal.shelter = Shelter::Enclosed;
    n.thermal.cold = Cold::Chilly;
    n.thermal.change = 2;
    n.wounds[0].damage = 12;
    n.wounds[0].bandaged = true;
    n.food = 6001;
    assert_eq!(vitals::healing(n), None);
    assert_eq!(vitals::injury(n), "1 处伤 · 最重 12/100");
    assert_eq!(d.alerts(), ["饱食偏低 · 寻找食物", "伤势 · 身体页短休"]);
    let n = d.needs();
    n.food = 6000;
    n.water = 6000;
    n.thermal.temperature = 3499;
    n.thermal.cold = Cold::Hypothermia;
    n.wounds[1].damage = 32;
    n.wounds[1].bleeding = 2;
    assert_eq!(
        vitals::healing(n).as_deref(),
        Some("全部止血、食水均补至超过 60%、回暖至 35°C")
    );
    assert_eq!(d.alerts(), ["流血 · 寻找绷带", "失温 · 留在庇护处回暖"]);
    d.world.inventory.slots[8] = Some(InventoryEntry {
        item_id: BANDAGE.into(),
        instance: None,
        quantity: 1,
    });
    assert_eq!(d.alerts()[0], "流血 · Tab → 身体 B");
    d.needs().dressing = Some(DressingView {
        action_id: 9,
        part: BodyPart::Torso,
        remaining: 45,
    });
    assert_eq!(d.alerts()[0], "流血 · 包扎 1.5 秒");
}
