use super::*;
use exa_model::vehicle::{VehiclePart, VehicleSlot};
use exa_protocol::vehicle::VehicleOperation::{self, *};
use fleet::{Change, Vehicle};

mod cargo;
mod lifecycle;

const A: [u8; 16] = [7; 16];
const B: [u8; 16] = [8; 16];
const WATER_ID: &str = "exa:drinking_water";
const FEET: [f32; 3] = [37.5, 7., 33.5];

fn stack(item: &str, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: item.into(),
        quantity,
        instance: None,
    }
}

fn login(w: &mut VoxelWorld, id: u32, uuid: [u8; 16]) -> mpsc::Receiver<ServerMessage> {
    let (tx, rx) = mpsc::channel(512);
    w.register_profile(id, uuid, format!("driver-{id}"), tx)
        .unwrap();
    let p = w.players.get_mut(&id).unwrap();
    p.character.body.position = if id == 1 { FEET } else { [37.5, 7., 27.5] };
    p.character.yaw = if id == 1 { 0. } else { std::f32::consts::PI };
    p.character.pitch = -0.4;
    rx
}

fn world() -> (VoxelWorld, mpsc::Receiver<ServerMessage>) {
    let mut w = VoxelWorld::fixture(12345);
    w.npcs.clear();
    w.mode = GameMode::Survival;
    let rx = login(&mut w, 1, A);
    let bag = &mut w.players.get_mut(&1).unwrap().character.inventory.slots;
    bag[9] = Some(stack(VehiclePart::Frame.item_id(), 1));
    for (i, mount) in VehicleSlot::ALL.into_iter().enumerate() {
        bag[10 + i] = Some(stack(mount.part().item_id(), 1));
    }
    bag[15] = Some(stack("exa:plank", 2));
    bag[16] = Some(stack(VehicleSlot::RearAxle.repair_item(), 1));
    (w, rx)
}

fn vehicle(w: &VoxelWorld) -> &Vehicle {
    w.frontier.fleet.get(VehicleId::new(1).unwrap()).unwrap()
}

fn target(w: &VoxelWorld) -> VehicleTarget {
    VehicleTarget {
        id: 1,
        revision: vehicle(w).revision,
    }
}

fn request(w: &VoxelWorld, id: u32, action: VehicleAction) -> VehicleRequest {
    let p = &w.players[&id];
    VehicleRequest {
        player_id: id,
        generation: p.character.life.generation,
        request_id: w.vehicle_result(id).map_or(1, |r| r.request_id + 1),
        yaw: p.character.yaw,
        pitch: p.character.pitch,
        action,
    }
}

fn run(w: &mut VoxelWorld, req: VehicleRequest, success: bool) {
    w.tick += 6;
    let before = (!success).then(|| {
        (
            w.frontier.fleet.snapshot(),
            w.frontier.energy,
            w.players[&req.player_id].character.inventory.clone(),
            w.restored_instances.registered_count(),
            w.survival_dirty,
        )
    });
    w.vehicle_command(req.player_id, req);
    let r = w.vehicle_result(req.player_id).unwrap();
    assert!(r.valid() && !r.message.is_empty());
    assert_eq!(r.request_id, req.request_id);
    assert_eq!(r.success, success, "Unexpected garage request outcome");
    if let Some(facts) = before {
        assert_eq!(
            facts,
            (
                w.frontier.fleet.snapshot(),
                w.frontier.energy,
                w.players[&req.player_id].character.inventory.clone(),
                w.restored_instances.registered_count(),
                w.survival_dirty
            )
        );
        assert_eq!(r.revision, None);
    }
}

fn placement(w: &VoxelWorld) -> VehicleRequest {
    let mut req = request(
        w,
        1,
        VehicleAction::PlaceFrame {
            ground: [37, 6, 30],
            source: 9,
            inventory_revision: w.players[&1].character.inventory.revision,
        },
    );
    req.pitch = -(exa_simulation::EYE_HEIGHT / 3.).atan();
    req
}

fn inspect(w: &mut VoxelWorld, id: u32, success: bool) {
    let req = request(w, id, VehicleAction::Inspect { id: 1 });
    run(w, req, success);
}

fn operation(w: &VoxelWorld, id: u32, operation: VehicleOperation) -> VehicleRequest {
    request(
        w,
        id,
        VehicleAction::Operate {
            target: target(w),
            inventory_revision: w.players[&id].character.inventory.revision,
            operation,
        },
    )
}

fn operate(w: &mut VoxelWorld, id: u32, op: VehicleOperation, success: bool) -> VehicleRequest {
    let req = operation(w, id, op);
    run(w, req, success);
    req
}

fn place(w: &mut VoxelWorld) {
    let req = placement(w);
    run(w, req, true);
    assert_eq!(vehicle(w).revision, 1);
    assert!(w.players[&1].character.inventory.slots[9].is_none());
    assert!(w.vehicle_cargo(1).unwrap().slots.is_none());
}

fn assemble(w: &mut VoxelWorld) {
    place(w);
    for (i, mount) in VehicleSlot::ALL.into_iter().enumerate() {
        operate(
            w,
            1,
            Install {
                mount,
                source: 10 + i as u8,
            },
            true,
        );
        assert_eq!(vehicle(w).assembly.durability(mount), Some(100));
        assert!(w.players[&1].character.inventory.slots[10 + i].is_none());
    }
    assert!(vehicle(w).assembly.check_pedal().is_ok());
    assert_eq!(vehicle(w).revision, 6);
}

fn stage(w: &mut VoxelWorld, change: Change) {
    let t = target(w);
    w.frontier
        .fleet
        .replace(
            VehicleId::new(t.id).unwrap(),
            t.revision,
            change,
            &w.terrain,
            &[],
        )
        .unwrap();
}

fn damage(w: &mut VoxelWorld, mount: VehicleSlot, speed: u32) {
    let mut assembly = vehicle(w).assembly;
    assembly.impact(mount, speed).unwrap();
    stage(w, Change::Service(assembly));
}

#[test]
fn service_exact_debits_repair_energy_and_frame_recovery() {
    let (mut w, _rx) = world();
    let revision = w.players[&1].character.inventory.revision;
    w.take_survival_dirty();
    assemble(&mut w);
    assert!(w.take_survival_dirty());
    assert_eq!(w.players[&1].character.inventory.revision, revision + 6);
    operate(&mut w, 1, RecoverFrame, false);
    damage(&mut w, VehicleSlot::RearAxle, 3500);
    assert_eq!(
        vehicle(&w).assembly.durability(VehicleSlot::RearAxle),
        Some(85)
    );
    operate(
        &mut w,
        1,
        Repair {
            mount: VehicleSlot::RearAxle,
            source: 16,
        },
        true,
    );
    assert!(w.players[&1].character.inventory.slots[16].is_none());
    assert_eq!(
        vehicle(&w).assembly.durability(VehicleSlot::RearAxle),
        Some(100)
    );
    let load = operate(&mut w, 1, LoadFuel { source: 15 }, true);
    w.vehicle_command(1, load);
    assert_eq!(
        w.players[&1].character.inventory.slots[15],
        Some(stack("exa:plank", 1))
    );
    let fuel = vehicle(&w).assembly.fuel_millijoules();
    assert_eq!(fuel, 60_000_000);
    assert_eq!(w.frontier.energy.loaded_mj(), u128::from(fuel));
    operate(
        &mut w,
        1,
        Remove {
            mount: VehicleSlot::Engine,
        },
        false,
    );
    operate(
        &mut w,
        1,
        DiscardFuel {
            expected_millijoules: fuel - 1,
        },
        false,
    );
    let before = w.players[&1].character.inventory.clone();
    operate(
        &mut w,
        1,
        DiscardFuel {
            expected_millijoules: fuel,
        },
        true,
    );
    assert_eq!(w.players[&1].character.inventory, before);
    assert_eq!(w.frontier.energy.discarded_mj(), u128::from(fuel));
    assert_eq!(vehicle(&w).assembly.fuel_millijoules(), 0);
    for mount in VehicleSlot::ALL.into_iter().rev() {
        operate(&mut w, 1, Remove { mount }, true);
    }
    let req = operate(&mut w, 1, RecoverFrame, true);
    w.vehicle_command(1, req);
    assert!(w.vehicle_cargo(1).is_none());
    assert_eq!(w.vehicle_result(1).unwrap().id, Some(1));
    assert_eq!(w.vehicle_result(1).unwrap().revision, None);
    assert_eq!(w.frontier.fleet.all().len(), 0);
    for part in VehiclePart::ALL {
        assert_eq!(
            w.players[&1]
                .character
                .inventory
                .iter()
                .filter(|i| i.item_id == part.item_id())
                .map(|i| i.quantity)
                .sum::<u32>(),
            if part == VehiclePart::Axle { 2 } else { 1 }
        );
    }
}

#[test]
fn cross_column_zombie_player_wall_and_wrong_ground_block_access() {
    let (mut w, _rx) = world();
    let mut wrong = placement(&w);
    if let VehicleAction::PlaceFrame { ref mut ground, .. } = wrong.action {
        ground[2] += 1;
    }
    run(&mut w, wrong, false);
    let h = w
        .npcs
        .spawn((Npc::zombie(1 << 31, [41; 16], [37.5, 7., 31.5]),));
    let req = placement(&w);
    run(&mut w, req, false);
    w.npcs.despawn(h);
    place(&mut w);
    let _b = login(&mut w, 2, B);
    w.players.get_mut(&2).unwrap().character.body.position = [37.5, 7., 32.5];
    assert!(w.vehicle_cargo(1).is_none());
    inspect(&mut w, 1, false);
    w.unregister_player(2);
    operate(
        &mut w,
        1,
        Install {
            mount: VehicleSlot::Seat,
            source: 12,
        },
        false,
    );
    inspect(&mut w, 1, true);
    w.terrain.set([37, 8, 32], STONE);
    operate(
        &mut w,
        1,
        Install {
            mount: VehicleSlot::Seat,
            source: 12,
        },
        false,
    );
    assert!(w.vehicle_cargo(1).is_none());
    w.terrain.set([37, 8, 32], AIR);
    assert!(w.vehicle_cargo(1).is_none());
    inspect(&mut w, 1, true);
    w.players.get_mut(&1).unwrap().character.body.position[2] += 8.;
    assert!(w.vehicle_cargo(1).is_none());
}

#[test]
fn occupied_and_driver_both_rejected_and_board_leave_unimplemented() {
    let (mut w, _rx) = world();
    assemble(&mut w);
    let _b = login(&mut w, 2, B);
    inspect(&mut w, 2, true);
    let board = request(&w, 2, VehicleAction::Board { target: target(&w) });
    run(&mut w, board, false);
    stage(&mut w, Change::Board(2));
    operate(&mut w, 1, LoadFuel { source: 15 }, false);
    assert!(w.vehicle_cargo(1).is_none());
    inspect(&mut w, 2, false);
    let leave = request(&w, 2, VehicleAction::Leave { id: 1 });
    run(&mut w, leave, false);
    assert_eq!(vehicle(&w).driver, Some(2));
}

#[test]
fn exhausted_fleet_revision_vetoes_prepared_fuel_and_inventory() {
    let (mut w, _a) = world();
    assemble(&mut w);
    let mut snapshot = w.frontier.fleet.snapshot();
    snapshot.vehicles[0].revision = fleet::MAX_REVISION;
    w.frontier.fleet = fleet::Fleet::restore(snapshot, &w.terrain, |_| false).unwrap();
    w.take_survival_dirty();
    let old_deadline = w.players[&1].actions.edit_after;
    operate(&mut w, 1, LoadFuel { source: 15 }, false);
    assert_eq!(w.players[&1].actions.edit_after, old_deadline);
    assert!(!w.take_survival_dirty());
    assert_eq!(w.frontier.energy.loaded_mj(), 0);
    assert_eq!(
        w.players[&1].character.inventory.slots[15],
        Some(stack("exa:plank", 2))
    );
}

#[test]
fn selected_id_does_not_authorize_another_vehicle_or_a_forged_ray() {
    let (mut w, _a) = world();
    assemble(&mut w);
    let mut wrong = operation(&w, 1, LoadFuel { source: 15 });
    if let VehicleAction::Operate { ref mut target, .. } = wrong.action {
        target.id = 2;
    }
    run(&mut w, wrong, false);
    let mut miss = operation(&w, 1, LoadFuel { source: 15 });
    miss.yaw = std::f32::consts::PI;
    run(&mut w, miss, false);
    assert!(w.vehicle_cargo(1).is_some());
    w.players.get_mut(&1).unwrap().character.yaw = miss.yaw;
    assert!(w.vehicle_cargo(1).is_none());
    w.players.get_mut(&1).unwrap().character.yaw = 0.;
    assert!(w.vehicle_cargo(1).is_none());
}

#[test]
fn local_roster_resident_alone_blocks_the_same_frame_placement() {
    use survivors::{roster::External, FirstExploration};
    for occupied in [false, true] {
        let (mut w, _a) = world();
        let column = [-3, -15];
        let [x, z] = column.map(|n| n * CHUNK_EDGE);
        let mut staged = Grid::unknown();
        for y in (0..WORLD_HEIGHT).step_by(CHUNK_EDGE as usize) {
            assert!(staged.apply_chunk([x, y, z], &[AIR; 4096]));
        }
        for i in x..x + CHUNK_EDGE {
            for j in z..z + CHUNK_EDGE {
                staged.set([i, 31, j], PLANK);
                staged.set([i, 36, j], BASALT);
            }
        }
        let position = [x + 8, 32, z + 11];
        staged.set(
            position,
            FurnitureKind::MedicalCabinet.block(FurnitureFacing::PosZ),
        );
        let anchor = ContainerSnapshot {
            position,
            revision: 0,
            items: vec![],
        };
        let plan = FirstExploration {
            mode: w.mode,
            seed: w.world_seed,
            column,
            known: &w.terrain,
            staged: &staged,
            generated: std::slice::from_ref(&anchor),
            spawn: w.spawn_sites.first().copied(),
            zombie: None,
        };
        let site = plan.candidates()[0];
        let [px, py, pz] = site.position();
        let roster = w.frontier.roster.as_mut().unwrap();
        if occupied {
            roster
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
            assert_eq!(
                roster
                    .patrol(site.identity().network_id)
                    .unwrap()
                    .facts()
                    .position,
                site.position()
            );
        }
        assert_eq!(roster.nearby([column]).len(), usize::from(occupied));
        w.terrain.blocks.extend(staged.blocks);
        w.containers.insert(position, anchor);

        // The operator is across the positive Z seam, outside the home
        // column. The ray and the footprint both reach the patrol start.
        for y in (0..WORLD_HEIGHT).step_by(CHUNK_EDGE as usize) {
            assert!(w.terrain.apply_chunk([x, y, z + CHUNK_EDGE], &[AIR; 4096]));
        }
        w.terrain.set([x + 8, 31, z + CHUNK_EDGE], PLANK);
        let p = w.players.get_mut(&1).unwrap();
        p.character.body.position = [px, py, pz + 3.];
        assert_eq!(column_at(p.character.body.position), [-3, -14]);
        let mut req = placement(&w);
        let VehicleAction::PlaceFrame { ground, .. } = &mut req.action else {
            unreachable!()
        };
        *ground = [px.floor() as i32, 31, pz.floor() as i32];
        run(&mut w, req, !occupied);
        if occupied {
            assert_eq!(w.frontier.fleet.all().len(), 0);
            assert_eq!(
                w.players[&1].character.inventory.slots[9],
                Some(stack(VehiclePart::Frame.item_id(), 1))
            );
        } else {
            assert_eq!(vehicle(&w).state.pose.position(), site.position());
            assert!(w.players[&1].character.inventory.slots[9].is_none());
        }
    }
}
