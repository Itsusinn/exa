use super::*;
use exa_simulation::vehicle::{drive::Stop, Blocked};

#[test]
fn powered_collision_rolls_back_motion_and_fuel_then_broken_axle_stays_put() {
    let (mut w, mut rx) = world();
    let id = car(&mut w, PARK);
    let mut worn = w.frontier.fleet.get(id).unwrap().assembly;
    assert_eq!(worn.impact(VehicleSlot::FrontAxle, 11_000).unwrap(), 90);
    change(&mut w, id, Change::Service(worn));
    board(&mut w, id, 1);
    // 4.10 m across the first forty steps. The nose is then 0.10 m
    // from this riser, within the first powered step.
    w.terrain.set([40, 7, 24], STONE);
    warm_up(&mut w, &mut rx);
    assert!(!w.survival_dirty);
    let pose = w.frontier.fleet.get(id).unwrap().state.pose;
    let hit = drive_once(&mut w, &mut rx, gas());
    assert_eq!(hit.stop, Some(Stop::Blocked(Blocked::Riser)));
    assert_eq!(hit.impact.unwrap().damage, 10);
    assert_eq!(hit.state, DriveState::parked(pose));
    assert_eq!(hit.assembly.durability(VehicleSlot::FrontAxle), Some(0));
    assert_eq!(hit.assembly.fuel_millijoules(), worn.fuel_millijoules());
    assert_eq!(w.frontier.energy.driven_mj(), 0);
    assert_eq!(w.players[&1].character.hp, 100);
    assert!(w.take_survival_dirty());
    assert!(!w.take_survival_dirty());
    for _ in 0..3 {
        let next = drive_once(&mut w, &mut rx, gas());
        assert!(matches!(next.stop, Some(Stop::Disabled(_))));
        assert_eq!(next.assembly, hit.assembly);
        assert!(!w.take_survival_dirty());
    }
}

#[test]
fn lower_id_vacates_a_gap_before_the_follower_only_when_it_drives_first() {
    // A 3 mm gap admits neither a stale 5 mm advance nor simultaneous
    // overlap. Swap the drivers, keeping the same vehicle IDs and geometry.
    for leader in [1, 2] {
        let (mut w, mut rx) = world();
        let mut peer = login(&mut w, 2);
        let follower = 3 - leader;
        let rear = car(&mut w, PARK);
        let front = car(&mut w, [PARK[0], PARK[1], PARK[2] - 2.203]);
        board(&mut w, rear, follower);
        board(&mut w, front, leader);
        let stale = simulate(&w, follower, gas());
        assert_eq!(stale.stop, Some(Stop::Blocked(Blocked::Vehicle)));
        let first = simulate(&w, leader, gas());
        assert_eq!(first.stop, None);
        queue(&mut w, 1, gas());
        queue(&mut w, 2, gas());
        w.tick();
        check_frame(&w, &mut rx, 1, 1, gas());
        check_frame(&w, &mut peer, 2, 1, gas());
        let actual = w.frontier.fleet.get(rear).unwrap().state;
        assert_eq!(w.frontier.fleet.get(front).unwrap().state, first.state);
        if leader == 1 {
            assert_eq!(actual.speed_mm_s(), 150);
            assert!(actual.pose.position()[2] < PARK[2]);
        } else {
            assert_eq!(actual, stale.state);
        }
    }
}

#[test]
fn pedestrian_and_zombie_each_block_a_legal_step_without_impact() {
    for zombie in [false, true] {
        let (mut w, mut rx) = seated();
        let feet = [PARK[0], PARK[1], PARK[2] - 1.393];
        let mut peer = None;
        if zombie {
            w.spawn_test_npc(3, feet);
        } else {
            peer = Some(login(&mut w, 2));
            w.players.get_mut(&2).unwrap().character.body.position = feet;
        }
        let input = PlayerInput {
            attack: true,
            pickup: true,
            yaw: 0.,
            ..gas()
        };
        w.ground.items_for_test_mut()[0].position = feet;
        let inventory = w.players[&1].character.inventory.clone();
        w.take_survival_dirty();
        let step = drive_once(&mut w, &mut rx, input);
        assert_eq!(step.stop, Some(Stop::Blocked(Blocked::Actor)));
        assert!(step.impact.is_none());
        assert!(!w.take_survival_dirty());
        assert_eq!(w.ground.items_for_test().clone()[0].position, feet);
        assert_eq!(w.players[&1].character.inventory, inventory);
        if let Some(ref mut channel) = peer {
            assert_eq!(frame(channel).body.position[2], feet[2]);
        }
    }
}

#[test]
fn mismatched_seat_life_or_invalid_start_never_acknowledges_or_walks() {
    let (mut w, mut rx) = seated();
    queue(&mut w, 1, gas());
    let before = w.frontier.fleet.snapshot();
    let seat = w.players[&1].character.body;
    let life = w.players[&1].character.life;
    w.take_survival_dirty();
    for case in 0..4 {
        w.mode = GameMode::Survival;
        let p = w.players.get_mut(&1).unwrap();
        p.character.life = life;
        p.character.body = seat;
        match case {
            0 => p.character.body.position = [28.5, 7., 32.5],
            1 => p.character.life.generation += 1,
            2 => w.mode = GameMode::Sandbox,
            _ => {
                w.terrain.set([40, 7, 30], STONE);
            }
        }
        let body = p.character.body;
        let snapshot = if case < 3 {
            let snapshot = w.rejected_step(1);
            assert!(rx.is_empty());
            snapshot
        } else {
            w.tick();
            frame(&mut rx)
        };
        assert_eq!(snapshot.seq, 0);
        assert_eq!(snapshot.body, body);
        assert_eq!(w.players[&1].connection.inputs.inbox[0], (1, gas()));
        assert_eq!(w.frontier.fleet.snapshot(), before);
        assert!(!w.take_survival_dirty());
    }
    w.terrain.set([40, 7, 30], AIR);
    assert_eq!(advance(&mut w, &mut rx).state.speed_mm_s(), 150);
}

#[test]
fn resident_patrol_blocks_the_driver_before_resident_scheduling() {
    use survivors::{roster::External, FirstExploration};

    let (mut w, mut rx) = world();
    // Same negative-column room as the pedestrian regression. Create a
    // real roster entry and choose a lane at least 2 m from the toolbox.
    let mut staged = Grid::unknown();
    for y in (0..WORLD_HEIGHT).step_by(16) {
        assert!(staged.apply_chunk([-32, y, -32], &[AIR; 4096]));
    }
    for x in -32..-16 {
        for z in -32..-16 {
            staged.set([x, 31, z], PLANK);
            staged.set([x, 36, z], BASALT);
        }
    }
    let position = [-24, 32, -24];
    staged.set(
        position,
        FurnitureKind::Toolbox.block(FurnitureFacing::PosZ),
    );
    let anchor = ContainerSnapshot {
        position,
        revision: 0,
        items: vec![],
    };
    let plan = FirstExploration {
        mode: w.mode,
        seed: w.world_seed,
        column: [-2, -2],
        known: &w.terrain,
        staged: &staged,
        generated: std::slice::from_ref(&anchor),
        spawn: w.spawn_sites.first().copied(),
        zombie: None,
    };
    let site = plan.candidates()[0];
    w.frontier
        .roster
        .as_mut()
        .unwrap()
        .create(
            &plan,
            site.identity(),
            w.clock,
            External {
                other_entities: 0,
                taken: &|_, _| false,
                occupied: &|_| false,
            },
        )
        .unwrap();
    w.terrain.blocks.extend(staged.blocks);
    w.containers.insert(position, anchor);
    w.towns = terrain::towns::Towns::new(w.world_seed, w.terrain.columns()).unwrap();

    let [x, y, z] = site.position();
    let yaw = if (x + 23.5).abs() >= 2. {
        0.
    } else {
        std::f32::consts::FRAC_PI_2
    };
    let offset = VehiclePose::new([x, y, z], yaw).unwrap().forward();
    let center = [x - 1.393 * offset[0], y, z - 1.393 * offset[2]];
    let id = facing(&mut w, center, yaw);
    board(&mut w, id, 1);
    let step = drive_once(&mut w, &mut rx, gas());
    assert_eq!(step.stop, Some(Stop::Blocked(Blocked::Actor)));
    assert_eq!(step.state.speed_mm_s(), 0);
}
