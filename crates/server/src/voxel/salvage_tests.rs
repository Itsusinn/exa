//! Set EXA_SALVAGE_RUN to a fresh decimal number. Run, in order:
//! cargo test -p exa-server --lib --jobs 2 voxel::salvage_tests::salvage_start -- --exact --ignored --nocapture
//! Run the native castle_salvage test or the legacy crafting_salvage.gd script.
//! cargo test -p exa-server --lib --jobs 2 voxel::salvage_tests::salvage_audit -- --exact --ignored --nocapture
//! See native-desktop/README.md for the isolated native route.
use super::expedition_tests::rows;
use super::*;
use exa_model::progression::{Profession, Skill};
use serde_json::{json, Value};
use std::{fs, path::PathBuf};

const BED: [i32; 3] = [-384, 40, 201];
const BOX: [i32; 3] = [-385, 34, 198];
const FEET: [[f32; 3]; 2] = [[-381.5, 40., 201.5], [-382.5, 34., 198.5]];
const GUARD: u32 = 0x817e780c;
const LOOT: &str = "0cb416d14abe8f7a809ffe7f00c62200";

fn directory() -> Result<PathBuf> {
    let id: u64 = std::env::var("EXA_SALVAGE_RUN")?.parse()?;
    Ok(Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/r5-f2-validation")
        .join(format!("run-{id}")))
}

fn sources(world: &VoxelWorld) {
    for ((cell, id), feet) in [(BED, "exa:furniture/bed"), (BOX, "exa:furniture/toolbox")]
        .into_iter()
        .zip(FEET)
    {
        assert_eq!(
            world.registry.block_item_id(world.terrain.get(cell)),
            Some(id)
        );
        assert!(!exa_simulation::overlaps_grid(feet, &world.terrain));
        assert!(world.terrain.solid([cell[0] + 2, cell[1] - 1, cell[2]]));
        let yaw = -std::f32::consts::FRAC_PI_2;
        let pitch = (0.25 - exa_simulation::EYE_HEIGHT).atan2(2.);
        let hit = exa_simulation::targeting::target_block(&world.terrain, feet, yaw, pitch);
        assert_eq!(hit.unwrap().position, cell);
        if cell == BOX {
            assert_eq!(
                exa_simulation::targeted_container(&world.terrain, feet, yaw, pitch),
                Some(cell)
            );
        }
    }
    let chest = &world.containers[&BOX];
    assert_eq!((chest.revision, chest.items.len()), (0, 1));
    let item = &chest.items[0];
    assert_eq!((item.item_id.as_str(), item.quantity), (CROWBAR, 1));
    let tool = item.instance.unwrap();
    assert_eq!(uuid::Uuid::from_bytes(tool.uuid).simple().to_string(), LOOT);
    assert_eq!(tool.durability, 35);
}

// A separate unarmed visitor fights the generated guard before either survivor joins.
fn cleared_keep() -> Result<VoxelWorld> {
    let mut w = VoxelWorld::new(12345)?;
    w.mode = GameMode::Survival;
    w.ensure_column([-25, 12])?;
    w.ensure_column([-24, 12])?;
    sources(&w);
    let (tx, mut rx) = mpsc::channel(512);
    let start = [-382.5, 34., 201.5];
    w.register_at(3, tx, start)?;
    let mut hits = Vec::new();
    for seq in 1..=100 {
        let Some(actor) = w
            .npcs
            .nearby(start, 4.)
            .find(|(_, npc)| npc.actor.id == GUARD)
            .map(|(_, npc)| npc.actor.clone())
        else {
            break;
        };
        if hits.last() != Some(&actor.hp) {
            hits.push(actor.hp);
        }
        w.input_for_life(
            3,
            1,
            seq,
            PlayerInput {
                attack: true,
                yaw: (actor.position[0] - start[0]).atan2(start[2] - actor.position[2]),
                pitch: -0.35,
                ..Default::default()
            },
        )?;
        // Offline, unarmed visitor, deliberately absent from the two saved profiles.
        // Settle the real combat loop and require publication to reject the guest.
        assert!(w.rejected_step(3).survival.is_some());
        while let Ok(message) = rx.try_recv() {
            assert!(!matches!(message, ServerMessage::World3d(_)));
        }
    }
    assert_eq!(hits, [30, 20, 10]);
    assert!(w.players[&3].character.hp > 0);
    w.unregister_player(3);
    assert!(!w.npcs.all().iter().any(|npc| npc.actor.id == GUARD));
    sources(&w);
    Ok(w)
}

#[test]
fn generated_keep_has_reachable_bed_and_worn_tool_after_combat() -> Result<()> {
    cleared_keep()?;
    Ok(())
}

fn join(w: &mut VoxelWorld, role: u8) -> Result<mpsc::Receiver<ServerMessage>> {
    let (tx, rx) = mpsc::channel(128);
    w.register_profile(u32::from(role), [role; 16], format!("Salvage{role}"), tx)?;
    Ok(rx)
}

fn equip(w: &mut VoxelWorld, role: u8, slot: usize, id: &str, durability: u32) -> Result<()> {
    let item = InventoryEntry {
        item_id: id.into(),
        quantity: 1,
        instance: Some(ItemInstance {
            uuid: *uuid::Uuid::new_v4().as_bytes(),
            durability,
        }),
    };
    w.restored_instances.check(id, 1, item.instance)?;
    let bag = &mut w
        .players
        .get_mut(&u32::from(role))
        .unwrap()
        .character
        .inventory;
    assert!(bag.slots[slot].replace(item).is_none());
    Ok(())
}

#[test]
#[ignore = "create a new isolated keep checkpoint for salvage validation"]
fn salvage_start() -> Result<()> {
    let dir = directory()?;
    fs::create_dir_all(dir.parent().unwrap())?;
    fs::create_dir(&dir)?;
    let save = dir.join("survival");
    fs::create_dir(&save)?;
    let path = save.join("world3d.bin");
    let mut w = cleared_keep()?;
    for role in [1u8, 2] {
        let _rx = join(&mut w, role)?;
        let id = u32::from(role);
        w.players.get_mut(&id).unwrap().character.body.position = FEET[id as usize - 1];
        equip(&mut w, role, 3, "exa:craft/stone_hammer", 40)?;
        if role == 1 {
            equip(&mut w, role, 4, "exa:craft/stone_knife", 24)?;
        }
        fs::write(
            save.join(format!("{role}.uuid")),
            uuid::Uuid::from_bytes([role; 16]).to_string(),
        )?;
    }
    w.save(&path)?;
    let mut restored = VoxelWorld::load(&path)?;
    sources(&restored);
    for role in [1u8, 2] {
        let _rx = join(&mut restored, role)?;
        let id = u32::from(role);
        let p = &restored.players[&id];
        assert_eq!(p.character.body.position, FEET[id as usize - 1]);
        assert_eq!(
            p.character.inventory.slots,
            w.players[&id].character.inventory.slots
        );
        assert_eq!(p.character.progression, Progression::new(1).unwrap());
        let initial = rows(&p.character.inventory);
        fs::write(
            dir.join(format!("initial-{role}.json")),
            serde_json::to_vec(&initial)?,
        )?;
        println!(
            "SALVAGE_INITIAL role={role} occupied={}",
            initial.as_array().unwrap().len()
        );
    }
    println!("SALVAGE_START=PASS {}", dir.display());
    Ok(())
}

#[test]
#[ignore = "read back the stopped salvage world without saving"]
fn salvage_audit() -> Result<()> {
    let dir = directory()?;
    let mut w = VoxelWorld::load(&dir.join("survival/world3d.bin"))?;
    assert_eq!(w.mode(), GameMode::Survival);
    assert_eq!(w.saved_players.len(), 2);
    for cell in [BED, BOX] {
        assert_eq!(w.terrain.get(cell), AIR);
        assert!(!w.containers.contains_key(&cell));
    }
    assert!(!w.npcs.all().iter().any(|npc| npc.actor.id == GUARD));
    for role in [1u8, 2] {
        let _rx = join(&mut w, role)?;
        let p = &w.players[&u32::from(role)];
        assert!(
            p.character.life.died_at.is_none()
                && p.character.life.generation == 1
                && p.character.hp > 0
        );
        assert!(distance(p.character.body.position, FEET[usize::from(role - 1)]) < 0.1);
        let initial: Value =
            serde_json::from_slice(&fs::read(dir.join(format!("initial-{role}.json")))?)?;
        let mut expected = initial.as_array().unwrap().clone();
        expected[3][4] = json!(if role == 1 { 38 } else { 36 });
        if role == 1 {
            expected[4][4] = json!(23);
            expected[5][2] = json!(3);
        } else {
            expected.insert(4, json!([4, CROWBAR, 1, LOOT, 59]));
        }
        expected.insert(
            5,
            json!([5, "exa:plank", if role == 1 { 6 } else { 2 }, "", 0]),
        );
        let slots = rows(&p.character.inventory);
        assert_eq!(slots, Value::Array(expected));
        let xp = [Skill::Carpentry, Skill::FirstAid, Skill::Mechanics]
            .map(|s| p.character.progression.experience(s));
        assert_eq!(xp, if role == 1 { [2, 2, 0] } else { [0, 0, 14] });
        assert_eq!(
            p.character.progression.profession(),
            (role == 2).then_some(Profession::Mechanic)
        );
        for stage in ["settled", "reopened"] {
            let client: Value =
                serde_json::from_slice(&fs::read(dir.join(format!("{stage}-{role}.json")))?)?;
            assert_eq!(client, json!({"slots": slots, "xp": xp, "generation": 1}));
        }
        println!("SALVAGE_DISK role={role} xp={xp:?}");
    }
    println!("SALVAGE_AUDIT=PASS");
    Ok(())
}
