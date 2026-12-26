use super::*;
use exa_protocol::{CraftActionView, CraftResult, CraftStatus, CraftView, Progression, Snapshot3d};

mod survival;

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
    assert!(d.labels.contains("开局目标 0/5") && d.labels.contains("WASD"));
    d.panel = Panel::Inventory;
    d.idle();
    d.panel = Panel::None;
    publish(&mut d, [0., 3., 0.]);
    assert_eq!(d.hud.goals.steps(), [false, false, true, false, false]);
    publish(&mut d, [-1., 3., 0.]);
    assert!(d.labels.contains("树干") && d.labels.contains("开局目标 2/5"));

    craft_state(&mut d);
    for (id, label) in [
        ("exa:wood", "原木"),
        ("exa:birch_wood", "白桦原木"),
        ("exa:pine_wood", "松木"),
    ] {
        d.world.inventory.slots[35] = Some(stack(id));
        d.idle();
        assert!(d.labels.contains(&format!("木板 ×4 · {label}")));
        assert!(d.labels.contains("开局目标 3/5"));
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
    assert!(d.labels.contains("站稳等候") && d.labels.contains("开局目标 3/5"));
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
        assert!(d.labels.contains("木板 ×4 · 松木") && !d.labels.contains("采集石块"));
    }
    d.world.inventory.slots[2] = Some(stack("exa:plank"));
    d.idle();
    assert!(d.labels.contains("开局目标 4/5") && d.labels.contains("石刀"));
    d.world.inventory.slots[2] = None;
    d.idle();
    assert!(d.labels.contains("开局目标 4/5"));
    assert!(d.labels.contains("还缺木板") && !d.labels.contains("采集石块"));
}

#[test]
fn supplies_skip_prerequisites_and_only_current_materials_unlock_the_knife_tip() {
    let mut d = Driver::new();
    d.world.inventory.slots[35] = Some(stack("exa:wood"));
    d.idle();
    assert!(d.labels.contains("按 Tab 打开背包") && !d.labels.contains("向树"));
    d.world.inventory.slots[35] = Some(stack("exa:plank"));
    d.generation += 1;
    d.idle();
    assert!(d.labels.contains("开局目标 4/5") && d.labels.contains("采集石块"));
    d.world.inventory.slots[8] = Some(stack("exa:stone"));
    d.idle();
    assert!(d.labels.contains("制作暂不可用"));
    craft_state(&mut d);
    d.idle();
    assert!(d.labels.contains("材料已齐") && !d.labels.contains("向树"));
    d.panel = Panel::Craft;
    d.idle();
    assert!(d.labels.contains("选「石刀」"));
    d.world.inventory.slots[8] = None;
    d.idle();
    assert!(!d.labels.contains("选「石刀」"));
}

fn knife() -> InventoryEntry {
    InventoryEntry {
        instance: Some(ItemInstance {
            uuid: [3; 16],
            durability: 10,
        }),
        ..stack("exa:craft/stone_knife")
    }
}

#[test]
fn held_or_stored_knife_folds_once_and_f1_reviews_learned_steps() {
    let mut d = Driver::new();
    d.redraw = true;
    for slot in [0, 35] {
        d.generation += 1;
        d.world.inventory.slots[slot] = Some(knife());
        d.idle();
        assert!(d.hud.tutorial_complete() && d.labels.contains("F1 开局回顾"));
        assert!(!d.labels.contains("向树") && !d.labels.contains("做石刀"));
        d.world.inventory.slots[slot] = None;
        let _ = d.send(key(Key::F1));
        d.idle();
        assert!(d.labels.contains("开局目标 5/5") && d.labels.contains("食物 0  饮用水 0  绷带 0"));
        assert!(d.labels.contains("按 H 采果") && !d.labels.contains("做石刀"));
    }
    d.settings.survival_tutorial_complete = true;
    d.world.survival.as_mut().unwrap().life.generation += 1;
    d.idle();
    assert!(d.labels.contains("F1 开局回顾"));
    let _ = d.send(key(Key::F1));
    assert!(d.labels.contains("食物 0  饮用水 0  绷带 0"));
    d.generation += 1;
    d.idle();
    assert!(d.labels.contains("F1 开局回顾"));
}

#[test]
fn only_the_finished_knife_job_of_this_character_counts_without_an_item() {
    for (status, id, new_life, complete) in [
        (CraftStatus::Interrupted, 7, false, false),
        (CraftStatus::Rejected, 7, false, false),
        (CraftStatus::Success, 8, false, false),
        (CraftStatus::Success, 7, true, false),
        (CraftStatus::Success, 7, false, true),
    ] {
        let mut d = Driver::new();
        let v = craft_state(&mut d);
        v.request_id = 7;
        v.active = Some(CraftActionView {
            action_id: 7,
            recipe_id: "exa:craft_stone_knife".into(),
            target_slot: None,
            total_ticks: 90,
            remaining_ticks: 1,
        });
        v.result = Some(CraftResult {
            request_id: 7,
            status: CraftStatus::Success,
            message: "开始制作。".into(),
        });
        d.idle();
        assert!(!d.hud.tutorial_complete());
        if new_life {
            d.world.survival.as_mut().unwrap().life.generation += 1;
        }
        let v = craft_state(&mut d);
        v.active = None;
        v.result = Some(CraftResult {
            request_id: id,
            status,
            message: String::new(),
        });
        d.idle();
        assert_eq!(d.hud.tutorial_complete(), complete);
    }
}

#[test]
fn toggle_is_local_to_a_live_survival_character_and_survives_blur() {
    let mut d = Driver::new();
    d.redraw = true;
    d.world.inventory.slots[0] = Some(stack("exa:plank"));
    d.generation += 1;
    d.idle();
    assert_eq!(d.hud.goals.steps(), [true, true, true, true, false]);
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
    assert!(d.labels.contains("开局目标 4/5"));
    let _ = d.send(key(Key::F1));
    d.world.inventory.slots[0] = None;
    d.world.survival.as_mut().unwrap().life.generation += 1;
    d.idle();
    assert!(d.labels.contains("开局目标 0/5"));
    d.panel = Panel::Inventory;
    d.idle();
    d.panel = Panel::None;
    d.generation += 1;
    d.idle();
    assert!(d.labels.contains("开局目标 0/5"));
    d.world.calendar.as_mut().unwrap().0 = GameMode::Sandbox;
    d.world.inventory.slots[0] = Some(knife());
    d.idle();
    assert!(!d.labels.contains("开局") && !d.hud.tutorial_complete());
    d.demo = true;
    d.idle();
    assert!(!d.labels.contains("开局") && !d.hud.tutorial_complete());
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

#[test]
fn crafting_progress_survives_simultaneous_feedback_and_yields_to_panels() {
    let mut d = Driver::new();
    d.pixels = [430, 370];
    d.dpi = 1.25;
    d.settings.scale = UiScale::Percent125;
    let v = craft_state(&mut d);
    v.active = Some(CraftActionView {
        action_id: 5,
        recipe_id: "exa:craft_stone_knife".into(),
        target_slot: None,
        total_ticks: 90,
        remaining_ticks: 45,
    });
    d.world.container_error = "物品已变化。".into();
    d.world.survival.as_mut().unwrap().needs.feedback = "采得一份野果。".into();
    d.idle();
    assert!(d.labels.contains("制作中 · 剩余 1.5 秒") && d.labels.contains("物品已变化"));
    assert!(!d.labels.contains("采得一份野果"));
    d.panel = Panel::Inventory;
    d.idle();
    assert!(!d.labels.contains("制作中 · 剩余") && !d.labels.contains("物品已变化"));
    d.panel = Panel::None;
    d.idle();
    assert!(d.labels.contains("制作中 · 剩余") && !d.labels.contains("物品已变化"));
    d.world.calendar.as_mut().unwrap().0 = GameMode::Sandbox;
    d.idle();
    assert!(
        !d.labels.contains("制作中") && !d.labels.contains("开局目标") && d.labels.contains("沙盒")
    );
}

#[test]
fn stack_quantity_does_not_restart_the_caption_or_duplicate_the_placement_name() {
    let mut d = Driver::new();
    d.world.inventory.slots[0] = Some(stack("exa:plank"));
    d.idle();
    assert!(d.labels.contains("木板  ·  ×1"));
    let _ = d
        .game
        .event(input::Event::Button(Button::Left, Edge::Press), false);
    d.aim(exa_protocol::STONE, Harvest::Available);
    d.block = Some(exa_native_client::industry::BlockHint {
        place: Some(exa_native_client::industry::Placement {
            cell: [0; 3],
            block: exa_protocol::PLANK,
            blocked: None,
        }),
        ..d.block.unwrap()
    });
    d.idle();
    assert!(d.labels.contains("右键放置木板（消耗 1）") && !d.labels.contains("木板  ·  ×1"));
    d.time += 2.;
    d.block = None;
    d.world.inventory.slots[0].as_mut().unwrap().quantity = 2;
    d.idle();
    assert!(!d.labels.contains("木板  ·  ×2"));
    assert!(d.labels.lines().any(|text| text == "×2"));
}
