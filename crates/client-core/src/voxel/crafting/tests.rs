use super::*;
use CraftUpdate::{Accept, Preflight, Reject};

// Request 2 was rejected while action 1 kept running.
fn running() -> SurvivalSnapshot {
    SurvivalSnapshot {
        life: CharacterLife::default(),
        craft: Some(CraftView {
            progression: Progression::new(1).unwrap(),
            active: Some(CraftActionView {
                action_id: 1,
                recipe_id: "exa:repair".into(),
                target_slot: Some(3),
                total_ticks: 60,
                remaining_ticks: 30,
            }),
            request_id: 2,
            result: Some(CraftResult {
                request_id: 2,
                status: CraftStatus::Rejected,
                message: String::new(),
            }),
        }),
        needs: Default::default(),
        remains: vec![],
        death_cause: None,
        utility: None,
    }
}

fn client() -> Client3d {
    Client3d {
        survival: Some(Box::new(running())),
        ..Default::default()
    }
}

#[test]
fn life_requires_matching_hp_and_a_final_death_before_succession() {
    let alive = CharacterLife::default();
    let dead = CharacterLife {
        died_at: Some(WorldClock::default()),
        ..alive
    };
    let generation = |generation| CharacterLife {
        generation,
        ..alive
    };
    assert!(!valid_life(None, generation(0), 1));
    assert!(!valid_life(None, alive, 0));
    assert!(!valid_life(None, dead, 1));
    assert!(valid_life(Some(alive), dead, 0));
    assert!(valid_life(Some(dead), dead, -1));
    assert!(!valid_life(Some(dead), alive, 1));
    let mut changed = dead;
    changed.died_at.as_mut().unwrap().advance_tick();
    assert!(!valid_life(Some(dead), changed, 0));
    assert!(!valid_life(Some(alive), generation(2), 1));
    assert!(valid_life(Some(dead), generation(2), 1));
    assert!(!valid_life(Some(dead), generation(3), 1));
    let last = CharacterLife {
        generation: u32::MAX,
        ..dead
    };
    assert!(!valid_life(Some(last), alive, 1));
}

#[test]
fn death_checks_watermark_before_clearing_only_the_incoming_action_and_feedback() {
    let c = client();
    let mut owner = running();
    owner.life.died_at = Some(WorldClock::default());
    owner.craft.as_mut().unwrap().request_id = 1;
    assert!(matches!(c.craft_update(&mut owner, &c.inventory), Reject));
    owner.craft.as_mut().unwrap().request_id = 2;
    assert!(matches!(c.craft_update(&mut owner, &c.inventory), Accept));
    let view = owner.craft.unwrap();
    assert!(view.active.is_none() && view.result.is_none());
    assert_eq!(view.request_id, 2);
    assert_eq!(c.craft_view(), running().craft.as_ref());
}

#[test]
fn an_older_action_may_finish_or_be_interrupted_but_idle_results_freeze() {
    for status in [CraftStatus::Success, CraftStatus::Interrupted] {
        let mut c = client();
        let mut owner = running();
        let view = owner.craft.as_mut().unwrap();
        view.active = None;
        view.result.as_mut().unwrap().request_id = 1;
        assert!(!valid_action_and_receipt(view, &owner.needs, 0));
        view.result.as_mut().unwrap().status = status;
        assert!(matches!(c.craft_update(&mut owner, &c.inventory), Accept));
        c.survival = Some(Box::new(owner));
        let mut next = running();
        assert!(matches!(c.craft_update(&mut next, &c.inventory), Reject));
        next.craft.as_mut().unwrap().active = None;
        assert!(matches!(c.craft_update(&mut next, &c.inventory), Reject));
    }
}

#[test]
fn only_starts_above_the_current_life_watermark_require_a_new_preflight() {
    let mut c = client();
    let mut owner = running();
    let view = owner.craft.as_mut().unwrap();
    view.active.as_mut().unwrap().action_id = 2;
    view.result.as_mut().unwrap().status = CraftStatus::Success;
    assert!(matches!(c.craft_update(&mut owner, &c.inventory), Reject));
    let view = owner.craft.as_mut().unwrap();
    view.request_id = 4;
    view.active.as_mut().unwrap().action_id = 3;
    let event = view.result.as_mut().unwrap();
    event.request_id = 4;
    event.status = CraftStatus::Rejected;
    assert!(
        matches!(c.craft_update(&mut owner, &c.inventory), Preflight(active, _) if active.action_id == 3)
    );

    owner.life.died_at = Some(WorldClock::default());
    assert!(matches!(c.craft_update(&mut owner, &c.inventory), Accept));
    c.survival = Some(Box::new(owner));
    let mut next = running();
    next.life.generation = 2;
    assert!(matches!(c.craft_update(&mut next, &c.inventory), Reject));
    next.craft.as_mut().unwrap().progression = Progression::new(2).unwrap();
    assert!(
        matches!(c.craft_update(&mut next, &c.inventory), Preflight(_, progression) if progression.generation() == 2)
    );
}

#[test]
fn continuation_allows_hotbar_changes_and_nonincreasing_ticks_only() {
    let c = client();
    let mut inventory = PlayerInventory {
        selected: (HOTBAR_SLOTS - 1) as u8,
        ..Default::default()
    };
    for (ticks, accepted) in [(0, false), (1, true), (30, true), (31, false)] {
        let mut owner = running();
        let view = owner.craft.as_mut().unwrap();
        view.active.as_mut().unwrap().remaining_ticks = ticks;
        assert_eq!(
            matches!(c.craft_update(&mut owner, &inventory), Accept),
            accepted
        );
    }
    inventory.selected += 1;
    assert!(matches!(c.craft_update(&mut running(), &inventory), Reject));
}

#[test]
fn later_rejections_cannot_change_a_running_recipe_or_its_inputs() {
    let c = client();
    for case in 0..6 {
        let mut inventory = PlayerInventory::default();
        let mut owner = running();
        let view = owner.craft.as_mut().unwrap();
        view.request_id = 3;
        view.result.as_mut().unwrap().request_id = 3;
        assert!(matches!(c.craft_update(&mut owner, &inventory), Accept));
        let view = owner.craft.as_mut().unwrap();
        let active = view.active.as_mut().unwrap();
        match case {
            0 => active.recipe_id.push('x'),
            1 => active.target_slot = Some(4),
            2 => active.total_ticks += 1,
            3 => assert!(view.progression.practice(Skill::Mechanics, 1)),
            4 => inventory.revision += 1,
            _ => {
                inventory.slots[0] = Some(InventoryEntry {
                    item_id: BANDAGE.into(),
                    quantity: 1,
                    instance: None,
                })
            }
        }
        assert!(
            matches!(c.craft_update(&mut owner, &inventory), Reject),
            "case {case}"
        );
    }
}

#[test]
fn running_action_requires_a_current_receipt_and_excludes_other_activities() {
    let mut owner = running();
    let view = owner.craft.as_mut().unwrap();
    let needs = &mut owner.needs;
    for (action, receipt, status, valid) in [
        (1, 2, CraftStatus::Rejected, true),
        (1, 1, CraftStatus::Success, false),
        (1, 2, CraftStatus::Success, false),
        (2, 2, CraftStatus::Success, true),
        (2, 2, CraftStatus::Interrupted, false),
        (0, 2, CraftStatus::Rejected, false),
        (3, 2, CraftStatus::Rejected, false),
    ] {
        view.active.as_mut().unwrap().action_id = action;
        let result = view.result.as_mut().unwrap();
        result.request_id = receipt;
        result.status = status;
        assert_eq!(valid_action_and_receipt(view, needs, 0), valid);
    }
    let mut owner = running();
    let view = owner.craft.as_mut().unwrap();
    let needs = &mut owner.needs;
    needs.rest = Some(RestView {
        action_id: 1,
        remaining_seconds: 1,
        healing_blocked: false,
        heal_in: 1,
    });
    assert!(!valid_action_and_receipt(view, needs, 0));
    needs.rest = None;
    needs.dressing = Some(DressingView {
        action_id: 1,
        part: BodyPart::Head,
        remaining: 1,
    });
    assert!(!valid_action_and_receipt(view, needs, 0));
    view.active = None;
    assert!(valid_action_and_receipt(view, needs, 0));
}

#[test]
fn idle_views_check_signed_bounds_and_inventory_order_before_accepting_repeats() {
    let mut c = client();
    let limit = i64::MAX as u64;
    c.inventory.revision = limit;
    let mut owner = running();
    let view = owner.craft.as_mut().unwrap();
    view.active = None;
    view.request_id = limit;
    view.result.as_mut().unwrap().request_id = limit;
    assert!(matches!(c.craft_update(&mut owner, &c.inventory), Accept));
    c.survival.as_mut().unwrap().craft = owner.craft.clone();
    let mut inventory = PlayerInventory {
        revision: limit - 1,
        ..Default::default()
    };
    assert!(matches!(c.craft_update(&mut owner, &inventory), Reject));
    inventory.revision = limit + 1;
    assert!(matches!(c.craft_update(&mut owner, &inventory), Reject));
    assert!(matches!(c.craft_update(&mut owner, &c.inventory), Accept));
    let view = owner.craft.as_mut().unwrap();
    view.request_id += 1;
    view.result.as_mut().unwrap().request_id += 1;
    assert!(matches!(c.craft_update(&mut owner, &c.inventory), Reject));
    owner.craft = None;
    assert!(matches!(c.craft_update(&mut owner, &c.inventory), Reject));
}
