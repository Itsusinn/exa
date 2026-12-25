use super::*;
use crate::voxel::survivors::{
    patrol::Facts,
    roster::{External, ResidentRecord, Roster, Snapshot},
    Identity,
};
use exa_model::{
    community::{Faction, Good, Stock},
    relief::Relief,
    vehicle::VehicleSlot,
};
use exa_protocol::vehicle::{VehicleAction, VehicleRequest};
use exa_simulation::vehicle::VehiclePose;
use fleet::Change;

const PARK: [f32; 3] = [37.5, 7., 30.5];
const DOOR: [f32; 3] = [37.5, 7., 32.2];

// One staged patrol in the legacy fixture's shelter. Keep both the car
// and a public notice within view of the living and retired recipients.
fn shelter(w: &mut VoxelWorld) {
    let faction = Faction::ValleyAid;
    let ledger = Relief::new(Stock::new(faction), 0).unwrap().fields();
    let resident = ResidentRecord {
        patrol: Facts {
            identity: Identity::for_home(SEED, [1, 1], faction).unwrap(),
            start: [27, 7, 21],
            end: [27, 7, 22],
            position: [27.5, 7., 21.5],
            yaw: 0.,
            outbound: true,
            wait_ticks: 0,
        },
        faction_id: faction as u8,
        revision: 1,
        created_at: 0,
        tick: 0,
        serial: 1,
        stock: ledger.stock.fields(),
        phase: ledger.phase,
    };
    w.frontier.roster = Some(
        Roster::restore(
            SEED,
            w.clock,
            &w.survival.lives,
            &Snapshot {
                seed: SEED,
                as_of: 0,
                residents: vec![resident],
                scores: vec![],
            },
            &w.terrain,
            External {
                other_entities: 0,
                taken: &|_, _| false,
                occupied: &|_| false,
            },
        )
        .unwrap(),
    );
}

// Only hardware, one cargo item and starting positions are staged.
fn park(w: &mut VoxelWorld) {
    let fleet = &mut w.frontier.fleet;
    let pose = VehiclePose::new(PARK, 0.).unwrap();
    let id = fleet.create(pose, &w.terrain, &[DOOR]).unwrap();
    assert_eq!(id.get(), 1);
    let car = fleet.get(id).unwrap();
    let mut assembly = car.assembly;
    for slot in VehicleSlot::ALL {
        assembly
            .install(car.service_context(), slot, slot.part())
            .unwrap();
    }
    fleet
        .replace(id, car.revision, Change::Service(assembly), &w.terrain, &[])
        .unwrap();
    let revision = fleet.get(id).unwrap().revision;
    let item = InventoryEntry {
        item_id: Good::Drink.item_id().into(),
        quantity: 1,
        instance: None,
    };
    fleet
        .replace(
            id,
            revision,
            Change::Deposit { slot: 8, item },
            &w.terrain,
            &[],
        )
        .unwrap();
}

fn command(w: &mut VoxelWorld, request_id: u64, action: VehicleAction) {
    let p = &w.players[&1];
    let request = VehicleRequest {
        player_id: 1,
        generation: p.character.life.generation,
        request_id,
        yaw: p.character.yaw,
        pitch: p.character.pitch,
        action,
    };
    w.vehicle_command(1, request);
    let reply = w.vehicle_result(1).unwrap();
    assert!(reply.success && reply.request_id == request_id, "{reply:?}");
}

fn boarded() -> (VoxelWorld, [Peer; 2]) {
    let mut w = VoxelWorld::fixture(SEED);
    w.mode = GameMode::Survival;
    w.npcs.clear();
    w.spawn_sites = vec![[28.5, 7., 32.5], [32.5, 7., 32.5]];
    shelter(&mut w);
    let mut peers = [1, 2].map(|id| login(&mut w, id));
    put(&mut w, 1, DOOR);
    put(&mut w, 2, [28.5, 7., 32.5]);
    let p = w.players.get_mut(&1).unwrap();
    p.character.yaw = 0.;
    p.character.pitch = -0.4;
    park(&mut w);
    command(&mut w, 1, VehicleAction::Inspect { id: 1 });
    let parked = step(&mut w, &mut peers);
    let [owner, other] = compare(&mut w, &parked, true);
    observer(&other);
    let view = private(&owner);
    assert_eq!(view.vehicle_result.as_ref().unwrap().request_id, 1);
    let Some(Selection::Vehicle(cargo)) = &view.selection else {
        panic!("missing inspected cargo")
    };
    let item = cargo.slots.as_ref().unwrap()[8].as_ref().unwrap();
    assert_eq!(item.item_id, Good::Drink.item_id());
    let target = cargo.target;
    assert_eq!(target, other.scene.vehicle(1).unwrap().target);
    command(&mut w, 2, VehicleAction::Board { target });
    assert!(
        w.frontier_frame(2, &parked[1]).is_err(),
        "stale driver actor"
    );
    (w, peers)
}

#[test]
fn moving_driver_dead_spectator_stop_leave_and_successor() {
    let (mut w, mut peers) = boarded();
    let gas = PlayerInput {
        forward: 1.,
        yaw: 0.7,
        pitch: -0.1,
        ..Default::default()
    };
    w.input_for_life(1, 1, 1, gas).unwrap();
    w.input_for_life(1, 1, 2, gas).unwrap();
    let moving = step(&mut w, &mut peers);
    let [driver, other] = compare(&mut w, &moving, false);
    observer(&other);
    assert_eq!(moving[0].seq, 1);
    let row = other.scene.vehicle(1).unwrap();
    assert_eq!(row.driver.unwrap().player_id, 1);
    assert!(row.speed_mm_s > 0);
    assert!(private(&driver).selection.is_none());
    assert_eq!(
        private(&driver).vehicle_result.as_ref().unwrap().request_id,
        2
    );

    w.players
        .get_mut(&2)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    let dead = step(&mut w, &mut peers);
    let [driver, spectator] = compare(&mut w, &dead, true);
    assert_ne!(moving[0].body.position, dead[0].body.position);
    assert_eq!(dead[0].seq, 2);
    assert_eq!(
        dead[0].body.position,
        w.frontier
            .fleet
            .driven_by(1)
            .unwrap()
            .state
            .pose
            .driver_feet()
    );
    assert!(dead[1].actors.iter().all(|a| a.id != 2));
    assert!(w.awaiting_successor(2) && spectator.private.is_none());
    assert_eq!(
        spectator
            .scene
            .vehicle(1)
            .unwrap()
            .driver
            .unwrap()
            .player_id,
        1
    );
    assert_eq!(spectator.notices.rows().len(), 1);
    assert!(driver.scene.vehicle(1).unwrap().speed_mm_s > row.speed_mm_s);
    let mut wrong = dead[1].clone();
    wrong.survival.as_mut().unwrap().death_cause = Some(DeathCause::Combat);
    assert!(w.frontier_frame(2, &wrong).is_err());

    w.input_for_life(1, 1, 3, PlayerInput { jump: true, ..gas })
        .unwrap();
    let stopped = step(&mut w, &mut peers);
    let [_, spectator] = compare(&mut w, &stopped, false);
    let row = spectator.scene.vehicle(1).unwrap();
    assert_eq!(row.speed_mm_s, 0);
    assert_eq!(row.driver.unwrap().player_id, 1);
    command(&mut w, 3, VehicleAction::Leave { id: 1 });
    w.new_character(2, 1);
    assert!(w.frontier_frame(2, &stopped[1]).is_err());
    let walking = step(&mut w, &mut peers);
    let [driver, other] = compare(&mut w, &walking, true);
    observer(&other);
    assert_eq!(private(&other).generation, 2);
    assert!(other.scene.vehicle(1).unwrap().driver.is_none());
    assert_eq!(
        private(&driver).vehicle_result.as_ref().unwrap().request_id,
        3
    );
    assert_ne!(walking[0].body.position, stopped[0].body.position);
    assert_eq!(walking[0].seq, 3);
}

#[test]
fn closed_driver_is_still_visible_until_unregistered() {
    let (mut w, mut peers) = boarded();
    let [driver, other] = step(&mut w, &mut peers);
    let before = roundtrip(&mut w, 2, &other);
    let [closed, mut open] = peers;
    drop(closed);
    assert!(w.frontier_frame(1, &driver).is_err());
    assert_eq!(roundtrip(&mut w, 2, &other), before);
    assert_eq!(
        before.scene.vehicle(1).unwrap().driver.unwrap().player_id,
        1
    );
    w.unregister_player(1);
    assert!(w.frontier_frame(1, &driver).is_err());
    assert!(w.frontier_frame(2, &other).is_err());
    w.tick();
    let after = roundtrip(&mut w, 2, &receive(&mut open));
    assert!(after.scene.vehicle(1).unwrap().driver.is_none());
    observer(&after);
}

#[test]
fn sandbox_keeps_empty_views_and_public_parked_cars_without_private_data() {
    let mut w = VoxelWorld::fixture(SEED);
    w.npcs.clear();
    let mut peer = login(&mut w, 1);
    put(&mut w, 1, DOOR);
    w.tick();
    let empty = roundtrip(&mut w, 1, &receive(&mut peer));
    assert_eq!(empty.scene, exa_protocol::frontier::PublicScene::default());
    assert!(empty.notices.rows().is_empty() && empty.private.is_none());
    park(&mut w);
    w.tick();
    let snapshot = receive(&mut peer);
    let parked = roundtrip(&mut w, 1, &snapshot);
    assert!(snapshot.survival.is_none() && parked.private.is_none());
    assert!(parked.scene.vehicle(1).unwrap().driver.is_none());
    assert!(parked.notices.rows().is_empty());

    // A sandbox death without a free respawn still has a public actor.
    w.spawn_sites.clear();
    w.players
        .get_mut(&1)
        .unwrap()
        .hurt(injury::Damage::OutOfWorld);
    w.tick();
    let waiting = receive(&mut peer);
    assert_eq!(waiting.hp, 0);
    assert!(waiting.actors.iter().any(|a| a.id == 1 && a.hp == 0));
    assert!(roundtrip(&mut w, 1, &waiting).private.is_none());
}
