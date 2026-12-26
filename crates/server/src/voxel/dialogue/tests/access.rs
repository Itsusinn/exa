use super::*;
use exa_model::vehicle::VehicleSlot;
use exa_protocol::vehicle::{VehicleAction, VehicleRequest};
use exa_simulation::vehicle::VehiclePose;
use fleet::{Change, VehicleId};
use survivors::patrol::LOCAL_LIMIT;

#[test]
fn greeting_does_not_authorize_and_refresh_uses_confirmed_gaze() {
    let (mut w, target, _peer) = room(None);
    supply(&mut w, 1, Faction::ValleyAid);
    w.step_residents();
    assert!(roster(&w).greeting(target, w.tick));
    let view = Action::View { id: target };
    let aimed = request(&w, 1, view);
    w.players.get_mut(&1).unwrap().character.yaw = 0.;
    run(&mut w, aimed, true);
    assert!(w.community_panel(1).is_none());
    face(&mut w, 1, NEAR, target);
    assert!(w.community_panel(1).is_none());
    let first = open(&mut w, 1, target);
    let mut wrong = request(&w, 1, trade(first, Trade::Basic, 0));
    wrong.pitch = 1.2;
    run(&mut w, wrong, false);
    assert!(w.community_panel(1).is_none());
    let second = open(&mut w, 1, target);
    assert_ne!(first.key.token, second.key.token);
    w.players.get_mut(&1).unwrap().character.pitch = 1.2;
    assert!(w.community_panel(1).is_none());
    face(&mut w, 1, NEAR, target);
    send(&mut w, 1, trade(second, Trade::Basic, 0), false);
    assert!(w.community_panel(1).is_none());
}

#[test]
fn clear_aim_and_greeting_cannot_override_lost_support_or_occupied_feet() {
    let (mut w, target, _peer) = room(None);
    w.step_residents();
    let first = open(&mut w, 1, target);
    let [x, y, z] = facts(&w, target).start;
    let floor = [x, y - 1, z];
    w.terrain.set(floor, AIR);
    assert!(roster(&w).greeting(target, w.tick));
    send(&mut w, 1, accept(first), false);
    assert_eq!(
        w.community_receipt(1).unwrap().message,
        "当前无法与该居民互动"
    );
    w.terrain.set(floor, PLANK);
    assert!(w.community_panel(1).is_none());
    let second = open(&mut w, 1, target);
    assert_ne!(second.key.token, first.key.token);
    assert_eq!(second.phase, first.phase);

    // The actor overlaps the resident's side but misses both sight lines.
    let blocker = w.spawn_test_npc(5, [MEDIC[0], MEDIC[1], MEDIC[2] + 0.5]);
    let data = w.resident_local(target).unwrap();
    let local = data.local(&w.terrain);
    let sight = Sight::new(
        local.grid,
        MEDIC,
        local.players,
        local.others,
        local.vehicles,
    )
    .unwrap();
    assert!(sight
        .target_distance(1, w.players[&1].character.yaw, 0.)
        .is_some());
    assert!(w.community_panel(1).is_none());
    send(&mut w, 1, Action::View { id: target }, false);
    w.npcs.despawn(blocker);
    assert!(w.community_panel(1).is_none());
    let fresh = open(&mut w, 1, target);
    send(&mut w, 1, accept(fresh), true);
}

#[test]
fn disconnected_visitor_loses_access_but_still_blocks_until_removed() {
    let (mut w, target, _peer) = room(None);
    let first = open(&mut w, 1, target);
    let other = login(&mut w, 2);
    face(&mut w, 2, [-16., 15., -8.5], target);
    let closer = open(&mut w, 2, target);
    let req = request(&w, 2, accept(closer));
    drop(other);
    assert!(w.community_panel(2).is_none());
    w.community_command(2, req);
    assert!(w.community_receipt(2).is_none());
    send(&mut w, 1, accept(first), false);
    w.unregister_player(2);
    assert!(w.community_panel(1).is_none());
    let fresh = open(&mut w, 1, target);
    assert_eq!(fresh.phase, first.phase);
    assert_ne!(fresh.key.token, first.key.token);
}

#[test]
fn published_remote_and_unknown_ids_do_not_query_local_buckets_or_generate_terrain() {
    let remote = record(Faction::RoadCrew, [21.5, 15., -8.5]);
    let (mut w, target, _peer) = room(Some(remote));
    let first = open(&mut w, 1, target);
    w.spawn_test_npc(5, [22.5, 15., -8.5]);
    let before = w.npcs.visits();
    let blocks = w.terrain.blocks.len();
    for id in [remote.patrol.identity.network_id, 0x82ff_ffff] {
        send(&mut w, 1, Action::View { id }, false);
    }
    assert_eq!(w.npcs.visits(), before);
    assert_eq!(w.terrain.blocks.len(), blocks);
    assert_eq!(roster(&w).len(), 2);
    assert_eq!(panel(&mut w, 1), first);
}

#[test]
fn live_range_wall_zombie_and_local_overflow_revoke_without_reopening() {
    let (mut w, target, _peer) = room(None);
    supply(&mut w, 1, Faction::ValleyAid);
    let first = open(&mut w, 1, target);
    face(&mut w, 1, [-14.49, 15., -8.5], target);
    send(&mut w, 1, accept(first), false);
    face(&mut w, 1, NEAR, target);
    assert!(w.community_panel(1).is_none());
    let second = open(&mut w, 1, target);
    w.terrain.set([-17, 16, -9], STONE);
    send(&mut w, 1, trade(second, Trade::Basic, 0), false);
    w.terrain.set([-17, 16, -9], AIR);
    assert!(w.community_panel(1).is_none());
    let third = open(&mut w, 1, target);
    assert_eq!(third.stock, first.stock);
    send(&mut w, 1, accept(third), true);
    let mine = panel(&mut w, 1);
    let h = w.spawn_test_npc(5, [-16., 15., -8.5]);
    send(&mut w, 1, deliver(mine, 0), false);
    w.npcs.despawn(h);
    assert!(w.community_panel(1).is_none());
    let restored = open(&mut w, 1, target);
    assert_eq!(mine.phase, restored.phase);
    for i in 0..=LOCAL_LIMIT {
        w.spawn_test_npc(100 + i as u32, [-19., 15., -8.5]);
    }
    assert!(w.resident_local(target).is_none());
    assert!(w.community_panel(1).is_none());
    send(&mut w, 1, Action::View { id: target }, false);
    w.npcs.clear();
    assert!(w.community_panel(1).is_none());
}

#[test]
fn nearer_resident_blocks_farther_one_even_with_both_in_range() {
    let other = record(Faction::RoadCrew, [-17.5, 15., -7.5]);
    let (mut w, target, _peer) = room(Some(other));
    face(&mut w, 1, [-17.5, 15., -6.], target);
    let near = other.patrol.identity.network_id;
    let visible = open(&mut w, 1, near);
    send(&mut w, 1, Action::View { id: target }, false);
    assert_eq!(panel(&mut w, 1), visible);
}

fn frame(w: &mut VoxelWorld) -> VehicleId {
    let pose = VehiclePose::new([-16.2, 15., -8.5], 0.).unwrap();
    w.frontier
        .fleet
        .create(pose, &w.terrain, &[MEDIC, NEAR])
        .unwrap()
}

fn board(w: &mut VoxelWorld, car: VehicleId, driver: u32) {
    for slot in VehicleSlot::ALL {
        let v = w.frontier.fleet.get(car).unwrap();
        let mut assembly = v.assembly;
        assembly
            .install(v.service_context(), slot, slot.part())
            .unwrap();
        w.frontier
            .fleet
            .replace(car, v.revision, Change::Service(assembly), &w.terrain, &[])
            .unwrap();
    }
    let revision = w.frontier.fleet.get(car).unwrap().revision;
    w.frontier
        .fleet
        .replace(car, revision, Change::Board(driver), &w.terrain, &[])
        .unwrap();
}

#[test]
fn lowered_ray_hits_chassis_and_level_ray_hits_only_an_occupied_seat() {
    let (mut w, target, _peer) = room(None);
    w.players.get_mut(&1).unwrap().character.pitch = -0.5;
    open(&mut w, 1, target);
    let car = frame(&mut w);
    assert!(w.community_panel(1).is_none());
    send(&mut w, 1, Action::View { id: target }, false);
    face(&mut w, 1, NEAR, target);
    open(&mut w, 1, target);
    let _other = login(&mut w, 2);
    board(&mut w, car, 2);
    assert!(w.community_panel(1).is_none());
    send(&mut w, 1, Action::View { id: target }, false);
}

#[test]
fn driver_and_each_busy_state_block_a_previously_issued_quote() {
    for state in ["driving", "container", "rest", "dressing", "craft"] {
        let (mut w, target, _peer) = room(None);
        supply(&mut w, 1, Faction::ValleyAid);
        let view = open(&mut w, 1, target);
        let p = w.players.get_mut(&1).unwrap();
        let revision = p.character.inventory.revision;
        match state {
            "driving" => {
                // Keep the walking body aimed and an occupied car away from
                // the ray so only the authoritative driver binding denies it.
                let pose = VehiclePose::new([-10., 15., -8.5], 0.).unwrap();
                let car = w
                    .frontier
                    .fleet
                    .create(pose, &w.terrain, &[MEDIC, NEAR])
                    .unwrap();
                board(&mut w, car, 1);
            }
            "container" => p.actions.open_container = Some([-14, 15, -9]),
            "rest" => {
                p.start_rest(1).unwrap();
            }
            "dressing" => {
                p.character.inventory.slots[12] = Some(stack(Good::Bandage, 1));
                p.hurt(injury::Damage::Enemy(GameMode::Survival));
                p.start_dressing(1, revision, BodyPart::LeftLeg, 12, Good::Bandage.item_id())
                    .unwrap();
            }
            "craft" => {
                p.character.inventory.slots[12] = Some(InventoryEntry {
                    item_id: "exa:wood".into(),
                    quantity: 1,
                    instance: None,
                });
                w.craft_request(
                    1,
                    CraftRequest {
                        player_id: 1,
                        generation: 1,
                        request_id: 1,
                        revision,
                        action: CraftAction::Start {
                            recipe_id: "exa:plank_from_oak_log".into(),
                            target_slot: None,
                        },
                    },
                );
                assert!(w.craft_view(1).unwrap().active.is_some());
            }
            _ => unreachable!(),
        }
        send(&mut w, 1, trade(view, Trade::Basic, revision), false);
        assert!(w.community_panel(1).is_none());
        send(&mut w, 1, Action::View { id: target }, false);
    }
}

#[test]
fn only_successful_target_selection_switches_panels_and_neither_watermark_resets() {
    let (mut w, target, _peer) = room(None);
    let car = frame(&mut w);
    let first = open(&mut w, 1, target);
    let inspect = VehicleRequest {
        player_id: 1,
        generation: 1,
        request_id: 1,
        yaw: w.players[&1].character.yaw,
        pitch: -0.8,
        action: VehicleAction::Inspect { id: car.get() },
    };
    w.vehicle_command(
        1,
        VehicleRequest {
            pitch: 1.,
            ..inspect
        },
    );
    assert!(!w.vehicle_result(1).unwrap().success);
    w.vehicle_command(1, inspect);
    assert_eq!(panel(&mut w, 1), first);
    let select = VehicleRequest {
        request_id: 2,
        ..inspect
    };
    w.vehicle_command(1, select);
    assert!(w.vehicle_result(1).unwrap().success);
    assert!(w.community_panel(1).is_none());
    w.players.get_mut(&1).unwrap().character.pitch = select.pitch;
    let cargo = w.vehicle_cargo(1).unwrap();
    let replay = Request {
        request_id: 1,
        pitch: 0.,
        ..request(&w, 1, Action::View { id: target })
    };
    w.community_command(1, replay);
    assert_eq!(w.community_receipt(1).unwrap().request_id, 1);
    send(&mut w, 1, Action::View { id: target }, false);
    assert_eq!(w.vehicle_cargo(1), Some(cargo));
    run(
        &mut w,
        Request {
            request_id: 3,
            ..replay
        },
        true,
    );
    assert!(w.vehicle_cargo(1).is_none());
    face(&mut w, 1, NEAR, target);
    let current = panel(&mut w, 1);
    w.vehicle_command(1, select);
    assert_eq!(panel(&mut w, 1), current);
    w.vehicle_command(
        1,
        VehicleRequest {
            request_id: 3,
            action: VehicleAction::Close,
            ..inspect
        },
    );
    assert!(w.vehicle_result(1).unwrap().success);
    assert_eq!(panel(&mut w, 1), current);
}
