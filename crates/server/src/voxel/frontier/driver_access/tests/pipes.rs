use super::*;
use exa_simulation::pipe_route;
use std::f32::consts::FRAC_PI_2;
use PipeRouteStage::{Cancelled, Laid, Rejected, Started};

const START: PipeAnchor = PipeAnchor {
    id: 1,
    revision: 0,
    port: 1,
};
const END: PipeAnchor = PipeAnchor {
    id: 2,
    revision: 0,
    port: 0,
};
const AISLE: [f32; 3] = [-3., 15., 1.5];

fn setup() -> (VoxelWorld, VehicleId, Receiver) {
    let (mut w, car, rx) = world([-3., 15., 2.75], FRAC_PI_2);
    seed(&mut w, EquipmentKind::HeatExchanger, [-8, 16, 0]);
    seed(&mut w, EquipmentKind::HeatExchanger, [0, 16, 0]);
    hold(&mut w, PIPE_ITEM, 7);
    (w, car, rx)
}

fn command(w: &VoxelWorld, request_id: u64, anchor: PipeAnchor) -> EquipmentCommand {
    let x = if anchor == START { -6.2 } else { 0.2 };
    let (yaw, pitch) = sight(w, anchor.id, [x, 16.5, 1.1]);
    let feet = w.players[&1].character.body.position;
    let selected = w
        .frontier
        .with_interaction(w.mode, 1, feet, |view| {
            pipe_route::resolve_anchor_with_obstacles(&w.terrain, feet, yaw, pitch, view)
        })
        .unwrap()
        .unwrap();
    assert_eq!(selected, anchor);
    if anchor == START {
        EquipmentCommand::BeginPipe {
            request_id,
            yaw,
            pitch,
        }
    } else {
        let cells: Vec<_> = (-6..0).map(|x| [x, 16, 0]).collect();
        pipe_route::validate(&w.terrain, START, END, &cells).unwrap();
        EquipmentCommand::LayPipe {
            request_id,
            start: START,
            end: END,
            cells,
            yaw,
            pitch,
            inventory_revision: 0,
        }
    }
}

fn receive(rx: &mut Receiver) -> PipeRouteReply {
    let ServerMessage::PipeRouteReply(r) = rx.try_recv().unwrap() else {
        panic!("missing pipe reply")
    };
    assert!(r.valid());
    assert!(rx.try_recv().is_err());
    r
}

fn attempt(
    w: &mut VoxelWorld,
    rx: &mut Receiver,
    cmd: EquipmentCommand,
    expected: PipeRouteStage,
) -> PipeRouteReply {
    unchanged(w, |w| w.equipment_command(1, cmd));
    let r = receive(rx);
    assert_eq!(r.stage, expected, "Wrong route stage");
    assert_eq!(w.players[&1].connection.pipe_reply.as_ref(), Some(&r));
    assert_eq!(w.players[&1].connection.pipe_start(), r.anchor);
    assert!(
        w.players[&1].actions.container_error == r.message,
        "Wrong seated action rejection"
    );
    r
}

#[test]
fn seated_begin_and_lay_cache_denials_and_preserve_a_real_start_until_fresh_lay() {
    let (mut w, car, mut rx) = setup();
    let p = w.players.get_mut(&1).unwrap();
    p.character.body.grounded = true;
    p.start_rest(1).unwrap();
    let invalid = command(&w, 0, START);
    reject(&mut w, invalid, "无效铺管请求编号。");
    assert!(w.players[&1].connection.pipe_reply.is_none() && rx.try_recv().is_err());
    let begin = command(&w, 1, START);
    let first = attempt(&mut w, &mut rx, begin.clone(), Rejected);
    assert!(first.message == DENIED, "Wrong seated action rejection");
    assert!(first.anchor.is_none());
    w.players.get_mut(&1).unwrap().cancel_rest(1).unwrap();
    leave(&mut w, car, AISLE);
    assert_eq!(attempt(&mut w, &mut rx, begin, Rejected), first);
    let fresh = command(&w, 2, START);
    assert_eq!(attempt(&mut w, &mut rx, fresh, Started).anchor, Some(START));

    // Stage a surviving anchor independently of the boarding command.
    board(&mut w, car);
    let p = w.players.get_mut(&1).unwrap();
    p.character.body.grounded = true;
    p.start_rest(2).unwrap();
    let lay = command(&w, 3, END);
    let denied = attempt(&mut w, &mut rx, lay.clone(), Rejected);
    assert!(denied.message == DENIED, "Wrong seated action rejection");
    assert_eq!(denied.anchor, Some(START));
    let old = command(&w, 2, START);
    unchanged(&mut w, |w| w.equipment_command(1, old));
    let stale = receive(&mut rx);
    assert_eq!(
        (stale.request_id, stale.stage, stale.anchor),
        (2, Rejected, Some(START))
    );
    assert!(
        stale.message == "铺管请求已过期。",
        "Wrong stale pipe request error"
    );
    assert_eq!(w.players[&1].connection.pipe_reply.as_ref(), Some(&denied));
    w.players.get_mut(&1).unwrap().cancel_rest(2).unwrap();
    leave(&mut w, car, AISLE);
    assert_eq!(attempt(&mut w, &mut rx, lay, Rejected), denied);
    let fresh = command(&w, 4, END);
    commit(&mut w, fresh);
    let done = receive(&mut rx);
    assert_eq!((done.request_id, done.stage, done.anchor), (4, Laid, None));
    assert_eq!(w.industry.next_equipment_id(), 9);
    assert_eq!(w.terrain.equipment.len(), 8);
    assert_eq!(
        w.players[&1].character.inventory.slots[0]
            .as_ref()
            .unwrap()
            .quantity,
        1
    );
}

#[test]
fn seated_cancel_releases_anchor_and_cached_success_is_not_reinterpreted() {
    let (mut w, car, mut rx) = setup();
    leave(&mut w, car, AISLE);
    let begin = command(&w, 1, START);
    let original = attempt(&mut w, &mut rx, begin.clone(), Started);
    board(&mut w, car);
    assert_eq!(attempt(&mut w, &mut rx, begin, Started), original);
    let cancel = EquipmentCommand::CancelPipe { request_id: 2 };
    let r = attempt(&mut w, &mut rx, cancel, Cancelled);
    assert!(r.anchor.is_none());
    assert!(r.message.is_empty());
}

#[test]
fn denied_begin_does_not_expire_a_peers_anchor_or_send_them_feedback() {
    let (mut w, _car, mut rx) = setup();
    let mut peer = login(&mut w, 2, AISLE);
    while rx.try_recv().is_ok() {}
    let p = w.players.get_mut(&2).unwrap();
    p.character.inventory.slots[0] = Some(InventoryEntry {
        item_id: PIPE_ITEM.into(),
        quantity: 1,
        instance: None,
    });
    let yaw = (-3.2_f32).atan2(0.4);
    let pitch = (1.5 - EYE_HEIGHT).atan2(3.2_f32.hypot(0.4));
    w.equipment_command(
        2,
        EquipmentCommand::BeginPipe {
            request_id: 1,
            yaw,
            pitch,
        },
    );
    assert_eq!(receive(&mut peer).anchor, Some(START));
    w.players.get_mut(&2).unwrap().character.body.position = [30., 15., 1.5];
    let begin = command(&w, 1, START);
    let r = attempt(&mut w, &mut rx, begin, Rejected);
    assert!(r.message == DENIED, "Wrong seated action rejection");
    assert!(peer.try_recv().is_err());
    w.expire_pipe_starts();
    assert_eq!(receive(&mut peer).stage, Cancelled);
}
