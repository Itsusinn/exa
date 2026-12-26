use super::*;
use exa_model::vehicle::{AssemblyFields, VehicleSlot, FUEL_CAPACITY_MILLIJOULES};
use exa_protocol::{ItemInstance, PlayerInput, AIR, GRAVEL, ITEM_STACK_LIMIT, STONE, WORLD_LIMIT};
use exa_simulation::vehicle::drive;

fn road() -> Grid {
    let mut map = Grid::unknown();
    let mut blocks = [AIR; 4096];
    blocks[3 * 256..4 * 256].fill(GRAVEL);
    for x in [-32, -16, 0, 16] {
        for z in [-32, -16, 0, 16] {
            assert!(map.apply_chunk([x, 0, z], &blocks));
        }
    }
    map
}

fn pose(x: f32, z: f32) -> VehiclePose {
    VehiclePose::new([x, 4., z], 0.).unwrap()
}

fn stack(id: &str, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: id.into(),
        quantity,
        instance: None,
    }
}

fn tool(n: u8) -> InventoryEntry {
    InventoryEntry {
        instance: Some(ItemInstance {
            uuid: [n; 16],
            durability: 17,
        }),
        ..stack("exa:craft/stone_knife", 1)
    }
}

fn change(
    fleet: &mut Fleet,
    map: &Grid,
    id: VehicleId,
    change: Change,
) -> Result<Receipt, FleetError> {
    let rev = fleet.get(id).unwrap().revision;
    fleet.replace(id, rev, change, map, &[])
}

fn assembled(fleet: &mut Fleet, map: &Grid, p: VehiclePose) -> VehicleId {
    let id = fleet.create(p, map, &[]).unwrap();
    for slot in VehicleSlot::ALL {
        let v = fleet.get(id).unwrap();
        let mut assembly = v.assembly;
        assembly
            .install(v.service_context(), slot, slot.part())
            .unwrap();
        change(fleet, map, id, Change::Service(assembly)).unwrap();
    }
    id
}

fn drive_step(fleet: &Fleet, map: &Grid, id: VehicleId) -> DriveStep {
    let v = fleet.get(id).unwrap();
    let center = v.state.pose.position();
    let area = CollisionBox {
        min: center.map(|n| n - 4.),
        max: center.map(|n| n + 4.),
    };
    let boxes: Vec<_> = fleet.obstacles(area, Some(id)).collect();
    let near = Neighborhood {
        map,
        actors: &[],
        vehicles: &boxes,
    };
    drive::step(
        &near,
        v.state,
        v.assembly,
        PlayerInput {
            forward: 1.,
            sprint: true,
            ..Default::default()
        },
    )
    .unwrap()
}

#[test]
fn driving_across_a_seam_reindexes_immediately_and_reopens_parked() {
    let map = road();
    let mut fleet = Fleet::default();
    let id = assembled(&mut fleet, &map, pose(-0.3, 8.));
    let v = fleet.get(id).unwrap();
    let mut assembly = v.assembly;
    let start = assembly.load_one(v.service_context(), "exa:plank").unwrap();
    assembly.impact(VehicleSlot::RearAxle, 3200).unwrap();
    change(&mut fleet, &map, id, Change::Service(assembly)).unwrap();
    change(
        &mut fleet,
        &map,
        id,
        Change::Deposit {
            slot: 8,
            item: tool(6),
        },
    )
    .unwrap();
    change(&mut fleet, &map, id, Change::Board(11)).unwrap();

    let mut spent = 0;
    let mut straddled = false;
    for _ in 0..70 {
        let step = drive_step(&fleet, &map, id);
        assert_eq!(step.stop, None);
        spent += step.spent_millijoules;
        change(&mut fleet, &map, id, Change::Drive { driver: 11, step }).unwrap();
        let b = step.state.pose.bounds();
        for x in [-1, 0] {
            assert_eq!(
                fleet.in_columns([[x, 0]]).count(),
                usize::from(b.max[2] > 0.)
            );
            assert_eq!(
                fleet.in_columns([[x, -1]]).count(),
                usize::from(b.min[2] < 0.)
            );
        }
        if b.min[2] < 0. && b.max[2] > 0. {
            straddled = true;
            assert_eq!(
                fleet
                    .in_columns([[0, 0], [-1, 0], [-1, -1], [0, -1]])
                    .count(),
                1
            );
        }
    }
    assert!(straddled && spent > 0);
    let moving = fleet.driven_by(11).unwrap();
    let p = moving.state.pose;
    assert!(p.bounds().max[2] < 0.);
    assert_eq!(moving.assembly.fuel_millijoules(), start - spent);
    assert_eq!(moving.assembly.fields().rear_axle, Some(88));
    let mut head = CollisionBox {
        min: p.position().map(|n| n - 0.01),
        max: p.position().map(|n| n + 0.01),
    };
    head.min[1] = 5.8;
    head.max[1] = 6.;
    assert_eq!(fleet.nearby(head).next(), Some(moving));
    assert_eq!(fleet.obstacles(head, None).count(), 2);
    assert_eq!(fleet.obstacles(head, Some(id)).count(), 0);

    let saved = fleet.snapshot();
    let reopened = Fleet::restore(saved.clone(), &map, |_| false).unwrap();
    assert_eq!(reopened.snapshot(), saved);
    assert_eq!(reopened.tool_owner(&[6; 16]), Some(id));
    assert_eq!(reopened.get(id).unwrap().cargo[8], Some(tool(6)));
    assert_eq!(reopened.get(id).unwrap().state, DriveState::parked(p));
    assert!(reopened.driven_by(11).is_none());
    assert_eq!(reopened.nearby(head).count(), 0);
    assert!(fleet.driven_by(11).unwrap().state.speed_mm_s() > 0);
    change(&mut fleet, &map, id, Change::Leave(11)).unwrap();
    assert_eq!(fleet.get(id).unwrap().state, DriveState::parked(p));
    assert!(fleet.driven_by(11).is_none());
    assert_eq!(fleet.nearby(head).count(), 0);
}

#[test]
fn rejected_seam_crossing_preserves_the_live_row_and_indexes_for_retry() {
    let map = road();
    let mut fleet = Fleet::default();
    let start = pose(3., 1.102);
    let id = assembled(&mut fleet, &map, start);
    change(
        &mut fleet,
        &map,
        id,
        Change::Deposit {
            slot: 4,
            item: tool(5),
        },
    )
    .unwrap();
    let boarded = change(&mut fleet, &map, id, Change::Board(11)).unwrap();
    let before = fleet.snapshot();
    let step = drive_step(&fleet, &map, id);
    assert!(start.bounds().min[2] > 0. && step.state.pose.bounds().min[2] < 0.);
    let drive = || Change::Drive { driver: 11, step };
    assert_eq!(
        fleet.replace(
            id,
            boarded.revision,
            drive(),
            &map,
            &[step.state.pose.position()]
        ),
        Err(FleetError::Blocked(Blocked::Actor))
    );
    assert_eq!(fleet.snapshot(), before);
    let row = fleet.driven_by(11).unwrap();
    assert_eq!(row.driver, Some(11));
    assert_eq!(row.state, boarded.state);
    assert_eq!(fleet.tool_owner(&[5; 16]), Some(id));
    assert_eq!(fleet.in_columns([[0, 0]]).next(), Some(row));
    assert!(fleet.in_columns([[0, -1]]).next().is_none());

    let moved = fleet
        .replace(id, boarded.revision, drive(), &map, &[])
        .unwrap();
    assert_eq!(moved.revision, boarded.revision + 1);
    assert_eq!(moved.state, step.state);
    let row = fleet.driven_by(11).unwrap();
    assert_eq!(row.state, moved.state);
    assert_eq!(row.cargo[4], Some(tool(5)));
    assert_eq!(fleet.tool_owner(&[5; 16]), Some(id));
    for z in [-1, 0] {
        assert_eq!(fleet.in_columns([[0, z]]).next(), Some(row));
    }
}

#[test]
fn a_blocked_drive_commits_impact_and_stop_together_without_losing_the_crate() {
    let mut map = road();
    let mut fleet = Fleet::default();
    let id = assembled(&mut fleet, &map, pose(5., 6.));
    let mut assembly = fleet.get(id).unwrap().assembly;
    assembly.impact(VehicleSlot::FrontAxle, 11900).unwrap();
    change(&mut fleet, &map, id, Change::Service(assembly)).unwrap();
    change(
        &mut fleet,
        &map,
        id,
        Change::Deposit {
            slot: 5,
            item: tool(3),
        },
    )
    .unwrap();
    change(&mut fleet, &map, id, Change::Board(7)).unwrap();
    map.set([5, 4, -1], STONE);
    for _ in 0..60 {
        let step = drive_step(&fleet, &map, id);
        let previous = fleet.get(id).unwrap().state;
        change(&mut fleet, &map, id, Change::Drive { driver: 7, step }).unwrap();
        if let Some(impact) = step.impact {
            assert_eq!(impact.damage, 1);
            let stopped = fleet.driven_by(7).unwrap();
            assert_eq!(stopped.state, DriveState::parked(previous.pose));
            assert_eq!(stopped.assembly.fields().front_axle, Some(0));
            assert_eq!(stopped.cargo[5], Some(tool(3)));
            change(&mut fleet, &map, id, Change::Leave(7)).unwrap();
            assert_eq!(
                change(&mut fleet, &map, id, Change::Board(7)),
                Err(FleetError::Assembly(VehicleError::Broken(
                    VehicleSlot::FrontAxle
                )))
            );
            return;
        }
    }
    panic!("expected a front axle impact");
}

#[test]
fn broken_box_keeps_slots_and_only_allows_retrieval() {
    let map = road();
    let mut fleet = Fleet::default();
    let id = assembled(&mut fleet, &map, pose(2., 2.));
    for (slot, item) in [
        (0, stack("legacy:旧零件", 7)),
        (4, stack("exa:unknown_old", 2)),
        (8, tool(9)),
    ] {
        change(&mut fleet, &map, id, Change::Deposit { slot, item }).unwrap();
    }
    let mut damaged = fleet.get(id).unwrap().assembly;
    damaged.impact(VehicleSlot::CargoBox, 13000).unwrap();
    change(&mut fleet, &map, id, Change::Service(damaged)).unwrap();
    let saved = fleet.snapshot();
    let mut fleet = Fleet::restore(saved.clone(), &map, |_| false).unwrap();
    let rev = fleet.get(id).unwrap().revision;
    assert!(fleet.recover(id, rev).is_err());
    assert_eq!(
        change(
            &mut fleet,
            &map,
            id,
            Change::Service(VehicleAssembly::default())
        ),
        Err(FleetError::Assembly(VehicleError::CargoNotEmpty))
    );
    assert_eq!(
        change(
            &mut fleet,
            &map,
            id,
            Change::Deposit {
                slot: 0,
                item: stack("legacy:旧零件", 1)
            }
        ),
        Err(FleetError::Assembly(VehicleError::Broken(
            VehicleSlot::CargoBox
        )))
    );
    assert_eq!(fleet.snapshot(), saved);
    let got = change(
        &mut fleet,
        &map,
        id,
        Change::Withdraw {
            slot: 0,
            quantity: 3,
        },
    )
    .unwrap();
    assert!(
        got.withdrawn == Some(stack("legacy:旧零件", 3)),
        "Wrong legacy cargo withdrawal"
    );
    let got = change(
        &mut fleet,
        &map,
        id,
        Change::Withdraw {
            slot: 8,
            quantity: 1,
        },
    )
    .unwrap();
    assert_eq!(got.withdrawn, Some(tool(9)));
    assert_eq!(fleet.tool_owner(&[9; 16]), None);
    let slots = &fleet.get(id).unwrap().cargo;
    assert!(
        slots[0] == Some(stack("legacy:旧零件", 4)),
        "Wrong remaining legacy cargo"
    );
    assert_eq!(slots[4], Some(stack("exa:unknown_old", 2)));
    assert!(slots[8].is_none());
}

#[test]
fn cargo_changes_reject_overwrites_overflow_and_duplicate_instances_atomically() {
    let map = road();
    let mut fleet = Fleet::default();
    let a = assembled(&mut fleet, &map, pose(0., 0.));
    let b = assembled(&mut fleet, &map, pose(4., 0.));
    change(
        &mut fleet,
        &map,
        b,
        Change::Deposit {
            slot: 2,
            item: tool(7),
        },
    )
    .unwrap();
    for quantity in [1, ITEM_STACK_LIMIT - 1] {
        change(
            &mut fleet,
            &map,
            a,
            Change::Deposit {
                slot: 3,
                item: stack("exa:plank", quantity),
            },
        )
        .unwrap();
    }
    let before = fleet.snapshot();
    for (slot, item) in [
        (3, stack("exa:plank", 1)),
        (3, stack("exa:plank", 0)),
        (3, stack("exa:plank", u32::MAX)),
        (3, stack("exa:craft/cloth", 1)),
        (3, tool(5)),
        (9, tool(5)),
        (0, tool(7)),
        (0, tool(0)),
    ] {
        assert!(change(&mut fleet, &map, a, Change::Deposit { slot, item }).is_err());
    }
    for (slot, quantity) in [(3, 0), (3, 65), (9, 1), (6, 1)] {
        assert!(change(&mut fleet, &map, a, Change::Withdraw { slot, quantity }).is_err());
    }
    let rev = fleet.get(a).unwrap().revision;
    assert_eq!(
        fleet.replace(
            a,
            rev,
            Change::Deposit {
                slot: 8,
                item: tool(5)
            },
            &map,
            &[[0., 4., 0.]]
        ),
        Err(FleetError::Blocked(Blocked::Actor))
    );
    assert_eq!(fleet.snapshot(), before);
    assert_eq!(fleet.tool_owner(&[5; 16]), None);
    assert_eq!(fleet.tool_owner(&[7; 16]), Some(b));

    let withdraw = || Change::Withdraw {
        slot: 2,
        quantity: 1,
    };
    let rev = fleet.get(b).unwrap().revision;
    assert_eq!(
        fleet.replace(b, rev, withdraw(), &map, &[[4., 4., 0.]]),
        Err(FleetError::Blocked(Blocked::Actor))
    );
    assert_eq!(fleet.snapshot(), before);
    assert_eq!(fleet.tool_owner(&[7; 16]), Some(b));
    let receipt = fleet.replace(b, rev, withdraw(), &map, &[]).unwrap();
    assert_eq!(receipt.withdrawn, Some(tool(7)));
    assert_eq!(fleet.tool_owner(&[7; 16]), None);
    assert!(fleet.get(b).unwrap().cargo[2].is_none());
}

#[test]
fn conflicting_drivers_stale_actions_and_unoccupied_motion_never_publish() {
    let map = road();
    let mut fleet = Fleet::default();
    let a = assembled(&mut fleet, &map, pose(0., 0.));
    let b = assembled(&mut fleet, &map, pose(-5., 0.));
    for player in [0, 1 << 31, u32::MAX] {
        assert_eq!(
            change(&mut fleet, &map, a, Change::Board(player)),
            Err(FleetError::InvalidDriver)
        );
    }
    let stale = fleet.get(a).unwrap().revision;
    change(&mut fleet, &map, a, Change::Board(2)).unwrap();
    let saved = fleet.snapshot();
    let step = drive_step(&fleet, &map, a);
    assert_eq!(
        fleet.replace(a, stale, Change::Leave(2), &map, &[]),
        Err(FleetError::Stale)
    );
    assert_eq!(
        change(&mut fleet, &map, b, Change::Board(2)),
        Err(FleetError::AlreadyDriving)
    );
    assert_eq!(
        change(&mut fleet, &map, a, Change::Board(3)),
        Err(FleetError::SeatTaken)
    );
    assert_eq!(
        change(&mut fleet, &map, a, Change::Leave(3)),
        Err(FleetError::WrongDriver)
    );
    for (id, driver) in [(a, 3), (b, 2)] {
        assert_eq!(
            change(&mut fleet, &map, id, Change::Drive { driver, step }),
            Err(FleetError::WrongDriver)
        );
    }
    assert_eq!(
        change(
            &mut fleet,
            &map,
            a,
            Change::Withdraw {
                slot: 1,
                quantity: 1
            }
        ),
        Err(FleetError::SeatTaken)
    );
    assert_eq!(fleet.snapshot(), saved);
    assert_eq!(fleet.driven_by(2).unwrap().id, a);
    assert_eq!(fleet.get(a).unwrap().state.speed_mm_s(), 0);
    change(&mut fleet, &map, a, Change::Leave(2)).unwrap();
    change(&mut fleet, &map, b, Change::Board(2)).unwrap();
    change(&mut fleet, &map, a, Change::Board(3)).unwrap();
    assert_eq!(
        change(&mut fleet, &map, a, Change::Leave(2)),
        Err(FleetError::WrongDriver)
    );
    assert_eq!(fleet.driven_by(2).unwrap().id, b);
    assert_eq!(fleet.driven_by(3).unwrap().id, a);
}

#[test]
fn exact_seams_and_four_column_rotation_use_stable_ids() {
    let map = road();
    let mut fleet = Fleet::default();
    let p = pose(-16.7, 8.);
    assert_eq!(p.bounds().max[0], -16.);
    let left = fleet.create(p, &map, &[]).unwrap();
    let right = fleet.create(pose(-15.3, 8.), &map, &[]).unwrap();
    let corner = fleet
        .create(
            VehiclePose::new([-16., 4., 0.], std::f32::consts::FRAC_PI_4).unwrap(),
            &map,
            &[],
        )
        .unwrap();
    let ids = |keys: &[[i32; 2]]| {
        fleet
            .in_columns(keys.iter().copied())
            .map(|v| v.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&[[-2, 0]]), [left, corner]);
    assert_eq!(ids(&[[-1, 0]]), [right, corner]);
    assert_eq!(ids(&[[-2, -1], [-1, -1]]), [corner]);
    assert_eq!(ids(&[[-1, 0], [-2, 0], [-1, 0]]), [left, right, corner]);
    let point = [-16., 5., 8.];
    assert_eq!(
        fleet
            .nearby(CollisionBox {
                min: point,
                max: point
            })
            .map(|v| v.id)
            .collect::<Vec<_>>(),
        [left, right]
    );
    let mut snapshot = fleet.snapshot();
    snapshot.vehicles.reverse();
    assert_eq!(
        Fleet::restore(snapshot, &map, |_| false)
            .unwrap()
            .snapshot(),
        fleet.snapshot()
    );
}

#[test]
fn nearby_matches_closed_body_and_driver_queries_from_one_point_to_the_whole_world() {
    let map = road();
    let mut fleet = Fleet::default();
    let driver = assembled(&mut fleet, &map, pose(-16.7, 8.));
    change(&mut fleet, &map, driver, Change::Board(11)).unwrap();
    for [x, z] in [[-15.3, 8.], [0., 0.], [20., 24.], [-20., -20.], [8., 16.]] {
        fleet.create(pose(x, z), &map, &[]).unwrap();
    }
    // Start on the seam where the first two bodies touch and move above
    // their roofs: a tall narrow query can hit only the driver's head.
    let seam = [-16., 4.5, 8.];
    let head = [-16.7, 5.9, 8.];
    let ids = |area| fleet.nearby(area).map(|row| row.id).collect::<Vec<_>>();
    assert_eq!(
        ids(CollisionBox {
            min: head,
            max: head
        }),
        [driver]
    );
    for center in [seam, head, [0.; 3], [16., 4., 16.]] {
        for radius in [0., 0.01, 1., 16., 48., WORLD_LIMIT as f32, f32::MAX] {
            let area = CollisionBox {
                min: center.map(|x| x - radius),
                max: center.map(|x| x + radius),
            };
            let expected: Vec<_> = fleet
                .all()
                .filter(|row| {
                    row.occupancy().any(|bounds| {
                        (0..3).all(|i| bounds.min[i] <= area.max[i] && bounds.max[i] >= area.min[i])
                    })
                })
                .map(|row| row.id)
                .collect();
            assert_eq!(ids(area), expected, "center={center:?}, radius={radius}");
        }
    }
    let world = WORLD_LIMIT as f32;
    for invalid in [
        CollisionBox {
            min: [-world, 5., -world],
            max: [world, 4.9, world],
        },
        CollisionBox {
            min: [f32::NEG_INFINITY; 3],
            max: [f32::INFINITY; 3],
        },
        CollisionBox {
            min: [f32::NAN; 3],
            max: [world; 3],
        },
        CollisionBox {
            min: [f32::MAX; 3],
            max: [f32::MAX; 3],
        },
    ] {
        assert!(ids(invalid).is_empty());
    }
}

#[test]
fn creation_and_commit_recheck_current_support_neighbors_and_headroom() {
    let mut map = road();
    let mut fleet = Fleet::default();
    let p = pose(0., 0.);
    assert_eq!(
        fleet.create(p, &map, &[[0., 4., 0.]]),
        Err(FleetError::Blocked(Blocked::Actor))
    );
    assert_eq!(
        fleet.create(pose(31.8, 0.), &map, &[]),
        Err(FleetError::Blocked(Blocked::Unknown))
    );
    map.set([-1, 3, -1], AIR);
    assert_eq!(
        fleet.create(p, &map, &[]),
        Err(FleetError::Blocked(Blocked::Unsupported))
    );
    map.set([-1, 3, -1], GRAVEL);
    let id = assembled(&mut fleet, &map, p);
    assert_eq!(id.get(), 1);
    assert_eq!(
        fleet.create(pose(1., 0.), &map, &[]),
        Err(FleetError::Blocked(Blocked::Vehicle))
    );
    let before = fleet.snapshot();
    map.set([0, 6, 0], STONE);
    assert_eq!(
        change(&mut fleet, &map, id, Change::Board(1)),
        Err(FleetError::Blocked(Blocked::Terrain))
    );
    assert!(fleet.driven_by(1).is_none());
    assert_eq!(fleet.snapshot(), before);
    map.set([0, 6, 0], AIR);
    change(&mut fleet, &map, id, Change::Board(1)).unwrap();
    let step = drive_step(&fleet, &map, id);
    // The old gap is positive but smaller than this tick's forward motion.
    let other = fleet.create(pose(0., -2.202), &map, &[]).unwrap();
    let before = fleet.snapshot();
    assert_eq!(
        change(&mut fleet, &map, id, Change::Drive { driver: 1, step }),
        Err(FleetError::Blocked(Blocked::Vehicle))
    );
    assert_eq!(fleet.snapshot(), before);
    assert_eq!(fleet.driven_by(1).unwrap().state, DriveState::parked(p));
    fleet.recover(other, 1).unwrap();
    map.unload_column([-1, -1]);
    assert_eq!(
        change(&mut fleet, &map, id, Change::Drive { driver: 1, step }),
        Err(FleetError::Blocked(Blocked::Unknown))
    );
    assert_eq!(fleet.get(id).unwrap().state, DriveState::parked(p));
}

#[test]
fn recovery_unlinks_every_column_and_preserves_the_watermark_even_when_empty() {
    let map = road();
    let mut fleet = Fleet::default();
    let p = pose(0., 0.);
    let id = fleet.create(p, &map, &[]).unwrap();
    assert_eq!(
        change(&mut fleet, &map, id, Change::Board(3)),
        Err(FleetError::Assembly(VehicleError::Missing(
            VehicleSlot::FrontAxle
        )))
    );
    assert!(change(
        &mut fleet,
        &map,
        id,
        Change::Deposit {
            slot: 0,
            item: tool(1)
        }
    )
    .is_err());
    assert_eq!(fleet.recover(id, 0), Err(FleetError::Stale));
    fleet.recover(id, 1).unwrap();
    assert_eq!(fleet.recover(id, 1), Err(FleetError::NotFound));
    assert_eq!(
        fleet
            .in_columns([[-1, -1], [-1, 0], [0, -1], [0, 0]])
            .count(),
        0
    );
    let mut fleet = Fleet::restore(fleet.snapshot(), &map, |_| false).unwrap();
    let next = fleet.create(p, &map, &[]).unwrap();
    assert_eq!(next.get(), 2);
    assert_eq!(
        fleet.replace(id, 1, Change::Board(3), &map, &[]),
        Err(FleetError::NotFound)
    );
}

#[test]
fn final_id_and_revision_cannot_wrap_or_trap_a_driver() {
    let map = road();
    let mut fleet = Fleet::restore(
        FleetSnapshot {
            next_id: MAX_ID,
            vehicles: vec![],
        },
        &map,
        |_| false,
    )
    .unwrap();
    let id = assembled(&mut fleet, &map, pose(0., 0.));
    assert_eq!(id.get(), i64::MAX as u64);
    let mut saved = fleet.snapshot();
    assert_eq!(saved.next_id, MAX_ID + 1);
    saved.vehicles[0].revision = MAX_REVISION - 2;
    let mut fleet = Fleet::restore(saved, &map, |_| false).unwrap();
    assert_eq!(
        fleet.create(pose(5., 0.), &map, &[]),
        Err(FleetError::IdExhausted)
    );
    let boarded = change(&mut fleet, &map, id, Change::Board(1)).unwrap();
    let step = drive_step(&fleet, &map, id);
    // The target is occupied and the destination is blocked. Check each
    // earlier rejection before spending the sole remaining exit revision.
    let rev = boarded.revision;
    for (expected, action, error) in [
        (rev - 1, Change::Leave(2), FleetError::Stale),
        (rev, Change::Board(0), FleetError::InvalidDriver),
        (rev, Change::Board(1), FleetError::SeatTaken),
        (
            rev,
            Change::Drive { driver: 2, step },
            FleetError::WrongDriver,
        ),
        (
            rev,
            Change::Drive { driver: 1, step },
            FleetError::RevisionExhausted,
        ),
    ] {
        assert_eq!(
            fleet.replace(id, expected, action, &map, &[step.state.pose.position()]),
            Err(error)
        );
    }
    assert_eq!(fleet.driven_by(1).unwrap().revision, rev);
    assert_eq!(
        change(&mut fleet, &map, id, Change::Leave(1))
            .unwrap()
            .revision,
        MAX_REVISION
    );
    let before = fleet.snapshot();
    assert_eq!(
        change(
            &mut fleet,
            &map,
            id,
            Change::Withdraw {
                slot: 0,
                quantity: 1
            }
        ),
        Err(FleetError::MissingSlot)
    );
    assert_eq!(
        change(&mut fleet, &map, id, Change::Board(2)),
        Err(FleetError::RevisionExhausted)
    );
    assert_eq!(fleet.snapshot(), before);
    assert!(fleet.driven_by(2).is_none());
}

#[test]
fn final_drive_checks_the_unparked_step_and_rejects_mount_changes() {
    let map = road();
    let mut fleet = Fleet::default();
    let start = pose(2., 2.);
    let id = assembled(&mut fleet, &map, start);
    let mut saved = fleet.snapshot();
    saved.vehicles[0].revision = MAX_REVISION - 3;
    let mut fleet = Fleet::restore(saved, &map, |_| false).unwrap();
    let boarded = change(&mut fleet, &map, id, Change::Board(1)).unwrap();
    let before = fleet.snapshot();
    let mut step = drive_step(&fleet, &map, id);
    // Force the pose to stay unchanged. Only the original speed requires working pedals.
    step.state.pose = start;
    assert_ne!(step.state.speed_mm_s(), 0);
    step.assembly
        .impact(VehicleSlot::FrontAxle, 12_000)
        .unwrap();
    assert_eq!(
        change(&mut fleet, &map, id, Change::Drive { driver: 1, step }),
        Err(FleetError::Assembly(VehicleError::Broken(
            VehicleSlot::FrontAxle
        )))
    );
    step.state = DriveState::parked(start);
    let missing = DriveStep {
        assembly: VehicleAssembly::default(),
        ..step
    };
    assert_eq!(
        change(
            &mut fleet,
            &map,
            id,
            Change::Drive {
                driver: 1,
                step: missing
            }
        ),
        Err(FleetError::Assembly(VehicleError::WrongPart))
    );
    assert_eq!(fleet.snapshot(), before);
    let stopped = fleet
        .replace(
            id,
            boarded.revision,
            Change::Drive { driver: 1, step },
            &map,
            &[],
        )
        .unwrap();
    assert_eq!(stopped.revision, VehicleTarget::MAX_OCCUPIED_REVISION);
    assert_eq!(fleet.driven_by(1).unwrap().assembly, step.assembly);
}

#[test]
fn last_drive_parks_after_the_exact_start_powered_or_impact_step() {
    // After 40 pedal ticks the next tick can use assist. The optional
    // wall starts just beyond the front axle's approach on tick 40.
    for (warmup, wall) in [(0, false), (40, false), (40, true)] {
        let mut map = road();
        if wall {
            map.set([5, 4, -1], STONE);
        }
        let mut fleet = Fleet::default();
        let id = assembled(&mut fleet, &map, pose(5., 5.3));
        let mut saved = fleet.snapshot();
        saved.vehicles[0].revision = MAX_REVISION - 3 - warmup;
        saved.vehicles[0].assembly.fuel_millijoules = FUEL_CAPACITY_MILLIJOULES;
        let mut fleet = Fleet::restore(saved, &map, |_| false).unwrap();
        change(&mut fleet, &map, id, Change::Board(1)).unwrap();
        for _ in 0..warmup {
            let step = drive_step(&fleet, &map, id);
            let receipt = change(&mut fleet, &map, id, Change::Drive { driver: 1, step }).unwrap();
            assert_eq!(receipt.state, step.state);
            assert!(receipt.state.speed_mm_s() > 0);
        }
        let old = fleet.driven_by(1).unwrap();
        let (state, assembly) = (old.state, old.assembly);
        assert_eq!(old.revision, MAX_REVISION - 2);
        assert_eq!(state.speed_mm_s() > 0, warmup > 0);
        let before = fleet.snapshot();
        let step = drive_step(&fleet, &map, id);
        if wall {
            assert!(step.impact.unwrap().damage > 0);
            assert_ne!(step.assembly, assembly);
            assert_eq!(step.state.pose, state.pose);
        } else {
            assert!(step.state.speed_mm_s() > 0);
            assert_ne!(step.state.pose, state.pose);
        }
        assert_eq!(step.spent_millijoules > 0, warmup > 0 && !wall);

        // A veto must not park the live vehicle, consume fuel or apply damage.
        assert_eq!(
            fleet.replace(
                id,
                MAX_REVISION - 2,
                Change::Drive { driver: 1, step },
                &map,
                &[step.state.pose.position()]
            ),
            Err(FleetError::Blocked(Blocked::Actor))
        );
        assert_eq!(fleet.snapshot(), before);
        assert_eq!(fleet.driven_by(1).unwrap().state, state);

        let receipt = change(&mut fleet, &map, id, Change::Drive { driver: 1, step }).unwrap();
        assert_eq!(receipt.revision, MAX_REVISION - 1);
        assert_eq!(receipt.state, DriveState::parked(step.state.pose));
        let stopped = fleet.driven_by(1).unwrap();
        assert_eq!(stopped.state, receipt.state);
        assert_eq!(stopped.assembly, step.assembly);
        assert_eq!(
            assembly.fuel_millijoules() - stopped.assembly.fuel_millijoules(),
            step.spent_millijoules
        );

        let parked = fleet.snapshot();
        let retry = drive_step(&fleet, &map, id);
        assert_eq!(
            change(
                &mut fleet,
                &map,
                id,
                Change::Drive {
                    driver: 1,
                    step: retry
                }
            ),
            Err(FleetError::RevisionExhausted)
        );
        assert_eq!(fleet.snapshot(), parked);
        assert_eq!(fleet.driven_by(1).unwrap().state, receipt.state);
        let near = Neighborhood {
            map: &map,
            actors: &[],
            vehicles: &[],
        };
        let exit = near.exit(receipt.state.pose).unwrap();
        let left = fleet
            .replace(id, receipt.revision, Change::Leave(1), &map, &[exit])
            .unwrap();
        assert_eq!(left.revision, MAX_REVISION);
        assert_eq!(left.state, receipt.state);
        assert_eq!(fleet.get(id).unwrap().assembly, step.assembly);
        assert!(fleet.driven_by(1).is_none());
    }
}

#[test]
fn count_limit_rejects_both_restore_and_creation() {
    let mut map = Grid::unknown();
    let mut fleet = Fleet::default();
    let mut blocks = [AIR; 4096];
    blocks[3 * 256..4 * 256].fill(GRAVEL);
    for i in 0..MAX_VEHICLES {
        let x = (i % 64) as i32 * 4;
        let z = (i / 64) as i32 * 4;
        if x % 16 == 0 && z % 16 == 0 {
            assert!(map.apply_chunk([x, 0, z], &blocks));
        }
        fleet
            .create(pose(x as f32 + 2., z as f32 + 2.), &map, &[])
            .unwrap();
    }
    let mut saved = fleet.snapshot();
    assert_eq!(fleet.create(pose(0., 0.), &map, &[]), Err(FleetError::Full));
    assert_eq!(fleet.snapshot(), saved);
    saved.vehicles.push(saved.vehicles[0].clone());
    assert_eq!(
        Fleet::restore(saved, &map, |_| false).err(),
        Some(FleetError::Full)
    );
}

#[test]
fn invalid_watermarks_ids_poses_damage_fuel_and_overlaps_are_rejected() {
    let map = road();
    let mut fleet = Fleet::default();
    assembled(&mut fleet, &map, pose(0., 0.));
    assembled(&mut fleet, &map, pose(6., 0.));
    let saved = fleet.snapshot();
    let reject = |s| {
        Fleet::restore(s, &map, |_| false)
            .err()
            .expect("invalid snapshot")
    };
    for next_id in [0, 1, 2, MAX_ID + 2] {
        assert_eq!(
            reject(FleetSnapshot {
                next_id,
                ..saved.clone()
            }),
            FleetError::InvalidCounter
        );
    }
    let edit = |f: &dyn Fn(&mut ParkedVehicle)| {
        let mut bad = saved.clone();
        f(&mut bad.vehicles[1]);
        reject(bad)
    };
    for id in [0, MAX_ID + 1] {
        assert_eq!(edit(&|v| v.id = id), FleetError::InvalidId);
    }
    for revision in [0, MAX_REVISION + 1] {
        assert_eq!(
            edit(&|v| v.revision = revision),
            FleetError::InvalidRevision
        );
    }
    assert_eq!(edit(&|v| v.id = 1), FleetError::DuplicateId);
    assert_eq!(
        edit(&|v| v.position = [0., 4., 0.]),
        FleetError::Blocked(Blocked::Vehicle)
    );
    assert_eq!(
        edit(&|v| v.yaw = f32::NAN),
        FleetError::Blocked(Blocked::InvalidPose)
    );
    assert_eq!(
        edit(&|v| v.position[0] = WORLD_LIMIT as f32),
        FleetError::Blocked(Blocked::OutsideWorld)
    );
    assert_eq!(
        edit(&|v| v.position[1] = 4.25),
        FleetError::Blocked(Blocked::Unsupported)
    );
    assert_eq!(
        edit(&|v| v.position[2] = 32.),
        FleetError::Blocked(Blocked::Unknown)
    );
    assert_eq!(
        edit(&|v| v.assembly.seat = Some(101)),
        FleetError::Assembly(VehicleError::InvalidDurability(VehicleSlot::Seat))
    );
    assert_eq!(
        edit(&|v| v.assembly.fuel_millijoules = FUEL_CAPACITY_MILLIJOULES + 1),
        FleetError::Assembly(VehicleError::FuelCapacityExceeded)
    );
    assert_eq!(
        edit(&|v| v.assembly = AssemblyFields {
            fuel_millijoules: 1,
            ..Default::default()
        }),
        FleetError::Assembly(VehicleError::Missing(VehicleSlot::Engine))
    );
    assert_eq!(
        edit(&|v| {
            v.assembly.cargo_box = None;
            v.cargo[8] = Some(tool(2));
        }),
        FleetError::Assembly(VehicleError::CargoNotEmpty)
    );
    assert_eq!(fleet.snapshot(), saved);
}

#[test]
fn invalid_cargo_keys_counts_and_instance_shapes_are_never_sanitized() {
    let map = road();
    let mut fleet = Fleet::default();
    assembled(&mut fleet, &map, pose(0., 0.));
    let mut bad = fleet.snapshot();
    let mut worn = tool(7);
    worn.instance.as_mut().unwrap().durability = 0;
    let mut over = tool(7);
    over.instance.as_mut().unwrap().durability = 25;
    for item in [
        stack("legacy:", 1),
        stack("exa:vehicle/unknown", 1),
        stack("instance:bad", 1),
        stack("exa:plank", 0),
        stack("exa:plank", ITEM_STACK_LIMIT + 1),
        stack("exa:craft/stone_knife", 1),
        InventoryEntry {
            quantity: 2,
            ..tool(7)
        },
        InventoryEntry {
            item_id: "exa:plank".into(),
            ..tool(7)
        },
        tool(0),
        worn,
        over,
    ] {
        bad.vehicles[0].cargo[8] = Some(item);
        assert_eq!(
            Fleet::restore(bad.clone(), &map, |_| false).err(),
            Some(FleetError::InvalidItem)
        );
    }
}

#[test]
fn restore_checks_all_tool_owners_without_polluting_external_indexes_on_failure() {
    let map = road();
    let mut fleet = Fleet::default();
    let a = assembled(&mut fleet, &map, pose(0., 0.));
    let b = assembled(&mut fleet, &map, pose(4., 0.));
    for (id, n) in [(a, 1), (b, 2)] {
        change(
            &mut fleet,
            &map,
            id,
            Change::Deposit {
                slot: 8,
                item: tool(n),
            },
        )
        .unwrap();
    }
    let saved = fleet.snapshot();
    let mut external = items::InstanceCheck::default();
    let item = tool(2);
    external
        .check(&item.item_id, item.quantity, item.instance)
        .unwrap();
    assert_eq!(
        Fleet::restore(saved.clone(), &map, |uuid| external.contains(uuid)).err(),
        Some(FleetError::DuplicateTool)
    );
    assert!(!external.contains(&[1; 16]));
    assert_eq!(external.registered_count(), 1);
    let people = std::collections::BTreeSet::from([[2; 16]]);
    assert_eq!(
        Fleet::restore(saved.clone(), &map, |uuid| people.contains(uuid)).err(),
        Some(FleetError::DuplicateTool)
    );
    for index in [0, 1] {
        let mut bad = saved.clone();
        bad.vehicles[index].cargo[0] = Some(tool(1));
        assert_eq!(
            Fleet::restore(bad, &map, |_| false).err(),
            Some(FleetError::DuplicateTool)
        );
    }
    assert_eq!(fleet.snapshot(), saved);
}
