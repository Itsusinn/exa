use super::*;
use crate::frontier_data::{Checkpoint, WorldFacts};
use exa_model::vehicle::VehicleSlot;
use exa_simulation::vehicle::VehiclePose;
use fleet::{Change, VehicleId};
use survivors::{roster::External, FirstExploration};

const HOME: [f32; 3] = [28.5, 7., 32.5];
const OTHER: [f32; 3] = [34.5, 7., 32.5];
const UUID: [u8; 16] = [7; 16];

fn world() -> VoxelWorld {
    let mut w = VoxelWorld::fixture(12345);
    w.npcs.clear();
    w.spawn_sites = vec![HOME, OTHER];
    w.mode = GameMode::Survival;
    w
}

fn join(w: &mut VoxelWorld, id: u32, uuid: [u8; 16]) -> Result<()> {
    let (tx, _rx) = mpsc::channel(32);
    w.register_profile(id, uuid, format!("player-{id}"), tx)?;
    Ok(())
}

fn park(w: &mut VoxelWorld, position: [f32; 3]) -> VehicleId {
    let actors: Vec<_> = w
        .players
        .values()
        .filter(|p| p.character.hp > 0)
        .map(|p| p.character.body.position)
        .collect();
    w.frontier
        .fleet
        .create(VehiclePose::new(position, 0.).unwrap(), &w.terrain, &actors)
        .unwrap()
}

fn install(w: &mut VoxelWorld, id: VehicleId) {
    for slot in VehicleSlot::ALL {
        let fleet = &mut w.frontier.fleet;
        let v = fleet.get(id).unwrap();
        let mut assembly = v.assembly;
        assembly
            .install(v.service_context(), slot, slot.part())
            .unwrap();
        fleet
            .replace(id, v.revision, Change::Service(assembly), &w.terrain, &[])
            .unwrap();
    }
}

#[test]
fn disconnect_park_reject_all_then_clear_one_spawn_without_losing_owner() {
    let mut w = world();
    join(&mut w, 1, UUID).unwrap();
    assert_eq!(w.players[&1].character.body.position, HOME);
    let original = w.players[&1].character.inventory.clone();
    w.players.get_mut(&1).unwrap().character.body.velocity = [1., 0., 0.];
    w.unregister_player(1);
    let away = park(&mut w, OTHER);
    w.spawn_sites = vec![OTHER];
    join(&mut w, 2, UUID).unwrap();
    assert_eq!(w.players[&2].character.body.position, HOME);
    assert_eq!(w.players[&2].character.body.velocity, [1., 0., 0.]);
    w.unregister_player(2);
    w.spawn_sites = vec![HOME, OTHER];
    park(&mut w, HOME);
    let saved = w.saved_players[&UUID].clone();
    let before = w.frontier_snapshot().unwrap();
    assert!(join(&mut w, 3, UUID).is_err());
    assert!(join(&mut w, 4, [8; 16]).is_err());
    assert!(w.players.is_empty());
    assert_eq!(w.saved_players[&UUID], saved);
    assert_eq!(w.frontier_snapshot().unwrap(), before);
    w.frontier.fleet.recover(away, 1).unwrap();
    join(&mut w, 5, UUID).unwrap();
    let p = &w.players[&5];
    assert_eq!(p.character.body.position, OTHER);
    assert_eq!(p.character.body.velocity, [0.; 3]);
    assert_eq!(p.character.inventory, original);
    assert_eq!(p.character.life.generation, 1);
    assert!(join(&mut w, 6, [8; 16]).is_err());
    w.unregister_player(5);
    let npc = w.npcs.spawn((Npc::zombie(1 << 31, [9; 16], OTHER),));
    assert!(join(&mut w, 7, UUID).is_err());
    w.npcs.despawn(npc);
    w.terrain.set([34, 7, 32], CHEST);
    assert!(join(&mut w, 8, UUID).is_err());
    w.terrain.set([34, 7, 32], AIR);
    join(&mut w, 9, [8; 16]).unwrap();
    assert_eq!(w.players[&9].character.body.position, OTHER);
}

#[test]
fn sandbox_login_cannot_claim_a_cargo_tool_uuid() {
    let mut w = world();
    w.mode = GameMode::Sandbox;
    let id = park(&mut w, HOME);
    install(&mut w, id);
    let item = InventoryEntry {
        item_id: "exa:craft/stone_knife".into(),
        quantity: 1,
        instance: Some(ItemInstance {
            uuid: UUID,
            durability: 17,
        }),
    };
    let fleet = &mut w.frontier.fleet;
    let revision = fleet.get(id).unwrap().revision;
    fleet
        .replace(
            id,
            revision,
            Change::Deposit { slot: 8, item },
            &w.terrain,
            &[],
        )
        .unwrap();
    let before = w.frontier_snapshot().unwrap();
    assert!(join(&mut w, 1, UUID).is_err());
    assert!(w.players.is_empty());
    assert_eq!(w.frontier_snapshot().unwrap(), before);
    join(&mut w, 2, [8; 16]).unwrap();
    assert_eq!(w.players[&2].character.body.position, OTHER);
}

#[test]
fn only_an_occupied_seat_blocks_the_gap_above_the_frame() {
    let mut w = world();
    let id = park(&mut w, HOME);
    install(&mut w, id);
    let above = [HOME[0], HOME[1] + 1.5, HOME[2]];
    assert!(!w.frontier_occupied(above));
    let fleet = &mut w.frontier.fleet;
    let revision = fleet.get(id).unwrap().revision;
    fleet
        .replace(id, revision, Change::Board(10), &w.terrain, &[])
        .unwrap();
    assert!(w.frontier_occupied(above));
    join(&mut w, 1, UUID).unwrap();
    w.players.get_mut(&1).unwrap().character.body.position = above;
    w.unregister_player(1);
    join(&mut w, 2, UUID).unwrap();
    assert_eq!(w.players[&2].character.body.position, OTHER);
    w.frontier
        .fleet
        .replace(id, revision + 1, Change::Leave(10), &w.terrain, &[])
        .unwrap();
    assert!(!w.frontier_occupied(above));
}

#[test]
fn resident_blocks_return_and_fresh_spawn_even_when_the_column_sleeps() {
    let mut w = world();
    join(&mut w, 1, UUID).unwrap();
    let mut staged = Grid::unknown();
    for y in (0..WORLD_HEIGHT).step_by(16) {
        assert!(staged.apply_chunk([-32, y, -32], &[AIR; 4096]));
    }
    for x in -32..-16 {
        for z in -32..-16 {
            staged.set([x, 31, z], PLANK);
            staged.set([x, 36, z], BASALT);
        }
    }
    let position = [-24, 32, -24];
    staged.set(
        position,
        FurnitureKind::Toolbox.block(FurnitureFacing::PosZ),
    );
    w.unregister_player(1);
    let plan = FirstExploration {
        mode: w.mode,
        seed: w.world_seed,
        column: [-2, -2],
        known: &w.terrain,
        staged: &staged,
        generated: &[ContainerSnapshot {
            position,
            revision: 0,
            items: vec![],
        }],
        spawn: Some(HOME),
        zombie: None,
    };
    let site = plan.candidates()[0];
    let feet = site.position();
    w.saved_players.get_mut(&UUID).unwrap().pos = feet.map(f64::from);
    w.frontier
        .roster
        .as_mut()
        .unwrap()
        .create(
            &plan,
            site.identity(),
            w.clock,
            External {
                other_entities: 0,
                taken: &|_, _| false,
                occupied: &|_| false,
            },
        )
        .unwrap();
    w.terrain.blocks.extend(staged.blocks);
    // Expose the standing cell to the sky so ordinary spawn selection accepts it.
    let [x, _, z] = feet.map(|v| v.floor() as i32);
    w.terrain.set([x, 36, z], AIR);
    assert_eq!(terrain::standing_position(&w.terrain, x, z), Some(feet));
    w.spawn_sites = vec![feet, HOME, OTHER];
    join(&mut w, 2, UUID).unwrap();
    assert_eq!(w.players[&2].character.body.position, HOME);
    join(&mut w, 3, [8; 16]).unwrap();
    assert_eq!(w.players[&3].character.body.position, OTHER);
}

#[test]
fn retired_profile_can_rejoin_but_needs_a_clear_site_for_succession() {
    let mut w = world();
    join(&mut w, 1, UUID).unwrap();
    w.players
        .get_mut(&1)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    w.end_life(1);
    w.unregister_player(1);
    park(&mut w, HOME);
    let spare = park(&mut w, OTHER);
    join(&mut w, 2, UUID).unwrap();
    w.new_character(2, 1);
    assert!(w.awaiting_successor(2));
    assert!(w.players[&2].character.inventory.is_empty());
    w.frontier.fleet.recover(spare, 1).unwrap();
    w.new_character(2, 1);
    assert_eq!(w.players[&2].character.life.generation, 2);
    assert_eq!(w.players[&2].character.body.position, OTHER);
}

#[test]
fn restored_inventory_index_protects_offline_bag_remains_container_and_ground() {
    let mut w = world();
    join(&mut w, 1, UUID).unwrap();
    let bag = w.players[&1].character.inventory.slots[0].clone().unwrap();
    w.unregister_player(1);
    join(&mut w, 2, [8; 16]).unwrap();
    let remains = w.players[&2].character.inventory.slots[0].clone().unwrap();
    w.players
        .get_mut(&2)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    w.end_life(2);
    w.unregister_player(2);
    let copy = |n| {
        let mut item = bag.clone();
        item.instance.as_mut().unwrap().uuid = [n; 16];
        item
    };
    let chest = copy(4);
    let ground = copy(5);
    let encoded = |item: &InventoryEntry| crate::items::archive_key(&item.item_id, item.instance);
    w.ground.items_for_test_mut()[0].item_id = encoded(&ground);
    w.containers
        .values_mut()
        .next()
        .unwrap()
        .items
        .push(InventoryEntry {
            item_id: encoded(&chest),
            quantity: 1,
            instance: None,
        });
    w.restore_item_ids(28).unwrap();
    let id = park(&mut w, HOME);
    install(&mut w, id);
    let mut data = w.frontier_snapshot().unwrap();
    let expected = Checkpoint {
        generation: "77c0de01-1234-4abc-abcd-111111111111",
        seed: w.world_seed,
        clock: w.clock,
        world_tick: w.tick,
        mode: w.mode,
        counts: data.counts().unwrap(),
    };
    let entities = w.captured_entities().unwrap();
    let facts = WorldFacts {
        terrain: &w.terrain,
        lives: &w.survival.lives,
        entities: &entities,
        instances: &mut w.restored_instances,
    };
    facts
        .audit(expected, &data, w.saved_players.values(), &[])
        .unwrap();
    for item in [bag, remains, chest, ground] {
        data.fleet.vehicles[0].cargo[8] = Some(item);
        assert!(facts
            .audit(expected, &data, w.saved_players.values(), &[])
            .unwrap_err()
            .to_string()
            .contains("DuplicateTool"));
    }
}
