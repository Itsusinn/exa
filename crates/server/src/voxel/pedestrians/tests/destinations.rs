use super::*;

fn rejected(w: &VoxelWorld) {
    let p = &w.players[&1];
    assert_eq!(p.character.body.position, START);
    assert!(p.actions.teleport.is_none());
    assert_eq!(p.actions.open_container, Some([26, 7, 30]));
    assert_eq!(p.connection.inputs.last_seq, 0);
    assert_eq!(p.connection.inputs.inbox.len(), 1);
    assert!(
        p.actions
            .command_log
            .last()
            .unwrap()
            .text
            .contains("角色占用"),
        "Missing occupied position warning"
    );
}

fn prepare(w: &mut VoxelWorld) {
    w.input(1, 1, right()).unwrap();
    w.players.get_mut(&1).unwrap().actions.open_container = Some([26, 7, 30]);
}

#[test]
fn immediate_teleport_rechecks_driver_clearance_and_accepts_exact_roof() {
    let (mut w, mut rx) = world(GameMode::Sandbox);
    let id = park(&mut w, PARK, 0.);
    prepare(&mut w);
    w.player_command(1, "/tp 32.5 7 32.5");
    rejected(&w);
    board(&mut w, id);
    w.tick = w.players[&1].actions.command_after;
    w.player_command(1, "/tp 32.5 8.25 32.5");
    rejected(&w);
    change(&mut w, id, Change::Leave(2));
    w.tick = w.players[&1].actions.command_after;
    w.player_command(1, "/tp 32.5 8.25 32.5");
    let p = &w.players[&1];
    assert_eq!(p.character.body.position, [32.5, 8.25, 32.5]);
    assert!(p.actions.open_container.is_none());
    assert_eq!(p.connection.inputs.last_seq, 0);
    assert_eq!(p.connection.inputs.inbox.len(), 1);
    tick(&mut w, &mut rx);
    assert_eq!(w.players[&1].connection.inputs.last_seq, 1);
}

#[test]
fn pending_teleport_checks_occupancy_after_columns_become_ready() {
    for remove in [false, true] {
        let (mut w, _rx) = world(GameMode::Sandbox);
        prepare(&mut w);
        let target = [-16.5, 110., 25.5];
        w.player_command(1, "/tp -16.5 110 25.5");
        assert_eq!(w.players[&1].actions.teleport, Some(target));
        // Resolve the cold 3x3 neighborhood between request and execution.
        for x in -3..=-1 {
            for z in 0..=2 {
                for y in (0..WORLD_HEIGHT).step_by(16) {
                    assert!(w.terrain.apply_chunk([16 * x, y, 16 * z], &[AIR; 4096]));
                }
            }
        }
        for x in -19..=-14 {
            for z in 23..=27 {
                w.terrain.set([x, 109, z], STONE);
            }
        }
        assert!(w.terrain.nearby_known(target));
        let id = park(&mut w, target, FRAC_PI_4);
        if remove {
            w.frontier.fleet.recover(id, 1).unwrap();
        }
        w.resume_teleports();
        assert!(!w.players[&1]
            .actions
            .command_log
            .last()
            .unwrap()
            .text
            .is_empty());
        eprintln!("Teleport resumed, vehicle removed: {remove}");
        if remove {
            let p = &w.players[&1];
            assert_eq!(p.character.body.position, target);
            assert!(p.actions.teleport.is_none() && p.actions.open_container.is_none());
            assert_eq!(p.connection.inputs.last_seq, 0);
            assert_eq!(p.connection.inputs.inbox.len(), 1);
        } else {
            rejected(&w);
        }
    }
}

#[test]
fn survival_keeps_coordinate_ban_and_selects_only_clear_spawn() {
    let (mut w, _rx) = world(GameMode::Survival);
    park(&mut w, PARK, 0.);
    w.player_command(1, "/tp 34.5 7 32.5");
    assert!(
        w.players[&1]
            .actions
            .command_log
            .last()
            .unwrap()
            .text
            .contains("生存模式"),
        "Missing survival restriction"
    );
    assert_eq!(w.players[&1].character.body.position, START);
    let fallback = [34.5, 7., 32.5];
    w.spawn_sites = vec![PARK, fallback];
    w.player_command(1, "/spawn");
    assert_eq!(w.players[&1].character.body.position, fallback);
}
