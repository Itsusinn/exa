use super::*;

fn advance(w: &mut VoxelWorld, input: PlayerInput) {
    let row = w.frontier.fleet.driven_by(1).unwrap();
    let local = w
        .vehicle_neighbors(row.state.pose.position(), 1, Some(row.id))
        .unwrap();
    let step = drive::step(&local.view(&w.terrain), row.state, row.assembly, input).unwrap();
    assert_eq!(step.stop, None);
    let mut energy = w.frontier.energy;
    if step.spent_millijoules != 0 {
        energy = energy
            .preview(
                Transfer::Drive(step.spent_millijoules),
                row.assembly.fuel_millijoules(),
                step.assembly.fuel_millijoules(),
            )
            .unwrap();
    }
    let (id, revision) = (row.id, row.revision);
    let receipt = w
        .frontier
        .fleet
        .replace(
            id,
            revision,
            Change::Drive { driver: 1, step },
            &w.terrain,
            &local.actors,
        )
        .unwrap();
    w.frontier.energy = energy;
    let body = &mut w.players.get_mut(&1).unwrap().character.body;
    body.position = receipt.state.pose.driver_feet();
    body.velocity = receipt
        .state
        .pose
        .forward()
        .map(|v| v * receipt.state.speed_mm_s() as f32 / 1000.);
    body.grounded = false;
    w.advance_calendar().unwrap();
}

#[test]
fn v29_moving_and_braked_seats_freeze_only_the_captured_frame() {
    for brake in [false, true] {
        let dir = directory();
        let path = dir.path().join("world.bin");
        let mut w = world();
        w.set_save_path(path.clone());
        let rx = login(&mut w, 1, A);
        let p = w.players.get_mut(&1).unwrap();
        let personal = p.character.inventory.slots[0]
            .as_ref()
            .unwrap()
            .instance
            .unwrap()
            .uuid;
        p.character.hp = 83;
        p.character.yaw = 0.7;
        p.character.pitch = -0.23;
        p.character.inventory.selected = 2;
        let id = car(&mut w, PARK, 0.);
        change(
            &mut w,
            id,
            Change::Deposit {
                slot: 8,
                item: knife(),
            },
        );
        board(&mut w, id, 1);
        let gas = PlayerInput {
            forward: 1.,
            sprint: true,
            ..Default::default()
        };
        for _ in 0..43 {
            advance(&mut w, gas);
        }
        if brake {
            for _ in 0..20 {
                advance(
                    &mut w,
                    PlayerInput {
                        jump: true,
                        ..Default::default()
                    },
                );
            }
            drop(rx);
            assert!(w.players[&1].connection.tx.is_closed());
        }
        w.input(1, 1, gas).unwrap();
        w.survival_dirty = true;
        w.dirty_chunks.insert([32, 0, 16]);
        let before = profile(&w, 1);
        let expected = w.frontier_snapshot().unwrap();
        let energy = expected.energy;
        assert_eq!(energy.driven_mj(), 61_500 + 63_000 + 64_500);
        let parked = &expected.fleet.vehicles[0];
        assert_eq!(parked.assembly.rear_axle, Some(89));
        assert_eq!(parked.cargo[8], Some(knife()));
        assert_eq!(
            energy.loaded_mj() - energy.driven_mj(),
            u128::from(parked.assembly.fuel_millijoules)
        );
        let state = w.frontier.fleet.driven_by(1).unwrap().state;
        assert_eq!(state.speed_mm_s() == 0, brake);
        let (clock, tick, dirty) = (w.clock, w.tick, w.dirty_chunks.clone());
        let feet = exit(&w, 1).unwrap();
        let frame = w.checkpoint_snapshot().unwrap().unwrap();
        assert_eq!(w.frontier_snapshot().unwrap(), expected);
        assert_eq!(w.frontier.fleet.driven_by(1).unwrap().state, state);
        assert_eq!(profile(&w, 1), before);
        assert_eq!(w.clock, clock);
        assert_eq!(w.tick, tick);
        assert_eq!(w.dirty_chunks, dirty);
        assert!(w.survival_dirty);
        assert!(w.saved_players.is_empty());
        let inputs = &w.players[&1].connection.inputs;
        assert_eq!((inputs.last_seq, inputs.received), (0, 1));
        assert_eq!(inputs.inbox.len(), 1);
        assert_eq!(inputs.inbox[0], (1, gas));
        assert_eq!(frame.walking, [feet]);
        assert_eq!(projected(&frame, A), feet);
        assert_eq!(frame.frontier, expected);
        let mut saved = before;
        saved.pos = feet.map(f64::from);
        saved.motion = [0.; 3];
        saved.on_ground = true;
        assert_eq!(
            frame.players.players.as_slice(),
            std::slice::from_ref(&saved)
        );

        advance(&mut w, gas);
        w.players.get_mut(&1).unwrap().character.inventory.selected = 0;
        let later = w.frontier.fleet.driven_by(1).unwrap().state;
        assert_ne!(later.pose, state.pose);
        assert_ne!(w.frontier_snapshot().unwrap(), expected);
        frame.write().unwrap();
        assert_eq!(w.frontier.fleet.driven_by(1).unwrap().state, later);
        assert_eq!(
            w.players[&1].character.body.position,
            later.pose.driver_feet()
        );

        for session in [9, 10] {
            assert!(fs::read(&path)
                .unwrap()
                .starts_with(b"DNG3D001\xdc\x00\x10\x1d"));
            let mut reopened = VoxelWorld::load(&path).unwrap();
            assert_eq!((reopened.clock, reopened.tick), (clock, tick));
            assert_eq!(reopened.frontier_snapshot().unwrap(), expected);
            let restored = reopened.frontier.fleet.get(id).unwrap();
            assert_eq!(restored.state, drive::DriveState::parked(state.pose));
            assert_eq!(restored.driver, None);
            assert_eq!(reopened.frontier.fleet.tool_owner(&TOOL), Some(id));
            for uuid in [TOOL, personal] {
                assert!(reopened.restored_instances.contains(&uuid));
            }
            assert_eq!(reopened.saved_players[&A], saved);
            let _rx = login(&mut reopened, session, A);
            assert_eq!(profile(&reopened, session), saved);
            assert_eq!(
                reopened.players[&session].character.life,
                w.players[&1].character.life
            );
            if session == 9 {
                reopened.save(&path).unwrap();
            }
        }
    }
}
