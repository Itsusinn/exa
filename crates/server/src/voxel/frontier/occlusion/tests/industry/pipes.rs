use super::*;
use exa_simulation::pipe_route;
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
const AIM_BLOCKED: &str = "视线被车辆、驾驶员或居民挡住。";
const PORT_BLOCKED: &str = "所选接口被车辆、驾驶员或居民挡住。";
type Receiver = mpsc::Receiver<ServerMessage>;

fn setup(mode: GameMode) -> (VoxelWorld, Receiver) {
    let (mut w, mut rx) = world(mode);
    while rx.try_recv().is_ok() {}
    seed(&mut w, EquipmentKind::HeatExchanger, [-10, 15, 0]);
    seed(&mut w, EquipmentKind::HeatExchanger, [0, 15, 0]);
    hold(&mut w, PIPE_ITEM, 9);
    w.players.get_mut(&1).unwrap().character.body.position = [-5., 15., 1.5];
    (w, rx)
}

fn receive(rx: &mut Receiver) -> PipeRouteReply {
    let ServerMessage::PipeRouteReply(r) = rx.try_recv().unwrap() else {
        panic!("missing pipe receipt")
    };
    assert!(r.valid());
    assert!(rx.try_recv().is_err());
    r
}

fn attempt(
    w: &mut VoxelWorld,
    rx: &mut Receiver,
    cmd: EquipmentCommand,
    stage: PipeRouteStage,
    anchor: Option<PipeAnchor>,
    message: &str,
) -> PipeRouteReply {
    no_commit(w, |w| w.equipment_command(1, cmd));
    let r = receive(rx);
    assert_eq!(r.stage, stage, "Wrong route stage");
    assert_eq!(r.anchor, anchor);
    assert!(r.message == message, "Wrong obstruction response");
    assert_eq!(w.players[&1].connection.pipe_reply.as_ref(), Some(&r));
    assert_eq!(w.players[&1].connection.pipe_start(), anchor);
    assert!(
        w.players[&1].actions.container_error == message,
        "Wrong obstruction response"
    );
    r
}

fn begin(w: &VoxelWorld, request_id: u64) -> EquipmentCommand {
    let (yaw, pitch) = sight(w, 1, [-8.2, 15.5, 1.18]);
    EquipmentCommand::BeginPipe {
        request_id,
        yaw,
        pitch,
    }
}

fn lay(w: &VoxelWorld, request_id: u64) -> EquipmentCommand {
    let (yaw, pitch) = sight(w, 2, [0.2, 15.5, 1.18]);
    lay_toward(request_id, yaw, pitch)
}

fn lay_toward(request_id: u64, yaw: f32, pitch: f32) -> EquipmentCommand {
    EquipmentCommand::LayPipe {
        request_id,
        start: START,
        end: END,
        cells: (-8..0).map(|x| [x, 15, 0]).collect(),
        yaw,
        pitch,
        inventory_revision: 0,
    }
}

// Both outward ports are open and in reach. The frame ends at z=0.9,
// below the crosshair in plan view. The preferred nozzle is at z=0.5,
// the other free nozzle at z=2.5. Never switch to that other nozzle.
fn cover_port(w: &mut VoxelWorld, anchor: PipeAnchor) -> VehicleId {
    let (x, face) = if anchor == START {
        (-6.65, -8.2)
    } else {
        (-1.35, 0.2)
    };
    let car = park(w, [x, 15., 0.2], FRAC_PI_2);
    let (yaw, pitch) = sight(w, anchor.id, [face, 15.5, 1.18]);
    let feet = w.players[&1].character.body.position;
    assert_eq!(
        pipe_route::resolve_anchor(&w.terrain, feet, yaw, pitch).unwrap(),
        anchor
    );
    let eye = [feet[0], feet[1] + EYE_HEIGHT, feet[2]];
    let ports = equipment::ports(&w.terrain.equipment[&anchor.id]);
    w.frontier
        .with_interaction(w.mode, 1, feet, |view| {
            assert_eq!(
                view.target(&w.terrain, feet, yaw, pitch).unwrap().equipment,
                Some(anchor.id)
            );
            let first = usize::from(anchor.port);
            assert!(view.blocks_line(eye, ports[first].position));
            assert!(!view.blocks_line(eye, ports[first + 2].position));
            assert!(distance(eye, ports[first + 2].position) < BLOCK_REACH);
            assert!(!w
                .terrain
                .equipment
                .port_connected(anchor.id, ports[first + 2]));
        })
        .unwrap();
    car
}

#[test]
fn a_rear_frame_cannot_change_a_visible_pump_wall_or_empty_ray_receipt() {
    let run = |rear: bool| {
        let (mut w, mut rx) = setup(GameMode::Sandbox);
        let cmd = begin(&w, 1);
        attempt(&mut w, &mut rx, cmd, Started, Some(START), "");
        let feet = [-4.5, 15., 0.];
        w.players.get_mut(&1).unwrap().character.body.position = feet;
        let (yaw, pitch) = aim(&w, [-4.5, 15.7, -2.5]);
        if rear {
            park(&mut w, [-4.5, 15., -3.9], FRAC_PI_2);
        }
        let mut probe = |w: &mut VoxelWorld, ticket, key: &str| {
            let hit = equipment::target(&w.terrain, feet, yaw, pitch);
            w.frontier
                .with_interaction(w.mode, 1, feet, |view| {
                    // The extended ray really does pass through the rear frame
                    // within reach. No first surface disappears in these cases.
                    let eye = [feet[0], feet[1] + EYE_HEIGHT, feet[2]];
                    let beyond = [-4.5, 15.26, -3.75];
                    assert!(distance(eye, beyond) < BLOCK_REACH);
                    assert_eq!(view.blocks_line(eye, beyond), rear);
                    assert_eq!(view.target(&w.terrain, feet, yaw, pitch), hit);
                })
                .unwrap();
            assert_eq!(
                pipe_route::resolve_anchor(&w.terrain, feet, yaw, pitch).unwrap_err(),
                key
            );
            let cmd = lay_toward(ticket, yaw, pitch);
            let r = attempt(w, &mut rx, cmd, Rejected, Some(START), key);
            assert_eq!(r.request_id, ticket);
            (hit, r)
        };
        let (sky, empty) = probe(&mut w, 2, "no loaded pipe anchor in sight");
        assert!(sky.is_none());
        let cell = [-5, 15, -3];
        w.terrain.set(cell, STONE);
        let (block, wall) = probe(&mut w, 3, "aim at an equipment port or an open pipe end");
        assert_eq!(block.unwrap().position, cell);
        w.terrain.set(cell, AIR);
        // Both X-facing nozzles point away from this centred observer.
        seed(&mut w, EquipmentKind::Pump, cell);
        let (device, pump) = probe(&mut w, 4, "no visible free port within reach");
        assert_eq!(device.unwrap().equipment, Some(3));
        [empty, wall, pump]
    };
    // Fresh sessions prevent the request cache from masking changed messages.
    assert_eq!(run(true), run(false));
}

#[test]
fn begin_requires_both_rays_and_fresh_ticket_but_cancellation_needs_no_view() {
    let (mut w, mut rx) = setup(GameMode::Survival);
    let request = |w: &mut VoxelWorld, rx: &mut Receiver, n, stage, anchor, message: &str| {
        let cmd = begin(w, n);
        attempt(w, rx, cmd, stage, anchor, message)
    };
    let frame = park(&mut w, [-6.5, 15., 1.5], FRAC_PI_2);
    let rejected = request(&mut w, &mut rx, 1, Rejected, None, AIM_BLOCKED);
    assert_eq!(rejected.request_id, 1);
    w.frontier.fleet.recover(frame, 1).unwrap();
    assert_eq!(
        request(&mut w, &mut rx, 1, Rejected, None, AIM_BLOCKED),
        rejected
    );
    let frame = cover_port(&mut w, START);
    request(&mut w, &mut rx, 2, Rejected, None, PORT_BLOCKED);
    w.frontier.fleet.recover(frame, 1).unwrap();
    request(&mut w, &mut rx, 3, Started, Some(START), "");
    let roster = w.frontier.roster.take().unwrap();
    request(
        &mut w,
        &mut rx,
        4,
        Rejected,
        Some(START),
        "no loaded pipe anchor in sight",
    );
    attempt(
        &mut w,
        &mut rx,
        EquipmentCommand::CancelPipe { request_id: 5 },
        Cancelled,
        None,
        "",
    );
    w.frontier.roster = Some(roster);
    request(&mut w, &mut rx, 6, Started, Some(START), "");
    w.players.get_mut(&1).unwrap().character.body.position = [25., 15., 1.5];
    w.expire_pipe_starts();
    let expired = receive(&mut rx);
    assert_eq!(
        (expired.request_id, expired.stage, expired.anchor),
        (6, Cancelled, None)
    );
    assert!(w.players[&1].connection.pipe_start().is_none());
}

#[test]
fn near_end_rechecks_both_rays_and_commits_all_eight_segments_from_far_start_once() {
    let (mut w, mut rx) = setup(GameMode::Sandbox);
    let cmd = begin(&w, 1);
    attempt(&mut w, &mut rx, cmd, Started, Some(START), "");
    let feet = [-3., 15., 1.5];
    w.players.get_mut(&1).unwrap().character.body.position = feet;
    let range = distance(feet, equipment::ports(&w.terrain.equipment[&1])[1].position);
    assert!(range > BLOCK_REACH && range < PIPE_START_RANGE);
    let frame = park(&mut w, [-1.5, 15., 1.5], FRAC_PI_2);
    let cmd = lay(&w, 2);
    attempt(&mut w, &mut rx, cmd, Rejected, Some(START), AIM_BLOCKED);
    w.frontier.fleet.recover(frame, 1).unwrap();
    let frame = cover_port(&mut w, END);
    let cmd = lay(&w, 3);
    let denied = attempt(
        &mut w,
        &mut rx,
        cmd.clone(),
        Rejected,
        Some(START),
        PORT_BLOCKED,
    );
    w.frontier.fleet.recover(frame, 1).unwrap();
    assert_eq!(
        attempt(&mut w, &mut rx, cmd, Rejected, Some(START), PORT_BLOCKED),
        denied
    );
    // An older ticket receives a transient reply, preserving the latest one.
    let old = lay(&w, 2);
    no_commit(&mut w, |w| w.equipment_command(1, old));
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
    let mut wrong = lay(&w, 4);
    if let EquipmentCommand::LayPipe { end, .. } = &mut wrong {
        end.port = 2;
    }
    attempt(
        &mut w,
        &mut rx,
        wrong,
        Rejected,
        Some(START),
        "终点已变化、被遮挡或超距。",
    );
    // A clear end still cannot authorize construction through a remote car.
    let frame = park(&mut w, [-6., 15., 0.5], 0.);
    let cmd = lay(&w, 5);
    attempt(
        &mut w,
        &mut rx,
        cmd,
        Rejected,
        Some(START),
        "设备与车辆或驾驶员重叠。",
    );
    w.frontier.fleet.recover(frame, 1).unwrap();
    let cmd = lay(&w, 6);
    accept(&mut w, cmd.clone());
    let success = receive(&mut rx);
    assert_eq!(
        (success.request_id, success.stage, success.anchor),
        (6, Laid, None)
    );
    assert_eq!(w.players[&1].connection.pipe_reply.as_ref(), Some(&success));
    assert!(w.players[&1].connection.pipe_start().is_none());
    assert_eq!(w.industry.next_equipment_id(), 11);
    assert_eq!(w.terrain.equipment.len(), 10);
    for (i, x) in (-8..0).enumerate() {
        let d = &w.terrain.equipment[&(3 + i as u64)];
        assert_eq!(
            (d.kind, d.origin, d.revision, d.pipe_ends),
            (EquipmentKind::Pipe, [x, 15, 0], 1, Some([0, 1]))
        );
    }
    let bag = &w.players[&1].character.inventory;
    assert_eq!(bag.revision, 1);
    assert_eq!(bag.slots[0].as_ref().unwrap().quantity, 1);
    w.tick += 6;
    assert_eq!(attempt(&mut w, &mut rx, cmd, Laid, None, ""), success);
}
