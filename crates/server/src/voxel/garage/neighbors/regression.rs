use super::fixture::*;
use crate::voxel::{fleet::Change, *};
use exa_protocol::vehicle::{VehicleAction, VehicleOperation};
use exa_simulation::vehicle::VehiclePose;

#[test]
fn driver_old_feet_cannot_occlude_an_unrelated_garage_transaction() {
    let (mut w, _rx) = world();
    let pose = VehiclePose::new(CAR, 0.).unwrap();
    let frame = w.frontier.fleet.create(pose, &w.terrain, &[]).unwrap();
    // Controlled transition: Fleet has seated player 2, but their previous
    // pedestrian body is still on player 1's ray. No online driving involved.
    let stale = [37.5, 7., 32.5];
    w.players.get_mut(&2).unwrap().character.body.position = stale;
    let other = car(&mut w, FAR);
    let inspect = VehicleAction::Inspect { id: frame.get() };
    w.vehicle_command(1, request(&w, inspect));
    assert!(!w.vehicle_result(1).unwrap().success);
    eprintln!("walking feet={stale:?} inspect={:?}", w.vehicle_result(1));
    stage(&mut w, other, Change::Board(2));
    w.vehicle_command(1, request(&w, inspect));
    let result = w.vehicle_result(1).unwrap();
    let driver = w.frontier.fleet.driven_by(2).unwrap();
    eprintln!(
        "controlled transition: old feet={:?} seated in {:?} at {:?} inspect={result:?}",
        w.players[&2].character.body.position,
        driver.id,
        driver.state.pose.driver_feet()
    );
    assert!(result.success, "{result:?}");
    assert_eq!(w.vehicle_cargo(1).unwrap().target, target(&w, frame));

    // Same feet count immediately after dismount. A rejected recovery
    // leaves the frame and inventory available for the subsequent retry.
    let recover = |w: &VoxelWorld| {
        request(
            w,
            VehicleAction::Operate {
                target: target(w, frame),
                inventory_revision: w.players[&1].character.inventory.revision,
                operation: VehicleOperation::RecoverFrame,
            },
        )
    };
    stage(&mut w, other, Change::Leave(2));
    let before = w.players[&1].character.inventory.clone();
    w.vehicle_command(1, recover(&w));
    eprintln!("walking again recovery={:?}", w.vehicle_result(1));
    assert!(!w.vehicle_result(1).unwrap().success);
    assert_eq!(w.players[&1].character.inventory, before);
    assert_eq!(target(&w, frame).revision, 1);
    stage(&mut w, other, Change::Board(2));
    w.vehicle_command(1, recover(&w));
    eprintln!("seated again recovery={:?}", w.vehicle_result(1));
    assert!(w.vehicle_result(1).unwrap().success);
    assert!(w.frontier.fleet.get(frame).is_none());
    assert_ne!(w.players[&1].character.inventory, before);
}

#[test]
fn occupied_seat_alone_intercepts_the_ray_above_a_neighboring_body() {
    let (mut w, _rx) = world();
    let target = car(&mut w, CAR);
    let other = car(&mut w, [37.5, 7., 33.]);
    w.players.get_mut(&1).unwrap().character.body.position = [37.5, 7., 34.5];
    // The ray descends below the roof at ~2.74 m, in the gap between
    // the near vehicle's far face (2.6 m) and the target (2.9 m).
    for (change, visible) in [
        (None, true),
        (Some(Change::Board(2)), false),
        (Some(Change::Leave(2)), true),
    ] {
        if let Some(action) = change {
            stage(&mut w, other, action);
        }
        let mut req = request(&w, VehicleAction::Inspect { id: target.get() });
        req.pitch = -0.12;
        w.vehicle_command(1, req);
        let result = w.vehicle_result(1).unwrap();
        eprintln!(
            "near car driver={:?} roof ray result={result:?}",
            w.frontier.fleet.get(other).unwrap().driver
        );
        assert_eq!(result.success, visible, "{result:?}");
    }
}
