//! Reuse the two-peer race and verify the new return path against the original terrain.
use super::{
    checkpoint, circuit,
    equipment::item_count,
    geometry::construction_pad,
    peer::{start_pair, Peer},
};
use exa_protocol::*;
use exa_server::process::{stored_energy_j, water_moles};
use exa_server::voxel::VoxelWorld;
use std::{fs, time::Duration};

fn directory() -> std::path::PathBuf {
    circuit::directory("EXA_PIPE_RUN", "pipe")
}

#[tokio::test]
#[ignore = "Create a fresh rising circuit with an active pump for EXA_PIPE_RUN"]
async fn prepare() {
    let root = directory();
    fs::create_dir(&root).unwrap();
    scenario(Some(&root)).await;
    fs::File::create_new(root.join("ready")).unwrap();
}

fn totals(world: &VoxelWorld) -> (f64, f64) {
    let tanks: Vec<_> = world
        .terrain
        .equipment
        .values()
        .filter(|d| d.kind == EquipmentKind::Tank)
        .collect();
    assert_eq!(tanks.len(), 2);
    let moles = tanks.iter().map(|d| water_moles(d)).sum::<f64>();
    assert!((moles - 6500. / 0.01801528).abs() < 1e-5);
    (moles, tanks.iter().map(|d| stored_energy_j(d)).sum())
}

#[test]
#[ignore = "Audit both routes, shared rack, tank inventory and pump work after shutdown"]
fn stopped() {
    let root = directory();
    let (_locks, before, after) = checkpoint::stopped(&root, false);
    let a = &before.terrain.equipment;
    let b = &after.terrain.equipment;
    let old = |origin| {
        a.values()
            .find(|d| d.origin == origin && d.kind != EquipmentKind::PipeRack)
            .unwrap()
    };
    let anchor = |origin, port| {
        let tank = old(origin);
        assert_eq!(tank.kind, EquipmentKind::Tank);
        PipeAnchor {
            id: tank.id,
            revision: tank.revision,
            port,
        }
    };
    let start = anchor([-21, 81, 16], 0);
    let end = anchor([-10, 83, 16], 1);
    let grid = &before.terrain;
    let cells = exa_simulation::pipe_route::plan(grid, start, end).unwrap();
    let ends = exa_simulation::pipe_route::validate(grid, start, end, &cells).unwrap();
    assert_eq!(b.len(), a.len() + cells.len());
    assert!(ends.iter().any(|p| p[0] / 2 != p[1] / 2));
    for (&origin, &pair) in cells.iter().zip(&ends) {
        let mut found = b
            .values()
            .filter(|d| d.origin == origin && !a.contains_key(&d.id));
        let pipe = found.next().unwrap();
        assert!(found.next().is_none() && pipe.kind == EquipmentKind::Pipe);
        assert_eq!(pipe.pipe_ends, Some(pair));
    }
    let rack = a
        .values()
        .find(|d| d.kind == EquipmentKind::PipeRack)
        .unwrap();
    let pipe = old(rack.origin);
    assert_eq!(pipe.kind, EquipmentKind::Pipe);
    assert!(pipe.pipe_ends.unwrap().iter().all(|f| f / 2 != 1));
    for (id, device) in a {
        let mut expected = device.clone();
        let new = &b[id];
        assert!(new.revision >= device.revision);
        expected.revision = new.revision;
        match device.kind {
            EquipmentKind::Tank => {
                expected.contents.clone_from(&new.contents);
                expected.internal_energy_j = new.internal_energy_j;
            }
            EquipmentKind::Pump => {
                assert!(device.enabled && new.revision > device.revision);
                expected.enabled = false;
            }
            EquipmentKind::Pipe | EquipmentKind::PipeRack => {}
            _ => panic!("Unexpected device in rising circuit"),
        }
        assert_eq!(new, &expected);
    }
    let pump = old([-19, 81, 16]);
    circuit::revisions(&root, [pump.id, start.id, end.id].map(|id| b[&id].revision));
    let (initial_mass, initial_energy) = totals(&before);
    let (mass, energy) = totals(&after);
    assert!((mass - initial_mass).abs() < 1e-5);
    let mut ledger = before.industry_ledger().clone();
    let work = after.industry_ledger().pump_work_j - ledger.pump_work_j;
    ledger.pump_work_j = after.industry_ledger().pump_work_j;
    assert_eq!(after.industry_ledger(), &ledger);
    let residual = energy - initial_energy - work;
    assert!(
        work > 0. && residual.abs() < 0.1,
        "Pump work {work} J, residual {residual} J"
    );
    eprintln!("Retained {} devices, {} new pipes, shared rack, 6500 L, work {work} J, residual {residual} J",a.len(),cells.len());
}

impl Peer {
    async fn point_port(&mut self, anchor: PipeAnchor) -> (f32, f32) {
        let point = {
            let m = self.model.lock().await;
            exa_simulation::equipment::ports(&m.terrain.equipment[&anchor.id])
                [usize::from(anchor.port)]
            .position
        };
        let (yaw, pitch) = self.look_at(point).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        (yaw, pitch)
    }

    async fn begin_pipe(&mut self, request_id: u64, anchor: PipeAnchor) {
        let (yaw, pitch) = self.point_port(anchor).await;
        self.send(ClientMessage::Equipment(
            0,
            EquipmentCommand::BeginPipe {
                request_id,
                yaw,
                pitch,
            },
        ))
        .await;
        let reply = self.pipe_reply(request_id).await;
        assert_eq!(reply.stage, PipeRouteStage::Started, "{reply:?}");
        assert_eq!(reply.anchor, Some(anchor), "{reply:?}");
    }

    async fn pipe_reply(&self, request_id: u64) -> PipeRouteReply {
        self.wait(|m| {
            m.pipe_reply
                .as_ref()
                .is_some_and(|reply| reply.request_id == request_id)
        })
        .await;
        self.model.lock().await.pipe_reply.clone().unwrap()
    }
}

pub(super) async fn scenario(native: Option<&std::path::Path>) {
    tokio::time::timeout(Duration::from_secs(150), async {
        let mut world = construction_pad(-24..12, 10..28, 94);
        for x in -13..-5 {
            for z in 12..22 {
                for y in 81..83 {
                    world.terrain.set([x, y, z], STONE);
                }
            }
        }
        // An actual wall forces the route away from a straight Manhattan run.
        for y in 81..86 {
            for z in 15..18 {
                world.terrain.set([-13, y, z], STONE);
            }
        }
        let (manager, server, mut first, mut second) = start_pair(world, [95, 96]).await;
        first.teleport([-22.0, 81.0, 13.5]).await;
        second.teleport([-22.5, 81.0, 22.5]).await;
        first.kit(PIPE_RACK_ITEM).await;
        first.place(EquipmentKind::Tank, 0, [-21, 80, 16]).await;
        first.wait_for_devices(1).await;
        first.teleport([-18.5, 81.0, 13.5]).await;
        first.place(EquipmentKind::Pump, 0, [-19, 80, 16]).await;
        first.wait_for_devices(2).await;
        first.teleport([-9.0, 83.0, 13.5]).await;
        first.place(EquipmentKind::Tank, 0, [-10, 82, 16]).await;
        first.wait_for_devices(3).await;
        let (left, pump, right) = {
            let m = first.model.lock().await;
            let at = |origin| {
                m.terrain
                    .equipment
                    .values()
                    .find(|d| d.origin == origin)
                    .unwrap()
                    .id
            };
            (at([-21, 81, 16]), at([-19, 81, 16]), at([-10, 83, 16]))
        };
        let (start, end) = {
            let m = first.model.lock().await;
            (
                PipeAnchor {
                    id: pump,
                    revision: m.terrain.equipment[&pump].revision,
                    port: 1,
                },
                PipeAnchor {
                    id: right,
                    revision: m.terrain.equipment[&right].revision,
                    port: 0,
                },
            )
        };
        let (cells, ends) = {
            let m = first.model.lock().await;
            let cells = exa_simulation::pipe_route::plan(&m.terrain, start, end).unwrap();
            let ends =
                exa_simulation::pipe_route::validate(&m.terrain, start, end, &cells).unwrap();
            (cells, ends)
        };
        assert!(cells.len() <= MAX_PIPE_ROUTE);
        assert!(ends.iter().any(|ends| ends[0] / 2 != ends[1] / 2));
        assert!(cells.iter().any(|cell| cell[0] < -16) && cells.iter().any(|cell| cell[0] >= -16));
        let rack_cell = cells
            .iter()
            .zip(&ends)
            .find(|(cell, ends)| cell[1] == 81 && ends.iter().all(|face| *face != 2 && *face != 3))
            .unwrap()
            .0;
        first
            .teleport([rack_cell[0] as f32 + 0.5, 81.0, 13.5])
            .await;
        first
            .place(EquipmentKind::PipeRack, 0, [rack_cell[0], 80, rack_cell[2]])
            .await;
        first.wait_for_devices(4).await;
        second.wait_for_devices(4).await;
        second.kit(PIPE_ITEM).await;
        first.select_equipment(PIPE_ITEM).await;
        second.select_equipment(PIPE_ITEM).await;
        first.teleport([-17.5, 81.0, 13.5]).await;
        second.teleport([-17.5, 81.0, 19.5]).await;
        first.begin_pipe(1, start).await;
        second.begin_pipe(1, start).await;
        first.teleport([-12.5, 83.0, 13.5]).await;
        second.teleport([-12.5, 83.0, 19.5]).await;
        let (yaw, pitch) = first.point_port(end).await;
        let before = first.model.lock().await.inventory.clone();
        let mut broken = cells.clone();
        broken.push(cells[0]);
        first
            .send(ClientMessage::Equipment(
                0,
                EquipmentCommand::LayPipe {
                    request_id: 2,
                    start,
                    end,
                    cells: broken,
                    yaw,
                    pitch,
                    inventory_revision: before.revision,
                },
            ))
            .await;
        assert_eq!(first.pipe_reply(2).await.stage, PipeRouteStage::Rejected);
        assert_eq!(first.model.lock().await.inventory, before);
        assert_eq!(manager.lock().await.terrain.equipment.len(), 4);
        let first_command = EquipmentCommand::LayPipe {
            request_id: 3,
            start,
            end,
            cells: cells.clone(),
            yaw,
            pitch,
            inventory_revision: before.revision,
        };
        let (other_yaw, other_pitch) = second.point_port(end).await;
        for (peer, yaw, pitch) in [(&first, yaw, pitch), (&second, other_yaw, other_pitch)] {
            let m = peer.model.lock().await;
            assert_eq!(
                exa_simulation::pipe_route::resolve_anchor(&m.terrain, m.body.position, yaw, pitch),
                Ok(end),
                "player {} aiming from {:?}",
                m.player_id,
                m.body.position
            );
        }
        let other_before = second.model.lock().await.inventory.clone();
        let second_command = EquipmentCommand::LayPipe {
            request_id: 2,
            start,
            end,
            cells: cells.clone(),
            yaw: other_yaw,
            pitch: other_pitch,
            inventory_revision: other_before.revision,
        };
        first
            .send(ClientMessage::Equipment(0, first_command.clone()))
            .await;
        second
            .send(ClientMessage::Equipment(0, second_command.clone()))
            .await;
        let a = first.pipe_reply(3).await;
        let b = second.pipe_reply(2).await;
        // An invalid proposal could be rejected before the winner connects the port.
        // A rejection due to the race must have already lost its start.
        assert!(
            (a.request_id, b.request_id) == (3, 2)
                && a.anchor.is_none()
                && b.anchor.is_none()
                && matches!(
                    (a.stage, b.stage),
                    (PipeRouteStage::Laid, PipeRouteStage::Rejected)
                        | (PipeRouteStage::Rejected, PipeRouteStage::Laid)
                ),
            "first={a:?}, second={b:?}"
        );
        first.wait_for_devices(4 + cells.len()).await;
        second.wait_for_devices(4 + cells.len()).await;
        if a.stage == PipeRouteStage::Laid {
            first.wait(|m| m.inventory.revision > before.revision).await;
        } else {
            second
                .wait(|m| m.inventory.revision > other_before.revision)
                .await;
        }
        let count = manager.lock().await.terrain.equipment.len();
        assert_eq!(count, 4 + cells.len());
        let before_first = first.model.lock().await.inventory.clone();
        let before_second = second.model.lock().await.inventory.clone();
        let pipes = |bag: &PlayerInventory| item_count(bag, PIPE_ITEM);
        let needed = cells.len() as u32;
        if a.stage == PipeRouteStage::Laid {
            assert_eq!(pipes(&before_first) + needed, pipes(&before));
            assert_eq!(before_second, other_before);
            first.send(ClientMessage::Equipment(0, first_command)).await;
        } else {
            assert_eq!(pipes(&before_second) + needed, pipes(&other_before));
            assert_eq!(before_first, before);
            second
                .send(ClientMessage::Equipment(0, second_command))
                .await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(manager.lock().await.terrain.equipment.len(), count);
        assert_eq!(first.model.lock().await.inventory, before_first);
        assert_eq!(second.model.lock().await.inventory, before_second);
        for (&cell, &ends) in cells.iter().zip(&ends) {
            let d = first
                .model
                .lock()
                .await
                .terrain
                .equipment
                .values()
                .find(|d| d.kind == EquipmentKind::Pipe && d.origin == cell)
                .unwrap()
                .clone();
            assert_eq!(d.pipe_ends, Some(ends));
        }
        // A 50 kPa test pump must lift water through the rising, obstacle-avoiding run.
        for (id, position, liters) in [
            (left, [-22.0, 81.0, 13.5], 5000),
            (right, [-9.0, 83.0, 13.5], 1500),
        ] {
            first.teleport(position).await;
            first.fill_tank(id, liters, 300.0).await;
        }
        first.teleport([-18.5, 81.0, 13.5]).await;
        first.configure(pump, true, 1.0, false).await;
        first
            .wait(|m| {
                m.terrain.equipment[&right]
                    .reading
                    .as_ref()
                    .is_some_and(|r| r.flow_m3_s > 0.0)
            })
            .await;
        checkpoint::round_trip(&*manager.lock().await, native, checkpoint::Scenario::Single);

        drop(first);
        drop(second);
        server.shutdown().await;
    })
    .await
    .expect("industrial route scenario timed out");
}
