use super::*;

#[test]
fn far_side_of_tank_and_rack_block_but_horizontal_pipe_gap_is_usable() {
    let mut w = world(GameMode::Sandbox);
    park(&mut w, [16.8, 15., 10.5]);
    w.players.get_mut(&1).unwrap().character.body.position = [15.5, 15., 8.5];
    for (kind, x) in [(EquipmentKind::Tank, 15), (EquipmentKind::PipeRack, 16)] {
        hold(&mut w, kind.item_id(), 1);
        let c = device(&w, [x, 14, 10], kind, 0);
        rejected(&mut w, "车辆", |w| w.equipment_command(1, c));
    }

    // This body ends at x=10.2, while both shapes start at x=10.375.
    park(&mut w, [9.5, 15., 10.5]);
    w.players.get_mut(&1).unwrap().character.body.position = [10.5, 15., 12.5];
    let target = [10, 14, 10];
    hold(&mut w, PIPE_RACK_ITEM, 1);
    w.equipment_command(1, device(&w, target, EquipmentKind::PipeRack, 2));
    assert_eq!(w.terrain.equipment[&1].origin, [10, 15, 10]);
    w.tick += 6;
    hold(&mut w, PIPE_ITEM, 1);
    // Aim beside the rack, at the top face of the same floor tile.
    w.players.get_mut(&1).unwrap().character.body.position = [10.25, 15., 12.5];
    let mut c = edit(&w, target, [0, 1, 0], true);
    (c.yaw, c.pitch) = aim(&w, [10.25, 15., 10.5]);
    let pipe = place_device(c, EquipmentKind::Pipe, 2);
    w.equipment_command(1, pipe);
    assert_eq!(w.terrain.equipment[&2].origin, [10, 15, 10]);
    assert!(w.players[&1].actions.container_error.is_empty());
    reopen(w);
}

#[test]
fn last_elbow_blocks_entire_batch_and_same_ticket_replays_after_frame_recovery() {
    let mut w = world(GameMode::Sandbox);
    let (tx, mut rx) = mpsc::channel(8);
    w.players.get_mut(&1).unwrap().connection.tx = tx;
    let mut reply = || match rx.try_recv().unwrap() {
        ServerMessage::PipeRouteReply(reply) => reply,
        other => panic!("expected a pipe receipt, got {other:?}"),
    };
    hold(&mut w, PUMP_ITEM, 2);
    w.players.get_mut(&1).unwrap().character.body.position = [0.5, 15., -1.5];
    for (floor, axis) in [([-2, 14, 0], 0), ([1, 14, 1], 2)] {
        w.equipment_command(1, device(&w, floor, EquipmentKind::Pump, axis));
        assert!(w.players[&1].actions.container_error.is_empty());
        w.tick += 6;
    }
    hold(&mut w, PIPE_ITEM, 4);
    let (yaw, pitch) = aim(&w, [-1.1, 15.5, 0.5]);
    w.equipment_command(
        1,
        EquipmentCommand::BeginPipe {
            request_id: 1,
            yaw,
            pitch,
        },
    );
    let start = w.players[&1].connection.pipe_start().unwrap();
    assert_eq!(reply().stage, PipeRouteStage::Started);
    assert_eq!((start.id, start.port), (1, 1));
    let (yaw, pitch) = aim(&w, [1.5, 15.5, 1.1]);
    let revision = w.players[&1].character.inventory.revision;
    let lay = |request_id| EquipmentCommand::LayPipe {
        request_id,
        start,
        end: PipeAnchor {
            id: 2,
            revision: 2,
            port: 0,
        },
        cells: vec![[-1, 15, 0], [0, 15, 0], [1, 15, 0]],
        yaw,
        pitch,
        inventory_revision: revision,
    };
    // Body starts at x=1.3 and ends at z=0.8. Only the last elbow
    // penetrates it, and both previously committed pumps remain clear.
    let frame = park(&mut w, [2., 15., -0.3]);
    rejected(&mut w, "车辆", |w| w.equipment_command(1, lay(2)));
    let cached = w.players[&1].connection.pipe_reply.clone().unwrap();
    assert_eq!(reply(), cached);
    assert_eq!(cached.stage, PipeRouteStage::Rejected);
    assert_eq!(cached.anchor, Some(start));
    assert_eq!(w.industry.next_equipment_id(), 3);
    w.frontier.fleet.recover(frame, 1).unwrap();
    rejected(&mut w, "车辆", |w| w.equipment_command(1, lay(2)));
    assert_eq!(w.players[&1].connection.pipe_reply.as_ref(), Some(&cached));
    assert_eq!(reply(), cached);
    w.equipment_command(1, lay(3));
    let p = &w.players[&1];
    assert_eq!(reply().stage, PipeRouteStage::Laid);
    assert_eq!(
        p.connection.pipe_reply.as_ref().unwrap().stage,
        PipeRouteStage::Laid
    );
    assert_eq!(p.character.inventory.revision, revision + 1);
    assert_eq!(
        p.character.inventory.slots[BUILD_SLOT]
            .as_ref()
            .unwrap()
            .quantity,
        1
    );
    assert_eq!(w.industry.next_equipment_id(), 6);
    assert_eq!(w.terrain.equipment.len(), 5);
    assert_eq!(w.terrain.equipment[&5].pipe_ends, Some([0, 5]));
    assert_eq!(w.industry.revision(), 3);
    reopen(w);
}
