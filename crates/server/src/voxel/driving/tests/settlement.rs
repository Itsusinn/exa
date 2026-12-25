use super::*;
use crate::frontier_data::Energy;

fn save_v29(w: &VoxelWorld) -> VoxelWorld {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r7-c3c1-validation/worlds");
    std::fs::create_dir_all(&root).unwrap();
    let dir = tempfile::tempdir_in(root).unwrap();
    let path = dir.path().join("world3d.bin");
    let expected = w.frontier_snapshot().unwrap();
    w.save(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let manifest: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
    assert_eq!(manifest.version, 29);
    assert!(manifest.frontier.is_some());
    let loaded = VoxelWorld::load(&path).unwrap();
    assert_eq!(loaded.frontier_snapshot().unwrap(), expected);
    assert_eq!((loaded.tick, loaded.clock), (w.tick, w.clock));
    loaded
}

fn reopen(w: &VoxelWorld, id: VehicleId) -> VoxelWorld {
    let live = w.frontier.fleet.get(id).unwrap();
    let state = live.state;
    let seat = state.pose.driver_feet();
    let mut loaded = save_v29(w);
    assert_eq!(w.frontier.fleet.driven_by(1).unwrap().state, state);
    let parked = loaded.frontier.fleet.get(id).unwrap();
    assert_eq!(parked.driver, None);
    assert_eq!(parked.state, DriveState::parked(state.pose));
    let _rx = login(&mut loaded, 1);
    let body = loaded.players[&1].character.body;
    assert!(body.grounded);
    assert_eq!(body.velocity, [0.; 3]);
    assert_ne!(body.position, seat);
    assert!(!loaded.frontier_occupied(body.position));
    loaded
}

#[test]
fn ordinary_driving_defers_checkpoints_and_preserves_pending_requests() {
    let (mut w, mut rx) = seated();
    let columns = w.terrain.columns();
    assert!(w.frontier.roster.as_ref().unwrap().is_empty());
    assert!(!w.take_survival_dirty());
    let first = drive_once(&mut w, &mut rx, gas());
    assert_eq!(first.state.speed_mm_s(), 150);
    assert!(w.players[&1].view.sent_columns.is_empty());
    assert_eq!(w.terrain.columns(), columns);
    assert!(w.frontier.roster.as_ref().unwrap().is_empty());
    assert!(
        !w.take_survival_dirty(),
        "ordinary motion requested a checkpoint"
    );

    // Model an earlier transaction in the same authority frame.
    w.survival_dirty = true;
    let turn = drive_once(
        &mut w,
        &mut rx,
        PlayerInput {
            strafe: 1.,
            ..gas()
        },
    );
    assert_ne!(turn.state.pose.yaw(), first.state.pose.yaw());
    assert!(w.take_survival_dirty());
    let coast = advance(&mut w, &mut rx);
    assert_eq!(coast.state.speed_mm_s(), 225);
    assert!(!w.take_survival_dirty());
    let stop = drive_once(
        &mut w,
        &mut rx,
        PlayerInput {
            jump: true,
            ..gas()
        },
    );
    assert_eq!(stop.state.speed_mm_s(), 0);
    assert!(!w.take_survival_dirty());
}

#[test]
fn forty_three_ticks_debit_three_assists_and_reopen_without_moving_tools() {
    let (mut w, mut rx) = world();
    let id = car(&mut w, PARK);
    let item = InventoryEntry {
        item_id: "exa:craft/stone_knife".into(),
        instance: Some(ItemInstance {
            uuid: TOOL,
            durability: 17,
        }),
        quantity: 1,
    };
    change(&mut w, id, Change::Deposit { slot: 8, item });
    board(&mut w, id, 1);
    let cargo = w.frontier.fleet.get(id).unwrap().cargo.clone();
    let inventory = w.players[&1].character.inventory.clone();
    let mut needs = w.players[&1].character.needs;
    let columns = w.terrain.columns();
    assert!(w.frontier.roster.as_ref().unwrap().is_empty());
    assert!(!w.take_survival_dirty());
    warm_up(&mut w, &mut rx);
    for cost in [61_500, 63_000, 64_500] {
        let step = drive_once(&mut w, &mut rx, gas());
        assert_eq!(step.spent_millijoules, cost);
        assert!(
            !w.take_survival_dirty(),
            "assist debit {cost} requested a save"
        );
    }
    assert!(w.players[&1].view.sent_columns.is_empty());
    assert_eq!(w.terrain.columns(), columns);
    assert!(w.frontier.roster.as_ref().unwrap().is_empty());
    for _ in 0..43 {
        needs.tick(true);
    }
    let p = &w.players[&1];
    assert_eq!(p.character.needs, needs);
    assert!(p.thermal_view().active);
    assert_eq!(p.character.recovery.fatigue(), 4);
    assert_eq!(p.character.inventory, inventory);
    assert_eq!(p.pending_sounds(), 0);
    assert_eq!(w.frontier.energy.driven_mj(), 189_000);
    let row = w.frontier.fleet.get(id).unwrap();
    assert_eq!(row.assembly.fuel_millijoules(), 59_811_000);
    assert_eq!(row.cargo, cargo);
    assert_eq!(w.frontier.fleet.tool_owner(&TOOL), Some(id));
    let loaded = reopen(&w, id);
    assert_eq!(loaded.frontier.energy.driven_mj(), 189_000);
    assert_eq!(loaded.frontier.fleet.tool_owner(&TOOL), Some(id));
    assert_eq!(
        loaded.players[&1].character.inventory.slots,
        inventory.slots
    );
    let coast = advance(&mut w, &mut rx);
    assert_eq!(coast.state.speed_mm_s(), 6375);
    assert_eq!(coast.spent_millijoules, 0);
    assert!(!w.take_survival_dirty());
}

#[test]
fn short_tank_keeps_residue_and_pedals_without_a_debit() {
    let (mut w, mut rx) = world();
    let id = car(&mut w, PARK);
    let mut assembly = w.frontier.fleet.get(id).unwrap().assembly;
    let before = assembly.fuel_millijoules();
    let used = before - 61_499;
    assembly.consume_drive(used).unwrap();
    change(&mut w, id, Change::Service(assembly));
    w.frontier.energy = w
        .frontier
        .energy
        .preview(Transfer::Drive(used), before, 61_499)
        .unwrap();
    board(&mut w, id, 1);
    warm_up(&mut w, &mut rx);
    let step = drive_once(&mut w, &mut rx, gas());
    assert_eq!(
        step.boost,
        drive::Boost::Short {
            required_millijoules: 61_500
        }
    );
    assert_eq!(step.state.speed_mm_s(), drive::PEDAL_MM_S);
    assert_eq!(step.assembly.fuel_millijoules(), 61_499);
    assert_eq!(w.frontier.energy.driven_mj(), u128::from(used));
}

#[test]
fn invalid_credit_preserves_motion_and_fifo_then_commits_exactly_once() {
    let (mut w, mut rx) = seated();
    warm_up(&mut w, &mut rx);
    let input = PlayerInput {
        yaw: -1.,
        strafe: 1.,
        ..gas()
    };
    queue(&mut w, 1, input);
    queue(
        &mut w,
        1,
        PlayerInput {
            jump: true,
            ..gas()
        },
    );
    let valid = std::mem::take(&mut w.frontier.energy);
    let old = w.frontier.fleet.snapshot();
    let body = w.players[&1].character.body;
    let mut needs = w.players[&1].character.needs;
    w.take_survival_dirty();
    for _ in 0..2 {
        w.tick();
        needs.tick(false);
        check_frame(&w, &mut rx, 1, 40, gas());
        let p = &w.players[&1];
        assert_eq!(p.character.body, body);
        assert_eq!(p.character.needs, needs);
        assert_eq!(p.connection.inputs.inbox.len(), 2);
        assert_eq!(p.connection.inputs.inbox[0], (41, input));
        assert_eq!(p.connection.inputs.received, 42);
        assert_eq!(w.frontier.energy, Energy::default());
        assert_eq!(w.frontier.fleet.snapshot(), old);
        assert!(!w.take_survival_dirty());
    }
    w.frontier.energy = valid;
    assert_eq!(advance(&mut w, &mut rx).spent_millijoules, 61_500);
    assert_eq!(advance(&mut w, &mut rx).spent_millijoules, 0);
    assert_eq!(w.frontier.energy.driven_mj(), 61_500);
    assert!(w.players[&1].connection.inputs.inbox.is_empty());
}

#[test]
fn last_powered_receipt_parks_look_still_works_and_logout_gets_last_revision() {
    let (mut w, mut rx) = world();
    let id = car(&mut w, PARK);
    let mut saved = w.frontier.fleet.snapshot();
    saved.vehicles[0].revision = MAX_REVISION - 43;
    w.frontier.fleet = fleet::Fleet::restore(saved, &w.terrain, |_| false).unwrap();
    board(&mut w, id, 1);
    warm_up(&mut w, &mut rx);
    let step = drive_once(&mut w, &mut rx, gas());
    assert_eq!(step.state.speed_mm_s(), 6150);
    let car = w.frontier.fleet.driven_by(1).unwrap();
    assert_eq!(car.state, DriveState::parked(step.state.pose));
    assert_eq!(car.revision, MAX_REVISION - 1);
    assert_eq!(w.players[&1].character.body.velocity, [0.; 3]);
    assert_eq!(w.frontier.energy.driven_mj(), 61_500);
    let parked = w.frontier.fleet.snapshot();
    assert!(!w.take_survival_dirty());
    let input = PlayerInput { yaw: -0.7, ..gas() };
    queue(&mut w, 1, input);
    w.tick();
    check_frame(&w, &mut rx, 1, 42, input);
    assert_eq!(w.frontier.fleet.snapshot(), parked);
    assert!(!w.take_survival_dirty());
    reopen(&w, id);
    w.unregister_player(1);
    assert_eq!(w.player_count(), 0);
    let car = w.frontier.fleet.get(id).unwrap();
    assert_eq!(car.driver, None);
    assert_eq!(car.revision, MAX_REVISION);
}

#[test]
fn first_assist_and_fatal_blood_loss_settle_once_in_the_same_world_tick() {
    let (mut w, mut rx) = seated();
    let p = w.players.get_mut(&1).unwrap();
    p.character.hp = 1;
    let wound = &mut p.character.injuries.wounds[BodyPart::LeftArm as usize];
    wound.damage = 80;
    wound.bleeding = 3;
    let stacks: Vec<_> = p.character.inventory.iter().cloned().collect();
    assert!(!stacks.is_empty());
    // Three units per tick. Nine idle ticks and forty pedal ticks leave
    // 147/150, so the first powered input reaches the real bleed threshold.
    for _ in 0..9 {
        advance(&mut w, &mut rx);
    }
    warm_up(&mut w, &mut rx);
    assert_eq!(w.players[&1].character.hp, 1);
    assert!(!w.take_survival_dirty());
    let car = w.frontier.fleet.driven_by(1).unwrap();
    let (id, revision) = (car.id, car.revision);
    let step = simulate(&w, 1, gas());
    assert_eq!(step.spent_millijoules, 61_500);
    assert_eq!(step.state.speed_mm_s(), 6150);
    assert_ne!(step.state.pose, car.state.pose);
    queue(&mut w, 1, gas());
    queue(&mut w, 1, gas()); // The second input must die with this life.
    w.tick();

    let snapshot = frame(&mut rx);
    assert_eq!((snapshot.seq, snapshot.hp), (41, 0));
    assert_eq!(snapshot.body.position, step.state.pose.driver_feet());
    assert_eq!(snapshot.body.velocity, [0.; 3]);
    assert!(snapshot.inventory.is_empty());
    let dead = snapshot.survival.unwrap();
    assert_eq!(dead.death_cause, Some(DeathCause::BloodLoss));
    assert_eq!(dead.life.died_at, Some(w.clock));
    assert_eq!(dead.remains.len(), 1);
    let bag = &dead.remains[0];
    assert_eq!((bag.id, usize::from(bag.stacks)), (1, stacks.len()));
    assert_ne!(bag.position, snapshot.body.position);
    assert!(snapshot.actors.iter().all(|actor| actor.id != 1));
    let scene = w.public_scene(1, &snapshot.actors).unwrap();
    let row = scene.vehicle(id.get()).unwrap();
    assert_eq!(row.target.revision, revision + 2); // Drive, then Leave.
    assert_eq!(row.anchor, step.state.pose.position());
    assert_eq!((row.speed_mm_s, row.driver), (0, None));
    assert_eq!(row.fuel_millijoules, 59_938_500);
    assert!(w.awaiting_successor(1));
    let inputs = &w.players[&1].connection.inputs;
    assert_eq!((inputs.last_seq, inputs.received), (41, 42));
    assert!(inputs.inbox.is_empty());
    assert!(w.frontier.fleet.driven_by(1).is_none());
    let parked = w.frontier.fleet.get(id).unwrap();
    assert_eq!(parked.driver, None);
    assert_eq!(parked.state, DriveState::parked(step.state.pose));
    assert_eq!(parked.assembly, step.assembly);
    assert_eq!(w.frontier.energy.driven_mj(), 61_500);
    assert!(w.take_survival_dirty());

    let fleet = w.frontier.fleet.snapshot();
    let energy = w.frontier.energy;
    let mut loaded = save_v29(&w);
    w.tick();
    let later = frame(&mut rx);
    assert_eq!(later.seq, 41);
    assert_eq!(later.survival.unwrap().remains, dead.remains);
    assert_eq!(w.frontier.fleet.snapshot(), fleet);
    assert_eq!(w.frontier.energy, energy);
    assert!(!w.take_survival_dirty());

    let _dead_rx = login(&mut loaded, 1);
    assert!(loaded.awaiting_successor(1));
    let saved = loaded.survival_view(&loaded.players[&1]).unwrap();
    assert_eq!(saved.life, dead.life);
    assert_eq!(saved.death_cause, dead.death_cause);
    assert_eq!(saved.remains, dead.remains);
    assert!(loaded.frontier.fleet.driven_by(1).is_none());
    assert_eq!(loaded.frontier.fleet.get(id).unwrap().driver, None);
    let _peer_rx = login(&mut loaded, 2);
    let peer = loaded.players.get_mut(&2).unwrap();
    peer.character.body.position = bag.position;
    peer.character.inventory = PlayerInventory::default();
    assert!(loaded.collect_remains(2));
    assert_eq!(
        loaded.players[&2]
            .character
            .inventory
            .iter()
            .cloned()
            .collect::<Vec<_>>(),
        stacks
    );
    assert!(!loaded.collect_remains(2));
    assert_eq!(loaded.frontier.fleet.snapshot(), fleet);
    assert_eq!(loaded.frontier.energy, energy);
}

#[test]
fn closed_channel_drives_until_normal_slow_peer_removal() {
    let (mut w, rx) = seated();
    let car = w.frontier.fleet.driven_by(1).unwrap();
    let (id, revision) = (car.id, car.revision);
    let next = simulate(&w, 1, gas());
    queue(&mut w, 1, gas());
    drop(rx);
    w.tick();
    assert_eq!(w.player_count(), 0);
    let parked = w.frontier.fleet.get(id).unwrap();
    assert_eq!(parked.state, DriveState::parked(next.state.pose));
    assert_eq!(parked.revision, revision + 2);
    assert_eq!(parked.driver, None);
}
