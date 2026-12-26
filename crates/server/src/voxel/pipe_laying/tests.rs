use super::*;

fn device(id: u64, kind: EquipmentKind, origin: [i32; 3]) -> Equipment {
    Equipment {
        id,
        revision: 0,
        kind,
        origin,
        axis: 0,
        pipe_ends: None,
        tank_size: None,
        column_design: None,
        contents: vec![],
        internal_energy_j: 0.0,
        enabled: false,
        unit_enabled: false,
        utility: None,
        opening: 1.0,
        pump_reversed: false,
        thermal: None,
        reading: None,
    }
}
fn world() -> (VoxelWorld, mpsc::Receiver<ServerMessage>) {
    world_with_capacity(256)
}
fn world_with_capacity(capacity: usize) -> (VoxelWorld, mpsc::Receiver<ServerMessage>) {
    let mut grid = Grid::unknown();
    for x in [-16, 0, 16] {
        for z in [-16, 0, 16] {
            for y in (0..WORLD_HEIGHT).step_by(16) {
                grid.apply_chunk([x, y, z], &vec![AIR; 4096]);
            }
            for dx in 0..16 {
                for dz in 0..16 {
                    grid.set([x + dx, 80, z + dz], STONE);
                }
            }
        }
    }
    grid.equipment
        .insert(1, device(1, EquipmentKind::Pump, [-2, 81, 0]));
    grid.equipment
        .insert(2, device(2, EquipmentKind::Pump, [2, 82, 0]));
    let mut w = VoxelWorld::with_map(19, grid).unwrap();
    w.npcs.clear();
    w.ground.items_for_test_mut().clear();
    *w.industry.next_equipment_id_for_test_mut() = 3;
    let (tx, rx) = mpsc::channel(capacity);
    w.register_profile(1, [11; 16], "builder".into(), tx)
        .unwrap();
    w.industry_kit(1).unwrap();
    let pipe_slot = w.players[&1]
        .character
        .inventory
        .slots
        .iter()
        .position(|slot| slot.as_ref().is_some_and(|item| item.item_id == PIPE_ITEM))
        .unwrap();
    w.players.get_mut(&1).unwrap().character.inventory.selected = pipe_slot as u8;
    w.players.get_mut(&1).unwrap().character.body.position = [-0.5, 81.0, 2.5];
    (w, rx)
}
fn aim(w: &VoxelWorld, point: [f32; 3]) -> (f32, f32) {
    let p = w.players[&1].character.body.position;
    let d = [
        point[0] - p[0],
        point[1] - p[1] - exa_simulation::EYE_HEIGHT,
        point[2] - p[2],
    ];
    (
        d[0].atan2(-d[2]).rem_euclid(std::f32::consts::TAU),
        d[1].atan2(d[0].hypot(d[2])),
    )
}
fn begin(w: &mut VoxelWorld) -> PipeAnchor {
    let (yaw, pitch) = aim(w, [-1.1, 81.5, 0.5]);
    w.pipe_command(
        1,
        EquipmentCommand::BeginPipe {
            request_id: 1,
            yaw,
            pitch,
        },
    );
    assert_eq!(
        w.players[&1].connection.pipe_reply.as_ref().unwrap().stage,
        PipeRouteStage::Started
    );
    w.players[&1].connection.pipe_start().unwrap()
}
fn lay(w: &mut VoxelWorld, start: PipeAnchor, request_id: u64) -> EquipmentCommand {
    w.players.get_mut(&1).unwrap().character.body.position = [0.5, 82.0, 2.5];
    let (yaw, pitch) = aim(w, [2.1, 82.5, 0.5]);
    EquipmentCommand::LayPipe {
        request_id,
        start,
        end: PipeAnchor {
            id: 2,
            revision: 0,
            port: 0,
        },
        cells: vec![[-1, 81, 0], [0, 81, 0], [0, 82, 0], [1, 82, 0]],
        yaw,
        pitch,
        inventory_revision: w.players[&1].character.inventory.revision,
    }
}
fn pipe_count(w: &VoxelWorld) -> u32 {
    w.players[&1]
        .character
        .inventory
        .slots
        .iter()
        .flatten()
        .filter(|i| i.item_id == PIPE_ITEM)
        .map(|i| i.quantity)
        .sum()
}

fn receipt(rx: &mut mpsc::Receiver<ServerMessage>) -> PipeRouteReply {
    let ServerMessage::PipeRouteReply(reply) = rx.try_recv().unwrap() else {
        panic!("expected pipe receipt")
    };
    assert!(reply.valid());
    reply
}

#[test]
fn retained_port_errors_keep_authority_messages_and_precedence() {
    use exa_simulation::pipe_route::{anchor_port, AnchorError};
    let (mut w, _rx) = world();
    let start = begin(&mut w);
    let port = w.open_pipe_port(start).unwrap();
    assert_eq!(anchor_port(&w.terrain, start), Ok(port));
    w.terrain
        .equipment
        .insert(3, device(3, EquipmentKind::Pipe, [-1, 81, 0]));
    for (anchor, error, message) in [
        (start, AnchorError::Connected, "铺管端口已经连接。"),
        (
            PipeAnchor { port: 2, ..start },
            AnchorError::MissingPort,
            "铺管端口不存在。",
        ),
        (
            PipeAnchor {
                revision: 1,
                port: 2,
                ..start
            },
            AnchorError::Changed,
            "铺管端点设备已变化。",
        ),
        (
            PipeAnchor {
                id: 4,
                port: 2,
                revision: 1,
            },
            AnchorError::Unloaded,
            "铺管端点设备已移除。",
        ),
    ] {
        assert_eq!(anchor_port(&w.terrain, anchor), Err(error));
        assert_eq!(w.open_pipe_port(anchor).unwrap_err().to_string(), message);
    }
}

#[test]
fn range_limit_keeps_start_then_expiry_precedes_cached_reply() {
    let (mut w, mut rx) = world();
    let start = begin(&mut w);
    assert_eq!(receipt(&mut rx).anchor, Some(start));
    let mut feet = w.open_pipe_port(start).unwrap().position;
    feet[0] += PIPE_START_RANGE;
    w.players.get_mut(&1).unwrap().character.body.position = feet;
    w.pipe_command(1, EquipmentCommand::CancelPipe { request_id: 0 });
    assert!(rx.is_empty());
    assert_eq!(w.players[&1].connection.pipe_start(), Some(start));

    w.players.get_mut(&1).unwrap().character.body.position[0] += 0.01;
    w.pipe_command(1, EquipmentCommand::CancelPipe { request_id: 1 });
    let expired = receipt(&mut rx);
    assert_eq!(expired.request_id, 1);
    assert_eq!(expired.stage, PipeRouteStage::Cancelled);
    assert_eq!(expired.message, "铺管起点已失效或距离过远。");
    assert_eq!(receipt(&mut rx), expired);
    assert!(rx.is_empty());
    let p = &w.players[&1];
    assert_eq!(p.connection.pipe_reply.as_ref(), Some(&expired));
    assert_eq!(p.actions.container_error, "无效铺管请求编号。");
}

#[test]
fn connecting_a_shared_start_expires_the_peer_before_the_next_request() {
    let (mut w, mut rx) = world();
    let start = begin(&mut w);
    assert_eq!(receipt(&mut rx).anchor, Some(start));
    let (tx, mut peer) = mpsc::channel(4);
    w.register_at(2, tx, w.players[&1].character.body.position)
        .unwrap();
    let bag = &mut w.players.get_mut(&2).unwrap().character.inventory;
    bag.slots[0] = Some(InventoryEntry {
        item_id: PIPE_ITEM.into(),
        quantity: 4,
        instance: None,
    });
    let (yaw, pitch) = aim(&w, [-1.1, 81.5, 0.5]);
    w.equipment_command(
        2,
        EquipmentCommand::BeginPipe {
            request_id: 7,
            yaw,
            pitch,
        },
    );
    assert_eq!(receipt(&mut peer).anchor, Some(start));

    let command = lay(&mut w, start, 2);
    w.equipment_command(1, command);
    let success = receipt(&mut rx);
    assert_eq!(success.stage, PipeRouteStage::Laid);
    assert!(peer.is_empty());
    assert_eq!(w.players[&2].connection.pipe_start(), Some(start));

    w.equipment_command(2, EquipmentCommand::CancelPipe { request_id: 8 });
    let expired = receipt(&mut peer);
    assert_eq!(expired.request_id, 7);
    assert_eq!(expired.stage, PipeRouteStage::Cancelled);
    assert_eq!(expired.message, "铺管起点已失效或距离过远。");
    let cancelled = receipt(&mut peer);
    assert_eq!(cancelled.request_id, 8);
    assert_eq!(cancelled.stage, PipeRouteStage::Cancelled);
    assert!(cancelled.message.is_empty());
    assert_eq!(
        w.players[&2].connection.pipe_reply.as_ref(),
        Some(&cancelled)
    );
    assert_eq!(w.players[&1].connection.pipe_reply.as_ref(), Some(&success));
    assert!(peer.is_empty() && rx.is_empty());
}

#[test]
fn endpoint_cooldown_and_inventory_errors_precede_blocked_route() {
    let (mut w, mut rx) = world();
    let start = begin(&mut w);
    assert_eq!(receipt(&mut rx).anchor, Some(start));
    w.players.get_mut(&1).unwrap().actions.edit_after = 1;
    w.terrain.set([0, 82, 0], STONE);
    let count = pipe_count(&w);
    for (id, expected) in [
        (2, "铺管起点与服务端记录不符。"),
        (3, "铺管端点设备已变化。"),
        (4, "铺管端口不存在。"),
        (5, "操作过快，请稍后重试。"),
        (6, "物品栏已变化，请重试。"),
        (
            7,
            "pipe route is blocked, unknown, or crosses a rack vertically",
        ),
    ] {
        let mut command = lay(&mut w, start, id);
        let EquipmentCommand::LayPipe {
            start: proposed,
            end,
            inventory_revision,
            ..
        } = &mut command
        else {
            unreachable!()
        };
        if id == 2 {
            proposed.revision += 1;
        }
        if id <= 3 {
            end.revision += 1;
        }
        if id <= 4 {
            end.port = u8::MAX;
        }
        if id >= 6 {
            w.tick = 1;
        }
        if id < 7 {
            *inventory_revision += 1;
        }
        w.pipe_command(1, command);
        let reply = receipt(&mut rx);
        assert_eq!(reply.stage, PipeRouteStage::Rejected);
        assert_eq!(reply.message, expected);
        assert_eq!(reply.anchor, Some(start));
        assert_eq!(w.players[&1].actions.edit_after, 1);
        assert_eq!(w.players[&1].pending_sounds(), 0);
        assert_eq!(pipe_count(&w), count);
        assert_eq!(w.industry.next_equipment_id(), 3);
    }
}

#[test]
fn final_id_conflict_precedes_shortage_and_survives_repair_until_fresh_request() {
    let (mut w, mut rx) = world();
    let start = begin(&mut w);
    assert_eq!(receipt(&mut rx).anchor, Some(start));
    let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
    let slot = usize::from(bag.selected);
    bag.slots[slot].as_mut().unwrap().quantity = 3;
    let revision = bag.revision;
    // This device is clear of the route but owns the final proposed ID.
    w.terrain
        .equipment
        .insert(6, device(6, EquipmentKind::Pump, [9, 81, 0]));
    let command = lay(&mut w, start, 2);
    w.pipe_command(1, command);
    let denied = receipt(&mut rx);
    assert_eq!(denied.stage, PipeRouteStage::Rejected);
    assert_eq!(denied.anchor, Some(start));
    assert_eq!(denied.message, "管段位置或接头无效。");
    assert_eq!(w.terrain.equipment.remove(&6).unwrap().origin, [9, 81, 0]);
    assert_eq!(pipe_count(&w), 3);
    let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
    bag.slots[slot].as_mut().unwrap().quantity = 4;
    bag.revision += 1;
    let retry = lay(&mut w, start, 2);
    w.pipe_command(1, retry);
    assert_eq!(receipt(&mut rx), denied);
    assert_eq!(w.terrain.equipment.len(), 2);
    assert_eq!(w.industry.next_equipment_id(), 3);
    assert_eq!(w.industry.revision(), 0);
    assert_eq!(pipe_count(&w), 4);
    let p = &w.players[&1];
    assert_eq!(p.character.inventory.revision, revision + 1);
    assert_eq!(p.actions.edit_after, 0);
    assert_eq!(p.pending_sounds(), 0);
    let fresh = lay(&mut w, start, 3);
    w.pipe_command(1, fresh);
    assert_eq!(receipt(&mut rx).stage, PipeRouteStage::Laid);
    assert_eq!(pipe_count(&w), 0);
    assert_eq!(w.industry.next_equipment_id(), 7);
    assert_eq!(w.players[&1].pending_sounds(), 1);
}

#[test]
fn failed_lay_or_cached_receipt_disconnects_builder_without_repeating_the_debit() {
    for replay in [false, true] {
        for closed in [false, true] {
            let (mut w, mut rx) = world_with_capacity(if replay { 2 } else { 1 });
            let mut stop = w.watch_disconnect(1);
            let start = begin(&mut w);
            let command = lay(&mut w, start, 2);
            let before = pipe_count(&w);
            let (tx, mut observer) = mpsc::channel(4);
            w.register_at(2, tx, [6.5, 81., 2.5]).unwrap();
            w.input(2, 1, PlayerInput::default()).unwrap();
            if replay {
                w.equipment_command(1, command.clone());
                assert_eq!(pipe_count(&w), before - 4);
            }
            assert_eq!(rx.capacity(), 0);
            if closed {
                rx.close();
            }
            w.equipment_command(1, command.clone());
            stop.try_recv().unwrap();
            assert!(rx.is_closed() && !w.players.contains_key(&1));
            assert_eq!(w.terrain.equipment.len(), 6);
            assert_eq!(w.industry.next_equipment_id(), 7);
            assert_eq!(w.industry.revision(), 1);
            w.tick();
            let ServerMessage::World3d(frame) = observer.try_recv().unwrap() else {
                panic!("expected observer snapshot")
            };
            assert_eq!(frame.snapshot.seq, 1);
            assert!(observer.is_empty());

            let (tx, mut reconnected) = mpsc::channel(4);
            w.register_profile(3, [11; 16], "builder".into(), tx)
                .unwrap();
            let p = &w.players[&3];
            assert!(p.connection.pipe_reply.is_none() && p.view.ground_state.is_none());
            assert_eq!(
                p.character
                    .inventory
                    .iter()
                    .filter(|item| item.item_id == PIPE_ITEM)
                    .map(|item| item.quantity)
                    .sum::<u32>(),
                before - 4
            );
            let bag = p.character.inventory.clone();
            w.equipment_command(1, command);
            w.unregister_player(1);
            w.tick();
            let ServerMessage::World3d(frame) = reconnected.try_recv().unwrap() else {
                panic!("unexpected replay on reconnect")
            };
            assert_eq!(frame.snapshot.inventory, bag);
            assert_eq!(frame.snapshot.seq, 0);
            assert_eq!(w.industry.next_equipment_id(), 7);
        }
    }
}

#[test]
fn failed_rejection_old_request_cancel_and_expiry_end_only_the_session() {
    for case in ["rejection", "old", "cancel", "expired"] {
        let (mut w, rx) = world_with_capacity(if case == "old" { 2 } else { 1 });
        let start = begin(&mut w);
        let bag = w.players[&1].character.inventory.clone();
        let facts = w.terrain.equipment.clone();
        match case {
            "rejection" => {
                let cmd = lay(&mut w, start, 2);
                w.terrain.set([0, 82, 0], STONE);
                w.equipment_command(1, cmd);
            }
            "old" => {
                w.equipment_command(1, EquipmentCommand::CancelPipe { request_id: 2 });
                assert_eq!(rx.capacity(), 0);
                w.equipment_command(1, EquipmentCommand::CancelPipe { request_id: 1 });
            }
            "cancel" => w.equipment_command(1, EquipmentCommand::CancelPipe { request_id: 2 }),
            "expired" => {
                w.players.get_mut(&1).unwrap().character.body.position = [40., 81., 0.5];
                w.expire_pipe_starts();
            }
            _ => unreachable!(),
        }
        assert!(rx.is_closed() && w.players.is_empty(), "{case}");
        assert_eq!(
            w.saved_players[&[11; 16]].restore().unwrap().1.slots,
            bag.slots
        );
        assert_eq!(w.terrain.equipment, facts);
        assert_eq!(w.industry.next_equipment_id(), 3);
    }
}

#[test]
fn fatal_hit_settles_before_a_failed_anchor_cancellation_removes_the_player() {
    let (mut w, rx) = world_with_capacity(1);
    begin(&mut w);
    w.players.get_mut(&1).unwrap().character.hp = 4;
    w.spawn_test_npc(1, [-0.5, 81., 3.5]);
    w.tick = 29;
    w.tick();
    assert!(rx.is_closed() && w.players.is_empty());
    assert_eq!(w.saved_players[&[11; 16]].health, 100.);
}

#[test]
fn npc_blocks_entire_route_across_zero() {
    let (mut w, _rx) = world();
    let start = begin(&mut w);
    let cmd = lay(&mut w, start, 2);
    let before = w.players[&1].character.inventory.clone();
    w.spawn_test_npc(1, [-0.5, 81., 0.5]);
    w.pipe_command(1, cmd);
    let reply = w.players[&1].connection.pipe_reply.as_ref().unwrap();
    assert_eq!(reply.stage, PipeRouteStage::Rejected);
    assert!(
        reply.message.contains("角色身体"),
        "Missing route obstruction warning"
    );
    assert_eq!(w.players[&1].character.inventory, before);
    assert_eq!(w.industry.next_equipment_id(), 3);
    assert_eq!(w.terrain.equipment.len(), 2);
}

#[test]
fn last_segment_checks_items_and_full_actor_bounds_before_id_and_debit() {
    let (mut w, _rx) = world();
    let start = begin(&mut w);
    let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
    bag.slots[bag.selected as usize].as_mut().unwrap().quantity = 3;
    let bag = bag.clone();
    let records = w.terrain.equipment.clone();
    let reject = |w: &mut VoxelWorld, request_id, expected: &str| {
        let next_id = w.industry.next_equipment_id();
        let ground = w.ground.snapshot();
        let command = lay(w, start, request_id);
        w.pipe_command(1, command);
        let p = &w.players[&1];
        let reply = p.connection.pipe_reply.as_ref().unwrap();
        assert_eq!(reply.stage, PipeRouteStage::Rejected);
        assert_eq!(reply.message, expected);
        assert_eq!(reply.anchor, Some(start));
        assert_eq!(p.character.inventory, bag);
        assert_eq!(p.actions.edit_after, 0);
        assert_eq!(p.pending_sounds(), 0);
        assert_eq!(w.industry.next_equipment_id(), next_id);
        assert_eq!(w.industry.revision(), 0);
        assert_eq!(w.terrain.equipment, records);
        assert_eq!(w.ground.items(), ground);
    };

    *w.industry.next_equipment_id_for_test_mut() = i64::MAX as u64 - 3;
    w.ground.items_for_test_mut().push(GroundItem3d {
        id: 1,
        position: [1.9, 82.25, 0.1],
        item_id: "exa:stone".into(),
        instance: None,
    });
    // The pipe ends at y = 82.625. Even an overlap smaller than the
    // terrain movement inset must block construction.
    let (tx, _observer) = mpsc::channel(4);
    w.register_at(2, tx, [1.5, 82.6245, 0.5]).unwrap();
    reject(&mut w, 2, "请先拾取管路位置的物品。");
    w.ground.items_for_test_mut().clear();
    reject(&mut w, 3, "不能在角色身体内铺管。");
    w.players.get_mut(&2).unwrap().character.body.position[1] = 82.625;
    reject(&mut w, 4, "设备标识已耗尽。");
    *w.industry.next_equipment_id_for_test_mut() = 3;
    reject(&mut w, 5, "背包中的管道数量不足，未放置任何管段。");

    let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
    bag.slots[bag.selected as usize].as_mut().unwrap().quantity = 4;
    let command = lay(&mut w, start, 6);
    w.pipe_command(1, command);
    assert_eq!(
        w.players[&1].connection.pipe_reply.as_ref().unwrap().stage,
        PipeRouteStage::Laid
    );
    assert_eq!(pipe_count(&w), 0);
}

#[test]
fn lay_requires_six_representable_ticks_before_committing() {
    for remaining in [6, 5, 0] {
        let (mut w, _rx) = world();
        let start = begin(&mut w);
        w.tick = u64::MAX - remaining;
        let before = pipe_count(&w);
        let revision = w.players[&1].character.inventory.revision;
        let cmd = lay(&mut w, start, 2);
        w.equipment_command(1, cmd);
        let p = &w.players[&1];
        let reply = p.connection.pipe_reply.as_ref().unwrap();
        if remaining == 6 {
            assert_eq!(reply.stage, PipeRouteStage::Laid);
            assert_eq!(p.actions.edit_after, u64::MAX);
            assert_eq!(p.pending_sounds(), 1);
            assert_eq!(pipe_count(&w), before - 4);
            assert_eq!(p.character.inventory.revision, revision + 1);
        } else {
            assert_eq!(
                reply.stage,
                PipeRouteStage::Rejected,
                "remaining={remaining}"
            );
            assert_eq!(reply.message, "操作时间已耗尽。");
            assert_eq!(reply.anchor, Some(start));
            assert_eq!(p.actions.edit_after, 0);
            assert_eq!(p.pending_sounds(), 0);
            assert_eq!(pipe_count(&w), before);
            assert_eq!(p.character.inventory.revision, revision);
            assert_eq!(w.terrain.equipment.len(), 2);
            assert_eq!(w.industry.next_equipment_id(), 3);
            assert_eq!(w.industry.revision(), 0);
        }
    }
}

#[test]
fn routed_build_is_atomic_and_retries_never_charge_twice() {
    let (mut w, _rx) = world();
    w.pipe_command(
        1,
        EquipmentCommand::CancelPipe {
            request_id: u64::MAX,
        },
    );
    assert!(w.players[&1].connection.pipe_reply.is_none());
    let start = begin(&mut w);
    let before = pipe_count(&w);
    let command = lay(&mut w, start, 2);
    let bag_revision = w.players[&1].character.inventory.revision;
    assert_eq!(w.players[&1].pending_sounds(), 0);
    w.pipe_command(1, command.clone());
    assert_eq!(w.players[&1].pending_sounds(), 1);
    assert_eq!(
        w.players[&1].connection.pipe_reply.as_ref().unwrap().stage,
        PipeRouteStage::Laid
    );
    assert_eq!(pipe_count(&w), before - 4);
    assert_eq!(w.players[&1].character.inventory.revision, bag_revision + 1);
    assert_eq!(w.terrain.equipment.len(), 6);
    assert_eq!(w.industry.next_equipment_id(), 7);
    assert_eq!(w.terrain.equipment[&4].pipe_ends, Some([0, 3]));
    assert_eq!(w.terrain.equipment[&5].pipe_ends, Some([1, 2]));
    let facts = w.terrain.equipment.clone();
    // Idempotent replies precede held-item admission: changing slots after
    // a successful operation must not make its retry perform a new build.
    w.players.get_mut(&1).unwrap().character.inventory.selected = 0;
    let bag = w.players[&1].character.inventory.clone();
    w.pipe_command(1, command);
    assert_eq!(w.terrain.equipment, facts);
    assert_eq!(w.players[&1].character.inventory, bag);
    w.pipe_command(1, EquipmentCommand::CancelPipe { request_id: 1 });
    assert_eq!(w.players[&1].pending_sounds(), 1);
    assert_eq!(w.terrain.equipment, facts);
    assert_eq!(w.players[&1].character.inventory, bag);
}
#[test]
fn both_route_clicks_require_held_pipe_but_cancel_always_remains_available() {
    let (mut w, _rx) = world();
    let pipe_slot = w.players[&1].character.inventory.selected;
    w.players.get_mut(&1).unwrap().character.inventory.selected = 0;
    let (yaw, pitch) = aim(&w, [-1.1, 81.5, 0.5]);
    let facts = w.terrain.equipment.clone();
    let initial_bag = w.players[&1].character.inventory.clone();
    w.pipe_command(
        1,
        EquipmentCommand::BeginPipe {
            request_id: 1,
            yaw,
            pitch,
        },
    );
    assert_eq!(
        w.players[&1].connection.pipe_reply.as_ref().unwrap().stage,
        PipeRouteStage::Rejected
    );
    assert!(w.players[&1].connection.pipe_start().is_none());
    assert_eq!(w.players[&1].character.inventory, initial_bag);
    assert_eq!(w.terrain.equipment, facts);
    assert_eq!(w.industry.next_equipment_id(), 3);
    w.players.get_mut(&1).unwrap().character.inventory.selected = pipe_slot;
    w.pipe_command(
        1,
        EquipmentCommand::BeginPipe {
            request_id: 2,
            yaw,
            pitch,
        },
    );
    assert_eq!(
        w.players[&1].connection.pipe_reply.as_ref().unwrap().stage,
        PipeRouteStage::Started
    );
    let start = w.players[&1].connection.pipe_start().unwrap();
    w.players.get_mut(&1).unwrap().character.inventory.selected = 0;
    let command = lay(&mut w, start, 3);
    let bag = w.players[&1].character.inventory.clone();
    w.pipe_command(1, command);
    assert_eq!(
        w.players[&1].connection.pipe_reply.as_ref().unwrap().stage,
        PipeRouteStage::Rejected
    );
    assert_eq!(w.players[&1].connection.pipe_start(), Some(start));
    assert_eq!(w.players[&1].character.inventory, bag);
    assert_eq!(w.terrain.equipment, facts);
    assert_eq!(w.industry.next_equipment_id(), 3);
    w.pipe_command(1, EquipmentCommand::CancelPipe { request_id: 4 });
    assert_eq!(
        w.players[&1].connection.pipe_reply.as_ref().unwrap().stage,
        PipeRouteStage::Cancelled
    );
    assert!(w.players[&1].connection.pipe_start().is_none());
    assert_eq!(w.players[&1].character.inventory, bag);
}
#[test]
fn rejected_route_preserves_start_inventory_ids_and_cached_rejection() {
    let (mut w, _rx) = world();
    let start = begin(&mut w);
    let command = lay(&mut w, start, 2);
    w.terrain.set([0, 82, 0], STONE);
    let facts = w.terrain.equipment.clone();
    let bag = w.players[&1].character.inventory.clone();
    w.pipe_command(1, command.clone());
    let reply = w.players[&1].connection.pipe_reply.as_ref().unwrap();
    assert_eq!(reply.stage, PipeRouteStage::Rejected);
    assert_eq!(
        reply.message,
        "pipe route is blocked, unknown, or crosses a rack vertically"
    );
    assert_eq!(w.players[&1].connection.pipe_start(), Some(start));
    assert_eq!(w.terrain.equipment, facts);
    assert_eq!(w.players[&1].character.inventory, bag);
    assert_eq!(w.industry.next_equipment_id(), 3);
    w.terrain.set([0, 82, 0], AIR);
    w.pipe_command(1, command);
    assert_eq!(w.terrain.equipment, facts);
    assert_eq!(w.players[&1].character.inventory, bag);
    assert_eq!(w.players[&1].pending_sounds(), 0);
    let retry = lay(&mut w, start, 3);
    w.pipe_command(1, retry);
    assert_eq!(
        w.players[&1].connection.pipe_reply.as_ref().unwrap().stage,
        PipeRouteStage::Laid
    );
}
#[test]
fn stale_inventory_death_and_distance_cancel_preserve_construction_facts() {
    let (mut w, _rx) = world();
    let start = begin(&mut w);
    let command = lay(&mut w, start, 2);
    w.players.get_mut(&1).unwrap().character.inventory.revision += 1;
    let bag = w.players[&1].character.inventory.clone();
    w.pipe_command(1, command);
    assert_eq!(
        w.players[&1].connection.pipe_reply.as_ref().unwrap().stage,
        PipeRouteStage::Rejected
    );
    assert_eq!(w.players[&1].character.inventory, bag);
    assert_eq!(w.terrain.equipment.len(), 2);
    w.players.get_mut(&1).unwrap().character.hp = 0;
    w.tick();
    assert!(w.players[&1].connection.pipe_start().is_none());
    assert_eq!(
        w.players[&1].connection.pipe_reply.as_ref().unwrap().stage,
        PipeRouteStage::Cancelled
    );
    w.players.get_mut(&1).unwrap().connection.pipe_reply = Some(PipeRouteReply {
        request_id: 3,
        stage: PipeRouteStage::Started,
        anchor: Some(start),
        message: String::new(),
    });
    w.players.get_mut(&1).unwrap().character.body.position = [40.0, 81.0, 0.5];
    w.expire_pipe_starts();
    assert!(w.players[&1].connection.pipe_start().is_none());
}
#[test]
fn rack_and_horizontal_pipe_share_one_cell_and_roundtrip_without_refunds() {
    let (mut w, _rx) = world();
    w.terrain
        .equipment
        .insert(3, device(3, EquipmentKind::PipeRack, [-1, 81, 0]));
    *w.industry.next_equipment_id_for_test_mut() = 4;
    let start = begin(&mut w);
    let command = lay(&mut w, start, 2);
    w.pipe_command(1, command);
    assert_eq!(
        w.players[&1].connection.pipe_reply.as_ref().unwrap().stage,
        PipeRouteStage::Laid
    );
    assert!(exa_simulation::equipment::rack_compatible(
        &w.terrain.equipment[&3],
        &w.terrain.equipment[&4]
    ));
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("world3d.bin");
    w.save(&path).unwrap();
    let restored = VoxelWorld::load(&path).unwrap();
    assert_eq!(restored.terrain.equipment, w.terrain.equipment);
}

#[test]
fn split_stacks_and_final_ids_commit_once_and_replay_exact_reply() {
    let (mut w, mut rx) = world();
    let max = i64::MAX as u64;
    let start = begin(&mut w);
    let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
    let selected = bag.selected as usize;
    bag.slots[selected].as_mut().unwrap().quantity = 2;
    let extra = bag.slots.len() - 1;
    assert!(bag.slots[extra].is_none());
    bag.slots[extra] = Some(InventoryEntry {
        item_id: PIPE_ITEM.into(),
        quantity: 3,
        instance: None,
    });
    bag.revision = max - 1;
    let mut expected = bag.clone();
    expected.slots[selected] = None;
    expected.slots[extra].as_mut().unwrap().quantity = 1;
    expected.revision = max;
    *w.industry.next_equipment_id_for_test_mut() = max - 4;
    *w.industry.revision_for_test_mut() = max - 1;
    let command = lay(&mut w, start, max);
    w.pipe_command(1, command);
    let reply = w.players[&1].connection.pipe_reply.clone().unwrap();
    assert_eq!(reply.stage, PipeRouteStage::Laid);
    assert_eq!(w.industry.revision(), max);
    assert_eq!(w.industry.next_equipment_id(), max);
    for id in max - 4..max {
        let d = &w.terrain.equipment[&id];
        assert_eq!((d.id, d.revision, d.kind), (id, max, EquipmentKind::Pipe));
    }
    let records = w.terrain.equipment.clone();
    while rx.try_recv().is_ok() {}
    for id in [max, max - 1, max] {
        w.pipe_command(1, EquipmentCommand::CancelPipe { request_id: id });
        let ServerMessage::PipeRouteReply(sent) = rx.try_recv().unwrap() else {
            panic!("missing cached reply")
        };
        if id == max {
            assert_eq!(sent, reply);
        } else {
            assert_eq!(sent.stage, PipeRouteStage::Rejected);
        }
        assert_eq!(w.players[&1].connection.pipe_reply.as_ref(), Some(&reply));
        assert_eq!(w.players[&1].character.inventory, expected);
        assert_eq!(w.terrain.equipment, records);
    }
}

#[test]
fn shortages_exhaustion_and_id_conflicts_never_publish_a_prefix() {
    let max = i64::MAX as u64;
    for case in 0..5 {
        let (mut w, _rx) = world();
        let start = begin(&mut w);
        let bag = &mut w.players.get_mut(&1).unwrap().character.inventory;
        match case {
            0 => bag.slots[bag.selected as usize].as_mut().unwrap().quantity = 3,
            1 => bag.revision = max,
            2 => *w.industry.revision_for_test_mut() = max,
            3 => *w.industry.next_equipment_id_for_test_mut() = max - 3,
            _ => {
                w.terrain
                    .equipment
                    .insert(6, device(6, EquipmentKind::Pipe, [9, 81, 0]));
            }
        }
        let cmd = lay(&mut w, start, 2);
        let bag = w.players[&1].character.inventory.clone();
        let records = w.terrain.equipment.clone();
        let counters = (
            w.industry.revision(),
            w.industry.next_equipment_id(),
            w.players[&1].actions.edit_after,
        );
        w.pipe_command(1, cmd.clone());
        let rejected = w.players[&1].connection.pipe_reply.clone().unwrap();
        assert_eq!(rejected.stage, PipeRouteStage::Rejected);
        assert_eq!(rejected.anchor, Some(start));
        w.pipe_command(1, cmd);
        assert_eq!(w.players[&1].connection.pipe_reply, Some(rejected));
        assert_eq!(w.players[&1].character.inventory, bag);
        assert_eq!(w.terrain.equipment, records);
        assert_eq!(
            (
                w.industry.revision(),
                w.industry.next_equipment_id(),
                w.players[&1].actions.edit_after
            ),
            counters
        );
    }
}

#[test]
fn authority_rechecks_aim_and_last_segment_actor_before_debit() {
    let (mut w, _rx) = world();
    let start = begin(&mut w);
    let bag = w.players[&1].character.inventory.clone();
    let records = w.terrain.equipment.clone();
    let mut wrong = lay(&mut w, start, 2);
    if let EquipmentCommand::LayPipe { yaw, .. } = &mut wrong {
        *yaw = (*yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU);
    }
    w.pipe_command(1, wrong);
    assert_eq!(
        w.players[&1].connection.pipe_reply.as_ref().unwrap().stage,
        PipeRouteStage::Rejected
    );
    let (tx, _rx2) = mpsc::channel(64);
    w.register_profile(2, [22; 16], "observer".into(), tx)
        .unwrap();
    w.players.get_mut(&2).unwrap().character.body.position = [1.5, 82.0, 0.5];
    let cmd = lay(&mut w, start, 3);
    w.pipe_command(1, cmd.clone());
    assert!(
        w.players[&1]
            .connection
            .pipe_reply
            .as_ref()
            .unwrap()
            .message
            .contains("角色"),
        "Missing actor obstruction warning"
    );
    w.players.get_mut(&2).unwrap().character.body.position = [5.5, 82.0, 0.5];
    w.pipe_command(1, cmd);
    assert_eq!(w.players[&1].character.inventory, bag);
    assert_eq!(w.terrain.equipment, records);
    assert_eq!(w.industry.next_equipment_id(), 3);
    let retry = lay(&mut w, start, 4);
    w.pipe_command(1, retry);
    assert_eq!(
        w.players[&1].connection.pipe_reply.as_ref().unwrap().stage,
        PipeRouteStage::Laid
    );
}
