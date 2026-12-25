use super::*;
use exa_model::vehicle::VehicleSlot;
use exa_simulation::vehicle::VehiclePose;
use fleet::{Change, VehicleId};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

mod melee;
mod pickup;
mod residents;

const FEET: Point = [-0.5, 15., 0.];
const CORNER: Point = [-1.8, 15., 1.32];
const FRONT: Point = [-0.5, 15., -1.8];

fn world() -> (VoxelWorld, mpsc::Receiver<ServerMessage>) {
    let mut map = Grid::unknown();
    for x in [-16, 0, 16, 32] {
        for z in [-16, 0, 16, 32] {
            for y in (0..WORLD_HEIGHT).step_by(CHUNK_EDGE as usize) {
                assert!(map.apply_chunk([x, y, z], &[AIR; 4096]));
            }
            for i in x..x + 16 {
                for k in z..z + 16 {
                    map.set([i, 14, k], GRAVEL);
                }
            }
        }
    }
    let mut w = VoxelWorld::with_map(12345, map).unwrap();
    w.mode = GameMode::Survival;
    w.npcs.clear();
    w.ground.items_for_test_mut().clear();
    let (tx, rx) = mpsc::channel(1024);
    w.register_profile(1, [7; 16], "Walker".into(), tx).unwrap();
    let p = w.players.get_mut(&1).unwrap();
    p.character.body.position = FEET;
    p.character.inventory.slots.fill(None);
    p.character.inventory.selected = 0;
    w.survival_dirty = false;
    w.tick = 100;
    (w, rx)
}

fn park(w: &mut VoxelWorld, position: Point, yaw: f32) -> VehicleId {
    let pose = VehiclePose::new(position, yaw).unwrap();
    w.frontier
        .fleet
        .create(pose, &w.terrain, &[w.players[&1].character.body.position])
        .unwrap()
}

// Cross a corner of the conservative diagonal box. Both actor centres
// clear it by more than RADIUS, well within pickup distance of each other.
fn corner(w: &mut VoxelWorld) -> VehicleId {
    let id = park(w, [-2.22, 15., -0.32], FRAC_PI_4);
    let shape = w.frontier.fleet.get(id).unwrap().state.pose.bounds();
    assert!(FEET[0] - shape.max[0] > exa_simulation::RADIUS);
    assert!(CORNER[2] - shape.max[2] > exa_simulation::RADIUS);
    assert!(distance(FEET, CORNER) < 2.);
    id
}

fn change(w: &mut VoxelWorld, id: VehicleId, change: Change) {
    let fleet = &mut w.frontier.fleet;
    let revision = fleet.get(id).unwrap().revision;
    fleet
        .replace(id, revision, change, &w.terrain, &[])
        .unwrap();
}

fn board(w: &mut VoxelWorld, driver: u32) -> VehicleId {
    let id = park(w, [-0.5, 15., -1.2], FRAC_PI_2);
    for slot in VehicleSlot::ALL {
        let v = w.frontier.fleet.get(id).unwrap();
        let mut assembly = v.assembly;
        assembly
            .install(v.service_context(), slot, slot.part())
            .unwrap();
        change(w, id, Change::Service(assembly));
    }
    change(w, id, Change::Board(driver));
    id
}

fn frame(w: &mut VoxelWorld, rx: &mut mpsc::Receiver<ServerMessage>) -> Snapshot3d {
    w.tick();
    let mut result = None;
    while let Ok(msg) = rx.try_recv() {
        if let ServerMessage::World3d(world_frame) = msg {
            let s = world_frame.snapshot;
            assert!(result.replace(s).is_none());
        }
    }
    result.expect("one World3d")
}

fn zombie(w: &mut VoxelWorld, index: u8, position: Point) -> hecs::Entity {
    w.npcs.spawn((Npc::zombie(
        (1 << 31) + u32::from(index),
        [index; 16],
        position,
    ),))
}

fn tool() -> InventoryEntry {
    InventoryEntry {
        item_id: CROWBAR.into(),
        quantity: 1,
        instance: Some(ItemInstance {
            uuid: [83; 16],
            durability: 2,
        }),
    }
}

fn stone(quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: "exa:stone".into(),
        quantity,
        instance: None,
    }
}

fn drop_item(w: &mut VoxelWorld, position: Point, item: InventoryEntry) {
    assert_eq!(item.quantity, 1);
    let next_ground_id = w.ground.items_for_test().len() as u32 + 1;
    w.ground.items_for_test_mut().push(GroundItem3d {
        id: next_ground_id,
        position,
        item_id: item.item_id,
        instance: item.instance,
    });
}

fn bag(w: &mut VoxelWorld, position: Point, item: InventoryEntry) {
    w.survival.last_id += 1;
    w.survival
        .columns
        .entry(column_at(position))
        .or_default()
        .push(Bag {
            id: w.survival.last_id,
            position,
            stacks: vec![item],
        });
}

fn markers(w: &VoxelWorld) -> Vec<RemainsView> {
    w.survival_view_for(1, &w.players[&1]).unwrap().remains
}

fn pick() -> PlayerInput {
    PlayerInput {
        pickup: true,
        ..Default::default()
    }
}

fn swing(yaw: f32) -> PlayerInput {
    PlayerInput {
        attack: true,
        yaw,
        ..Default::default()
    }
}

#[test]
fn death_missing_roster_and_missing_player_do_not_authorize_actions() {
    let (mut w, _rx) = world();
    let enemy = zombie(&mut w, 9, FRONT);
    drop_item(&mut w, FRONT, stone(1));
    bag(&mut w, FRONT, tool());
    let input = PlayerInput {
        attack: true,
        ..pick()
    };
    let inventory = w.players[&1].character.inventory.clone();
    let items = w.ground.items_for_test_mut().clone();
    let roster = w.frontier.roster.take().unwrap();
    let check = |w: &mut VoxelWorld| {
        assert!(!markers(w)[0].reachable);
        assert!(!w.collect_remains(1));
        w.action(1, input);
        let p = &w.players[&1];
        assert_eq!((p.actions.attack_tick, p.pending_sounds()), (0, 0));
        assert_eq!(p.character.inventory, inventory);
        assert_eq!(w.ground.items_for_test().clone(), items);
        assert_eq!(w.npcs.npc(enemy).actor.hp, 30);
        assert!(!w.survival_dirty);
        assert_eq!(w.survival.columns[&column_at(FRONT)][0].stacks, [tool()]);
    };
    check(&mut w);
    w.frontier.roster = Some(roster);
    w.players.get_mut(&1).unwrap().character.hp = 0;
    check(&mut w);
    w.players.get_mut(&1).unwrap().character.life.died_at = Some(w.clock);
    check(&mut w);
    w.players.get_mut(&1).unwrap().character.life.died_at = None;
    w.players.get_mut(&1).unwrap().character.hp = 100;
    w.action(17, input);
    assert!(!w.collect_remains(17));
    assert!(markers(&w)[0].reachable);
    w.action(1, input);
    assert_eq!(w.ground.items_for_test().clone(), items);
    assert!(w.survival.columns.is_empty());
    assert_eq!(w.npcs.npc(enemy).actor.hp, 20);
    let mut worn = tool();
    worn.instance.as_mut().unwrap().durability = 1;
    assert_eq!(w.players[&1].character.inventory.slots[0], Some(worn));
    assert_eq!(w.players[&1].character.inventory.revision, 2);
}

#[test]
fn own_driver_cannot_swing_or_take_either_drop_until_on_foot() {
    let (mut w, _rx) = world();
    let id = board(&mut w, 1);
    let seat = w.frontier.fleet.get(id).unwrap().state.pose.driver_feet();
    w.players.get_mut(&1).unwrap().character.body.position = seat;
    let at = [-0.5, 15., -2.4];
    let enemy = zombie(&mut w, 9, at);
    bag(&mut w, at, stone(2));
    drop_item(&mut w, at, tool());
    let input = PlayerInput {
        attack: true,
        ..pick()
    };
    w.action(1, input);
    assert!(!markers(&w)[0].reachable);
    assert!(!w.collect_remains(1));
    assert_eq!(w.players[&1].actions.attack_tick, 0);
    assert_eq!(w.npcs.npc(enemy).actor.hp, 30);
    assert_eq!(w.players[&1].character.inventory.revision, 0);
    assert!(!w.survival_dirty);
    assert_eq!(w.ground.items_for_test().clone().len(), 1);
    // Also isolate the membership gate without relying on a ray starting
    // inside the chassis. Artificially move the body before releasing the seat.
    w.players.get_mut(&1).unwrap().character.body.position = [-0.5, 15., -3.5];
    let retry = PlayerInput {
        pickup: true,
        ..swing(std::f32::consts::PI)
    };
    w.action(1, retry);
    assert!(!markers(&w)[0].reachable);
    assert!(!w.collect_remains(1));
    assert_eq!(w.players[&1].character.inventory.revision, 0);
    assert_eq!(w.players[&1].actions.attack_tick, 0);
    change(&mut w, id, Change::Leave(1));
    assert!(markers(&w)[0].reachable);
    w.action(1, retry);
    assert_eq!(w.npcs.npc(enemy).actor.hp, 20);
    assert_eq!(w.players[&1].character.inventory.slots[0], Some(stone(2)));
    w.action(1, pick());
    assert_eq!(w.players[&1].character.inventory.slots[1], Some(tool()));
    assert!(w.ground.items_for_test().is_empty());
}
