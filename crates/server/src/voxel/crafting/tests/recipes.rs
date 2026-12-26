use super::*;

fn complete(w: &mut VoxelWorld, rx: &mut Receiver, recipe: &str, slot: Option<u8>) -> u16 {
    let before = w.players[&1].character.inventory.revision;
    assert!(!w.survival_dirty);
    let action = last_tick(w, rx, recipe, slot);
    let preview = w.players[&1].actions.craft_action.as_ref().unwrap().preview;
    let count = w.restored_instances.registered_count();
    let mut expected = w.players[&1].character.progression.clone();
    assert!(expected.practice(preview.skill, preview.success_experience));
    advance(w, rx, 1);
    assert_ended(w, action.action_id, CraftStatus::Success);
    assert_eq!(w.players[&1].character.inventory.revision, before + 1);
    assert_eq!(w.players[&1].character.progression, expected);
    assert_eq!(
        w.restored_instances.registered_count(),
        count + preview.new_tool_uuid_count
    );
    assert!(w.take_survival_dirty());
    let settled = facts(w);
    w.craft_request(1, request(w, 1, action.action_id, start(recipe, slot)));
    advance(w, rx, 3);
    assert_ended(w, action.action_id, CraftStatus::Success);
    assert_eq!(facts(w), settled);
    action.total_ticks
}

fn quantity(w: &VoxelWorld, id: &str) -> u32 {
    w.players[&1]
        .character
        .inventory
        .iter()
        .filter(|e| e.item_id == id)
        .map(|e| e.quantity)
        .sum()
}

fn instance(w: &VoxelWorld, id: &str) -> ItemInstance {
    let item = w.players[&1]
        .character
        .inventory
        .iter()
        .find(|e| e.item_id == id)
        .unwrap();
    assert_eq!(item.quantity, 1);
    let instance = item.instance.unwrap();
    assert!(w.restored_instances.contains(&instance.uuid));
    instance
}

#[test]
fn real_ticks_complete_recipe_once_and_preserve_inputs_until_settlement() {
    let (mut w, mut rx) = world();
    stock(&mut w, [stack(WOOD_ID, 6)]);
    for n in 1..=5 {
        assert_eq!(complete(&mut w, &mut rx, PLANKS, None), 60);
        assert_eq!(quantity(&w, PLANK_ID), n * 4);
        assert_eq!(quantity(&w, WOOD_ID), 6 - n);
        assert_eq!(
            u32::from(
                w.players[&1]
                    .character
                    .progression
                    .experience(Skill::Carpentry)
            ),
            n * 2
        );
    }
    assert_eq!(w.players[&1].character.progression.profession(), None);
    assert_eq!(
        w.players[&1].character.progression.level(Skill::Carpentry),
        1
    );
    assert!(complete(&mut w, &mut rx, PLANKS, None) < 60);
}

#[test]
fn profession_is_once_per_generation_and_does_not_grant_items() {
    let (mut w, mut rx) = world();
    stock(
        &mut w,
        [stack(WOOD_ID, 2), stack(STONE_ID, 2), tool(CROWBAR, 40, 17)],
    );
    let base = complete(&mut w, &mut rx, PLANKS, None);
    complete(&mut w, &mut rx, "exa:craft_stone_hammer", None);
    let before = facts(&w);
    assert_eq!(
        submit(
            &mut w,
            CraftAction::SelectProfession {
                profession: Profession::Carpenter
            }
        )
        .status,
        CraftStatus::Success
    );
    let p = &w.players[&1];
    assert_eq!(p.character.inventory, before.0);
    assert_eq!(p.character.progression.level(Skill::Carpentry), 1);
    assert_eq!(p.character.progression.experience(Skill::Carpentry), 12);
    assert_eq!(p.character.progression.experience(Skill::Mechanics), 2);
    assert_eq!(w.restored_instances.registered_count(), before.2);
    assert!(w.take_survival_dirty());
    let selected = facts(&w);
    assert_eq!(
        submit(
            &mut w,
            CraftAction::SelectProfession {
                profession: Profession::Medic
            }
        )
        .status,
        CraftStatus::Rejected
    );
    assert_eq!(
        w.players[&1].character.progression.profession(),
        Some(Profession::Carpenter)
    );
    assert_eq!(facts(&w), selected);
    assert!(complete(&mut w, &mut rx, PLANKS, None) < base);
}

#[test]
fn new_tool_is_registered_only_when_real_tick_settlement_succeeds() {
    let (mut w, mut rx) = world();
    stock(&mut w, [stack(WOOD_ID, 3), stack(STONE_ID, 3)]);
    for _ in 0..3 {
        complete(&mut w, &mut rx, PLANKS, None);
    }
    complete(&mut w, &mut rx, KNIFE, None);
    let knife = instance(&w, "exa:craft/stone_knife");
    assert_eq!(knife.durability, 24);
    assert_eq!(uuid::Uuid::from_bytes(knife.uuid).get_version_num(), 4);
    complete(&mut w, &mut rx, "exa:craft_stone_hammer", None);
    let hammer = instance(&w, HAMMER);
    assert_ne!(hammer.uuid, knife.uuid);
    assert_eq!(hammer.durability, 40);
    complete(&mut w, &mut rx, "exa:craft_chest", None);
    assert_eq!(
        instance(&w, HAMMER),
        ItemInstance {
            durability: 39,
            ..hammer
        }
    );
    assert_eq!(quantity(&w, "exa:chest"), 1);
    assert_eq!(quantity(&w, PLANK_ID), 2);
    assert_eq!(quantity(&w, STONE_ID) + quantity(&w, WOOD_ID), 0);
}

#[test]
fn furniture_dismantling_uses_only_the_carried_target_and_tool() {
    let (mut w, mut rx) = world();
    stock(
        &mut w,
        [
            stack("exa:furniture/bed", 1),
            tool(HAMMER, 41, 30),
            tool("exa:craft/stone_knife", 42, 1),
        ],
    );
    complete(&mut w, &mut rx, "exa:dismantle_bed", Some(0));
    assert_eq!(quantity(&w, "exa:furniture/bed"), 0);
    assert_eq!(quantity(&w, PLANK_ID), 6);
    assert_eq!(quantity(&w, "exa:craft/cloth"), 2);
    assert_eq!(instance(&w, HAMMER).durability, 28);
    assert_eq!(w.players[&1].character.inventory.revision, 1);
    complete(&mut w, &mut rx, "exa:craft_bandage", None);
    assert_eq!(quantity(&w, BANDAGE), 1);
    assert_eq!(quantity(&w, "exa:craft/cloth"), 0);
    assert_eq!(quantity(&w, "exa:craft/stone_knife"), 0);
    assert!(w.restored_instances.contains(&[42; 16]));
    assert_eq!(
        w.players[&1]
            .character
            .progression
            .experience(Skill::FirstAid),
        2
    );
}

#[test]
fn repair_preserves_the_exact_carried_crowbar_identity_and_durability() {
    let (mut w, mut rx) = world();
    stock(
        &mut w,
        [tool(CROWBAR, 51, 20), tool(HAMMER, 52, 30), stack(SCRAP, 1)],
    );
    complete(&mut w, &mut rx, REPAIR, Some(0));
    let bag = &w.players[&1].character.inventory;
    assert_eq!(bag.slots[0], Some(tool(CROWBAR, 51, 28)));
    assert_eq!(bag.slots[1], Some(tool(HAMMER, 52, 29)));
    assert!(bag.slots[2].is_none());
    assert_eq!(bag.revision, 1);
    assert_eq!(
        w.players[&1]
            .character
            .progression
            .experience(Skill::Mechanics),
        2
    );
}

#[test]
fn idle_rejections_report_the_preflight_reason_and_preserve_facts() {
    let (mut w, _rx) = world();
    let reject = |w: &mut VoxelWorld, recipe: &str, slot, reason: &str| {
        let before = facts(w);
        let reply = submit(w, start(recipe, slot));
        assert_eq!(reply.status, CraftStatus::Rejected);
        assert!(reply.message.contains(reason), "{reply:?}");
        assert!(!reply.message.contains(recipe));
        assert!(w.craft_view(1).unwrap().active.is_none());
        assert_eq!(facts(w), before);
    };
    reject(&mut w, "exa:not_a_recipe", None, "未知");
    reject(&mut w, &format!("exa:{}", "x".repeat(60)), None, "未知");
    reject(&mut w, &format!("exa:{}", "x".repeat(61)), None, "过长");
    reject(&mut w, PLANKS, None, "材料");
    reject(&mut w, "exa:dismantle_bed", Some(0), "目标槽位");
    stock(
        &mut w,
        [stack(PLANK_ID, 8), tool(CROWBAR, 51, 55), stack(SCRAP, 1)],
    );
    reject(&mut w, "exa:craft_shelf", None, "工具");
    stock(
        &mut w,
        [
            stack(PLANK_ID, 8),
            tool(CROWBAR, 52, 55),
            stack(SCRAP, 1),
            tool(HAMMER, 53, 10),
        ],
    );
    reject(&mut w, "exa:craft_shelf", None, "技能");
    for slot in [None, Some(0), Some(255)] {
        reject(&mut w, REPAIR, slot, "目标槽位");
    }
    reject(&mut w, REPAIR, Some(1), "耐久上限");
    reject(&mut w, PLANKS, Some(0), "目标槽位");
    stock(&mut w, vec![stack(WOOD_ID, 2); INVENTORY_SLOTS]);
    reject(&mut w, PLANKS, None, "空间");
    w.players.get_mut(&1).unwrap().character.inventory.slots[1] = None;
    w.players.get_mut(&1).unwrap().character.body.grounded = false;
    reject(&mut w, PLANKS, None, "落地");
    let p = w.players.get_mut(&1).unwrap();
    p.character.body.grounded = true;
    p.character.inventory.revision = i64::MAX as u64;
    reject(&mut w, PLANKS, None, "版本");
}

#[test]
fn same_revision_changed_uuid_or_durability_cannot_retarget_a_repair() {
    for different_uuid in [false, true] {
        let (mut w, mut rx) = world();
        stock(
            &mut w,
            [
                tool(CROWBAR, 51, 20),
                tool(HAMMER, 52, 30),
                stack(SCRAP, 1),
                tool(CROWBAR, 53, 20),
            ],
        );
        last_tick(&mut w, &mut rx, REPAIR, Some(0));
        let slots = &mut w.players.get_mut(&1).unwrap().character.inventory.slots;
        if different_uuid {
            slots.swap(0, 3);
        } else {
            slots[0] = Some(tool(CROWBAR, 51, 19));
        }
        let changed = facts(&w);
        advance(&mut w, &mut rx, 1);
        assert_ended(&w, 1, CraftStatus::Interrupted);
        assert_eq!(facts(&w), changed);
    }
}

#[test]
fn failed_last_tick_tool_settlement_registers_nothing_and_rolls_back() {
    let (mut w, mut rx) = world();
    stock(
        &mut w,
        [stack(SCRAP, 3), stack(PLANK_ID, 2), tool(HAMMER, 19, 3)],
    );
    last_tick(&mut w, &mut rx, "exa:craft_crowbar", None);
    assert_eq!(
        w.players[&1]
            .actions
            .craft_action
            .as_ref()
            .unwrap()
            .preview
            .new_tool_uuid_count,
        1
    );
    // Simulate a missing ingredient without changing the revision. No target is bound,
    // so the allocator calls the real settle_practice, which must reject this bag.
    w.players.get_mut(&1).unwrap().character.inventory.slots[1] = Some(stack(PLANK_ID, 1));
    let changed = facts(&w);
    advance(&mut w, &mut rx, 2);
    assert_ended(&w, 1, CraftStatus::Interrupted);
    assert!(
        w.craft_view(1).unwrap().result.unwrap().message == "随身材料不足。",
        "Wrong material shortage at settlement"
    );
    assert_eq!(facts(&w), changed);
    assert!(w.restored_instances.contains(&[19; 16]));
}

#[test]
fn last_tick_tool_output_uses_live_space_and_practice_and_reports_only_once() {
    for full in [false, true] {
        let (mut w, mut rx) = world();
        // Neither the material deductions nor the hammer wear free a slot.
        stock(
            &mut w,
            [stack(SCRAP, 4), stack(PLANK_ID, 3), tool(HAMMER, 19, 4)],
        );
        let active = last_tick(&mut w, &mut rx, "exa:craft_crowbar", None);
        let denied = submit(
            &mut w,
            CraftAction::Cancel {
                action_id: active.action_id + 1,
            },
        );
        assert_eq!(denied.status, CraftStatus::Rejected);
        w.inventory_command(1, InventoryCommand::Select { slot: 5 });
        let character = &mut w.players.get_mut(&1).unwrap().character;
        assert!(character.progression.practice(Skill::Mechanics, 7));
        if full {
            // Keep the revision unchanged to exercise settlement, not interruption.
            character.inventory.slots[3..].fill(Some(stack(WOOD_ID, 1)));
        }
        let before = facts(&w);
        advance(&mut w, &mut rx, 1);
        let view = w.craft_view(1).unwrap();
        assert!(view.active.is_none());
        assert_eq!(view.request_id, denied.request_id);
        let event = view.result.unwrap();
        assert_eq!(event.request_id, active.action_id);
        if full {
            assert_eq!(event.status, CraftStatus::Interrupted);
            assert_eq!(event.message, "背包空间不足。");
            assert_eq!(facts(&w), before);
        } else {
            assert_eq!(event.status, CraftStatus::Success);
            assert!(w.take_survival_dirty());
            let (bag, progression, count, _) = facts(&w);
            assert_eq!(bag.selected, 5);
            assert_eq!(bag.revision, before.0.revision + 1);
            assert_eq!(bag.slots[0], Some(stack(SCRAP, 1)));
            assert_eq!(bag.slots[1], Some(stack(PLANK_ID, 1)));
            assert_eq!(bag.slots[2], Some(tool(HAMMER, 19, 1)));
            assert_eq!(progression.experience(Skill::Mechanics), 9);
            assert_eq!(count, before.2 + 1);
            assert!(w.restored_instances.contains(&instance(&w, CROWBAR).uuid));
        }

        // Clear the snapshot's retained reply to detect any repeat publication.
        w.players.get_mut(&1).unwrap().actions.craft_reply = None;
        let after = facts(&w);
        advance(&mut w, &mut rx, 2);
        let idle = w.craft_view(1).unwrap();
        assert!(idle.result.is_none() && idle.active.is_none());
        assert_eq!(idle.request_id, denied.request_id);
        assert_eq!(facts(&w), after);
    }
}
