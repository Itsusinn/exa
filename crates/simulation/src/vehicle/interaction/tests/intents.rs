use super::*;
use exa_model::vehicle::VehicleSlot;
use VehicleAction::{Board, Close, Inspect, Leave, Operate};
use VehicleOperation::*;

const TARGET: VehicleTarget = VehicleTarget {
    id: (1 << 53) + 1,
    revision: i64::MAX as u64 - 4,
};

fn current() -> (VehicleTarget, VehiclePose) {
    (TARGET, VehiclePose::new(CENTER, 0.).unwrap())
}

fn operate(operation: VehicleOperation) -> VehicleRequest {
    request(Operate {
        target: TARGET,
        inventory_revision: BAG,
        operation,
    })
}

#[test]
fn exact_service_intents_for_every_mount_and_confirmed_balance() {
    let map = road();
    let check = |operation, expected| {
        let req = operate(operation);
        assert_eq!(
            local(&map).resolve_vehicle(FEET, &req, Some(current())),
            Ok(Intent::Service {
                site: Site::Existing(TARGET),
                request: expected,
                inventory_revision: BAG,
            })
        );
    };
    check(RecoverFrame, ServiceRequest::RecoverFrame);
    for mount in VehicleSlot::ALL {
        check(
            Install { mount, source: 35 },
            ServiceRequest::Install { mount, source: 35 },
        );
        check(Remove { mount }, ServiceRequest::Remove { mount });
        check(
            Repair { mount, source: 10 },
            ServiceRequest::Repair { mount, source: 10 },
        );
    }
    check(
        LoadFuel { source: 0 },
        ServiceRequest::LoadFuel { source: 0 },
    );
    check(
        DiscardFuel {
            expected_millijoules: 59_987_655,
        },
        ServiceRequest::DiscardFuel {
            expected_millijoules: 59_987_655,
        },
    );
}

#[test]
fn cargo_retains_both_revisions_direction_slots_and_quantity() {
    let map = road();
    let check = |operation, direction, cargo_slot, quantity| {
        let req = operate(operation);
        assert_eq!(
            local(&map).resolve_vehicle(FEET, &req, Some(current())),
            Ok(Intent::Cargo {
                target: TARGET,
                request: CargoRequest {
                    inventory_revision: BAG,
                    vehicle_revision: TARGET.revision,
                    direction,
                    cargo_slot,
                    quantity,
                }
            })
        );
    };
    check(
        Deposit {
            cargo_slot: 8,
            from: 35,
            quantity: 64,
        },
        Direction::Deposit { from: 35 },
        8,
        64,
    );
    for target in [None, Some(0), Some(34)] {
        check(
            Withdraw {
                cargo_slot: 0,
                target,
                quantity: 17,
            },
            Direction::Withdraw { target },
            0,
            17,
        );
    }
}

#[test]
fn malformed_wire_intents_never_reach_geometry_or_candidates() {
    let map = Grid::unknown();
    for req in [
        VehicleRequest {
            request_id: 0,
            ..place(GROUND)
        },
        VehicleRequest {
            pitch: f32::NAN,
            ..request(Close)
        },
        VehicleRequest {
            generation: 0,
            ..request(Leave { id: TARGET.id })
        },
        operate(LoadFuel { source: 36 }),
        operate(DiscardFuel {
            expected_millijoules: 0,
        }),
        operate(Deposit {
            cargo_slot: 9,
            from: 1,
            quantity: 2,
        }),
        operate(Withdraw {
            cargo_slot: 8,
            target: None,
            quantity: 0,
        }),
    ] {
        assert_eq!(
            local(&map).resolve_vehicle(FEET, &req, None),
            Err(InteractionError::InvalidRequest)
        );
    }
}

#[test]
fn live_id_revision_and_pose_are_required_but_inspection_binds_only_id() {
    let map = road();
    let near = local(&map);
    let (_, pose) = current();
    let stale = VehicleTarget {
        revision: TARGET.revision + 1,
        ..TARGET
    };
    let other = VehicleTarget {
        id: TARGET.id + 1,
        ..TARGET
    };
    let inspect = request(Inspect { id: TARGET.id });
    for req in [
        operate(RecoverFrame),
        operate(Deposit {
            cargo_slot: 0,
            from: 1,
            quantity: 1,
        }),
        request(Board { target: TARGET }),
        inspect,
    ] {
        for snapshot in [None, Some((other, pose))] {
            assert_eq!(
                near.resolve_vehicle(FEET, &req, snapshot),
                Err(InteractionError::TargetMismatch)
            );
        }
        let moved = VehiclePose::new([2.5, 4., -0.5], 0.).unwrap();
        assert_eq!(
            near.resolve_vehicle(FEET, &req, Some((TARGET, moved))),
            Err(InteractionError::NotVisible)
        );
        let result = near.resolve_vehicle(FEET, &req, Some((stale, pose)));
        if req == inspect {
            assert_eq!(result, Ok(Intent::Inspect(stale)));
        } else {
            assert_eq!(result, Err(InteractionError::TargetMismatch));
        }
    }
}

#[test]
fn board_requires_side_access_and_sight_but_close_and_leave_need_neither() {
    let mut map = road();
    let right = [1.25, 4., -0.5];
    let board = VehicleRequest {
        yaw: -FRAC_PI_2,
        pitch: -0.5,
        ..request(Board { target: TARGET })
    };
    assert_eq!(
        local(&map).resolve_vehicle(right, &board, Some(current())),
        Ok(Intent::Board(TARGET))
    );
    assert_eq!(
        local(&map).resolve_vehicle(FEET, &request(board.action), Some(current())),
        Err(Blocked::NoExit.into())
    );
    // The cable is under the sight line but crosses the transfer corridor.
    device(&mut map, [0, 4, -1], EquipmentKind::Cable);
    let before = map.clone();
    let inspect = VehicleRequest {
        action: Inspect { id: TARGET.id },
        ..board
    };
    assert_eq!(
        local(&map).resolve_vehicle(right, &inspect, Some(current())),
        Ok(Intent::Inspect(TARGET))
    );
    assert_eq!(
        local(&map).resolve_vehicle(right, &board, Some(current())),
        Err(Blocked::Equipment.into())
    );
    assert_eq!(map, before);
    let unknown = Grid::unknown();
    for (action, expected) in [
        (Close, Intent::Close),
        (Leave { id: TARGET.id }, Intent::Leave(TARGET.id)),
    ] {
        let req = VehicleRequest {
            yaw: PI,
            ..request(action)
        };
        assert_eq!(
            local(&unknown).resolve_vehicle(right, &req, None),
            Ok(expected)
        );
    }
}

#[test]
fn selection_stops_at_reach_and_equal_or_nearer_obstacles() {
    let mut map = road();
    let req = VehicleRequest {
        pitch: 0.,
        ..request(Inspect { id: TARGET.id })
    };
    for x in -2..=0 {
        for z in -2..=0 {
            map.set([x, 4, z], ROAD_LANDING);
        }
    }
    let pose = VehiclePose::new([-0.5, 4.5, -0.5], 0.).unwrap();
    local(&map).check(pose, true).unwrap();
    let feet = [-0.5, 4., pose.bounds().max[2] + BLOCK_REACH];
    let query =
        |near: Neighborhood<'_>, feet| near.resolve_vehicle(feet, &req, Some((TARGET, pose)));
    assert_eq!(query(local(&map), feet), Ok(Intent::Inspect(TARGET)));
    let far = [feet[0], feet[1], feet[2] + 0.001];
    assert_eq!(query(local(&map), far), Err(InteractionError::NotVisible));
    for block in [WATER, 255, STONE] {
        map.set([-1, 5, 2], block);
        assert_eq!(query(local(&map), feet), Err(InteractionError::NotVisible));
    }
    map.set([-1, 5, 2], AIR);
    let actors = [[-0.5, 4., 2.]];
    assert_eq!(
        query(
            Neighborhood {
                actors: &actors,
                ..local(&map)
            },
            feet
        ),
        Err(InteractionError::NotVisible)
    );
    for center in [pose.position(), [-0.5, 4., 2.]] {
        let other = VehiclePose::new(center, 0.).unwrap();
        let cars = VehicleObstacles::new([(other, true)]).unwrap();
        assert_eq!(
            query(
                Neighborhood {
                    vehicles: cars.boxes(),
                    ..local(&map)
                },
                feet
            ),
            Err(InteractionError::NotVisible)
        );
    }
    device(&mut map, [-1, 5, 2], EquipmentKind::Cable);
    assert_eq!(query(local(&map), feet), Err(InteractionError::NotVisible));
}
