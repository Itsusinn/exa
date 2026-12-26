use super::*;
use crate::voxel::fleet::Change;
use exa_model::vehicle::VehicleSlot;
use exa_protocol::{
    community::Trade,
    vehicle::{VehicleCargo, VehicleOperation},
};
use exa_simulation::vehicle::VehiclePose;

// At eye level the ray passes over an empty car to the resident. Looking
// down selects the chassis. Stage hardware only, never a selection or reply.
fn park(w: &mut VoxelWorld) -> VehicleId {
    let pose = VehiclePose::new([9.8, 7., 8.5], 0.).unwrap();
    w.frontier
        .fleet
        .create(
            pose,
            &w.terrain,
            &[[8.5, 7., 8.5], w.players[&1].character.body.position],
        )
        .unwrap()
}

fn assemble(w: &mut VoxelWorld, id: VehicleId) {
    for slot in VehicleSlot::ALL {
        let v = w.frontier.fleet.get(id).unwrap();
        let mut assembly = v.assembly;
        assembly
            .install(v.service_context(), slot, slot.part())
            .unwrap();
        w.frontier
            .fleet
            .replace(id, v.revision, Change::Service(assembly), &w.terrain, &[])
            .unwrap();
    }
}

fn inspect(w: &mut VoxelWorld) {
    w.players.get_mut(&1).unwrap().character.pitch = -0.8;
    vehicle(w, 1, VehicleAction::Inspect { id: 1 }, true);
}

fn cargo(frame: &PrivateSnapshot) -> &VehicleCargo {
    let Some(Selection::Vehicle(cargo)) = &frame.selection else {
        panic!("expected vehicle selection")
    };
    cargo
}

#[test]
fn equal_tickets_trade_and_inspect_switch_panels_but_keep_independent_replies() {
    let (mut w, _one) = room(1);
    let _two = login(&mut w, 2);
    supply(&mut w);
    let ticket = page(1, 1, None);
    seek(&mut w, ticket);
    let quote = view(&mut w, 1, resident(0));
    let car = park(&mut w);
    inspect(&mut w);
    let bare = read(&mut w, 1);
    assert!(bare.echoes(&ticket));
    assert!(cargo(&bare).slots.is_none());
    assert_eq!(bare.receipt.as_ref().unwrap().request_id, 1);
    assert_eq!(bare.vehicle_result.as_ref().unwrap().request_id, 1);
    assert!(w.community_panel(1).is_none());

    // The old quote cannot spend after car selection. Failure still echoes.
    let trade = |panel: Panel| Action::Trade {
        panel: panel.key,
        offer: Trade::Basic,
        expected_inventory_revision: 0,
    };
    command(&mut w, 1, trade(quote), false);
    let failed = read(&mut w, 1);
    assert_eq!(failed.selection, bare.selection);
    assert!(!failed.receipt.as_ref().unwrap().success);
    let current = view(&mut w, 1, resident(0));
    assert!(w.vehicle_cargo(1).is_none());
    command(&mut w, 1, trade(current), true);
    let paid = read(&mut w, 1);
    assert_eq!(w.players[&1].character.inventory.revision, 1);
    assert!(matches!(paid.selection, Some(Selection::Resident(_))));
    assert!(paid.receipt.as_ref().unwrap().success);
    assert_eq!(paid.vehicle_result, bare.vehicle_result);
    assert!(paid.echoes(&ticket));

    let old_scene = scene(&w, 1);
    assemble(&mut w, car);
    inspect(&mut w);
    assert!(w
        .private_snapshot(1, &old_scene)
        .unwrap_err()
        .to_string()
        .contains("Cargo"));
    let boxed = read(&mut w, 1);
    let slots = cargo(&boxed).slots.as_ref().unwrap();
    assert_eq!(slots.len(), 9);
    assert!(slots.iter().all(Option::is_none));
    let deposit = VehicleAction::Operate {
        target: cargo(&boxed).target,
        inventory_revision: w.players[&1].character.inventory.revision,
        operation: VehicleOperation::Deposit {
            from: 11,
            cargo_slot: 8,
            quantity: 1,
        },
    };
    vehicle(&mut w, 1, deposit, true);
    let loaded = read(&mut w, 1);
    assert_eq!(
        cargo(&loaded).slots.as_ref().unwrap()[8],
        Some(stack(Good::Drink.item_id(), 1))
    );
    assert_eq!(loaded.receipt, paid.receipt);
    let other = read(&mut w, 2);
    assert!(other.receipt.is_none() && other.vehicle_result.is_none() && other.selection.is_none());
    assert_eq!(other.tracking.request_id, 0);
}

#[test]
fn both_access_losses_require_explicit_reselection_and_preserve_failures() {
    let (mut w, _peer) = room(1);
    let target = resident(0);
    let quote = view(&mut w, 1, target);
    park(&mut w);
    vehicle(&mut w, 1, VehicleAction::Inspect { id: 99 }, false);
    let initial = read(&mut w, 1);
    assert!(matches!(initial.selection, Some(Selection::Resident(_))));
    assert!(!initial.vehicle_result.as_ref().unwrap().success);
    w.players.get_mut(&1).unwrap().character.yaw = 0.;
    let gone = read(&mut w, 1);
    assert!(gone.selection.is_none());
    w.players.get_mut(&1).unwrap().character.yaw = -std::f32::consts::FRAC_PI_2;
    assert_eq!(read(&mut w, 1), gone);
    assert_eq!(gone.receipt, initial.receipt);
    assert_eq!(gone.vehicle_result, initial.vehicle_result);
    inspect(&mut w);
    command(&mut w, 1, Action::Close { panel: quote.key }, false);
    let live = read(&mut w, 1);
    assert!(matches!(live.selection, Some(Selection::Vehicle(_))));
    assert!(!live.receipt.as_ref().unwrap().success);
    w.players.get_mut(&1).unwrap().character.pitch = 1.;
    let closed = read(&mut w, 1);
    assert!(closed.selection.is_none());
    w.players.get_mut(&1).unwrap().character.pitch = -0.8;
    assert_eq!(read(&mut w, 1), closed);
    assert_eq!(closed.receipt, live.receipt);
    assert_eq!(closed.vehicle_result, live.vehicle_result);
}

#[test]
fn receipt_cursor_and_calendar_errors_precede_cargo_revocation() {
    let (mut w, _one) = room(1);
    let _two = login(&mut w, 2);
    command(&mut w, 2, Action::View { id: resident(0) }, false);
    accept(&mut w, 1, resident(0));
    park(&mut w);
    inspect(&mut w);
    let request = page(1, 7, Some(u32::MAX));
    let before = seek(&mut w, request);
    assert!(matches!(before.selection, Some(Selection::Vehicle(_))));
    let public = scene(&w, 1);
    let clock = w.clock;
    w.clock.advance_tick();
    let foreign = w.players.get_mut(&2).unwrap().actions.dialogue.take();
    let p = w.players.get_mut(&1).unwrap();
    p.character.pitch = 1.;
    let own = std::mem::replace(&mut p.actions.dialogue, foreign);
    p.actions.tracking = Some(PageRequest {
        generation: 2,
        ..request
    });

    let error = |w: &mut VoxelWorld| w.private_snapshot(1, &public).unwrap_err().to_string();
    assert_eq!(error(&mut w), "private dialogue recipient mismatch");
    w.players.get_mut(&1).unwrap().actions.dialogue = own;
    assert_eq!(error(&mut w), "stored page request: Recipient");
    w.players.get_mut(&1).unwrap().actions.tracking = Some(request);
    assert_eq!(error(&mut w), "tracking page for player 1: InvalidClock");

    // Any premature gaze check would have irreversibly closed the cargo.
    w.clock = clock;
    w.players.get_mut(&1).unwrap().character.pitch = -0.8;
    assert_eq!(read(&mut w, 1), before);
}

#[test]
fn rejected_scene_keeps_revocations_and_replayed_requests_cannot_restore_access() {
    let (mut w, _peer) = room(1);
    accept(&mut w, 1, resident(0));
    vehicle(&mut w, 1, VehicleAction::Close, true);
    let request = page(1, 7, Some(0));
    let before = seek(&mut w, request);
    assert!(matches!(before.selection, Some(Selection::Resident(_))));
    let mut row = *scene(&w, 1).resident(resident(0)).unwrap();
    row.position[2] += 0.25;
    let stale = PublicScene::new(vec![], vec![row]).unwrap();
    assert_eq!(
        w.private_snapshot(1, &stale).unwrap_err().to_string(),
        "selected resident position mismatch for player 1"
    );
    assert_eq!(read(&mut w, 1), before);

    // Access now fails before the stale tracking row rejects the whole read.
    w.players.get_mut(&1).unwrap().character.yaw = 0.;
    assert_eq!(
        w.private_snapshot(1, &stale).unwrap_err().to_string(),
        "private snapshot for player 1: ResidentMismatch"
    );
    let yaw = -std::f32::consts::FRAC_PI_2;
    w.players.get_mut(&1).unwrap().character.yaw = yaw;
    w.tracking_request(1, page(1, 6, Some(u32::MAX))).unwrap();
    w.community_command(
        1,
        Request {
            player_id: 1,
            generation: 1,
            request_id: before.receipt.as_ref().unwrap().request_id - 1,
            yaw,
            pitch: 0.,
            action: Action::View { id: resident(0) },
        },
    );
    assert_eq!(
        read(&mut w, 1),
        PrivateSnapshot {
            selection: None,
            ..before
        }
    );
}

#[test]
fn a_live_resident_panel_does_not_skip_stale_cargo_revocation() {
    let (mut w, _peer) = room(1);
    let quote = view(&mut w, 1, resident(0));
    park(&mut w);
    // Keep both sessions selected to exercise refresh independently of the
    // normal command path, which revokes the other selection immediately.
    let dialogue = w.players.get_mut(&1).unwrap().actions.dialogue.take();
    inspect(&mut w);
    let p = w.players.get_mut(&1).unwrap();
    p.actions.dialogue = dialogue;
    p.character.pitch = 0.;
    let live = read(&mut w, 1);
    assert_eq!(live.selection, Some(Selection::Resident(quote)));

    w.players.get_mut(&1).unwrap().character.pitch = -0.8;
    let closed = read(&mut w, 1);
    assert!(closed.selection.is_none());
    assert_eq!(closed.receipt, live.receipt);
    assert_eq!(closed.vehicle_result, live.vehicle_result);
}

#[test]
fn occupied_seat_revokes_cargo_only_and_keeps_the_drivers_private_page() {
    let (mut w, _peer) = room(1);
    accept(&mut w, 1, resident(0));
    let id = park(&mut w);
    assemble(&mut w, id);
    inspect(&mut w);
    let before = seek(&mut w, page(1, 2, Some(0)));
    let target = cargo(&before).target;
    // Force a seat binding without a command to exercise refresh alone.
    let seat = w.frontier.fleet.get(id).unwrap().state.pose.driver_feet();
    w.frontier
        .fleet
        .replace(id, target.revision, Change::Board(1), &w.terrain, &[])
        .unwrap();
    w.players.get_mut(&1).unwrap().character.body.position = seat;
    let seated = read(&mut w, 1);
    assert!(seated.selection.is_none());
    assert_eq!(seated.tracking.total, 1);
    assert_eq!(seated.tracking, before.tracking);
    assert_eq!(seated.scores, before.scores);
    assert_eq!(seated.receipt, before.receipt);
    assert_eq!(seated.vehicle_result, before.vehicle_result);
}

// Match the player prefix and live NPC query of World3d without advancing
// another step between command commit and the two recipients' reads.
fn seat_frame(w: &mut VoxelWorld, ticket: u64, driver: Option<u32>) -> PrivateSnapshot {
    let mut players = players(w, true);
    players.sort_by_key(|a| a.id);
    let [mine, other] = [1, 2].map(|id| {
        let position = w.players[&id].character.body.position;
        let actors = w.npcs.actors(position, &players);
        let scene = w.public_scene(id, &actors).unwrap();
        let frame = w.private_snapshot(id, &scene).unwrap().unwrap();
        let bytes = rmp_serde::to_vec(&(&scene, &frame)).unwrap();
        let (public, private): (PublicScene, PrivateSnapshot) =
            rmp_serde::from_slice(&bytes).unwrap();
        assert_eq!(public, scene);
        assert_eq!(private, frame);
        public.validate_for(position, &actors).unwrap();
        validate(w, id, &public, &private);
        let row = public.vehicle(1).unwrap();
        assert_eq!(row.driver.map(|d| d.player_id), driver);
        if id == 1 {
            let reply = private.vehicle_result.as_ref().unwrap();
            assert_eq!(Some(reply), w.vehicle_result(1));
            assert!(reply.success);
            assert_eq!(reply.request_id, ticket);
            assert_eq!(reply.id, Some(row.target.id));
            assert_eq!(reply.revision, Some(row.target.revision));
        }
        private
    });
    assert!(other.receipt.is_none() && other.vehicle_result.is_none());
    assert!(other.selection.is_none());
    assert_eq!(other.tracking, Default::default());
    assert_eq!(other.scores.valley_aid, 0);
    mine
}

#[test]
fn inspect_board_and_leave_match_public_seats_without_sharing_private_state() {
    let (mut w, _one) = room(2);
    let _two = login(&mut w, 2);
    supply(&mut w);
    accept(&mut w, 1, resident(1));
    deliver(&mut w, resident(1));
    accept(&mut w, 1, resident(0));
    let request = page(1, 1, Some(0));
    let original = seek(&mut w, request);
    assert_eq!(original.tracking.total, 1);
    assert_eq!(original.tracking.rows[0].id, resident(0));
    assert_eq!(original.scores.valley_aid, 1);
    assert!(original.receipt.as_ref().unwrap().success);
    let id = park(&mut w);
    assemble(&mut w, id);
    assert!(w.tick >= w.players[&1].actions.edit_after);
    inspect(&mut w);
    let inspected = seat_frame(&mut w, 1, None);
    let target = cargo(&inspected).target;
    vehicle(&mut w, 1, VehicleAction::Board { target }, true);
    let aboard = seat_frame(&mut w, 2, Some(1));
    assert!(aboard.selection.is_none());
    // Stopped drivers may leave immediately, even inside the edit cooldown.
    assert!(w.tick < w.players[&1].actions.edit_after);
    vehicle(&mut w, 1, VehicleAction::Leave { id: target.id }, true);
    let on_foot = seat_frame(&mut w, 3, None);
    assert!(on_foot.selection.is_none());
    assert_eq!(seat_frame(&mut w, 3, None), on_foot);
    for frame in [inspected, aboard, on_foot] {
        assert!(frame.echoes(&request));
        assert_eq!(frame.tracking, original.tracking);
        assert_eq!(frame.scores, original.scores);
        assert_eq!(frame.receipt, original.receipt);
    }
}
