use super::*;
use exa_protocol::EquipmentKind as Kind;

const YAW: f32 = 0.1;
const PITCH: f32 = -0.55;
const FLOOR: [i32; 3] = [5, 3, 6];

fn select(session: &mut Session, kind: Kind) {
    session.model.inventory.slots[3] = Some(InventoryEntry {
        item_id: kind.item_id().into(),
        quantity: 1,
        instance: None,
    });
    session.model.inventory.selected = 3;
    session.model.inventory.revision = 41;
}

fn scene() -> (Session, fixture::Peer) {
    let mut session = Session::default();
    let peer = fixture::Peer::attach(&mut session);
    peer.login(&mut session);
    assert_eq!(session.block_target(YAW, PITCH), Some(FLOOR));
    (session, peer)
}

#[test]
fn preview_and_queued_placement_share_rotation_and_only_the_selected_spec() {
    let (mut session, peer) = scene();
    session.tank_size = TankSize {
        diameter: 5,
        height: 11,
    };
    session.column_design = Some(ColumnDesign {
        diameter: 4,
        ..Default::default()
    });
    for (kind, raw, axis) in [
        (Kind::PipeRack, 1, 0),
        (Kind::PipeRack, 2, 2),
        (Kind::PipeRack, 5, 0),
        (Kind::Tee, 23, 11),
        (Kind::Tee, 12, 0),
        (Kind::Pipe, 5, 2),
        (Kind::Valve, 4, 1),
        (Kind::Pump, 255, 0),
        (Kind::Tank, 2, 0),
        (Kind::Vessel, 2, 0),
        (Kind::Column, 2, 0),
        (Kind::RefluxColumn, 2, 0),
    ] {
        select(&mut session, kind);
        session.equipment_axis = raw;
        let (device, _) = session.equipment_preview(YAW, PITCH).unwrap();
        assert_eq!(
            (device.id, device.revision, device.origin),
            (1, 0, [5, 4, 6])
        );
        assert_eq!((device.kind, device.axis), (kind, axis));
        assert_eq!(
            device.tank_size,
            matches!(kind, Kind::Tank | Kind::Vessel).then_some(session.tank_size)
        );
        assert_eq!(
            device.column_design.as_ref(),
            session.column_design.as_ref().filter(|_| kind.is_column())
        );
        session.edit_block(YAW, PITCH, true);
        assert_eq!(
            peer.outgoing.try_recv().unwrap(),
            ClientMessage::Equipment(
                1,
                EquipmentCommand::Place {
                    target: FLOOR,
                    yaw: YAW,
                    pitch: PITCH,
                    kind: device.kind,
                    axis: device.axis,
                    tank_size: device.tank_size,
                    column_design: device.column_design,
                    inventory_revision: 41,
                    slot: 3,
                }
            )
        );
        assert_eq!(session.equipment_axis, raw);
    }
}

#[test]
fn invalid_spec_stays_in_the_request_despite_preview_warning() {
    let (mut session, peer) = scene();
    select(&mut session, Kind::Tank);
    session.tank_size.diameter = 1;
    let (device, reason) = session.equipment_preview(YAW, PITCH).unwrap();
    assert_eq!(reason, "超出世界边界");
    assert_eq!(device.tank_size, Some(session.tank_size));
    session.edit_block(YAW, PITCH, true);
    assert!(matches!(peer.outgoing.try_recv(),
        Ok(ClientMessage::Equipment(1, EquipmentCommand::Place { tank_size, .. }))
            if tank_size == device.tank_size
    ));
}

#[test]
fn missing_column_design_precedes_readiness_demo_and_empty_ray() {
    let (mut session, peer) = scene();
    for (ready, demo) in [(true, false), (false, false), (true, true)] {
        session.model.ready = ready;
        if demo {
            session.connection = Connection::Demo;
        }
        select(&mut session, Kind::RefluxColumn);
        assert!(session.equipment_preview(YAW, PITCH).is_none());
        for pitch in [PITCH, 1.4] {
            session.model.container_error.clear();
            session.edit_block(YAW, pitch, true);
            assert_eq!(
                session.model.container_error,
                "请按 J 准备塔体设计并用于建造。"
            );
            assert!(peer.outgoing.try_recv().is_err());
        }
        if !ready || demo {
            session.model.container_error.clear();
            select(&mut session, Kind::Pipe);
            assert!(session.equipment_preview(YAW, PITCH).is_none());
            session.edit_block(YAW, PITCH, true);
            session.edit_block(YAW, 1.4, false);
            assert!(session.model.container_error.is_empty());
            assert!(peer.outgoing.try_recv().is_err());
        }
    }
}

#[test]
fn removal_ignores_missing_design_and_plain_edits_keep_the_first_block() {
    let (mut session, peer) = scene();
    select(&mut session, Kind::Tank);
    let (mut device, _) = session.equipment_preview(YAW, PITCH).unwrap();
    device.id = 83;
    device.revision = 7;
    session.model.terrain.equipment.insert(device.id, device);
    select(&mut session, Kind::Column);
    session.edit_block(YAW, PITCH, false);
    assert_eq!(
        peer.outgoing.try_recv().unwrap(),
        ClientMessage::Equipment(
            1,
            EquipmentCommand::Remove {
                id: 83,
                revision: 7,
                yaw: YAW,
                pitch: PITCH,
                inventory_revision: 41,
            }
        )
    );
    session.model.terrain.equipment.clear();
    for place in [false, true] {
        if place {
            session.model.inventory.slots[3] = None;
        }
        session.edit_block(YAW, PITCH, place);
        assert_eq!(
            peer.outgoing.try_recv().unwrap(),
            ClientMessage::EditBlock(
                1,
                BlockEdit {
                    target: FLOOR,
                    expected: GRAVEL,
                    yaw: YAW,
                    pitch: PITCH,
                    place,
                    slot: 3,
                    inventory_revision: 41,
                }
            )
        );
    }
}

#[test]
fn preview_prioritizes_terrain_equipment_actor_and_ground_in_order() {
    let mut session = Session::default();
    let peer = fixture::Peer::attach(&mut session);
    peer.welcome();
    let mut snapshot = fixture::snapshot(1);
    snapshot.items.push(GroundItem3d {
        id: 1,
        item_id: PIPE_ITEM.into(),
        position: [5.5, 4., 6.5],
        instance: None,
    });
    peer.world(fixture::frame(1, snapshot));
    session.tick();
    assert!(session.model.ready);
    select(&mut session, Kind::Pipe);
    let hit = equipment::target(
        &session.model.terrain,
        session.model.body.position,
        YAW,
        PITCH,
    )
    .unwrap();
    let preview = |s: &Session| s.equipment_preview_at(hit).unwrap();
    session.model.actors[0].position = [5.5, 4., 6.5];
    assert_eq!(preview(&session).1, "请先拾取地面物品");
    let mut other = session.model.actors[0].clone();
    other.id += 1;
    // Exact contact at the pipe's top face is allowed. Even a shallow overlap blocks.
    other.position[1] = 4.625;
    session.model.actors.push(other);
    assert_eq!(preview(&session).1, "请先拾取地面物品");
    session.model.actors[1].position[1] -= 0.0005;
    assert_eq!(preview(&session).1, "位置与角色重叠");
    let (device, _) = preview(&session);
    let origin = device.origin;
    session.model.terrain.equipment.insert(device.id, device);
    assert_eq!(preview(&session).1, "位置已有设备");
    session.model.terrain.set(origin, STONE);
    assert_eq!(preview(&session).1, "位置被占用或尚未加载");
}
