use super::*;
use exa_protocol::{CraftActionView, CraftResult, CraftStatus, CraftView, Progression, Snapshot3d};

fn stack(id: &str) -> InventoryEntry {
    InventoryEntry {
        item_id: id.into(),
        quantity: 1,
        instance: None,
    }
}

fn publish(d: &mut Driver, position: [f32; 3]) {
    let world = &mut d.world;
    world.apply_legacy_snapshot(Snapshot3d {
        survival: world.survival.clone(),
        seq: 1,
        body: exa_protocol::Body {
            position,
            ..Default::default()
        },
        flying: false,
        actors: vec![],
        items: vec![],
        hp: world.hp,
        inventory: world.inventory.clone(),
        log: vec![],
        container: None,
        container_error: String::new(),
    });
    d.idle();
}

fn craft_state(d: &mut Driver) -> &mut CraftView {
    let s = d.world.survival.as_mut().unwrap();
    s.craft.get_or_insert_with(|| CraftView {
        progression: Progression::new(s.life.generation).unwrap(),
        active: None,
        result: None,
        request_id: 0,
    })
}

#[test]
fn actual_movement_and_bag_are_independent_of_keys_and_order() {
    let mut d = Driver::new();
    d.redraw = true;
    d.world.body.position = [10., 2., 3.];
    let _ = d.send(key(Key::Tab));
    assert!(d.labels.contains("开局目标 0/4") && d.labels.contains("WASD"));
    d.panel = Panel::Inventory;
    d.idle();
    d.panel = Panel::None;
    publish(&mut d, [0., 3., 0.]);
    assert_eq!(d.hud.goals.steps(), [false, false, true, false]);
    publish(&mut d, [-1., 3., 0.]);
    assert!(d.labels.contains("树干") && d.labels.contains("开局目标 2/4"));

    craft_state(&mut d);
    for (id, label) in [
        ("exa:wood", "原木"),
        ("exa:birch_wood", "白桦原木"),
        ("exa:pine_wood", "松木"),
    ] {
        d.world.inventory.slots[35] = Some(stack(id));
        d.idle();
        assert!(d.labels.contains(&format!("木板 ×4 · {label}")));
        assert!(d.labels.contains("开局目标 3/4"));
        d.panel = Panel::Inventory;
        d.idle();
        assert!(d.labels.contains("按 C 进入制作"));
        d.panel = Panel::Craft;
        d.idle();
        assert!(d.labels.contains("点准备，再点开始"));
        d.panel = Panel::None;
        d.world.inventory.slots[35] = None;
        d.idle();
        assert!(d.labels.contains("树干"));
    }
}

#[test]
fn start_success_rejection_and_interruption_never_award_boards() {
    let mut d = Driver::new();
    publish(&mut d, [0., 0., 1.]);
    d.world.inventory.slots[2] = Some(stack("exa:pine_wood"));
    d.panel = Panel::Inventory;
    d.idle();
    d.panel = Panel::None;
    let view = craft_state(&mut d);
    view.request_id = 1;
    view.active = Some(CraftActionView {
        action_id: 1,
        recipe_id: "exa:plank_from_pine_log".into(),
        target_slot: None,
        total_ticks: 60,
        remaining_ticks: 15,
    });
    view.result = Some(CraftResult {
        request_id: 1,
        status: CraftStatus::Success,
        message: "已开始".into(),
    });
    d.idle();
    assert!(d.labels.contains("站稳等候") && d.labels.contains("开局目标 3/4"));
    d.world.survival.as_mut().unwrap().needs.fatigue = 6000;
    assert_eq!(d.alerts(), ["近战变慢 · 先结束制作"]);
    d.world.survival.as_mut().unwrap().needs.fatigue = 0;
    craft_state(&mut d).active = None;
    for status in [
        CraftStatus::Interrupted,
        CraftStatus::Rejected,
        CraftStatus::Success,
    ] {
        craft_state(&mut d).result.as_mut().unwrap().status = status;
        d.idle();
        assert!(d.labels.contains("木板 ×4 · 松木") && !d.labels.contains("下一步"));
    }
    d.world.inventory.slots[2] = Some(stack("exa:plank"));
    d.idle();
    assert!(d.labels.contains("开局目标 4/4") && d.labels.contains("石刀"));
    d.world.inventory.slots[2] = None;
    d.idle();
    assert!(d.labels.contains("开局目标 4/4"));
}

#[test]
fn toggle_is_local_to_a_live_survival_character_and_survives_blur() {
    let mut d = Driver::new();
    d.redraw = true;
    d.world.inventory.slots[0] = Some(stack("exa:plank"));
    d.generation += 1;
    d.idle();
    assert_eq!(d.hud.goals.steps(), [false, true, false, true]);
    let out = d.send(key(Key::F1));
    assert!(!out.consumed && out.request.is_none() && out.ui.is_none());
    assert!(d.labels.contains("F1 开局目标") && !d.labels.contains("WASD"));
    d.focused = false;
    let _ = d.send(key(Key::F1));
    d.focused = true;
    d.idle();
    assert!(d.labels.contains("F1 开局目标"));
    for panel in [
        Panel::Inventory,
        Panel::Body,
        Panel::Craft,
        Panel::Chest,
        Panel::Frontier,
    ] {
        d.panel = panel;
        let _ = d.send(key(Key::F1));
        assert!(!d.labels.contains("开局"));
    }
    d.panel = Panel::None;
    d.open(Open::Journal);
    let _ = d.send(key(Key::F1));
    assert!(!d.labels.contains("开局"));
    let _ = d.send(key(Key::Escape));
    d.idle();
    assert!(d.labels.contains("F1 开局目标"));
    let _ = d.send(key(Key::F1));
    assert!(d.labels.contains("开局目标 3/4"));
    let _ = d.send(key(Key::F1));
    d.world.inventory.slots[0] = None;
    d.world.survival.as_mut().unwrap().life.generation += 1;
    d.idle();
    assert!(d.labels.contains("开局目标 0/4"));
    d.panel = Panel::Inventory;
    d.idle();
    d.panel = Panel::None;
    d.generation += 1;
    d.idle();
    assert!(d.labels.contains("开局目标 0/4"));
    d.world.calendar.as_mut().unwrap().0 = GameMode::Sandbox;
    d.idle();
    assert!(!d.labels.contains("开局"));
    d.demo = true;
    d.idle();
    assert!(!d.labels.contains("开局"));
}

#[test]
fn receipts_expire_and_new_lives_or_refocus_do_not_replay_them() {
    let mut d = Driver::new();
    d.redraw = true;
    let n = &mut d.world.survival.as_mut().unwrap().needs;
    n.request_id = 8;
    n.feedback = "采得一份野果。".into();
    d.idle();
    assert!(d.labels.contains("采得一份野果"));
    d.world.container_error = "请先取空容器再破坏。".into();
    d.idle();
    assert!(d.labels.contains("按 E 打开，取空后再拆"));
    assert!(!d.labels.contains("采得一份野果"));
    d.time += 4.;
    d.idle();
    assert!(!d.labels.contains("取空后再拆"));
    d.world.survival.as_mut().unwrap().needs.request_id += 1;
    d.idle();
    assert!(d.labels.contains("采得一份野果"));
    craft_state(&mut d).result = Some(CraftResult {
        request_id: 2,
        status: CraftStatus::Interrupted,
        message: "移动打断制作。".into(),
    });
    d.idle();
    assert!(d.labels.contains("移动打断制作 · 站稳后重新准备"));
    assert!(!d.labels.contains("采得一份野果"));
    d.focused = false;
    d.idle();
    d.focused = true;
    d.idle();
    assert!(!d.labels.contains("移动打断制作"));
    let result = craft_state(&mut d).result.as_mut().unwrap();
    result.status = CraftStatus::Rejected;
    result.message = "请落地后再制作。".into();
    d.idle();
    assert!(d.labels.contains("请落地后再制作"));
    d.world.survival.as_mut().unwrap().life.generation += 1;
    d.idle();
    assert!(!d.labels.contains("请落地后再制作") && !d.labels.contains("采得一份野果"));
}
