use super::*;
use crate::frontier_data::Counts;
use fleet::{Change, VehicleId};
use std::fs;

const TOOL: [u8; 16] = [56; 16];
const PARK: [f32; 3] = [37., 7., 30.];

fn directory() -> tempfile::TempDir {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r7-c1c2c-validation/worlds");
    fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

fn knife() -> InventoryEntry {
    InventoryEntry {
        item_id: "exa:craft/stone_knife".into(),
        instance: Some(ItemInstance {
            uuid: TOOL,
            durability: 17,
        }),
        quantity: 1,
    }
}

fn change(w: &mut VoxelWorld, id: VehicleId, change: Change) {
    let fleet = &mut w.frontier.fleet;
    let revision = fleet.get(id).unwrap().revision;
    fleet
        .replace(id, revision, change, &w.terrain, &[])
        .unwrap();
}

fn park(w: &mut VoxelWorld) -> VehicleId {
    let id = w
        .frontier
        .fleet
        .create(VehiclePose::new(PARK, 0.).unwrap(), &w.terrain, &[])
        .unwrap();
    for slot in VehicleSlot::ALL {
        let v = w.frontier.fleet.get(id).unwrap();
        let mut assembly = v.assembly;
        assembly
            .install(v.service_context(), slot, slot.part())
            .unwrap();
        change(w, id, Change::Service(assembly));
    }
    let v = w.frontier.fleet.get(id).unwrap();
    let mut assembly = v.assembly;
    let fuel = assembly.load_one(v.service_context(), "exa:plank").unwrap();
    let credit = w
        .frontier
        .energy
        .preview(Transfer::Load("exa:plank"), 0, fuel)
        .unwrap();
    assembly.consume_drive(123).unwrap();
    let energy = credit
        .preview(Transfer::Drive(123), fuel, assembly.fuel_millijoules())
        .unwrap();
    change(w, id, Change::Service(assembly));
    w.frontier.energy = energy;
    change(
        w,
        id,
        Change::Deposit {
            slot: 8,
            item: knife(),
        },
    );
    id
}

fn check_generation(path: &Path, expected: Counts) -> String {
    let bytes = fs::read(path).unwrap();
    assert!(bytes.starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
    let save: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
    let reference = save.frontier.unwrap();
    assert_eq!(reference.counts, expected);
    for other in [
        save.chunk_archive,
        save.player_archive,
        save.entity_archive,
        save.industry_archive,
    ] {
        assert_eq!(other.as_ref(), Some(&reference.generation));
    }
    let file = path
        .with_extension("frontier")
        .join(format!("{}.rkyv", reference.generation));
    assert!(fs::read(file).unwrap().starts_with(b"DNGFRT01"));
    reference.generation
}

#[test]
fn v29_survival_same_frame_retains_claim_reputation_dead_offline_and_cargo() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let mut w = world();
    w.set_save_path(path.clone());
    let _a = login(&mut w, 1, A);
    let _b = login(&mut w, 2, B);
    w.advance_calendar().unwrap();
    let aid = resident(&mut w, -3, FurnitureKind::MedicalCabinet);
    let road = resident(&mut w, -2, FurnitureKind::Toolbox);
    // The two handmade room columns are part of the fixture map, like the
    // legacy shelter. Freeze them too, without inventing procedural starts.
    w.towns = terrain::towns::Towns::new(w.world_seed, w.terrain.columns()).unwrap();
    accept(&mut w, aid);
    let owner = Character::new(A, 1).unwrap();
    let roster = w.frontier.roster.as_mut().unwrap();
    let panel = roster.panel(w.clock, aid.network_id, owner).unwrap();
    let delivery = roster
        .prepare(w.clock, owner, panel, Action::Deliver(1))
        .unwrap();
    roster.commit(w.clock, owner, delivery).unwrap();
    accept(&mut w, road);
    w.unregister_player(1);
    w.players
        .get_mut(&2)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    w.end_life(2);
    let id = park(&mut w);
    let expected = w.frontier_snapshot().unwrap();
    assert!(expected.roster.scores[0].valley_aid > 0);
    assert_eq!(expected.energy.driven_mj(), 123);
    assert_eq!(
        expected.energy.loaded_mj() - 123,
        u128::from(expected.fleet.vehicles[0].assembly.fuel_millijoules)
    );
    let old_clock = w.clock;
    let frame = w.checkpoint_snapshot().unwrap().unwrap();
    w.new_character(2, 1);
    w.advance_calendar().unwrap();
    assert_ne!(w.frontier_snapshot().unwrap(), expected);
    frame.write().unwrap();
    check_generation(
        &path,
        Counts {
            vehicles: 1,
            residents: 2,
            scores: 2,
        },
    );
    let mut loaded = VoxelWorld::load(&path).unwrap();
    assert_eq!(loaded.clock, old_clock);
    assert!(loaded.survival.lives[&B].died_at.is_some());
    assert_eq!(loaded.saved_players[&A], w.saved_players[&A]);
    assert_eq!(loaded.frontier_snapshot().unwrap(), expected);
    assert_eq!(
        loaded
            .frontier
            .roster
            .as_ref()
            .unwrap()
            .pending(owner)
            .collect::<Vec<_>>(),
        [road.network_id]
    );
    assert_eq!(loaded.frontier.fleet.tool_owner(&TOOL), Some(id));
    assert!(loaded.restored_instances.contains(&TOOL));
    let _dead = login(&mut loaded, 3, B);
    assert!(loaded.awaiting_successor(3));
    loaded.save(&path).unwrap();
    assert_eq!(
        VoxelWorld::load(&path)
            .unwrap()
            .frontier_snapshot()
            .unwrap(),
        expected
    );
}

#[test]
fn v29_sandbox_guest_feet_tools_and_occupied_seat_gate_publication() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let mut w = VoxelWorld::fixture(41);
    w.npcs.clear();
    let id = park(&mut w);
    let (tx, _rx) = mpsc::channel(64);
    w.register_player(7, tx).unwrap();
    let feet = w.players[&7].character.body.position;
    w.save(&path).unwrap();
    let bytes = fs::read(&path).unwrap();
    let expected = w.frontier_snapshot().unwrap();
    check_generation(
        &path,
        Counts {
            vehicles: 1,
            residents: 0,
            scores: 0,
        },
    );
    change(&mut w, id, Change::Board(7));
    assert!(w
        .save(&path)
        .unwrap_err()
        .to_string()
        .contains("occupied vehicle"));
    assert!(w.frontier.fleet.driven_by(7).is_some());
    change(&mut w, id, Change::Leave(7));
    w.players.get_mut(&7).unwrap().character.body.position = PARK;
    assert_eq!(
        w.save(&path).unwrap_err().to_string(),
        "vehicle overlaps actor"
    );
    let guest = w.players.get_mut(&7).unwrap();
    guest.character.body.position = feet;
    guest.character.inventory.slots[4] = Some(knife());
    assert!(w
        .save(&path)
        .unwrap_err()
        .to_string()
        .contains("DuplicateTool"));
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let loaded = VoxelWorld::load(&path).unwrap();
    assert!(loaded.saved_players.is_empty() && loaded.frontier.roster.is_none());
    assert_eq!(loaded.frontier_snapshot().unwrap(), expected);
    assert!(loaded.restored_instances.contains(&TOOL));
}

#[test]
fn v29_writer_checks_cargo_against_every_persistent_owner() {
    let dir = directory();
    for owner in 0..5 {
        let mut w = world();
        let _a = login(&mut w, 1, A);
        park(&mut w);
        let path = dir.path().join(format!("world-{owner}.bin"));
        w.save(&path).unwrap();
        let bytes = fs::read(&path).unwrap();
        match owner {
            0..=2 => {
                let p = w.players.get_mut(&1).unwrap();
                p.character.inventory.slots[4] = Some(knife());
                if owner == 2 {
                    p.hurt(injury::Damage::OutOfWorld);
                    w.end_life(1);
                }
                if owner != 0 {
                    w.unregister_player(1);
                }
            }
            3 => w
                .containers
                .get_mut(&[26, 7, 30])
                .unwrap()
                .items
                .push(knife()),
            _ => {
                let item = knife();
                w.ground.items_for_test_mut()[0].item_id = item.item_id;
                w.ground.items_for_test_mut()[0].instance = item.instance;
            }
        }
        assert_eq!(
            w.save(&path).unwrap_err().to_string(),
            "restore frontier fleet: DuplicateTool"
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert!(VoxelWorld::load(&path)
            .unwrap()
            .restored_instances
            .contains(&TOOL));
    }
}

#[test]
fn v29_last_resident_conflict_rejects_writer_and_independently_valid_actor_archive() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let mut w = world();
    let _a = login(&mut w, 1, A);
    resident(&mut w, -2, FurnitureKind::MedicalCabinet);
    resident(&mut w, -1, FurnitureKind::Toolbox);
    w.towns = terrain::towns::Towns::new(w.world_seed, w.terrain.columns()).unwrap();
    park(&mut w);
    w.save(&path).unwrap();
    let key = check_generation(
        &path,
        Counts {
            vehicles: 1,
            residents: 2,
            scores: 1,
        },
    );
    let old = fs::read(&path).unwrap();
    let expected = w.frontier_snapshot().unwrap();
    let pos = expected.roster.residents.last().unwrap().patrol.position;
    w.npcs.spawn((Npc::zombie(1 << 31, [23; 16], pos),));
    let reason = "restore frontier residents: Conflict";
    assert_eq!(w.save(&path).unwrap_err().to_string(), reason);
    assert_eq!(fs::read(&path).unwrap(), old);
    assert!(!path.with_extension("tmp").exists());
    let actor_file = path.with_extension("entities").join(format!("{key}.rkyv"));
    let good = fs::read(&actor_file).unwrap();
    fs::remove_file(&actor_file).unwrap();
    w.write_entity_checkpoint(&path, &key).unwrap();
    let bad = fs::read(&actor_file).unwrap();
    assert_eq!(VoxelWorld::load(&path).err().unwrap().to_string(), reason);
    assert_eq!(fs::read(&actor_file).unwrap(), bad);
    assert_eq!(fs::read(&path).unwrap(), old);
    fs::write(actor_file, good).unwrap();
    assert_eq!(
        VoxelWorld::load(&path)
            .unwrap()
            .frontier_snapshot()
            .unwrap(),
        expected
    );
}
