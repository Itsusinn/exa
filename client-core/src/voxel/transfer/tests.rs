use super::*;
use crate::voxel::inputs;
use exa_protocol::{
    community::Scores,
    frontier::{frame::FrontierSnapshot, notices::Notices, private::TrackingPage, PublicScene},
    vehicle::{Driver, VehicleCargo, VehicleSnapshot},
    Actor3d, Body, CharacterLife, DeathCause,
    GameMode::Survival,
    ItemRegistry, Snapshot3d, SurvivalSnapshot, WorldClock,
};
use exa_simulation::vehicle::VehiclePose;
use VehicleAction::*;

mod queue;

const ME: u32 = 1;
const OTHER: u32 = 2;
const LIFE: u32 = 7;
const CAR: u64 = 11;
const TARGET: VehicleTarget = VehicleTarget {
    id: CAR,
    revision: 7,
};
const BOARD: VehicleAction = Board { target: TARGET };
const LEAVE: VehicleAction = Leave { id: CAR };
const VIEW: [f32; 2] = [0.7, -0.25];

// Build a real catalog through protocol exports only. VehiclePart is in model,
// which client-core deliberately does not depend on directly.
fn catalog() -> ItemRegistry {
    use exa_protocol::{
        inventory_block, EquipmentKind, ItemDefinition, ItemKind, UseEffect, AIR, BANDAGE, BERRIES,
        BLOCK_IDS, CROWBAR, DRINK, FIELD_SUPPLIES, ITEM_STACK_LIMIT, RATION, WATER,
    };
    let item = |id: &str, kind| ItemDefinition {
        id: id.into(),
        name: id.into(),
        kind,
        legacy_name: None,
        stack_limit: ITEM_STACK_LIMIT,
        mass_g: None,
        volume_ml: None,
        durability_max: None,
        effect: None,
    };
    let mut items = vec![
        item(FIELD_SUPPLIES, ItemKind::Supply),
        item(BANDAGE, ItemKind::Supply),
        ItemDefinition {
            stack_limit: 1,
            durability_max: Some(60),
            ..item(CROWBAR, ItemKind::Tool)
        },
    ];
    for (index, key) in BLOCK_IDS.into_iter().enumerate() {
        let block = index as u8;
        if !matches!(block, AIR | WATER) && inventory_block(block) == block {
            items.push(item(
                &key.replace("game:", "exa:"),
                ItemKind::Block(key.into()),
            ));
        }
    }
    for kind in EquipmentKind::ALL {
        items.push(item(kind.item_id(), ItemKind::Equipment(kind)));
    }
    for part in ["frame", "axle", "seat", "engine", "cargo_box"] {
        items.push(item(&format!("exa:vehicle/{part}"), ItemKind::Supply));
    }
    for id in [RATION, BERRIES, DRINK] {
        items.push(ItemDefinition {
            effect: Some(if id == DRINK {
                UseEffect::Water(1)
            } else {
                UseEffect::Food(1)
            }),
            ..item(id, ItemKind::Supply)
        });
    }
    ItemRegistry::try_from(items).unwrap()
}

fn car(revision: u64, driver: Option<u32>) -> VehicleSnapshot {
    VehicleSnapshot {
        target: VehicleTarget { id: CAR, revision },
        anchor: [8., 4., 9.],
        yaw: 0.,
        speed_mm_s: 0,
        durability: [Some(100), Some(100), Some(100), None, None],
        fuel_millijoules: 0,
        driver: driver.map(|player_id| Driver {
            player_id,
            yaw: 0.,
            pitch: 0.,
        }),
    }
}

fn reply(request_id: u64, success: bool, id: Option<u64>, revision: Option<u64>) -> VehicleResult {
    VehicleResult {
        request_id,
        success,
        id,
        revision,
        message: "相同显示文字".into(),
    }
}

fn done(request: u64, revision: u64) -> VehicleResult {
    reply(request, true, Some(CAR), Some(revision))
}

struct Frame {
    world: Snapshot3d,
    private: Box<PrivateSnapshot>,
    scene: PreparedScene,
}

fn packet(
    tick: u64,
    seq: u32,
    row: Option<VehicleSnapshot>,
    result: Option<VehicleResult>,
) -> (Snapshot3d, FrontierSnapshot) {
    let mut clock = WorldClock::default();
    for _ in 0..tick {
        clock.advance_tick();
    }
    let actor = |id| {
        let position = match row {
            Some(v) if v.driver.is_some_and(|d| d.player_id == id) => {
                VehiclePose::new(v.anchor, v.yaw).unwrap().driver_feet()
            }
            _ if id == ME => [5.5, 4., 9.],
            _ => [12., 4., 9.],
        };
        Actor3d {
            id,
            position,
            kind: 0,
            yaw: 0.,
            hp: 100,
            max_hp: 100,
        }
    };
    let walking = row.and_then(|v| v.driver).is_none_or(|d| d.player_id != ME);
    let world = Snapshot3d {
        seq,
        survival: Some(Box::new(SurvivalSnapshot {
            life: CharacterLife {
                generation: LIFE,
                died_at: None,
            },
            death_cause: None,
            craft: None,
            utility: None,
            needs: Default::default(),
            remains: vec![],
        })),
        body: Body {
            position: actor(ME).position,
            grounded: walking,
            ..Default::default()
        },
        flying: false,
        actors: vec![actor(ME), actor(OTHER)],
        items: vec![],
        hp: 100,
        inventory: Default::default(),
        log: vec![],
        container: None,
        container_error: String::new(),
    };
    let view = PrivateSnapshot {
        player_id: ME,
        generation: LIFE,
        elapsed_ticks: clock.elapsed_ticks(),
        scores: Scores {
            generation: LIFE,
            valley_aid: 0,
            road_crew: 0,
        },
        tracking: TrackingPage::default(),
        selection: row.filter(|v| v.driver.is_none()).map(|v| {
            Selection::Vehicle(Box::new(VehicleCargo {
                target: v.target,
                slots: None,
            }))
        }),
        receipt: None,
        vehicle_result: result,
    };
    (
        world,
        FrontierSnapshot {
            tick,
            clock,
            scene: PublicScene::new(row.into_iter().collect(), vec![]).unwrap(),
            notices: Notices::new(vec![]).unwrap(),
            private: Some(Box::new(view)),
        },
    )
}

fn checked(world: Snapshot3d, frame: FrontierSnapshot) -> Frame {
    frame
        .validate_for(Survival, ME, &world, &catalog())
        .unwrap();
    let scene = PreparedScene::new(
        Survival,
        ME,
        world.body.position,
        &world.actors,
        frame.scene,
    )
    .unwrap();
    Frame {
        world,
        private: frame.private.unwrap(),
        scene,
    }
}

fn frame(
    tick: u64,
    seq: u32,
    row: Option<VehicleSnapshot>,
    result: Option<VehicleResult>,
) -> Frame {
    let (world, packet) = packet(tick, seq, row, result);
    checked(world, packet)
}

impl Frame {
    fn start(&self) -> Transfer {
        Transfer::new(ME, self.private.generation, &self.private, &self.scene).unwrap()
    }

    fn apply(&self, stream: &mut Transfer) -> Effect {
        let next = stream.prepare(&self.private, &self.scene).unwrap();
        let effect = next.effect();
        next.adopt();
        effect
    }

    fn error(&self, stream: &mut Transfer) -> FrameError {
        stream.prepare(&self.private, &self.scene).unwrap_err()
    }
}

fn walking() -> Transfer {
    frame(1, 0, Some(car(7, None)), None).start()
}

fn send(stream: &mut Transfer, action: VehicleAction) -> VehicleRequest {
    stream.submit(action, VIEW, Ok).unwrap()
}

#[test]
fn maintenance_shares_one_slot_and_correlates_business_results_without_a_live_selection() {
    let place = PlaceFrame {
        ground: [8, 3, 9],
        source: 1,
        inventory_revision: 2,
    };
    let operate = |operation| Operate {
        target: TARGET,
        inventory_revision: 2,
        operation,
    };
    let recover = operate(VehicleOperation::RecoverFrame);
    let fuel = operate(VehicleOperation::LoadFuel { source: 3 });
    let inspect = Inspect { id: CAR };
    let mut s = walking();
    for (index, (action, success, id, revision)) in [
        (inspect, true, Some(CAR), Some(7)),
        (fuel, true, Some(CAR), Some(8)),
        (recover, true, Some(CAR), None),
        (place, true, Some(12), Some(1)),
        (Close, true, None, None),
        (inspect, false, Some(CAR), None),
        (place, false, None, None),
        (fuel, false, Some(CAR), None),
        (recover, false, Some(CAR), None),
    ]
    .into_iter()
    .enumerate()
    {
        let number = index as u64 + 1;
        assert_eq!(send(&mut s, action).request_id, number);
        assert!(s.allows_input());
        for other in [BOARD, LEAVE, inspect, Close, fuel, place] {
            assert_eq!(s.submit(other, VIEW, Ok), Err(SubmitError::Busy));
        }
        let result = reply(number, success, id, revision);
        let observed = frame(number + 1, 0, None, Some(result));
        assert_eq!(
            observed.apply(&mut s),
            if success {
                Effect::Completed
            } else {
                Effect::Rejected
            }
        );
        assert!(s.pending().is_none() && s.allows_input());
    }
}

#[test]
fn invalid_business_receipts_do_not_free_the_slot() {
    let place = PlaceFrame {
        ground: [8, 3, 9],
        source: 1,
        inventory_revision: 0,
    };
    let operate = |operation| Operate {
        target: TARGET,
        inventory_revision: 0,
        operation,
    };
    for (action, result) in [
        (Close, reply(1, false, None, None)),
        (Close, reply(1, true, Some(CAR), None)),
        (place, done(1, 2)),
        (place, reply(1, false, Some(CAR), None)),
        (Inspect { id: CAR }, reply(1, true, Some(CAR), None)),
        (Inspect { id: CAR }, reply(1, false, Some(12), None)),
        (operate(VehicleOperation::RecoverFrame), done(1, 8)),
        (
            operate(VehicleOperation::LoadFuel { source: 0 }),
            done(1, 7),
        ),
        (BOARD, reply(1, false, None, None)),
        (BOARD, reply(1, false, Some(CAR), Some(7))),
    ] {
        let mut s = walking();
        let request = send(&mut s, action);
        assert_eq!(
            frame(2, 0, None, Some(result)).error(&mut s),
            FrameError::ConflictingResult(1)
        );
        assert_eq!(s.pending(), Some(&request));
    }
}

#[test]
fn tracking_number_cannot_acknowledge_or_unlock_a_board() {
    let mut s = walking();
    let request = send(&mut s, BOARD);
    let (world, mut frame) = packet(2, 0, None, None);
    frame.private.as_mut().unwrap().tracking.request_id = request.request_id;
    assert_eq!(checked(world, frame).apply(&mut s), Effect::Waiting);
    assert_eq!(s.pending(), Some(&request));
    assert!(!s.allows_input());
}

#[test]
fn admission_uses_the_last_adopted_selection_and_never_retargets_the_intent() {
    let mut s = walking();
    let updated = frame(2, 0, Some(car(9, None)), None);
    let current = Board {
        target: car(9, None).target,
    };
    {
        let candidate = s.prepare(&updated.private, &updated.scene).unwrap();
        assert_eq!(candidate.effect(), Effect::Unchanged);
    }
    assert_eq!(s.submit(current, VIEW, Ok), Err(SubmitError::WrongTarget));
    assert_eq!(updated.apply(&mut s), Effect::Unchanged);
    assert_eq!(s.submit(BOARD, VIEW, Ok), Err(SubmitError::WrongTarget));
    let request = send(&mut s, current);
    assert_eq!(request.action, current);
    assert_eq!(request.request_id, 1);
}

#[test]
fn send_requires_exact_selection_live_binding_valid_view_and_queue_success() {
    let mut s = walking();
    for action in [
        Board {
            target: VehicleTarget {
                revision: 8,
                ..TARGET
            },
        },
        Board {
            target: VehicleTarget { id: 12, ..TARGET },
        },
        LEAVE,
    ] {
        assert_eq!(
            s.submit(action, VIEW, |_| panic!()),
            Err::<(), _>(SubmitError::WrongTarget)
        );
    }
    assert_eq!(
        s.submit(BOARD, [f32::NAN, 0.], |_| panic!()),
        Err::<(), _>(SubmitError::Invalid)
    );
    assert_eq!(
        s.submit(Inspect { id: 0 }, VIEW, |_| panic!()),
        Err::<(), _>(SubmitError::Invalid)
    );
    for error in ["full", "closed"] {
        let owned = error.to_string();
        let failed = s.submit(BOARD, VIEW, |r| {
            assert_eq!(r.request_id, 1);
            Err::<(), _>(owned)
        });
        assert_eq!(failed, Err(SubmitError::Transport(error.into())));
        assert!(s.allows_input() && s.pending().is_none() && s.driving().is_none());
    }
    let r = send(&mut s, BOARD);
    assert_eq!(
        r,
        VehicleRequest {
            player_id: ME,
            generation: LIFE,
            request_id: 1,
            yaw: VIEW[0],
            pitch: VIEW[1],
            action: BOARD
        }
    );
    assert_eq!(s.pending(), Some(&r));
    assert!(!s.allows_input());
    assert_eq!(s.driving(), None);
    assert_eq!(
        s.submit(Close, VIEW, |_| panic!()),
        Err::<(), _>(SubmitError::Busy)
    );

    let mut absent = frame(1, 0, None, None).start();
    assert_eq!(
        absent.submit(BOARD, VIEW, Ok),
        Err(SubmitError::WrongTarget)
    );
    let mut seated = frame(1, 0, Some(car(8, Some(ME))), None).start();
    for action in [BOARD, Leave { id: 12 }] {
        assert_eq!(
            seated.submit(action, VIEW, Ok),
            Err(SubmitError::WrongTarget)
        );
    }
}

#[test]
fn only_matching_private_receipt_and_seat_can_switch_once() {
    let mut s = frame(1, 0, Some(car(7, None)), Some(done(4, 7))).start();
    let request = send(&mut s, BOARD);
    assert_eq!(request.request_id, 5);
    let repeat = frame(2, 0, Some(car(7, None)), Some(done(4, 7)));
    assert_eq!(repeat.apply(&mut s), Effect::Waiting);
    assert_eq!(frame(3, 0, None, None).apply(&mut s), Effect::Waiting);
    let mine = Some(car(9, Some(ME)));
    for (row, result, error) in [
        (mine, None, FrameError::Binding),
        (mine, Some(done(4, 7)), FrameError::Binding),
        (mine, Some(done(3, 7)), FrameError::UnexpectedRequest(3)),
        (mine, Some(done(6, 8)), FrameError::UnexpectedRequest(6)),
        (mine, Some(done(4, 8)), FrameError::ConflictingResult(4)),
        (mine, Some(done(5, 9)), FrameError::ConflictingResult(5)),
        (
            mine,
            Some(reply(5, true, Some(12), Some(8))),
            FrameError::ConflictingResult(5),
        ),
        (
            mine,
            Some(reply(5, false, Some(CAR), None)),
            FrameError::Binding,
        ),
        (
            Some(car(8, Some(OTHER))),
            Some(done(5, 8)),
            FrameError::Binding,
        ),
        (None, Some(done(5, 8)), FrameError::Binding),
        (
            Some(VehicleSnapshot {
                target: VehicleTarget {
                    id: 12,
                    revision: 8,
                },
                ..car(8, Some(ME))
            }),
            Some(done(5, 8)),
            FrameError::Binding,
        ),
    ] {
        assert_eq!(frame(4, 0, row, result).error(&mut s), error);
        assert_eq!(s.pending(), Some(&request));
        assert!(!s.allows_input());
    }
    let success = frame(4, 0, mine, Some(done(5, 8)));
    {
        let candidate = s.prepare(&success.private, &success.scene).unwrap();
        assert_eq!(candidate.effect(), Effect::Boarded(CAR));
        // Another part of this frame failed. Discard everything.
    }
    assert_eq!(s.pending(), Some(&request));
    assert_eq!(s.driving(), None);
    assert_eq!(success.apply(&mut s), Effect::Boarded(CAR));
    assert!(s.allows_input());
    assert_eq!(success.apply(&mut s), Effect::Unchanged);
    let mut echoed = done(5, 8);
    echoed.message = "下车失败".into();
    let moved = frame(5, 1, Some(car(12, Some(ME))), Some(echoed));
    assert_eq!(moved.apply(&mut s), Effect::Unchanged);
    assert_eq!(s.driving().unwrap().revision, 12);
    assert_eq!(frame(6, 1, None, None).error(&mut s), FrameError::Binding);
    assert_eq!(
        frame(6, 1, mine, Some(done(5, 9))).error(&mut s),
        FrameError::ConflictingResult(5)
    );
    assert_eq!(
        frame(6, 1, mine, Some(done(6, 9))).error(&mut s),
        FrameError::UnexpectedRequest(6)
    );
}

#[test]
fn missing_echo_preserves_the_last_success_or_rejection_and_cannot_mask_a_conflict() {
    for success in [true, false] {
        let mut s = walking();
        let inspect = send(&mut s, Inspect { id: CAR });
        let last = reply(inspect.request_id, success, Some(CAR), success.then_some(7));
        let observed = frame(2, 0, Some(car(7, None)), Some(last.clone()));
        assert_eq!(
            observed.apply(&mut s),
            if success {
                Effect::Completed
            } else {
                Effect::Rejected
            }
        );

        // Model omission of just the result field. This passes frame
        // validation but is not a new ACK and cannot reset the watermark.
        assert_eq!(
            frame(3, 0, Some(car(7, None)), Some(last.clone())).apply(&mut s),
            Effect::Unchanged
        );
        assert_eq!(
            frame(4, 0, Some(car(7, None)), None).apply(&mut s),
            Effect::Unchanged
        );
        let changed = reply(1, !success, Some(CAR), (!success).then_some(7));
        assert_eq!(
            frame(5, 0, None, Some(changed.clone())).error(&mut s),
            FrameError::ConflictingResult(1)
        );
        let board = send(&mut s, BOARD);
        assert_eq!(board.request_id, 2);
        assert_eq!(
            frame(6, 0, Some(car(7, None)), None).apply(&mut s),
            Effect::Waiting
        );
        assert_eq!(
            frame(7, 0, None, Some(changed)).error(&mut s),
            FrameError::ConflictingResult(1)
        );
        assert_eq!(
            frame(8, 0, Some(car(7, None)), Some(last)).apply(&mut s),
            Effect::Waiting
        );
        let seated = Some(car(8, Some(ME)));
        assert_eq!(frame(9, 0, seated, None).error(&mut s), FrameError::Binding);
        assert_eq!(s.pending(), Some(&board));
        assert!(!s.allows_input());
        assert_eq!(s.driving(), None);
        assert_eq!(
            frame(10, 0, seated, Some(done(2, 8))).apply(&mut s),
            Effect::Boarded(CAR)
        );
        assert_eq!(frame(11, 0, seated, None).apply(&mut s), Effect::Unchanged);
        assert_eq!(
            frame(12, 0, seated, Some(done(2, 8))).apply(&mut s),
            Effect::Unchanged
        );
        assert_eq!(send(&mut s, LEAVE).request_id, 3);
    }
}

#[test]
fn leave_uses_latest_authoritative_revision_and_allows_takeover_or_removal() {
    for after in [None, Some(car(14, Some(OTHER))), Some(car(13, None))] {
        let mut s = frame(1, 0, Some(car(8, Some(ME))), None).start();
        send(&mut s, LEAVE);
        assert_eq!(
            frame(2, 1, Some(car(10, Some(ME))), None).apply(&mut s),
            Effect::Waiting
        );
        assert_eq!(s.driving().unwrap().revision, 10);
        for (row, result) in [
            (None, done(1, 10)),
            (None, reply(1, true, Some(12), Some(13))),
            (None, reply(1, true, Some(CAR), None)),
            (Some(car(12, None)), done(1, 13)),
            (Some(car(13, Some(OTHER))), done(1, 13)),
            (Some(car(13, Some(ME))), done(1, 13)),
            (None, reply(1, false, Some(CAR), None)),
        ] {
            assert!(matches!(
                frame(3, 1, row, Some(result)).error(&mut s),
                FrameError::ConflictingResult(1) | FrameError::Binding
            ));
            assert!(!s.allows_input());
        }
        let success = frame(3, 1, after, Some(done(1, 13)));
        assert_eq!(success.apply(&mut s), Effect::Left(CAR));
        assert_eq!(success.apply(&mut s), Effect::Unchanged);
        assert_eq!(s.driving(), None);
        assert!(s.allows_input());
    }
}

#[test]
fn final_request_and_final_leave_revision_never_wrap() {
    let mut s = frame(
        1,
        0,
        Some(car(MAX - 1, Some(ME))),
        Some(done(MAX - 1, MAX - 2)),
    )
    .start();
    assert_eq!(send(&mut s, LEAVE).request_id, MAX);
    let last = frame(2, 0, Some(car(MAX, None)), Some(done(MAX, MAX)));
    assert_eq!(last.apply(&mut s), Effect::Left(CAR));
    assert_eq!(frame(3, 0, None, None).apply(&mut s), Effect::Unchanged);
    assert_eq!(s.submit(Close, VIEW, Ok), Err(SubmitError::Exhausted));
    assert_eq!(
        last.start().submit(Close, VIEW, Ok),
        Err(SubmitError::Exhausted)
    );
}

#[test]
fn life_and_connection_are_independent_of_public_player_ids() {
    let mut s = walking();
    send(&mut s, BOARD);
    let (mut world, mut next) = packet(2, 0, Some(car(8, Some(ME))), Some(done(1, 8)));
    world.survival.as_mut().unwrap().life.generation += 1;
    let private = next.private.as_mut().unwrap();
    private.generation += 1;
    private.scores.generation += 1;
    let successor = checked(world, next);
    assert_eq!(successor.error(&mut s), FrameError::Recipient);
    let wrong_scene = PreparedScene::new(
        Survival,
        OTHER,
        successor.world.actors[1].position,
        &successor.world.actors,
        successor.scene.rows().clone(),
    )
    .unwrap();
    assert_eq!(
        Transfer::new(ME, LIFE + 1, &successor.private, &wrong_scene).unwrap_err(),
        FrameError::Recipient
    );
    assert_eq!(
        Transfer::new(OTHER, LIFE + 1, &successor.private, &wrong_scene).unwrap_err(),
        FrameError::Recipient
    );
    assert!(!s.allows_input());

    let (mut world, mut death) = packet(3, 0, None, None);
    death.private = None;
    assert!(death
        .validate_for(Survival, ME, &world, &catalog())
        .is_err());
    world.hp = 0;
    world.actors.remove(0);
    let owner = world.survival.as_mut().unwrap();
    owner.life.died_at = Some(death.clock);
    owner.death_cause = Some(DeathCause::Unknown);
    death
        .validate_for(Survival, ME, &world, &catalog())
        .unwrap();
    // The owner discards the stream on death and again on disconnect.
    let mut slot = Some(s);
    assert!(slot.take().unwrap().pending().is_some());
    let mut fresh = successor.start();
    assert!(fresh.allows_input());
    assert_eq!(send(&mut fresh, LEAVE).generation, LIFE + 1);
    let mut reconnected = frame(4, 0, Some(car(9, Some(ME))), None).start();
    assert_eq!(reconnected.driving().unwrap().id, CAR);
    assert_eq!(send(&mut reconnected, LEAVE).request_id, 1);
}
