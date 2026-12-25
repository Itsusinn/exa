use super::*;
use ContainerCommand::{Close, Open, Transfer};

const CHEST_CELL: [i32; 3] = [-1, 15, -3];
const DENIED: &str = "箱子太远或被遮挡。";

fn storage(w: &mut VoxelWorld, position: [i32; 3], block: u8) {
    w.terrain.set(position, block);
    w.containers.insert(
        position,
        ContainerSnapshot {
            position,
            revision: 9,
            items: vec![InventoryEntry {
                item_id: RATION.into(),
                quantity: 3,
                instance: None,
            }],
        },
    );
    // Direct commands and continued access are independent of the crosshair.
    w.players.get_mut(&1).unwrap().character.yaw = std::f32::consts::PI;
}

fn barrier(w: &mut VoxelWorld) -> VehicleId {
    park(w, [-0.5, 15., -1.1], FRAC_PI_2)
}

fn transfer(w: &VoxelWorld, deposit: bool) -> ContainerCommand {
    Transfer {
        position: CHEST_CELL,
        revision: w.containers[&CHEST_CELL].revision,
        inventory_revision: w.players[&1].character.inventory.revision,
        slot: 0,
        target: (!deposit).then_some(7),
        quantity: if deposit { 1 } else { 2 },
        deposit,
    }
}

fn rejected(w: &mut VoxelWorld, request: ContainerCommand, error: &str) {
    unchanged(w, |w| w.container_command(1, request));
    assert!(
        w.players[&1].actions.container_error == error,
        "Wrong obstruction response"
    );
}

#[test]
fn direct_transfers_recheck_both_directions_and_preserve_owners_across_reopen() {
    let (mut w, _rx) = world(GameMode::Survival);
    storage(&mut w, CHEST_CELL, CHEST);
    let open = Open {
        position: CHEST_CELL,
    };
    let tool = w.players[&1].character.inventory.slots[0].clone().unwrap();
    assert!(tool.instance.is_some());
    let id = barrier(&mut w);
    rejected(&mut w, open.clone(), DENIED);
    let deposit = transfer(&w, true);
    rejected(&mut w, deposit.clone(), DENIED);
    w.frontier.fleet.recover(id, 1).unwrap();
    rejected(&mut w, deposit.clone(), "请先打开箱子。");
    w.container_command(1, open.clone());
    assert_eq!(w.players[&1].actions.open_container, Some(CHEST_CELL));
    let id = barrier(&mut w);
    let withdraw = transfer(&w, false);
    for request in [deposit.clone(), withdraw.clone()] {
        rejected(&mut w, request, DENIED);
    }
    w.container_command(1, Close);
    assert!(w.players[&1].actions.container_error.is_empty());
    assert!(w.players[&1].actions.open_container.is_none());
    w.frontier.fleet.recover(id, 1).unwrap();
    w.container_command(1, open.clone());
    w.container_command(1, deposit.clone());
    assert!(w.players[&1].character.inventory.slots[0].is_none());
    assert_eq!(w.containers[&CHEST_CELL].items[1], tool);
    assert_eq!(w.containers[&CHEST_CELL].revision, 10);
    assert_eq!(w.players[&1].character.inventory.revision, 1);
    w.container_command(1, Close);
    w.container_command(1, open);
    for old in [deposit, withdraw] {
        rejected(&mut w, old, "箱子内容已变化，请重试。");
    }
    let fresh = transfer(&w, false);
    w.container_command(1, fresh.clone());
    let p = &w.players[&1];
    assert!(p.actions.container_error.is_empty());
    let ration = p.character.inventory.slots[7].as_ref().unwrap();
    assert_eq!((ration.item_id.as_str(), ration.quantity), (RATION, 2));
    assert_eq!(p.character.inventory.revision, 2);
    let c = &w.containers[&CHEST_CELL];
    assert_eq!(c.revision, 11);
    assert_eq!(c.items[0].quantity, 1);
    assert_eq!(c.items[1], tool);
    rejected(&mut w, fresh, "箱子内容已变化，请重试。");
}

fn frame(w: &mut VoxelWorld, rx: &mut mpsc::Receiver<ServerMessage>) -> Snapshot3d {
    let before = w.tick;
    w.tick();
    assert_eq!(w.tick, before + 1);
    let mut frame = None;
    while let Ok(message) = rx.try_recv() {
        if let ServerMessage::World3d(world_frame) = message {
            let snapshot = world_frame.snapshot;
            assert!(frame.replace(snapshot).is_none());
        }
    }
    frame.expect("exactly one world snapshot")
}

#[test]
fn first_obstructed_tick_closes_before_the_world_snapshot() {
    let (mut w, mut rx) = world(GameMode::Sandbox);
    storage(&mut w, CHEST_CELL, CHEST);
    let open = Open {
        position: CHEST_CELL,
    };
    let chest = w.containers[&CHEST_CELL].clone();
    w.container_command(1, open.clone());
    let visible = frame(&mut w, &mut rx);
    assert_eq!(visible.container.as_deref(), Some(&chest));
    let id = barrier(&mut w);
    let closed = frame(&mut w, &mut rx);
    assert!(closed.container.is_none());
    assert!(
        closed.container_error == "距离箱子过远或被遮挡，已关闭。",
        "Wrong forced container close feedback"
    );
    assert_eq!(closed.inventory, visible.inventory);
    assert!(w.players[&1].actions.open_container.is_none());
    assert_eq!(w.containers[&CHEST_CELL], chest);
    w.frontier.fleet.recover(id, 1).unwrap();
    assert!(frame(&mut w, &mut rx).container.is_none());
    w.container_command(1, open);
    let reopened = frame(&mut w, &mut rx);
    assert_eq!(reopened.container.as_deref(), Some(&chest));
    assert!(reopened.container_error.is_empty());
}

#[test]
fn shelf_needs_one_part_clear_of_both_overhang_and_frame() {
    let (mut w, _rx) = world(GameMode::Sandbox);
    let position = [-1, 15, -4];
    storage(
        &mut w,
        position,
        FurnitureKind::Shelf.block(FurnitureFacing::PosZ),
    );
    // Mid-jump. The chassis hides the bottom, the overhang hides the
    // top. Either obstruction alone still leaves a reachable shelf.
    let feet = [-0.5, 15.2, -0.265];
    w.players.get_mut(&1).unwrap().character.body.position = feet;
    let open = Open { position };
    let id = park(&mut w, [-0.5, 15., -1.28], FRAC_PI_2);
    w.container_command(1, open.clone());
    assert_eq!(w.players[&1].actions.open_container, Some(position));
    w.container_command(1, Close);
    w.terrain.set([-1, 16, -3], STONE);
    assert!(exa_simulation::container_reachable(
        &w.terrain, feet, position
    ));
    rejected(&mut w, open.clone(), DENIED);
    w.frontier.fleet.recover(id, 1).unwrap();
    w.container_command(1, open);
    assert_eq!(w.players[&1].actions.open_container, Some(position));
}

#[test]
fn seated_viewer_excludes_only_their_own_driver_box() {
    let (mut w, _rx) = world(GameMode::Sandbox);
    w.players.get_mut(&1).unwrap().character.body.position = [-0.5, 15., 2.];
    let id = park(&mut w, [-0.5, 15., 0.15], 0.);
    install(&mut w, id);
    change(&mut w, id, Change::Board(1));
    let pose = w.frontier.fleet.get(id).unwrap().state.pose;
    w.players.get_mut(&1).unwrap().character.body.position = pose.driver_feet();
    let high = [-1, 16, -2];
    let low = [-1, 15, -2];
    storage(&mut w, high, CHEST);
    storage(&mut w, low, CHEST);
    w.container_command(1, Open { position: high });
    assert_eq!(w.players[&1].actions.open_container, Some(high));
    w.container_command(1, Close);
    assert!(exa_simulation::container_reachable(
        &w.terrain,
        pose.driver_feet(),
        low
    ));
    rejected(&mut w, Open { position: low }, DENIED);
}

#[test]
fn invalid_feet_or_missing_survival_roster_fail_closed_but_never_trap_close() {
    let (mut w, _rx) = world(GameMode::Survival);
    storage(&mut w, CHEST_CELL, CHEST);
    let open = Open {
        position: CHEST_CELL,
    };
    for bad in [
        [f32::NAN, 15., 0.],
        [f32::MAX, 15., 0.],
        [0., WORLD_HEIGHT as f32 - 1., 0.],
    ] {
        w.players.get_mut(&1).unwrap().character.body.position = bad;
        rejected(&mut w, open.clone(), DENIED);
    }
    w.players.get_mut(&1).unwrap().character.body.position = FEET;
    w.container_command(1, open.clone());
    assert_eq!(w.players[&1].actions.open_container, Some(CHEST_CELL));
    let roster = w.frontier.roster.take().unwrap();
    let request = transfer(&w, true);
    rejected(&mut w, request, DENIED);
    w.container_command(1, Close);
    assert!(w.players[&1].actions.open_container.is_none());
    rejected(&mut w, open.clone(), DENIED);
    w.frontier.roster = Some(roster);
    w.container_command(1, open);
    assert_eq!(w.players[&1].actions.open_container, Some(CHEST_CELL));
}
