use crate::voxel::*;
use exa_model::vehicle::VehicleSlot;
use exa_simulation::vehicle::VehiclePose;
use fleet::{Change, VehicleId};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

mod access;
mod industry;
mod residents;

const FEET: [f32; 3] = [-0.5, 15., 0.];
const BLOCKED: &str = "目标太远或被遮挡。";

fn world(mode: GameMode) -> (VoxelWorld, mpsc::Receiver<ServerMessage>) {
    let mut map = Grid::unknown();
    for x in [-16, 0, 16, 32] {
        for z in [-16, 0, 16, 32] {
            for y in (0..WORLD_HEIGHT).step_by(CHUNK_EDGE as usize) {
                assert!(map.apply_chunk([x, y, z], &[AIR; 4096]));
            }
            for i in x..x + 16 {
                for k in z..z + 16 {
                    map.set([i, 14, k], GRAVEL);
                }
            }
        }
    }
    let mut w = VoxelWorld::with_map(12345, map).unwrap();
    w.mode = mode;
    w.npcs.clear();
    w.ground.items_for_test_mut().clear();
    let (tx, rx) = mpsc::channel(256);
    w.register_profile(1, [7; 16], "Viewer".into(), tx).unwrap();
    w.players.get_mut(&1).unwrap().character.body.position = FEET;
    (w, rx)
}

fn park(w: &mut VoxelWorld, position: [f32; 3], yaw: f32) -> VehicleId {
    let pose = VehiclePose::new(position, yaw).unwrap();
    let actors: Vec<_> = w
        .players
        .values()
        .map(|p| p.character.body.position)
        .collect();
    w.frontier.fleet.create(pose, &w.terrain, &actors).unwrap()
}

fn change(w: &mut VoxelWorld, id: VehicleId, change: Change) {
    let fleet = &mut w.frontier.fleet;
    let revision = fleet.get(id).unwrap().revision;
    fleet
        .replace(id, revision, change, &w.terrain, &[])
        .unwrap();
}

fn install(w: &mut VoxelWorld, id: VehicleId) {
    for slot in VehicleSlot::ALL {
        let v = w.frontier.fleet.get(id).unwrap();
        let mut assembly = v.assembly;
        assembly
            .install(v.service_context(), slot, slot.part())
            .unwrap();
        change(w, id, Change::Service(assembly));
    }
}

// Feedback and request IDs can change on rejection. No owner, cost,
// cooldown, stock, terrain dirty flag or outgoing packet should change.
fn unchanged(w: &mut VoxelWorld, action: impl FnOnce(&mut VoxelWorld)) {
    let p = &w.players[&1];
    let bag = p.character.inventory.clone();
    let chest = w.containers.clone();
    let retired = w.retired_chests.clone();
    let patches = w.survival.patches.clone();
    let dirty = w.dirty_chunks.clone();
    let state = |w: &VoxelWorld| {
        let p = &w.players[&1];
        (
            p.character.needs,
            p.character.recovery.fatigue(),
            p.actions.open_container,
            p.actions.edit_after,
            p.pending_sounds(),
            p.connection.tx.capacity(),
            w.survival_dirty,
        )
    };
    let before = state(w);
    action(w);
    assert_eq!(state(w), before);
    assert_eq!(w.players[&1].character.inventory, bag);
    assert_eq!(w.containers, chest);
    assert_eq!(w.retired_chests, retired);
    assert_eq!(w.survival.patches, patches);
    assert_eq!(w.dirty_chunks, dirty);
}

fn edit(w: &VoxelWorld, target: [i32; 3], place: bool, yaw: f32, pitch: f32) -> BlockEdit {
    let bag = &w.players[&1].character.inventory;
    BlockEdit {
        target,
        expected: w.terrain.get(target),
        yaw,
        pitch,
        place,
        slot: bag.selected,
        inventory_revision: bag.revision,
    }
}

#[test]
fn diagonal_frame_across_negative_seam_blocks_both_edits_only_in_front() {
    let (mut w, _rx) = world(GameMode::Sandbox);
    let item = w.registry.block_item_id(STONE).unwrap();
    w.players.get_mut(&1).unwrap().character.inventory.slots[0] = Some(InventoryEntry {
        item_id: item.into(),
        quantity: 2,
        instance: None,
    });
    let support = [-1, 15, -5];
    let placed = [-1, 15, -4];
    w.terrain.set(support, STONE);
    // The ray stays in x=-1, the centre is in x=0. The rotated body
    // reaches across x=0 but ends before the placement cell.
    let park_across = |w: &mut VoxelWorld| park(w, [0.25, 15., -1.7], FRAC_PI_4);
    for place in [true, false] {
        let id = park_across(&mut w);
        let target = if place { support } else { placed };
        let command = edit(&w, target, place, 0., -0.24);
        let before = w.terrain.get(placed);
        let mut stale = command.clone();
        stale.inventory_revision += 1;
        unchanged(&mut w, |w| w.edit_block(1, stale));
        assert!(
            w.players[&1].actions.container_error == "物品栏已变化，请重试。",
            "Wrong inventory revision error"
        );
        unchanged(&mut w, |w| w.edit_block(1, command.clone()));
        assert!(
            w.players[&1].actions.container_error == BLOCKED,
            "Wrong obstruction response"
        );
        assert_eq!(w.terrain.get(placed), before);
        assert_eq!(w.terrain.get(support), STONE);
        w.frontier.fleet.recover(id, 1).unwrap();
        if !place {
            // A second frame touches the closed query at z=-5, behind
            // the first surface. Its centre lies outside the query.
            let rear = park(&mut w, [-0.5, 15., -6.1], 0.);
            let pose = w.frontier.fleet.get(rear).unwrap().state.pose;
            assert_eq!(pose.bounds().max[2], -5.);
        }
        w.edit_block(1, command.clone());
        assert!(w.players[&1].actions.container_error.is_empty());
        assert_eq!(w.terrain.get(placed), if place { STONE } else { AIR });
        assert_eq!(w.terrain.get(support), STONE);
        let p = &w.players[&1];
        assert_eq!(
            p.character.inventory.revision,
            command.inventory_revision + 1
        );
        assert_eq!(
            p.character.inventory.slots[0].as_ref().unwrap().quantity,
            if place { 1 } else { 2 }
        );
        assert_eq!(p.actions.edit_after, w.tick + 6);
        unchanged(&mut w, |w| w.edit_block(1, command));
        assert!(
            w.players[&1].actions.container_error == "操作过快，请稍后重试。",
            "Wrong action cooldown error"
        );
        w.tick += 6;
    }
}

fn gather(w: &VoxelWorld, request_id: u64, target: [i32; 3], yaw: f32) -> NeedsRequest {
    NeedsRequest {
        player_id: 1,
        generation: 1,
        request_id,
        revision: w.players[&1].character.inventory.revision,
        action: NeedsAction::Gather {
            target,
            expected: w.terrain.get(target),
            yaw,
            pitch: 0.,
        },
    }
}

#[test]
fn only_the_occupied_seat_blocks_drinking_and_foraging_at_three_metres() {
    let (mut w, _rx) = world(GameMode::Survival);
    for _ in 0..24 {
        w.players.get_mut(&1).unwrap().character.needs.tick(false);
    }
    assert!(w.needs_view(&w.players[&1]).water < 10_000);
    let id = park(&mut w, [-0.5, 15., -1.5], FRAC_PI_2);
    install(&mut w, id);
    let target = [-1, 16, -4];
    for (block, ticket) in [(WATER, 1), (LEAVES, 4)] {
        w.terrain.set(target, block);
        let request = gather(&w, ticket, target, 0.);
        change(&mut w, id, Change::Board(10));
        unchanged(&mut w, |w| w.needs_request(1, request.clone()));
        let denied = &w.players[&1].actions.needs_reply;
        assert_eq!(denied.0, ticket);
        assert!(
            denied.1 == "目标已变化、被遮挡或过远。",
            "Wrong obstructed target error"
        );
        assert_eq!(w.terrain.get(target), block);
        change(&mut w, id, Change::Leave(10));
        unchanged(&mut w, |w| w.needs_request(1, request.clone()));
        assert_eq!(w.players[&1].actions.needs_reply.0, ticket);
        w.players.get_mut(&1).unwrap().character.body.position[2] = 0.001;
        let far = gather(&w, ticket + 1, target, 0.);
        unchanged(&mut w, |w| w.needs_request(1, far));
        assert!(
            w.players[&1].actions.needs_reply.1 == "目标已变化、被遮挡或过远。",
            "Missing target change feedback"
        );
        w.players.get_mut(&1).unwrap().character.body.position = FEET;
        let retry = gather(&w, ticket + 2, target, 0.);
        w.needs_request(1, retry.clone());
        let p = &w.players[&1];
        assert_eq!(p.actions.needs_reply.0, ticket + 2);
        assert_eq!(w.needs_view(p).water, 10_000);
        if block == WATER {
            assert!(
                p.actions.needs_reply.1 == "已从水面饮水。",
                "Missing surface drink confirmation"
            );
            assert_eq!(p.character.inventory.revision, 0);
            assert!(w.survival.patches.is_empty());
        } else {
            assert!(
                p.actions.needs_reply.1 == "采得一份野果。",
                "Missing berry harvest confirmation"
            );
            assert_eq!(p.character.inventory.revision, 1);
            let fruit = p.character.inventory.slots[3].as_ref().unwrap();
            assert_eq!((fruit.item_id.as_str(), fruit.quantity), (BERRIES, 1));
            assert_eq!(w.survival.patches.get(&[-1, -1]), Some(&w.clock));
            assert!(w.needs_view(p).forage_in > 0);
        }
        let reply = p.actions.needs_reply.clone();
        unchanged(&mut w, |w| w.needs_request(1, retry));
        assert_eq!(w.players[&1].actions.needs_reply, reply);
    }
}
