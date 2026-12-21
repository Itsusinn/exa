use super::*;
use exa_protocol::{CraftActionView, CraftResult, ItemInstance, SurvivalSnapshot, CROWBAR};

mod online;

fn view() -> CraftView {
    CraftView {
        progression: Progression::new(1).unwrap(),
        active: None,
        request_id: 0,
        result: None,
    }
}

#[test]
fn previews_each_profession_and_caps_bonus_without_awarding_xp() {
    let mut p = Progression::new(1).unwrap();
    let version = Scope::default();
    for row in skills(&p, Some(version)) {
        assert_eq!(
            (row.level, row.xp, row.next_xp, row.bonus_xp),
            (0, 0, Some(10), 10)
        );
        assert_eq!(
            row.select.unwrap().operation,
            Operation::Profession(row.profession)
        );
        let mut actual = p.clone();
        assert!(actual.select_profession(row.profession));
        assert_eq!(actual.experience(row.skill), row.bonus_xp);
    }
    assert!(p.practice(Skill::FirstAid, 58));
    let row = &skills(&p, Some(version))[1];
    assert_eq!(
        (row.level, row.xp, row.next_xp, row.bonus_xp),
        (2, 58, Some(60), 2)
    );
    assert!(p.select_profession(Profession::Medic));
    let capped = skills(&p, None);
    assert!(capped.iter().all(|row| row.select.is_none()));
    assert_eq!((capped[1].xp, capped[1].next_xp), (60, None));
}

#[test]
fn progress_keeps_controls_but_a_rejection_does_not_hide_older_completion() {
    let mut s = Session::default();
    let mut v = view();
    v.request_id = 1;
    v.result = Some(CraftResult {
        request_id: 1,
        status: CraftStatus::Success,
        message: String::new(),
    });
    assert_eq!(event(&v, Some(1)), Some(Event::Profession));
    v.request_id = 2;
    v.result.as_mut().unwrap().request_id = 2;
    v.active = Some(CraftActionView {
        action_id: 2,
        recipe_id: "exa:craft_chair".into(),
        target_slot: None,
        total_ticks: 75,
        remaining_ticks: 74,
    });
    s.model.survival = Some(Box::new(SurvivalSnapshot {
        life: Default::default(),
        needs: Default::default(),
        craft: Some(v),
        utility: None,
        death_cause: None,
        remains: vec![],
    }));
    let c = Controls::new(&s);
    let v = s.model.survival.as_mut().unwrap().craft.as_mut().unwrap();
    v.active.as_mut().unwrap().remaining_ticks = 1;
    assert_eq!(event(v, Some(1)), Some(Event::Started));
    assert!(c.matches(&s));
    let v = s.model.survival.as_mut().unwrap().craft.as_mut().unwrap();
    v.request_id = 3;
    v.result.as_mut().unwrap().request_id = 3;
    v.result.as_mut().unwrap().status = CraftStatus::Rejected;
    assert_eq!(event(v, Some(1)), Some(Event::Rejected));
    assert!(!c.matches(&s));
    let v = s.model.survival.as_mut().unwrap().craft.as_mut().unwrap();
    v.active = None;
    v.result.as_mut().unwrap().request_id = 2;
    v.result.as_mut().unwrap().status = CraftStatus::Success;
    assert_eq!(event(v, Some(1)), Some(Event::Completed));
    v.result.as_mut().unwrap().status = CraftStatus::Interrupted;
    assert_eq!(event(v, Some(1)), Some(Event::Interrupted));
}

#[test]
fn same_revision_tool_replacement_wear_slot_or_material_changes_expire_controls() {
    let mut s = Session::default();
    s.model.inventory.slots[0] = Some(InventoryEntry {
        item_id: CROWBAR.into(),
        quantity: 1,
        instance: Some(ItemInstance {
            uuid: [1; 16],
            durability: 30,
        }),
    });
    s.model.inventory.slots[9] = Some(InventoryEntry {
        item_id: "exa:craft/scrap".into(),
        quantity: 1,
        instance: None,
    });
    let c = Controls::new(&s);
    let original = s.model.inventory.clone();
    for change in 0..6 {
        s.model.inventory = original.clone();
        let inv = &mut s.model.inventory;
        let tool = inv.slots[0].as_mut().unwrap().instance.as_mut().unwrap();
        match change {
            0 => tool.uuid = [2; 16],
            1 => tool.durability += 1,
            2 => inv.slots.swap(0, 8),
            3 => inv.slots[9].as_mut().unwrap().quantity += 1,
            4 => inv.revision += 1,
            _ => s.generation += 1,
        }
        assert!(!c.matches(&s));
    }
}

#[test]
fn life_change_and_blur_have_different_effects_on_queued_work() {
    let mut h = Host::default();
    h.enter(super::super::Destination::Demo);
    assert!(h.craft_state().unavailable.is_some());
    assert!(h.craft_catalog().is_err());
    h.session.model.survival = Some(Box::new(SurvivalSnapshot {
        life: Default::default(),
        needs: Default::default(),
        craft: Some(view()),
        utility: None,
        death_cause: None,
        remains: vec![],
    }));
    let before = h.boundary();
    h.crafting.selection = Some((Scope::default(), 0));
    h.crafting.queued_start = Some(2);
    h.crafting.profession = Some(1);
    h.release_controls();
    assert!(h.crafting.selection.is_none());
    let mut inputs = Inputs::read(&h.session);
    inputs.pending = Some(2);
    assert_eq!(h.crafting.cancellable(&inputs), Some(2));
    inputs.pending = Some(3);
    assert_eq!(h.crafting.cancellable(&inputs), None);
    assert_eq!(h.crafting.profession, Some(1));
    let scope = h.scope;
    h.session.model.survival.as_mut().unwrap().life.generation += 1;
    h.advance(before, false, 0., None);
    assert_ne!(h.scope, scope);
    assert_eq!(h.crafting.profession, None);
    assert_eq!(h.crafting.queued_start, None);
}
