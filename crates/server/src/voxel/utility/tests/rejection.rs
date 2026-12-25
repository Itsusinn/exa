use super::*;

#[test]
fn bad_identity_life_sequence_and_closed_sessions_cannot_mutate_or_advance() {
    let (mut w, rx) = world(Generator);
    let r = request(&w, 1, LOAD);
    let before = facts(&w, 1);
    for invalid in [
        UtilityRequest { player_id: 2, ..r },
        UtilityRequest { generation: 0, ..r },
        UtilityRequest { generation: 2, ..r },
        UtilityRequest { request_id: 0, ..r },
        UtilityRequest {
            request_id: i64::MAX as u64 + 1,
            ..r
        },
    ] {
        w.equipment_command(1, EquipmentCommand::Utility(invalid));
    }
    w.mode = GameMode::Sandbox;
    w.equipment_command(
        1,
        EquipmentCommand::Utility(UtilityRequest { generation: 0, ..r }),
    );
    w.mode = GameMode::Survival;
    assert!(w.players[&1].actions.utility_reply.is_none());
    assert_eq!(facts(&w, 1), before);
    send(&mut w, r, true);
    let late = request(&w, 1, ON);
    w.tick += 6;
    drop(rx);
    w.equipment_command(1, EquipmentCommand::Utility(late));
    assert!(!w.terrain.equipment[&1].enabled);
    w.unregister_player(1);
    w.equipment_command(1, EquipmentCommand::Utility(late));
    let _rx = login(&mut w, 2, 1);
    w.equipment_command(2, EquipmentCommand::Utility(late));
    assert!(w.players[&2].actions.utility_reply.is_none());
    let new = request(&w, 2, ON);
    send(&mut w, new, true);
    w.tick += 6;
    let stale = request(&w, 2, SetEnabled { enabled: false });
    w.players
        .get_mut(&2)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    w.end_life(2);
    w.equipment_command(2, EquipmentCommand::Utility(stale));
    assert!(w.survival_view(&w.players[&2]).unwrap().utility.is_none());
    w.new_character(2, 1);
    assert_eq!(w.players[&2].character.life.generation, 2);
    w.players.get_mut(&2).unwrap().character.body.position = POSITION;
    w.equipment_command(2, EquipmentCommand::Utility(stale));
    assert!(w.players[&2].actions.utility_reply.is_none());
    assert!(w.terrain.equipment[&1].enabled);
}

#[test]
fn guest_and_missing_profile_cannot_operate_even_with_a_matching_life() {
    let (mut w, _rx) = world(Generator);
    let (tx, _guest) = mpsc::channel(128);
    w.register_player(2, tx).unwrap();
    w.players.get_mut(&2).unwrap().character.body.position = POSITION;
    let r = request(&w, 2, ON);
    assert!(w.matches_life(2, r.generation));
    let before = facts(&w, 2);
    w.equipment_command(2, EquipmentCommand::Utility(r));
    assert_eq!(facts(&w, 2), before);
    assert!(w.players[&2].actions.utility_reply.is_none());
}

#[test]
fn rejects_invalid_numbers_and_obstructed_or_distant_aim() {
    let (mut w, _rx) = world(Generator);
    for mut r in [
        UtilityRequest {
            id: 0,
            ..request(&w, 1, LOAD)
        },
        UtilityRequest {
            id: u64::MAX,
            ..request(&w, 1, LOAD)
        },
        UtilityRequest {
            revision: u64::MAX,
            ..request(&w, 1, LOAD)
        },
        UtilityRequest {
            yaw: f32::NAN,
            ..request(&w, 1, LOAD)
        },
        UtilityRequest {
            pitch: f32::INFINITY,
            ..request(&w, 1, LOAD)
        },
        UtilityRequest {
            yaw: 2.0,
            ..request(&w, 1, LOAD)
        },
    ] {
        r.request_id = request(&w, 1, LOAD).request_id;
        send(&mut w, r, false);
    }
    w.players.get_mut(&1).unwrap().character.body.position[2] += 10.;
    act(&mut w, LOAD, false);
    w.players.get_mut(&1).unwrap().character.body.position = POSITION;
    w.terrain.set([30, 21, 32], STONE);
    let failed = request(&w, 1, LOAD);
    send(&mut w, failed, false);
    w.terrain.set([30, 21, 32], AIR);
    let before = facts(&w, 1);
    w.equipment_command(
        1,
        EquipmentCommand::Utility(UtilityRequest {
            action: ON,
            ..failed
        }),
    );
    assert_eq!(facts(&w, 1), before);
    act(&mut w, LOAD, true);
}

#[test]
fn container_rest_dressing_and_crafting_are_exclusive() {
    let (mut w, _rx) = world(Generator);
    w.players.get_mut(&1).unwrap().actions.open_container = Some([1; 3]);
    act(&mut w, ON, false);
    let p = w.players.get_mut(&1).unwrap();
    assert!(p.actions.open_container.take().is_some());
    p.start_rest(1).unwrap();
    act(&mut w, ON, false);
    let p = w.players.get_mut(&1).unwrap();
    p.cancel_rest(1).unwrap();
    p.hurt(injury::Damage::Enemy(GameMode::Survival));
    p.character.inventory.slots[6] = stack(BANDAGE, 1);
    p.start_dressing(2, 0, BodyPart::LeftLeg, 6, BANDAGE)
        .unwrap();
    act(&mut w, LOAD, false);
    let p = w.players.get_mut(&1).unwrap();
    assert!(p.actions.dressing.is_some());
    p.interrupt_dressing("取消");
    w.craft_request(
        1,
        CraftRequest {
            player_id: 1,
            request_id: 1,
            generation: 1,
            revision: 0,
            action: CraftAction::Start {
                recipe_id: "exa:plank_from_oak_log".into(),
                target_slot: None,
            },
        },
    );
    assert!(w.players[&1].actions.craft_action.is_some());
    act(&mut w, LOAD, false);
    assert!(w.players[&1].actions.craft_action.is_some());
}

#[test]
fn overflow_and_unbalanced_distant_stock_roll_back_every_fact() {
    let (mut w, _rx) = world(Generator);
    let max = i64::MAX as u64;
    *w.industry.revision_for_test_mut() = max;
    act(&mut w, LOAD, false);
    *w.industry.revision_for_test_mut() = 5;
    w.players.get_mut(&1).unwrap().character.inventory.revision = max;
    act(
        &mut w,
        LoadFuel {
            slot: 11,
            expected_inventory_revision: max,
        },
        false,
    );
    w.players.get_mut(&1).unwrap().character.inventory.revision = 0;
    w.industry.ledger_for_test_mut().utility = UtilityLedger {
        fuel_loaded_mj: u64::MAX,
        fuel_discarded_mj: u64::MAX,
        ..Default::default()
    };
    assert!(w.industry.ledger().valid_for(w.terrain.equipment.values()));
    act(&mut w, LOAD, false);
    w.industry.ledger_for_test_mut().utility = UtilityLedger::default();
    let mut other = device(2, Generator, [55, 20, 55]);
    other.utility = Some(Fuel(1));
    w.terrain.equipment.insert(2, other);
    *w.industry.next_equipment_id_for_test_mut() = 3;
    act(&mut w, LOAD, false);
    w.industry.ledger_for_test_mut().utility.fuel_loaded_mj = 1;
    w.players.get_mut(&1).unwrap().character.inventory.slots[11] = stack("exa:coal_ore", 1);
    act(&mut w, LOAD, true);
    assert_eq!(
        w.terrain.equipment[&1].utility,
        Some(Fuel(fuel_millijoules("exa:coal_ore").unwrap()))
    );
}

#[test]
fn reopen_preserves_equipment_ledger_and_inventory_but_forgets_reply() {
    let (mut w, _rx) = world(Generator);
    act(&mut w, LOAD, true);
    let bag = w.players[&1].character.inventory.clone();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r6-c3b-validation");
    std::fs::create_dir_all(&root).unwrap();
    let dir = tempfile::tempdir_in(root).unwrap();
    let path = dir.path().join("world.bin");
    w.save(&path).unwrap();
    let mut reopened = VoxelWorld::load(&path).unwrap();
    assert_eq!(reopened.terrain.equipment, w.terrain.equipment);
    assert_eq!(reopened.industry.ledger(), w.industry.ledger());
    let _rx2 = login(&mut reopened, 2, 1);
    let restored = &reopened.players[&2].character.inventory;
    assert_eq!(restored.slots, bag.slots);
    assert_eq!(restored.selected, bag.selected);
    // PlayerData restores connection-local revisions at zero.
    assert_eq!(restored.revision, 0);
    assert!(reopened.players[&2].actions.utility_reply.is_none());
}
