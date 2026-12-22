use super::*;
use crate::{
    movement::Movement,
    session::fixture::{self, dead, frame, snapshot, Peer, ME},
};
use exa_protocol::{
    community::{Action, Holder, Notice, Panel, PanelKey, Phase, Resident, Scores, Supplies},
    frontier::{
        ground::{GroundPage, GroundUpdate, PAGE_SIZE},
        notices::Notices,
        private::{PrivateSnapshot, Selection},
        world::WorldFrame,
        PublicScene,
    },
    vehicle::{Driver, VehicleAction, VehicleCargo, VehicleSnapshot, VehicleTarget},
};
use exa_simulation::{vehicle::VehiclePose, DT};

const CAR: u64 = 11;
const NPC: u32 = 0x8280_0800;

fn open(first: WorldFrame) -> (Session, Peer, u64) {
    let mut s = Session::default();
    let peer = Peer::attach(&mut s);
    peer.welcome();
    peer.world(first);
    s.tick();
    assert!(
        s.model.ready,
        "Session check failed at ack {}",
        s.model.last_ack()
    );
    let source = s.frontier_source().unwrap();
    assert_ne!(source, 0);
    (s, peer, source)
}

fn view(f: &mut WorldFrame) -> &mut PrivateSnapshot {
    f.frontier.private.as_deref_mut().unwrap()
}

fn first_page(s: &Session) -> PageTurn {
    s.model.online().unwrap().dialogue().unwrap().first_page()
}

fn vehicle(action: VehicleAction) -> VehicleClick {
    VehicleClick {
        player_id: ME,
        generation: 1,
        rotation: [0., -0.25],
        action,
    }
}

fn inspect() -> VehicleClick {
    vehicle(VehicleAction::Inspect { id: CAR })
}

fn result(request_id: u64, revision: Option<u64>) -> VehicleResult {
    VehicleResult {
        request_id,
        success: revision.is_some(),
        id: Some(CAR),
        revision,
        message: "vehicle".into(),
    }
}

fn resident() -> Interaction {
    Interaction {
        player_id: ME,
        generation: 1,
        action: Action::View { id: NPC },
        yaw: 0.,
        pitch: 0.,
    }
}

fn receipt(request_id: u64) -> Receipt {
    Receipt {
        player_id: ME,
        generation: 1,
        request_id,
        id: NPC,
        success: true,
        message: "resident".into(),
    }
}

fn community(tick: u64) -> WorldFrame {
    let mut f = frame(tick, snapshot(1));
    let row = Resident {
        id: NPC,
        faction: 1,
        position: [5.5, 4., 8.],
        yaw: 0.,
        greeting: false,
    };
    let panel = Panel {
        key: PanelKey {
            id: NPC,
            token: 21,
            revision: 2,
        },
        faction: 1,
        scores: Scores {
            generation: 1,
            valley_aid: 0,
            road_crew: 0,
        },
        stock: Supplies {
            planks: 0,
            berries: 0,
            drinks: 0,
            rations: 0,
            bandages: 8,
            scrap: 0,
        },
        created_at: 0,
        tick: 0,
        serial: 1,
        phase: Phase::Active {
            opened_at: 0,
            quantity: 2,
            holder: Holder::Posted,
        },
    };
    let (ledger, _) = panel.preview_at(0).unwrap();
    f.frontier.scene = PublicScene::new(vec![], vec![row]).unwrap();
    f.frontier.notices = Notices::new(vec![Notice::from_ledger(NPC, ledger).unwrap()]).unwrap();
    view(&mut f).selection = Some(Selection::Resident(panel));
    f
}

#[test]
fn three_streams_retry_full_queue_and_keep_first_completion_across_later_frames() {
    let mut initial = community(60);
    view(&mut initial).vehicle_result = Some(result(3, None));
    view(&mut initial).receipt = Some(receipt(20));
    view(&mut initial).tracking.request_id = 6;
    let (mut s, peer, source) = open(initial);
    let generation = s.generation;
    assert_eq!(s.take_frontier_events(), FrontierEvents::default());
    let turn = first_page(&s);
    s.input(PlayerInput::default());
    let before = s.model.body;
    assert!(s.request_vehicle(source, inspect()).is_err());
    assert!(s.request_resident(source, resident()).is_err());
    assert!(s.request_page(source, turn).is_err());
    assert_eq!(s.model.body, before);
    assert!(matches!(
        peer.outgoing.try_recv(),
        Ok(ClientMessage::Input3d { seq: 1, .. })
    ));
    let v = s.request_vehicle(source, inspect()).unwrap();
    assert_eq!(peer.outgoing.try_recv().unwrap(), ClientMessage::Vehicle(v));
    let r = s.request_resident(source, resident()).unwrap();
    assert_eq!(
        peer.outgoing.try_recv().unwrap(),
        ClientMessage::Community(r)
    );
    let p = s.request_page(source, turn).unwrap();
    assert_eq!(
        peer.outgoing.try_recv().unwrap(),
        ClientMessage::Tracking(p)
    );
    assert_eq!((v.request_id, r.request_id, p.request_id), (4, 21, 7));
    assert!(s.request_vehicle(source, inspect()).is_err());
    assert!(s.request_resident(source, resident()).is_err());
    assert!(s.request_page(source, turn).is_err());
    assert!(peer.outgoing.try_recv().is_err());
    for tick in 61..=63 {
        let mut done = community(tick);
        done.snapshot.seq = 1;
        view(&mut done).vehicle_result = Some(result(4, None));
        view(&mut done).receipt = Some(receipt(21));
        view(&mut done).tracking.request_id = 7;
        peer.world(done);
    }
    s.tick();
    assert_eq!(s.generation, generation);
    assert_eq!(s.model.online().unwrap().tick(), Some(63));
    assert_eq!(s.model.last_ack(), 1);
    assert!(s.model.pending.is_empty());
    assert_eq!(
        s.take_frontier_events(),
        FrontierEvents {
            vehicle: Some((v, result(4, None), VehicleEffect::Rejected)),
            resident: Some((r, receipt(21))),
            page: Some(p),
        }
    );
    assert_eq!(s.take_frontier_events(), FrontierEvents::default());
    assert!(s.request_page(source, turn).is_err());
    assert!(peer.outgoing.try_recv().is_err());
}

#[test]
fn repeated_welcome_and_retired_transport_never_relabel_old_clicks_or_events() {
    let (mut s, peer, first) = open(community(10));
    let turn = first_page(&s);
    let old = s.generation;
    s.request_vehicle(first, inspect()).unwrap();
    peer.outgoing.try_recv().unwrap();
    let mut done = community(11);
    view(&mut done).vehicle_result = Some(result(1, None));
    peer.world(done);
    peer.welcome();
    peer.world(community(1));
    s.tick();
    let second = s.frontier_source().unwrap();
    assert!(second > first && s.generation > old);
    assert_eq!(s.take_frontier_events(), FrontierEvents::default());
    assert_eq!(s.request_vehicle(first, inspect()), Err(SubmitError::Stale));
    assert_eq!(
        s.request_resident(first, resident()),
        Err(SubmitError::Stale)
    );
    assert_eq!(s.request_page(first, turn), Err(SubmitError::Stale));
    assert!(peer.outgoing.try_recv().is_err());
    s.request_page(second, first_page(&s)).unwrap();
    peer.outgoing.try_recv().unwrap();
    let mut echo = community(2);
    view(&mut echo).tracking.request_id = 1;
    peer.world(echo);
    s.tick();
    peer.world(community(3));
    peer.push(fixture::login()[0].clone());
    s.disconnect();
    assert!(peer.closed() && s.shutdown_pending());
    assert_eq!(s.frontier_source(), None);
    assert_eq!(s.take_frontier_events(), FrontierEvents::default());
    let new = Peer::attach(&mut s);
    new.welcome();
    new.world(community(77));
    s.tick();
    assert!(s.frontier_source().unwrap() > second);
    assert_eq!(s.model.online().unwrap().tick(), Some(77));
    assert_eq!(s.request_page(second, turn), Err(SubmitError::Stale));
    assert!(new.outgoing.try_recv().is_err());
    assert_eq!(peer.remaining(), 2);
}

#[test]
fn first_failure_stops_this_batch_and_next_tick_cannot_poll_retired_queue() {
    for failure in [0, 1, 2, 3] {
        let mut s = Session::default();
        let peer = Peer::attach(&mut s);
        let reason = match failure {
            0 => {
                peer.world(frame(1, snapshot(1)));
                "Welcome3d"
            }
            1 => {
                peer.push(ServerMessage::Welcome3d {
                    player_id: 0,
                    rotation: [0.; 2],
                    seed: 0,
                });
                "登录失败"
            }
            2 => {
                peer.login(&mut s);
                peer.world(frame(1, snapshot(1)));
                "Order"
            }
            _ => {
                peer.login(&mut s);
                peer.push(ServerMessage::Error {
                    code: 1,
                    text: "version mismatch".into(),
                });
                "version mismatch"
            }
        };
        peer.push(fixture::login()[0].clone());
        s.tick();
        s.tick();
        assert!(peer.closed() && !s.connected());
        assert_eq!(peer.remaining(), 1);
        assert!(s.status.contains(reason), "Unexpected disconnect reason");
        assert!(s.model.online().is_none() && !s.model.ready);
    }
}

#[test]
fn poll_budget_preserves_order_and_does_not_promote_aux_to_a_frame() {
    let (mut s, peer, _) = open(frame(10, snapshot(1)));
    for seq in 0..256 {
        peer.push(ServerMessage::Pong { seq });
    }
    peer.world(frame(11, snapshot(1)));
    s.tick();
    assert_eq!(peer.remaining(), 1);
    assert_eq!(s.model.online().unwrap().tick(), Some(10));
    s.tick();
    assert_eq!(s.model.online().unwrap().tick(), Some(11));
}

fn car(
    tick: u64,
    seq: u32,
    revision: u64,
    seated: bool,
    echo: Option<VehicleResult>,
) -> WorldFrame {
    let mut f = frame(tick, snapshot(1));
    f.snapshot.seq = seq;
    let row = VehicleSnapshot {
        target: VehicleTarget { id: CAR, revision },
        anchor: [8., 4., 9.],
        yaw: 0.,
        speed_mm_s: 0,
        durability: [Some(100); 5],
        fuel_millijoules: 2_000_000,
        driver: seated.then_some(Driver {
            player_id: ME,
            yaw: 0.,
            pitch: 0.,
        }),
    };
    if seated {
        let position = VehiclePose::new(row.anchor, row.yaw).unwrap().driver_feet();
        f.snapshot.body = Body {
            position,
            grounded: false,
            velocity: [0.; 3],
        };
        f.snapshot.actors[0].position = position;
    } else {
        view(&mut f).selection = Some(Selection::Vehicle(Box::new(VehicleCargo {
            target: row.target,
            slots: Some(std::array::from_fn(|_| None)),
        })));
    }
    view(&mut f).vehicle_result = echo;
    f.frontier.scene = PublicScene::new(vec![row], vec![]).unwrap();
    f
}

fn board(revision: u64) -> VehicleClick {
    vehicle(VehicleAction::Board {
        target: VehicleTarget { id: CAR, revision },
    })
}

fn forward() -> PlayerInput {
    PlayerInput {
        forward: 1.,
        ..Default::default()
    }
}

fn sent(peer: &Peer, expected: u32) {
    assert!(matches!(peer.outgoing.try_recv(),Ok(ClientMessage::Input3d{seq,..}) if seq==expected));
}

#[test]
fn waiting_does_not_sample_actions_or_bank_time_and_only_confirmed_switches_reset() {
    let (mut s, peer, source) = open(car(20, 0, 7, false, None));
    let mut movement = Movement::default();
    let generation = s.generation;
    let motion = s.motion_revision;
    assert!(s.request_vehicle(source, board(6)).is_err());
    movement.advance(&mut s, DT, forward);
    sent(&peer, 1);
    movement.advance(&mut s, DT * 1.75, forward);
    assert!(s.request_vehicle(source, board(7)).is_err());
    assert!(!s.input_paused());
    sent(&peer, 2);
    let request = s.request_vehicle(source, board(7)).unwrap();
    assert_eq!(request.request_id, 1);
    assert_eq!(
        peer.outgoing.try_recv().unwrap(),
        ClientMessage::Vehicle(request)
    );
    peer.world(car(21, 1, 7, false, None));
    s.tick();
    assert!(s.input_paused());
    assert_eq!(s.model.pending.len(), 1);
    assert!(s.model.body.position[2] < s.model.authoritative_body().position[2]);
    let walked = s.model.body;
    s.input(forward());
    movement.advance(&mut s, 10., || panic!("must retain one-shot inputs"));
    assert!(peer.outgoing.try_recv().is_err());
    assert_eq!(s.model.body, walked);
    peer.world(car(22, 1, 7, false, Some(result(1, None))));
    s.tick();
    assert_eq!(s.motion_revision, motion);
    assert_eq!(s.model.body, walked);
    assert_eq!(
        s.take_frontier_events().vehicle.unwrap().2,
        VehicleEffect::Rejected
    );
    movement.advance(&mut s, DT * 0.5, || panic!("banked time"));
    movement.advance(&mut s, DT * 0.5, forward);
    sent(&peer, 3);
    assert_eq!(s.request_vehicle(source, board(7)).unwrap().request_id, 2);
    peer.outgoing.try_recv().unwrap();
    peer.world(car(23, 1, 8, true, Some(result(2, Some(8)))));
    s.tick();
    movement.sync(&s);
    assert_eq!(movement.position(), s.model.body.position);
    assert_eq!(s.motion_revision, motion + 1);
    assert_eq!(
        s.take_frontier_events().vehicle.unwrap().2,
        VehicleEffect::Boarded(CAR)
    );
    assert!(s.model.pending.is_empty());
    assert_eq!(s.model.last_ack(), 1);
    assert!(s.model.online().unwrap().prediction().is_some());
    movement.advance(&mut s, DT, forward);
    sent(&peer, 4);
    let driven = s.model.body;
    let leave = vehicle(VehicleAction::Leave { id: CAR });
    assert_eq!(s.request_vehicle(source, leave).unwrap().request_id, 3);
    peer.outgoing.try_recv().unwrap();
    movement.advance(&mut s, 0.1, || panic!("leave pending"));
    peer.world(car(24, 1, 8, true, Some(result(3, None))));
    s.tick();
    assert_eq!(s.model.body, driven);
    assert_eq!(s.model.pending.len(), 1);
    assert_eq!(s.motion_revision, motion + 1);
    assert_eq!(
        s.take_frontier_events().vehicle.unwrap().2,
        VehicleEffect::Rejected
    );
    assert_eq!(s.request_vehicle(source, leave).unwrap().request_id, 4);
    peer.outgoing.try_recv().unwrap();
    peer.world(car(25, 1, 9, false, Some(result(4, Some(9)))));
    s.tick();
    assert_eq!(
        s.take_frontier_events().vehicle.unwrap().2,
        VehicleEffect::Left(CAR)
    );
    assert_eq!(s.motion_revision, motion + 2);
    assert_eq!(s.generation, generation);
    assert!(s.model.pending.is_empty());
    assert_eq!(s.model.last_ack(), 1);
    movement.advance(&mut s, DT, forward);
    sent(&peer, 5);
}

#[test]
fn wrong_echo_and_late_ground_failure_publish_neither_ack_nor_notification() {
    for wrong_echo in [false, true] {
        let (mut s, peer, source) = open(car(12, 0, 7, false, None));
        s.input(forward());
        sent(&peer, 1);
        s.request_vehicle(source, board(7)).unwrap();
        let mut bad = car(
            13,
            1,
            8,
            true,
            Some(result(if wrong_echo { 2 } else { 1 }, Some(8))),
        );
        if !wrong_echo {
            bad.snapshot.items = rows(1);
        }
        peer.world(bad);
        peer.world(frame(14, snapshot(1)));
        s.tick();
        assert!(peer.closed() && !s.connected());
        assert!(
            s.status
                .contains(if wrong_echo { "Vehicle" } else { "Ground" }),
            "Unexpected rejection for wrong_echo={wrong_echo}"
        );
        assert_eq!(peer.remaining(), 1);
        assert!(s.model.ground_items().is_empty());
        assert_eq!(s.model.last_ack(), 0);
        assert_eq!(s.take_frontier_events(), FrontierEvents::default());
        assert!(!s.input_paused());
    }
}

#[test]
fn death_and_successor_expire_events_and_clicks_without_replacing_the_connection() {
    let (mut s, peer, source) = open(community(1));
    let generation = s.generation;
    let old = first_page(&s);
    s.request_page(source, old).unwrap();
    peer.outgoing.try_recv().unwrap();
    let mut echo = community(2);
    view(&mut echo).tracking.request_id = 1;
    peer.world(echo);
    peer.world(frame(3, dead(snapshot(1))));
    s.tick();
    assert!(s.model.dead());
    assert_eq!(s.take_frontier_events(), FrontierEvents::default());
    assert!(s.request_vehicle(source, inspect()).is_err());
    assert!(s.model.online().unwrap().private().is_none());
    peer.world(frame(4, snapshot(2)));
    s.tick();
    assert_eq!(s.frontier_source(), Some(source));
    assert_eq!(s.generation, generation);
    assert_eq!(s.life_generation(), 2);
    assert!(s.request_page(source, old).is_err());
    assert!(s.request_resident(source, resident()).is_err());
    assert_eq!(
        s.request_vehicle(source, inspect()),
        Err(SubmitError::Stale)
    );
    assert!(peer.outgoing.try_recv().is_err());
    assert_eq!(
        s.request_page(source, first_page(&s)).unwrap().generation,
        2
    );
}

fn rows(total: usize) -> Vec<GroundItem3d> {
    (0..total)
        .map(|i| GroundItem3d {
            id: i as u32 + 1,
            position: [2., 4., 6.],
            item_id: FIELD_SUPPLIES.into(),
            instance: None,
        })
        .collect()
}

#[test]
fn two_ground_pages_wait_for_the_frame_and_missing_tail_disconnects() {
    let total = PAGE_SIZE + 2;
    let items = rows(total);
    for complete in [false, true] {
        let mut s = Session::default();
        let peer = Peer::attach(&mut s);
        peer.welcome();
        for offset in [0, PAGE_SIZE] {
            if offset != 0 && !complete {
                break;
            }
            peer.push(ServerMessage::GroundPage(
                GroundPage::from_slice(ME, 90, &items, offset).unwrap(),
            ));
            s.tick();
            assert!(!s.model.ready && s.model.ground_items().is_empty());
            assert_eq!(s.model.online().unwrap().tick(), None);
        }
        let mut first = frame(90, snapshot(1));
        first.ground = GroundUpdate::Paged { total };
        peer.world(first);
        let mut next = frame(91, snapshot(1));
        next.ground = GroundUpdate::Delta {
            base_tick: 90,
            before: total,
            removed: vec![],
        };
        peer.world(next);
        s.tick();
        if complete {
            assert!(
                s.model.ready,
                "Session check failed at ack {}",
                s.model.last_ack()
            );
            assert_eq!(s.model.ground_items(), items.as_slice());
            assert!(s.model.items.is_empty());
            assert_eq!(s.model.online().unwrap().ground_changed_at(), Some(90));
            assert_eq!(s.model.online().unwrap().tick(), Some(91));
        } else {
            assert!(peer.closed() && !s.connected());
            assert!(
                s.status.contains("Incomplete"),
                "Unexpected disconnect reason"
            );
            assert_eq!(peer.remaining(), 1);
            assert!(s.model.ground_items().is_empty());
        }
    }
}

#[test]
fn sandbox_and_offline_demo_do_not_expose_survival_streams() {
    let mut s = Session::default();
    let peer = Peer::attach(&mut s);
    let [welcome, _, items, _] = fixture::login();
    peer.push(welcome);
    peer.push(ServerMessage::ClockSync {
        mode: GameMode::Sandbox,
        clock: Default::default(),
    });
    peer.push(items);
    for msg in fixture::chunks([0, 0], 3) {
        peer.push(msg);
    }
    let mut state = snapshot(1);
    state.survival = None;
    peer.world(frame(1, state));
    s.tick();
    let source = s.frontier_source().unwrap();
    assert!(s.model.ready);
    assert_eq!(
        s.request_vehicle(source, inspect()),
        Err(SubmitError::Unavailable)
    );
    s.input(forward());
    sent(&peer, 1);
    s.load_demo();
    assert!(peer.closed() && s.demo() && s.model.ready);
    assert!(s.model.online().is_none() && s.frontier_source().is_none());
    assert_eq!(s.model.ground_items().len(), 1);
    assert_eq!(
        s.request_resident(source, resident()),
        Err(SubmitError::Unavailable)
    );
    let before = s.model.body;
    s.input(forward());
    assert_ne!(s.model.body, before);
}

#[test]
fn placement_and_actor_mesh_share_only_the_adopted_ground_slice() {
    let mut state = snapshot(1);
    state.inventory.slots[0] = Some(InventoryEntry {
        item_id: PIPE_ITEM.into(),
        quantity: 1,
        instance: None,
    });
    state.items = rows(1);
    state.items[0].position = [5.5, 4., 6.5];
    let (mut s, peer, _) = open(frame(1, state.clone()));
    let pitch = (-exa_simulation::EYE_HEIGHT).atan2(2.5);
    assert!(s.model.items.is_empty());
    assert!(
        s.equipment_preview(0., pitch).unwrap().1 == "请先拾取地面物品",
        "Expected the ground pickup requirement"
    );
    assert!(!crate::presentation::actors(&s.model).vertices.is_empty());
    state.items.clear();
    peer.world(frame(2, state));
    s.tick();
    assert!(s.model.ready);
    assert_eq!(s.equipment_preview(0., pitch).unwrap().1, "");
    assert!(crate::presentation::actors(&s.model).vertices.is_empty());
}

#[test]
fn later_clock_is_a_floor_until_the_corresponding_world_is_received() {
    let (mut s, peer, _) = open(frame(100, snapshot(1)));
    let mut clock = WorldClock::default();
    clock.advance_tick();
    peer.push(ServerMessage::ClockSync {
        mode: GameMode::Survival,
        clock,
    });
    s.tick();
    assert_eq!(
        s.model.calendar,
        Some((GameMode::Survival, WorldClock::default()))
    );
    let mut next = frame(101, snapshot(1));
    next.frontier.clock = clock;
    view(&mut next).elapsed_ticks = clock.elapsed_ticks();
    peer.world(next);
    s.tick();
    assert_eq!(s.model.calendar, Some((GameMode::Survival, clock)));
    peer.world(frame(102, snapshot(1)));
    s.tick();
    assert!(
        peer.closed() && s.status.contains("Clock"),
        "Unexpected disconnect reason"
    );
}
