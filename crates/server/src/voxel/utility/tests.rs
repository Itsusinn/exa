use super::*;
use crate::assembly::tests::device;
use exa_model::utility::{
    fuel_millijoules, GENERATOR_CAPACITY_MILLIJOULES, PURIFIER_MILLIJOULES_PER_SERVING,
};
use EquipmentKind::{Cable, Generator, Tank, WaterIntake, WaterPurifier};
use UtilityAction::*;
use UtilityInventory::{DrinkingWater, Fuel};

type Receiver = mpsc::Receiver<ServerMessage>;
const ON: UtilityAction = SetEnabled { enabled: true };
const LOAD: UtilityAction = LoadFuel {
    slot: 11,
    expected_inventory_revision: 0,
};
const POSITION: [f32; 3] = [30.5, 20., 33.5];

fn login(w: &mut VoxelWorld, player: u32, profile: u8) -> Receiver {
    let (tx, rx) = mpsc::channel(128);
    w.register_profile(player, [profile; 16], format!("P{player}"), tx)
        .unwrap();
    let p = w.players.get_mut(&player).unwrap();
    p.character.body.position = POSITION;
    p.character.body.grounded = true;
    rx
}

fn stack(id: &str, quantity: u32) -> Option<InventoryEntry> {
    Some(InventoryEntry {
        item_id: id.into(),
        quantity,
        instance: None,
    })
}

fn world(kind: EquipmentKind) -> (VoxelWorld, Receiver) {
    let mut w = VoxelWorld::fixture(83);
    w.mode = GameMode::Survival;
    w.npcs.clear();
    w.ground.items_for_test_mut().clear();
    let rx = login(&mut w, 1, 1);
    let p = w.players.get_mut(&1).unwrap();
    p.character.inventory = PlayerInventory::default();
    p.character.inventory.slots[11] = stack("exa:wood", 2);
    let mut d = device(1, kind, [30, 20, 30]);
    d.utility = kind.initial_utility();
    d.revision = 3;
    w.terrain.equipment.insert(1, d);
    *w.industry.next_equipment_id_for_test_mut() = 2;
    *w.industry.revision_for_test_mut() = 5;
    (w, rx)
}

fn request(w: &VoxelWorld, player: u32, action: UtilityAction) -> UtilityRequest {
    let p = &w.players[&player];
    UtilityRequest {
        player_id: player,
        generation: p.character.life.generation,
        request_id: p
            .actions
            .utility_reply
            .as_ref()
            .map_or(1, |r| r.request_id + 1),
        id: 1,
        revision: w.terrain.equipment[&1].revision,
        yaw: 0.,
        pitch: (0.5 - exa_simulation::EYE_HEIGHT).atan2(3.),
        action,
    }
}

fn send(w: &mut VoxelWorld, r: UtilityRequest, success: bool) -> UtilityResult {
    let before = facts(w, r.player_id);
    let container_error = w.players[&r.player_id].actions.container_error.clone();
    w.take_survival_dirty();
    w.equipment_command(r.player_id, EquipmentCommand::Utility(r));
    assert_eq!(w.take_survival_dirty(), success);
    let p = &w.players[&r.player_id];
    assert!(
        p.actions.container_error == container_error,
        "Wrong container feedback"
    );
    let reply = w.survival_view(p).unwrap().utility.unwrap();
    assert_eq!(reply.request_id, r.request_id);
    assert_eq!(reply.id, if r.id > i64::MAX as u64 { 0 } else { r.id });
    assert_eq!(reply.success, success, "Unexpected utility request outcome");
    assert!(!reply.message.is_empty() && reply.message.len() <= UTILITY_MESSAGE_BYTES);
    if success {
        assert_eq!(w.industry.revision(), before.2 + 1);
        assert_eq!(w.terrain.equipment[&r.id].revision, w.industry.revision());
        assert_eq!(p.actions.edit_after, w.tick + 6);
        assert!(w.industry.ledger().valid_for(w.terrain.equipment.values()));
    } else {
        assert_eq!(facts(w, r.player_id), before);
    }
    reply
}

fn facts(
    w: &VoxelWorld,
    player: u32,
) -> (PlayerInventory, Vec<Equipment>, u64, ExchangeLedger, u64) {
    let p = &w.players[&player];
    (
        p.character.inventory.clone(),
        w.terrain.equipment.values().cloned().collect(),
        w.industry.revision(),
        w.industry.ledger(),
        p.actions.edit_after,
    )
}

fn act(w: &mut VoxelWorld, action: UtilityAction, success: bool) -> UtilityResult {
    let r = request(w, 1, action);
    send(w, r, success)
}

fn produce(w: &mut VoxelWorld, n: u32) {
    let work = u64::from(n) * PURIFIER_MILLIJOULES_PER_SERVING;
    w.industry.ledger_for_test_mut().utility = UtilityLedger {
        produced: n.into(),
        purifier_mj: work,
        fuel_loaded_mj: work,
        ..Default::default()
    };
    w.terrain.equipment.get_mut(&1).unwrap().utility = Some(DrinkingWater(n));
    *w.industry.revision_for_test_mut() += 1;
}

fn collect(servings: u32) -> UtilityAction {
    CollectWater {
        servings,
        expected_inventory_revision: 0,
    }
}

fn remove(w: &mut VoxelWorld) {
    let r = request(w, 1, ON);
    w.equipment_command(
        1,
        EquipmentCommand::Remove {
            id: r.id,
            revision: r.revision,
            yaw: r.yaw,
            pitch: r.pitch,
            inventory_revision: w.players[&1].character.inventory.revision,
        },
    );
}

#[test]
fn switches_are_independent_of_resources_and_invalidate_old_results() {
    for kind in [Generator, WaterIntake, WaterPurifier] {
        let (mut w, _rx) = world(kind);
        w.terrain.equipment.get_mut(&1).unwrap().reading = Some(EquipmentReading {
            temperature_k: None,
            pressure_pa: None,
            volume_m3: 0.,
            capacity_m3: 0.,
            flow_m3_s: 0.,
            status: "旧".into(),
            thermal: None,
        });
        let revision = w.industry.revision();
        let bag = w.players[&1].character.inventory.clone();
        assert!(
            act(&mut w, ON, true).message.contains("开关"),
            "Missing switch restriction"
        );
        assert!(!w.apply_industry_result(revision, Err("stale".into())));
        assert!(w.terrain.equipment[&1].enabled);
        assert!(w.terrain.equipment[&1].reading.is_none());
        let off = SetEnabled { enabled: false };
        let rejected = request(&w, 1, off);
        send(&mut w, rejected, false);
        w.tick += 6;
        let before = facts(&w, 1);
        w.equipment_command(1, EquipmentCommand::Utility(rejected));
        assert_eq!(facts(&w, 1), before);
        act(&mut w, ON, false);
        act(&mut w, off, true);
        assert!(!w.terrain.equipment[&1].enabled);
        assert_eq!(w.players[&1].character.inventory, bag);
    }
    for kind in [Cable, Tank, EquipmentKind::Pump, EquipmentKind::Valve] {
        let (mut w, _rx) = world(kind);
        act(&mut w, ON, false);
    }
}

#[test]
fn exact_slot_load_full_generator_and_explicit_discard_only_when_stopped() {
    let (mut w, _rx) = world(Generator);
    act(
        &mut w,
        LoadFuel {
            slot: 35,
            expected_inventory_revision: 0,
        },
        false,
    );
    act(&mut w, collect(1), false);
    let mj = fuel_millijoules("exa:wood").unwrap();
    w.terrain.equipment.get_mut(&1).unwrap().utility = Some(Fuel(GENERATOR_CAPACITY_MILLIJOULES));
    w.industry.ledger_for_test_mut().utility.fuel_loaded_mj = GENERATOR_CAPACITY_MILLIJOULES;
    act(&mut w, LOAD, false);
    let discard = DiscardFuel {
        expected_millijoules: GENERATOR_CAPACITY_MILLIJOULES,
    };
    act(&mut w, discard, true);
    w.tick += 6;
    act(
        &mut w,
        DiscardFuel {
            expected_millijoules: 0,
        },
        false,
    );
    act(&mut w, ON, true);
    w.tick += 6;
    act(&mut w, LOAD, true);
    assert_eq!(
        w.players[&1].character.inventory.slots[11],
        stack("exa:wood", 1)
    );
    assert_eq!(w.players[&1].character.inventory.revision, 1);
    assert_eq!(w.terrain.equipment[&1].utility, Some(Fuel(mj)));
    assert_eq!(
        w.industry.ledger().utility.fuel_loaded_mj,
        GENERATOR_CAPACITY_MILLIJOULES + mj
    );
    w.tick += 6;
    act(&mut w, LOAD, false);
    let discard = DiscardFuel {
        expected_millijoules: mj,
    };
    act(&mut w, discard, false);
    act(&mut w, SetEnabled { enabled: false }, true);
    w.tick += 6;
    remove(&mut w);
    assert!(
        w.players[&1].actions.container_error.contains("物料"),
        "Missing material warning on fuel load"
    );
    act(
        &mut w,
        DiscardFuel {
            expected_millijoules: mj - 1,
        },
        false,
    );
    let bag = w.players[&1].character.inventory.clone();
    act(&mut w, discard, true);
    assert_eq!(w.players[&1].character.inventory, bag);
    assert_eq!(
        w.industry.ledger().utility.fuel_discarded_mj,
        GENERATOR_CAPACITY_MILLIJOULES + mj
    );
    w.tick += 6;
    remove(&mut w);
    assert!(w.terrain.equipment.is_empty());
}

#[test]
fn collect_uses_current_production_and_requires_full_batch_space() {
    let (mut w, _rx) = world(WaterPurifier);
    let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
    bag.slots.fill(stack("exa:stone", 1));
    bag.slots[35] = stack(DRINK, 61);
    produce(&mut w, 4);
    for n in [0, 65, 5, 4] {
        act(&mut w, collect(n), false);
    }
    act(
        &mut w,
        DiscardFuel {
            expected_millijoules: 4,
        },
        false,
    );
    remove(&mut w);
    assert!(
        w.players[&1].actions.container_error.contains("物料"),
        "Missing material warning on collection"
    );
    w.players.get_mut(&1).unwrap().character.inventory.slots[2] = None;
    let r = request(&w, 1, collect(64));
    produce(&mut w, 64);
    send(&mut w, r, true);
    let bag = &w.players[&1].character.inventory;
    assert_eq!(bag.slots[35], stack(DRINK, 64));
    assert_eq!(bag.slots[2], stack(DRINK, 61));
    assert_eq!(bag.revision, 1);
    assert_eq!(w.industry.ledger().utility.collected, 64);
    assert_eq!(w.terrain.equipment[&1].utility, Some(DrinkingWater(0)));
}

#[test]
fn two_profiles_race_one_revision_with_private_sticky_receipts() {
    let (mut w, _rx) = world(WaterPurifier);
    let _peer = login(&mut w, 2, 2);
    w.players.get_mut(&2).unwrap().character.inventory = PlayerInventory::default();
    produce(&mut w, 10);
    let a = request(&w, 1, collect(3));
    let b = request(&w, 2, collect(4));
    let first = send(&mut w, a, true);
    assert!(w.survival_view(&w.players[&2]).unwrap().utility.is_none());
    assert!(
        send(&mut w, b, false).message.contains("变化"),
        "Missing conflicting revision warning"
    );
    w.tick += 6;
    let before = facts(&w, 1);
    let mut reuse = request(&w, 1, ON);
    reuse.request_id = a.request_id;
    for duplicate in [a, reuse] {
        w.equipment_command(1, EquipmentCommand::Utility(duplicate));
    }
    assert_eq!(facts(&w, 1), before);
    assert_eq!(
        w.survival_view(&w.players[&1]).unwrap().utility,
        Some(first)
    );
    let retry = request(&w, 2, collect(4));
    send(&mut w, retry, true);
    assert_eq!(w.industry.ledger().utility.collected, 7);
    assert_eq!(w.players[&2].character.inventory.slots[0], stack(DRINK, 4));
    w.tick += 6;
    let mut older = request(&w, 2, ON);
    older.request_id = 1;
    w.equipment_command(2, EquipmentCommand::Utility(older));
    assert!(!w.terrain.equipment[&1].enabled);
    assert_eq!(
        w.players[&2]
            .actions
            .utility_reply
            .as_ref()
            .unwrap()
            .request_id,
        2
    );
}

mod rejection;
mod water;
